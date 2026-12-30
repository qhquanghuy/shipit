// Which agents a session runs, and which slice a maker is started for. How many agents a session
// has running is kept as one entry per agent or per start in flight. The files are the edge's; what
// an entry means, what each hook event does to the entries, and what a commit in a slice's
// worktree may do, is decided here.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::pure::branch::slice_branch;
use crate::pure::claude_hook::BRANCH_LINE;
use crate::pure::quote::shell_word_if_needed;
use crate::pure::worktrees::slice_of_worktree;

// A start that never became an agent (another hook may refuse the call) stops counting after
// this long.
const RESERVATION_SECONDS: i64 = 120;
const STALE_SECONDS: i64 = 7 * 24 * 60 * 60;
const MAX_ID: usize = 100;

// The two limits of a session: a slice lead waits for the agents it starts, so it must not take
// their places.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Group {
    SliceLead,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Entry {
    Reserved {
        group: Group,
        tool_use_id: String,
        at: i64,
    },
    Running {
        group: Group,
        agent_id: String,
        at: i64,
    },
}

impl Entry {
    const fn at(&self) -> i64 {
        match self {
            Self::Reserved { at, .. } | Self::Running { at, .. } => *at,
        }
    }

    const fn group(&self) -> Group {
        match self {
            Self::Reserved { group, .. } | Self::Running { group, .. } => *group,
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

// An agent that is no slice lead has the name an older build gave it, so its ledger still reads.
pub(crate) fn file_name(entry: &Entry) -> String {
    let mark = match entry.group() {
        Group::SliceLead => "s",
        Group::Other => "",
    };
    match entry {
        Entry::Reserved { tool_use_id, .. } => format!("{mark}r-{tool_use_id}"),
        Entry::Running { agent_id, .. } => format!("{mark}a-{agent_id}"),
    }
}

// The file name says which entry it is and its text when it was written; a file that is neither
// is not an entry.
pub(crate) fn parse_entry(name: &str, text: &str) -> Option<Entry> {
    let at = seconds(text.trim())?;
    let (group, name) = name
        .strip_prefix('s')
        .map_or((Group::Other, name), |rest| (Group::SliceLead, rest));
    if let Some(id) = name.strip_prefix("r-").filter(|id| safe_id(id)) {
        return Some(Entry::Reserved {
            group,
            tool_use_id: id.to_owned(),
            at,
        });
    }
    let id = name.strip_prefix("a-").filter(|id| safe_id(id))?;
    Some(Entry::Running {
        group,
        agent_id: id.to_owned(),
        at,
    })
}

// The project an agent was started in. A message wakes an agent in the folder the session is in at
// that moment, so the note stays when the agent stops and when the session is resumed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProjectNote {
    pub(crate) common: PathBuf,
    pub(crate) folder: PathBuf,
}

const NOTE_MARK: &str = "p-";

pub(crate) fn note_name(agent_id: &str) -> String {
    format!("{NOTE_MARK}{agent_id}")
}

pub(crate) fn is_note(name: &str) -> bool {
    name.starts_with(NOTE_MARK)
}

// One line for each path; a path that is no line of text gets no note.
pub(crate) fn note_text(note: &ProjectNote) -> Option<String> {
    let line = |path: &Path| {
        path.to_str()
            .filter(|text| !text.contains('\n'))
            .map(str::to_owned)
    };
    Some(format!(
        "{}\n{}\n",
        line(&note.common)?,
        line(&note.folder)?
    ))
}

pub(crate) fn parse_note(text: &str) -> Option<ProjectNote> {
    let (common, folder) = text.strip_suffix('\n')?.split_once('\n')?;
    Some(ProjectNote {
        common: PathBuf::from(common),
        folder: PathBuf::from(folder),
    })
}

// `here` is the git folder of the session's project: a worktree and a subfolder have the same one.
pub(crate) fn message_refusal(
    agent_id: &str,
    note: &ProjectNote,
    here: Option<&Path>,
    cwd: &Path,
) -> Option<String> {
    (here != Some(note.common.as_path())).then(|| {
        let folder = note.folder.display().to_string();
        format!(
            "ShipIt: agent {agent_id} works in {folder}, and the session is now in {}. Run \"cd {}\" alone in its own Bash call, then send the message again.",
            cwd.display(),
            shell_word_if_needed(&folder)
        )
    })
}

fn in_flight(at: i64, now: i64) -> bool {
    now.saturating_sub(at) < RESERVATION_SECONDS
}

pub(crate) fn live<'a>(entries: impl IntoIterator<Item = &'a Entry>, now: i64) -> usize {
    entries
        .into_iter()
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
            Entry::Reserved {
                tool_use_id, at, ..
            } if in_flight(*at, now) => Some(tool_use_id.clone()),
            Entry::Reserved { .. } | Entry::Running { .. } => None,
        })
        .collect()
}

// The count is of all the session's agents, which can work in several repositories, so the refusal
// then says whose limit it is.
pub(crate) fn admit(
    entries: &[Entry],
    group: Group,
    now: i64,
    cap: u64,
    whose: Option<&Path>,
) -> Result<(), String> {
    let running = live(entries.iter().filter(|entry| entry.group() == group), now);
    if u64::try_from(running).is_ok_and(|running| running < cap) {
        return Ok(());
    }
    let (agents, key) = match group {
        Group::SliceLead => ("slice leads", "slices"),
        Group::Other => ("agents", "agents"),
    };
    let whose = whose
        .map(|repository| format!(" of the repository {}", repository.display()))
        .unwrap_or_default();
    Err(format!(
        "ShipIt: {running} {agents} are already running in this session; the setup allows {cap} ([agents.parallel] {key}{whose}). Wait for one to finish, then start it again."
    ))
}

fn oldest<'a>(entries: impl Iterator<Item = &'a Entry>) -> Option<&'a Entry> {
    entries.min_by_key(|entry| (entry.at(), file_name(entry)))
}

// A start that was admitted turns its reservation into an agent. One with no reservation (an
// agent that was resumed, or a teammate's message) is counted too, if it is not counted yet.
pub(crate) fn on_start(entries: &[Entry], group: Group, agent_id: &str, now: i64) -> Vec<Change> {
    let counted = entries
        .iter()
        .any(|entry| matches!(entry, Entry::Running { agent_id: id, .. } if id == agent_id));
    if counted {
        return Vec::new();
    }
    let running = Entry::Running {
        group,
        agent_id: agent_id.to_owned(),
        at: now,
    };
    let reservation = oldest(entries.iter().filter(|entry| {
        matches!(entry, Entry::Reserved { group: of, at, .. } if *of == group && in_flight(*at, now))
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

// When the turn ends, a running agent that the session does not list is a leak: its stop was lost.
// A young one stays, because it can start after the list was made, and with no list every one
// stays. The list leaves out the agents a slice lead started in the foreground, so while it holds a
// slice lead only an unlisted slice lead is a leak: too few starts are safer than uncounted ones.
// A start may still be in flight, because a slice lead starts agents while the main session's turn
// ends.
pub(crate) fn reconcile(entries: &[Entry], listed: Option<&[String]>, now: i64) -> Vec<Change> {
    let is_listed = |id: &String| listed.is_none_or(|ids| ids.contains(id));
    let lead_listed = entries.iter().any(|entry| {
        matches!(entry, Entry::Running { group: Group::SliceLead, agent_id, .. } if is_listed(agent_id))
    });
    entries
        .iter()
        .filter(|entry| !in_flight(entry.at(), now))
        .filter(|entry| match entry {
            Entry::Reserved { .. } => true,
            Entry::Running {
                group, agent_id, ..
            } => !is_listed(agent_id) && (*group == Group::SliceLead || !lead_listed),
        })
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
            MakerRecord::Start { .. } | MakerRecord::Failed { .. } | MakerRecord::Run { .. } => {
                None
            }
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
        | MakerRecord::Failed { .. } => None,
    })
}

// `admitted_of` in the record of every repository, with the git folder that the line names: that of
// the repository which judged the start.
pub(crate) fn admitted_where(log: &str, agent: &str) -> Option<(PathBuf, Admitted)> {
    #[derive(Deserialize)]
    struct Tagged {
        repo: PathBuf,
        #[serde(flatten)]
        line: Admitted,
    }
    let admitted = admitted_of(log, agent)?;
    let tagged = log
        .lines()
        .filter_map(|line| serde_json::from_str::<Tagged>(line).ok())
        .find(|tagged| tagged.line == admitted)?;
    Some((tagged.repo, admitted))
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
            MakerRecord::Start { .. } | MakerRecord::Failed { .. } => {}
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

// The branches a maker of this session is still starting: its start line is written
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
            | MakerRecord::Failed { .. }
            | MakerRecord::Admitted(_)
            | MakerRecord::Run { .. } => None,
        })
        .collect()
}

// The branches of the makers that were launched and have not ended: the run line of a call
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
                    matches!(other, MakerRecord::Run { session: s, call: c, agent }
                        if s == session && c == call && up(agent))
                })
                .then(|| branch.clone()),
            MakerRecord::Failed { .. } | MakerRecord::Admitted(_) | MakerRecord::Run { .. } => None,
        })
        .collect()
}

// The admitted lines of the agents that are starting or running: a start in flight has its call in
// the ledger, a running agent is paired with its call by its run line.
pub(crate) fn up(log: &str, session: &str, entries: &[Entry], now: i64) -> Vec<Admitted> {
    let starting = live_calls(entries, now);
    admitted(log)
        .into_iter()
        .filter(|line| line.session == session && starting.contains(&line.call))
        .chain(entries.iter().filter_map(|entry| match entry {
            Entry::Running { agent_id, .. } => admitted_of(log, agent_id),
            Entry::Reserved { .. } => None,
        }))
        .collect()
}

// The one value that the lines of a prompt with this mark give, cut out of each line by the caller.
pub(crate) fn one_named<'a>(
    prompt: &'a str,
    mark: &str,
    cut: impl Fn(&'a str) -> &'a str,
    (none, two): (&'static str, &'static str),
) -> Result<Option<&'a str>, &'static str> {
    let mut named: Vec<&str> = Vec::new();
    for line in prompt.lines() {
        let Some(rest) = line.trim().strip_prefix(mark) else {
            continue;
        };
        let value = cut(rest);
        if value.is_empty() {
            return Err(none);
        }
        if !named.contains(&value) {
            named.push(value);
        }
    }
    match named.as_slice() {
        [] => Ok(None),
        [value] => Ok(Some(value)),
        [_, _, ..] => Err(two),
    }
}

// The branch a prompt names with `shipit-branch:` lines, read as the review gate reads them: the
// first word after the colon, a trailing full stop dropped. Two different names, or an empty one,
// are refused in the review gate's own words.
pub(crate) fn branch_line(prompt: &str) -> Result<Option<&str>, &'static str> {
    one_named(
        prompt,
        BRANCH_LINE,
        |rest| {
            let word = rest.split_whitespace().next().unwrap_or_default();
            word.trim_end_matches('.')
        },
        (
            "the shipit-branch line names no branch",
            "the prompt names two branches",
        ),
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CommitVerdict {
    Pass,
    Warn(String),
    Refuse(String),
}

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

// Only a slice's worktree is held to a branch, and its path names that branch, so no record is
// needed. A detached HEAD is a rebase stop or an amend, no switch away.
pub(crate) fn commit_verdict(top: &Path, branch: Option<&str>) -> CommitVerdict {
    let Some((goal, slice)) = slice_of_worktree(top) else {
        return CommitVerdict::Pass;
    };
    let wanted = slice_branch(&goal, &slice);
    match branch {
        Some(named) if named == wanted => CommitVerdict::Pass,
        Some(_other) => CommitVerdict::Refuse(refusal(&wanted)),
        None => CommitVerdict::Warn(detached(&wanted)),
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::pure::branch::slice_branch as branch_of;
    use crate::pure::goal::GoalName;
    use crate::pure::roadmap::SliceName;
    use crate::pure::worktrees::slice_worktree;

    // 0000-01-01T00:00:00Z and 9999-12-31T23:59:59Z.
    const FIRST: i64 = -62_167_219_200;
    const LAST: i64 = 253_402_300_799;

    fn id() -> impl Strategy<Value = String> {
        "[a-z0-9_-]{1,8}"
    }

    const GROUPS: [Group; 2] = [Group::SliceLead, Group::Other];

    fn group() -> impl Strategy<Value = Group> {
        proptest::sample::select(GROUPS.to_vec())
    }

    fn entry() -> impl Strategy<Value = Entry> {
        prop_oneof![
            (group(), id(), 0_i64..1000).prop_map(|(group, tool_use_id, at)| Entry::Reserved {
                group,
                tool_use_id,
                at
            }),
            (group(), id(), 0_i64..1000).prop_map(|(group, agent_id, at)| Entry::Running {
                group,
                agent_id,
                at
            }),
        ]
    }

    fn live_of(entries: &[Entry], wanted: Group, now: i64) -> usize {
        entries
            .iter()
            .filter(|entry| match entry {
                Entry::Running { group, .. } => *group == wanted,
                Entry::Reserved { group, at, .. } => *group == wanted && now - at < 120,
            })
            .count()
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
        fn slice_leads_and_other_agents_never_take_each_others_places(
            entries in proptest::collection::vec(entry(), 0..8),
            now in 0_i64..1200,
            caps in (1_usize..6, 1_usize..6),
        ) {
            for (group, cap) in [(Group::SliceLead, caps.0), (Group::Other, caps.1)] {
                let admitted = admit(&entries, group, now, u64::try_from(cap).expect("a small cap"), None);
                prop_assert_eq!(admitted.is_ok(), live_of(&entries, group, now) < cap);
            }
        }

        #[test]
        fn start_then_stop_returns_to_zero(
            order in (1_usize..6).prop_flat_map(|n| {
                let turns: Vec<usize> = (0..n).flat_map(|i| [i, i, i]).collect();
                Just(turns).prop_shuffle()
            }),
            groups in proptest::collection::vec(group(), 6),
            at in 0_i64..1000,
        ) {
            let mut seen = [0_u8; 6];
            let mut entries: Vec<Entry> = Vec::new();
            for who in order {
                let phase = seen.get_mut(who).expect("an id below six");
                let group = *groups.get(who).expect("a group for each id");
                let name = format!("x{who}");
                let changes = match *phase {
                    0 => vec![Change::Write(Entry::Reserved { group, tool_use_id: name, at })],
                    1 => on_start(&entries, group, &name, at),
                    _ => on_stop(&entries, &name),
                };
                *phase += 1;
                entries = applied(entries, &changes);
                for group in GROUPS {
                    let up = groups.iter().zip(seen).filter(|(of, phase)| **of == group && matches!(phase, 1 | 2));
                    prop_assert_eq!(live_of(&entries, group, at), up.count());
                }
            }
            prop_assert_eq!(live(&entries, at), 0);
            prop_assert_eq!(entries, Vec::<Entry>::new());
        }

        #[test]
        fn a_started_agent_is_counted_once(
            entries in proptest::collection::vec(entry(), 0..6).prop_map(unique),
            groups in (group(), group()),
            agent in id(),
            now in 0_i64..1000,
        ) {
            let others = entries
                .into_iter()
                .filter(|e| !matches!(e, Entry::Running { agent_id, .. } if *agent_id == agent))
                .collect();
            let once = applied(others, &on_start(&[], groups.0, &agent, now));
            prop_assert!(on_start(&once, groups.1, &agent, now + 1).is_empty());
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
                    Entry::Reserved { tool_use_id, at, .. } if now - at < 120 => Some(tool_use_id.clone()),
                    Entry::Reserved { .. } | Entry::Running { .. } => None,
                })
                .collect();
            prop_assert_eq!(&calls, &expected);
            let running = entries.iter().filter(|entry| matches!(entry, Entry::Running { .. })).count();
            prop_assert_eq!(live(&entries, now), running + calls.len());
        }

        #[test]
        fn a_project_note_is_never_an_entry_and_takes_no_place(
            entries in proptest::collection::vec(entry(), 0..6).prop_map(unique),
            agents in proptest::collection::vec(id(), 0..6),
            at in 0_i64..1000,
        ) {
            let folder: Vec<(String, String)> = entries
                .iter()
                .map(|entry| (file_name(entry), utc_text(entry.at())))
                .chain(agents.iter().map(|agent| (note_name(agent), utc_text(at))))
                .collect();
            let read: Vec<Entry> = folder
                .iter()
                .filter_map(|(name, text)| parse_entry(name, text))
                .collect();
            prop_assert_eq!(read, entries);
        }

        #[test]
        fn a_project_note_reads_back_unless_a_path_is_no_line(
            common in "/[a-z .é\n]{0,12}",
            folder in "/[a-z .é\n]{0,12}",
        ) {
            let is_line = !common.contains('\n') && !folder.contains('\n');
            let note = ProjectNote { common: PathBuf::from(common), folder: PathBuf::from(folder) };
            let read = note_text(&note).and_then(|text| parse_note(&text));
            prop_assert_eq!(read, is_line.then_some(note));
        }

        #[test]
        fn a_message_is_refused_unless_the_session_is_in_the_agents_project(
            home in "/[a-c]",
            here in proptest::option::of("/[a-c]"),
        ) {
            let note = ProjectNote { common: PathBuf::from(&home), folder: PathBuf::from("/my projects/f") };
            let refusal = message_refusal("a1", &note, here.as_deref().map(Path::new), Path::new("/c"));
            prop_assert_eq!(refusal.is_some(), here.as_deref() != Some(home.as_str()));
            if let Some(text) = refusal {
                prop_assert!(text.contains("Run \"cd '/my projects/f'\" alone"));
            }
        }

        #[test]
        fn leaked_reservations_expire(
            group in group(),
            tool_use_id in id(),
            at in 0_i64..1000,
            age in 0_i64..400,
        ) {
            let entries = [Entry::Reserved { group, tool_use_id, at }];
            prop_assert_eq!(live(&entries, at + age), usize::from(age < 120));
        }

        #[test]
        fn a_failed_call_frees_its_reservation(
            entries in proptest::collection::vec(entry(), 0..6).prop_map(unique),
            group in group(),
            tool_use_id in id(),
            now in 0_i64..1000,
        ) {
            let reserved = Entry::Reserved { group, tool_use_id: tool_use_id.clone(), at: now };
            let before = applied(entries, &[Change::Write(reserved)]);
            let after = applied(before.clone(), &on_failure(&before, &tool_use_id));
            let others: Vec<Entry> = before
                .into_iter()
                .filter(|e| !matches!(e, Entry::Reserved { tool_use_id: id, .. } if *id == tool_use_id))
                .collect();
            prop_assert_eq!(after, others);
        }

        #[test]
        fn a_stop_drops_the_old_agents_the_session_does_not_list(
            agents in proptest::collection::vec((entry(), any::<bool>()), 0..8),
            strangers in proptest::collection::vec(id(), 0..3),
            now in 0_i64..1200,
        ) {
            let entries = unique(agents.iter().map(|(entry, _)| entry.clone()).collect());
            let mut listed = strangers;
            listed.extend(agents.iter().filter_map(|(entry, listed)| match entry {
                Entry::Running { agent_id, .. } if *listed => Some(agent_id.clone()),
                Entry::Running { .. } | Entry::Reserved { .. } => None,
            }));
            let after = applied(entries.clone(), &reconcile(&entries, Some(&listed), now));
            let unknown = applied(entries.clone(), &reconcile(&entries, None, now));
            let lead_listed = entries.iter().any(|entry| {
                matches!(entry, Entry::Running { group: Group::SliceLead, agent_id, .. } if listed.contains(agent_id))
            });
            for entry in &entries {
                if let Entry::Running { group, agent_id, at } = entry {
                    let young = now - at < 120;
                    let kept = match group {
                        Group::SliceLead => false,
                        Group::Other => lead_listed,
                    };
                    prop_assert_eq!(after.contains(entry), listed.contains(agent_id) || young || kept);
                    prop_assert!(unknown.contains(entry));
                }
            }
            let starting = |entries: &[Entry], oldest: i64| -> Vec<Entry> {
                entries
                    .iter()
                    .filter(|e| matches!(e, Entry::Reserved { at, .. } if *at > oldest))
                    .cloned()
                    .collect()
            };
            prop_assert_eq!(starting(&after, i64::MIN), starting(&entries, now - 120));
        }

        #[test]
        fn seconds_round_trips(at in FIRST..=LAST) {
            let text = utc_text(at);
            prop_assert_eq!(seconds(&text), Some(at));
            prop_assert_eq!(seconds(&format!("{text}\n")), None);
            prop_assert_eq!(parse_entry("a-x", &format!("{text}\n")), Some(Entry::Running { group: Group::Other, agent_id: "x".to_owned(), at }));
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

    fn record() -> impl Strategy<Value = MakerRecord> {
        prop_oneof![
            (word(), word(), slice_branch()).prop_map(|(session, call, branch)| {
                MakerRecord::Start {
                    session,
                    call,
                    branch,
                }
            }),
            (word(), word()).prop_map(|(session, call)| MakerRecord::Failed { session, call }),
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

    fn small_record() -> impl Strategy<Value = MakerRecord> {
        let session = || proptest::sample::select(vec!["s1", "s2"]).prop_map(str::to_owned);
        let call = || proptest::sample::select(vec!["c1", "c2", "c3"]).prop_map(str::to_owned);
        let branch =
            || proptest::sample::select(vec!["slice/g/x", "slice/g/y"]).prop_map(str::to_owned);
        prop_oneof![
            (session(), call(), branch()).prop_map(|(session, call, branch)| MakerRecord::Start {
                session,
                call,
                branch
            }),
            (session(), call()).prop_map(|(session, call)| MakerRecord::Failed { session, call }),
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn record_lines_round_trip_and_unknown_lines_are_skipped(
            record in record(),
            junk in "[a-z ]{0,10}",
        ) {
            let text = record_line(&record);
            prop_assert!(text.ends_with('\n'));
            prop_assert_eq!(text.lines().count(), 1);
            prop_assert_eq!(parse_record(text.trim_end()), Some(record.clone()));
            // the lines of older versions (launched, maker) are unknown now, and read as no line
            let unknown = "{\"event\":\"mystery\",\"session\":\"s\"}\n\
                {\"event\":\"launched\",\"session\":\"s\",\"call\":\"c\",\"agent\":\"a\"}\n\
                {\"event\":\"maker\",\"session\":\"s\",\"agent\":\"a\"}\n";
            let log = format!("{junk}\n{unknown}{text}{unknown}");
            prop_assert_eq!(records(&log), vec![record.clone()]);
            let wanted = match record {
                MakerRecord::Admitted(line) => vec![line],
                MakerRecord::Start { .. } | MakerRecord::Failed { .. } | MakerRecord::Run { .. } => {
                    Vec::new()
                }
            };
            prop_assert_eq!(admitted(&log), wanted);
            prop_assert_eq!(parse_record(&junk), None);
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
                    records.push(MakerRecord::Run {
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
        fn a_running_maker_is_a_start_whose_run_agent_is_in_the_ledger(
            calls in proptest::collection::vec(
                (any::<bool>(), any::<bool>(), any::<bool>()),
                0..6,
            ),
        ) {
            let mut records = Vec::new();
            let mut entries = vec![Entry::Reserved { group: Group::Other, tool_use_id: "c0".to_owned(), at: 0 }];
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
                    records.push(MakerRecord::Run {
                        session: "s1".to_owned(),
                        call: call.clone(),
                        agent: agent.clone(),
                    });
                }
                if *launched_elsewhere {
                    records.push(MakerRecord::Run {
                        session: "s2".to_owned(),
                        call: call.clone(),
                        agent: agent.clone(),
                    });
                }
                if *up {
                    entries.push(Entry::Running { group: Group::Other, agent_id: agent, at: 0 });
                }
                if *launched && *up {
                    expected.push(branch);
                }
            }
            prop_assert_eq!(running_maker_branches(&log_of(&records), &entries), expected);
        }

        #[test]
        fn the_agents_that_are_up_are_the_admitted_ones_starting_or_running(
            calls in proptest::collection::vec((0_usize..4, any::<bool>()), 0..6),
        ) {
            let mut records = Vec::new();
            let mut entries = Vec::new();
            let mut expected = Vec::new();
            for (at, (phase, mine)) in calls.iter().enumerate() {
                let (call, agent) = (format!("c{at}"), format!("a{at}"));
                let session = if *mine { "s1" } else { "s2" };
                let line = admitted_of_call(session, &call, Some("g"));
                records.push(line.clone());
                let reserved = |at| Entry::Reserved { group: Group::SliceLead, tool_use_id: call.clone(), at };
                let is_up = match phase {
                    0 => { entries.push(reserved(1000)); *mine }
                    1 => { entries.push(reserved(0)); false }
                    _ => {
                        records.push(MakerRecord::Run { session: session.to_owned(), call: call.clone(), agent: agent.clone() });
                        if *phase == 2 {
                            entries.push(Entry::Running { group: Group::SliceLead, agent_id: agent, at: 0 });
                        }
                        *phase == 2
                    }
                };
                if is_up {
                    expected.push(line);
                }
            }
            let found: Vec<MakerRecord> =
                up(&log_of(&records), "s1", &entries, 1000).into_iter().map(MakerRecord::Admitted).collect();
            prop_assert_eq!(found.len(), expected.len());
            prop_assert!(expected.iter().all(|line| found.contains(line)));
        }

        #[test]
        fn a_commit_in_a_slice_worktree_is_held_to_its_slice_branch(
            main in "(/[a-z]{1,6}){1,3}",
            goal in "[a-z][a-z0-9-]{0,8}",
            other_goal in "[a-z][a-z0-9-]{0,8}",
            slice in "[a-z][a-z0-9-]{0,8}",
        ) {
            prop_assume!(slice != "roadmap" && other_goal != goal);
            let (goal, other_goal) = (
                GoalName::parse(&goal).expect("a goal name"),
                GoalName::parse(&other_goal).expect("a goal name"),
            );
            let slice = SliceName::parse(&slice).expect("a slice name");
            let top = slice_worktree(Path::new(&main), &goal, &slice);
            let wanted = branch_of(&goal, &slice);
            prop_assert_eq!(commit_verdict(&top, Some(&wanted)), CommitVerdict::Pass);
            for off in [branch_of(&other_goal, &slice), "main".to_owned(), "slice/x".to_owned()] {
                prop_assert_eq!(
                    commit_verdict(&top, Some(&off)),
                    CommitVerdict::Refuse(refusal(&wanted))
                );
            }
            prop_assert_eq!(commit_verdict(&top, None), CommitVerdict::Warn(detached(&wanted)));
        }

        #[test]
        fn a_commit_outside_a_slice_worktree_passes_on_any_branch(
            folder in "(/[a-z]{1,6}){1,3}(/\\.claude/worktrees/agent-[a-z0-9]{1,8})?",
            branch in proptest::option::of("[a-z/]{1,10}"),
        ) {
            prop_assert_eq!(commit_verdict(Path::new(&folder), branch.as_deref()), CommitVerdict::Pass);
        }
    }

    #[test]
    fn the_cap_message_is_exact() {
        let two = |group: Group| {
            ["a", "b"].map(|id| Entry::Running {
                group,
                agent_id: id.to_owned(),
                at: 0,
            })
        };
        assert_eq!(
            admit(&two(Group::Other), Group::Other, 5, 2, None),
            Err("ShipIt: 2 agents are already running in this session; the setup allows 2 ([agents.parallel] agents). Wait for one to finish, then start it again.".to_owned())
        );
        assert_eq!(
            admit(&two(Group::SliceLead), Group::SliceLead, 5, 2, None),
            Err("ShipIt: 2 slice leads are already running in this session; the setup allows 2 ([agents.parallel] slices). Wait for one to finish, then start it again.".to_owned())
        );
    }

    #[test]
    fn the_cap_message_names_the_repository_whose_limit_it_is() {
        let entries = [Entry::Running {
            group: Group::Other,
            agent_id: "a".to_owned(),
            at: 0,
        }];
        assert_eq!(
            admit(&entries, Group::Other, 5, 1, Some(Path::new("/w/front end"))),
            Err("ShipIt: 1 agents are already running in this session; the setup allows 1 ([agents.parallel] agents of the repository /w/front end). Wait for one to finish, then start it again.".to_owned())
        );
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

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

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
                let wanted: Vec<(String, Option<Admitted>)> = agents_where(&records, |line| {
                    line.goal.as_deref() == Some(goal)
                })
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
