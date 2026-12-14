// Which agents a session runs, and which maker worktree belongs to which slice. How many agents a
// session has running is kept as one entry per agent or per start in flight. The files are the
// edge's; what an entry means, what each hook event does to the entries, and what a commit in a
// maker's worktree may do, is decided here.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::pure::branch::{parse_slice_branch, slice_branch};
use crate::pure::claude_hook::BRANCH_LINE;
use crate::pure::hooks::{GitHook, already_installed};
use crate::pure::worktrees::slice_of_worktree;

// A start that never became an agent (another hook may refuse the call) stops counting after
// this long.
const RESERVATION_SECONDS: i64 = 120;
const STALE_SECONDS: i64 = 7 * 24 * 60 * 60;
const MAX_ID: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Entry {
    Reserved { tool_use_id: String, at: i64 },
    Running { agent_id: String, at: i64 },
}

impl Entry {
    const fn at(&self) -> i64 {
        match self {
            Self::Reserved { at, .. } | Self::Running { at, .. } => *at,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Change {
    Write(Entry),
    Remove(Entry),
}

// An id becomes a file name: nothing else may be in it.
pub(crate) fn safe_id(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_ID
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

// Times are kept as `YYYY-MM-DDTHH:MM:SSZ`, in UTC, the one form ShipIt writes. The calendar is
// the proleptic Gregorian one, in Howard Hinnant's day arithmetic: eras of 400 years, years that
// start on March 1st so the leap day comes last.
const DAY: i64 = 24 * 60 * 60;
const ERA_DAYS: i64 = 146_097;
// Days from 0000-03-01 to 1970-01-01.
const EPOCH_SHIFT: i64 = 719_468;

fn days_since_1970(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let year_of_era = year.rem_euclid(400);
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    year.div_euclid(400) * ERA_DAYS + day_of_era - EPOCH_SHIFT
}

fn date_of(days: i64) -> (i64, i64, i64) {
    let days = days + EPOCH_SHIFT;
    let day_of_era = days.rem_euclid(ERA_DAYS);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_from_march = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_from_march + 2) / 5 + 1;
    let month = (month_from_march + 2) % 12 + 1;
    let year = days.div_euclid(ERA_DAYS) * 400 + year_of_era + i64::from(month <= 2);
    (year, month, day)
}

fn digits(text: &str, width: usize) -> Option<i64> {
    if text.len() == width && text.bytes().all(|byte| byte.is_ascii_digit()) {
        text.parse().ok()
    } else {
        None
    }
}

// Only the form ShipIt writes is a time. A date that does not exist (a February 30th, a month 13,
// a day 0) is none: only a real date comes back from its own day count.
pub(crate) fn seconds(utc: &str) -> Option<i64> {
    let (date, clock) = utc.strip_suffix('Z')?.split_once('T')?;
    let (year, rest) = date.split_once('-')?;
    let (month, day) = rest.split_once('-')?;
    let (hour, rest) = clock.split_once(':')?;
    let (minute, second) = rest.split_once(':')?;
    let (year, month, day) = (digits(year, 4)?, digits(month, 2)?, digits(day, 2)?);
    let (hour, minute, second) = (digits(hour, 2)?, digits(minute, 2)?, digits(second, 2)?);
    let days = days_since_1970(year, month, day);
    let real = date_of(days) == (year, month, day) && hour < 24 && minute < 60 && second < 60;
    real.then_some(days * DAY + hour * 3600 + minute * 60 + second)
}

// A time outside the years 0000 to 9999 has no text in that form.
pub(crate) fn utc_text(at: i64) -> String {
    let (year, month, day) = date_of(at.div_euclid(DAY));
    let second = at.rem_euclid(DAY);
    if (0..=9999).contains(&year) {
        format!(
            "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
            second / 3600,
            second % 3600 / 60,
            second % 60
        )
    } else {
        String::new()
    }
}

pub(crate) fn file_name(entry: &Entry) -> String {
    match entry {
        Entry::Reserved { tool_use_id, .. } => format!("r-{tool_use_id}"),
        Entry::Running { agent_id, .. } => format!("a-{agent_id}"),
    }
}

// The file name says which entry it is and its text when it was written; a file that is neither
// is not an entry.
pub(crate) fn parse_entry(name: &str, text: &str) -> Option<Entry> {
    let at = seconds(text.trim())?;
    if let Some(id) = name.strip_prefix("r-").filter(|id| safe_id(id)) {
        return Some(Entry::Reserved {
            tool_use_id: id.to_owned(),
            at,
        });
    }
    let id = name.strip_prefix("a-").filter(|id| safe_id(id))?;
    Some(Entry::Running {
        agent_id: id.to_owned(),
        at,
    })
}

fn in_flight(at: i64, now: i64) -> bool {
    now.saturating_sub(at) < RESERVATION_SECONDS
}

pub(crate) fn live(entries: &[Entry], now: i64) -> usize {
    entries
        .iter()
        .filter(|entry| match entry {
            Entry::Running { .. } => true,
            Entry::Reserved { at, .. } => in_flight(*at, now),
        })
        .count()
}

// The calls whose start is still in flight; the gate and the worktree hook both read them.
pub(crate) fn live_calls(entries: &[Entry], now: i64) -> Vec<String> {
    entries
        .iter()
        .filter_map(|entry| match entry {
            Entry::Reserved { tool_use_id, at } if in_flight(*at, now) => Some(tool_use_id.clone()),
            Entry::Reserved { .. } | Entry::Running { .. } => None,
        })
        .collect()
}

pub(crate) fn admit(entries: &[Entry], now: i64, cap: u64) -> Result<(), String> {
    let running = live(entries, now);
    if u64::try_from(running).is_ok_and(|running| running < cap) {
        return Ok(());
    }
    Err(format!(
        "ShipIt: {running} agents are already running in this session; the setup allows {cap} ([agents.parallel] agents). Wait for one to finish, then start it again."
    ))
}

fn oldest<'a>(entries: impl Iterator<Item = &'a Entry>) -> Option<&'a Entry> {
    entries.min_by_key(|entry| (entry.at(), file_name(entry)))
}

// A start that was admitted turns its reservation into an agent. One with no reservation (an
// agent that was resumed, or a teammate's message) is counted too, if it is not counted yet.
pub(crate) fn on_start(entries: &[Entry], agent_id: &str, now: i64) -> Vec<Change> {
    let counted = entries
        .iter()
        .any(|entry| matches!(entry, Entry::Running { agent_id: id, .. } if id == agent_id));
    if counted {
        return Vec::new();
    }
    let running = Entry::Running {
        agent_id: agent_id.to_owned(),
        at: now,
    };
    let reservation = oldest(entries.iter().filter(|entry| {
        matches!(entry, Entry::Reserved { at, .. } if now.saturating_sub(*at) < RESERVATION_SECONDS)
    }));
    let mut changes: Vec<Change> = reservation
        .map(|entry| Change::Remove(entry.clone()))
        .into_iter()
        .collect();
    changes.push(Change::Write(running));
    changes
}

pub(crate) fn on_stop(entries: &[Entry], agent_id: &str) -> Vec<Change> {
    entries
        .iter()
        .filter(|entry| matches!(entry, Entry::Running { agent_id: id, .. } if id == agent_id))
        .map(|entry| Change::Remove(entry.clone()))
        .collect()
}

pub(crate) fn on_failure(entries: &[Entry], tool_use_id: &str) -> Vec<Change> {
    entries
        .iter()
        .filter(
            |entry| matches!(entry, Entry::Reserved { tool_use_id: id, .. } if id == tool_use_id),
        )
        .map(|entry| Change::Remove(entry.clone()))
        .collect()
}

// When the turn ends no start is in flight, and no more agents run than the session lists as
// background tasks: the oldest entries beyond that are leaks.
pub(crate) fn reconcile(entries: &[Entry], background_subagents: usize) -> Vec<Change> {
    let mut running: Vec<&Entry> = entries
        .iter()
        .filter(|entry| matches!(entry, Entry::Running { .. }))
        .collect();
    running.sort_by_key(|entry| (entry.at(), file_name(entry)));
    let extra = running.len().saturating_sub(background_subagents);
    let reservations = entries
        .iter()
        .filter(|entry| matches!(entry, Entry::Reserved { .. }));
    reservations
        .chain(running.into_iter().take(extra))
        .map(|entry| Change::Remove(entry.clone()))
        .collect()
}

// A ledger started more than a week ago is taken to belong to a session that is gone: the start
// time is written once, so a session that runs longer loses its count when another session
// starts (a known limit, in the docs). One with no readable start time is not judged.
pub(crate) fn is_stale(started: Option<&str>, now: i64) -> bool {
    started
        .and_then(|text| seconds(text.trim()))
        .is_some_and(|at| now.saturating_sub(at) > STALE_SECONDS)
}

// Outside the store folder: the store's layout is docs/store.md's, and this file is the agent hooks'.
pub(crate) const MAKERS_LOG: &str = "shipit-makers.jsonl";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "kebab-case")]
pub(crate) enum MakerRecord {
    Start {
        session: String,
        call: String,
        branch: String,
    },
    Launched {
        session: String,
        call: String,
        agent: String,
    },
    Maker {
        session: String,
        agent: String,
    },
    // The call returned an error: nothing was launched, so its start claims no worktree.
    Failed {
        session: String,
        call: String,
    },
    Admitted(Admitted),
    // The agent id of a role's call, told when the call returns; the call pairs it with its admitted line.
    Run {
        session: String,
        call: String,
        agent: String,
    },
}

// What the agent gate admitted: the proof of the role, the model and the label an agent started
// with. The call id pairs it with the later lines of the same call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Admitted {
    pub(crate) session: String,
    pub(crate) call: String,
    pub(crate) role: String,
    pub(crate) model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) effort: Option<String>,
    pub(crate) label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) goal: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) slice: Option<String>,
    pub(crate) owner_model: bool,
    pub(crate) time: String,
}

pub(crate) fn admitted(log: &str) -> Vec<Admitted> {
    records(log)
        .into_iter()
        .filter_map(|record| match record {
            MakerRecord::Admitted(line) => Some(line),
            MakerRecord::Start { .. }
            | MakerRecord::Launched { .. }
            | MakerRecord::Maker { .. }
            | MakerRecord::Failed { .. }
            | MakerRecord::Run { .. } => None,
        })
        .collect()
}

// The admitted line of an agent's call: its run line names its session and call, and the admitted
// line of that call holds the model, the role and the goal.
pub(crate) fn admitted_of(log: &str, agent: &str) -> Option<Admitted> {
    let records = records(log);
    let (session, call) = records.iter().find_map(|record| match record {
        MakerRecord::Run {
            session,
            call,
            agent: ran,
        } if ran == agent => Some((session, call)),
        MakerRecord::Run { .. }
        | MakerRecord::Start { .. }
        | MakerRecord::Launched { .. }
        | MakerRecord::Maker { .. }
        | MakerRecord::Failed { .. }
        | MakerRecord::Admitted(_) => None,
    })?;
    records.iter().find_map(|record| match record {
        MakerRecord::Admitted(line) if line.session == *session && line.call == *call => {
            Some(line.clone())
        }
        MakerRecord::Admitted(_)
        | MakerRecord::Run { .. }
        | MakerRecord::Start { .. }
        | MakerRecord::Launched { .. }
        | MakerRecord::Maker { .. }
        | MakerRecord::Failed { .. } => None,
    })
}

// The goals of the admitted lines of one session.
pub(crate) fn session_goals(log: &str, session: &str) -> BTreeSet<String> {
    admitted(log)
        .into_iter()
        .filter(|line| line.session == session)
        .filter_map(|line| line.goal)
        .collect()
}

// The sessions with an admitted line of the goal, read in one pass over the record.
pub(crate) fn goal_sessions(log: &str, goal: &str) -> BTreeSet<String> {
    admitted(log)
        .into_iter()
        .filter(|line| line.goal.as_deref() == Some(goal))
        .map(|line| line.session)
        .collect()
}

// The agents whose run a goal's records hold on their own: the run line of a call whose admitted
// line has a goal. An agent id is unique, and an agent that outlives its session has its run line
// under the old one, so the lines of every session are read.
pub(crate) fn recorded_agents(log: &str) -> BTreeSet<String> {
    agents_admitted_where(log, |line| line.goal.is_some())
}

// The agents of the run lines whose admitted line names the goal.
pub(crate) fn goal_agents(log: &str, goal: &str) -> BTreeSet<String> {
    agents_admitted_where(log, |line| line.goal.as_deref() == Some(goal))
}

// The goal's agents, each with the admitted line `admitted_of` gives it, from one read of the
// record: the record only grows, so a lookup per agent would cost its length each time.
pub(crate) fn goal_runs(log: &str, goal: &str) -> Vec<(String, Option<Admitted>)> {
    let records = records(log);
    let mut first_admitted: BTreeMap<(&str, &str), &Admitted> = BTreeMap::new();
    let mut first_run: BTreeMap<&str, (&str, &str)> = BTreeMap::new();
    for record in &records {
        match record {
            MakerRecord::Admitted(line) => {
                first_admitted
                    .entry((line.session.as_str(), line.call.as_str()))
                    .or_insert(line);
            }
            MakerRecord::Run {
                session,
                call,
                agent,
            } => {
                first_run
                    .entry(agent.as_str())
                    .or_insert((session.as_str(), call.as_str()));
            }
            MakerRecord::Start { .. }
            | MakerRecord::Launched { .. }
            | MakerRecord::Maker { .. }
            | MakerRecord::Failed { .. } => {}
        }
    }
    agents_where(&records, |line| line.goal.as_deref() == Some(goal))
        .into_iter()
        .map(|agent| {
            let line = first_run
                .get(agent.as_str())
                .and_then(|key| first_admitted.get(key))
                .map(|line| (*line).clone());
            (agent, line)
        })
        .collect()
}

fn agents_admitted_where(log: &str, wanted: impl Fn(&Admitted) -> bool) -> BTreeSet<String> {
    agents_where(&records(log), wanted)
}

fn agents_where(records: &[MakerRecord], wanted: impl Fn(&Admitted) -> bool) -> BTreeSet<String> {
    let with_goal: BTreeSet<(&str, &str)> = records
        .iter()
        .filter_map(|record| match record {
            MakerRecord::Admitted(line) if wanted(line) => {
                Some((line.session.as_str(), line.call.as_str()))
            }
            MakerRecord::Admitted(_)
            | MakerRecord::Run { .. }
            | MakerRecord::Start { .. }
            | MakerRecord::Launched { .. }
            | MakerRecord::Maker { .. }
            | MakerRecord::Failed { .. } => None,
        })
        .collect();
    records
        .iter()
        .filter_map(|record| match record {
            MakerRecord::Run {
                session,
                call,
                agent,
            } if with_goal.contains(&(session.as_str(), call.as_str())) => Some(agent.clone()),
            MakerRecord::Run { .. }
            | MakerRecord::Admitted(_)
            | MakerRecord::Start { .. }
            | MakerRecord::Launched { .. }
            | MakerRecord::Maker { .. }
            | MakerRecord::Failed { .. } => None,
        })
        .collect()
}

pub(crate) fn record_line(record: &MakerRecord) -> String {
    // Strings and nothing else are serialized, which cannot fail.
    let mut line = serde_json::to_string(record).unwrap_or_default();
    line.push('\n');
    line
}

fn parse_record(line: &str) -> Option<MakerRecord> {
    serde_json::from_str(line).ok()
}

fn records(log: &str) -> Vec<MakerRecord> {
    log.lines().filter_map(parse_record).collect()
}

// The branches an isolated maker of this session is still starting: its start line is written
// with its reservation, and a launch that failed has no start to wait for.
pub(crate) fn live_maker_branches(log: &str, session: &str, live_calls: &[String]) -> Vec<String> {
    let records = records(log);
    let failed = |call: &str| {
        records.iter().any(|record| {
            matches!(record, MakerRecord::Failed { session: s, call: c } if s == session && c == call)
        })
    };
    records
        .iter()
        .filter_map(|record| match record {
            MakerRecord::Start {
                session: s,
                call,
                branch,
            } if s == session && live_calls.contains(call) && !failed(call) => Some(branch.clone()),
            MakerRecord::Start { .. }
            | MakerRecord::Launched { .. }
            | MakerRecord::Maker { .. }
            | MakerRecord::Failed { .. }
            | MakerRecord::Admitted(_)
            | MakerRecord::Run { .. } => None,
        })
        .collect()
}

// The branches of the makers that were launched and have not ended: the launch line of a call
// pairs its start line with the agent, and the ledger keeps the agent until its stop.
pub(crate) fn running_maker_branches(log: &str, entries: &[Entry]) -> Vec<String> {
    let records = records(log);
    let up = |agent: &str| {
        entries
            .iter()
            .any(|entry| matches!(entry, Entry::Running { agent_id, .. } if agent_id == agent))
    };
    records
        .iter()
        .filter_map(|record| match record {
            MakerRecord::Start {
                session,
                call,
                branch,
            } => records
                .iter()
                .any(|other| {
                    matches!(other, MakerRecord::Launched { session: s, call: c, agent }
                        if s == session && c == call && up(agent))
                })
                .then(|| branch.clone()),
            MakerRecord::Launched { .. }
            | MakerRecord::Maker { .. }
            | MakerRecord::Failed { .. }
            | MakerRecord::Admitted(_)
            | MakerRecord::Run { .. } => None,
        })
        .collect()
}

// The branch a prompt names with `shipit-branch:` lines, read as the review gate reads them: the
// first word after the colon, a trailing full stop dropped. Two different names, or an empty one,
// are refused in the review gate's own words.
pub(crate) fn branch_line(prompt: &str) -> Result<Option<&str>, &'static str> {
    let mut named: Vec<&str> = Vec::new();
    for line in prompt.lines() {
        let Some(rest) = line.trim().strip_prefix(BRANCH_LINE) else {
            continue;
        };
        let word = rest
            .split_whitespace()
            .next()
            .map(|word| word.trim_end_matches('.'))
            .filter(|word| !word.is_empty())
            .ok_or("the shipit-branch line names no branch")?;
        if !named.contains(&word) {
            named.push(word);
        }
    }
    match named.as_slice() {
        [] => Ok(None),
        [branch] => Ok(Some(branch)),
        [_, _, ..] => Err("the prompt names two branches"),
    }
}

// The worktree Claude Code made for agent <id>: `<anything>/.claude/worktrees/agent-<id>`.
pub(crate) fn agent_of_worktree(top: &Path) -> Option<String> {
    let id = top.file_name()?.to_str()?.strip_prefix("agent-")?;
    let worktrees = top.parent()?;
    let claude = worktrees.parent()?;
    (worktrees.file_name()? == "worktrees" && claude.file_name()? == ".claude" && safe_id(id))
        .then(|| id.to_owned())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MakerSlice {
    NoRecord,
    Known(String),
    Unknown,
}

// The call that launched the agent, and then the start of that same call: the pairing is exact,
// in any order of the lines.
pub(crate) fn maker_slice(log: &str, agent: &str) -> MakerSlice {
    let records = records(log);
    let launched = records.iter().find_map(|record| match record {
        MakerRecord::Launched {
            session,
            call,
            agent: launched,
        } if launched == agent => Some((session, call)),
        MakerRecord::Launched { .. }
        | MakerRecord::Start { .. }
        | MakerRecord::Maker { .. }
        | MakerRecord::Failed { .. }
        | MakerRecord::Admitted(_)
        | MakerRecord::Run { .. } => None,
    });
    if let Some((launched_session, launched_call)) = launched {
        let start = records.iter().find_map(|record| match record {
            MakerRecord::Start {
                session,
                call,
                branch,
            } if session == launched_session && call == launched_call => Some(branch),
            MakerRecord::Start { .. }
            | MakerRecord::Launched { .. }
            | MakerRecord::Maker { .. }
            | MakerRecord::Failed { .. }
            | MakerRecord::Admitted(_)
            | MakerRecord::Run { .. } => None,
        });
        return start.map_or(MakerSlice::Unknown, |branch| {
            MakerSlice::Known(branch.clone())
        });
    }
    let started = records
        .iter()
        .any(|record| matches!(record, MakerRecord::Maker { agent: made, .. } if made == agent));
    if started {
        MakerSlice::Unknown
    } else {
        MakerSlice::NoRecord
    }
}

// A SubagentStart of an agent the log knows as a launched isolated maker, outside its own
// worktree and outside the worktree of its slice: a resume. A maker with no launch line may be one
// that never had a worktree of its own.
pub(crate) fn resumed_away(log: &str, agent: &str, cwd: &Path) -> bool {
    records(log).iter().any(
        |record| matches!(record, MakerRecord::Launched { agent: launched, .. } if launched == agent),
    ) && agent_of_worktree(cwd).as_deref() != Some(agent)
        && !in_slice_worktree(log, agent, cwd)
}

// Only a known slice counts: the launch line comes before or after the start, never both missing.
fn in_slice_worktree(log: &str, agent: &str, cwd: &Path) -> bool {
    let here = slice_of_worktree(cwd);
    match maker_slice(log, agent) {
        MakerSlice::Known(branch) => here.is_some() && parse_slice_branch(&branch) == here,
        MakerSlice::NoRecord | MakerSlice::Unknown => false,
    }
}

// A start that no launch or failure has claimed: a foreground maker, whose launch is told only
// when it ends, or a start whose launch line was lost.
fn unpaired_start(log: &str, branch: &str) -> bool {
    let records = records(log);
    records.iter().any(|record| match record {
        MakerRecord::Start {
            session,
            call,
            branch: named,
        } if named == branch => !records.iter().any(|other| {
            matches!(other, MakerRecord::Launched { session: s, call: c, .. } | MakerRecord::Failed { session: s, call: c } if s == session && c == call)
        }),
        MakerRecord::Start { .. }
        | MakerRecord::Launched { .. }
        | MakerRecord::Maker { .. }
        | MakerRecord::Failed { .. }
        | MakerRecord::Admitted(_)
        | MakerRecord::Run { .. } => false,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CommitVerdict {
    Pass,
    Warn(String),
    Refuse(String),
}

const UNKNOWN_SLICE: &str = "not checked: this maker's slice branch is not known; start it again with run_in_background (docs/claude-code.md, Parallel makers)";

fn refusal(branch: &str) -> String {
    format!(
        "this worktree is shipit:maker's for {branch}; commit there: git switch {branch} (docs/claude-code.md, Parallel makers)"
    )
}

fn detached(branch: &str) -> String {
    format!(
        "not checked: HEAD is detached in this maker's worktree, so its commit cannot be matched to its slice branch {branch} (docs/claude-code.md, Parallel makers)"
    )
}

const NO_COMMIT_LINE: &str = "not checked: the pre-commit hook of this worktree has no shipit pre-commit line, so a commit here may not be checked (docs/claude-code.md, Parallel makers)";

fn unpaired(branch: &str) -> String {
    format!(
        "not checked: no maker record names this worktree, but a maker was started for {branch} (docs/claude-code.md, Parallel makers)"
    )
}

// The refusals are a slice's worktree, or a known maker's worktree, on a branch that is not the
// slice's; every doubt passes, silent or with a warning. A detached HEAD is a rebase stop or an
// amend, no switch away. A slice's worktree needs no record: its path names its branch.
pub(crate) fn commit_verdict(top: &Path, branch: Option<&str>, log: Option<&str>) -> CommitVerdict {
    if let Some((goal, slice)) = slice_of_worktree(top) {
        let wanted = slice_branch(&goal, &slice);
        return match branch {
            Some(named) if named == wanted => CommitVerdict::Pass,
            Some(_other) => CommitVerdict::Refuse(refusal(&wanted)),
            None => CommitVerdict::Warn(detached(&wanted)),
        };
    }
    let (Some(agent), Some(log)) = (agent_of_worktree(top), log) else {
        return CommitVerdict::Pass;
    };
    match maker_slice(log, &agent) {
        MakerSlice::Known(slice) => match branch {
            Some(named) if named == slice => CommitVerdict::Pass,
            Some(_other) => CommitVerdict::Refuse(refusal(&slice)),
            None => CommitVerdict::Warn(detached(&slice)),
        },
        MakerSlice::Unknown => CommitVerdict::Warn(UNKNOWN_SLICE.to_owned()),
        MakerSlice::NoRecord => match branch.filter(|named| unpaired_start(log, named)) {
            Some(named) => CommitVerdict::Warn(unpaired(named)),
            None => CommitVerdict::Pass,
        },
    }
}

// The self-check in an agent worktree finds a hook file that never runs the check: a hooks folder
// that is generated or not committed is missing there. The pre-commit framework's and lefthook's
// hook files are generated stubs that never hold the line: the entry is then looked for in the
// worktree's own config files, which hold what is committed. Any config spelling is read for the
// line alone (a toml or json lefthook file spells its key differently).
pub(crate) fn missing_commit_line(
    top: &Path,
    hook: Option<&str>,
    configs: &[String],
) -> Option<String> {
    agent_of_worktree(top)?;
    let runs = match hook {
        None => false,
        Some(text) if text.contains("shipit pre-commit") => true,
        Some(text) if text.contains("pre-commit.com") || text.contains("lefthook") => configs
            .iter()
            .any(|config| already_installed(GitHook::Commit, config)),
        Some(_other) => false,
    };
    (!runs).then(|| NO_COMMIT_LINE.to_owned())
}

pub(crate) fn subagent_context(text: &str) -> String {
    serde_json::json!({
        "hookSpecificOutput": {
            "hookEventName": "SubagentStart",
            "additionalContext": text,
        }
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use std::path::PathBuf;

    use super::*;
    use crate::pure::branch::slice_branch as branch_of;
    use crate::pure::goal::GoalName;
    use crate::pure::hooks::COMMIT_LINE;
    use crate::pure::roadmap::SliceName;
    use crate::pure::worktrees::slice_worktree;

    // 0000-01-01T00:00:00Z and 9999-12-31T23:59:59Z.
    const FIRST: i64 = -62_167_219_200;
    const LAST: i64 = 253_402_300_799;

    fn id() -> impl Strategy<Value = String> {
        "[a-z0-9_-]{1,8}"
    }

    fn entry() -> impl Strategy<Value = Entry> {
        prop_oneof![
            (id(), 0_i64..1000).prop_map(|(tool_use_id, at)| Entry::Reserved { tool_use_id, at }),
            (id(), 0_i64..1000).prop_map(|(agent_id, at)| Entry::Running { agent_id, at }),
        ]
    }

    // A ledger holds one entry per file name.
    fn unique(entries: Vec<Entry>) -> Vec<Entry> {
        let mut kept: Vec<Entry> = Vec::new();
        for entry in entries {
            if kept.iter().all(|have| file_name(have) != file_name(&entry)) {
                kept.push(entry);
            }
        }
        kept
    }

    fn applied(mut entries: Vec<Entry>, changes: &[Change]) -> Vec<Entry> {
        for change in changes {
            match change {
                Change::Write(entry) => {
                    entries.retain(|have| file_name(have) != file_name(entry));
                    entries.push(entry.clone());
                }
                Change::Remove(entry) => entries.retain(|have| file_name(have) != file_name(entry)),
            }
        }
        entries
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn never_admits_at_cap(
            entries in proptest::collection::vec(entry(), 0..8),
            now in 0_i64..1200,
            cap in 1_u64..8,
        ) {
            let counted = live(&entries, now);
            prop_assert_eq!(admit(&entries, now, cap).is_ok(), u64::try_from(counted).is_ok_and(|n| n < cap));
        }

        #[test]
        fn start_then_stop_returns_to_zero(
            order in (1_usize..6).prop_flat_map(|n| {
                let turns: Vec<usize> = (0..n).flat_map(|i| [i, i, i]).collect();
                Just(turns).prop_shuffle()
            }),
            at in 0_i64..1000,
        ) {
            let mut seen = [0_u8; 6];
            let mut entries: Vec<Entry> = Vec::new();
            for who in order {
                let phase = seen.get_mut(who).expect("an id below six");
                let name = format!("x{who}");
                let changes = match *phase {
                    0 => vec![Change::Write(Entry::Reserved { tool_use_id: name, at })],
                    1 => on_start(&entries, &name, at),
                    _ => on_stop(&entries, &name),
                };
                *phase += 1;
                entries = applied(entries, &changes);
            }
            prop_assert_eq!(live(&entries, at), 0);
            prop_assert_eq!(entries, Vec::<Entry>::new());
        }

        #[test]
        fn a_started_agent_is_counted_once(
            entries in proptest::collection::vec(entry(), 0..6).prop_map(unique),
            agent in id(),
            now in 0_i64..1000,
        ) {
            let once = applied(entries, &on_start(&[], &agent, now));
            prop_assert!(on_start(&once, &agent, now + 1).is_empty());
            let running = once.iter().filter(|e| matches!(e, Entry::Running { agent_id, .. } if *agent_id == agent)).count();
            prop_assert_eq!(running, 1);
        }

        #[test]
        fn the_live_calls_are_the_reservations_that_have_not_expired(
            entries in proptest::collection::vec(entry(), 0..8).prop_map(unique),
            now in 0_i64..1200,
        ) {
            let calls = live_calls(&entries, now);
            let expected: Vec<String> = entries
                .iter()
                .filter_map(|entry| match entry {
                    Entry::Reserved { tool_use_id, at } if now - at < 120 => Some(tool_use_id.clone()),
                    Entry::Reserved { .. } | Entry::Running { .. } => None,
                })
                .collect();
            prop_assert_eq!(&calls, &expected);
            let running = entries.iter().filter(|entry| matches!(entry, Entry::Running { .. })).count();
            prop_assert_eq!(live(&entries, now), running + calls.len());
        }

        #[test]
        fn leaked_reservations_expire(tool_use_id in id(), at in 0_i64..1000, age in 0_i64..400) {
            let entries = [Entry::Reserved { tool_use_id, at }];
            prop_assert_eq!(live(&entries, at + age), usize::from(age < 120));
        }

        #[test]
        fn a_failed_call_frees_its_reservation(
            entries in proptest::collection::vec(entry(), 0..6).prop_map(unique),
            tool_use_id in id(),
            now in 0_i64..1000,
        ) {
            let reserved = Entry::Reserved { tool_use_id: tool_use_id.clone(), at: now };
            let before = applied(entries, &[Change::Write(reserved.clone())]);
            let after = applied(before.clone(), &on_failure(&before, &tool_use_id));
            prop_assert!(!after.contains(&reserved));
            prop_assert_eq!(after.len(), before.len() - 1);
        }

        #[test]
        fn stop_reconciles_down(
            entries in proptest::collection::vec(entry(), 0..8).prop_map(unique),
            background in 0_usize..8,
            now in 0_i64..1200,
        ) {
            let after = applied(entries.clone(), &reconcile(&entries, background));
            prop_assert!(live(&after, now) <= live(&entries, now));
            let running = after.iter().filter(|e| matches!(e, Entry::Running { .. })).count();
            let before = entries.iter().filter(|e| matches!(e, Entry::Running { .. })).count();
            prop_assert_eq!(running, before.min(background));
            let only_running = after.iter().all(|e| matches!(e, Entry::Running { .. }));
            prop_assert!(only_running);
        }

        #[test]
        fn seconds_round_trips(at in FIRST..=LAST) {
            let text = utc_text(at);
            prop_assert_eq!(seconds(&text), Some(at));
            prop_assert_eq!(seconds(&format!("{text}\n")), None);
            prop_assert_eq!(parse_entry("a-x", &format!("{text}\n")), Some(Entry::Running { agent_id: "x".to_owned(), at }));
        }

        #[test]
        fn a_time_reads_iff_its_date_exists(
            year in 0_i64..10_000,
            month in 0_i64..14,
            day in 0_i64..33,
            hour in 0_i64..26,
            minute in 0_i64..62,
            second in 0_i64..62,
        ) {
            let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
            let month_days = match month {
                2 if leap => 29,
                2 => 28,
                4 | 6 | 9 | 11 => 30,
                _ => 31,
            };
            let exists = (1..=12).contains(&month)
                && (1..=month_days).contains(&day)
                && hour < 24
                && minute < 60
                && second < 60;
            let text = format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z");
            prop_assert_eq!(seconds(&text).is_some(), exists);
            prop_assert_eq!(seconds(&format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:60Z")), None);
        }

        #[test]
        fn a_text_reads_only_if_it_is_the_text_of_its_second(at in FIRST..=LAST) {
            let written = utc_text(at);
            for cut in 0..written.len() {
                let (head, tail) = written.split_at(cut);
                let tail = tail.get(1..).unwrap_or("");
                for put in ["", "+", "-", " ", "t", "z", ".", "0", ":", "T", "Z"] {
                    let text = format!("{head}{put}{tail}");
                    if let Some(read) = seconds(&text) {
                        prop_assert_eq!(utc_text(read), text);
                    }
                }
            }
        }

        #[test]
        fn the_next_second_has_the_next_text(at in FIRST..LAST) {
            prop_assert!(utc_text(at) < utc_text(at + 1));
        }

        #[test]
        fn a_time_outside_the_years_0000_to_9999_has_no_text(
            at in prop_oneof![
                i64::MIN..FIRST,
                (FIRST - 1_000_000_000_000)..FIRST,
                (LAST + 1)..(LAST + 1_000_000_000_000),
                (LAST + 1)..=i64::MAX,
                Just(LAST + 1),
                Just(FIRST - 1),
            ],
        ) {
            prop_assert_eq!(utc_text(at), "");
        }

        #[test]
        fn entries_round_trip_through_their_files(entry in entry()) {
            let text = utc_text(entry.at());
            prop_assert_eq!(parse_entry(&file_name(&entry), &text), Some(entry));
        }

        #[test]
        fn a_file_that_is_not_an_entry_is_not_read(name in "[a-z.-]{0,8}", text in "[a-z0-9 :-]{0,20}") {
            prop_assume!(seconds(&text).is_none());
            prop_assert_eq!(parse_entry(&name, &text), None);
        }

        #[test]
        fn safe_id_accepts_only_the_set(text in "[a-zA-Z0-9_./ :-]{0,120}") {
            let in_set = !text.is_empty()
                && text.len() <= 100
                && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
            prop_assert_eq!(safe_id(&text), in_set);
        }

        #[test]
        fn a_ledger_is_stale_after_a_week_and_only_with_a_start_time(
            at in 0_i64..2_000_000_000,
            age in 0_i64..1_000_000,
        ) {
            let text = utc_text(at);
            prop_assert_eq!(is_stale(Some(&text), at + age), age > 7 * 24 * 60 * 60);
            prop_assert!(!is_stale(None, at + age));
            prop_assert!(!is_stale(Some("not a time"), at + age));
        }
    }

    fn word() -> impl Strategy<Value = String> {
        "[a-z0-9]{1,8}"
    }

    fn slice_branch() -> impl Strategy<Value = String> {
        "slice/[a-z]{1,4}/[a-z]{1,6}"
    }

    fn maker_record() -> impl Strategy<Value = MakerRecord> {
        prop_oneof![
            (word(), word(), slice_branch()).prop_map(|(session, call, branch)| {
                MakerRecord::Start {
                    session,
                    call,
                    branch,
                }
            }),
            (word(), word(), word()).prop_map(|(session, call, agent)| MakerRecord::Launched {
                session,
                call,
                agent
            }),
            (word(), word()).prop_map(|(session, agent)| MakerRecord::Maker { session, agent }),
            (word(), word()).prop_map(|(session, call)| MakerRecord::Failed { session, call }),
        ]
    }

    fn admitted_line() -> impl Strategy<Value = Admitted> {
        (
            (word(), word(), word(), word()),
            proptest::option::of(word()),
            (
                word(),
                proptest::option::of(word()),
                proptest::option::of(word()),
            ),
            any::<bool>(),
        )
            .prop_map(
                |((session, call, role, model), effort, (label, goal, slice), owner_model)| {
                    Admitted {
                        session,
                        call,
                        role,
                        model,
                        effort,
                        label,
                        goal,
                        slice,
                        owner_model,
                        time: "2026-11-29T00:00:00Z".to_owned(),
                    }
                },
            )
    }

    // The lines the agent gate and the agent count add for every role.
    fn new_record() -> impl Strategy<Value = MakerRecord> {
        prop_oneof![
            admitted_line().prop_map(MakerRecord::Admitted),
            (word(), word(), word()).prop_map(|(session, call, agent)| MakerRecord::Run {
                session,
                call,
                agent
            }),
        ]
    }

    #[test]
    fn an_admitted_line_is_written_in_this_order_and_leaves_out_what_is_unknown() {
        let line = Admitted {
            session: "s1".to_owned(),
            call: "t1".to_owned(),
            role: "maker".to_owned(),
            model: "opus".to_owned(),
            effort: Some("low".to_owned()),
            label: "v1·w·maker·opus:low".to_owned(),
            goal: Some("v1".to_owned()),
            slice: Some("w".to_owned()),
            owner_model: true,
            time: "2026-11-29T00:00:00Z".to_owned(),
        };
        let text = r#"{"event":"admitted","session":"s1","call":"t1","role":"maker","model":"opus","effort":"low","label":"v1·w·maker·opus:low","goal":"v1","slice":"w","owner_model":true,"time":"2026-11-29T00:00:00Z"}"#;
        assert_eq!(
            record_line(&MakerRecord::Admitted(line.clone())),
            format!("{text}\n")
        );
        let bare = Admitted {
            effort: None,
            goal: None,
            slice: None,
            ..line
        };
        let written = record_line(&MakerRecord::Admitted(bare));
        assert!(
            !written.contains("effort") && !written.contains("goal") && !written.contains("slice")
        );
    }

    fn log_of(records: &[MakerRecord]) -> String {
        records.iter().map(record_line).collect()
    }

    // What the hooks wrote for one call of a lead. A decoy is the start of the same call in
    // another session.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Line {
        Start,
        Decoy,
        Launched,
        Maker,
    }

    #[derive(Debug, Clone)]
    struct Call {
        session: &'static str,
        branch: String,
        lines: Vec<Line>,
    }

    impl Call {
        fn has(&self, line: Line) -> bool {
            self.lines.contains(&line)
        }
    }

    fn call() -> impl Strategy<Value = Call> {
        (
            proptest::sample::select(vec!["s1", "s2"]),
            slice_branch(),
            proptest::sample::subsequence(
                vec![Line::Start, Line::Decoy, Line::Launched, Line::Maker],
                0..=4,
            ),
        )
            .prop_map(|(session, branch, lines)| Call {
                session,
                branch,
                lines,
            })
    }

    fn lines_of_calls(calls: &[Call]) -> Vec<MakerRecord> {
        let mut records = Vec::new();
        for (at, call) in calls.iter().enumerate() {
            let (id, agent) = (format!("t{at}"), format!("ag{at}"));
            let session = call.session.to_owned();
            let other = if call.session == "s1" { "s2" } else { "s1" };
            for line in &call.lines {
                records.push(match line {
                    Line::Start => MakerRecord::Start {
                        session: session.clone(),
                        call: id.clone(),
                        branch: call.branch.clone(),
                    },
                    Line::Decoy => MakerRecord::Start {
                        session: other.to_owned(),
                        call: id.clone(),
                        branch: "slice/zz/decoy".to_owned(),
                    },
                    Line::Launched => MakerRecord::Launched {
                        session: session.clone(),
                        call: id.clone(),
                        agent: agent.clone(),
                    },
                    Line::Maker => MakerRecord::Maker {
                        session: session.clone(),
                        agent: agent.clone(),
                    },
                });
            }
        }
        records
    }

    fn small_record() -> impl Strategy<Value = MakerRecord> {
        let session = || proptest::sample::select(vec!["s1", "s2"]).prop_map(str::to_owned);
        let call = || proptest::sample::select(vec!["c1", "c2", "c3"]).prop_map(str::to_owned);
        let agent = || proptest::sample::select(vec!["a1", "a2"]).prop_map(str::to_owned);
        let branch =
            || proptest::sample::select(vec!["slice/g/x", "slice/g/y"]).prop_map(str::to_owned);
        prop_oneof![
            (session(), call(), branch()).prop_map(|(session, call, branch)| MakerRecord::Start {
                session,
                call,
                branch
            }),
            (session(), call(), agent()).prop_map(|(session, call, agent)| {
                MakerRecord::Launched {
                    session,
                    call,
                    agent,
                }
            }),
            (session(), agent()).prop_map(|(session, agent)| MakerRecord::Maker { session, agent }),
            (session(), call()).prop_map(|(session, call)| MakerRecord::Failed { session, call }),
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn maker_records_round_trip(
            record in maker_record(),
            junk in "[a-z ]{0,10}",
            agent in word(),
        ) {
            let line = record_line(&record);
            prop_assert!(line.ends_with('\n'));
            prop_assert_eq!(line.lines().count(), 1);
            prop_assert_eq!(parse_record(line.trim_end()), Some(record));
            // a line that is not a record is not read, and the lines around it still are
            prop_assert_eq!(parse_record(&junk), None);
            prop_assert_eq!(
                maker_slice(&format!("{junk}\n{line}"), &agent),
                maker_slice(&line, &agent)
            );
        }

        #[test]
        fn new_record_lines_round_trip(record in new_record(), junk in "[a-z ]{0,10}") {
            let text = record_line(&record);
            prop_assert!(text.ends_with('\n'));
            prop_assert_eq!(text.lines().count(), 1);
            prop_assert_eq!(parse_record(text.trim_end()), Some(record.clone()));
            let unknown = "{\"event\":\"mystery\",\"session\":\"s\"}\n";
            let log = format!("{junk}\n{unknown}{text}{unknown}");
            let wanted = match record {
                MakerRecord::Admitted(line) => vec![line],
                MakerRecord::Start { .. }
                | MakerRecord::Launched { .. }
                | MakerRecord::Maker { .. }
                | MakerRecord::Failed { .. }
                | MakerRecord::Run { .. } => Vec::new(),
            };
            prop_assert_eq!(admitted(&log), wanted);
            prop_assert_eq!(parse_record(unknown.trim_end()), None);
        }

        #[test]
        fn an_agent_gets_the_model_of_the_admitted_line_of_its_call(
            lines in proptest::collection::vec(admitted_line(), 0..4),
            runs in proptest::collection::vec(0_usize..6, 0..4),
            other_session in any::<bool>(),
            turn in 0_usize..8,
        ) {
            let lines: Vec<Admitted> = lines
                .into_iter()
                .enumerate()
                .map(|(at, line)| Admitted { session: "s".to_owned(), call: format!("t{at}"), ..line })
                .collect();
            let mut records: Vec<MakerRecord> =
                lines.iter().cloned().map(MakerRecord::Admitted).collect();
            records.extend(runs.iter().enumerate().map(|(agent, at)| MakerRecord::Run {
                session: if other_session { "s9".to_owned() } else { "s".to_owned() },
                call: format!("t{at}"),
                agent: format!("ag{agent}"),
            }));
            let turn = turn % (records.len() + 1);
            records.rotate_left(turn);
            let log = log_of(&records);
            for (agent, at) in runs.iter().enumerate() {
                let line = lines.get(*at).filter(|_| !other_session);
                let agent = format!("ag{agent}");
                let found = admitted_of(&log, &agent);
                prop_assert_eq!(found.as_ref(), line);
            }
            prop_assert_eq!(admitted_of(&log, "nobody"), None);
        }

        #[test]
        fn new_record_lines_change_no_maker_verdict(
            calls in proptest::collection::vec(call(), 1..6),
            extra in proptest::collection::vec((new_record(), 0_usize..40), 0..5),
        ) {
            let plain = lines_of_calls(&calls);
            let mut mixed = plain.clone();
            for (line, at) in extra {
                let place = at % (mixed.len() + 1);
                mixed.insert(place, line);
            }
            let (plain, mixed) = (log_of(&plain), log_of(&mixed));
            for (at, call) in calls.iter().enumerate() {
                let agent = format!("ag{at}");
                prop_assert_eq!(maker_slice(&mixed, &agent), maker_slice(&plain, &agent));
                let top = PathBuf::from(format!("/r/.claude/worktrees/agent-{agent}"));
                for branch in [Some(call.branch.as_str()), Some("main"), None] {
                    prop_assert_eq!(
                        commit_verdict(&top, branch, Some(&mixed)),
                        commit_verdict(&top, branch, Some(&plain))
                    );
                }
                prop_assert_eq!(
                    resumed_away(&mixed, &agent, Path::new("/r")),
                    resumed_away(&plain, &agent, Path::new("/r"))
                );
            }
        }

        #[test]
        fn branch_line_reads_one_name(
            free in proptest::collection::vec("[a-z ]{0,10}", 0..3),
            first in "[a-z][a-z/0-9-]{0,10}",
            second in "[a-z][a-z/0-9-]{0,10}",
            times in 1_usize..4,
            stops in proptest::collection::vec(any::<bool>(), 3),
        ) {
            let free = free.join("\n");
            prop_assert_eq!(branch_line(&free), Ok(None));
            let named: Vec<String> = stops
                .iter()
                .take(times)
                .map(|stop| format!("  shipit-branch: {first}{}", if *stop { "." } else { "" }))
                .collect();
            let prompt = format!("{free}\n{}\n{free}", named.join("\n"));
            prop_assert_eq!(branch_line(&prompt), Ok(Some(first.as_str())));
            if first != second {
                let two = format!("shipit-branch: {first}\n{free}\nshipit-branch: {second}");
                prop_assert_eq!(branch_line(&two), Err("the prompt names two branches"));
            }
            for empty in ["shipit-branch:", "shipit-branch:   ", "shipit-branch: .."] {
                let prompt = format!("shipit-branch: {first}\n{empty}");
                prop_assert_eq!(
                    branch_line(&prompt),
                    Err("the shipit-branch line names no branch")
                );
            }
        }

        #[test]
        fn a_maker_worktree_is_paired_with_its_start_by_call(
            (calls, shuffled) in proptest::collection::vec(call(), 1..6).prop_flat_map(|calls| {
                let records = lines_of_calls(&calls);
                (Just(calls), Just(records).prop_shuffle())
            }),
        ) {
            let log = log_of(&shuffled);
            for (at, call) in calls.iter().enumerate() {
                let expected = if call.has(Line::Launched) && call.has(Line::Start) {
                    MakerSlice::Known(call.branch.clone())
                } else if call.has(Line::Launched) || call.has(Line::Maker) {
                    MakerSlice::Unknown
                } else {
                    MakerSlice::NoRecord
                };
                prop_assert_eq!(maker_slice(&log, &format!("ag{at}")), expected);
            }
            prop_assert_eq!(maker_slice(&log, "nobody"), MakerSlice::NoRecord);
        }

        #[test]
        fn the_live_makers_are_the_unfailed_starts_of_live_calls_of_the_session(
            calls in proptest::collection::vec(
                (any::<bool>(), any::<bool>(), any::<bool>(), any::<bool>(), any::<bool>()),
                0..6,
            ),
        ) {
            let mut records = Vec::new();
            let mut live = Vec::new();
            let mut expected = Vec::new();
            for (at, (mine, is_live, failed, failed_elsewhere, noise)) in calls.iter().enumerate() {
                let call = format!("c{at}");
                let branch = format!("slice/g/s{at}");
                let (owner, other) = if *mine { ("s1", "s2") } else { ("s2", "s1") };
                records.push(MakerRecord::Start {
                    session: owner.to_owned(),
                    call: call.clone(),
                    branch: branch.clone(),
                });
                if *noise {
                    records.push(admitted_of_call(owner, &call, None));
                    records.push(MakerRecord::Launched {
                        session: owner.to_owned(),
                        call: call.clone(),
                        agent: format!("ag{at}"),
                    });
                }
                if *failed {
                    records.push(MakerRecord::Failed { session: owner.to_owned(), call: call.clone() });
                }
                if *failed_elsewhere {
                    records.push(MakerRecord::Failed { session: other.to_owned(), call: call.clone() });
                }
                if *is_live {
                    live.push(call);
                }
                if *mine && *is_live && !*failed {
                    expected.push(branch);
                }
            }
            prop_assert_eq!(live_maker_branches(&log_of(&records), "s1", &live), expected);
        }

        #[test]
        fn a_running_maker_is_a_start_whose_launched_agent_is_in_the_ledger(
            calls in proptest::collection::vec(
                (any::<bool>(), any::<bool>(), any::<bool>()),
                0..6,
            ),
        ) {
            let mut records = Vec::new();
            let mut entries = vec![Entry::Reserved { tool_use_id: "c0".to_owned(), at: 0 }];
            let mut expected = Vec::new();
            for (at, (launched, up, launched_elsewhere)) in calls.iter().enumerate() {
                let (call, agent) = (format!("c{at}"), format!("a{at}"));
                let branch = format!("slice/g/s{at}");
                records.push(MakerRecord::Start {
                    session: "s1".to_owned(),
                    call: call.clone(),
                    branch: branch.clone(),
                });
                if *launched {
                    records.push(MakerRecord::Launched {
                        session: "s1".to_owned(),
                        call: call.clone(),
                        agent: agent.clone(),
                    });
                }
                if *launched_elsewhere {
                    records.push(MakerRecord::Launched {
                        session: "s2".to_owned(),
                        call: call.clone(),
                        agent: agent.clone(),
                    });
                }
                if *up {
                    entries.push(Entry::Running { agent_id: agent, at: 0 });
                }
                if *launched && *up {
                    expected.push(branch);
                }
            }
            prop_assert_eq!(running_maker_branches(&log_of(&records), &entries), expected);
        }

        #[test]
        fn an_agent_worktree_is_read_from_its_path(
            parent in "(/[a-z]{1,6}){1,3}",
            id in "[a-zA-Z0-9_-]{1,20}",
        ) {
            let top = |rest: &str| PathBuf::from(format!("{parent}/{rest}"));
            let own = top(&format!(".claude/worktrees/agent-{id}"));
            prop_assert_eq!(agent_of_worktree(&own), Some(id.clone()));
            for other in [
                format!(".claude/trees/agent-{id}"),
                format!("claude/worktrees/agent-{id}"),
                format!(".claude/worktrees/work-{id}"),
                format!(".claude/worktrees/agent-{id}."),
                ".claude/worktrees/agent-".to_owned(),
            ] {
                prop_assert_eq!(agent_of_worktree(&top(&other)), None, "{}", other);
            }
            // a resume is a launched maker whose folder is not its own worktree; a maker that only
            // started is not one: it may be a maker that never had a worktree of its own
            let launched = [
                MakerRecord::Start { session: "s".to_owned(), call: "c".to_owned(), branch: "slice/g/x".to_owned() },
                MakerRecord::Launched { session: "s".to_owned(), call: "c".to_owned(), agent: id.clone() },
            ];
            let made = [MakerRecord::Maker { session: "s".to_owned(), agent: id.clone() }];
            let log = log_of(&launched);
            prop_assert!(!resumed_away(&log, &id, &own));
            prop_assert!(resumed_away(&log, &id, Path::new(&parent)));
            prop_assert!(resumed_away(&log, &id, &top(".claude/worktrees/agent-other.")));
            prop_assert!(!resumed_away(&log_of(&made), &id, Path::new(&parent)));
            prop_assert!(!resumed_away("", &id, Path::new(&parent)));
            prop_assert!(!resumed_away(&log_of(&launched), "nobody", Path::new(&parent)));
        }

        #[test]
        fn a_maker_in_its_slice_worktree_is_not_resumed_away(
            main in "(/[a-z]{1,6}){1,3}",
            goal in "[a-z][a-z0-9-]{0,8}",
            slice in "[a-z][a-z0-9-]{0,8}",
            other in "[a-z][a-z0-9-]{0,8}",
            id in "[a-zA-Z0-9_-]{1,20}",
        ) {
            prop_assume!(slice != "roadmap" && other != "roadmap" && other != slice);
            let goal = GoalName::parse(&goal).expect("a goal name");
            let (slice, other) = (
                SliceName::parse(&slice).expect("a slice name"),
                SliceName::parse(&other).expect("a slice name"),
            );
            let main = Path::new(&main);
            let launched = [
                MakerRecord::Start { session: "s".to_owned(), call: "c".to_owned(), branch: branch_of(&goal, &slice) },
                MakerRecord::Launched { session: "s".to_owned(), call: "c".to_owned(), agent: id.clone() },
            ];
            let log = log_of(&launched);
            prop_assert!(!resumed_away(&log, &id, &slice_worktree(main, &goal, &slice)));
            prop_assert!(resumed_away(&log, &id, &slice_worktree(main, &goal, &other)));
            prop_assert!(resumed_away(&log, &id, main));
            // without its start the maker's slice is not known, so no slice worktree is its own
            let unpaired = log_of(&launched[1..]);
            prop_assert!(resumed_away(&unpaired, &id, &slice_worktree(main, &goal, &slice)));
        }

        #[test]
        fn a_commit_in_a_slice_worktree_is_held_to_its_slice_branch(
            main in "(/[a-z]{1,6}){1,3}",
            goal in "[a-z][a-z0-9-]{0,8}",
            other_goal in "[a-z][a-z0-9-]{0,8}",
            slice in "[a-z][a-z0-9-]{0,8}",
            records in proptest::option::of(proptest::collection::vec(small_record(), 0..8)),
        ) {
            prop_assume!(slice != "roadmap" && other_goal != goal);
            let (goal, other_goal) = (
                GoalName::parse(&goal).expect("a goal name"),
                GoalName::parse(&other_goal).expect("a goal name"),
            );
            let slice = SliceName::parse(&slice).expect("a slice name");
            let top = slice_worktree(Path::new(&main), &goal, &slice);
            let wanted = branch_of(&goal, &slice);
            let log = records.as_deref().map(log_of);
            prop_assert_eq!(commit_verdict(&top, Some(&wanted), log.as_deref()), CommitVerdict::Pass);
            for off in [branch_of(&other_goal, &slice), "main".to_owned(), "slice/x".to_owned()] {
                prop_assert_eq!(
                    commit_verdict(&top, Some(&off), log.as_deref()),
                    CommitVerdict::Refuse(refusal(&wanted))
                );
            }
            prop_assert_eq!(
                commit_verdict(&top, None, log.as_deref()),
                CommitVerdict::Warn(detached(&wanted))
            );
        }

        #[test]
        fn the_self_check_finds_a_hook_that_has_no_commit_line(
            parent in "(/[a-z]{1,6}){1,3}",
            id in "[a-z0-9]{1,8}",
            text in "[a-z #!/]{0,30}",
        ) {
            let own = PathBuf::from(format!("{parent}/.claude/worktrees/agent-{id}"));
            let with_line = format!("{text}\n{COMMIT_LINE}\n");
            prop_assert_eq!(missing_commit_line(&own, Some(&with_line), &[]), None);
            prop_assert!(missing_commit_line(&own, Some(&text), &[]).is_some());
            prop_assert!(missing_commit_line(&own, None, &[]).is_some());
            prop_assert_eq!(missing_commit_line(Path::new(&parent), None, &[]), None);
            prop_assert_eq!(missing_commit_line(Path::new(&parent), Some(&text), &[]), None);
        }

        // The hook files of the pre-commit framework and of lefthook are generated stubs: what
        // runs is in the committed config, and only there is the line looked for.
        #[test]
        fn a_generated_stub_is_judged_by_the_committed_config(
            id in "[a-z0-9]{1,8}",
            stub in prop_oneof![
                Just("#!/usr/bin/env bash\n# File generated by pre-commit: https://pre-commit.com\n"),
                Just("#!/bin/sh\n# lefthook\ncall_lefthook run \"pre-commit\" \"$@\"\n"),
            ],
            other in "[a-z ]{0,10}",
        ) {
            let own = PathBuf::from(format!("/r/.claude/worktrees/agent-{id}"));
            let listed = format!("pre-commit:\n  commands:\n    shipit:\n      run: {COMMIT_LINE}\n");
            let commented = format!("# {COMMIT_LINE}\nrepos: []\n");
            prop_assert_eq!(missing_commit_line(&own, Some(stub), &[other.clone(), listed]), None);
            prop_assert!(missing_commit_line(&own, Some(stub), &[other, commented]).is_some());
            prop_assert!(missing_commit_line(&own, Some(stub), &[]).is_some());
            // a hook file that is not a stub is not looked past
            prop_assert!(missing_commit_line(&own, Some("#!/bin/sh\necho hi\n"), &[COMMIT_LINE.to_owned()]).is_some());
        }

        #[test]
        fn the_commit_verdict_refuses_only_a_known_maker_off_its_branch(
            top in prop_oneof![
                proptest::sample::select(vec!["a1", "a2", "a3"])
                    .prop_map(|id| PathBuf::from(format!("/r/.claude/worktrees/agent-{id}"))),
                Just(PathBuf::from("/r")),
                Just(PathBuf::from("/r/.claude/worktrees/other")),
            ],
            branch in proptest::option::of(proptest::sample::select(vec!["slice/g/x", "slice/g/y", "main"])),
            records in proptest::option::of(proptest::collection::vec(small_record(), 0..8)),
        ) {
            let log = records.as_deref().map(log_of);
            let verdict = commit_verdict(&top, branch, log.as_deref());
            let launched_for = |session: &String, call: &String| {
                records.iter().flatten().any(|other| {
                    matches!(other, MakerRecord::Launched { session: s, call: c, .. } if s == session && c == call)
                })
            };
            let failed_for = |session: &String, call: &String| {
                records.iter().flatten().any(|other| {
                    matches!(other, MakerRecord::Failed { session: s, call: c } if s == session && c == call)
                })
            };
            let names_unpaired = |wanted: &str| {
                records.iter().flatten().any(|record| {
                    matches!(record, MakerRecord::Start { session, call, branch }
                        if branch == wanted && !launched_for(session, call) && !failed_for(session, call))
                })
            };
            let slice = agent_of_worktree(&top)
                .zip(log.as_deref())
                .map(|(agent, log)| maker_slice(log, &agent));
            let refuse = matches!(&slice, Some(MakerSlice::Known(b)) if branch.is_some_and(|named| named != b.as_str()));
            let detached = matches!(&slice, Some(MakerSlice::Known(_))) && branch.is_none();
            let warn = match &slice {
                Some(MakerSlice::Unknown) => true,
                Some(MakerSlice::NoRecord) => branch.is_some_and(names_unpaired),
                Some(MakerSlice::Known(_)) => detached,
                None => false,
            };
            match (&verdict, &slice) {
                (CommitVerdict::Refuse(text), Some(MakerSlice::Known(b))) => {
                    prop_assert!(refuse);
                    prop_assert_eq!(text.matches(b.as_str()).count(), 2);
                }
                (CommitVerdict::Warn(text), Some(MakerSlice::Known(b))) => {
                    prop_assert!(detached);
                    prop_assert!(text.contains(b.as_str()));
                }
                (CommitVerdict::Warn(_), _) => prop_assert!(warn),
                (CommitVerdict::Pass, _) => prop_assert!(!refuse && !warn),
                (CommitVerdict::Refuse(_), _) => prop_assert!(false, "a refusal without a known maker"),
            }
            prop_assert_eq!(matches!(verdict, CommitVerdict::Warn(_)), warn);
            prop_assert_eq!(matches!(verdict, CommitVerdict::Refuse(_)), refuse);
        }
    }

    #[test]
    fn the_cap_message_is_exact() {
        let entries = [
            Entry::Running {
                agent_id: "a".to_owned(),
                at: 0,
            },
            Entry::Running {
                agent_id: "b".to_owned(),
                at: 0,
            },
        ];
        assert_eq!(
            admit(&entries, 5, 2),
            Err("ShipIt: 2 agents are already running in this session; the setup allows 2 ([agents.parallel] agents). Wait for one to finish, then start it again.".to_owned())
        );
        assert_eq!(admit(&entries, 5, 3), Ok(()));
    }

    fn admitted_of_call(session: &str, call: &str, goal: Option<&str>) -> MakerRecord {
        MakerRecord::Admitted(Admitted {
            session: session.to_owned(),
            call: call.to_owned(),
            role: "maker".to_owned(),
            model: "sonnet".to_owned(),
            effort: None,
            label: "l".to_owned(),
            goal: goal.map(str::to_owned),
            slice: None,
            owner_model: false,
            time: "2026-11-29T09:00:00Z".to_owned(),
        })
    }

    fn run_of_call(session: &str, call: &str) -> MakerRecord {
        MakerRecord::Run {
            session: session.to_owned(),
            call: call.to_owned(),
            agent: format!("ag-{session}-{call}"),
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_session_names_the_goals_and_agents_of_its_own_admitted_lines(
            calls in proptest::collection::btree_map(
                (0_usize..3, 0_usize..4),
                (proptest::option::of(0_usize..3), any::<bool>(), any::<bool>()),
                0..10,
            ),
        ) {
            let goals = ["demo", "w2", "old"];
            let mut records = Vec::new();
            let mut wanted_goals: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
            let mut wanted_agents = BTreeSet::new();
            let mut by_goal: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
            for ((session, call), (goal, admitted, ran)) in &calls {
                let (session, call) = (format!("s{session}"), format!("c{call}"));
                let goal = goal.map(|at| goals[at]);
                if *admitted {
                    records.push(admitted_of_call(&session, &call, goal));
                    if let Some(goal) = goal {
                        wanted_goals.entry(session.clone()).or_default().insert(goal.to_owned());
                    }
                }
                if *ran {
                    records.push(run_of_call(&session, &call));
                    if *admitted && goal.is_some() {
                        wanted_agents.insert(format!("ag-{session}-{call}"));
                        by_goal
                            .entry(goal.unwrap_or_default())
                            .or_default()
                            .insert(format!("ag-{session}-{call}"));
                    }
                }
            }
            records.reverse();
            let log = format!("not a record\n{}", log_of(&records));
            for session in ["s0", "s1", "s2"] {
                prop_assert_eq!(
                    session_goals(&log, session),
                    wanted_goals.get(session).cloned().unwrap_or_default()
                );
            }
            prop_assert_eq!(recorded_agents(&log), wanted_agents);
            for goal in goals {
                prop_assert_eq!(
                    goal_agents(&log, goal),
                    by_goal.get(goal).cloned().unwrap_or_default()
                );
                let naming: BTreeSet<String> = wanted_goals
                    .iter()
                    .filter(|(_session, named)| named.contains(goal))
                    .map(|(session, _named)| session.clone())
                    .collect();
                prop_assert_eq!(goal_sessions(&log, goal), naming);
            }
        }

        #[test]
        fn the_goals_runs_are_its_agents_each_with_its_admitted_line(
            records in proptest::collection::vec(
                prop_oneof![
                    (
                        admitted_line(),
                        0_usize..2,
                        0_usize..3,
                        proptest::option::of(proptest::sample::select(vec!["demo", "w2"])),
                    )
                        .prop_map(|(line, session, call, goal)| {
                            MakerRecord::Admitted(Admitted {
                                session: format!("s{session}"),
                                call: format!("c{call}"),
                                goal: goal.map(str::to_owned),
                                ..line
                            })
                        }),
                    (0_usize..2, 0_usize..3, 0_usize..3).prop_map(|(session, call, agent)| {
                        MakerRecord::Run {
                            session: format!("s{session}"),
                            call: format!("c{call}"),
                            agent: format!("a{agent}"),
                        }
                    }),
                    small_record(),
                ],
                0..12,
            ),
        ) {
            let log = format!("not a record\n{}", log_of(&records));
            for goal in ["demo", "w2", "old"] {
                let wanted: Vec<(String, Option<Admitted>)> = goal_agents(&log, goal)
                    .into_iter()
                    .map(|agent| {
                        let line = admitted_of(&log, &agent);
                        (agent, line)
                    })
                    .collect();
                prop_assert_eq!(goal_runs(&log, goal), wanted);
            }
        }
    }

    #[test]
    fn an_agent_that_ran_across_a_continuation_is_left_to_its_own_record() {
        let log = log_of(&[
            admitted_of_call("s9", "c7", Some("demo")),
            admitted_of_call("s8", "c8", Some("w2")),
            admitted_of_call("s9", "c10", None),
            MakerRecord::Run {
                session: "s9".to_owned(),
                call: "c7".to_owned(),
                agent: "a7".to_owned(),
            },
            MakerRecord::Run {
                session: "s9".to_owned(),
                call: "c9".to_owned(),
                agent: "a9".to_owned(),
            },
            MakerRecord::Run {
                session: "s9".to_owned(),
                call: "c10".to_owned(),
                agent: "a10".to_owned(),
            },
            MakerRecord::Run {
                session: "s8".to_owned(),
                call: "c8".to_owned(),
                agent: "a8".to_owned(),
            },
        ]);
        assert_eq!(
            session_goals(&log, "s9"),
            BTreeSet::from(["demo".to_owned()])
        );
        assert_eq!(
            recorded_agents(&log),
            BTreeSet::from(["a7".to_owned(), "a8".to_owned()])
        );
        assert_eq!(goal_agents(&log, "demo"), BTreeSet::from(["a7".to_owned()]));
    }

    // Ledger files written while the clock went through chrono still read, to the same second.
    #[test]
    fn files_written_with_chrono_still_read() {
        for (text, at) in [
            ("0000-01-01T00:00:00Z", -62_167_219_200),
            ("1969-12-31T23:59:59Z", -1),
            ("1970-01-01T00:00:00Z", 0),
            ("2000-02-29T00:00:00Z", 951_782_400),
            ("2026-11-22T16:13:17Z", 1_795_363_997),
            ("2100-03-01T00:00:00Z", 4_107_542_400),
            ("9999-12-31T23:59:59Z", 253_402_300_799),
        ] {
            assert_eq!(seconds(text), Some(at), "{text}");
            assert_eq!(utc_text(at), text);
        }
    }
}
