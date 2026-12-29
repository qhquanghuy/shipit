#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "this is the module that reads and writes the goals, receipts and logbooks of the store"
)]

use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{ErrorKind, Read as _, Write as _};
use std::os::unix::fs::{FileExt as _, OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

use crate::edge::agent_store::{append_record, lock_record};
use crate::edge::files::read_text;
use crate::edge::goal_place::OwnedGoal;
use crate::edge::places::{Goals, Repo};
use crate::edge::store::versions;
use crate::pure::agent_ledger::MAKERS_LOG;
use crate::pure::block::toml_block;
use crate::pure::complete::{Findings, recorded_repo};
use crate::pure::failure::Failure;
use crate::pure::goal::{DoneWhen, GoalName, QualifiedDoneWhen, goal_item_texts};
use crate::pure::goal_pick::roadmap_version;
use crate::pure::goal_repo::REPOS_FILE;
use crate::pure::logbook::{self, Entry, Event, Logged, read_entries};
use crate::pure::messages::{FILE_PROBLEM, NO_BLOCK, NOT_TOML, say};
use crate::pure::receipt::{Oid, json_values};
use crate::pure::review::{ReceiptKind, stored_findings};
use crate::pure::roadmap::{Element, Roadmap, Slice, SliceName, parse_roadmap};
use crate::pure::rules::invalid;
use crate::pure::run_record::{RunLine, read_runs};
use crate::pure::setup::toml_table;
use crate::pure::store_path::OwnerFile;
use crate::pure::user_folder::sandbox_hint;

const SLICES: &str = "## Slices";

// The path of `parts` below the goal store.
pub(crate) fn store_file(goals: &Goals, parts: &[String]) -> PathBuf {
    parts
        .iter()
        .fold(goals.dir().to_path_buf(), |path, part| path.join(part))
}

// `file` below the goal store, or the whole path when it is not below it.
pub(crate) fn store_relative(goals: &Goals, file: &Path) -> String {
    file.strip_prefix(goals.dir()).map_or_else(
        |_why| file.display().to_string(),
        |rest| rest.display().to_string(),
    )
}

pub(crate) fn goal_dir(goals: &Goals, goal: &GoalName) -> PathBuf {
    goals.dir().join("goals").join(goal.to_string())
}

pub(crate) fn logbook_path(goals: &Goals, goal: &GoalName) -> PathBuf {
    goal_dir(goals, goal).join("logbook.jsonl")
}

pub(crate) fn coverage_record_dir(repo: &Repo) -> PathBuf {
    repo.dir().join("receipts").join("coverage")
}

pub(crate) fn coverage_record_path(repo: &Repo, tree: &Oid) -> PathBuf {
    coverage_record_dir(repo).join(format!("{tree}.json"))
}

// The files of the completed goals: the goal each is named for, and its text when it can be read.
pub(crate) fn kept_files(goals: &Goals) -> Vec<(GoalName, Option<String>)> {
    let Ok(files) = fs::read_dir(goals.dir().join("metrics")) else {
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

// The receipt file of a kind and a key; None when it is missing or is not one document.
pub(crate) fn receipt_doc(goals: &Goals, repo: &Repo, kind: &str, key: &str) -> Option<Value> {
    let docs = json_values(
        &fs::read(receipt_path(
            goals,
            repo,
            ReceiptKind::parse(kind)?,
            &Oid::parse(key)?,
        ))
        .ok()?,
    )?;
    <[Value; 1]>::try_from(docs).ok().map(|[doc]| doc)
}

pub(crate) fn metrics_path(goals: &Goals, goal: &GoalName) -> PathBuf {
    goals.dir().join("metrics").join(format!("{goal}.toml"))
}

pub(crate) fn exists(path: &Path) -> bool {
    fs::metadata(path).is_ok()
}

pub(crate) fn build_plan_path(goals: &Goals, goal: &GoalName, slice: &SliceName) -> PathBuf {
    goal_dir(goals, goal)
        .join("slices")
        .join(slice.to_string())
        .join("build-plan.md")
}

// A plan review is kept with its goal, the receipts of work with the repository.
pub(crate) fn receipt_dir(goals: &Goals, repo: &Repo, kind: ReceiptKind) -> PathBuf {
    match kind {
        ReceiptKind::PlanReview => goals.dir().join("receipts").join(kind.name()),
        ReceiptKind::TestDrive => repo.dir().join("receipts").join(kind.name()),
        ReceiptKind::InformedReview | ReceiptKind::SecondOpinion => {
            repo.dir().join("receipts").join("review")
        }
    }
}

// Reviews of work are keyed by the patch id and kept apart by kind; the others by their own key.
pub(crate) fn receipt_path(goals: &Goals, repo: &Repo, kind: ReceiptKind, key: &Oid) -> PathBuf {
    let dir = receipt_dir(goals, repo, kind);
    match kind {
        ReceiptKind::PlanReview | ReceiptKind::TestDrive => dir.join(format!("{key}.json")),
        ReceiptKind::InformedReview | ReceiptKind::SecondOpinion => dir
            .join(key.to_string())
            .join(format!("{}.json", kind.name())),
    }
}

// The folders of `goals/` that are goal names; a missing store has none.
pub(crate) fn goal_names(goals: &Goals) -> Vec<GoalName> {
    goal_folders(&goals.dir().join("goals"))
}

// For a decision that a missing goal would make unsafe: a folder that cannot be listed is never
// read as one with no goal.
pub(crate) fn listed_goal_names(goals: &Goals) -> Result<Vec<GoalName>, String> {
    let dir = goals.dir().join("goals");
    listed_goal_folders(&dir)
        .map_err(|_why| format!("the goals folder {} cannot be listed", dir.display()))
}

// The goals that 0.3.0 kept in the repository; files and an empty folder stop nothing.
pub(crate) fn old_goal_names(repo: &Repo) -> Vec<GoalName> {
    goal_folders(&old_goals_dir(repo))
}

pub(crate) fn old_goals_dir(repo: &Repo) -> PathBuf {
    repo.dir().join("goals")
}

fn goal_folders(dir: &Path) -> Vec<GoalName> {
    listed_goal_folders(dir).unwrap_or_default()
}

// A missing folder holds no goal.
fn listed_goal_folders(dir: &Path) -> std::io::Result<Vec<GoalName>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(why) if why.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(why) => return Err(why),
    };
    let mut names: Vec<GoalName> = Vec::new();
    for entry in entries {
        let entry = entry?;
        if entry.file_type()?.is_dir()
            && let Some(name) = entry.file_name().to_str().and_then(GoalName::parse)
        {
            names.push(name);
        }
    }
    names.sort();
    Ok(names)
}

pub(crate) fn newest_roadmap(goals: &Goals, goal: &GoalName) -> Result<PathBuf, Failure> {
    let dir = goal_dir(goals, goal);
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
pub(crate) fn load_goal(goals: &Goals, goal: &GoalName) -> Result<Roadmap, Failure> {
    let path = match newest_roadmap(goals, goal) {
        Ok(path) => path,
        Err(failure) => return one_slice(goals, goal).ok_or(failure),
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

fn one_slice(goals: &Goals, goal: &GoalName) -> Option<Roadmap> {
    let (_version, items) = newest_goal_items(goals, goal).ok()??;
    let name = SliceName::parse(&goal.to_string())?;
    let meets = items
        .into_iter()
        .map(|(id, _text)| QualifiedDoneWhen::of(goal, id))
        .collect();
    Some(Roadmap {
        goal: goal.clone(),
        elements: vec![Element::Slice(Slice {
            name,
            repo: None,
            after: Vec::new(),
            meets,
            owns: Vec::new(),
            test_drive: false,
            split_into: Vec::new(),
        })],
    })
}

pub(crate) fn goal_text_of(goals: &Goals, goal: &GoalName, version: u64) -> Result<String, String> {
    let parts = [
        "goals".to_owned(),
        goal.to_string(),
        OwnerFile::Goal.name(version),
    ];
    read_store_text(goals, &parts).map_err(|_why| format!("goal v{version} cannot be read"))
}

pub(crate) type GoalItems = (u64, Vec<(DoneWhen, String)>);

// The newest goal version of the store and the line of each of its done-when items; none when the
// store holds no goal version. A version that cannot be read is an error, never a skipped item.
pub(crate) fn newest_goal_items(
    goals: &Goals,
    goal: &GoalName,
) -> Result<Option<GoalItems>, String> {
    let Some(version) = versions(goals, goal, OwnerFile::Goal).last().copied() else {
        return Ok(None);
    };
    let text = goal_text_of(goals, goal, version)?;
    let items =
        goal_item_texts(&text).map_err(|why| format!("goal v{version} cannot be read: {why}"))?;
    Ok(Some((version, items)))
}

// Each named goal with its newest roadmap, by goal name; none for no name.
pub(crate) fn stored_goals(
    goals: &Goals,
    names: &[GoalName],
) -> Result<Vec<(GoalName, Roadmap)>, Failure> {
    names
        .iter()
        .map(|goal| load_goal(goals, goal).map(|roadmap| (goal.clone(), roadmap)))
        .collect()
}

// For what needs a goal: no goal is an error.
pub(crate) fn load_goals(
    goals: &Goals,
    names: &[GoalName],
) -> Result<Vec<(GoalName, Roadmap)>, Failure> {
    let loaded = stored_goals(goals, names)?;
    if loaded.is_empty() {
        return Err(Failure::usage("no goal in the store"));
    }
    Ok(loaded)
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
    link_new_with(path, bytes, None)
}

// A copy keeps the mode of the file it copies: a file its owner made private stays private.
pub(crate) fn copy_new(from: &Path, to: &Path, bytes: &[u8]) -> Result<(), WriteNew> {
    let mode = fs::metadata(from).ok().map(|file| file.permissions());
    link_new_with(to, bytes, mode.as_ref())
}

fn link_new_with(path: &Path, bytes: &[u8], mode: Option<&Permissions>) -> Result<(), WriteNew> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let cannot = || WriteNew::Cannot(cannot_write_in(dir));
    let temporary = write_temporary(dir, bytes, mode).map_err(|_why| cannot())?;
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
        Err(why) if why.kind() == ErrorKind::NotFound && make => match fs::create_dir(level) {
            Ok(()) => Ok(()),
            // Another writer made it first: judged again, so a link put there is still refused.
            Err(taken) if taken.kind() == ErrorKind::AlreadyExists => {
                level_is_folder(level, file, false, home)
            }
            Err(_why) => Err(cannot_write_in(level)),
        },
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

// Claude's sandbox may refuse any write in the user folder. Only the failure of a write itself
// gets the line: those texts are made below the level that knows the user folder, and every other
// failure keeps its text.
pub(crate) fn hinted(goals: &Goals) -> impl Fn(Failure) -> Failure {
    let hint = sandbox_hint(goals.dir());
    move |failure| {
        let write = [
            "cannot write in ",
            "cannot append to ",
            "cannot lock ",
            "cannot delete ",
        ]
        .iter()
        .any(|start| failure.message.starts_with(start));
        if write {
            Failure {
                message: format!("{}. {hint}", failure.message),
                ..failure
            }
        } else {
            failure
        }
    }
}

// The text goes at `parts` below the store, every level a real folder from the store down. A new
// file is never put over a name; a replacing put swaps the whole file with a rename.
pub(crate) fn put_text(
    goals: &Goals,
    parts: &[String],
    text: &str,
    how: Put,
) -> Result<Written, Failure> {
    put_text_unhinted(goals, parts, text, how).map_err(hinted(goals))
}

// The folder that holds the user folder (XDG_DATA_HOME or ~/.local/share) is not the store's: it
// may be made with its parents, and a failure there is told by the walk at the user folder.
fn make_way(goals: &Goals) {
    if let Some(parent) = goals.dir().parent() {
        fs::create_dir_all(parent).ok();
    }
}

fn put_text_unhinted(
    goals: &Goals,
    parts: &[String],
    text: &str,
    how: Put,
) -> Result<Written, Failure> {
    make_way(goals);
    let (dir, path) = walk(goals.dir(), parts, true, "the store")?;
    let taken = match fs::symlink_metadata(&path) {
        Ok(found) if found.file_type().is_symlink() => return Err(link_refused(&path)),
        Ok(_other) => true,
        Err(why) if why.kind() == ErrorKind::NotFound => false,
        Err(_why) => return Err(cannot_write_in(&dir)),
    };
    match (how, taken) {
        (Put::Replace, true) => {
            let temporary = write_temporary(&dir, text.as_bytes(), None)
                .map_err(|_why| cannot_write_in(&dir))?;
            fs::rename(&temporary, &path).map_err(|_why| {
                fs::remove_file(&temporary).ok();
                cannot_write_in(&dir)
            })?;
            Ok(Written::Replaced(path))
        }
        (Put::New | Put::Replace, _) => match put_new(goals, parts, text) {
            Ok(path) => Ok(Written::Stored(path)),
            Err(WriteNew::Exists) => Err(Failure::no(format!(
                "{} exists; a store file is never replaced",
                path.display()
            ))),
            Err(WriteNew::Cannot(failure)) => Err(failure),
        },
    }
}

// A new file at `parts` below the store, never put over a name; the failure is not hinted.
pub(crate) fn put_new(goals: &Goals, parts: &[String], text: &str) -> Result<PathBuf, WriteNew> {
    make_way(goals);
    let (_dir, path) = walk(goals.dir(), parts, true, "the store").map_err(WriteNew::Cannot)?;
    link_new(&path, text.as_bytes()).map(|()| path)
}

// The text of the file at `parts` below the store; a link anywhere on the way, the file's own
// name included, is refused, and nothing is made.
pub(crate) fn read_store_text(goals: &Goals, parts: &[String]) -> Result<String, Failure> {
    let (_dir, path) = walk(goals.dir(), parts, false, "the store")?;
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

const TEMPORARY: &str = ".tmp.";

// A file of the goal's folder that is not its claim or a writer's temporary file, which a claim
// that wins a race may leave there for a moment.
pub(crate) fn goal_has_history(goals: &Goals, goal: &GoalName) -> bool {
    fs::read_dir(goal_dir(goals, goal))
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .any(|entry| {
            entry
                .file_name()
                .to_str()
                .is_none_or(|name| name != REPOS_FILE && !name.starts_with(TEMPORARY))
        })
}

// The text under a name no other writer uses, in the folder it is meant for; a stale file of a
// crashed run is skipped, never reused. A given mode is the file's before any text is in it, so
// the text is never readable by more than that mode allows.
fn write_temporary(
    dir: &Path,
    text: &[u8],
    mode: Option<&Permissions>,
) -> std::io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let (temporary, mut file) = (0_u32..)
        .find_map(|n| {
            let temporary = dir.join(format!("{TEMPORARY}{}.{n}", std::process::id()));
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            if let Some(mode) = mode {
                options.mode(mode.mode());
            }
            match options.open(&temporary) {
                Ok(file) => Some(Ok((temporary, file))),
                Err(why) if why.kind() == ErrorKind::AlreadyExists => None,
                Err(why) => Some(Err(why)),
            }
        })
        .ok_or_else(|| std::io::Error::from(ErrorKind::AlreadyExists))??;
    let written = mode
        .map_or(Ok(()), |mode| file.set_permissions(mode.clone()))
        .and_then(|()| file.write_all(text))
        .and_then(|()| file.flush());
    drop(file);
    if let Err(why) = written {
        fs::remove_file(&temporary).ok();
        return Err(why);
    }
    Ok(temporary)
}

// What is at `path` stays beside it as `<name>.bak`, over an earlier copy, before `path` is
// replaced: a hard link holds the old bytes and mode and reads none. None when nothing is there.
pub(crate) fn keep_beside(path: &Path) -> Result<Option<PathBuf>, Failure> {
    if fs::symlink_metadata(path).is_err_and(|why| why.kind() == ErrorKind::NotFound) {
        return Ok(None);
    }
    let mut name = path.as_os_str().to_owned();
    name.push(".bak");
    let kept = PathBuf::from(name);
    fs::remove_file(&kept).ok();
    fs::hard_link(path, &kept)
        .map_err(|_why| cannot_write_in(path.parent().unwrap_or(Path::new("."))))?;
    Ok(Some(kept))
}

// A reader sees the old text or the whole new text, and a file that is replaced keeps its mode:
// a file its owner made private stays private.
pub(crate) fn write_text_atomic(path: &Path, text: &str) -> Result<(), Failure> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let cannot = || Failure::usage(format!("cannot write in {}", dir.display()));
    let mode = fs::metadata(path).ok().map(|old| old.permissions());
    let temporary =
        write_temporary(dir, text.as_bytes(), mode.as_ref()).map_err(|_why| cannot())?;
    fs::rename(&temporary, path).map_err(|_why| {
        fs::remove_file(&temporary).ok();
        cannot()
    })
}

pub(crate) fn remove_goal(goals: &Goals, goal: &GoalName) -> Result<(), Failure> {
    let dir = goal_dir(goals, goal);
    fs::remove_dir_all(&dir)
        .map_err(|_why| hinted(goals)(Failure::usage(format!("cannot delete {}", dir.display()))))
}

pub(crate) fn remove_kept(goals: &Goals, goal: &GoalName) -> Result<(), Failure> {
    let path = metrics_path(goals, goal);
    fs::remove_file(&path)
        .map_err(|_why| hinted(goals)(Failure::usage(format!("cannot delete {}", path.display()))))
}

// The mark of a used goal name, left when no metrics file keeps it: it holds the path of the
// goal's repository.
pub(crate) fn used_path(goals: &Goals, goal: &GoalName) -> PathBuf {
    goals.dir().join("used").join(goal.to_string())
}

pub(crate) fn mark_used(goals: &Goals, goal: &GoalName, repo: &Path) -> Result<(), Failure> {
    write_text_atomic(&used_path(goals, goal), &repo.to_string_lossy()).map_err(hinted(goals))
}

// What holds the name of a goal completed in the user folder: the repository its record or mark
// names, or else the record or mark itself, so that one that names none still holds it.
pub(crate) fn completed_in_user_folder(goals: &Goals, goal: &GoalName) -> Option<PathBuf> {
    let named = |path: PathBuf, repo: Option<PathBuf>| repo.unwrap_or(path);
    let record = metrics_path(goals, goal);
    if exists(&record) {
        let repo = read_text(&record)
            .ok()
            .and_then(|text| recorded_repo(&text));
        return Some(named(record, repo));
    }
    let mark = used_path(goals, goal);
    exists(&mark).then(|| {
        let repo = read_text(&mark)
            .ok()
            .filter(|text| !text.trim().is_empty())
            .map(PathBuf::from);
        named(mark, repo)
    })
}

// A goal completed in this repository before 0.3.1 keeps its name for this repository.
pub(crate) fn old_metrics_path(repo: &Repo, goal: &GoalName) -> PathBuf {
    repo.dir().join("metrics").join(format!("{goal}.toml"))
}

pub(crate) fn old_used_path(repo: &Repo, goal: &GoalName) -> PathBuf {
    repo.dir().join("used").join(goal.to_string())
}

// The goals whose names `old_metrics_path` and `old_used_path` hold, in name order.
pub(crate) fn old_completed_names(repo: &Repo) -> Vec<GoalName> {
    let names = |dir: PathBuf, suffix: &str| -> Vec<GoalName> {
        fs::read_dir(dir)
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .filter_map(|entry| entry.file_name().into_string().ok())
                    .filter_map(|name| name.strip_suffix(suffix).and_then(GoalName::parse))
                    .collect()
            })
            .unwrap_or_default()
    };
    let mut found = names(repo.dir().join("metrics"), ".toml");
    found.extend(names(repo.dir().join("used"), ""));
    found.sort();
    found.dedup();
    found
}

// Empty: `shipit start` began this slice in this repository, which then fails a check whose goal
// cannot be read. Start writes it before the branch, so no started branch is without one.
pub(crate) fn started_mark(repo: &Repo, goal: &GoalName, slice: &SliceName) -> PathBuf {
    started_dir(repo, goal).join(slice.to_string())
}

pub(crate) fn started_dir(repo: &Repo, goal: &GoalName) -> PathBuf {
    repo.dir().join("started").join(goal.to_string())
}

pub(crate) fn mark_started(repo: &Repo, goal: &GoalName, slice: &SliceName) -> Result<(), Failure> {
    write_text_atomic(&started_mark(repo, goal, slice), "")
}

pub(crate) fn completed_here(repo: &Repo, goal: &GoalName) -> bool {
    exists(&old_metrics_path(repo, goal)) || exists(&old_used_path(repo, goal))
}

pub(crate) fn append_logbook(goals: &Goals, goal: &GoalName, line: &str) -> Result<(), Failure> {
    append_line(&logbook_path(goals, goal), line).map_err(hinted(goals))
}

pub(crate) fn write_completion(goals: &Goals, goal: &GoalName, text: &str) -> Result<(), Failure> {
    write_text_atomic(&metrics_path(goals, goal), text).map_err(hinted(goals))
}

// A goal without a logbook yet has an empty one.
fn logbook_text(goals: &Goals, goal: &GoalName) -> Result<String, Failure> {
    let path = logbook_path(goals, goal);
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

pub(crate) fn read_logbook(goals: &Goals, goal: &GoalName) -> Result<Vec<Logged>, Failure> {
    read_entries(&logbook_text(goals, goal)?)
        .map_err(|why| unreadable_line(&logbook_path(goals, goal), &why))
}

// The entries, and a warning when a last line cut short was left out.
pub(crate) fn read_logbook_noting(
    goals: &Goals,
    goal: &GoalName,
) -> Result<(Vec<Logged>, Option<String>), Failure> {
    let path = logbook_path(goals, goal);
    let (events, ignored) = logbook::read_noting(&logbook_text(goals, goal)?)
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

pub(crate) fn read_history(goals: &Goals, goal: &GoalName) -> Result<Vec<Event>, Failure> {
    logbook::read_history(&logbook_text(goals, goal)?)
        .map_err(|why| unreadable_line(&logbook_path(goals, goal), &why))
}

pub(crate) fn runs_path(goals: &Goals, goal: &GoalName) -> PathBuf {
    goal_dir(goals, goal).join("runs.jsonl")
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum RunNotRecorded {
    // The goal was completed: its folder is gone and its metrics are kept.
    Completed,
    NotInStore,
}

// Why a run of the goal has no folder to go to; None when the folder is there.
pub(crate) fn run_without_folder(goals: &Goals, goal: &GoalName) -> Option<RunNotRecorded> {
    if fs::metadata(goal_dir(goals, goal)).is_ok_and(|found| found.is_dir()) {
        return None;
    }
    Some(if completed_in_user_folder(goals, goal).is_some() {
        RunNotRecorded::Completed
    } else {
        RunNotRecorded::NotInStore
    })
}

// A run is told only to a goal of this repository.
pub(crate) fn append_run(goal: &OwnedGoal, line: &str) -> Result<(), String> {
    append_line(&runs_path(goal.goals(), goal.name()), line).map_err(|failure| failure.message)
}

pub(crate) fn sessions_path(goals: &Goals) -> PathBuf {
    goals.dir().join("sessions.jsonl")
}

pub(crate) fn makers_path(goals: &Goals) -> PathBuf {
    goals.dir().join(MAKERS_LOG)
}

// A session is noted only when the user folder and the repository's store folder are both there:
// the hook makes neither for it.
pub(crate) fn append_session(goals: &Goals, repo: &Repo, line: &str) -> Result<(), String> {
    let there = |dir: &Path| fs::metadata(dir).is_ok_and(|found| found.is_dir());
    if !there(goals.dir()) || !there(repo.dir()) {
        return Ok(());
    }
    append_record(&lock_record(&sessions_path(goals))?, line)
}

// A transcript as bytes, so that a byte that is not UTF-8 loses one line and not the file; None
// when it is not there, is a folder or cannot be read.
pub(crate) fn transcript_bytes(path: &Path) -> Option<Vec<u8>> {
    fs::read(path).ok()
}

// The run lines of a goal's agents.
pub(crate) fn goal_runs(goals: &Goals, goal: &GoalName) -> Vec<RunLine> {
    read_runs(&read_text(&runs_path(goals, goal)).unwrap_or_default())
}

// The findings of the receipts a logbook names, by (kind, key): those of its reviews and test
// drives, and those its known issues came from.
pub(crate) fn receipt_findings(goals: &Goals, repo: &Repo, entries: &[Logged]) -> Findings {
    let mut found = Findings::new();
    for logged in entries {
        let (Entry::Receipt { kind, key, .. } | Entry::KnownIssue { kind, key, .. }) =
            &logged.entry
        else {
            continue;
        };
        if let Some(all) = receipt_doc(goals, repo, kind, key)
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
    use crate::edge::goal_lock::{lock_goal, lock_path};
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
        let root = scratch("newest");
        let goals = Goals::user(root.join("shipit"));
        let goal = GoalName::parse("demo").expect("a goal name");
        assert_eq!(
            newest_roadmap(&goals, &goal),
            Err(Failure::usage("no goal named \"demo\" in the store"))
        );
        let dir = goal_dir(&goals, &goal);
        fs::create_dir_all(&dir).expect("makes the goal");
        assert_eq!(goal_names(&goals), vec![goal.clone()]);
        assert!(newest_roadmap(&goals, &goal).is_err());
        for name in ["roadmap.v2.md", "roadmap.v10.md", "roadmap.v3.txt"] {
            fs::write(dir.join(name), "x").expect("writes");
        }
        assert_eq!(
            newest_roadmap(&goals, &goal),
            Ok(dir.join("roadmap.v10.md"))
        );
        fs::remove_dir_all(&root).ok();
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
            let root = scratch("put-new");
            let goals = Goals::user(root.join("shipit"));
            let store = goals.dir();
            let way = parts(&["goals", "g", "slices", "a", "reviews", "round-1", "review.md"]);
            let path = store.join("goals/g/slices/a/reviews/round-1/review.md");
            prop_assert_eq!(
                put_text(&goals, &way, &first, Put::New),
                Ok(Written::Stored(path.clone()))
            );
            let taken = Failure::no(format!("{} exists; a store file is never replaced", path.display()));
            prop_assert_eq!(put_text(&goals, &way, &second, Put::New), Err(taken));
            prop_assert_eq!(fs::read_to_string(&path).expect("reads"), first);
            let dangling = path.with_file_name("other.md");
            std::os::unix::fs::symlink(store.join("nowhere"), &dangling).expect("links");
            let way = parts(&["goals", "g", "slices", "a", "reviews", "round-1", "other.md"]);
            prop_assert!(put_text(&goals, &way, &second, Put::New).is_err());
            prop_assert!(!store.join("nowhere").exists());
            prop_assert!(tmp_files(path.parent().expect("a folder")).is_empty());
            fs::remove_dir_all(&root).ok();
        }

        #[test]
        fn a_replacing_put_swaps_the_whole_file_and_never_follows_a_link(
            first in "[a-z ]{0,12}",
            second in "[a-z ]{0,12}",
        ) {
            let root = scratch("put-replace");
            let goals = Goals::user(root.join("shipit"));
            let store = goals.dir();
            let way = parts(&["goals", "g", "slices", "a", "build-plan.md"]);
            let path = store.join("goals/g/slices/a/build-plan.md");
            prop_assert_eq!(
                put_text(&goals, &way, &first, Put::Replace),
                Ok(Written::Stored(path.clone()))
            );
            prop_assert_eq!(
                put_text(&goals, &way, &second, Put::Replace),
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
                put_text(&goals, &way, &first, Put::Replace),
                Err(link_refused(&linked))
            );
            prop_assert_eq!(fs::read_to_string(&target).expect("reads"), "kept");
            fs::remove_dir_all(&root).ok();
        }

        #[test]
        fn a_goal_with_no_roadmap_is_one_slice_named_after_it(
            items in proptest::collection::btree_set(1_u64..50, 1..6),
        ) {
            let common = scratch("one-slice");
            let goals = Goals::user(common.join("shipit"));
            let goal = GoalName::parse("solo").expect("a goal name");
            let dir = goal_dir(&goals, &goal);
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
                    repo: None,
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
                load_goal(&goals, &goal),
                Err(Failure::usage(format!("no roadmap in {}", dir.display())))
            );
            let first: Vec<u64> = items.into_iter().collect();
            fs::write(dir.join("goal.v1.md"), goal_file(&first)).expect("writes");
            prop_assert_eq!(load_goal(&goals, &goal), Ok(one(&first)));
            let second: Vec<u64> = first.iter().copied().chain([50]).collect();
            fs::write(dir.join("goal.v2.md"), goal_file(&second)).expect("writes");
            prop_assert_eq!(load_goal(&goals, &goal), Ok(one(&second)));
            let roadmap = include_str!("../../tests/fixtures/roadmap.md")
                .replace("goal = \"demo\"", "goal = \"solo\"");
            fs::write(dir.join("roadmap.v1.md"), roadmap).expect("writes");
            let slices: Vec<String> = load_goal(&goals, &goal)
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
            let goals = Goals::user(root.join("shipit"));
            let store = goals.dir().to_path_buf();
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
                put_text(&goals, &way, "x", Put::New),
                Err(link_refused(linked)),
                "level {at}"
            );
            assert_eq!(fs::read_dir(&elsewhere).expect("lists").count(), 0);
            fs::remove_dir_all(&root).ok();
        }
    }

    #[test]
    fn every_failed_write_in_the_user_folder_names_the_sandbox_line() {
        let root = scratch("hinted");
        let blocked = root.join("file");
        fs::write(&blocked, "a file").expect("writes");
        let goals = Goals::user(blocked.join("shipit"));
        let goal = GoalName::parse("demo").expect("a goal name");
        let folder = goals.dir().to_path_buf();
        let hinted = |text: String| {
            Err::<(), _>(Failure::usage(format!("{text}. {}", sandbox_hint(&folder))))
        };
        let shown = |path: PathBuf| path.display().to_string();
        let version = parts(&["goals", "demo", "goal.v1.md"]);
        assert_eq!(
            put_text(&goals, &version, "x", Put::New).map(|_written| ()),
            hinted(format!("cannot write in {}", shown(folder.clone())))
        );
        assert_eq!(
            append_logbook(&goals, &goal, "{}\n"),
            hinted(format!(
                "cannot append to {}",
                shown(logbook_path(&goals, &goal))
            ))
        );
        assert_eq!(
            write_completion(&goals, &goal, "[complete]\n"),
            hinted(format!("cannot write in {}", shown(folder.join("metrics"))))
        );
        assert_eq!(
            mark_used(&goals, &goal, Path::new("/r")),
            hinted(format!("cannot write in {}", shown(folder.join("used"))))
        );
        assert_eq!(
            lock_goal(&goals, &goal).map(drop),
            hinted(format!("cannot lock {}", shown(lock_path(&goals, &goal))))
        );

        let good = Goals::user(root.join("good").join("shipit"));
        let path = store_file(&good, &version);
        put_text(&good, &version, "x", Put::New).expect("stores");
        assert_eq!(
            put_text(&good, &version, "y", Put::New),
            Err(Failure::no(format!(
                "{} exists; a store file is never replaced",
                path.display()
            )))
        );
        let linked = good.dir().join("goals").join("linked");
        std::os::unix::fs::symlink(root.join("elsewhere"), &linked).expect("links");
        let through = parts(&["goals", "linked", "goal.v1.md"]);
        assert_eq!(
            put_text(&good, &through, "x", Put::New),
            Err(link_refused(&linked))
        );
        fs::remove_dir_all(&root).ok();
    }
}
