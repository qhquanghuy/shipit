#![expect(
    clippy::disallowed_methods,
    reason = "this module reads and removes the records of what a slice stands on"
)]

use std::ffi::OsStr;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::edge::check_env::branch_name;
use crate::edge::git::Git;
use crate::edge::places::Repo;
use crate::edge::records::{exists, write_text_atomic};
use crate::pure::branch::{parse_slice_branch, slice_branch};
use crate::pure::failure::Failure;
use crate::pure::goal::GoalName;
use crate::pure::messages::{NOT_TOML, say};
use crate::pure::receipt::Oid;
use crate::pure::roadmap::SliceName;
use crate::pure::rules::invalid;
use crate::pure::setup::{HEAD, toml_table};
use crate::pure::stands_on::{Below, parse_below, record_label, to_toml};

pub(crate) fn records_dir(repo: &Repo, goal: &GoalName) -> PathBuf {
    repo.dir().join("stands-on").join(goal.to_string())
}

fn record_file(git: &Git, goal: &GoalName, slice: &SliceName) -> Result<PathBuf, Failure> {
    Ok(records_dir(&Repo::of(&git.common_dir()?), goal).join(format!("{slice}.toml")))
}

// None: the slice stands on the base. A record that cannot be read is never read as that: the
// changes of the slice below would then count as this slice's own.
pub(crate) fn read_below(
    git: &Git,
    goal: &GoalName,
    slice: &SliceName,
) -> Result<Option<Below>, Failure> {
    let label = record_label(goal, slice);
    let bytes = match fs::read(record_file(git, goal, slice)?) {
        Ok(bytes) => bytes,
        Err(why) if why.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_why) => return Err(Failure::usage(format!("cannot read {label}"))),
    };
    let table = toml_table(&bytes)
        .map_err(|why| Failure::usage(say(NOT_TOML, &[("file", &label), ("why", &why)])))?;
    parse_below(&table, (goal, slice))
        .map(Some)
        .map_err(|problems| Failure::usage(invalid(&label, &problems)))
}

// The branch of an open slice as the one below, when it holds each of these commits and has not moved
// since it was judged. Only the branch of this clone: a slice that stands on another is made and
// checked here.
pub(crate) fn open_branch(
    git: &Git,
    (goal, slice): (&GoalName, &SliceName),
    (judged, holds): (&Oid, &[&Oid]),
) -> Option<Below> {
    let branch = format!("refs/heads/{}", slice_branch(goal, slice));
    let head = git
        .commit_of(OsStr::new(&branch))
        .filter(|head| head == judged)
        .filter(|head| holds.iter().all(|commit| git.is_ancestor(commit, head)))?;
    Below::of(goal, slice, head)
}

// What `shipit start` says of a slice that it makes. On the base, the record of an earlier start of
// it goes: the new branch does not stand on what that one stood on.
pub(crate) fn record_below(
    git: &Git,
    (goal, slice): (&GoalName, &SliceName),
    below: Option<&Below>,
) -> Result<(), Failure> {
    let file = record_file(git, goal, slice)?;
    match below {
        Some(below) => write_text_atomic(&file, &to_toml(below)),
        None if exists(&file) => forget_below(git, goal, slice),
        None => Ok(()),
    }
}

pub(crate) fn forget_below(git: &Git, goal: &GoalName, slice: &SliceName) -> Result<(), Failure> {
    fs::remove_file(record_file(git, goal, slice)?)
        .map_err(|_why| Failure::usage(format!("cannot remove {}", record_label(goal, slice))))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AtConflict {
    TakeBack,
    Leave,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rebased {
    Moved,
    TakenBack,
    Stopped,
}

// Git keeps a stopped rebase in one of two folders, by the way it was run.
pub(crate) fn rebase_left(worktree: &Git) -> bool {
    ["rebase-merge", "rebase-apply"].iter().any(|name| {
        worktree
            .output(&["rev-parse", "--path-format=absolute", "--git-path", name].map(OsStr::new))
            .is_ok_and(|path| Path::new(String::from_utf8_lossy(&path).trim_end()).is_dir())
    })
}

// Every setting that would let git touch more than this branch or ask a question is pinned:
// `rebase.updateRefs` would move the branch of the slice below too. The branch is either moved whole
// or where it was: git moves it only at the end of a rebase, so also while one is left stopped.
pub(crate) fn rebase_onto(
    worktree: &Git,
    (onto, from): (&Oid, &Oid),
    stop: AtConflict,
) -> Result<Rebased, Failure> {
    let place = || {
        (
            worktree.current_branch(),
            worktree.commit_of(OsStr::new(HEAD)),
        )
    };
    let before = place();
    let args: Vec<&OsStr> = [
        "-c",
        "rebase.updateRefs=false",
        "-c",
        "rerere.enabled=false",
        "-c",
        "core.hooksPath=/dev/null",
        "rebase",
        "--quiet",
        "--no-autostash",
        "--no-autosquash",
        "--no-fork-point",
        "--no-rebase-merges",
        "--onto",
        onto.as_str(),
        from.as_str(),
    ]
    .into_iter()
    .map(OsStr::new)
    .collect();
    if worktree.output(&args).is_ok() {
        return Ok(Rebased::Moved);
    }
    if stop == AtConflict::Leave && rebase_left(worktree) {
        return Ok(Rebased::Stopped);
    }
    worktree
        .output(&[OsStr::new("rebase"), OsStr::new("--abort")])
        .ok();
    if place() == before {
        Ok(Rebased::TakenBack)
    } else {
        Err(Failure::usage(format!(
            "git rebase stopped and could not be taken back: look at {} (git status there says how to go on)",
            worktree.top().display()
        )))
    }
}

pub(crate) struct Stacked {
    pub(crate) goal: GoalName,
    pub(crate) slice: SliceName,
    pub(crate) below: Below,
}

pub(crate) fn below_here(git: &Git) -> Result<Option<Stacked>, Failure> {
    let Some((goal, slice)) = branch_name(git).and_then(|branch| parse_slice_branch(&branch))
    else {
        return Ok(None);
    };
    let Some(below) = read_below(git, &goal, &slice)? else {
        return Ok(None);
    };
    let holds = git
        .commit_of(OsStr::new(HEAD))
        .is_some_and(|head| git.is_ancestor(&below.commit, &head));
    if holds {
        Ok(Some(Stacked { goal, slice, below }))
    } else {
        Err(Failure::usage(format!(
            "{} says {slice} stands on {} at {}, which is not in its history: the record is out \
             of date; run shipit onto-base {slice} --goal {goal} once {} has shipped, or delete \
             that file to count from the base again",
            record_label(&goal, &slice),
            below.branch,
            below.commit,
            below.slice
        )))
    }
}
