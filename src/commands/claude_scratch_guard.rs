use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;

use serde_json::Value;

use crate::edge::git::Git;
use crate::edge::home::home;
use crate::edge::hook_process::{
    gate_folder, main_top, own_worktree, project_dir, real_path, run_gate, shipit_project,
};
use crate::pure::claude_hook::{Answer, HookInput};
use crate::pure::failure::Failure;
use crate::pure::scratch_guard::{Call, Ground, Guarded, judge, normalize, write_targets};

pub(crate) const HIDDEN: bool = true;
pub(crate) const NEEDS_SETUP: bool = false;
pub(crate) const USAGE: &str =
    "usage: shipit claude-scratch-guard (the hook input is read from stdin)";
pub(crate) const SUMMARY: &str = "A Claude Code hook; reads one JSON event from stdin and prints nothing, one deny decision, or an additionalContext warning; it judges only a shipit:maker or a shipit:work-reviewer, and allows everything outside a ShipIt project.";
pub(crate) const EXITS: [&str; 4] = [
    "no decision, or one decision printed",
    "",
    "internal failure: the hook blocks",
    "",
];

fn unreadable(why: &str) -> Answer {
    Answer::Deny(format!(
        "ShipIt: the scratch guard cannot read the hook input ({why})."
    ))
}

// The session's project comes first, so an agent whose cwd left the repository is still judged
// against it; a session folder that is no ShipIt project falls back to the cwd's repository.
fn project(input: &HookInput) -> Option<Git> {
    project_dir()
        .into_iter()
        .chain([input.cwd.clone()])
        .find_map(|dir| Git::at(&dir).ok().filter(shipit_project))
}

// No git runs and no file is read before the agent type says the call is guarded: the lead's
// calls cost one JSON parse.
fn guard(input: &HookInput) -> Answer {
    let Some(who) = Guarded::of(input.agent_type.as_deref()) else {
        return Answer::Pass;
    };
    let Some(git) = project(input) else {
        return Answer::Pass;
    };
    let Some(main) = main_top(&git) else {
        return Answer::Pass;
    };
    let cwd = real_path(&input.cwd);
    let own = own_worktree(&cwd, &git, &main);
    let ground = Ground {
        main,
        own,
        cwd,
        home: home().map(|home| real_path(&home)),
    };
    let field = |key: &str| {
        input
            .tool_input
            .as_ref()
            .and_then(|tool_input| tool_input.get(key))
            .and_then(Value::as_str)
    };
    let has = |key: &str| {
        input
            .tool_input
            .as_ref()
            .is_some_and(|tool_input| tool_input.get(key).is_some())
    };
    match input.tool_name.as_deref() {
        // A Monitor that opens a WebSocket runs no command and writes no file, wherever it is.
        Some("Monitor") if has("ws") && !has("command") => Answer::Pass,
        Some("Bash" | "Monitor") => match field("command") {
            Some(command) => {
                let writes: Vec<PathBuf> =
                    write_targets(command, &ground.cwd, ground.home.as_deref())
                        .iter()
                        .map(|path| real_path(path))
                        .collect();
                judge(who, &Call::Run(command, &writes), &ground)
            }
            None => unreadable("the hook input has no tool_input.command"),
        },
        // A file tool takes "~" as a plain name, so no home folder is read into its path.
        Some("Write" | "Edit") => match field("file_path") {
            Some(file_path) => {
                let path = real_path(&normalize(&ground.cwd.join(file_path)));
                judge(who, &Call::Write(&path), &ground)
            }
            None => unreadable("the hook input has no tool_input.file_path"),
        },
        Some(_) | None => Answer::Pass,
    }
}

fn decide(input: &Result<HookInput, String>) -> Answer {
    match input {
        Ok(input) => guard(input),
        Err(why) if gate_folder(input).is_some() => unreadable(why),
        Err(_why) => Answer::Pass,
    }
}

pub(crate) fn run(
    args: &[OsString],
    out: &mut dyn Write,
    _err: &mut dyn Write,
) -> Result<(), Failure> {
    run_gate(args, out, USAGE, decide)
}
