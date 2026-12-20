#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "this is the module that reads and writes the goals, receipts and logbooks of the store"
)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read as _, Write as _};
use std::os::unix::fs::{FileExt as _, MetadataExt as _};
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

use crate::edge::clock::now_utc;
use crate::edge::files::read_text;
use crate::edge::store::versions;
use crate::pure::agent_ledger::{MAKERS_LOG, goal_sessions, recorded_agents, session_goals};
use crate::pure::block::toml_block;
use crate::pure::complete::Findings;
use crate::pure::failure::Failure;
use crate::pure::goal::{DoneWhen, GoalName, QualifiedDoneWhen, goal_item_texts};
use crate::pure::goal_pick::roadmap_version;
use crate::pure::logbook::{self, Entry, Event, Logged, read_entries};
use crate::pure::messages::{FILE_PROBLEM, NO_BLOCK, NOT_TOML, say};
use crate::pure::metric::{KeptMetrics, MetricName, parse_kept};
use crate::pure::receipt::{Oid, json_values};
use crate::pure::review::{ReceiptKind, stored_findings, tool};
use crate::pure::roadmap::{Element, Roadmap, Slice, SliceName, parse_roadmap};
use crate::pure::rules::invalid;
use crate::pure::run_record::{
    Fold, RunLine, Scope, Span, Who, open_spans, read_runs, read_sessions, run_line,
    session_goals_of, session_role, split, to_fold,
};
use crate::pure::setup::toml_table;
use crate::pure::store_path::OwnerFile;

const SLICES: &str = "## Slices";

pub(crate) fn store_dir(common: &Path) -> PathBuf {
    common.join("shipit")
}

pub(crate) fn goal_dir(store: &Path, goal: &GoalName) -> PathBuf {
    store.join("goals").join(goal.to_string())
}

pub(crate) fn logbook_path(store: &Path, goal: &GoalName) -> PathBuf {
    goal_dir(store, goal).join("logbook.jsonl")
}

pub(crate) fn coverage_record_path(store: &Path, tree: &Oid) -> PathBuf {
    store
        .join("receipts")
        .join("coverage")
        .join(format!("{tree}.json"))
}

pub(crate) fn metric_record_path(store: &Path, tree: &Oid, name: &MetricName) -> PathBuf {
    store
        .join("receipts")
        .join("metric")
        .join(tree.to_string())
        .join(format!("{name}.json"))
}

// Every metric record of the store; one that cannot be read is skipped.
pub(crate) fn metric_records(store: &Path) -> Vec<Value> {
    let Ok(trees) = fs::read_dir(store.join("receipts").join("metric")) else {
        return Vec::new();
    };
    trees
        .filter_map(Result::ok)
        .filter_map(|tree| fs::read_dir(tree.path()).ok())
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|file| json_values(&fs::read(file.path()).ok()?))
        .filter_map(|docs| match <[Value; 1]>::try_from(docs) {
            Ok([doc]) => Some(doc),
            Err(_several) => None,
        })
        .collect()
}

// The kept metrics files: the goal each is named for, and its text when it can be read.
pub(crate) fn kept_files(store: &Path) -> Vec<(GoalName, Option<String>)> {
    let Ok(files) = fs::read_dir(store.join("metrics")) else {
        return Vec::new();
    };
    let mut kept: Vec<(GoalName, Option<String>)> = files
        .filter_map(Result::ok)
        .filter_map(|file| {
            let name = file.file_name().into_string().ok()?;
            let goal = GoalName::parse(name.strip_suffix(".toml")?)?;
            Some((goal, fs::read_to_string(file.path()).ok()))
        })
        .collect();
    kept.sort_by(|a, b| a.0.cmp(&b.0));
    kept
}

// The kept metrics of the completed goals, and the goals whose file is not a metrics file.
pub(crate) fn kept_metrics(store: &Path) -> (Vec<KeptMetrics>, Vec<GoalName>) {
    let mut kept = Vec::new();
    let mut skipped = Vec::new();
    for (goal, text) in kept_files(store) {
        let parsed = text
            .and_then(|text| toml_table(text.as_bytes()).ok())
            .and_then(|table| parse_kept(goal.clone(), &table));
        match parsed {
            Some(found) => kept.push(found),
            None => skipped.push(goal),
        }
    }
    (kept, skipped)
}

// The receipt file of a kind and a key; None when it is missing or is not one document.
pub(crate) fn receipt_doc(store: &Path, kind: &str, key: &str) -> Option<Value> {
    let docs = json_values(
        &fs::read(receipt_path(
            store,
            ReceiptKind::parse(kind)?,
            &Oid::parse(key)?,
        ))
        .ok()?,
    )?;
    <[Value; 1]>::try_from(docs).ok().map(|[doc]| doc)
}

pub(crate) fn metrics_path(store: &Path, goal: &GoalName) -> PathBuf {
    store.join("metrics").join(format!("{goal}.toml"))
}

pub(crate) fn exists(path: &Path) -> bool {
    fs::metadata(path).is_ok()
}

pub(crate) fn build_plan_path(store: &Path, goal: &GoalName, slice: &SliceName) -> PathBuf {
    goal_dir(store, goal)
        .join("slices")
        .join(slice.to_string())
        .join("build-plan.md")
}

// Reviews of work are keyed by the patch id and kept apart by kind; the others by their own key.
pub(crate) fn receipt_path(store: &Path, kind: ReceiptKind, key: &Oid) -> PathBuf {
    let receipts = store.join("receipts");
    match kind {
        ReceiptKind::PlanReview | ReceiptKind::TestDrive => {
            receipts.join(kind.name()).join(format!("{key}.json"))
        }
        ReceiptKind::InformedReview | ReceiptKind::SecondOpinion => receipts
            .join("review")
            .join(key.to_string())
            .join(format!("{}.json", kind.name())),
    }
}

// The folders of `goals/` that are goal names; a missing store has none.
pub(crate) fn goal_names(store: &Path) -> Vec<GoalName> {
    let Ok(entries) = fs::read_dir(store.join("goals")) else {
        return Vec::new();
    };
    let mut names: Vec<GoalName> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| GoalName::parse(entry.file_name().to_str()?))
        .collect();
    names.sort();
    names
}

pub(crate) fn newest_roadmap(store: &Path, goal: &GoalName) -> Result<PathBuf, Failure> {
    let dir = goal_dir(store, goal);
    if fs::metadata(&dir).is_err() {
        return Err(Failure::usage(format!(
            "no goal named \"{goal}\" in the store"
        )));
    }
    let newest = fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|entry| roadmap_version(entry.file_name().to_str()?))
        .max();
    newest
        .map(|version| dir.join(format!("roadmap.v{version}.md")))
        .ok_or_else(|| Failure::usage(format!("no roadmap in {}", dir.display())))
}

// The newest `roadmap.vN.md` of the goal, which must name the goal it is filed under.
// A goal that one slice meets stores no roadmap, so with none the goal is that one slice; a goal
// with no readable done-when items keeps the missing roadmap's error.
pub(crate) fn load_goal(common: &Path, goal: &GoalName) -> Result<Roadmap, Failure> {
    let store = store_dir(common);
    let path = match newest_roadmap(&store, goal) {
        Ok(path) => path,
        Err(failure) => return one_slice(&store, goal).ok_or(failure),
    };
    let label = path.display().to_string();
    let text = read_text(&path)?;
    let block = match toml_block(&text, SLICES) {
        Ok(Some(block)) => block,
        Ok(None) => {
            return Err(Failure::usage(say(
                NO_BLOCK,
                &[("file", &label), ("heading", &SLICES)],
            )));
        }
        Err(why) => {
            return Err(Failure::usage(say(
                FILE_PROBLEM,
                &[("file", &label), ("why", &why)],
            )));
        }
    };
    let table = toml_table(block.as_bytes())
        .map_err(|why| Failure::usage(say(NOT_TOML, &[("file", &label), ("why", &why)])))?;
    let roadmap =
        parse_roadmap(&table).map_err(|problems| Failure::usage(invalid(&label, &problems)))?;
    if roadmap.goal != *goal {
        return Err(Failure::usage(format!(
            "{label}: goal \"{}\" does not match its folder \"{goal}\"",
            roadmap.goal
        )));
    }
    Ok(roadmap)
}

fn one_slice(store: &Path, goal: &GoalName) -> Option<Roadmap> {
    let (_version, items) = newest_goal_items(store, goal).ok()??;
    let name = SliceName::parse(&goal.to_string())?;
    let meets = items
        .into_iter()
        .map(|(id, _text)| QualifiedDoneWhen::of(goal, id))
        .collect();
    Some(Roadmap {
        goal: goal.clone(),
        elements: vec![Element::Slice(Slice {
            name,
            after: Vec::new(),
            meets,
            owns: Vec::new(),
            test_drive: false,
            split_into: Vec::new(),
        })],
    })
}

pub(crate) fn goal_text_of(store: &Path, goal: &GoalName, version: u64) -> Result<String, String> {
    let parts = [
        "goals".to_owned(),
        goal.to_string(),
        OwnerFile::Goal.name(version),
    ];
    read_store_text(store, &parts).map_err(|_why| format!("goal v{version} cannot be read"))
}

pub(crate) type GoalItems = (u64, Vec<(DoneWhen, String)>);

// The newest goal version of the store and the line of each of its done-when items; none when the
// store holds no goal version. A version that cannot be read is an error, never a skipped item.
pub(crate) fn newest_goal_items(
    store: &Path,
    goal: &GoalName,
) -> Result<Option<GoalItems>, String> {
    let Some(version) = versions(store, goal, OwnerFile::Goal).last().copied() else {
        return Ok(None);
    };
    let text = goal_text_of(store, goal, version)?;
    let items =
        goal_item_texts(&text).map_err(|why| format!("goal v{version} cannot be read: {why}"))?;
    Ok(Some((version, items)))
}

// Every goal of the store with its newest roadmap, by goal name.
pub(crate) fn load_goals(common: &Path) -> Result<Vec<(GoalName, Roadmap)>, Failure> {
    let names = goal_names(&store_dir(common));
    if names.is_empty() {
        return Err(Failure::usage("no goal in the store"));
    }
    names
        .into_iter()
        .map(|goal| load_goal(common, &goal).map(|roadmap| (goal, roadmap)))
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum WriteNew {
    Exists,
    Cannot(Failure),
}

fn cannot_write_in(dir: &Path) -> Failure {
    Failure::usage(format!("cannot write in {}", dir.display()))
}

// A temporary file in the final folder is hard-linked to the final name, which fails when the
// name is taken, a dangling link included: what is there is never replaced.
fn link_new(path: &Path, bytes: &[u8]) -> Result<(), WriteNew> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let cannot = || WriteNew::Cannot(cannot_write_in(dir));
    let temporary = write_temporary(dir, bytes).map_err(|_why| cannot())?;
    let linked = fs::hard_link(&temporary, path);
    fs::remove_file(&temporary).ok();
    match linked {
        Ok(()) => Ok(()),
        Err(why) if why.kind() == ErrorKind::AlreadyExists => Err(WriteNew::Exists),
        Err(_why) => Err(cannot()),
    }
}

pub(crate) fn write_new(path: &Path, value: &impl Serialize) -> Result<(), WriteNew> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let mut text =
        serde_json::to_vec_pretty(value).map_err(|_why| WriteNew::Cannot(cannot_write_in(dir)))?;
    text.push(b'\n');
    link_new(path, &text)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Put {
    New,
    Replace,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Written {
    Stored(PathBuf),
    Replaced(PathBuf),
}

fn not_in_store(path: &Path) -> Failure {
    Failure::no(format!("{} is not in the store", path.display()))
}

// One level of the way into the store: a real folder. A writer makes a missing one, with
// `create_dir`, which never follows a link at the new name (`create_dir_all` would); a reader
// finds a missing one refused and creates nothing.
fn level_is_folder(level: &Path, file: &Path, make: bool, home: &str) -> Result<(), Failure> {
    match fs::symlink_metadata(level) {
        Ok(found) if found.file_type().is_symlink() => Err(link_refused_in(level, home)),
        Ok(found) if found.is_dir() => Ok(()),
        Ok(_other) if make => Err(cannot_write_in(level)),
        Ok(_other) => Err(not_in_store(file)),
        Err(why) if why.kind() == ErrorKind::NotFound && make => {
            fs::create_dir(level).map_err(|_why| cannot_write_in(level))
        }
        Err(why) if why.kind() == ErrorKind::NotFound => Err(not_in_store(file)),
        Err(_why) if make => Err(cannot_write_in(level)),
        Err(_why) => Err(Failure::usage(format!("cannot read {}", level.display()))),
    }
}

fn link_refused(path: &Path) -> Failure {
    link_refused_in(path, "the store")
}

fn link_refused_in(path: &Path, home: &str) -> Failure {
    Failure::usage(format!(
        "{} is a symbolic link; {home} holds no links",
        path.display()
    ))
}

// Every level from the store down to the folder of the file is a real folder; the folder and the
// path of the file are returned.
fn walk(
    store: &Path,
    parts: &[String],
    make: bool,
    home: &str,
) -> Result<(PathBuf, PathBuf), Failure> {
    let (name, folders) = parts
        .split_last()
        .ok_or_else(|| Failure::usage("nothing to put"))?;
    let file = parts
        .iter()
        .fold(store.to_path_buf(), |dir, part| dir.join(part));
    let mut dir = store.to_path_buf();
    level_is_folder(&dir, &file, make, home)?;
    for part in folders {
        dir.push(part);
        level_is_folder(&dir, &file, make, home)?;
    }
    let path = dir.join(name);
    Ok((dir, path))
}

// The text goes at `parts` below the store, every level a real folder from the store down. A new
// file is never put over a name; a replacing put swaps the whole file with a rename.
pub(crate) fn put_text(
    store: &Path,
    parts: &[String],
    text: &str,
    how: Put,
) -> Result<Written, Failure> {
    let (dir, path) = walk(store, parts, true, "the store")?;
    let taken = match fs::symlink_metadata(&path) {
        Ok(found) if found.file_type().is_symlink() => return Err(link_refused(&path)),
        Ok(_other) => true,
        Err(why) if why.kind() == ErrorKind::NotFound => false,
        Err(_why) => return Err(cannot_write_in(&dir)),
    };
    match (how, taken) {
        (Put::Replace, true) => {
            let temporary =
                write_temporary(&dir, text.as_bytes()).map_err(|_why| cannot_write_in(&dir))?;
            fs::rename(&temporary, &path).map_err(|_why| {
                fs::remove_file(&temporary).ok();
                cannot_write_in(&dir)
            })?;
            Ok(Written::Replaced(path))
        }
        (Put::New | Put::Replace, _) => match link_new(&path, text.as_bytes()) {
            Ok(()) => Ok(Written::Stored(path)),
            Err(WriteNew::Exists) => Err(Failure::no(format!(
                "{} exists; a store file is never replaced",
                path.display()
            ))),
            Err(WriteNew::Cannot(failure)) => Err(failure),
        },
    }
}

// The text of the file at `parts` below the store; a link anywhere on the way, the file's own
// name included, is refused, and nothing is made.
pub(crate) fn read_store_text(store: &Path, parts: &[String]) -> Result<String, Failure> {
    let (_dir, path) = walk(store, parts, false, "the store")?;
    match fs::symlink_metadata(&path) {
        Ok(found) if found.file_type().is_symlink() => Err(link_refused(&path)),
        Ok(found) if found.is_file() => read_text(&path),
        Ok(_other) => Err(not_in_store(&path)),
        Err(why) if why.kind() == ErrorKind::NotFound => Err(not_in_store(&path)),
        Err(_why) => Err(Failure::usage(format!("cannot read {}", path.display()))),
    }
}

// A copy for a reader goes at `parts` below `top`, every level a real folder and made when
// missing. Its folder and the one above it get a `.gitignore` of one line `*` when they have
// none, and an earlier copy is replaced whole with a rename. Returns the path of the copy.
pub(crate) fn copy_text(top: &Path, parts: &[String], text: &str) -> Result<PathBuf, Failure> {
    let (dir, path) = walk(top, parts, true, "the drafts folder")?;
    for folder in dir.ancestors().take(2) {
        match link_new(&folder.join(".gitignore"), b"*\n") {
            Ok(()) | Err(WriteNew::Exists) => {}
            Err(WriteNew::Cannot(failure)) => return Err(failure),
        }
    }
    write_text_atomic(&path, text)?;
    Ok(path)
}

// The text under a name no other writer uses, in the folder it is meant for; a stale file of a
// crashed run is skipped, never reused.
fn write_temporary(dir: &Path, text: &[u8]) -> std::io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let (temporary, mut file) = (0_u32..)
        .find_map(|n| {
            let temporary = dir.join(format!(".tmp.{}.{n}", std::process::id()));
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary)
            {
                Ok(file) => Some(Ok((temporary, file))),
                Err(why) if why.kind() == ErrorKind::AlreadyExists => None,
                Err(why) => Some(Err(why)),
            }
        })
        .ok_or_else(|| std::io::Error::from(ErrorKind::AlreadyExists))??;
    let written = file.write_all(text).and_then(|()| file.flush());
    drop(file);
    if let Err(why) = written {
        fs::remove_file(&temporary).ok();
        return Err(why);
    }
    Ok(temporary)
}

// A reader sees the old text or the whole new text.
pub(crate) fn write_text_atomic(path: &Path, text: &str) -> Result<(), Failure> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let cannot = || Failure::usage(format!("cannot write in {}", dir.display()));
    let temporary = write_temporary(dir, text.as_bytes()).map_err(|_why| cannot())?;
    fs::rename(&temporary, path).map_err(|_why| {
        fs::remove_file(&temporary).ok();
        cannot()
    })
}

pub(crate) fn remove_goal(store: &Path, goal: &GoalName) -> Result<(), Failure> {
    let dir = goal_dir(store, goal);
    fs::remove_dir_all(&dir)
        .map_err(|_why| Failure::usage(format!("cannot delete {}", dir.display())))
}

pub(crate) fn remove_kept(store: &Path, goal: &GoalName) -> Result<(), Failure> {
    let path = metrics_path(store, goal);
    fs::remove_file(&path)
        .map_err(|_why| Failure::usage(format!("cannot delete {}", path.display())))
}

// The mark of a used goal name, left when no metrics file keeps it: empty, since its name is all it
// says.
pub(crate) fn used_path(store: &Path, goal: &GoalName) -> PathBuf {
    store.join("used").join(goal.to_string())
}

pub(crate) fn mark_used(store: &Path, goal: &GoalName) -> Result<(), Failure> {
    let path = used_path(store, goal);
    let dir = store.join("used");
    fs::create_dir_all(&dir)
        .map_err(|_why| Failure::usage(format!("cannot write in {}", dir.display())))?;
    write_text_atomic(&path, "")
}

// A goal without a logbook yet has an empty one.
fn logbook_text(store: &Path, goal: &GoalName) -> Result<String, Failure> {
    let path = logbook_path(store, goal);
    let shown = path.display();
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(why) if why.kind() == ErrorKind::NotFound => return Ok(String::new()),
        Err(_why) => return Err(Failure::usage(format!("cannot read {shown}"))),
    };
    String::from_utf8(bytes)
        .map_err(|_why| Failure::usage(format!("logbook {shown} is not UTF-8 text")))
}

// A damaged line stops the reader, naming it.
fn unreadable_line(path: &Path, why: &str) -> Failure {
    Failure::usage(format!(
        "logbook {} {why}; fix that line by hand",
        path.display()
    ))
}

pub(crate) fn read_logbook(store: &Path, goal: &GoalName) -> Result<Vec<Logged>, Failure> {
    read_entries(&logbook_text(store, goal)?)
        .map_err(|why| unreadable_line(&logbook_path(store, goal), &why))
}

// The entries, and a warning when a last line cut short was left out.
pub(crate) fn read_logbook_noting(
    store: &Path,
    goal: &GoalName,
) -> Result<(Vec<Logged>, Option<String>), Failure> {
    let path = logbook_path(store, goal);
    let (events, ignored) = logbook::read_noting(&logbook_text(store, goal)?)
        .map_err(|why| unreadable_line(&path, &why))?;
    let entries = events
        .into_iter()
        .filter_map(|event| match event {
            Event::Logged(logged) => Some(logged),
            Event::Stored(_) => None,
        })
        .collect();
    let warning = ignored.map(|line| {
        format!(
            "logbook {} line {line} is cut short (a write that stopped): it is ignored, and the next entry removes it",
            path.display()
        )
    });
    Ok((entries, warning))
}

pub(crate) fn read_history(store: &Path, goal: &GoalName) -> Result<Vec<Event>, Failure> {
    logbook::read_history(&logbook_text(store, goal)?)
        .map_err(|why| unreadable_line(&logbook_path(store, goal), &why))
}

pub(crate) fn runs_path(store: &Path, goal: &GoalName) -> PathBuf {
    goal_dir(store, goal).join("runs.jsonl")
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum RunNotRecorded {
    // The goal was completed: its folder is gone and its metrics are kept.
    Completed,
    NotInStore,
    Write(String),
}

// A run is told to a goal that is in the store, and no folder is made for one that is not.
pub(crate) fn append_run(store: &Path, goal: &GoalName, line: &str) -> Result<(), RunNotRecorded> {
    if !fs::metadata(goal_dir(store, goal)).is_ok_and(|found| found.is_dir()) {
        return Err(if exists(&metrics_path(store, goal)) {
            RunNotRecorded::Completed
        } else {
            RunNotRecorded::NotInStore
        });
    }
    append_line(&runs_path(store, goal), line)
        .map_err(|failure| RunNotRecorded::Write(failure.message))
}

pub(crate) fn sessions_path(store: &Path) -> PathBuf {
    store.join("sessions.jsonl")
}

// A session is noted only in a store that is there: the hook never makes the folder for it.
pub(crate) fn append_session(store: &Path, line: &str) -> Result<(), String> {
    if !fs::metadata(store).is_ok_and(|found| found.is_dir()) {
        return Ok(());
    }
    append_line(&sessions_path(store), line).map_err(|failure| failure.message)
}

// A transcript as bytes, so that a byte that is not UTF-8 loses one line and not the file; None
// when it is not there, is a folder or cannot be read.
pub(crate) fn transcript_bytes(path: &Path) -> Option<Vec<u8>> {
    fs::read(path).ok()
}

// The transcripts of the agents of a session: `agent-<id>.jsonl` files, links included, by id.
pub(crate) fn agent_transcripts(dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<(String, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let id = name.strip_prefix("agent-")?.strip_suffix(".jsonl")?;
            fs::metadata(entry.path())
                .is_ok_and(|kind| kind.is_file())
                .then(|| (id.to_owned(), entry.path()))
        })
        .collect();
    found.sort();
    found
}

// The time each slice of these goals was open; a goal with no logbook has no span.
pub(crate) fn spans_of(
    store: &Path,
    goals: &BTreeSet<GoalName>,
) -> BTreeMap<GoalName, BTreeMap<SliceName, Span>> {
    goals
        .iter()
        .map(|goal| {
            let book = read_text(&logbook_path(store, goal)).unwrap_or_default();
            (goal.clone(), open_spans(&book))
        })
        .collect()
}

pub(crate) enum SessionRuns {
    // The transcript cannot be read.
    Unreadable,
    // The transcript and the transcripts of its agents have no line.
    Empty,
    // One line for each goal the session names that is in the store, and for each it names that
    // is not: the caller tells the two apart when it writes.
    Runs(Vec<(GoalName, RunLine)>),
}

// What a session came to: its own transcript and those of its agents that have no record of their
// own (their cost is the lead's work), each turn on its slice or shared among the slices open
// then.
pub(crate) fn session_runs(
    store: &Path,
    session: &str,
    transcript: &Path,
    record: &str,
    time: &str,
) -> SessionRuns {
    let Some(bytes) = transcript_bytes(transcript) else {
        return SessionRuns::Unreadable;
    };
    let mut fold = Fold::new(session, Scope::Session);
    fold.feed(&bytes);
    drop(bytes);
    let own = recorded_agents(record);
    if let Some(folder) = transcript.parent() {
        let agents = agent_transcripts(&folder.join(session).join("subagents"));
        for (_id, path) in agents.iter().filter(|(id, _path)| !own.contains(id)) {
            match transcript_bytes(path) {
                Some(bytes) => fold.feed(&bytes),
                None => fold.lost_file(),
            }
        }
    }
    let used = fold.finish();
    if used.lines == 0 {
        return SessionRuns::Empty;
    }
    let named = session_goals(record, session);
    let in_store: BTreeSet<GoalName> = goal_names(store).into_iter().collect();
    let goals = session_goals_of(&named, &used.turns, &in_store);
    let spans = spans_of(store, &goals);
    let missing: BTreeSet<GoalName> = named
        .iter()
        .filter_map(|name| GoalName::parse(name))
        .filter(|goal| !in_store.contains(goal))
        .collect();
    let tool = tool();
    let lines = goals
        .iter()
        .chain(&missing)
        .map(|goal| {
            let (role, slice) = session_role(&used.turns, goal);
            let (take, shares) = if slice.is_some() {
                (None, BTreeMap::new())
            } else {
                let (take, shares) = split(&used, goal, &goals, &spans);
                (Some(take), shares)
            };
            let who = Who {
                session: session.to_owned(),
                agent: None,
                role: role.to_owned(),
                label: None,
                goal: goal.clone(),
                slice,
            };
            (
                goal.clone(),
                run_line(&used, who, take, shares, time, &tool),
            )
        })
        .collect();
    SessionRuns::Runs(lines)
}

// The file's change time in whole seconds since 1970; None when it is not there.
pub(crate) fn changed_at(path: &Path) -> Option<i64> {
    fs::metadata(path).ok().map(|found| found.mtime())
}

// The run records of an open goal: its file, and a line folded now for each session that names it
// and has not ended (or whose end was never told). The folded lines are not written.
pub(crate) fn goal_runs(common: &Path, store: &Path, goal: &GoalName) -> Vec<RunLine> {
    let mut runs = read_runs(&read_text(&runs_path(store, goal)).unwrap_or_default());
    let sessions = read_sessions(&read_text(&sessions_path(store)).unwrap_or_default());
    let record = read_text(&common.join(MAKERS_LOG)).unwrap_or_default();
    let naming = goal_sessions(&record, &goal.to_string());
    let chosen = to_fold(
        &sessions,
        |session| naming.contains(session),
        &runs,
        changed_at,
        goal,
    );
    let time = now_utc();
    for (session, transcript) in chosen {
        if let SessionRuns::Runs(lines) = session_runs(store, &session, &transcript, &record, &time)
        {
            runs.extend(
                lines
                    .into_iter()
                    .filter(|(on, _line)| on == goal)
                    .map(|(_on, line)| line),
            );
        }
    }
    runs
}

// The findings of the receipts a logbook names, by (kind, key): those of its reviews and test
// drives, and those its known issues came from.
pub(crate) fn receipt_findings(store: &Path, entries: &[Logged]) -> Findings {
    let mut found = Findings::new();
    for logged in entries {
        let (Entry::Receipt { kind, key, .. } | Entry::KnownIssue { kind, key, .. }) =
            &logged.entry
        else {
            continue;
        };
        if let Some(all) = receipt_doc(store, kind, key)
            .as_ref()
            .and_then(stored_findings)
        {
            found.insert((kind.clone(), key.clone()), all);
        }
    }
    found
}

// What a file that ends in no newline needs before the next line: a whole last line gets its
// newline, and a line cut short by a crash is dropped, or the new line would join it.
fn tidy_tail(file: &mut File, len: u64) -> Result<&'static str, std::io::Error> {
    let mut last = *b"\n";
    if len == 0
        || file
            .read_exact_at(&mut last, len.saturating_sub(1))
            .is_err()
        || last == *b"\n"
    {
        return Ok("");
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    let start = bytes
        .iter()
        .rposition(|byte| *byte == b'\n')
        .map_or(0, |at| at + 1);
    let tail = bytes.get(start..).unwrap_or_default();
    if serde_json::from_slice::<Value>(tail).is_ok() {
        return Ok("\n");
    }
    file.set_len(u64::try_from(start).unwrap_or(len))?;
    Ok("")
}

// One write of the whole line, so that lines of parallel writers never interleave.
pub(crate) fn append_line(path: &Path, text: &str) -> Result<(), Failure> {
    let cannot = || Failure::usage(format!("cannot append to {}", path.display()));
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|_why| cannot())?;
    }
    let mut file = OpenOptions::new()
        .read(true)
        .append(true)
        .create(true)
        .open(path)
        .map_err(|_why| cannot())?;
    let len = file.metadata().map_err(|_why| cannot())?.len();
    let lead = tidy_tail(&mut file, len).map_err(|_why| cannot())?;
    file.write_all(format!("{lead}{text}").as_bytes())
        .map_err(|_why| cannot())
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::edge::testing::scratch;
    use crate::pure::goal::parse_done_when;

    #[test]
    fn write_new_never_replaces_a_file() {
        let dir = scratch("write-new");
        let path = dir.join("a").join("x.json");
        assert_eq!(write_new(&path, &1), Ok(()));
        assert_eq!(write_new(&path, &2), Err(WriteNew::Exists));
        assert_eq!(fs::read_to_string(&path).expect("reads"), "1\n");
        let left: Vec<_> = fs::read_dir(path.parent().expect("a folder"))
            .expect("lists")
            .map(|entry| entry.expect("an entry").file_name())
            .collect();
        assert_eq!(left, ["x.json"]);
        fs::remove_dir_all(&dir).ok();
    }

    proptest! {
        #[test]
        fn append_line_never_joins_a_line_cut_short_to_the_new_one(
            whole in proptest::collection::vec(0..100_u32, 0..4),
            tail in 0..3_u8,
        ) {
            let dir = scratch("append-cut");
            let path = dir.join("logbook.jsonl");
            let kept = whole
                .iter()
                .map(|n| format!("{{\"n\":{n}}}\n"))
                .collect::<Vec<_>>()
                .concat();
            let mut text = kept.clone();
            text.push_str(match tail {
                0 => "",
                1 => "{\"n\":7}",
                _ => "{\"slice\":",
            });
            fs::write(&path, &text).expect("writes");
            append_line(&path, "{\"n\":9}\n").expect("appends");
            let read = fs::read_to_string(&path).expect("reads");
            let want = if tail == 1 {
                format!("{kept}{{\"n\":7}}\n{{\"n\":9}}\n")
            } else {
                format!("{kept}{{\"n\":9}}\n")
            };
            prop_assert_eq!(read, want);
            fs::remove_dir_all(&dir).ok();
        }
    }

    #[test]
    fn append_line_keeps_earlier_bytes() {
        let dir = scratch("append");
        let path = dir.join("goals").join("g").join("logbook.jsonl");
        append_line(&path, "one\n").expect("appends");
        append_line(&path, "two\n").expect("appends");
        assert_eq!(fs::read_to_string(&path).expect("reads"), "one\ntwo\n");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_newest_roadmap_version_is_read_and_a_missing_goal_is_named() {
        let store = scratch("newest");
        let goal = GoalName::parse("demo").expect("a goal name");
        assert_eq!(
            newest_roadmap(&store, &goal),
            Err(Failure::usage("no goal named \"demo\" in the store"))
        );
        let dir = goal_dir(&store, &goal);
        fs::create_dir_all(&dir).expect("makes the goal");
        assert_eq!(goal_names(&store), vec![goal.clone()]);
        assert!(newest_roadmap(&store, &goal).is_err());
        for name in ["roadmap.v2.md", "roadmap.v10.md", "roadmap.v3.txt"] {
            fs::write(dir.join(name), "x").expect("writes");
        }
        assert_eq!(
            newest_roadmap(&store, &goal),
            Ok(dir.join("roadmap.v10.md"))
        );
        fs::remove_dir_all(&store).ok();
    }

    fn parts(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    fn tmp_files(dir: &Path) -> Vec<String> {
        fs::read_dir(dir)
            .expect("lists")
            .filter_map(Result::ok)
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| name.starts_with(".tmp."))
            .collect()
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            cases: 16,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_put_never_replaces_a_name_and_leaves_no_temporary_file(
            first in "[a-z ]{0,12}",
            second in "[a-z ]{0,12}",
        ) {
            let store = scratch("put-new");
            let way = parts(&["goals", "g", "slices", "a", "reviews", "round-1", "review.md"]);
            let path = store.join("goals/g/slices/a/reviews/round-1/review.md");
            prop_assert_eq!(
                put_text(&store, &way, &first, Put::New),
                Ok(Written::Stored(path.clone()))
            );
            let taken = Failure::no(format!("{} exists; a store file is never replaced", path.display()));
            prop_assert_eq!(put_text(&store, &way, &second, Put::New), Err(taken));
            prop_assert_eq!(fs::read_to_string(&path).expect("reads"), first);
            let dangling = path.with_file_name("other.md");
            std::os::unix::fs::symlink(store.join("nowhere"), &dangling).expect("links");
            let way = parts(&["goals", "g", "slices", "a", "reviews", "round-1", "other.md"]);
            prop_assert!(put_text(&store, &way, &second, Put::New).is_err());
            prop_assert!(!store.join("nowhere").exists());
            prop_assert!(tmp_files(path.parent().expect("a folder")).is_empty());
            fs::remove_dir_all(&store).ok();
        }

        #[test]
        fn a_replacing_put_swaps_the_whole_file_and_never_follows_a_link(
            first in "[a-z ]{0,12}",
            second in "[a-z ]{0,12}",
        ) {
            let store = scratch("put-replace");
            let way = parts(&["goals", "g", "slices", "a", "build-plan.md"]);
            let path = store.join("goals/g/slices/a/build-plan.md");
            prop_assert_eq!(
                put_text(&store, &way, &first, Put::Replace),
                Ok(Written::Stored(path.clone()))
            );
            prop_assert_eq!(
                put_text(&store, &way, &second, Put::Replace),
                Ok(Written::Replaced(path.clone()))
            );
            prop_assert_eq!(fs::read_to_string(&path).expect("reads"), second);
            prop_assert!(tmp_files(path.parent().expect("a folder")).is_empty());
            let target = store.join("target.txt");
            fs::write(&target, "kept").expect("writes");
            let linked = path.with_file_name("plan-review.md");
            std::os::unix::fs::symlink(&target, &linked).expect("links");
            let way = parts(&["goals", "g", "slices", "a", "plan-review.md"]);
            prop_assert_eq!(
                put_text(&store, &way, &first, Put::Replace),
                Err(link_refused(&linked))
            );
            prop_assert_eq!(fs::read_to_string(&target).expect("reads"), "kept");
            fs::remove_dir_all(&store).ok();
        }

        #[test]
        fn a_goal_with_no_roadmap_is_one_slice_named_after_it(
            items in proptest::collection::btree_set(1_u64..50, 1..6),
        ) {
            let common = scratch("one-slice");
            let store = store_dir(&common);
            let goal = GoalName::parse("solo").expect("a goal name");
            let dir = goal_dir(&store, &goal);
            fs::create_dir_all(&dir).expect("makes the goal");
            let goal_file = |numbers: &[u64]| {
                numbers
                    .iter()
                    .fold("## Done-when\n\n".to_owned(), |text, n| format!("{text}{n}. item {n}\n"))
            };
            let one = |numbers: &[u64]| Roadmap {
                goal: goal.clone(),
                elements: vec![Element::Slice(Slice {
                    name: SliceName::parse("solo").expect("a slice name"),
                    after: vec![],
                    meets: numbers
                        .iter()
                        .map(|n| QualifiedDoneWhen::of(&goal, parse_done_when(&format!("DW{n}")).expect("an id")))
                        .collect(),
                    owns: vec![],
                    test_drive: false,
                    split_into: vec![],
                })],
            };
            fs::write(dir.join("goal.v1.md"), goal_file(&[])).expect("writes");
            prop_assert_eq!(
                load_goal(&common, &goal),
                Err(Failure::usage(format!("no roadmap in {}", dir.display())))
            );
            let first: Vec<u64> = items.into_iter().collect();
            fs::write(dir.join("goal.v1.md"), goal_file(&first)).expect("writes");
            prop_assert_eq!(load_goal(&common, &goal), Ok(one(&first)));
            let second: Vec<u64> = first.iter().copied().chain([50]).collect();
            fs::write(dir.join("goal.v2.md"), goal_file(&second)).expect("writes");
            prop_assert_eq!(load_goal(&common, &goal), Ok(one(&second)));
            let roadmap = include_str!("../../tests/fixtures/roadmap.md")
                .replace("goal = \"demo\"", "goal = \"solo\"");
            fs::write(dir.join("roadmap.v1.md"), roadmap).expect("writes");
            let slices: Vec<String> = load_goal(&common, &goal)
                .expect("reads the roadmap")
                .elements
                .iter()
                .filter_map(|element| match element {
                    Element::Slice(slice) => Some(slice.name.to_string()),
                    Element::Proof(_) => None,
                })
                .collect();
            prop_assert_eq!(slices, ["alpha", "beta", "gamma"]);
            fs::remove_dir_all(&common).ok();
        }
    }

    #[test]
    fn a_link_on_the_way_into_the_store_is_refused() {
        let way = parts(&[
            "goals",
            "g",
            "slices",
            "a",
            "reviews",
            "round-1",
            "review.md",
        ]);
        for at in 0..=6 {
            let root = scratch(&format!("put-link-{at}"));
            let elsewhere = root.join("elsewhere");
            fs::create_dir(&elsewhere).expect("makes");
            let store = root.join("shipit");
            let levels: Vec<PathBuf> = way
                .iter()
                .take(6)
                .scan(store.clone(), |path, name| {
                    path.push(name);
                    Some(path.clone())
                })
                .collect();
            fs::create_dir_all(levels.last().expect("a level")).expect("makes");
            let linked = if at == 0 { &store } else { &levels[at - 1] };
            fs::remove_dir_all(linked).expect("removes");
            std::os::unix::fs::symlink(&elsewhere, linked).expect("links");
            assert_eq!(
                put_text(&store, &way, "x", Put::New),
                Err(link_refused(linked)),
                "level {at}"
            );
            assert_eq!(fs::read_dir(&elsewhere).expect("lists").count(), 0);
            fs::remove_dir_all(&root).ok();
        }
    }
}
