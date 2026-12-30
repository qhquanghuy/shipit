use std::cell::LazyCell;
use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;

use crate::edge::agent_across::{Judged, judged, judged_then};
use crate::edge::agent_store::{Ledger, append_record, lock_makers, remove_stale};
use crate::edge::check_env::branch_name;
use crate::edge::clock::now_utc;
use crate::edge::git::Git;
use crate::edge::goal_place::owned_goal;
use crate::edge::home::user_folder;
use crate::edge::hook_process::{
    all_records, input_folder, other_shipit, read_hook_input, record_text, settle_project,
    shipit_project, standing,
};
use crate::edge::places::Repo;
use crate::edge::records::{
    RunNotRecorded, append_run, append_session, run_without_folder, transcript_bytes,
};
use crate::pure::agent_across::named_by;
use crate::pure::agent_ledger::{
    Change, Entry, MakerRecord, admitted_of, admitted_where, on_failure, on_start, on_stop,
    reconcile, record_line, seconds,
};
use crate::pure::claude_hook::{
    HookInput, MAKER, call_kind, gate_role, group_of, other_shipit_notice, parse_input, safe_field,
};
use crate::pure::failure::Failure;
use crate::pure::goal::GoalName;
use crate::pure::roadmap::SliceName;
use crate::pure::run_record::{
    SessionLine, agent_transcript, holds_reply, run_line, run_text, session_text,
};
use crate::pure::user_folder::{NO_USER_FOLDER, repo_record};

pub(crate) const HIDDEN: bool = true;
pub(crate) const NEEDS_SETUP: bool = false;
pub(crate) const USAGE: &str =
    "usage: shipit claude-agent-count (the hook input is read from stdin)";
pub(crate) const SUMMARY: &str = "A Claude Code hook; reads one JSON event from stdin, keeps the count of the agents a session runs, and appends a line for each role agent that ended to the goal's run records; it prints only a notice, at the start of a session, about another shipit on the PATH, and it never stops the work.";
pub(crate) const EXITS: [&str; 4] = [
    "done, or nothing to count (a failure is told on stderr)",
    "",
    "usage error: an argument was given",
    "",
];

const INPUT_LIMIT: usize = 8 * 1024 * 1024;

// What an event does to the ledger of its session; a session with no ledger has nothing to count.
fn bookkeep(input: &HookInput) -> Result<(), String> {
    let session = safe_field(input.session_id.as_deref(), "session_id")?;
    let now = seconds(&now_utc()).ok_or("cannot read the clock")?;
    let changes = |entries: &[Entry]| -> Result<Vec<Change>, String> {
        Ok(match input.event.as_str() {
            "SubagentStart" => on_start(
                entries,
                group_of(input.agent_type.as_deref()),
                safe_field(input.agent_id.as_deref(), "agent_id")?,
                now,
            ),
            "SubagentStop" => on_stop(entries, safe_field(input.agent_id.as_deref(), "agent_id")?),
            "PostToolUseFailure" => on_failure(
                entries,
                safe_field(input.tool_use_id.as_deref(), "tool_use_id")?,
            ),
            "Stop" => reconcile(entries, input.background_subagents.as_deref(), now),
            _ => Vec::new(),
        })
    };
    if input.event == "SessionStart" {
        // A start and a resume are new processes: no agent of an earlier run is alive, so its
        // entries are leaks. A compact, a clear and a fork go on in the same process.
        let source = input.source.as_deref();
        if matches!(source, Some("startup" | "resume"))
            && let Some(ledger) = Ledger::open(session, false)?
        {
            if source == Some("resume") {
                ledger.clear_agents()?;
            } else {
                ledger.clear();
            }
        }
        if source == Some("startup") {
            remove_stale(session)?;
        }
        return Ok(());
    }
    let Some(ledger) = Ledger::open(session, false)? else {
        return Ok(());
    };
    let held = ledger.locked()?;
    let changes = changes(&held.entries())?;
    held.apply(&changes)
}

// The first start names the folder the session stood in: a message sent by name is not checked, and
// can wake the agent in another one.
fn note_project(input: &HookInput) -> Result<(), String> {
    let role = input
        .agent_type
        .as_deref()
        .and_then(|kind| gate_role(kind, None));
    if input.event != "SubagentStart" || role.is_none() {
        return Ok(());
    }
    let session = safe_field(input.session_id.as_deref(), "session_id")?;
    let agent = safe_field(input.agent_id.as_deref(), "agent_id")?;
    let Some(ledger) = Ledger::open(session, false)? else {
        return Ok(());
    };
    if ledger.note(agent).is_some() {
        return Ok(());
    }
    ledger.write_note(agent, &standing(&input.cwd))
}

// The repository of the event: of the agent it tells of, else the session's folder. A stop has
// only the agent's id, and the session can have moved since the start, so the admitted line says it.
fn event_git(input: &HookInput) -> Result<Option<Git>, String> {
    if role_call(input) {
        return Ok(match judged(&named_by(input), &input.cwd)? {
            Judged::Here(_) => input_folder(input),
            Judged::There(git) => Some(git).filter(shipit_project),
        });
    }
    let here = input_folder(input);
    match stopped(input)? {
        None => Ok(here),
        Some((common, goal)) => judged_then(&goal, &common, here)
            .map(Some)
            .map_err(|failure| failure.message),
    }
}

// The git folder and the goal of the agent that stopped, where a run is to be recorded: not for
// one whose goal is completed by then. With no user folder there is no record at all.
fn stopped(input: &HookInput) -> Result<Option<(PathBuf, GoalName)>, String> {
    let (Some(agent), "SubagentStop", Some(user)) = (
        input.agent_id.as_deref(),
        input.event.as_str(),
        user_folder(),
    ) else {
        return Ok(None);
    };
    let started = admitted_where(&all_records()?, agent)
        .filter(|(_, line)| Some(line.session.as_str()) == input.session_id.as_deref())
        .and_then(|(common, line)| Some((common, GoalName::parse(line.goal.as_deref()?)?)));
    Ok(started.filter(|(_, goal)| {
        !matches!(
            run_without_folder(&user, goal),
            Some(RunNotRecorded::Completed)
        )
    }))
}

// Found when a part of the event first needs it: the stop of an agent reads the whole record for
// it, and the count comes before that.
type Found<'a> = dyn Fn() -> Result<Option<&'a Git>, String> + 'a;

fn begins(input: &HookInput) -> bool {
    input.event == "SessionStart" && matches!(input.source.as_deref(), Some("startup" | "resume"))
}

fn other_tool(input: &HookInput) -> Option<String> {
    begins(input).then(|| input_folder(input)).flatten()?;
    other_shipit().map(|path| other_shipit_notice(&path))
}

// A start and a resume in a project pin it, and so does a role's call: a session started in a parent
// folder has no start in the project. See `settle_project`.
fn settle(input: &HookInput, git: &Found<'_>) -> Result<(), String> {
    let pins = begins(input) || (input.event == "PostToolUse" && role_call(input));
    match pins.then(git).transpose()?.flatten() {
        Some(git) => settle_project(git.top()),
        None => Ok(()),
    }
}

// A role's launch is told on its return: the run line pairs the agent with its call.
fn role_call(input: &HookInput) -> bool {
    call_kind(input).is_some_and(|kind| gate_role(kind, None).is_some())
}

fn maker_call(input: &HookInput) -> bool {
    call_kind(input) == Some(MAKER)
}

// The lines the agent gate reads, and the run line of every role, written whether or not the
// session has a ledger.
fn record_maker(input: &HookInput, git: &Found<'_>) -> Result<(), String> {
    let record = match input.event.as_str() {
        "PostToolUse" if role_call(input) => {
            let Some(agent) = input.launched_agent.as_deref() else {
                return Ok(());
            };
            MakerRecord::Run {
                session: safe_field(input.session_id.as_deref(), "session_id")?.to_owned(),
                call: safe_field(input.tool_use_id.as_deref(), "tool_use_id")?.to_owned(),
                agent: safe_field(Some(agent), "agentId")?.to_owned(),
            }
        }
        "PostToolUseFailure" if maker_call(input) => MakerRecord::Failed {
            session: safe_field(input.session_id.as_deref(), "session_id")?.to_owned(),
            call: safe_field(input.tool_use_id.as_deref(), "tool_use_id")?.to_owned(),
        },
        _ => return Ok(()),
    };
    let Some(git) = git()? else {
        return Ok(());
    };
    let common = git.common_dir().map_err(|failure| failure.message)?;
    let line = repo_record(&common, &record_line(&record))?;
    append_record(&lock_makers()?, &line)
}

// The run line of a role agent: it tells that the agent ended. A background agent is told at its
// stop. A foreground one stops before its call returns, when no run line pairs it with its call
// yet, so its call's return tells it; the return of a background agent's call comes at its
// launch, when its transcript holds no reply yet.
fn record_run(input: &HookInput, git: &Found<'_>) -> Result<(), String> {
    let launch = match input.event.as_str() {
        "SubagentStop" => false,
        "PostToolUse" if role_call(input) => true,
        _ => return Ok(()),
    };
    let Some(git) = git()? else {
        return Ok(());
    };
    let agent = if launch {
        let Some(agent) = input.launched_agent.as_deref() else {
            return Ok(());
        };
        safe_field(Some(agent), "agentId")?
    } else {
        safe_field(input.agent_id.as_deref(), "agent_id")?
    };
    let session = safe_field(input.session_id.as_deref(), "session_id")?;
    let Some(admitted) = admitted_of(&record_text(git)?, agent) else {
        return Ok(());
    };
    let Some(goal) = admitted.goal.as_deref().and_then(GoalName::parse) else {
        return Ok(());
    };
    let replied = || {
        agent_transcript(
            input.agent_transcript_path.as_deref(),
            input.transcript_path.as_deref(),
            session,
            agent,
        )
        .and_then(|path| transcript_bytes(&path))
        .is_some_and(|bytes| holds_reply(&bytes))
    };
    if launch && !replied() {
        return Ok(());
    }
    let slice = admitted.slice.as_deref().and_then(SliceName::parse);
    let line = run_line(
        (session, agent),
        &admitted.role,
        (
            &goal.to_string(),
            slice.as_ref().map(ToString::to_string).as_deref(),
        ),
        &now_utc(),
    );
    let user = user_folder().ok_or_else(|| NO_USER_FOLDER.to_owned())?;
    match run_without_folder(&user, &goal) {
        Some(RunNotRecorded::Completed) => return Ok(()),
        Some(RunNotRecorded::NotInStore) => {
            return Err(format!(
                "goal {goal} is not in the store; the run of agent {agent} is not recorded"
            ));
        }
        None => {}
    }
    // A goal of the same name of another repository gets no line, and nothing is told.
    let Some(goal) = owned_goal(git, goal).map_err(|failure| failure.message)? else {
        return Ok(());
    };
    append_run(&goal, &run_text(&line)?)
}

// A session is noted when it starts and when it runs a role agent, so that the notice that a session
// is not in the record can tell. A folder that is not there is not made.
fn note_session(input: &HookInput, git: &Found<'_>) -> Result<(), String> {
    let noted = match input.event.as_str() {
        "SessionStart" => true,
        "PostToolUse" => role_call(input),
        _ => false,
    };
    let Some(transcript) = input.transcript_path.as_ref().filter(|_| noted) else {
        return Ok(());
    };
    let Some(git) = git()? else {
        return Ok(());
    };
    let line = SessionLine {
        session: safe_field(input.session_id.as_deref(), "session_id")?.to_owned(),
        transcript: transcript.clone(),
        branch: branch_name(git),
        time: now_utc(),
    };
    let common = git.common_dir().map_err(|failure| failure.message)?;
    let user = user_folder().ok_or_else(|| NO_USER_FOLDER.to_owned())?;
    append_session(
        &user,
        &Repo::of(&common),
        &repo_record(&common, &session_text(&line)?)?,
    )
}

pub(crate) fn run(
    args: &[OsString],
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), Failure> {
    if !args.is_empty() {
        return Err(Failure::usage(USAGE));
    }
    let done = read_hook_input(INPUT_LIMIT)
        .and_then(|bytes| parse_input(&bytes))
        .and_then(|input| {
            if let Some(notice) = other_tool(&input) {
                writeln!(out, "{notice}").ok();
            }
            let found = LazyCell::new(|| event_git(&input));
            let git = || found.as_ref().map(Option::as_ref).map_err(Clone::clone);
            let settled = settle(&input, &git);
            let recorded = record_maker(&input, &git);
            // The ledger before the transcript reads: they can take long, and a hook killed by
            // its timeout must not lose an agent's stop that the cap reads.
            let booked = bookkeep(&input);
            let placed = note_project(&input);
            let ran = record_run(&input, &git);
            let noted = note_session(&input, &git);
            let mut told: Vec<String> = [booked, placed, settled, recorded, ran, noted]
                .into_iter()
                .filter_map(Result::err)
                .collect();
            told.dedup();
            if told.is_empty() {
                Ok(())
            } else {
                Err(told.join("; "))
            }
        });
    if let Err(why) = done {
        writeln!(err, "shipit: agent count: {why}").ok();
    }
    Ok(())
}
