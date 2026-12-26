use std::ffi::OsStr;
use std::path::Path;
use std::time::Duration;

use crate::edge::git::Git;
use crate::edge::worktrees::list;
use crate::pure::base::BaseRef;
use crate::pure::branch::slice_branch;
use crate::pure::failure::Failure;
use crate::pure::goal::GoalName;
use crate::pure::merged::{Removal, fast_forward, worktree_removal};
use crate::pure::roadmap::SliceName;
use crate::pure::worktrees::{held_worktrees, slice_worktree};

pub(crate) fn pause(secs: u64) {
    std::thread::sleep(Duration::from_secs(secs));
}

// A base with no origin has nothing to fetch.
pub(crate) fn fetch_base(git: &Git, base: &BaseRef) -> Result<(), Failure> {
    match base {
        BaseRef::Local(_) => Ok(()),
        BaseRef::Origin(name) => git
            .output(&[
                OsStr::new("fetch"),
                OsStr::new("--quiet"),
                OsStr::new("origin"),
                OsStr::new(name.as_str()),
            ])
            .map(|_bytes| ())
            .map_err(|_why| {
                Failure::no(format!(
                    "cannot fetch {name} from origin (git fetch origin {name} failed)"
                ))
            }),
    }
}

// The line says what was done or why not; a base that cannot move is no failure, the merge is
// logged all the same.
pub(crate) fn fast_forward_base(git: &Git, base: &BaseRef) -> Result<String, Failure> {
    let BaseRef::Origin(name) = base else {
        return Ok("the base is local: nothing to fast-forward".to_owned());
    };
    let main = Git::at(&git.main_top()?)?;
    let clean = main.status_porcelain()?.is_empty();
    if let Err(why) = fast_forward(name.as_str(), main.current_branch().as_deref(), clean) {
        return Ok(format!("kept {name} where it is: {why}"));
    }
    Ok(main
        .output(&[
            OsStr::new("merge"),
            OsStr::new("--ff-only"),
            OsStr::new("--quiet"),
            OsStr::new(&format!("origin/{name}")),
        ])
        .map_or_else(
            |_why| format!("kept {name} where it is: it is not behind origin/{name}"),
            |_bytes| format!("fast-forwarded {name} to origin/{name}"),
        ))
}

fn is_clean(path: &Path) -> bool {
    Git::at(path)
        .and_then(|git| git.status_porcelain())
        .is_ok_and(|status| status.is_empty())
}

// The slice's worktree goes when nobody works in it, then its local branch, which a squash
// leaves unmerged for git, so it is forced: the merge was found by the change. Each line is one
// action or one thing kept.
pub(crate) fn remove_slice(git: &Git, goal: &GoalName, slice: &SliceName) -> Vec<String> {
    let mut lines = Vec::new();
    let Ok(top) = git.main_top() else {
        return lines;
    };
    let path = slice_worktree(&top, goal, slice);
    let listed = list(git).unwrap_or_default();
    let present = listed.iter().any(|item| item.path == path);
    let held = held_worktrees(&listed, &path, |_| false);
    let gone = match worktree_removal(
        present,
        git.top() == path,
        present && is_clean(&path),
        &held,
    ) {
        Removal::Absent => true,
        Removal::Keep(why) => {
            lines.push(format!("kept the worktree {}: {why}", path.display()));
            false
        }
        Removal::Remove => {
            let removed = git
                .output(&[
                    OsStr::new("worktree"),
                    OsStr::new("remove"),
                    path.as_os_str(),
                ])
                .is_ok();
            lines.push(if removed {
                format!("removed the worktree {}", path.display())
            } else {
                format!(
                    "kept the worktree {}: git worktree remove failed",
                    path.display()
                )
            });
            removed
        }
    };
    let branch = slice_branch(goal, slice);
    let local = git
        .commit_of(OsStr::new(&format!("refs/heads/{branch}")))
        .is_some();
    if gone && local {
        let deleted = git
            .output(&[OsStr::new("branch"), OsStr::new("-D"), OsStr::new(&branch)])
            .is_ok();
        lines.push(if deleted {
            format!("deleted the branch {branch}")
        } else {
            format!("kept the branch {branch}: git branch -D failed")
        });
    }
    lines
}
