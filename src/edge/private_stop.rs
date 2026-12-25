#![expect(
    clippy::disallowed_methods,
    reason = "this module moves and deletes what a private setup left"
)]

use std::ffi::OsStr;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use crate::edge::files::read_text;
use crate::edge::git::Git;
use crate::edge::goal_leftovers::{clean, own_folder};
use crate::edge::goal_place::repo_goals;
use crate::edge::places::Repo;
use crate::edge::projectfiles::{inside_project, is_link, path_exists};
use crate::edge::records::{old_completed_names, read_logbook, write_text_atomic};
use crate::edge::worktrees::list;
use crate::pure::base::BranchName;
use crate::pure::baseline::parse_baseline;
use crate::pure::failure::Failure;
use crate::pure::goal::GoalName;
use crate::pure::logbook::Logged;
use crate::pure::private_init::{PrivateRecord, TRACKED};
use crate::pure::private_stop::{
    FolderKind, LINKED_FILE, OUTSIDE, Stop, Undo, WorkFolder, folder_part, kept_line,
};
use crate::pure::rules::invalid;
use crate::pure::setup::toml_table;

const STOPPED: &str = ".git/shipit-stopped";

pub(crate) fn stopped_dir(git: &Git) -> Result<PathBuf, Failure> {
    Ok(git.common_dir()?.join("shipit-stopped"))
}

fn notes_dir(git: &Git) -> Result<PathBuf, Failure> {
    Ok(git.common_dir()?.join("shipit"))
}

// A missing file is no record; anything else that is not version 1 of the record is the reason.
pub(crate) fn read_record(path: &Path) -> Result<Option<PrivateRecord>, String> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(why) if why.kind() == ErrorKind::NotFound => return Ok(None),
        Err(why) => return Err(why.to_string()),
    };
    let record: PrivateRecord = serde_json::from_slice(&bytes).map_err(|why| why.to_string())?;
    if record.version != 1 {
        return Err(format!("version {} is not known", record.version));
    }
    Ok(Some(record))
}

// The goals of this repository by name, and the logbooks of those and of the goals whose
// repository is gone or not recorded, whose slice branches still count as started.
pub(crate) struct GoalLogs {
    pub(crate) user_folder: String,
    pub(crate) here: Vec<GoalName>,
    pub(crate) logs: Vec<(GoalName, Vec<Logged>)>,
}

pub(crate) fn goal_logs(git: &Git) -> Result<GoalLogs, Failure> {
    let found = repo_goals(git)?;
    let here = found.names();
    let away = found.away_names();
    let logs = here
        .iter()
        .chain(&away)
        .map(|goal| Ok((goal.clone(), read_logbook(found.goals(), goal)?)))
        .collect::<Result<Vec<_>, Failure>>()?;
    Ok(GoalLogs {
        user_folder: found.goals().dir().display().to_string(),
        here,
        logs,
    })
}

pub(crate) fn old_names(git: &Git) -> Result<Vec<GoalName>, Failure> {
    Ok(old_completed_names(&Repo::of(&git.common_dir()?)))
}

// The worktrees under the folders ShipIt and Claude Code make them in, then those folders. A
// folder that is a link, or under one, is neither followed nor removed.
pub(crate) fn work_folders(git: &Git) -> Result<Vec<WorkFolder>, Failure> {
    let top = git.main_top()?;
    let shipit = top.join(".shipit");
    let claude = top.join(".claude");
    let worktrees = claude.join("worktrees");
    let shown = |path: &Path| path.display().to_string();
    let mut folders: Vec<WorkFolder> = list(git)?
        .into_iter()
        .filter(|listed| listed.path.starts_with(&shipit) || listed.path.starts_with(&worktrees))
        .map(|listed| WorkFolder {
            kind: if listed.path.starts_with(&worktrees) {
                FolderKind::Agent
            } else {
                FolderKind::Work
            },
            path: shown(&listed.path),
            // A worktree whose folder is gone holds no work.
            clean: listed.prunable || clean(git, &listed.path),
            locked: listed.locked,
            kept: None,
        })
        .collect();
    for (kind, parent, name) in [
        (FolderKind::Drafts, &shipit, "td"),
        (FolderKind::Drive, &shipit, "drive"),
        (FolderKind::Work, &shipit, "wt"),
        (FolderKind::Work, &claude, "worktrees"),
    ] {
        let path = parent.join(name);
        let kept = if is_link(parent) {
            Some((shown(parent), LINKED_FILE))
        } else if is_link(&path) {
            Some((shown(&path), LINKED_FILE))
        } else {
            None
        };
        let found = match kept {
            Some((at, reason)) => path_exists(&path).then(|| WorkFolder {
                kind,
                path: at,
                clean: true,
                locked: false,
                kept: Some(reason.to_owned()),
            }),
            None => own_folder(&path).then(|| WorkFolder {
                kind,
                path: shown(&path),
                clean: true,
                locked: false,
                kept: None,
            }),
        };
        // A parent that is a link is named once.
        if let Some(found) =
            found.filter(|found| folders.iter().all(|have| have.path != found.path))
        {
            folders.push(found);
        }
    }
    Ok(folders)
}

// A link is removed itself, never what it leads to.
fn remove_path(path: &Path) -> std::io::Result<()> {
    if is_link(path) || !own_folder(path) {
        fs::remove_file(path)
    } else {
        fs::remove_dir_all(path)
    }
}

// Branches stay: a worktree goes with `git worktree remove`, twice forced because it may hold
// changes or be locked.
pub(crate) fn remove_work_folders(git: &Git, folders: &[WorkFolder], out: &mut dyn Write) {
    for folder in folders {
        if let Some(reason) = &folder.kept {
            writeln!(out, "{}", kept_line(&folder.path, reason)).ok();
            continue;
        }
        let path = Path::new(&folder.path);
        match folder.kind {
            FolderKind::Work | FolderKind::Agent => {
                git.output(&[
                    OsStr::new("worktree"),
                    OsStr::new("remove"),
                    OsStr::new("--force"),
                    OsStr::new("--force"),
                    path.as_os_str(),
                ])
                .ok();
            }
            FolderKind::Drafts | FolderKind::Drive => {}
        }
        if path_exists(path) && remove_path(path).is_err() {
            writeln!(out, "{}", kept_line(&folder.path, "it cannot be removed")).ok();
        } else {
            writeln!(out, "removed {}", folder_part(folder)).ok();
        }
    }
    if let Ok(top) = git.main_top() {
        remove_empty(&top.join(".shipit"));
    }
    git.output(&[OsStr::new("worktree"), OsStr::new("prune")])
        .ok();
}

// Only a real folder with nothing in it.
pub(crate) fn remove_empty(path: &Path) {
    if own_folder(path) {
        fs::remove_dir(path).ok();
    }
}

// Read while the facts are read, so the dry run shows the guard and nothing is changed before
// every guard is decided.
pub(crate) fn recorded_file(
    roots: &[&Path],
    path: &Path,
    tracked: bool,
) -> Result<Option<String>, &'static str> {
    if is_link(path) {
        return Err(LINKED_FILE);
    }
    if !inside_project(path, roots) {
        return Err(OUTSIDE);
    }
    if tracked {
        return Err(TRACKED);
    }
    Ok(read_text(path).ok())
}

pub(crate) fn apply_undo(
    path: &Path,
    shown: &str,
    undo: &Undo,
    part: Option<String>,
    out: &mut dyn Write,
) -> Result<(), Failure> {
    match undo {
        Undo::Nothing => return Ok(()),
        Undo::Kept(reason) => {
            writeln!(out, "{}", kept_line(shown, reason)).ok();
            return Ok(());
        }
        Undo::Delete => match fs::remove_file(path) {
            Ok(()) => {}
            Err(why) if why.kind() == ErrorKind::NotFound => {}
            Err(_why) => {
                return Err(Failure::usage(format!("cannot delete {}", path.display())));
            }
        },
        Undo::Write(text) => write_text_atomic(path, text)?,
    }
    if let Some(part) = part {
        writeln!(out, "removed {part}").ok();
    }
    Ok(())
}

fn red_dir(git: &Git) -> Result<PathBuf, Failure> {
    Ok(git.common_dir()?.join("shipit-red"))
}

fn cannot_remove(path: &Path) -> Failure {
    Failure::usage(format!("cannot remove {}", path.display()))
}

fn cannot_move(path: &Path) -> Failure {
    Failure::usage(format!("cannot move {}", path.display()))
}

// Only with a private setup in use: with a committed one, `.git/shipit` and `.git/shipit-red`
// are the team's notes and the folder of a check that may be running.
pub(crate) fn put_notes_away(git: &Git, stop: Stop, out: &mut dyn Write) -> Result<(), Failure> {
    let notes = notes_dir(git)?;
    match stop {
        Stop::Show => return Ok(()),
        Stop::Confirm => {
            fs::rename(&notes, stopped_dir(git)?).map_err(|_why| cannot_move(&notes))?;
            writeln!(out, "moved .git/shipit to {STOPPED}").ok();
        }
        Stop::Delete => {
            if path_exists(&notes) {
                remove_path(&notes).map_err(|_why| cannot_remove(&notes))?;
                writeln!(out, "deleted .git/shipit").ok();
            }
            if path_exists(&stopped_dir(git)?) {
                delete_stopped(git, out)?;
            }
        }
    }
    let red = red_dir(git)?;
    if own_folder(&red) {
        fs::remove_dir_all(&red).ok();
    }
    Ok(())
}

// The base of the stopped setup; none when it holds no setup.toml.
pub(crate) fn stopped_base(git: &Git) -> Result<Option<BranchName>, Failure> {
    let path = stopped_dir(git)?.join("setup.toml");
    if !path_exists(&path) {
        return Ok(None);
    }
    let label = format!("{STOPPED}/setup.toml");
    let table = toml_table(read_text(&path)?.as_bytes())
        .map_err(|why| Failure::usage(format!("{label} is not TOML: {why}")))?;
    let flow =
        parse_baseline(&table).map_err(|problems| Failure::usage(invalid(&label, &problems)))?;
    BranchName::parse(flow.base())
        .map(Some)
        .ok_or_else(|| Failure::usage(format!("{label} names no base branch")))
}

pub(crate) fn bring_back(git: &Git) -> Result<(), Failure> {
    let stopped = stopped_dir(git)?;
    fs::rename(&stopped, notes_dir(git)?).map_err(|_why| cannot_move(&stopped))
}

pub(crate) fn delete_stopped(git: &Git, out: &mut dyn Write) -> Result<(), Failure> {
    let stopped = stopped_dir(git)?;
    remove_path(&stopped).map_err(|_why| cannot_remove(&stopped))?;
    writeln!(out, "deleted {STOPPED}").ok();
    Ok(())
}
