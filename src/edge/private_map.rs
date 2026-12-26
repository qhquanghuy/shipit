#![expect(
    clippy::disallowed_methods,
    reason = "this module reads and writes the private coverage maps"
)]

use std::fs;
use std::io::{ErrorKind, Write};
use std::path::PathBuf;

use toml::Table;

use crate::edge::git::Git;
use crate::edge::places::Repo;
use crate::edge::records::{WriteNew, append_line, copy_new, write_text_atomic};
use crate::edge::slice_git::{branch_tip, bytes_hash};
use crate::pure::branch::slice_branch;
use crate::pure::coverage_map::{CoverageMap, parse_folded, parse_map_file};
use crate::pure::failure::Failure;
use crate::pure::goal::GoalName;
use crate::pure::goal_repo::guarded_slices;
use crate::pure::logbook::Logged;
use crate::pure::map_record::{MAP_RECORD_LABEL, MapChange, map_change_line, read_map_changes};
use crate::pure::messages::{NOT_TOML, say};
use crate::pure::private_stop::running;
use crate::pure::receipt::Oid;
use crate::pure::review::tool;
use crate::pure::roadmap::SliceName;
use crate::pure::rules::{Parsed, Problem, invalid};
use crate::pure::setup::toml_table;
use crate::pure::tests_ran::MapPlace;

const COVERAGE: &str = ".git/shipit/coverage";

// From the common folder, so every working copy finds the same files.
fn coverage_dir(git: &Git) -> Result<PathBuf, Failure> {
    Ok(Repo::of(&git.common_dir()?).dir().join("coverage"))
}

pub(crate) fn map_label(goal: &GoalName, slice: &SliceName) -> String {
    MapPlace::Private(goal.clone(), slice.clone()).path()
}

pub(crate) fn map_file(git: &Git, goal: &GoalName, slice: &SliceName) -> Result<PathBuf, Failure> {
    Ok(coverage_dir(git)?
        .join(goal.to_string())
        .join(format!("{slice}.toml")))
}

fn is_link(path: &std::path::Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|found| found.file_type().is_symlink())
}

fn through_link(label: &str) -> Failure {
    Failure::usage(format!(
        "{label} is a symbolic link: ShipIt reads no coverage map through a link"
    ))
}

// None: no file. A link at the file or at either folder above it is refused, so no map is read
// through one.
pub(crate) fn read_map_bytes(
    git: &Git,
    goal: &GoalName,
    slice: &SliceName,
) -> Result<Option<Vec<u8>>, Failure> {
    let dir = coverage_dir(git)?;
    let label = map_label(goal, slice);
    for (path, shown) in [
        (dir.clone(), COVERAGE.to_owned()),
        (dir.join(goal.to_string()), format!("{COVERAGE}/{goal}")),
        (map_file(git, goal, slice)?, label.clone()),
    ] {
        if is_link(&path) {
            return Err(through_link(&shown));
        }
    }
    match fs::read(map_file(git, goal, slice)?) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(why) if why.kind() == ErrorKind::NotFound => Ok(None),
        Err(_why) => Err(Failure::usage(format!("cannot read {label}"))),
    }
}

// A map that cannot be read stops the command, as a committed one does.
pub(crate) fn read_map(
    git: &Git,
    goal: &GoalName,
    slice: &SliceName,
) -> Result<Option<CoverageMap>, Failure> {
    let Some(bytes) = read_map_bytes(git, goal, slice)? else {
        return Ok(None);
    };
    let label = map_label(goal, slice);
    let table = toml_table(&bytes)
        .map_err(|why| Failure::usage(say(NOT_TOML, &[("file", &label), ("why", &why)])))?;
    parse_map_file(&table)
        .map(Some)
        .map_err(|problems| Failure::usage(invalid(&label, &problems)))
}

// A map that cannot be read counts as no map, so a receipt checked with one stops counting.
pub(crate) fn map_hash(git: &Git, goal: &GoalName, slice: &SliceName) -> Option<Oid> {
    let bytes = read_map_bytes(git, goal, slice).ok().flatten()?;
    bytes_hash(git, &bytes).ok()
}

fn fold_file(git: &Git, goal: &GoalName) -> Result<PathBuf, Failure> {
    Ok(coverage_dir(git)?.join(format!("{goal}.toml")))
}

// None: no fold. A link at the folder or the file is refused.
fn read_fold_bytes(git: &Git, goal: &GoalName) -> Result<Option<Vec<u8>>, Failure> {
    let label = MapPlace::PrivateFolded(goal.clone()).path();
    if is_link(&coverage_dir(git)?) {
        return Err(through_link(COVERAGE));
    }
    let path = fold_file(git, goal)?;
    if is_link(&path) {
        return Err(through_link(&label));
    }
    match fs::read(&path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(why) if why.kind() == ErrorKind::NotFound => Ok(None),
        Err(_why) => Err(Failure::usage(format!("cannot read {label}"))),
    }
}

pub(crate) fn read_fold(git: &Git, goal: &GoalName) -> Result<Option<CoverageMap>, Failure> {
    let Some(bytes) = read_fold_bytes(git, goal)? else {
        return Ok(None);
    };
    let label = MapPlace::PrivateFolded(goal.clone()).path();
    let table = toml_table(&bytes)
        .map_err(|why| Failure::usage(say(NOT_TOML, &[("file", &label), ("why", &why)])))?;
    parse_folded(&table)
        .map(|folded| Some(folded.map))
        .map_err(|problems| Failure::usage(invalid(&label, &problems)))
}

// What the store reads and writes: a private place only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PrivateMap {
    Slice(GoalName, SliceName),
    Fold(GoalName),
}

impl PrivateMap {
    pub(crate) fn place(&self) -> MapPlace {
        match self {
            Self::Slice(goal, slice) => MapPlace::Private(goal.clone(), slice.clone()),
            Self::Fold(goal) => MapPlace::PrivateFolded(goal.clone()),
        }
    }
}

pub(crate) fn read_bytes(git: &Git, map: &PrivateMap) -> Result<Option<Vec<u8>>, Failure> {
    match map {
        PrivateMap::Slice(goal, slice) => read_map_bytes(git, goal, slice),
        PrivateMap::Fold(goal) => read_fold_bytes(git, goal),
    }
}

pub(crate) fn write(git: &Git, map: &PrivateMap, text: &str) -> Result<(), Failure> {
    match map {
        PrivateMap::Slice(goal, slice) => write_map(git, goal, slice, text),
        PrivateMap::Fold(goal) => write_fold(git, goal, text),
    }
}

// A fold names its goal, so a copy of another goal's fold is refused, not put over this one.
pub(crate) fn parse(map: &PrivateMap, table: &Table) -> Parsed<CoverageMap> {
    match map {
        PrivateMap::Slice(..) => parse_map_file(table),
        PrivateMap::Fold(goal) => {
            let folded = parse_folded(table)?;
            let name = goal.to_string();
            if folded.goal == name || folded.goal.starts_with(&format!("{name}: ")) {
                Ok(folded.map)
            } else {
                Err(vec![Problem::new(
                    ".goal",
                    format!(r#"must be {name} or start with "{name}: ""#),
                )])
            }
        }
    }
}

// ShipIt writes only valid maps, so bytes that do not parse are text it did not write: the put
// keeps them first, outside the coverage folder. Named by their hash, so a copy already there
// holds the same bytes and is left as it is.
pub(crate) fn keep_by_hand(git: &Git, map: &PrivateMap, bytes: &[u8]) -> Result<String, Failure> {
    let name = format!("coverage-by-hand-{}.toml", bytes_hash(git, bytes)?);
    let from = match map {
        PrivateMap::Slice(goal, slice) => map_file(git, goal, slice)?,
        PrivateMap::Fold(goal) => fold_file(git, goal)?,
    };
    let to = Repo::of(&git.common_dir()?).dir().join(&name);
    match copy_new(&from, &to, bytes) {
        Ok(()) | Err(WriteNew::Exists) => Ok(format!(".git/shipit/{name}")),
        Err(WriteNew::Cannot(failure)) => Err(failure),
    }
}

// Beside the private setup, so it moves with the git folder's notes on a stop.
fn record_file(git: &Git) -> Result<PathBuf, Failure> {
    Ok(Repo::of(&git.common_dir()?)
        .dir()
        .join("coverage-changes.jsonl"))
}

// A missing record is empty; the inner error names the line that is no change.
pub(crate) fn read_map_record(git: &Git) -> Result<Result<Vec<MapChange>, String>, Failure> {
    match fs::read_to_string(record_file(git)?) {
        Ok(text) => Ok(read_map_changes(&text)),
        Err(why) if why.kind() == ErrorKind::NotFound => Ok(Ok(Vec::new())),
        Err(_why) => Err(Failure::usage(format!("cannot read {MAP_RECORD_LABEL}"))),
    }
}

pub(crate) fn append_map_change(git: &Git, change: &MapChange) -> Result<(), Failure> {
    let line = map_change_line(change, &tool()).map_err(|why| {
        Failure::usage(format!("cannot write the coverage map change line: {why}"))
    })?;
    append_line(&record_file(git)?, &line)
}

// The goals whose fold is a regular `<goal>.toml` directly in the folder, in name order: anything
// else there is not ShipIt's and is not read.
pub(crate) fn private_folds(git: &Git) -> Result<Vec<GoalName>, Failure> {
    let dir = coverage_dir(git)?;
    if is_link(&dir) {
        return Err(through_link(COVERAGE));
    }
    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(why) if why.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(_why) => return Err(Failure::usage(format!("cannot read {COVERAGE}"))),
    };
    let mut goals = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|_why| Failure::usage(format!("cannot read {COVERAGE}")))?;
        let name = entry.file_name();
        let Some(goal) = name
            .to_str()
            .and_then(|name| name.strip_suffix(".toml"))
            .and_then(GoalName::parse)
        else {
            continue;
        };
        let path = entry.path();
        if is_link(&path) {
            return Err(through_link(&MapPlace::PrivateFolded(goal).path()));
        }
        if path.is_file() {
            goals.push(goal);
        }
    }
    goals.sort();
    Ok(goals)
}

// Every private fold, then the map of each slice that shipped a merge the merge base holds: never
// the own slice, never one beside. A commit this clone does not have is not held.
pub(crate) fn guarded_maps(
    git: &Git,
    logs: &[(GoalName, Vec<Logged>)],
    merge_base: &Oid,
    own: (&GoalName, &SliceName),
) -> Result<Vec<(MapPlace, CoverageMap)>, Failure> {
    let mut maps = Vec::new();
    for goal in private_folds(git)? {
        if let Some(map) = read_fold(git, &goal)? {
            maps.push((MapPlace::PrivateFolded(goal), map));
        }
    }
    let holds = |commit: &str| {
        Oid::parse(commit).is_some_and(|commit| git.is_ancestor(&commit, merge_base))
    };
    for (goal, slice) in guarded_slices(logs, own, holds) {
        if let Some(map) = read_map(git, &goal, &slice)? {
            maps.push((MapPlace::Private(goal, slice), map));
        }
    }
    Ok(maps)
}

// The slices started and not shipped whose branch is here.
pub(crate) fn running_now(
    git: &Git,
    logs: &[(GoalName, Vec<Logged>)],
) -> Vec<(GoalName, SliceName)> {
    running(logs, |goal, slice| {
        branch_tip(git, &slice_branch(goal, slice)).is_some()
    })
}

// The goal's private fold first, as an earlier completion left it, then the map of each slice that
// has one. A link anywhere is refused before anything changes.
pub(crate) fn goal_maps(
    git: &Git,
    goal: &GoalName,
    slices: &[SliceName],
) -> Result<Vec<(MapPlace, CoverageMap)>, Failure> {
    let mut maps = Vec::new();
    if let Some(map) = read_fold(git, goal)? {
        maps.push((MapPlace::PrivateFolded(goal.clone()), map));
    }
    for slice in slices {
        if let Some(map) = read_map(git, goal, slice)? {
            maps.push((MapPlace::Private(goal.clone(), slice.clone()), map));
        }
    }
    Ok(maps)
}

pub(crate) fn write_fold(git: &Git, goal: &GoalName, text: &str) -> Result<(), Failure> {
    let dir = coverage_dir(git)?;
    fs::create_dir_all(&dir)
        .map_err(|_why| Failure::usage(format!("cannot write in {COVERAGE}")))?;
    write_text_atomic(&dir.join(format!("{goal}.toml")), text)
}

// Only the regular map files of the goal's own slices go, then the goal's folder when that leaves it
// empty: anything else in it is not ShipIt's.
pub(crate) fn remove_slice_maps(
    git: &Git,
    goal: &GoalName,
    slices: &[SliceName],
    out: &mut dyn Write,
) -> Result<(), Failure> {
    for slice in slices {
        let path = map_file(git, goal, slice)?;
        if !fs::symlink_metadata(&path).is_ok_and(|found| found.is_file()) {
            continue;
        }
        if fs::remove_file(&path).is_err() {
            writeln!(out, "kept {}: it cannot be removed", map_label(goal, slice)).ok();
        }
    }
    fs::remove_dir(coverage_dir(git)?.join(goal.to_string())).ok();
    Ok(())
}

pub(crate) fn write_map(
    git: &Git,
    goal: &GoalName,
    slice: &SliceName,
    text: &str,
) -> Result<(), Failure> {
    let path = map_file(git, goal, slice)?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)
            .map_err(|_why| Failure::usage(format!("cannot write in {COVERAGE}/{goal}")))?;
    }
    write_text_atomic(&path, text)
}
