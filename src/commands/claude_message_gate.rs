use std::ffi::OsString;
use std::io::Write;

use serde_json::Value;

use crate::edge::agent_store::Ledger;
use crate::edge::git::Git;
use crate::edge::hook_process::{exists, run_gate};
use crate::pure::agent_ledger::{message_refusal, safe_id};
use crate::pure::claude_hook::{Answer, HookInput};
use crate::pure::failure::Failure;

pub(crate) const HIDDEN: bool = true;
pub(crate) const NEEDS_SETUP: bool = false;
pub(crate) const USAGE: &str =
    "usage: shipit claude-message-gate (the hook input is read from stdin)";
pub(crate) const SUMMARY: &str = "A Claude Code hook; reads one JSON event from stdin and prints nothing, or one deny decision for a message to an agent of another project than the session's folder.";
pub(crate) const EXITS: [&str; 4] = [
    "no decision, or one decision printed",
    "",
    "usage error: an argument was given",
    "",
];

// Every doubt passes: a message is no start. Git runs only for an agent that has a note.
fn refusal(input: &HookInput) -> Option<String> {
    let to = input
        .tool_input
        .as_ref()?
        .get("to")
        .and_then(Value::as_str)
        .filter(|to| safe_id(to))?;
    let session = input.session_id.as_deref().filter(|id| safe_id(id))?;
    // A project that is gone cannot be gone back to.
    let note = Ledger::open(session, false)
        .ok()??
        .note(to)
        .filter(|note| exists(&note.folder))?;
    let here = Git::at(&input.cwd)
        .ok()
        .and_then(|git| git.common_dir().ok());
    message_refusal(to, &note, here.as_deref(), &input.cwd)
}

fn decide(input: &Result<HookInput, String>) -> Answer {
    input
        .as_ref()
        .ok()
        .and_then(refusal)
        .map_or(Answer::Pass, Answer::Deny)
}

pub(crate) fn run(
    args: &[OsString],
    out: &mut dyn Write,
    _err: &mut dyn Write,
) -> Result<(), Failure> {
    run_gate(args, out, USAGE, decide)
}
