#![expect(
    clippy::disallowed_methods,
    reason = "this module reads and writes the private coverage maps"
)]

use std::fs;
use std::io::{ErrorKind, Write};
use std::path::PathBuf;

use crate::edge::git::Git;
use crate::edge::places::Repo;
use crate::edge::records::write_text_atomic;
use crate::edge::slice_git::{branch_tip, bytes_hash};
use crate::pure::branch::slice_branch;
use crate::pure::coverage_map::{CoverageMap, parse_folded, parse_map_file};
use crate::pure::failure::Failure;
use crate::pure::goal::GoalName;
use crate::pure::goal_repo::guarded_slices;
use crate::pure::logbook::Logged;
use crate::pure::messages::{NOT_TOML, say};
use crate::pure::private_stop::running;
use crate::pure::receipt::Oid;
use crate::pure::roadmap::SliceName;
use crate::pure::rules::invalid;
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

// None: no fold. A link at the folder or the file is refused.
pub(crate) fn read_fold(git: &Git, goal: &GoalName) -> Result<Option<CoverageMap>, Failure> {
    let dir = coverage_dir(git)?;
    let label = MapPlace::PrivateFolded(goal.clone()).path();
    if is_link(&dir) {
        return Err(through_link(COVERAGE));
    }
    let path = dir.join(format!("{goal}.toml"));
    if is_link(&path) {
        return Err(through_link(&label));
    }
    match fs::read(&path) {
        Ok(bytes) => {
            let table = toml_table(&bytes)
                .map_err(|why| Failure::usage(say(NOT_TOML, &[("file", &label), ("why", &why)])))?;
            let folded = parse_folded(&table)
                .map_err(|problems| Failure::usage(invalid(&label, &problems)))?;
            Ok(Some(folded.map))
        }
        Err(why) if why.kind() == ErrorKind::NotFound => Ok(None),
        Err(_why) => Err(Failure::usage(format!("cannot read {label}"))),
    }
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
