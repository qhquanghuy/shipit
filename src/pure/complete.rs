use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use toml::Table;

use crate::pure::agent_ledger::MakerRecord;
use crate::pure::branch::{parse_slice_branch, slice_branch};
use crate::pure::finding::Class;
use crate::pure::goal::{GoalName, QualifiedDoneWhen};
use crate::pure::goal_pick::element_name;
use crate::pure::goal_repo::toml_string;
use crate::pure::logbook::{
    Decision, Entry, FixedNote, Logged, SameNote, fixed_notes, is_shipped_by, joined, same_notes,
};
use crate::pure::quote::{shell_word, shell_word_if_needed};
use crate::pure::repo_path::RepoPath;
use crate::pure::review::Stored;
use crate::pure::roadmap::{Roadmap, SliceName, splits, unnamed_items};
use crate::pure::run_record::SessionLine;
use crate::pure::setup::toml_table;
use crate::pure::state::{Open, open_in_goal};
use crate::pure::text::{comma_list, plain};
use crate::pure::user_folder::of_repo;

const TITLE_CHARS: usize = 70;

#[derive(Debug, PartialEq)]
pub(crate) struct IssueDraft {
    pub(crate) title: String,
    pub(crate) body: String,
}

#[derive(Debug, PartialEq)]
pub(crate) struct Plan {
    pub(crate) issues: Vec<IssueDraft>,
    // The known issues left out of the drafts: joined into another's, or fixed.
    pub(crate) joined: u64,
    pub(crate) fixed: u64,
}

// The findings of the receipts the known issues name, by (kind, key).
pub(crate) type Findings = BTreeMap<(String, String), Vec<Stored>>;

fn clipped(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default();
    let mut clipped: String = line.chars().take(TITLE_CHARS).collect();
    if line.chars().count() > TITLE_CHARS {
        clipped.push('…');
    }
    clipped
}

// A group of known issues is one finding: its draft reads like its first entry's, with the
// highest class of its members.
fn draft(goal: &GoalName, members: &[&Known<'_>]) -> Option<IssueDraft> {
    let first = members.first()?;
    let slice = first.slice;
    let issue = &first.issue;
    let class = members
        .iter()
        .map(|member| {
            member
                .stored
                .map_or(Class::NiceToFix, |stored| stored.class)
        })
        .max_by_key(|class| urgency(*class))
        .unwrap_or(Class::NiceToFix);
    let text = first
        .stored
        .map_or("(the receipt is not in the store)", |stored| {
            stored.text.as_str()
        });
    let title = format!(
        "{goal}/{slice}: {} {}: {}",
        issue.kind,
        issue.finding,
        clipped(text)
    );
    let mut body = String::new();
    writeln!(
        body,
        "Known issue of slice {slice} of goal {goal}, found by {} ({class}) and left unfixed.\n",
        issue.kind
    )
    .ok();
    writeln!(body, "Finding {}: {text}\n", issue.finding).ok();
    writeln!(body, "Logged by {}. Reason: {}", issue.by, issue.reason).ok();
    if members.len() > 1 {
        let others: Vec<String> = members
            .iter()
            .skip(1)
            .map(|member| format!("{} {}", member.issue.kind, member.issue.finding))
            .collect();
        writeln!(body, "Also logged as: {}", others.join(", ")).ok();
    }
    Some(IssueDraft { title, body })
}

const fn urgency(class: Class) -> u8 {
    match class {
        Class::MustFix => 2,
        Class::MustAnswer => 1,
        Class::NiceToFix => 0,
    }
}

struct KnownIssue<'a> {
    kind: &'a str,
    key: &'a str,
    finding: &'a str,
    reason: &'a str,
    by: &'a str,
}

struct Known<'a> {
    slice: &'a SliceName,
    issue: KnownIssue<'a>,
    stored: Option<&'a Stored>,
    // The text the way two reviews that worded one finding alike would still agree on it.
    folded: Option<String>,
}

impl Known<'_> {
    fn name(&self) -> (&str, &str, &str) {
        (self.issue.kind, self.issue.finding, self.issue.key)
    }
}

fn fold(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

type NotesOf<'a, T> = BTreeMap<&'a SliceName, Vec<T>>;

// Two known issues of one slice are one finding when their texts agree once folded, or when a
// chain of same notes joins them.
fn linked(notes: &NotesOf<'_, SameNote>, a: &Known<'_>, b: &Known<'_>) -> bool {
    let alike = a.folded.is_some() && a.folded == b.folded;
    a.slice == b.slice
        && (alike
            || notes
                .get(a.slice)
                .is_some_and(|own| joined(own, a.name(), b.name())))
}

// The groups of known issues that are one finding, each as indices of its members in the order
// they were logged, the groups in the order of their first member.
fn groups_of(known: &[Known<'_>], notes: &NotesOf<'_, SameNote>) -> Vec<Vec<usize>> {
    let mut groups = (0..known.len()).fold(Vec::<Vec<usize>>::new(), |groups, at| {
        let (touching, mut apart): (Vec<_>, Vec<_>) = groups.into_iter().partition(|group| {
            group.iter().any(|other| {
                known
                    .get(*other)
                    .zip(known.get(at))
                    .is_some_and(|(a, b)| linked(notes, a, b))
            })
        });
        let mut merged: Vec<usize> = touching.into_iter().flatten().chain([at]).collect();
        merged.sort_unstable();
        apart.push(merged);
        apart
    });
    groups.sort_unstable();
    groups
}

fn is_fixed(members: &[&Known<'_>], fixed: &NotesOf<'_, FixedNote>) -> bool {
    members.iter().any(|member| {
        fixed
            .get(member.slice)
            .is_some_and(|own| own.iter().any(|note| note.names() == member.name()))
    })
}

// One draft for each group of the goal's known issues that no fix closed, and how many known
// issues went into another's draft or were fixed.
pub(crate) fn issue_drafts(
    goal: &GoalName,
    entries: &[Logged],
    findings: &Findings,
) -> (Vec<IssueDraft>, u64, u64) {
    let known: Vec<Known<'_>> = entries
        .iter()
        .filter_map(|logged| match &logged.entry {
            Entry::KnownIssue {
                kind,
                key,
                finding,
                reason,
                by,
            } => {
                let stored = findings
                    .get(&(kind.clone(), key.clone()))
                    .and_then(|all| all.iter().find(|stored| stored.id == *finding));
                Some(Known {
                    slice: &logged.slice,
                    issue: KnownIssue {
                        kind,
                        key,
                        finding,
                        reason,
                        by,
                    },
                    stored,
                    folded: stored.map(|stored| fold(&stored.text)),
                })
            }
            Entry::Receipt { .. }
            | Entry::Note { .. }
            | Entry::Answer { .. }
            | Entry::ShippedMerge { .. }
            | Entry::ShippedProof { .. }
            | Entry::Started { .. }
            | Entry::Raise { .. }
            | Entry::Decision(_) => None,
        })
        .collect();
    let slices: Vec<&SliceName> = known.iter().map(|each| each.slice).collect();
    let same_by_slice: NotesOf<'_, SameNote> = slices
        .iter()
        .map(|slice| (*slice, same_notes(entries, slice)))
        .collect();
    let fixed_by_slice: NotesOf<'_, FixedNote> = slices
        .iter()
        .map(|slice| (*slice, fixed_notes(entries, slice)))
        .collect();
    let (mut drafts, mut into_others, mut fixed) = (Vec::new(), 0_u64, 0_u64);
    for group in groups_of(&known, &same_by_slice) {
        let members: Vec<&Known<'_>> = group.iter().filter_map(|at| known.get(*at)).collect();
        let size = u64::try_from(members.len()).unwrap_or(u64::MAX);
        if is_fixed(&members, &fixed_by_slice) {
            fixed += size;
        } else if let Some(made) = draft(goal, &members) {
            drafts.push(made);
            into_others += size.saturating_sub(1);
        }
    }
    (drafts, into_others, fixed)
}

// The rerun of a half-done completion skips the first `made` drafts, so an event may be logged only
// when it keeps those drafts, in their place.
pub(crate) fn keeps_made_issues(
    goal: &GoalName,
    (before, after): (&[Logged], &[Logged]),
    findings: &Findings,
    made: usize,
) -> bool {
    let titles = |entries: &[Logged]| -> Vec<String> {
        issue_drafts(goal, entries, findings)
            .0
            .into_iter()
            .take(made)
            .map(|draft| draft.title)
            .collect()
    };
    titles(before) == titles(after)
}

// The rule of `shipit status` (`open_in_goal`), so the two never disagree on a goal.
pub(crate) fn plan(
    goal: &GoalName,
    roadmap: &Roadmap,
    entries: &[Logged],
    findings: &Findings,
) -> Result<Plan, Vec<Open>> {
    let unnamed: Vec<(&SliceName, Vec<QualifiedDoneWhen>)> = roadmap
        .elements
        .iter()
        .map(element_name)
        .map(|name| (name, unnamed_items(roadmap, name)))
        .collect();
    let elements: Vec<(&SliceName, &[QualifiedDoneWhen])> = unnamed
        .iter()
        .map(|(name, items)| (*name, items.as_slice()))
        .collect();
    let shipped: Vec<SliceName> = elements
        .iter()
        .filter(|(name, _)| is_shipped_by(entries, name))
        .map(|(name, _)| (*name).clone())
        .collect();
    let open = open_in_goal(&elements, &shipped, &splits(roadmap));
    if !open.is_empty() {
        return Err(open);
    }
    let (issues, joined, fixed) = issue_drafts(goal, entries, findings);
    Ok(Plan {
        issues,
        joined,
        fixed,
    })
}

// The issues made on the way out, which a rerun after a failure skips, and the repository of the
// goal, which keeps its name taken.
pub(crate) fn metrics_toml(issues: &[String], repo: &Path) -> String {
    let urls: Vec<String> = issues.iter().map(|url| format!("{url:?}")).collect();
    format!(
        "[complete]\nissues = [{}]\nrepo = {}\n",
        urls.join(", "),
        toml_string(&repo.to_string_lossy())
    )
}

// The repository a completion record names; None for a record of 0.3.0 or earlier.
pub(crate) fn recorded_repo(text: &str) -> Option<PathBuf> {
    let table = toml_table(text.as_bytes()).ok()?;
    let repo = table.get("complete")?.as_table()?.get("repo")?.as_str()?;
    Some(PathBuf::from(repo))
}

// The issues a half-done completion recorded; None for a file that is not one.
pub(crate) fn recorded_issues(table: &Table) -> Option<Vec<String>> {
    table
        .get("complete")?
        .as_table()?
        .get("issues")?
        .as_array()?
        .iter()
        .map(|url| url.as_str().map(str::to_owned))
        .collect()
}

// One line for each owner answer of the logbook, for the owner to check against the project's
// decisions file; the text is somebody's, so it is shown plain. An agree after a dispute of the same
// finding is the owner's ruling for the reviewer: no answer entry is logged beside it, because an
// answer would close a must-fix that must still be fixed.
pub(crate) fn owner_decisions(entries: &[Logged]) -> Vec<String> {
    let mut disputed: Vec<(&SliceName, String, String, String)> = Vec::new();
    let mut lines = Vec::new();
    for logged in entries {
        match &logged.entry {
            Entry::Answer {
                kind,
                finding,
                text,
                ..
            } => lines.push(plain(&format!("{} {kind} {finding}: {text}", logged.slice))),
            Entry::Decision(Decision::Dispute {
                kind, finding, key, ..
            }) => disputed.push((&logged.slice, kind.clone(), key.clone(), finding.clone())),
            Entry::Decision(Decision::Agree {
                kind,
                finding,
                key,
                by,
            }) if disputed.contains(&(
                &logged.slice,
                kind.clone(),
                key.clone(),
                finding.clone(),
            )) =>
            {
                lines.push(plain(&format!(
                    "{} {kind} {finding}: the owner ruled for the reviewer (agree by {by})",
                    logged.slice
                )));
            }
            Entry::Receipt { .. }
            | Entry::KnownIssue { .. }
            | Entry::ShippedMerge { .. }
            | Entry::ShippedProof { .. }
            | Entry::Started { .. }
            | Entry::Raise { .. }
            | Entry::Note { .. }
            | Entry::Decision(_) => {}
        }
    }
    lines
}

// What the setup adds to the end of a goal: whether the record of the completion stays, and the project's
// decisions file with the owner decisions to check against it.
pub(crate) struct Ending<'a> {
    pub(crate) keep: bool,
    pub(crate) decisions: Option<(&'a RepoPath, Vec<String>)>,
}

const LEFTOVERS: &str = "After the issues it also removes what the lines below name.";
// The issues are printed after the removals: only the lines that start with a dash are removals.
const PRIVATE_LEFTOVERS: &str =
    "After printing the issues it also removes what the lines below that start with a dash name.";

pub(crate) fn maps_noun(count: usize) -> String {
    if count == 1 {
        "1 coverage map".to_owned()
    } else {
        format!("{count} coverage maps")
    }
}

pub(crate) fn maps_refusal(goal: &GoalName, gaps: &[String]) -> String {
    format!(
        "goal {goal} cannot be folded: {}; nothing was changed",
        gaps.join("; ")
    )
}

pub(crate) fn dry_run_text(
    goal: &GoalName,
    titles: &[&str],
    counts: (u64, u64),
    maps_folded: usize,
    ending: &Ending<'_>,
) -> String {
    dry_run_with(
        goal,
        (titles, counts, maps_folded),
        ending,
        ("GitHub issues to create", LEFTOVERS, ".shipit/coverage"),
    )
}

pub(crate) fn private_dry_run_text(
    goal: &GoalName,
    titles: &[&str],
    counts: (u64, u64),
    maps_folded: usize,
    ending: &Ending<'_>,
) -> String {
    dry_run_with(
        goal,
        (titles, counts, maps_folded),
        ending,
        (
            "Known issues to print",
            PRIVATE_LEFTOVERS,
            ".git/shipit/coverage",
        ),
    )
}

pub(crate) fn counted_titles(titles: &[&str], (joined, fixed): (u64, u64)) -> String {
    let count = if joined + fixed == 0 {
        titles.len().to_string()
    } else {
        format!("{}; {joined} joined, {fixed} fixed", titles.len())
    };
    let titles = if titles.is_empty() {
        "none".to_owned()
    } else {
        titles.join("; ")
    };
    format!("({count}): {titles}")
}

pub(crate) fn decisions_text(lines: &[String]) -> String {
    if lines.is_empty() {
        " Owner decisions (0): none.".to_owned()
    } else {
        format!(" Owner decisions ({}): {}.", lines.len(), lines.join("; "))
    }
}

// The words that differ between a committed and a private setup: what happens to the issues, the
// leftovers sentence, and the folder of the fold.
fn dry_run_with(
    goal: &GoalName,
    (titles, counts, maps_folded): (&[&str], (u64, u64), usize),
    ending: &Ending<'_>,
    (issues_label, leftovers, fold_dir): (&str, &str, &str),
) -> String {
    let issues = counted_titles(titles, counts);
    let (keeps, deletes) = if ending.keep {
        (format!("metrics/{goal}.toml."), format!("goals/{goal}/."))
    } else {
        (
            "nothing ([metrics] keep = false).".to_owned(),
            format!("goals/{goal}/ and metrics/{goal}.toml."),
        )
    };
    let folds = if maps_folded == 0 {
        String::new()
    } else {
        format!(
            " Folds: {} into {fold_dir}/{goal}.toml.",
            maps_noun(maps_folded)
        )
    };
    let plain_owner = "Owner: confirm, then run it again with --confirm.".to_owned();
    let (decisions, owner) = match &ending.decisions {
        None => (String::new(), plain_owner),
        Some((_path, lines)) if lines.is_empty() => (decisions_text(lines), plain_owner),
        Some((path, lines)) => (
            decisions_text(lines),
            format!(
                "Owner: check that each owner decision is in {}, then confirm, then run it again with --confirm.",
                path.as_str()
            ),
        ),
    };
    format!(
        "goal {goal} is complete. Keeps: {keeps} {issues_label} {issues}. Deletes: {deletes} {leftovers}{folds}{decisions} {owner}"
    )
}

// What a goal name has left: a time of a record never counts, since an agent may be labelled with a
// goal before the goal is stored.
pub(crate) struct NameTraces {
    pub(crate) started: bool,
    pub(crate) branch: Option<String>,
    pub(crate) kept: bool,
    pub(crate) marked: bool,
}

// The first start of a goal claims its name: before it, a slice branch on the remote, the kept
// metrics file or the used mark is an older goal of that name, named in that order.
pub(crate) fn used_by(goal: &GoalName, traces: NameTraces) -> Option<String> {
    if traces.started {
        return None;
    }
    traces
        .branch
        .or_else(|| traces.kept.then(|| format!("metrics/{goal}.toml")))
        .or_else(|| traces.marked.then(|| format!("used/{goal}")))
}

pub(crate) fn not_complete_text(goal: &GoalName, open: &[Open]) -> String {
    let mut names = Vec::new();
    let mut gaps = Vec::new();
    for why in open {
        match why {
            Open::NotShipped(name) => names.push(name),
            Open::Unnamed(name, items) => {
                gaps.push(format!(
                    "no part of {name} and no slice after it names {}",
                    comma_list(items)
                ));
            }
        }
    }
    if !names.is_empty() {
        gaps.insert(0, format!("{} not shipped", comma_list(names)));
    }
    format!("goal {goal} is not complete: {}", gaps.join("; "))
}

// The coverage pull request is the last thing done, and it never undoes the completion: what stops
// it is told with the commands that finish it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum PullRequest {
    Opened(String),
    Left { why: String, next: Step },
}

pub(crate) fn done_text(
    goal: &GoalName,
    urls: &[String],
    keep: bool,
    maps_folded: usize,
    (base, folder): (&str, Option<&str>),
    pull_request: Option<&PullRequest>,
) -> String {
    let made = format!("{} issues created ({})", urls.len(), comma_list(urls));
    let line = done_line(goal, &made, keep);
    match pull_request {
        None => line,
        Some(pull_request) => format!(
            "{line}; {}",
            coverage_text(goal, (maps_folded, urls), (base, folder), pull_request)
        ),
    }
}

// `folder`: where the commands that are left run; None only when that is the repository shipit
// stands in.
pub(crate) fn coverage_text(
    goal: &GoalName,
    (maps, urls): (usize, &[String]),
    (base, folder): (&str, Option<&str>),
    pull_request: &PullRequest,
) -> String {
    let fold = folded_into(goal, maps, ".shipit/coverage");
    let branch = coverage_branch(goal);
    match pull_request {
        PullRequest::Opened(url) => {
            format!("{fold} and committed on {branch}: pull request {url}")
        }
        PullRequest::Left { why, next } => {
            let commands: Vec<String> = fold_commands(goal, (maps, urls), base, *next)
                .into_iter()
                .map(|command| match folder {
                    None => command,
                    Some(folder) => in_folder(folder, &command),
                })
                .collect();
            format!(
                "{fold}, {}, and no pull request is open ({why}); run each of these alone:\n{}",
                coverage_state(goal, *next),
                commands.join("\n")
            )
        }
    }
}

fn in_folder(folder: &str, command: &str) -> String {
    command.strip_prefix("git ").map_or_else(
        || format!("cd {folder} && {command}"),
        |rest| format!("git -C {folder} {rest}"),
    )
}

pub(crate) fn private_done_text(
    goal: &GoalName,
    printed: usize,
    keep: bool,
    maps_folded: usize,
) -> String {
    let line = done_line(goal, &format!("{printed} known issues printed above"), keep);
    if maps_folded == 0 {
        line
    } else {
        let folded = folded_into(goal, maps_folded, ".git/shipit/coverage");
        format!("{line}; {folded}")
    }
}

// The part that says what was made differs between a committed and a private setup.
fn done_line(goal: &GoalName, made: &str, keep: bool) -> String {
    if keep {
        format!("goal {goal} completed: metrics/{goal}.toml kept, {made}, goals/{goal}/ deleted")
    } else {
        format!("goal {goal} completed: {made}, goals/{goal}/ and metrics/{goal}.toml deleted")
    }
}

pub(crate) fn folded_into(goal: &GoalName, maps_folded: usize, fold_dir: &str) -> String {
    format!(
        "{} folded into {fold_dir}/{goal}.toml",
        maps_noun(maps_folded)
    )
}

// A private setup prints the known issues instead of opening them: each whole, its body indented.
pub(crate) fn printed_issues(issues: &[IssueDraft]) -> Vec<String> {
    issues
        .iter()
        .flat_map(|issue| {
            std::iter::once(format!("known issue: {}", issue.title))
                .chain(issue.body.lines().map(|line| format!("  {line}")))
        })
        .collect()
}

// What belongs to a goal is told by the store (its roadmap, its logbook, its runs) and by the maker
// record lines that name the goal; a name that another goal may share is never taken on a guess.
fn branch_goal(branch: &str) -> Option<String> {
    parse_slice_branch(branch).map(|(goal, _slice)| goal.to_string())
}

// The goal a line of the maker record names: an admitted line carries it, a start line has it in
// the slice branch.
fn named_goal(record: &MakerRecord) -> Option<String> {
    match record {
        MakerRecord::Admitted(line) => line.goal.clone(),
        MakerRecord::Start { branch, .. } => branch_goal(branch),
        MakerRecord::Failed { .. } | MakerRecord::Run { .. } => None,
    }
}

// A call is one launch; its lines carry the session and the call id.
fn call_of(record: &MakerRecord) -> (&str, &str) {
    match record {
        MakerRecord::Admitted(line) => (&line.session, &line.call),
        MakerRecord::Start { session, call, .. }
        | MakerRecord::Failed { session, call }
        | MakerRecord::Run { session, call, .. } => (session, call),
    }
}

fn agent_of(record: &MakerRecord) -> Option<&str> {
    match record {
        MakerRecord::Run { agent, .. } => Some(agent),
        MakerRecord::Admitted(_) | MakerRecord::Start { .. } | MakerRecord::Failed { .. } => None,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Rewrite {
    pub(crate) kept: String,
    pub(crate) removed: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Trimmed {
    pub(crate) agents: BTreeSet<String>,
    pub(crate) makers: Rewrite,
    pub(crate) sessions: Rewrite,
}

fn rewrite(text: &str, belongs: impl Fn(&str) -> bool) -> Rewrite {
    let (gone, kept): (Vec<&str>, Vec<&str>) =
        text.split_inclusive('\n').partition(|line| belongs(line));
    Rewrite {
        kept: kept.concat(),
        removed: gone.len(),
    }
}

// A line that is not a record of `repo` is not the goal's, so it stays. A session goes only when
// every goal it names is this one: a session that also worked for another goal is still that
// goal's cost. The session that runs the completion stays: without its line the next command says
// the hooks are not loaded.
pub(crate) fn trim_records(
    makers: &str,
    sessions: &str,
    goal: &GoalName,
    repo: &Path,
    current: Option<&str>,
) -> Trimmed {
    let name = goal.to_string();
    let records: Vec<MakerRecord> = makers
        .lines()
        .filter(|line| of_repo(line, repo))
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    let calls: BTreeSet<(&str, &str)> = records
        .iter()
        .filter(|record| named_goal(record).as_deref() == Some(name.as_str()))
        .map(call_of)
        .collect();
    let ours = |record: &MakerRecord| calls.contains(&call_of(record));
    let agents: BTreeSet<String> = records
        .iter()
        .filter(|record| ours(record))
        .filter_map(agent_of)
        .map(str::to_owned)
        .collect();
    let mut named: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    for record in &records {
        let session = match record {
            MakerRecord::Admitted(line) => Some(line.session.as_str()),
            MakerRecord::Start { session, .. } => Some(session.as_str()),
            MakerRecord::Failed { .. } | MakerRecord::Run { .. } => None,
        };
        if let (Some(session), Some(goal)) = (session, named_goal(record)) {
            named.entry(session).or_default().insert(goal);
        }
    }
    let only_ours: BTreeSet<&str> = named
        .iter()
        .filter(|(session, goals)| {
            goals.len() == 1 && goals.contains(&name) && current != Some(**session)
        })
        .map(|(session, _)| *session)
        .collect();
    let makers_out = rewrite(makers, |line| {
        of_repo(line, repo)
            && serde_json::from_str::<MakerRecord>(line).is_ok_and(|record| ours(&record))
    });
    let sessions_out = rewrite(sessions, |line| {
        of_repo(line, repo)
            && serde_json::from_str::<SessionLine>(line)
                .is_ok_and(|found| only_ours.contains(found.session.as_str()))
    });
    Trimmed {
        agents,
        makers: makers_out,
        sessions: sessions_out,
    }
}

// The local branches of the goal's shipped slices; one held by a worktree that stays cannot go.
pub(crate) fn branches_to_delete(
    goal: &GoalName,
    shipped: &[SliceName],
    local: &[String],
    held: &[String],
) -> Vec<String> {
    shipped
        .iter()
        .map(|slice| slice_branch(goal, slice))
        .filter(|branch| local.contains(branch) && !held.contains(branch))
        .collect()
}

// A drafts folder is named by a slice or a goal alone, so a name another goal's roadmap also holds
// is not this goal's to remove.
pub(crate) fn draft_names(
    goal: &GoalName,
    slices: &[SliceName],
    others: &BTreeSet<SliceName>,
) -> Vec<String> {
    let names = std::iter::once(goal.to_string()).chain(slices.iter().map(ToString::to_string));
    names
        .filter(|name| !others.iter().any(|other| other.to_string() == *name))
        .collect()
}

pub(crate) fn rewrite_line(goal: &GoalName, file: &str, rewrite: &Rewrite) -> String {
    if rewrite.kept.trim().is_empty() {
        format!("removed {file}: no line of another goal was in it")
    } else {
        format!(
            "removed {} line{} of goal {goal} from {file}",
            rewrite.removed,
            if rewrite.removed == 1 { "" } else { "s" }
        )
    }
}

// Where the coverage pull request stands: the step that has not been done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    Branch,
    Commit,
    Push,
    Pr,
}

pub(crate) fn coverage_branch(goal: &GoalName) -> String {
    format!("plain/{goal}-coverage")
}

pub(crate) fn coverage_title(goal: &GoalName, maps: usize) -> String {
    format!(
        "Coverage {goal}: the {maps} slice maps folded into .shipit/coverage/{goal}.toml (shipit complete {goal})"
    )
}

pub(crate) fn coverage_body(goal: &GoalName, maps: usize, issues: &[String]) -> String {
    let issues = if issues.is_empty() {
        "no GitHub issue was made".to_owned()
    } else {
        format!("GitHub issues made: {}", comma_list(issues))
    };
    format!(
        "shipit complete {goal} folded the {maps} slice maps of goal {goal} into .shipit/coverage/{goal}.toml and removed them; {issues}."
    )
}

// The commit of a fold, the same words when shipit runs it and when it prints it. Only the paths of
// the fold: what else the owner has staged stays out of the pull request. `:/` counts from the top of
// the working copy, whatever folder the command runs in.
pub(crate) fn fold_commit(goal: &GoalName, title: &str) -> [String; 6] {
    [
        "commit".to_owned(),
        "-m".to_owned(),
        title.to_owned(),
        "--".to_owned(),
        format!(":/.shipit/coverage/{goal}.toml"),
        format!(":/.shipit/coverage/{goal}/"),
    ]
}

fn fold_commands(
    goal: &GoalName,
    (maps, urls): (usize, &[String]),
    base: &str,
    from: Step,
) -> Vec<String> {
    let title = coverage_title(goal, maps);
    let body = coverage_body(goal, maps, urls);
    let words = fold_commit(goal, &title).map(|word| shell_word_if_needed(&word));
    let commit = format!("git {}", words.join(" "));
    commands_from(
        from,
        (&coverage_branch(goal), base),
        commit,
        (&title, &body),
    )
}

// For the files `shipit init` took over, of any number of goals.
pub(crate) fn coverage_commands(
    branch: &str,
    base: &str,
    from: Step,
    title: &str,
    body: &str,
) -> Vec<String> {
    let commit = format!("git commit -m {}", shell_word(title));
    commands_from(from, (branch, base), commit, (title, body))
}

// The commands that do what is left, each to run alone.
fn commands_from(
    from: Step,
    (branch, base): (&str, &str),
    commit: String,
    (title, body): (&str, &str),
) -> Vec<String> {
    let all = [
        (Step::Branch, format!("git switch -c {branch}")),
        (Step::Commit, commit),
        (Step::Push, format!("git push -u origin {branch}")),
        (
            Step::Pr,
            format!(
                "gh pr create --base {base} --head {branch} --title {} --body {}",
                shell_word(title),
                shell_word(body)
            ),
        ),
    ];
    let skip = match from {
        Step::Branch => 0,
        Step::Commit => 1,
        Step::Push => 2,
        Step::Pr => 3,
    };
    all.into_iter().skip(skip).map(|(_, line)| line).collect()
}

// How far the fold got when the pull request stopped.
fn coverage_state(goal: &GoalName, next: Step) -> String {
    let branch = coverage_branch(goal);
    match next {
        Step::Branch => "staged in this working copy".to_owned(),
        Step::Commit => format!("staged on the new branch {branch}, which this working copy is on"),
        Step::Push | Step::Pr => format!("committed on {branch}"),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use proptest::prelude::*;

    use super::*;
    use crate::pure::repo_path::RepoPath;
    use crate::pure::roadmap::{Element, Slice};
    use crate::pure::user_folder::tagged;

    fn goal() -> GoalName {
        GoalName::parse("demo").expect("a goal name")
    }

    fn slice(name: &str) -> SliceName {
        SliceName::parse(name).expect("a slice name")
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_printed_issue_is_its_title_then_its_body_indented(
            drafts in proptest::collection::vec(
                ("[a-z][a-z :/]{0,12}", proptest::collection::vec("[a-z][a-z .]{0,10}", 1..4)),
                0..4,
            ),
        ) {
            let issues: Vec<IssueDraft> = drafts
                .iter()
                .map(|(title, lines)| IssueDraft { title: title.clone(), body: lines.join("\n") })
                .collect();
            let mut wanted: Vec<String> = Vec::new();
            for (title, lines) in &drafts {
                wanted.push(format!("known issue: {title}"));
                wanted.extend(lines.iter().map(|line| format!("  {line}")));
            }
            prop_assert_eq!(printed_issues(&issues), wanted);
        }

        #[test]
        fn the_private_texts_print_the_issues_and_name_the_fold_in_the_git_folder(
            keep in any::<bool>(),
            titles in proptest::collection::vec("[a-z][a-z :]{0,10}", 0..3),
            printed in 0_usize..5,
            maps in 0_usize..4,
        ) {
            let titles: Vec<&str> = titles.iter().map(String::as_str).collect();
            let ending = Ending { keep, decisions: None };
            let (keeps, deletes) = if keep {
                ("metrics/demo.toml.", "goals/demo/.")
            } else {
                ("nothing ([metrics] keep = false).", "goals/demo/ and metrics/demo.toml.")
            };
            let listed = if titles.is_empty() { "none".to_owned() } else { titles.join("; ") };
            let noun = if maps == 1 { "1 coverage map".to_owned() } else { format!("{maps} coverage maps") };
            let folds = if maps == 0 {
                String::new()
            } else {
                format!(" Folds: {noun} into .git/shipit/coverage/demo.toml.")
            };
            prop_assert_eq!(
                private_dry_run_text(&goal(), &titles, (0, 0), maps, &ending),
                format!(
                    "goal demo is complete. Keeps: {keeps} Known issues to print ({}): {listed}. Deletes: {deletes} After printing the issues it also removes what the lines below that start with a dash name.{folds} Owner: confirm, then run it again with --confirm.",
                    titles.len()
                )
            );
            let line = if keep {
                format!("goal demo completed: metrics/demo.toml kept, {printed} known issues printed above, goals/demo/ deleted")
            } else {
                format!("goal demo completed: {printed} known issues printed above, goals/demo/ and metrics/demo.toml deleted")
            };
            let folded = if maps == 0 {
                String::new()
            } else {
                format!("; {noun} folded into .git/shipit/coverage/demo.toml")
            };
            prop_assert_eq!(private_done_text(&goal(), printed, keep, maps), format!("{line}{folded}"));
        }
    }

    fn roadmap(names: &[&str]) -> Roadmap {
        roadmap_split(names, &vec![false; names.len()], &[])
    }

    fn element(name: &str, meets: Vec<QualifiedDoneWhen>, split_into: Vec<SliceName>) -> Element {
        Element::Slice(Slice {
            name: slice(name),
            repo: None,
            after: Vec::new(),
            meets,
            owns: Vec::new(),
            test_drive: false,
            split_into,
        })
    }

    fn item() -> QualifiedDoneWhen {
        QualifiedDoneWhen::parse("demo:DW1").expect("a done-when id")
    }

    // A split slice meets demo:DW1 and has one part, `<name>-a`, after every element; the part
    // names the item where `carries` says so.
    fn roadmap_split(names: &[&str], split: &[bool], carries: &[bool]) -> Roadmap {
        let mut elements = Vec::new();
        let mut parts = Vec::new();
        for (at, (name, split)) in names.iter().zip(split).enumerate() {
            if *split {
                let part = format!("{name}-a");
                elements.push(element(name, vec![item()], vec![slice(&part)]));
                let meets = if carries.get(at) == Some(&true) {
                    vec![item()]
                } else {
                    Vec::new()
                };
                parts.push(element(&part, meets, Vec::new()));
            } else {
                elements.push(element(name, Vec::new(), Vec::new()));
            }
        }
        elements.extend(parts);
        Roadmap {
            goal: goal(),
            elements,
        }
    }

    fn shipped(name: &str) -> Logged {
        Logged {
            slice: slice(name),
            entry: Entry::ShippedProof {
                note: "evidence".to_owned(),
            },
        }
    }

    fn issue(name: &str, kind: &str, key: &str, finding: &str) -> Logged {
        Logged {
            slice: slice(name),
            entry: Entry::KnownIssue {
                kind: kind.to_owned(),
                key: key.to_owned(),
                finding: finding.to_owned(),
                reason: "later".to_owned(),
                by: "opus:high".to_owned(),
            },
        }
    }

    fn stored(id: &str, class: Class, text: &str) -> Stored {
        Stored {
            id: id.to_owned(),
            is_question: false,
            class,
            proof: None,
            text: text.to_owned(),
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_goal_is_complete_iff_every_slice_below_has_shipped_and_its_parts_name_every_item(
            done in proptest::collection::vec(any::<bool>(), 4),
            split in proptest::collection::vec(any::<bool>(), 4),
            carries in proptest::collection::vec(any::<bool>(), 4),
        ) {
            let names = ["alpha", "beta", "gamma", "delta"];
            let leaf = |at: usize, name: &str| {
                if split.get(at) == Some(&true) {
                    format!("{name}-a")
                } else {
                    name.to_owned()
                }
            };
            let entries: Vec<Logged> = names
                .iter()
                .enumerate()
                .filter(|(at, _)| done.get(*at) == Some(&true))
                .map(|(at, name)| shipped(&leaf(at, name)))
                .collect();
            let planned = plan(
                &goal(),
                &roadmap_split(&names, &split, &carries),
                &entries,
                &Findings::new(),
            );
            let mut open = Vec::new();
            let mut parts = Vec::new();
            for (at, name) in names.iter().enumerate() {
                let shipped = done.get(at) == Some(&true);
                if split.get(at) == Some(&true) {
                    if carries.get(at) != Some(&true) {
                        open.push(Open::Unnamed(slice(name), vec![item()]));
                    }
                    if !shipped {
                        parts.push(Open::NotShipped(slice(&leaf(at, name))));
                    }
                } else if !shipped {
                    open.push(Open::NotShipped(slice(name)));
                }
            }
            open.extend(parts);
            if open.is_empty() {
                prop_assert!(planned.is_ok());
            } else {
                prop_assert_eq!(planned, Err(open));
            }
        }

        #[test]
        fn one_issue_per_known_issue_entry_and_none_for_a_closed_finding(
            kinds in proptest::collection::vec(0..3_usize, 0..6),
        ) {
            let mut entries = vec![shipped("alpha")];
            for (index, kind) in kinds.iter().enumerate() {
                let finding = format!("F{}", index + 1);
                entries.push(match kind {
                    0 => issue("alpha", "second-opinion", "k", &finding),
                    1 => Logged {
                        slice: slice("alpha"),
                        entry: Entry::Answer {
                            kind: "second-opinion".to_owned(),
                            key: "k".to_owned(),
                            finding,
                            text: "yes".to_owned(),
                            by: "opus:high".to_owned(),
                        },
                    },
                    _ => Logged {
                        slice: slice("alpha"),
                        entry: Entry::Note { text: "a note".to_owned() },
                    },
                });
            }
            let planned = plan(&goal(), &roadmap(&["alpha"]), &entries, &Findings::new())
                .expect("complete");
            prop_assert_eq!(planned.issues.len(), kinds.iter().filter(|kind| **kind == 0).count());
        }

        #[test]
        fn a_nice_to_fix_finding_never_becomes_an_issue(
            texts in proptest::collection::vec("[a-z ]{1,10}", 1..5),
        ) {
            let findings: Vec<Stored> = texts
                .iter()
                .enumerate()
                .map(|(index, text)| stored(&format!("F{}", index + 1), Class::NiceToFix, text))
                .collect();
            let known = Findings::from([(("second-opinion".to_owned(), "k".to_owned()), findings)]);
            let planned = plan(&goal(), &roadmap(&["alpha"]), &[shipped("alpha")], &known)
                .expect("complete");
            prop_assert!(planned.issues.is_empty());
        }
    }

    #[test]
    fn the_completion_record_holds_the_issues_and_the_repository() {
        assert_eq!(
            metrics_toml(&[], Path::new("/r")),
            "[complete]\nissues = []\nrepo = \"/r\"\n"
        );
        assert_eq!(
            metrics_toml(
                &["https://x/1".to_owned(), "https://x/2".to_owned()],
                Path::new("/r")
            ),
            "[complete]\nissues = [\"https://x/1\", \"https://x/2\"]\nrepo = \"/r\"\n"
        );
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn the_issues_round_trip_through_the_completion_record(
            issues in proptest::collection::vec("[a-z/:.0-9\"\\\\ ]{1,12}", 0..3),
            repo in "(/[a-z\"\\\\é \u{1}-\u{1f}\u{7f}]{1,5}){1,3}",
        ) {
            let text = metrics_toml(&issues, Path::new(&repo));
            let table: Table = toml::from_str(&text).expect("TOML");
            prop_assert_eq!(recorded_issues(&table), Some(issues));
            prop_assert_eq!(recorded_repo(&text), Some(PathBuf::from(repo)));
        }
    }

    #[test]
    fn a_goal_that_is_not_complete_names_the_slices_then_each_unnamed_item() {
        let item = QualifiedDoneWhen::parse("demo:DW2").expect("a done-when id");
        let open = [
            Open::NotShipped(slice("gamma")),
            Open::Unnamed(slice("beta"), vec![item]),
            Open::NotShipped(slice("proof")),
        ];
        assert_eq!(
            not_complete_text(&goal(), &open),
            "goal demo is not complete: gamma, proof not shipped; no part of beta and no slice after it names demo:DW2"
        );
    }

    #[test]
    fn an_issue_names_the_finding_it_came_from() {
        let known = Findings::from([(
            ("second-opinion".to_owned(), "k".to_owned()),
            vec![stored("F1", Class::MustFix, "a problem")],
        )]);
        let planned = plan(
            &goal(),
            &roadmap(&["alpha"]),
            &[
                shipped("alpha"),
                issue("alpha", "second-opinion", "k", "F1"),
            ],
            &known,
        )
        .expect("complete");
        assert_eq!(planned.issues.len(), 1);
        assert_eq!(
            planned.issues[0].title,
            "demo/alpha: second-opinion F1: a problem"
        );
        assert!(planned.issues[0].body.contains("Finding F1: a problem"));
        assert!(
            planned.issues[0]
                .body
                .contains("Logged by opus:high. Reason: later")
        );
    }

    fn same(name: &str, (a, b): (usize, usize)) -> Logged {
        let note = SameNote {
            kind: "second-opinion".to_owned(),
            finding: format!("F{}", a + 1),
            key: "k".to_owned(),
            as_kind: "second-opinion".to_owned(),
            as_finding: format!("F{}", b + 1),
            as_key: "k".to_owned(),
            by: "opus:high".to_owned(),
        };
        Logged {
            slice: slice(name),
            entry: Entry::Decision(Decision::Same(note)),
        }
    }

    fn fixed(name: &str, key: &str, finding: &str) -> Logged {
        let note = FixedNote {
            kind: "second-opinion".to_owned(),
            finding: finding.to_owned(),
            key: key.to_owned(),
            by: "opus:high".to_owned(),
            text: "fixed in beta".to_owned(),
        };
        Logged {
            slice: slice(name),
            entry: Entry::Decision(Decision::Fixed(note)),
        }
    }

    // Known issues F1..Fn of one receipt (second-opinion, key k) of each slice named, in order, with
    // the texts given; the goal's slices are alpha and beta, both shipped.
    fn known_goal(issues: &[(&str, String)]) -> (Vec<Logged>, Findings) {
        let mut entries = vec![shipped("alpha"), shipped("beta")];
        let mut findings = Findings::new();
        for (index, (name, text)) in issues.iter().enumerate() {
            let id = format!("F{}", index + 1);
            entries.push(issue(name, "second-opinion", "k", &id));
            findings
                .entry(("second-opinion".to_owned(), "k".to_owned()))
                .or_default()
                .push(stored(&id, Class::MustFix, text));
        }
        (entries, findings)
    }

    // n distinct known issues of alpha, then a same note for each join (a, b), both taken modulo n.
    fn joined_goal(
        n: usize,
        joins: &[(usize, usize)],
    ) -> (Vec<Logged>, Findings, Vec<(usize, usize)>) {
        let joins: Vec<(usize, usize)> = joins.iter().map(|(a, b)| (a % n, b % n)).collect();
        let issues: Vec<(&str, String)> = (0..n)
            .map(|index| ("alpha", format!("problem number {index}")))
            .collect();
        let (mut entries, findings) = known_goal(&issues);
        entries.extend(joins.iter().map(|pair| same("alpha", *pair)));
        (entries, findings, joins)
    }

    fn drafts(entries: &[Logged], findings: &Findings) -> Plan {
        plan(&goal(), &roadmap(&["alpha", "beta"]), entries, findings).expect("complete")
    }

    const PHRASES: [&str; 3] = [
        "the path is not quoted",
        "a lock is never released",
        "the exit code is lost",
    ];

    fn variant(phrase: usize, how: usize) -> String {
        let text = PHRASES.get(phrase).copied().unwrap_or_default();
        match how {
            0 => text.to_owned(),
            1 => text.to_uppercase(),
            2 => text.replace(' ', "  "),
            _ => format!("  {}\n", text.to_uppercase()),
        }
    }

    // The groups a model of the joins makes: each group the indices of its members, first member
    // first, the groups in the order of their first member.
    fn model_groups(n: usize, joins: &[(usize, usize)]) -> Vec<Vec<usize>> {
        let mut label: Vec<usize> = (0..n).collect();
        for (a, b) in joins {
            let (from, to) = (label[*a], label[*b]);
            for found in &mut label {
                if *found == from {
                    *found = to;
                }
            }
        }
        let mut groups: Vec<Vec<usize>> = Vec::new();
        for (index, found) in label.iter().enumerate() {
            match groups.iter_mut().find(|group| label[group[0]] == *found) {
                Some(group) => group.push(index),
                None => groups.push(vec![index]),
            }
        }
        groups
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn the_same_text_in_one_slice_is_one_issue(
            picks in proptest::collection::vec((0..2_usize, 0..3_usize, 0..4_usize), 1..8),
            extra in (0..3_usize, 0..4_usize),
        ) {
            let slices = ["alpha", "beta"];
            let issues: Vec<(&str, String)> = picks
                .iter()
                .map(|(at, phrase, how)| (slices[*at], variant(*phrase, *how)))
                .collect();
            let (entries, findings) = known_goal(&issues);
            let distinct: BTreeSet<(usize, usize)> = picks.iter().map(|(at, phrase, _how)| (*at, *phrase)).collect();
            let planned = drafts(&entries, &findings);
            prop_assert_eq!(planned.issues.len(), distinct.len());
            prop_assert_eq!(planned.joined, u64::try_from(picks.len() - distinct.len()).expect("small"));
            prop_assert_eq!(planned.fixed, 0);

            let (at, how) = extra;
            let present = picks.iter().find(|(slice_at, _phrase, _how)| *slice_at == at % 2);
            if let Some((slice_at, phrase, _how)) = present {
                let mut more = issues.clone();
                more.push((slices[*slice_at], variant(*phrase, how)));
                let (entries, findings) = known_goal(&more);
                let again = drafts(&entries, &findings);
                let titles = |plan: &Plan| plan.issues.iter().map(|issue| issue.title.clone()).collect::<Vec<_>>();
                prop_assert_eq!(titles(&again), titles(&planned));
                prop_assert_eq!(again.joined, planned.joined + 1);
            }
        }

        #[test]
        fn a_joined_known_issue_goes_into_the_issue_it_names(
            n in 2..7_usize,
            joins in proptest::collection::vec((0..7_usize, 0..7_usize), 0..8),
        ) {
            let (entries, findings, joins) = joined_goal(n, &joins);
            let planned = drafts(&entries, &findings);
            let groups = model_groups(n, &joins);
            let titles: Vec<String> = groups
                .iter()
                .map(|group| format!("demo/alpha: second-opinion F{}: problem number {}", group[0] + 1, group[0]))
                .collect();
            prop_assert_eq!(planned.issues.iter().map(|issue| issue.title.clone()).collect::<Vec<_>>(), titles);
            prop_assert_eq!(planned.joined, u64::try_from(n - groups.len()).expect("small"));
            for (draft, group) in planned.issues.iter().zip(&groups) {
                let others: Vec<String> = group.iter().skip(1).map(|index| format!("second-opinion F{}", index + 1)).collect();
                if others.is_empty() {
                    prop_assert!(!draft.body.contains("Also logged as"));
                } else {
                    prop_assert!(draft.body.ends_with(&format!("Also logged as: {}\n", others.join(", "))), "{}", draft.body);
                }
            }
        }

        #[test]
        fn a_fixed_finding_makes_no_issue(
            n in 2..7_usize,
            joins in proptest::collection::vec((0..7_usize, 0..7_usize), 0..4),
            fixes in proptest::collection::vec((0..7_usize, 0..4_usize), 0..5),
        ) {
            let (mut entries, findings, joins) = joined_goal(n, &joins);
            let mut hits: Vec<usize> = Vec::new();
            for (member, how) in &fixes {
                let member = member % n;
                let finding = format!("F{}", member + 1);
                entries.push(match how {
                    0 => {
                        hits.push(member);
                        fixed("alpha", "k", &finding)
                    }
                    1 => fixed("beta", "k", &finding),
                    2 => fixed("alpha", "other", &finding),
                    _ => fixed("alpha", "k", "F99"),
                });
            }
            let planned = drafts(&entries, &findings);
            let groups = model_groups(n, &joins);
            let (gone, kept): (Vec<_>, Vec<_>) = groups.iter().partition(|group| group.iter().any(|member| hits.contains(member)));
            prop_assert_eq!(planned.issues.len(), kept.len());
            prop_assert_eq!(planned.fixed, u64::try_from(gone.iter().map(|group| group.len()).sum::<usize>()).expect("small"));
            prop_assert_eq!(planned.joined, u64::try_from(kept.iter().map(|group| group.len() - 1).sum::<usize>()).expect("small"));
        }
    }

    #[test]
    fn equal_texts_join_into_the_first_entrys_issue_and_the_class_is_the_highest() {
        let known = Findings::from([
            (
                ("informed-review".to_owned(), "k1".to_owned()),
                vec![stored("F4", Class::NiceToFix, "The path is not quoted")],
            ),
            (
                ("second-opinion".to_owned(), "k2".to_owned()),
                vec![stored("F1", Class::MustFix, "the path  is not quoted")],
            ),
        ]);
        let planned = plan(
            &goal(),
            &roadmap(&["alpha"]),
            &[
                shipped("alpha"),
                issue("alpha", "informed-review", "k1", "F4"),
                issue("alpha", "second-opinion", "k2", "F1"),
            ],
            &known,
        )
        .expect("complete");
        assert_eq!(planned.issues.len(), 1);
        assert_eq!(
            planned.issues[0].title,
            "demo/alpha: informed-review F4: The path is not quoted"
        );
        assert!(planned.issues[0].body.contains("(must fix)"));
        assert!(
            planned.issues[0]
                .body
                .ends_with("Also logged as: second-opinion F1\n")
        );
    }

    fn answer(name: &str, finding: &str, text: &str) -> Logged {
        Logged {
            slice: slice(name),
            entry: Entry::Answer {
                kind: "second-opinion".to_owned(),
                key: "k".to_owned(),
                finding: finding.to_owned(),
                text: text.to_owned(),
                by: "opus:high".to_owned(),
            },
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_goal_name_is_used_iff_it_is_not_started_and_has_a_remote_branch_its_kept_file_or_its_mark(
            started in any::<bool>(),
            branch in proptest::option::of("origin/slice/demo/[a-z]{1,4}"),
            kept in any::<bool>(),
            marked in any::<bool>(),
        ) {
            let traces = NameTraces { started, branch: branch.clone(), kept, marked };
            let left: Vec<String> = [
                branch,
                kept.then_some("metrics/demo.toml".to_owned()),
                marked.then_some("used/demo".to_owned()),
            ]
            .into_iter()
            .flatten()
            .collect();
            let wanted = if started { None } else { left.first().cloned() };
            prop_assert_eq!(used_by(&goal(), traces), wanted);
        }

        #[test]
        fn owner_decisions_are_the_answer_entries_in_logbook_order(
            picks in proptest::collection::vec(
                (0..3_usize, 0..2_usize, "[a-z0-9]{1,6}", "[a-z ]{0,10}"),
                0..8,
            ),
        ) {
            let slices = ["alpha", "beta"];
            let entries: Vec<Logged> = picks
                .iter()
                .map(|(kind, at, finding, text)| match kind {
                    0 => answer(slices[*at], finding, text),
                    1 => issue(slices[*at], "second-opinion", "k", finding),
                    _ => Logged {
                        slice: slice(slices[*at]),
                        entry: Entry::Note { text: text.clone() },
                    },
                })
                .collect();
            let wanted: Vec<String> = picks
                .iter()
                .filter(|(kind, ..)| *kind == 0)
                .map(|(_kind, at, finding, text)| {
                    format!("{} second-opinion {finding}: {text}", slices[*at])
                })
                .collect();
            prop_assert_eq!(owner_decisions(&entries), wanted);
        }

        #[test]
        fn a_known_issue_of_a_slice_with_none_keeps_the_made_issues(
            picks in proptest::collection::vec((0..2_usize, 0..3_usize), 1..8),
            joins in proptest::collection::vec((0..8_usize, 0..8_usize), 0..2),
            fixes in proptest::collection::vec(0..8_usize, 0..2),
            made_at in 0..9_usize,
            new_text in 0..3_usize,
        ) {
            let slices = ["alpha", "beta"];
            let issues: Vec<(&str, String)> = picks
                .iter()
                .map(|&(at, text)| (slices[at], PHRASES[text].to_owned()))
                .collect();
            let (mut before, mut findings) = known_goal(&issues);
            before.extend(joins.iter().map(|&(a, b)| same("alpha", (a % picks.len(), b % picks.len()))));
            before.extend(fixes.iter().map(|&at| {
                let at = at % picks.len();
                fixed(slices[picks[at].0], "k", &format!("F{}", at + 1))
            }));
            let new_id = format!("F{}", picks.len() + 1);
            findings
                .entry(("second-opinion".to_owned(), "k".to_owned()))
                .or_default()
                .push(stored(&new_id, Class::MustFix, PHRASES[new_text]));
            let mut after = before.clone();
            after.push(issue("gamma", "second-opinion", "k", &new_id));
            let made = made_at.min(issue_drafts(&goal(), &before, &findings).0.len());
            prop_assert!(keeps_made_issues(&goal(), (&before, &after), &findings, made));
        }

        #[test]
        fn a_fix_of_a_made_issue_does_not_keep_the_made_issues(
            n in 1..5_usize,
            fix_at in 0..5_usize,
            made_extra in 0..4_usize,
        ) {
            let fix_at = fix_at % n;
            let (before, findings, _) = joined_goal(n, &[]);
            let mut after = before.clone();
            after.push(fixed("alpha", "k", &format!("F{}", fix_at + 1)));
            let made = (fix_at + 1 + made_extra).min(n);
            prop_assert!(!keeps_made_issues(&goal(), (&before, &after), &findings, made));
        }

        #[test]
        fn an_owner_ruling_logged_as_agree_after_a_dispute_is_an_owner_decision(
            picks in proptest::collection::vec(
                (0..2_usize, 0..2_usize, 0..2_usize, 0..4_usize),
                0..8,
            ),
        ) {
            let slices = ["alpha", "beta"];
            let keys = ["k1", "k2"];
            let findings = ["F1", "F2"];
            let entries: Vec<Logged> = picks
                .iter()
                .map(|&(at, key, finding, act)| {
                    let (kind, finding, key, by) = (
                        "second-opinion".to_owned(),
                        findings[finding].to_owned(),
                        keys[key].to_owned(),
                        "opus:high".to_owned(),
                    );
                    let verdict = |decision| Logged {
                        slice: slice(slices[at]),
                        entry: Entry::Decision(decision),
                    };
                    match act {
                        0 => answer(slices[at], &finding, "t"),
                        1 => verdict(Decision::Dispute { kind, finding, key, by, reason: "no".to_owned() }),
                        2 => verdict(Decision::Agree { kind, finding, key, by }),
                        _ => Logged {
                            slice: slice(slices[at]),
                            entry: Entry::Note { text: "plain".to_owned() },
                        },
                    }
                })
                .collect();
            let wanted: Vec<String> = picks
                .iter()
                .enumerate()
                .filter_map(|(i, &(at, key, finding, act))| {
                    let disputed = picks
                        .iter()
                        .take(i)
                        .any(|&earlier| earlier == (at, key, finding, 1));
                    let name = slices[at];
                    let id = findings[finding];
                    match act {
                        0 => Some(format!("{name} second-opinion {id}: t")),
                        2 if disputed => Some(format!(
                            "{name} second-opinion {id}: the owner ruled for the reviewer (agree by opus:high)"
                        )),
                        _ => None,
                    }
                })
                .collect();
            prop_assert_eq!(owner_decisions(&entries), wanted);
        }

        #[test]
        fn the_dry_run_names_owner_decisions_iff_the_setup_names_a_file(
            keep in any::<bool>(),
            has_file in any::<bool>(),
            lines in proptest::collection::vec("[a-z]{1,6}", 0..3),
            titles in proptest::collection::vec("[a-z0-9]{1,6}", 0..3),
            joined in 0..3_u64,
            fixed in 0..3_u64,
        ) {
            let path = RepoPath::parse("docs/decisions.md").expect("a path");
            let ending = Ending {
                keep,
                decisions: has_file.then(|| (&path, lines.clone())),
            };
            let shown: Vec<&str> = titles.iter().map(String::as_str).collect();
            let text = dry_run_text(&goal(), &shown, (joined, fixed), 0, &ending);
            prop_assert_eq!(text.contains("Owner decisions ("), has_file);
            let counted = format!("GitHub issues to create ({}; {joined} joined, {fixed} fixed)", shown.len());
            prop_assert_eq!(text.contains(&counted), joined + fixed > 0);
            if !has_file {
                prop_assert!(!text.contains("decision"));
            }
            prop_assert_eq!(text.contains("Keeps: metrics/demo.toml."), keep);
            prop_assert_eq!(text.contains("and metrics/demo.toml."), !keep);
            prop_assert_eq!(
                text.contains("docs/decisions.md"),
                has_file && !lines.is_empty()
            );
            if keep && !has_file && joined + fixed == 0 {
                let listed = if shown.is_empty() { "none".to_owned() } else { shown.join("; ") };
                prop_assert_eq!(
                    text,
                    format!(
                        "goal demo is complete. Keeps: metrics/demo.toml. GitHub issues to create ({}): {listed}. Deletes: goals/demo/. {LEFTOVERS} Owner: confirm, then run it again with --confirm.",
                        shown.len()
                    )
                );
            }
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn the_dry_run_and_the_done_line_name_the_fold_only_when_there_are_maps(
            keep in any::<bool>(),
            has_file in any::<bool>(),
            lines in proptest::collection::vec("[a-z]{1,6}", 0..3),
            titles in proptest::collection::vec("[a-z0-9]{1,6}", 0..3),
            joined in 0..3_u64,
            fixed in 0..3_u64,
            n in 1..4_usize,
        ) {
            let path = RepoPath::parse("docs/decisions.md").expect("a path");
            let ending = Ending {
                keep,
                decisions: has_file.then(|| (&path, lines.clone())),
            };
            let shown: Vec<&str> = titles.iter().map(String::as_str).collect();
            let count = if n == 1 { "1 coverage map".to_owned() } else { format!("{n} coverage maps") };
            let none = dry_run_text(&goal(), &shown, (joined, fixed), 0, &ending);
            let some = dry_run_text(&goal(), &shown, (joined, fixed), n, &ending);
            let sentence = format!(" Folds: {count} into .shipit/coverage/demo.toml.");
            prop_assert_eq!(some.replacen(&sentence, "", 1), none);
            let (before, after) = some.split_once(&sentence).expect("the fold sentence");
            prop_assert!(before.contains("Deletes: ") && !before.contains("Owner"));
            prop_assert!(after.starts_with(" Owner"));
            let urls = ["https://x/1".to_owned()];
            let opened = PullRequest::Opened("https://x/pull/1".to_owned());
            prop_assert_eq!(
                done_text(&goal(), &urls, keep, n, ("main", None), Some(&opened)),
                format!(
                    "{}; {count} folded into .shipit/coverage/demo.toml and committed on plain/demo-coverage: pull request https://x/pull/1",
                    done_text(&goal(), &urls, keep, 0, ("main", None), None)
                )
            );
        }
    }

    #[test]
    fn an_owner_decision_shows_a_newline_escaped() {
        assert_eq!(
            owner_decisions(&[
                issue("alpha", "second-opinion", "k", "F1"),
                answer("alpha", "F2", "owner: keep\nthe name"),
            ]),
            ["alpha second-opinion F2: owner: keep\\nthe name"]
        );
    }

    #[test]
    fn the_done_line_names_the_deleted_metrics_file_only_without_keep() {
        let urls = ["https://x/1".to_owned()];
        assert_eq!(
            done_text(&goal(), &urls, true, 0, ("main", None), None),
            "goal demo completed: metrics/demo.toml kept, 1 issues created (https://x/1), goals/demo/ deleted"
        );
        assert_eq!(
            done_text(&goal(), &urls, false, 0, ("main", None), None),
            "goal demo completed: 1 issues created (https://x/1), goals/demo/ and metrics/demo.toml deleted"
        );
    }
    fn maker_lines(entries: &[(usize, usize)], goals: &[&str]) -> (String, Vec<String>) {
        use crate::pure::agent_ledger::{Admitted, record_line};
        let mut text = String::new();
        let mut agents = Vec::new();
        for (at, (which, session)) in entries.iter().enumerate() {
            let goal = goals.get(*which).copied().unwrap_or("demo");
            let (session, call, agent) =
                (format!("s{session}"), format!("c{at}"), format!("a{at}"));
            let admitted = MakerRecord::Admitted(Admitted {
                session: session.clone(),
                call: call.clone(),
                role: "maker".to_owned(),
                model: "sonnet".to_owned(),
                effort: None,
                label: "x".to_owned(),
                goal: Some(goal.to_owned()),
                slice: None,
                owner_model: false,
                time: "2026-11-21T10:00:00Z".to_owned(),
            });
            let start = MakerRecord::Start {
                session: session.clone(),
                call: call.clone(),
                branch: format!("slice/{goal}/one"),
            };
            let run = MakerRecord::Run {
                session,
                call,
                agent: agent.clone(),
            };
            for record in [admitted, start, run] {
                text.push_str(&record_line(&record));
            }
            if *which == 0 {
                agents.push(agent);
            }
        }
        (text, agents)
    }

    fn session_lines() -> String {
        (0..3_usize)
            .map(|session| {
                format!("{{\"session\":\"s{session}\",\"transcript\":\"/t\",\"branch\":null,\"time\":\"t\"}}\n")
            })
            .collect::<Vec<_>>()
            .concat()
    }

    fn tag_all(repo: &Path, text: &str) -> String {
        text.split_inclusive('\n')
            .map(|line| tagged(repo, line).expect("an object"))
            .collect::<Vec<_>>()
            .concat()
    }

    // The lines of both texts, taken in turn.
    fn interleaved(one: &str, two: &str) -> String {
        let mut two = two.split_inclusive('\n');
        let mut all = String::new();
        for line in one.split_inclusive('\n') {
            all.push_str(line);
            all.extend(two.next());
        }
        all.extend(two);
        all
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn the_maker_record_loses_only_the_lines_of_the_goal_and_a_session_only_when_no_other_goal_is_in_it(
            entries in proptest::collection::vec((0..3_usize, 0..3_usize), 0..8),
            running in proptest::option::of(0..3_usize),
        ) {
            let current = running.map(|session| format!("s{session}"));
            let goals = ["demo", "other", "third"];
            let (text, agents) = maker_lines(&entries, &goals);
            let foreign = format!("not a record\n{}", r#"{"event":"unknown"}"#);
            let repo = Path::new("/a/.git");
            let log = format!("{foreign}\n{}", tag_all(repo, &text));
            let trimmed = trim_records(&log, &tag_all(repo, &session_lines()), &goal(), repo, current.as_deref());
            let (others, _) = maker_lines(
                &entries.iter().enumerate().filter(|(_, (which, _))| *which != 0).map(|(_, e)| *e).collect::<Vec<_>>(),
                &goals,
            );
            prop_assert_eq!(trimmed.agents, agents.into_iter().collect::<BTreeSet<_>>());
            prop_assert_eq!(trimmed.makers.removed, 3 * entries.iter().filter(|(which, _)| *which == 0).count());
            prop_assert!(trimmed.makers.kept.starts_with(&foreign));
            prop_assert_eq!(trimmed.makers.kept.lines().count(), 2 + others.lines().count());
            let alone: Vec<usize> = (0..3)
                .filter(|session| {
                    entries.iter().any(|(_, on)| on == session)
                        && entries.iter().filter(|(_, on)| on == session).all(|(which, _)| *which == 0)
                        && running != Some(*session)
                })
                .collect();
            prop_assert_eq!(trimmed.sessions.removed, alone.len());
            for session in alone {
                let needle = format!("\"s{session}\"");
                prop_assert!(!trimmed.sessions.kept.contains(&needle));
            }
        }

        #[test]
        fn completion_never_touches_a_line_of_another_repository(
            own in proptest::collection::vec((0..3_usize, 0..3_usize), 0..8),
            other in proptest::collection::vec((0..3_usize, 0..3_usize), 0..8),
        ) {
            let goals = ["demo", "other", "third"];
            let (a, b) = (Path::new("/a/.git"), Path::new("/b/.git"));
            let makers = tag_all(a, &maker_lines(&own, &goals).0);
            let sessions = tag_all(a, &session_lines());
            let their_makers = tag_all(b, &maker_lines(&other, &goals).0);
            let their_sessions = tag_all(b, &session_lines());
            let trimmed = trim_records(
                &interleaved(&their_makers, &makers),
                &interleaved(&their_sessions, &sessions),
                &goal(),
                a,
                None,
            );
            let alone = trim_records(&makers, &sessions, &goal(), a, None);
            prop_assert_eq!(trimmed.agents, alone.agents);
            for (both, ours, theirs) in [
                (trimmed.makers, alone.makers, their_makers),
                (trimmed.sessions, alone.sessions, their_sessions),
            ] {
                let (kept_theirs, kept_ours): (Vec<&str>, Vec<&str>) = both
                    .kept
                    .split_inclusive('\n')
                    .partition(|line| line.contains("/b/.git"));
                prop_assert_eq!(kept_theirs.concat(), theirs);
                prop_assert_eq!(kept_ours.concat(), ours.kept);
                prop_assert_eq!(both.removed, ours.removed);
            }
        }

        #[test]
        fn only_the_local_branches_of_the_shipped_slices_that_no_worktree_holds_are_deleted(
            names in proptest::collection::btree_set("[a-z]{1,4}", 0..5),
            local_mask in proptest::collection::vec(any::<bool>(), 5),
            held_mask in proptest::collection::vec(any::<bool>(), 5),
        ) {
            let slices: Vec<SliceName> = names.iter().filter_map(|name| SliceName::parse(name)).collect();
            let branch = |at: usize| slices.get(at).map(|name| format!("slice/demo/{name}"));
            let local: Vec<String> = local_mask.iter().enumerate()
                .filter(|(_, on)| **on).filter_map(|(at, _)| branch(at)).collect();
            let held: Vec<String> = held_mask.iter().enumerate()
                .filter(|(_, on)| **on).filter_map(|(at, _)| branch(at)).collect();
            let mut stray = local.clone();
            stray.push("slice/other/one".to_owned());
            stray.push("plain/demo-coverage".to_owned());
            let found = branches_to_delete(&goal(), &slices, &stray, &held);
            for one in &found {
                prop_assert!(local.contains(one) && !held.contains(one));
            }
            prop_assert_eq!(found.len(), local.iter().filter(|one| !held.contains(one)).count());
        }

        #[test]
        fn a_drafts_name_that_another_goal_holds_is_never_taken(
            mine in proptest::collection::btree_set("[a-z]{1,3}", 0..5),
            theirs in proptest::collection::btree_set("[a-z]{1,3}", 0..5),
        ) {
            let slices: Vec<SliceName> = mine.iter().filter_map(|name| SliceName::parse(name)).collect();
            let others: BTreeSet<SliceName> = theirs.iter().filter_map(|name| SliceName::parse(name)).collect();
            let names = draft_names(&goal(), &slices, &others);
            for name in &names {
                prop_assert!(!theirs.contains(name));
            }
            prop_assert_eq!(
                names.len(),
                slices.iter().filter(|name| !others.contains(*name)).count()
                    + usize::from(!theirs.contains("demo"))
            );
        }

        #[test]
        fn each_step_left_undone_is_a_suffix_of_the_commands_from_the_start(
            title in "[ -~]{0,20}",
            body in "[ -~]{0,20}",
        ) {
            let branch = coverage_branch(&goal());
            let all = coverage_commands(&branch, "main", Step::Branch, &title, &body);
            prop_assert_eq!(all.len(), 4);
            for (step, left) in [(Step::Commit, 3), (Step::Push, 2), (Step::Pr, 1)] {
                let rest = coverage_commands(&branch, "main", step, &title, &body);
                prop_assert_eq!(rest.as_slice(), &all[4 - left..]);
            }
        }
    }

    #[test]
    fn a_quote_in_the_title_cannot_end_its_shell_word() {
        let commands =
            coverage_commands(&coverage_branch(&goal()), "main", Step::Commit, "it's", "b");
        assert_eq!(commands[0], "git commit -m 'it'\\''s'");
    }
}
