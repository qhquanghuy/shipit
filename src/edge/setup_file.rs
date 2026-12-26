#![expect(
    clippy::disallowed_methods,
    reason = "this module reads the private setup file"
)]

use std::ffi::OsStr;
use std::fs;
use std::path::PathBuf;

use toml::Table;

use crate::edge::check_env::under_recheck;
use crate::edge::git::Git;
use crate::edge::places::Repo;
use crate::edge::projectfiles::path_exists;
use crate::edge::slice_git::bytes_hash;
use crate::pure::base::BranchName;
use crate::pure::baseline::parse_baseline;
use crate::pure::failure::Failure;
use crate::pure::receipt::{Oid, SetupUsed};
use crate::pure::setup::{HEAD, SETUP_PATH, Setup, read_setup, setup_label, toml_table};
use crate::pure::setup_source::{PRIVATE_LABEL, SetupFacts, SetupSource, pick};

#[derive(Debug)]
pub(crate) struct Loaded {
    pub(crate) setup: Setup,
    pub(crate) table: Table,
    pub(crate) source: SetupSource,
    pub(crate) label: String,
}

// The table is returned with the setup so that a caller needing both reads the file once.
pub(crate) fn load_setup_table(git: &Git, rev: &OsStr) -> Result<(Setup, Table), Failure> {
    let loaded = load_chosen(git, rev)?;
    Ok((loaded.setup, loaded.table))
}

// A private setup is used for every revision.
pub(crate) fn load_chosen(git: &Git, rev: &OsStr) -> Result<Loaded, Failure> {
    Ok(load_picked(git, rev)?.0)
}

// The hash is of the very bytes that were parsed, so a check never records another file's.
pub(crate) fn load_used(git: &Git, rev: &OsStr) -> Result<(Loaded, SetupUsed), Failure> {
    let (loaded, private) = load_picked(git, rev)?;
    let used = match private {
        None => SetupUsed::Committed,
        Some(bytes) => SetupUsed::Private {
            setup: private_hash(git, &bytes)?,
        },
    };
    Ok((loaded, used))
}

// The private file's bytes come back only when the private setup was loaded.
fn load_picked(git: &Git, rev: &OsStr) -> Result<(Loaded, Option<Vec<u8>>), Failure> {
    match choose(git)? {
        (SetupSource::Committed, _) => Ok((load_committed(git, rev)?, None)),
        (SetupSource::Private, bytes) => {
            let bytes = bytes.ok_or_else(|| no_setup(PRIVATE_LABEL))?;
            let loaded = loaded(PRIVATE_LABEL, &bytes, SetupSource::Private)?;
            Ok((loaded, Some(bytes)))
        }
    }
}

fn private_hash(git: &Git, bytes: &[u8]) -> Result<Oid, Failure> {
    bytes_hash(git, bytes).map_err(|_why| Failure::usage(format!("cannot hash {PRIVATE_LABEL}")))
}

// For the readers: a private file is hashed, never loaded as a setup, and a committed project
// pays no hash.
pub(crate) fn setup_used(git: &Git) -> Result<SetupUsed, Failure> {
    match choose(git)? {
        (SetupSource::Committed, _) => Ok(SetupUsed::Committed),
        (SetupSource::Private, bytes) => {
            let bytes = bytes.ok_or_else(|| no_setup(PRIVATE_LABEL))?;
            Ok(SetupUsed::Private {
                setup: private_hash(git, &bytes)?,
            })
        }
    }
}

// Known before any load, so a reader can name the source of a setup that fails to load.
pub(crate) fn chosen(git: &Git) -> Result<SetupSource, Failure> {
    Ok(choose(git)?.0)
}

pub(crate) fn has_setup(git: &Git, rev: &OsStr) -> bool {
    git.file_exists(rev, SETUP_PATH)
        || chosen(git).is_ok_and(|source| source == SetupSource::Private)
}

// The text of the setup a reader at this revision uses, and where it came from.
pub(crate) fn setup_bytes(git: &Git, rev: &OsStr) -> Option<(Vec<u8>, SetupSource)> {
    match choose(git).ok()? {
        (SetupSource::Committed, _) => git
            .show_file(rev, SETUP_PATH)
            .map(|bytes| (bytes, SetupSource::Committed)),
        (SetupSource::Private, bytes) => bytes.map(|bytes| (bytes, SetupSource::Private)),
    }
}

pub(crate) fn load_committed(git: &Git, rev: &OsStr) -> Result<Loaded, Failure> {
    let label = setup_label(&rev.to_string_lossy());
    let bytes = git
        .show_file(rev, SETUP_PATH)
        .ok_or_else(|| no_setup(&label))?;
    loaded(&label, &bytes, SetupSource::Committed)
}

// The label of the first place that holds a committed setup: HEAD, the base on origin, the local
// base.
pub(crate) fn committed_label(git: &Git, base: &BranchName) -> Option<String> {
    if git.file_exists(OsStr::new(HEAD), SETUP_PATH) {
        Some(setup_label(HEAD))
    } else {
        on_base(git, base)
    }
}

// The label of the base on origin, else the local base, when it holds a committed setup.
fn on_base(git: &Git, base: &BranchName) -> Option<String> {
    let base = base.as_str();
    [
        (
            format!("refs/remotes/origin/{base}"),
            format!("origin/{base}"),
        ),
        (format!("refs/heads/{base}"), base.to_owned()),
    ]
    .into_iter()
    .find(|(rev, _)| git.file_exists(OsStr::new(rev), SETUP_PATH))
    .map(|(_, name)| setup_label(&name))
}

// The private file's text comes back with the choice, so it is read once. Under recheck it is
// never opened, and HEAD and the base are looked at only when a private setup could be chosen.
fn choose(git: &Git) -> Result<(SetupSource, Option<Vec<u8>>), Failure> {
    let recheck = under_recheck();
    let path = private_file(git)?;
    let private = !recheck && path_exists(&path);
    let bytes = if private { fs::read(&path).ok() } else { None };
    let base = bytes.as_deref().and_then(private_base);
    let facts = SetupFacts {
        head: private && git.file_exists(OsStr::new(HEAD), SETUP_PATH),
        base: private && base.is_some_and(|base| on_base(git, &base).is_some()),
        private,
        recheck,
    };
    Ok((pick(facts), bytes))
}

// From the git object it is given, never the current folder, so every worktree finds the same file.
pub(crate) fn private_file(git: &Git) -> Result<PathBuf, Failure> {
    Ok(Repo::of(&git.common_dir()?).dir().join("setup.toml"))
}

// What `init --private` added, so that stopping takes away only that.
pub(crate) fn private_record_file(git: &Git) -> Result<PathBuf, Failure> {
    Ok(Repo::of(&git.common_dir()?).dir().join("private-init.json"))
}

// A private file that names no branch as its base counts as having no committed base; its
// problems are reported when it is loaded.
fn private_base(bytes: &[u8]) -> Option<BranchName> {
    let table = toml_table(bytes).ok()?;
    let flow = parse_baseline(&table).ok()?;
    BranchName::parse(flow.base())
}

fn no_setup(label: &str) -> Failure {
    Failure::usage(format!("no setup file at {label} (see docs/setup.md)"))
}

fn loaded(label: &str, bytes: &[u8], source: SetupSource) -> Result<Loaded, Failure> {
    let table = toml_table(bytes)
        .map_err(|why| Failure::usage(format!("{label} is not valid TOML: {why}")))?;
    let setup = read_setup(label, &table).map_err(Failure::usage)?;
    Ok(Loaded {
        setup,
        table,
        source,
        label: label.to_owned(),
    })
}
