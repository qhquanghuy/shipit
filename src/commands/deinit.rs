use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::commands::init::{
    exclude_path, hook_file_undo_at, hook_files, print_lines, settings_state, tracked,
};
use crate::edge::git::Git;
use crate::edge::private_stop::{
    GoalLogs, apply_undo, delete_stopped, goal_logs, old_names, put_notes_away, read_record,
    recorded_file, remove_empty, remove_work_folders, stopped_dir, work_folders,
};
use crate::edge::projectfiles::path_exists;
use crate::edge::setup_file::{chosen, private_record_file};
use crate::edge::slice_git::branch_tip;
use crate::pure::branch::slice_branch;
use crate::pure::failure::Failure;
use crate::pure::flags::unknown_argument;
use crate::pure::goal::GoalName;
use crate::pure::hooks::is_lefthook_local;
use crate::pure::private_init::{AGENT_WORKTREES, PrivateRecord, SETTINGS_LOCAL};
use crate::pure::private_stop::{
    FileUndo, NOT_IN_USE, STOPPED_THERE, Stop, StopPlan, Undo, exclude_part, exclude_undo,
    held_refusal, holds_refusal, hook_part, not_main, running, settings_part, settings_undo,
    stop_lines, stop_refusal, unreadable_record,
};
use crate::pure::roadmap::SliceName;
use crate::pure::setup_source::SetupSource;

pub(crate) const HIDDEN: bool = false;
pub(crate) const NEEDS_SETUP: bool = false;
pub(crate) const USAGE: &str = "usage: shipit deinit [--confirm | --delete]";
pub(crate) const SUMMARY: &str = "Stops a private setup: prints what it would take away and changes nothing; --confirm takes away the rules, hook lines and exclude lines that init --private added, the drafts, the work folders and the worktrees of ShipIt's own agents, and keeps the notes in .git/shipit-stopped; --delete deletes the notes too. Code, branches and goals stay; with a committed setup it removes nothing.";
pub(crate) const EXITS: [&str; 4] = [
    "printed what it would take away, or taken away",
    "stopping is refused",
    "usage error",
    "",
];

fn parse_args(args: &[OsString]) -> Result<Stop, Failure> {
    let (mut confirm, mut delete) = (false, false);
    for arg in args {
        match arg.to_str() {
            Some("--confirm") => confirm = true,
            Some("--delete") => delete = true,
            Some(_) | None => return Err(unknown_argument(arg, USAGE)),
        }
    }
    match (confirm, delete) {
        (true, true) => Err(Failure::usage(format!(
            "--confirm and --delete cannot be given together; {USAGE}"
        ))),
        (true, false) => Ok(Stop::Confirm),
        (false, true) => Ok(Stop::Delete),
        (false, false) => Ok(Stop::Show),
    }
}

// Every fact of a stop, read before the first change.
fn stop_plan(
    git: &Git,
    record: Option<&PrivateRecord>,
    stopped: bool,
    (goals, running): (GoalLogs, Vec<(GoalName, SliceName)>),
) -> Result<StopPlan, Failure> {
    let top = git.top();
    let common = git.common_dir()?;
    let roots = [top, common.as_path()];
    let settings_added = record.and_then(|record| record.settings.as_ref());
    let settings = FileUndo {
        path: SETTINGS_LOCAL.to_owned(),
        undo: settings_added.map_or(Undo::Nothing, |added| {
            let state = settings_state(git, tracked(git, SETTINGS_LOCAL));
            settings_undo(&state, &added.rules, added.created)
        }),
    };
    let hooks = hook_files(record)
        .into_iter()
        .map(|(file, entries)| FileUndo {
            path: top.join(file).display().to_string(),
            undo: hook_file_undo_at(git, &roots, file, &entries),
        })
        .collect();
    let (folders, agents_stay) = work_folders(git, &goals.agents)?;
    // While Claude Code's folder holds anything after the stop, git status must not show it.
    let excludes: Vec<String> = record
        .map(|record| record.excludes.clone())
        .unwrap_or_default()
        .into_iter()
        .filter(|line| !agents_stay || line.trim() != AGENT_WORKTREES)
        .collect();
    let exclude_file = exclude_path(git)?;
    let exclude = FileUndo {
        path: exclude_file.display().to_string(),
        undo: if excludes.is_empty() {
            Undo::Nothing
        } else {
            match recorded_file(&roots, &exclude_file, false) {
                Ok(Some(text)) => exclude_undo(&text, &excludes),
                Ok(None) => Undo::Nothing,
                Err(reason) => Undo::Kept(reason.to_owned()),
            }
        },
    };
    Ok(StopPlan {
        settings,
        rules: settings_added.map_or(0, |added| added.rules.len()),
        hooks,
        exclude,
        excludes,
        record: record.is_some(),
        folders,
        notes: true,
        stopped,
        user_folder: goals.user_folder,
        goals: goals.here,
        old_names: old_names(git)?,
        running,
    })
}

// In the order that lets a run stopped halfway run again: each undo is idempotent and the record
// goes last, with the notes.
fn apply_stop(git: &Git, plan: &StopPlan, stop: Stop, out: &mut dyn Write) -> Result<(), Failure> {
    remove_work_folders(git, &plan.folders, out);
    let top = git.top();
    apply_undo(
        &top.join(SETTINGS_LOCAL),
        &plan.settings.path,
        &plan.settings.undo,
        settings_part(&plan.settings, plan.rules),
        out,
    )?;
    let mut lefthook = false;
    for hook in &plan.hooks {
        let path = PathBuf::from(&hook.path);
        apply_undo(&path, &hook.path, &hook.undo, hook_part(hook), out)?;
        let changed = matches!(hook.undo, Undo::Delete | Undo::Write(_));
        lefthook |= changed
            && path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(is_lefthook_local);
    }
    apply_undo(
        Path::new(&plan.exclude.path),
        &plan.exclude.path,
        &plan.exclude.undo,
        exclude_part(&plan.exclude, &plan.excludes),
        out,
    )?;
    if lefthook {
        writeln!(out, "run lefthook install").ok();
    }
    put_notes_away(git, stop, out)?;
    remove_empty(&top.join(".claude"));
    Ok(())
}

// Refusals in this order: not the main working copy, no private setup in use, a record that
// cannot be read, --confirm over earlier stopped notes, a slice started and not shipped, a
// worktree that deinit would remove with uncommitted work or a lock, a folder that deinit would
// remove holding a worktree that it does not remove.
fn run_stop(git: &Git, stop: Stop, out: &mut dyn Write) -> Result<(), Failure> {
    let main = git.main_top()?;
    if main != git.top() {
        return Err(Failure::no(not_main(&main)));
    }
    let stopped = path_exists(&stopped_dir(git)?);
    if chosen(git)? != SetupSource::Private {
        return match (stop, stopped) {
            (Stop::Show, true) => {
                print_lines(&stop_lines(&StopPlan::only_stopped()), out);
                Ok(())
            }
            (Stop::Delete, true) => delete_stopped(git, out),
            (Stop::Confirm, _) | (Stop::Show | Stop::Delete, false) => Err(Failure::no(NOT_IN_USE)),
        };
    }
    let record = read_record(&private_record_file(git)?)
        .map_err(|why| Failure::no(unreadable_record(&why)))?;
    if stop == Stop::Confirm && stopped {
        return Err(Failure::no(STOPPED_THERE));
    }
    let goals = goal_logs(git)?;
    let running = running(&goals.logs, |goal, slice| {
        branch_tip(git, &slice_branch(goal, slice)).is_some()
    });
    match (stop, stop_refusal(&running, "nothing was removed")) {
        (Stop::Confirm | Stop::Delete, Some(refusal)) => return Err(Failure::no(refusal)),
        (Stop::Show, _) | (Stop::Confirm | Stop::Delete, None) => {}
    }
    let plan = stop_plan(git, record.as_ref(), stopped, (goals, running))?;
    match (
        stop,
        held_refusal(&plan.folders).or_else(|| holds_refusal(&plan.folders)),
    ) {
        (Stop::Confirm | Stop::Delete, Some(refusal)) => return Err(Failure::no(refusal)),
        (Stop::Show, _) | (Stop::Confirm | Stop::Delete, None) => {}
    }
    match stop {
        Stop::Show => {
            print_lines(&stop_lines(&plan), out);
            Ok(())
        }
        Stop::Confirm | Stop::Delete => apply_stop(git, &plan, stop, out),
    }
}

pub(crate) fn run(
    args: &[OsString],
    out: &mut dyn Write,
    _err: &mut dyn Write,
) -> Result<(), Failure> {
    let stop = parse_args(args)?;
    run_stop(&Git::find()?, stop, out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pure::testing::os;

    #[test]
    fn deinit_flags() {
        for (words, stop) in [
            (vec![], Stop::Show),
            (vec!["--confirm"], Stop::Confirm),
            (vec!["--delete"], Stop::Delete),
        ] {
            assert_eq!(parse_args(&os(&words)), Ok(stop), "{words:?}");
        }
        assert_eq!(
            parse_args(&os(&["--confirm", "--delete"])),
            Err(Failure::usage(format!(
                "--confirm and --delete cannot be given together; {USAGE}"
            )))
        );
        assert_eq!(
            parse_args(&os(&["--private"])),
            Err(Failure::usage(format!(
                "unknown argument '--private'; {USAGE}"
            )))
        );
    }
}
