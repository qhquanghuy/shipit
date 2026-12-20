use std::ffi::OsString;
use std::io::Write;

use crate::edge::git::Git;
use crate::edge::hook_process::read_hook_input;
use crate::edge::worktrees::add_agent_worktree;
use crate::pure::claude_hook::parse_input;
use crate::pure::failure::Failure;
use crate::pure::worktrees::agent_worktree;

pub(crate) const HIDDEN: bool = true;
pub(crate) const NEEDS_SETUP: bool = false;
pub(crate) const USAGE: &str =
    "usage: shipit claude-worktree-create (the hook input is read from stdin)";
pub(crate) const SUMMARY: &str = "A Claude Code hook; reads one WorktreeCreate event from stdin and prints the path of a new worktree under .claude/worktrees of the main working copy for the agent.";
pub(crate) const EXITS: [&str; 4] = [
    "the worktree path printed",
    "the worktree cannot be made: the reason on stderr, and Claude Code fails that start",
    "usage error: an argument was given, the event has no name, or its cwd is outside git",
    "",
];

const INPUT_LIMIT: usize = 8 * 1024 * 1024;

pub(crate) fn run(
    args: &[OsString],
    out: &mut dyn Write,
    _err: &mut dyn Write,
) -> Result<(), Failure> {
    if !args.is_empty() {
        return Err(Failure::usage(USAGE));
    }
    let input = read_hook_input(INPUT_LIMIT)
        .and_then(|bytes| parse_input(&bytes))
        .map_err(|why| Failure::usage(format!("{why}; {USAGE}")))?;
    let name = input
        .name
        .as_deref()
        .filter(|name| !name.is_empty())
        .ok_or_else(|| Failure::usage(format!("the event has no name; {USAGE}")))?;
    let git = Git::at(&input.cwd)?;
    let top = git.main_top()?;
    let path = agent_worktree(&top, name).map_err(Failure::no)?;
    let made = add_agent_worktree(&git, &path, name)?;
    writeln!(out, "{}", made.display()).ok();
    Ok(())
}
