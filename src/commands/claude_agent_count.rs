use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::io::Write;
use std::path::Path;

use serde_json::Value;

use crate::edge::agent_store::{Ledger, remove_stale};
use crate::edge::check_env::branch_name;
use crate::edge::clock::now_utc;
use crate::edge::files::read_text;
use crate::edge::hook_process::{input_folder, read_hook_input, record_text, settle_project};
use crate::edge::records::{
    RunNotRecorded, agent_transcripts, append_line, append_run, append_session, goal_names,
    logbook_path, store_dir,
};
use crate::pure::agent_ledger::{
    Change, Entry, MAKERS_LOG, MakerRecord, admitted_of, agent_of_worktree, on_failure, on_start,
    on_stop, reconcile, record_line, recorded_agents, resumed_away, seconds, session_goals,
    subagent_context,
};
use crate::pure::claude_hook::{HookInput, MAKER, agent_call, gate_role, parse_input, safe_field};
use crate::pure::failure::Failure;
use crate::pure::goal::GoalName;
use crate::pure::review::tool;
use crate::pure::roadmap::SliceName;
use crate::pure::run_record::{
    Fold, Scope, SessionLine, Span, Who, agent_transcript, embedded_prices, open_spans, run_line,
    run_text, session_goals_of, session_role, session_text, split, usage,
};

pub(crate) const HIDDEN: bool = true;
pub(crate) const NEEDS_SETUP: bool = false;
pub(crate) const USAGE: &str =
    "usage: shipit claude-agent-count (the hook input is read from stdin)";
pub(crate) const SUMMARY: &str = "A Claude Code hook; reads one JSON event from stdin, keeps the count of the agents a session runs, and appends each agent run and each session's tokens, turns, minutes and dollars to the goal's run records; it prints nothing but a warning to a resumed isolated maker (SubagentStart additionalContext), and it never stops the work.";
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
                safe_field(input.agent_id.as_deref(), "agent_id")?,
                now,
            ),
            "SubagentStop" => on_stop(entries, safe_field(input.agent_id.as_deref(), "agent_id")?),
            "PostToolUseFailure" => on_failure(
                entries,
                safe_field(input.tool_use_id.as_deref(), "tool_use_id")?,
            ),
            // Without a list of background tasks the agents are left as they are.
            "Stop" => reconcile(entries, input.background_subagents.unwrap_or(usize::MAX)),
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
            ledger.clear();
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

// A start and a resume in a project pin it: see `settle_project`.
fn settle(input: &HookInput) -> Result<(), String> {
    if input.event == "SessionStart"
        && matches!(input.source.as_deref(), Some("startup" | "resume"))
    {
        settle_project(&input.cwd)
    } else {
        Ok(())
    }
}

fn resume_warning(agent: &str) -> String {
    format!(
        "ShipIt: not checked: agent {agent} is an isolated shipit:maker started again outside its worktree; stop and tell the lead to start a new maker (docs/claude-code.md, Parallel makers)"
    )
}

// A role's launch is told on its return: the run line pairs the agent with its call.
fn role_call(input: &HookInput) -> bool {
    input
        .tool_input
        .as_ref()
        .filter(|_| agent_call(input))
        .and_then(|tool_input| tool_input.get("subagent_type"))
        .and_then(Value::as_str)
        .is_some_and(|kind| gate_role(kind, None).is_some())
}

// The lines the commit hook reads, and the run line of every role, written whether or not the
// session has a ledger. A start of a launched maker that is not in its own worktree is a resume:
// it works outside the check's sight, and the warning is the text returned. Only a maker in its
// own worktree is recorded as one: a maker started in any other folder never had a worktree to
// check.
fn record_maker(input: &HookInput) -> Result<Option<String>, String> {
    let isolated_call = || {
        let tool_input = input.tool_input.as_ref().filter(|_| agent_call(input))?;
        let text = |key: &str| tool_input.get(key).and_then(Value::as_str);
        (text("subagent_type") == Some(MAKER) && text("isolation") == Some("worktree"))
            .then_some(())
    };
    let wanted = match input.event.as_str() {
        "PostToolUse" => role_call(input),
        "PostToolUseFailure" => isolated_call().is_some(),
        "SubagentStart" => input.agent_type.as_deref() == Some(MAKER),
        _ => false,
    };
    if !wanted {
        return Ok(None);
    }
    let Some(git) = input_folder(input) else {
        return Ok(None);
    };
    let session = safe_field(input.session_id.as_deref(), "session_id")?;
    let log = git
        .common_dir()
        .map_err(|failure| failure.message)?
        .join(MAKERS_LOG);
    let append = |record: &MakerRecord| {
        append_line(&log, &record_line(record)).map_err(|failure| failure.message)
    };
    match input.event.as_str() {
        "PostToolUse" => {
            let Some(agent) = input.launched_agent.as_deref() else {
                return Ok(None);
            };
            let call = safe_field(input.tool_use_id.as_deref(), "tool_use_id")?;
            let agent = safe_field(Some(agent), "agentId")?;
            if isolated_call().is_some() {
                append(&MakerRecord::Launched {
                    session: session.to_owned(),
                    call: call.to_owned(),
                    agent: agent.to_owned(),
                })?;
            }
            if role_call(input) {
                append(&MakerRecord::Run {
                    session: session.to_owned(),
                    call: call.to_owned(),
                    agent: agent.to_owned(),
                })?;
            }
            Ok(None)
        }
        "PostToolUseFailure" => {
            append(&MakerRecord::Failed {
                session: session.to_owned(),
                call: safe_field(input.tool_use_id.as_deref(), "tool_use_id")?.to_owned(),
            })?;
            Ok(None)
        }
        "SubagentStart" => {
            let agent = safe_field(input.agent_id.as_deref(), "agent_id")?;
            let warning = read_text(&log)
                .ok()
                .filter(|text| resumed_away(text, agent, &input.cwd))
                .map(|_text| resume_warning(agent));
            if agent_of_worktree(&input.cwd).as_deref() == Some(agent) {
                append(&MakerRecord::Maker {
                    session: session.to_owned(),
                    agent: agent.to_owned(),
                })?;
            }
            Ok(warning)
        }
        _ => Ok(None),
    }
}

// The run line of a role agent, read from its transcript: tokens, turns, minutes and dollars. A
// background agent is told at its stop. A foreground one stops before its call returns, when no
// run line pairs it with its call yet, so its call's return tells it; the return of a background
// agent's call comes at its launch, when there is nothing to read yet.
fn record_run(input: &HookInput) -> Result<(), String> {
    let launch = match input.event.as_str() {
        "SubagentStop" => false,
        "PostToolUse" if role_call(input) => true,
        _ => return Ok(()),
    };
    let Some(git) = input_folder(input) else {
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
    let Some(admitted) = admitted_of(&record_text(&git)?, agent) else {
        return Ok(());
    };
    let Some(goal) = admitted.goal.as_deref().and_then(GoalName::parse) else {
        return Ok(());
    };
    let lost = |why: String| if launch { Ok(()) } else { Err(why) };
    let Some(path) = agent_transcript(
        input.agent_transcript_path.as_deref(),
        input.transcript_path.as_deref(),
        session,
        agent,
    ) else {
        return lost(format!(
            "the hook input names no transcript; the run of agent {agent} is not recorded"
        ));
    };
    let Ok(text) = read_text(&path) else {
        return lost(format!(
            "no transcript at {}; the run of agent {agent} is not recorded",
            path.display()
        ));
    };
    let used = usage(session, Scope::Agent, text.lines(), &embedded_prices()?);
    if used.turns.is_empty() && (launch || used.lines == 0) {
        return Ok(());
    }
    let slice = admitted.slice.as_deref().and_then(SliceName::parse);
    let common = git.common_dir().map_err(|failure| failure.message)?;
    let store = store_dir(&common);
    // A role agent with no slice of its own is shared as a session is, among its one goal.
    let (take, shares) = if slice.is_none() {
        let goals = BTreeSet::from([goal.clone()]);
        let (take, shares) = split(&used, &goal, &goals, &spans_of(&store, &goals));
        (Some(take), shares)
    } else {
        (None, BTreeMap::new())
    };
    let who = Who {
        session: session.to_owned(),
        agent: Some(agent.to_owned()),
        role: admitted.role,
        label: Some(admitted.label),
        goal: goal.clone(),
        slice,
    };
    let line = run_line(&used, who, take, shares, &now_utc(), &tool());
    match append_run(&store, &goal, &run_text(&line)?) {
        Ok(()) | Err(RunNotRecorded::Completed) => Ok(()),
        Err(RunNotRecorded::NotInStore) => Err(format!(
            "goal {goal} is not in the store; the run of agent {agent} is not recorded"
        )),
        Err(RunNotRecorded::Write(why)) => Err(why),
    }
}

// The time each slice of these goals was open; a goal with no logbook has no span.
fn spans_of(
    store: &Path,
    goals: &BTreeSet<GoalName>,
) -> BTreeMap<GoalName, BTreeMap<SliceName, Span>> {
    goals
        .iter()
        .map(|goal| {
            let book = read_text(&logbook_path(store, goal)).unwrap_or_default();
            (goal.clone(), open_spans(&book))
        })
        .collect()
}

// Where a session's transcript is, noted when a session starts and when it runs a role agent, so
// that a session that has not ended can still be counted. A store that is not there is not made.
fn note_session(input: &HookInput) -> Result<(), String> {
    let noted = match input.event.as_str() {
        "SessionStart" => true,
        "PostToolUse" => role_call(input),
        _ => false,
    };
    let (true, Some(transcript), Some(git)) =
        (noted, input.transcript_path.as_ref(), input_folder(input))
    else {
        return Ok(());
    };
    let line = SessionLine {
        session: safe_field(input.session_id.as_deref(), "session_id")?.to_owned(),
        transcript: transcript.clone(),
        branch: branch_name(&git),
        time: now_utc(),
    };
    let common = git.common_dir().map_err(|failure| failure.message)?;
    append_session(&store_dir(&common), &session_text(&line)?)
}

// A session's run line for each goal it names, read from its transcript and from the transcripts
// of its agents that have no record of their own: their cost is the lead's work.
fn record_session(input: &HookInput) -> Result<(), String> {
    if input.event != "SessionEnd" {
        return Ok(());
    }
    let Some(git) = input_folder(input) else {
        return Ok(());
    };
    let session = safe_field(input.session_id.as_deref(), "session_id")?;
    let record = record_text(&git)?;
    let named = session_goals(&record, session);
    // A session that names no goal is not recorded, so a missing transcript is not told for it.
    let lost = |why: String| if named.is_empty() { Ok(()) } else { Err(why) };
    let Some(transcript) = input.transcript_path.as_deref() else {
        return lost(format!(
            "the hook input names no transcript; the run of session {session} is not recorded"
        ));
    };
    let Ok(text) = read_text(transcript) else {
        return lost(format!(
            "no transcript at {}; the run of session {session} is not recorded",
            transcript.display()
        ));
    };
    let prices = embedded_prices()?;
    let mut fold = Fold::new(session, Scope::Session, &prices);
    fold.feed(text.lines());
    let own = recorded_agents(&record);
    if let Some(folder) = transcript.parent() {
        let agents = agent_transcripts(&folder.join(session).join("subagents"));
        for (_id, path) in agents.iter().filter(|(id, _path)| !own.contains(id)) {
            if let Ok(text) = read_text(path) {
                fold.feed(text.lines());
            }
        }
    }
    let used = fold.finish();
    if used.lines == 0 {
        return Ok(());
    }
    let common = git.common_dir().map_err(|failure| failure.message)?;
    let store = store_dir(&common);
    let in_store: BTreeSet<GoalName> = goal_names(&store).into_iter().collect();
    let goals = session_goals_of(&named, &used.turns, &in_store);
    let spans = spans_of(&store, &goals);
    // A goal an admitted line names that is not in the store gets the same two answers.
    let missing: BTreeSet<GoalName> = named
        .iter()
        .filter_map(|name| GoalName::parse(name))
        .filter(|goal| !in_store.contains(goal))
        .collect();
    let (time, tool) = (now_utc(), tool());
    let mut told = Vec::new();
    for goal in goals.iter().chain(&missing) {
        let (role, slice) = session_role(&used.turns, goal);
        let (take, shares) = if slice.is_some() {
            (None, BTreeMap::new())
        } else {
            let (take, shares) = split(&used, goal, &goals, &spans);
            (Some(take), shares)
        };
        let who = Who {
            session: session.to_owned(),
            agent: None,
            role: role.to_owned(),
            label: None,
            goal: goal.clone(),
            slice,
        };
        let line = run_line(&used, who, take, shares, &time, &tool);
        match append_run(&store, goal, &run_text(&line)?) {
            Ok(()) | Err(RunNotRecorded::Completed) => {}
            Err(RunNotRecorded::NotInStore) => told.push(format!(
                "goal {goal} is not in the store; the run of session {session} is not recorded"
            )),
            Err(RunNotRecorded::Write(why)) => told.push(why),
        }
    }
    if told.is_empty() {
        Ok(())
    } else {
        Err(told.join("; "))
    }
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
            let settled = settle(&input);
            let recorded = record_maker(&input).map(|warning| {
                if let Some(text) = warning {
                    writeln!(out, "{}", subagent_context(&text)).ok();
                }
            });
            let ran = record_run(&input);
            let noted = note_session(&input);
            let ended = record_session(&input);
            let mut told: Vec<String> = [bookkeep(&input), settled, recorded, ran, noted, ended]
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
