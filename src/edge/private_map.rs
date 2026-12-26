#![expect(
    clippy::disallowed_methods,
    reason = "this module reads and writes the private coverage maps"
)]

use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;

use crate::edge::git::Git;
use crate::edge::places::Repo;
use crate::edge::records::write_text_atomic;
use crate::edge::slice_git::bytes_hash;
use crate::pure::coverage_map::{CoverageMap, parse_map_file};
use crate::pure::failure::Failure;
use crate::pure::goal::GoalName;
use crate::pure::messages::{NOT_TOML, say};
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

// None: no file, or one that cannot be read.
pub(crate) fn map_hash(git: &Git, goal: &GoalName, slice: &SliceName) -> Option<Oid> {
    let bytes = read_map_bytes(git, goal, slice).ok().flatten()?;
    bytes_hash(git, &bytes).ok()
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
