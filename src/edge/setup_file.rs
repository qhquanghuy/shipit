#![expect(
    clippy::disallowed_methods,
    reason = "this module reads the private setup file and its record"
)]

use std::ffi::OsStr;
use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;

use toml::Table;

use crate::edge::check_env::under_recheck;
use crate::edge::git::Git;
use crate::edge::places::Repo;
use crate::edge::projectfiles::path_exists;
use crate::edge::records::{WriteNew, append_line, copy_new, write_text_atomic};
use crate::edge::slice_git::bytes_hash;
use crate::pure::base::BranchName;
use crate::pure::baseline::parse_baseline;
use crate::pure::failure::Failure;
use crate::pure::receipt::{Oid, SetupUsed};
use crate::pure::review::tool;
use crate::pure::setup::{HEAD, SETUP_PATH, Setup, read_setup, setup_label, toml_table};
use crate::pure::setup_record::{
    RECORD_LABEL, RecordedChange, SetupNow, change_line, kept_name, read_changes,
};
use crate::pure::setup_source::{
    Elsewhere, PRIVATE_LABEL, SetupFacts, SetupSource, elsewhere_hint, pick,
};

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
        (SetupSource::Committed, _) => Ok((load_committed_hinted(git, rev)?, None)),
        (SetupSource::Private, bytes) => {
            let bytes = bytes.ok_or_else(|| no_setup(PRIVATE_LABEL))?;
            let loaded = loaded(PRIVATE_LABEL, &bytes, SetupSource::Private)?;
            Ok((loaded, Some(bytes)))
        }
    }
}

pub(crate) fn private_hash(git: &Git, bytes: &[u8]) -> Result<Oid, Failure> {
    bytes_hash(git, bytes).map_err(|_why| Failure::usage(format!("cannot hash {PRIVATE_LABEL}")))
}

// For the readers: a private file is hashed, never loaded as a setup, and a committed project
// pays no hash.
pub(crate) fn setup_used(git: &Git) -> Result<SetupUsed, Failure> {
    Ok(match private_in_use(git)? {
        None => SetupUsed::Committed,
        Some(bytes) => SetupUsed::Private {
            setup: private_hash(git, &bytes)?,
        },
    })
}

// The record is read once per command; one that cannot be read is shown, never stops a reader.
pub(crate) fn setup_now(git: &Git) -> Result<SetupNow, Failure> {
    let used = setup_used(git)?;
    let record = match used {
        SetupUsed::Committed => None,
        SetupUsed::Private { .. } => Some(
            read_record(git).unwrap_or_else(|_why| Err("the record cannot be read".to_owned())),
        ),
    };
    Ok(SetupNow { used, record })
}

// The bytes of the private file when it is the setup in use; None when a committed one is.
pub(crate) fn private_in_use(git: &Git) -> Result<Option<Vec<u8>>, Failure> {
    match choose(git)? {
        (SetupSource::Committed, _) => Ok(None),
        (SetupSource::Private, bytes) => bytes.ok_or_else(|| no_setup(PRIVATE_LABEL)).map(Some),
    }
}

// Known before any load, so a reader can name the source of a setup that fails to load.
pub(crate) fn chosen(git: &Git) -> Result<SetupSource, Failure> {
    Ok(choose(git)?.0)
}

pub(crate) fn committed_at(git: &Git, rev: &OsStr) -> bool {
    git.file_exists(rev, SETUP_PATH)
}

pub(crate) fn has_setup(git: &Git, rev: &OsStr) -> bool {
    committed_at(git, rev) || chosen(git).is_ok_and(|source| source == SetupSource::Private)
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

// Only here, not in `load_committed`: `shipit recheck`, the rerun of `check` and
// `setup --changes` call that directly and so never read the private file for a hint. The file at
// the ref is read once, and the hint is looked for only when it is missing.
fn load_committed_hinted(git: &Git, rev: &OsStr) -> Result<Loaded, Failure> {
    committed_or(git, rev, |label| {
        if rev != OsStr::new(HEAD) {
            return no_setup(label);
        }
        match setup_hint(git) {
            Ok(Some(hint)) => Failure::usage(format!(
                "no setup file at {label} (see docs/setup.md); {hint}"
            )),
            Ok(None) => no_setup(label),
            Err(failure) => failure,
        }
    })
}

// The base is the private file's, else the current branch (a plain adoption merged on origin).
// CI is never told to bring a base up.
pub(crate) fn setup_hint(git: &Git) -> Result<Option<String>, Failure> {
    if under_recheck() {
        return Ok(None);
    }
    let private = private_file_base(git)?;
    let from_private = private.is_some();
    let Some(base) = private.or_else(|| {
        let branch = git.current_branch()?;
        BranchName::parse(&branch)
    }) else {
        return Ok(None);
    };
    let Some(at) = committed_elsewhere(git, &base) else {
        return Ok(None);
    };
    let main = git.main_top()?;
    let main = (from_private && main != git.top()).then_some(main);
    Ok(Some(elsewhere_hint(&base, at, main.as_deref())))
}

// Local first: then HEAD is another branch of this repository, and origin does not matter.
pub(crate) fn committed_elsewhere(git: &Git, base: &BranchName) -> Option<Elsewhere> {
    let on = |rev: String| committed_at(git, OsStr::new(&rev));
    if on(format!("refs/heads/{base}")) {
        Some(Elsewhere::Local)
    } else if on(format!("refs/remotes/origin/{base}")) {
        Some(Elsewhere::Origin)
    } else {
        None
    }
}

pub(crate) fn load_committed(git: &Git, rev: &OsStr) -> Result<Loaded, Failure> {
    committed_or(git, rev, no_setup)
}

fn committed_or(
    git: &Git,
    rev: &OsStr,
    missing: impl FnOnce(&str) -> Failure,
) -> Result<Loaded, Failure> {
    let label = setup_label(&rev.to_string_lossy());
    let bytes = git
        .show_file(rev, SETUP_PATH)
        .ok_or_else(|| missing(&label))?;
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

// Beside the private setup, so it moves with it on a stop.
pub(crate) fn setup_record_file(git: &Git) -> Result<PathBuf, Failure> {
    Ok(Repo::of(&git.common_dir()?)
        .dir()
        .join("setup-changes.jsonl"))
}

// A missing record is empty; the inner error names the line that is no change.
pub(crate) fn read_record(git: &Git) -> Result<Result<Vec<RecordedChange>, String>, Failure> {
    match fs::read_to_string(setup_record_file(git)?) {
        Ok(text) => Ok(read_changes(&text)),
        Err(why) if why.kind() == ErrorKind::NotFound => Ok(Ok(Vec::new())),
        Err(_why) => Err(Failure::usage(format!("cannot read {RECORD_LABEL}"))),
    }
}

pub(crate) fn unreadable_record(why: &str) -> Failure {
    Failure::usage(format!(
        ".git/shipit/setup-changes.jsonl {why}; fix that line by hand"
    ))
}

pub(crate) fn append_change(git: &Git, change: &RecordedChange) -> Result<(), Failure> {
    let line = change_line(change, &tool())
        .map_err(|why| Failure::usage(format!("cannot write the setup change line: {why}")))?;
    append_line(&setup_record_file(git)?, &line)
}

// Made only by `keep_unwritten`, so the private file is replaced only once the bytes ShipIt did not
// write in it are kept.
pub(crate) struct Kept {
    copy: Option<String>,
}

impl Kept {
    pub(crate) fn copy(&self) -> Option<&str> {
        self.copy.as_deref()
    }
}

// A copy already there has the same name, so the same bytes: it is never replaced.
pub(crate) fn keep_unwritten(
    git: &Git,
    changes: &[RecordedChange],
    (bytes, hash): (&[u8], &Oid),
) -> Result<Kept, Failure> {
    let Some(name) = kept_name(changes, hash) else {
        return Ok(Kept { copy: None });
    };
    let file = private_file(git)?;
    match copy_new(&file, &file.with_file_name(&name), bytes) {
        Ok(()) | Err(WriteNew::Exists) => Ok(Kept {
            copy: Some(format!(".git/shipit/{name}")),
        }),
        Err(WriteNew::Cannot(failure)) => Err(failure),
    }
}

pub(crate) fn replace_private(git: &Git, _kept: &Kept, text: &str) -> Result<(), Failure> {
    write_text_atomic(&private_file(git)?, text)
}

// The base the private file names, read also while a committed setup counts: it tells where the
// team setup was merged.
pub(crate) fn private_file_base(git: &Git) -> Result<Option<BranchName>, Failure> {
    Ok(fs::read(private_file(git)?)
        .ok()
        .as_deref()
        .and_then(private_base))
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
