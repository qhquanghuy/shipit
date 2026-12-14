use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;

use crate::edge::agent_store::Ledger;
use crate::edge::clock::now_utc;
use crate::edge::git::Git;
use crate::edge::hook_process::{read_hook_input, record_text, shipit_project};
use crate::edge::worktrees::{add_agent_worktree, ensure_slice_worktree};
use crate::pure::agent_ledger::{live_calls, live_maker_branches, seconds};
use crate::pure::branch::parse_slice_branch;
use crate::pure::claude_hook::{HookInput, HookPlace, hook_place, parse_input, safe_field};
use crate::pure::failure::Failure;
use crate::pure::worktrees::{agent_worktree, main_top, slice_worktree};

pub(crate) const HIDDEN: bool = true;
pub(crate) const NEEDS_SETUP: bool = false;
pub(crate) const USAGE: &str =
    "usage: shipit claude-worktree-create (the hook input is read from stdin)";
pub(crate) const SUMMARY: &str = "A Claude Code hook; reads one WorktreeCreate event from stdin and prints the path of the worktree the agent works in: the slice's worktree for the isolated shipit:maker of the session that is starting, else a new worktree under .claude/worktrees of the main working copy.";
pub(crate) const EXITS: [&str; 4] = [
    "the worktree path printed",
    "the worktree cannot be placed or made: the reason on stderr, and Claude Code fails that start",
    "usage error: an argument was given, the event has no name, or its cwd is outside git",
    "",
];

const INPUT_LIMIT: usize = 8 * 1024 * 1024;

// The subagent form of the name Claude Code gives the event: the form `agent_of_worktree` reads.
const SUBAGENT_PREFIX: &str = "agent-";

const UNCLEAR: &str = "cannot tell which starting agent this worktree is for: an isolated shipit:maker of this session is starting beside another agent";

// The branches of the session's makers that are starting, and how many starts are live, read
// under the ledger's lock, which the gate holds while it admits a start and writes its line. Where
// any of it cannot be read there is no maker: the maker lands in a default worktree and its
// `git switch` is the fail-safe.
fn starting_makers(git: &Git, input: &HookInput) -> Option<(Vec<String>, usize)> {
    if !shipit_project(git) {
        return None;
    }
    let session = safe_field(input.session_id.as_deref(), "session_id").ok()?;
    let ledger = Ledger::open(session, false).ok()??;
    let now = seconds(&now_utc())?;
    let held = ledger.locked().ok()?;
    let calls = live_calls(&held.entries(), now);
    let record = record_text(git).ok()?;
    Some((live_maker_branches(&record, session, &calls), calls.len()))
}

fn place(git: &Git, input: &HookInput, name: &str) -> Result<PathBuf, Failure> {
    let common = git.common_dir()?;
    let top = main_top(&common, git.top());
    let (makers, live) = if name.starts_with(SUBAGENT_PREFIX) {
        starting_makers(git, input).unwrap_or_default()
    } else {
        (Vec::new(), 0)
    };
    match hook_place(name.starts_with(SUBAGENT_PREFIX), &makers, live) {
        HookPlace::Slice(branch) => {
            let (goal, slice) = parse_slice_branch(&branch).ok_or_else(|| {
                Failure::no(format!(
                    "{branch} is not a slice branch; no worktree is made"
                ))
            })?;
            ensure_slice_worktree(git, &slice_worktree(&top, &goal, &slice), &branch)
        }
        HookPlace::Unclear => Err(Failure::no(UNCLEAR)),
        HookPlace::Default => {
            let path = agent_worktree(&top, name).map_err(Failure::no)?;
            add_agent_worktree(git, &path, name)
        }
    }
}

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
    let path = place(&git, &input, name)?;
    writeln!(out, "{}", path.display()).ok();
    Ok(())
}
