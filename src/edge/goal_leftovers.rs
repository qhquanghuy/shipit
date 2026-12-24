#![expect(
    clippy::disallowed_methods,
    reason = "this is the module that removes what a completed goal leaves in the working copies and the record files"
)]

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs;
use std::io::Write;
use std::path::Path;

use crate::edge::agent_store::lock_record;
use crate::edge::files::read_text;
use crate::edge::git::Git;
use crate::edge::places::Goals;
use crate::edge::records::{exists, goal_names, load_goal, sessions_path, write_text_atomic};
use crate::edge::slice_git::slice_branches;
use crate::edge::worktrees::{list as list_worktrees, size};
use crate::pure::agent_ledger::MAKERS_LOG;
use crate::pure::branch::slice_branch;
use crate::pure::complete::{Rewrite, branches_to_delete, draft_names, rewrite_line, trim_records};
use crate::pure::goal::GoalName;
use crate::pure::goal_pick::element_name;
use crate::pure::roadmap::{Roadmap, SliceName};
use crate::pure::worktrees::{removable, removable_line};

// The slices of the goal and the agents its runs name, from the store.
pub(crate) struct Belongs<'a> {
    pub(crate) goal: &'a GoalName,
    pub(crate) roadmap: &'a Roadmap,
    pub(crate) shipped: &'a [SliceName],
    pub(crate) run_agents: Vec<String>,
}

fn clean(git: &Git, path: &Path) -> bool {
    git.output(&[
        OsStr::new("-C"),
        path.as_os_str(),
        OsStr::new("status"),
        OsStr::new("--porcelain"),
    ])
    .is_ok_and(|status| status.is_empty())
}

// Nothing here stops the completion, which is already done: what cannot be removed is told with the
// command that does it.
pub(crate) fn remove(
    git: &Git,
    common: &Path,
    goals: &Goals,
    of: &Belongs<'_>,
    out: &mut dyn Write,
) {
    let makers_path = common.join(MAKERS_LOG);
    let sessions_file = sessions_path(goals);
    // This read only finds the agents' worktrees: the records are trimmed from a later one.
    let trimmed = trim_records(
        &read_text(&makers_path).unwrap_or_default(),
        &read_text(&sessions_file).unwrap_or_default(),
        of.goal,
        common,
    );
    let mut agents: Vec<String> = trimmed.agents.into_iter().collect();
    agents.extend(of.run_agents.iter().cloned());
    worktrees(git, of, &agents, out);
    branches(git, of, out);
    drafts(git, goals, of, out);
    trim_files(&makers_path, &sessions_file, of.goal, common, out);
}

fn worktrees(git: &Git, of: &Belongs<'_>, agents: &[String], out: &mut dyn Write) {
    let (Ok(listed), Ok(main)) = (list_worktrees(git), git.main_top()) else {
        return;
    };
    let shipped: Vec<_> = of
        .shipped
        .iter()
        .map(|slice| (of.goal.clone(), slice.clone()))
        .collect();
    for found in removable(&listed, &main, agents, &shipped)
        .iter()
        .filter(|found| found.path != git.top())
    {
        let removed = clean(git, &found.path)
            && git
                .output(&[
                    OsStr::new("worktree"),
                    OsStr::new("remove"),
                    found.path.as_os_str(),
                ])
                .is_ok();
        let line = if removed {
            format!("removed worktree {}", found.path.display())
        } else {
            format!(
                "kept, it has changes: {}",
                removable_line(found, None, size(&found.path))
            )
        };
        writeln!(out, "{line}").ok();
    }
    fs::remove_dir(main.join(".shipit").join("wt").join(of.goal.to_string())).ok();
}

fn branches(git: &Git, of: &Belongs<'_>, out: &mut dyn Write) {
    let (Ok(found), Ok(listed)) = (slice_branches(git), list_worktrees(git)) else {
        return;
    };
    let local: Vec<String> = found
        .into_iter()
        .filter(|one| one.local)
        .map(|one| one.branch)
        .collect();
    let held: Vec<String> = listed.into_iter().filter_map(|one| one.branch).collect();
    for branch in branches_to_delete(of.goal, of.shipped, &local, &held) {
        let deleted = git
            .output(&[OsStr::new("branch"), OsStr::new("-D"), OsStr::new(&branch)])
            .is_ok();
        let line = if deleted {
            format!("deleted branch {branch}")
        } else {
            format!("kept branch {branch}: git refused to delete it (git branch -D {branch})")
        };
        writeln!(out, "{line}").ok();
    }
    for slice in of.shipped {
        let branch = slice_branch(of.goal, slice);
        if held.contains(&branch) && local.contains(&branch) {
            writeln!(out, "kept branch {branch}: a worktree has it checked out").ok();
        }
    }
}

// A goal whose roadmap cannot be read leaves its slice names in doubt, so only the goal's own
// folder goes then.
fn drafts(git: &Git, goals: &Goals, of: &Belongs<'_>, out: &mut dyn Write) {
    let slices: Vec<SliceName> = of
        .roadmap
        .elements
        .iter()
        .map(|element| element_name(element).clone())
        .collect();
    let others: Result<BTreeSet<SliceName>, ()> = goal_names(goals)
        .iter()
        .filter(|other| *other != of.goal)
        .map(|other| load_goal(goals, other).map_err(|_why| ()))
        .try_fold(BTreeSet::new(), |mut all, roadmap| {
            all.extend(
                roadmap?
                    .elements
                    .iter()
                    .map(|element| element_name(element).clone()),
            );
            Ok(all)
        });
    let names = match &others {
        Ok(others) => draft_names(of.goal, &slices, others),
        Err(()) => draft_names(of.goal, &[], &BTreeSet::new()),
    };
    for name in names {
        for kind in ["td", "drive"] {
            let shown = format!(".shipit/{kind}/{name}");
            let path = git.top().join(&shown);
            // A link is not followed: only a folder of the project's own is removed.
            let own = fs::symlink_metadata(&path).is_ok_and(|found| found.is_dir());
            if own && fs::remove_dir_all(&path).is_ok() {
                writeln!(out, "removed drafts {shown}").ok();
            }
        }
    }
}

// Both records are read and written under the agent record's lock: every session appends to
// them, and a line appended since the first read must not be lost.
fn trim_files(makers: &Path, sessions: &Path, goal: &GoalName, repo: &Path, out: &mut dyn Write) {
    let Ok(_lock) = lock_record(makers) else {
        return kept(makers, out);
    };
    let Some(maker_lines) = record_of(makers) else {
        return kept(makers, out);
    };
    let Some(session_lines) = record_of(sessions) else {
        return kept(sessions, out);
    };
    let trimmed = trim_records(&maker_lines, &session_lines, goal, repo);
    records(goal, makers, &trimmed.makers, out);
    records(goal, sessions, &trimmed.sessions, out);
}

// A record that is not there is empty; None when it cannot be read.
fn record_of(path: &Path) -> Option<String> {
    if exists(path) {
        read_text(path).ok()
    } else {
        Some(String::new())
    }
}

fn kept(path: &Path, out: &mut dyn Write) {
    writeln!(out, "kept {}: it cannot be written", path.display()).ok();
}

fn records(goal: &GoalName, path: &Path, found: &Rewrite, out: &mut dyn Write) {
    if found.removed == 0 {
        return;
    }
    let file = path.display().to_string();
    let done = if found.kept.trim().is_empty() {
        fs::remove_file(path).is_ok()
    } else {
        write_text_atomic(path, &found.kept).is_ok()
    };
    if done {
        writeln!(out, "{}", rewrite_line(goal, &file, found)).ok();
    } else {
        kept(path, out);
    }
}

#[cfg(test)]
mod tests {
    use std::thread;
    use std::time::Duration;

    use serde_json::json;

    use super::*;
    use crate::edge::testing::scratch;

    #[test]
    fn the_record_step_waits_for_the_record_lock() {
        let dir = scratch("record-step");
        let makers = dir.join("shipit-makers.jsonl");
        let sessions = dir.join("sessions.jsonl");
        let repo = dir.join("repo.git");
        let admitted = |goal: &str, call: &str| {
            let line = json!({"repo": repo.to_str(), "event": "admitted", "session": "s1",
                "call": call, "role": "maker", "model": "sonnet", "effort": "medium",
                "label": "a label", "goal": goal, "slice": "alpha", "owner_model": false,
                "time": "2026-12-24T09:00:00Z"});
            format!("{line}\n")
        };
        let (ours, other) = (admitted("demo", "t1"), admitted("other", "t2"));
        let both = format!("{ours}{other}");
        fs::write(&makers, &both).expect("writes");
        let held = lock_record(&makers).expect("locks");
        let step = thread::spawn({
            let (makers, sessions, repo) = (makers.clone(), sessions, repo.clone());
            move || {
                let goal = GoalName::parse("demo").expect("a goal name");
                let mut out = Vec::new();
                trim_files(&makers, &sessions, &goal, &repo, &mut out);
                String::from_utf8(out).expect("UTF-8")
            }
        });
        thread::sleep(Duration::from_millis(200));
        assert_eq!(fs::read_to_string(&makers).expect("reads"), both);
        drop(held);
        let told = step.join().expect("joins");
        assert_eq!(fs::read_to_string(&makers).expect("reads"), other);
        assert_eq!(
            told,
            format!("removed 1 line of goal demo from {}\n", makers.display())
        );
        fs::remove_dir_all(&dir).ok();
    }
}
