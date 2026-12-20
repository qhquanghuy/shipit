use std::ffi::{OsStr, OsString};
use std::io::Write;

use crate::commands::setup::load_setup_table;
use crate::edge::git::Git;
use crate::edge::hook_process::shipit_project;
use crate::pure::agent_ledger::{CommitVerdict, commit_verdict};
use crate::pure::base_commit;
use crate::pure::failure::Failure;
use crate::pure::setup::HEAD;

pub(crate) const HIDDEN: bool = false;
pub(crate) const NEEDS_SETUP: bool = false;
pub(crate) const USAGE: &str = "usage: shipit pre-commit (git runs it from the pre-commit hook)";
pub(crate) const SUMMARY: &str = "Run by git's pre-commit hook: refuses a commit on the base branch (gate.base) of a ShipIt project, or in a slice's worktree that is not on that slice's branch, and passes every other commit; where HEAD is detached in a slice's worktree, it warns and passes.";
pub(crate) const EXITS: [&str; 4] = [
    "commit allowed (a warning may be printed)",
    "commit refused: on the base branch, or a slice's worktree off its slice branch",
    "usage error: an argument was given",
    "",
];

pub(crate) fn run(
    args: &[OsString],
    _out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), Failure> {
    if !args.is_empty() {
        return Err(Failure::usage(USAGE));
    }
    let Ok(git) = Git::find() else {
        return Ok(());
    };
    if !shipit_project(&git) {
        return Ok(());
    }
    let verdict = commit_verdict(git.top(), git.current_branch().as_deref());
    if let CommitVerdict::Refuse(text) = verdict {
        return Err(Failure::no(text));
    }
    if let CommitVerdict::Warn(text) = verdict {
        writeln!(err, "shipit: {text}").ok();
    }
    // A setup that does not load judges nothing: the commit that adopts ShipIt must pass.
    if let Some((setup, _table)) = load_setup_table(&git, OsStr::new(HEAD)).ok()
        && let Some(text) = base_commit::refusal(git.current_branch().as_deref(), &setup.gate.base)
    {
        return Err(Failure::no(text));
    }
    Ok(())
}
