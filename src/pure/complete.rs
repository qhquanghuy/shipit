use std::collections::BTreeMap;
use std::fmt::Write as _;

use toml::Table;

use crate::pure::finding::{Class, Proof};
use crate::pure::goal::{GoalName, QualifiedDoneWhen};
use crate::pure::goal_pick::element_name;
use crate::pure::logbook::{
    Entry, FixedNote, Logged, SameNote, fixed_notes, is_shipped_by, joined, same_notes,
};
use crate::pure::metric::{MetricName, MetricRecord, MetricValue, Models, SliceMetrics};
use crate::pure::repo_path::RepoPath;
use crate::pure::review::{Stored, TraceVerdict, Verdict};
use crate::pure::roadmap::{Roadmap, SliceName, splits, unnamed_items};
use crate::pure::run_record::{RunLine, count_to_f64, newest, slice_sums};
use crate::pure::state::{Open, open_in_goal, rounds_used};
use crate::pure::text::{comma_list, plain};

const TITLE_CHARS: usize = 70;

#[derive(Debug, PartialEq)]
pub(crate) struct IssueDraft {
    pub(crate) title: String,
    pub(crate) body: String,
}

#[derive(Debug, PartialEq)]
pub(crate) struct Plan {
    pub(crate) kept: Kept,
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
fn issue_drafts(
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
            | Entry::Raise { .. } => None,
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

// The newest record of each metric of each slice of the goal: numbers, one per slice and name.
fn kept_numbers(goal: &GoalName, records: &[MetricRecord]) -> SliceMetrics {
    let mut newest: BTreeMap<(&SliceName, &MetricName), &MetricRecord> = BTreeMap::new();
    for record in records.iter().filter(|record| record.goal == *goal) {
        let slot = (&record.slice, &record.name);
        if newest
            .get(&slot)
            .is_none_or(|older| older.time <= record.time)
        {
            newest.insert(slot, record);
        }
    }
    let mut kept = SliceMetrics::new();
    for ((slice, name), record) in newest {
        kept.entry(slice.clone())
            .or_default()
            .insert(name.clone(), record.value);
    }
    kept
}

const REVIEW_KINDS: [&str; 3] = ["informed-review", "second-opinion", "test-drive"];

// The distinct review receipts of these entries, each with the findings its entry counts (the
// largest, when it was logged twice).
fn review_receipts(entries: &[Logged]) -> BTreeMap<(&str, &str), u64> {
    let mut found: BTreeMap<(&str, &str), u64> = BTreeMap::new();
    for logged in entries {
        match &logged.entry {
            Entry::Receipt {
                kind,
                key,
                findings,
                ..
            } if REVIEW_KINDS.contains(&kind.as_str()) => {
                let count = found.entry((kind.as_str(), key.as_str())).or_default();
                *count = (*count).max(*findings);
            }
            Entry::Receipt { .. }
            | Entry::Note { .. }
            | Entry::KnownIssue { .. }
            | Entry::Answer { .. }
            | Entry::ShippedMerge { .. }
            | Entry::ShippedProof { .. }
            | Entry::Started { .. }
            | Entry::Raise { .. } => {}
        }
    }
    found
}

// One line for each review receipt the entries name that could not be read.
pub(crate) fn lost_receipts(entries: &[Logged], findings: &Findings) -> Vec<String> {
    review_receipts(entries)
        .into_iter()
        .filter(|((kind, key), _count)| !findings.contains_key(&((*kind).to_owned(), (*key).to_owned())))
        .map(|((kind, key), count)| {
            format!(
                "receipt {kind} {key} cannot be read; its {count} findings count as findings-unlevelled"
            )
        })
        .collect()
}

// The fix rounds a slice used and its findings by proof level, from its logbook and the findings
// of the receipts the logbook names: each distinct receipt counts once, however often it was
// logged. A slice with no review receipt has none.
pub(crate) fn review_numbers(entries: &[Logged], findings: &Findings) -> SliceMetrics {
    let mut by_slice: BTreeMap<&SliceName, Vec<Logged>> = BTreeMap::new();
    for logged in entries {
        by_slice
            .entry(&logged.slice)
            .or_default()
            .push(logged.clone());
    }
    let mut kept = SliceMetrics::new();
    for (slice, own) in by_slice {
        let receipts = review_receipts(&own);
        if receipts.is_empty() {
            continue;
        }
        let [mut shown, mut traced, mut opinion, mut unlevelled] = [0_u64; 4];
        for ((kind, key), logged_count) in receipts {
            let Some(stored) = findings.get(&(kind.to_owned(), key.to_owned())) else {
                // A receipt that cannot be read: its entry's count, with no level.
                unlevelled += logged_count;
                continue;
            };
            for finding in stored {
                let count = match finding.proof {
                    Some(Proof::Shown) => &mut shown,
                    Some(Proof::Traced) => &mut traced,
                    Some(Proof::Opinion) => &mut opinion,
                    None => &mut unlevelled,
                };
                *count += 1;
            }
        }
        kept.insert(
            slice.clone(),
            [
                ("fix-rounds", rounds_used(&own)),
                ("findings-shown", shown),
                ("findings-traced", traced),
                ("findings-opinion", opinion),
                ("findings-unlevelled", unlevelled),
            ]
            .into_iter()
            .filter_map(|(name, n)| {
                MetricName::parse(name).zip(MetricValue::from_number(count_to_f64(n)))
            })
            .collect(),
        );
    }
    kept
}

// What `shipit complete` keeps of a goal: the numbers of each slice, and the models of each role.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Kept {
    pub(crate) numbers: SliceMetrics,
    pub(crate) models: Models,
}

// The newest metric record of each name of each slice, then the numbers computed from the run
// records and the reviews on top: a computed number wins over a record of the same name.
pub(crate) fn kept(
    goal: &GoalName,
    records: &[MetricRecord],
    runs: &[RunLine],
    entries: &[Logged],
    findings: &Findings,
) -> Kept {
    let mut numbers = kept_numbers(goal, records);
    let sums = slice_sums(&newest(runs));
    for (slice, run_numbers) in &sums.slices {
        numbers
            .entry(slice.clone())
            .or_default()
            .extend(run_numbers.metrics());
    }
    for (slice, review) in review_numbers(entries, findings) {
        numbers.entry(slice).or_default().extend(review);
    }
    let models = sums
        .models
        .iter()
        .map(|(slice, roles)| {
            let joined = roles.iter().map(|(role, ids)| {
                let ids: Vec<String> = ids.iter().map(ToString::to_string).collect();
                (role.clone(), ids.join(", "))
            });
            (slice.clone(), joined.collect())
        })
        .collect();
    Kept { numbers, models }
}

// The rule of `shipit status` (`open_in_goal`), so the two never disagree on a goal.
pub(crate) fn plan(
    goal: &GoalName,
    roadmap: &Roadmap,
    entries: &[Logged],
    findings: &Findings,
    records: &[MetricRecord],
    runs: &[RunLine],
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
        kept: kept(goal, records, runs, entries, findings),
        issues,
        joined,
        fixed,
    })
}

// A role is a bare key when it can be one.
fn role_key(role: &str) -> String {
    let bare = !role.is_empty()
        && role
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if bare {
        role.to_owned()
    } else {
        format!("{role:?}")
    }
}

// The numbers, one table per slice, then the model ids of each role on each slice; the
// `[complete]` table keeps the issues made on the way out. The issues and the models are the only
// text in the file.
pub(crate) fn metrics_toml(kept: &Kept, issues: &[String]) -> String {
    let mut text = String::new();
    for (slice, numbers) in &kept.numbers {
        writeln!(text, "[slices.{slice}]").ok();
        for (name, value) in numbers {
            writeln!(text, "{name} = {value}").ok();
        }
        text.push('\n');
    }
    for (slice, roles) in kept
        .models
        .iter()
        .filter(|(_slice, roles)| !roles.is_empty())
    {
        writeln!(text, "[models.{slice}]").ok();
        for (role, ids) in roles {
            let quoted = format!("{ids:?}");
            writeln!(text, "{} = {quoted}", role_key(role)).ok();
        }
        text.push('\n');
    }
    let urls: Vec<String> = issues.iter().map(|url| format!("{url:?}")).collect();
    writeln!(text, "[complete]\nissues = [{}]", urls.join(", ")).ok();
    text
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
            Entry::Note { text } => {
                if let Some(verdict) = TraceVerdict::parse(text) {
                    let id = (
                        &logged.slice,
                        verdict.kind.name().to_owned(),
                        verdict.key.clone(),
                        verdict.finding.clone(),
                    );
                    match &verdict.verdict {
                        Verdict::Dispute { .. } => disputed.push(id),
                        Verdict::Agree if disputed.contains(&id) => lines.push(plain(&format!(
                            "{} {} {}: the owner ruled for the reviewer (agree by {})",
                            logged.slice,
                            verdict.kind.name(),
                            verdict.finding,
                            verdict.by
                        ))),
                        Verdict::Agree => {}
                    }
                }
            }
            Entry::Receipt { .. }
            | Entry::KnownIssue { .. }
            | Entry::ShippedMerge { .. }
            | Entry::ShippedProof { .. }
            | Entry::Started { .. }
            | Entry::Raise { .. } => {}
        }
    }
    lines
}

// What the setup adds to the end of a goal: whether the metrics file stays, and the project's
// decisions file with the owner decisions to check against it.
pub(crate) struct Ending<'a> {
    pub(crate) keep: bool,
    pub(crate) decisions: Option<(&'a RepoPath, Vec<String>)>,
}

fn maps_noun(count: usize) -> String {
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
    kept_slices: usize,
    titles: &[&str],
    (joined, fixed): (u64, u64),
    maps_folded: usize,
    ending: &Ending<'_>,
) -> String {
    let issue_count = if joined + fixed == 0 {
        titles.len().to_string()
    } else {
        format!("{}; {joined} joined, {fixed} fixed", titles.len())
    };
    let issues = if titles.is_empty() {
        "none".to_owned()
    } else {
        titles.join("; ")
    };
    let (keeps, deletes) = if ending.keep {
        (
            format!("metrics of {kept_slices} slices (metrics/{goal}.toml)."),
            format!("goals/{goal}/."),
        )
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
            " Folds: {} into .shipit/coverage/{goal}.toml.",
            maps_noun(maps_folded)
        )
    };
    let plain_owner = "Owner: confirm, then run it again with --confirm.".to_owned();
    let (decisions, owner) = match &ending.decisions {
        None => (String::new(), plain_owner),
        Some((_path, lines)) if lines.is_empty() => {
            (" Owner decisions (0): none.".to_owned(), plain_owner)
        }
        Some((path, lines)) => (
            format!(" Owner decisions ({}): {}.", lines.len(), lines.join("; ")),
            format!(
                "Owner: check that each owner decision is in {}, then confirm, then run it again with --confirm.",
                path.as_str()
            ),
        ),
    };
    format!(
        "goal {goal} is complete. Keeps: {keeps} GitHub issues to create ({issue_count}): {issues}. Deletes: {deletes}{folds}{decisions} {owner}"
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

pub(crate) fn done_text(
    goal: &GoalName,
    urls: &[String],
    keep: bool,
    maps_folded: usize,
) -> String {
    let made = format!("{} issues created ({})", urls.len(), comma_list(urls));
    let line = if keep {
        format!("goal {goal} completed: metrics kept, {made}, goals/{goal}/ deleted")
    } else {
        format!("goal {goal} completed: {made}, goals/{goal}/ and metrics/{goal}.toml deleted")
    };
    if maps_folded == 0 {
        line
    } else {
        format!(
            "{line}; {} folded into .shipit/coverage/{goal}.toml and staged in this working copy: the lead commits them on plain/{goal}-coverage and opens a plain pull request",
            maps_noun(maps_folded)
        )
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use proptest::prelude::*;

    use super::*;
    use crate::pure::logbook::{FixedNote, SameNote};
    use crate::pure::metric::MetricValue;
    use crate::pure::repo_path::RepoPath;
    use crate::pure::review::{ReceiptKind, TraceVerdict, Verdict};
    use crate::pure::roadmap::{Element, Slice};

    fn goal() -> GoalName {
        GoalName::parse("demo").expect("a goal name")
    }

    fn slice(name: &str) -> SliceName {
        SliceName::parse(name).expect("a slice name")
    }

    fn roadmap(names: &[&str]) -> Roadmap {
        roadmap_split(names, &vec![false; names.len()], &[])
    }

    fn element(name: &str, meets: Vec<QualifiedDoneWhen>, split_into: Vec<SliceName>) -> Element {
        Element::Slice(Slice {
            name: slice(name),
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

    fn record(slice_name: &str, name: &str, value: u32, time: &str) -> MetricRecord {
        MetricRecord {
            key: "k".to_owned(),
            goal: goal(),
            slice: slice(slice_name),
            name: MetricName::parse(name).expect("a name"),
            value: MetricValue::parse(&value.to_string()).expect("a number"),
            time: time.to_owned(),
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
                &[],
                &[],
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
            let planned = plan(&goal(), &roadmap(&["alpha"]), &entries, &Findings::new(), &[], &[])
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
            let planned = plan(&goal(), &roadmap(&["alpha"]), &[shipped("alpha")], &known, &[], &[])
                .expect("complete");
            prop_assert!(planned.issues.is_empty());
        }

        #[test]
        fn the_plan_keeps_only_numbers_and_one_value_per_slice_and_metric(
            values in proptest::collection::vec((0..3_usize, 0..2_usize, 0..100_u32, 0..9_u32), 0..12),
        ) {
            let slices = ["alpha", "beta", "gamma"];
            let names = ["clone-ratio", "cognitive-complexity"];
            let records: Vec<MetricRecord> = values
                .iter()
                .map(|(s, n, value, hour)| record(
                    slices.get(*s).copied().expect("a slice"),
                    names.get(*n).copied().expect("a name"),
                    *value,
                    &format!("2026-11-21T0{hour}:00:00Z"),
                ))
                .collect();
            let planned = plan(&goal(), &roadmap(&["alpha"]), &[shipped("alpha")], &Findings::new(), &records, &[])
                .expect("complete");
            for (slice_name, numbers) in &planned.kept.numbers {
                for (name, value) in numbers {
                    let recorded = records
                        .iter()
                        .any(|r| r.slice == *slice_name && r.name == *name && r.value == *value);
                    prop_assert!(recorded);
                }
            }
            let text = metrics_toml(&planned.kept, &[]);
            let table: Table = toml::from_str(&text).expect("TOML");
            prop_assert_eq!(recorded_issues(&table), Some(Vec::new()));
            let back = crate::pure::metric::parse_kept(goal(), &table).expect("kept");
            prop_assert_eq!(back.slices, planned.kept.numbers);
        }
    }

    fn receipt(slice_name: &str, kind: &str, key: &str, tree: &str, result: &str) -> Logged {
        Logged {
            slice: slice(slice_name),
            entry: Entry::Receipt {
                kind: kind.to_owned(),
                key: key.to_owned(),
                tree: Some(tree.to_owned()),
                commit: None,
                result: result.to_owned(),
                findings: 0,
                author: "sonnet:high".to_owned(),
                by: "opus:high".to_owned(),
                rank: "fresh".to_owned(),
            },
        }
    }

    fn leveled(id: &str, proof: Option<Proof>) -> Stored {
        Stored {
            proof,
            ..stored(id, Class::MustFix, "text")
        }
    }

    fn count(kept: &SliceMetrics, slice_name: &str, name: &str) -> Option<String> {
        kept.get(&slice(slice_name))?
            .get(&MetricName::parse(name)?)
            .map(ToString::to_string)
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn review_numbers_count_each_receipt_once_by_proof_level(
            logged in proptest::collection::vec(
                (0_usize..2, 0_usize..4, 0_usize..3, 0_usize..3, any::<bool>()),
                0..10,
            ),
            levels in proptest::collection::vec(
                (0_usize..4, 0_usize..3, proptest::collection::vec(0_usize..4, 0..4)),
                0..8,
            ),
        ) {
            let slices = ["alpha", "beta"];
            let kinds = ["informed-review", "second-opinion", "test-drive", "plan-review"];
            let proofs = [Some(Proof::Shown), Some(Proof::Traced), Some(Proof::Opinion), None];
            let entries: Vec<Logged> = logged
                .iter()
                .map(|(s, kind, key, tree, approved)| {
                    let mut logged = receipt(
                        slices[*s],
                        kinds[*kind],
                        &format!("k{key}"),
                        &format!("t{tree}"),
                        if *approved { "approve" } else { "rework" },
                    );
                    // The entry's own count, which stands for a receipt that cannot be read.
                    if let Entry::Receipt { findings, .. } = &mut logged.entry {
                        *findings = u64::try_from(*key).expect("a small key") + 2;
                    }
                    logged
                })
                .collect();
            let mut findings = Findings::new();
            for (kind, key, found) in &levels {
                findings.insert(
                    (kinds[*kind].to_owned(), format!("k{key}")),
                    found
                        .iter()
                        .enumerate()
                        .map(|(at, proof)| leveled(&format!("F{at}"), proofs[*proof]))
                        .collect(),
                );
            }
            let got = review_numbers(&entries, &findings);
            for (at, name) in slices.iter().enumerate() {
                let own: Vec<_> = logged.iter().filter(|(s, ..)| *s == at).collect();
                let reviews: BTreeSet<(usize, usize)> = own
                    .iter()
                    .filter(|(_s, kind, ..)| *kind < 3)
                    .map(|(_s, kind, key, ..)| (*kind, *key))
                    .collect();
                if reviews.is_empty() {
                    prop_assert!(!got.contains_key(&slice(name)));
                    continue;
                }
                for (level, label) in [
                    (Some(Proof::Shown), "findings-shown"),
                    (Some(Proof::Traced), "findings-traced"),
                    (Some(Proof::Opinion), "findings-opinion"),
                    (None, "findings-unlevelled"),
                ] {
                    let read: usize = reviews
                        .iter()
                        .filter_map(|(kind, key)| levels.iter().rev().find(|(k, n, _f)| k == kind && n == key))
                        .map(|(_k, _n, found)| found.iter().filter(|proof| proofs[**proof] == level).count())
                        .sum();
                    // A receipt that cannot be read counts its entry's findings as unlevelled.
                    let lost: usize = reviews
                        .iter()
                        .filter(|(kind, key)| !levels.iter().any(|(k, n, _f)| k == kind && n == key))
                        .map(|(_kind, key)| key + 2)
                        .sum();
                    let wanted = read + if level.is_none() { lost } else { 0 };
                    prop_assert_eq!(count(&got, name, label), Some(wanted.to_string()), "{}", label);
                }
                let trees: BTreeSet<usize> = own
                    .iter()
                    .filter(|(_s, kind, _key, _tree, approved)| *kind < 3 && !*approved)
                    .map(|(_s, _kind, _key, tree, _approved)| *tree)
                    .collect();
                prop_assert_eq!(count(&got, name, "fix-rounds"), Some(trees.len().to_string()));
            }
        }
    }

    #[test]
    fn a_receipt_logged_twice_counts_once_and_a_plan_review_counts_nothing() {
        let entries = [
            receipt("alpha", "informed-review", "K1", "T1", "rework"),
            receipt("alpha", "informed-review", "K1", "T1", "rework"),
            receipt("alpha", "plan-review", "P1", "T0", "rework"),
        ];
        let findings = Findings::from([
            (
                ("informed-review".to_owned(), "K1".to_owned()),
                vec![leveled("F1", Some(Proof::Shown)), leveled("F2", None)],
            ),
            (
                ("plan-review".to_owned(), "P1".to_owned()),
                vec![leveled("F1", Some(Proof::Traced))],
            ),
        ]);
        let got = review_numbers(&entries, &findings);
        let numbers: Vec<(&str, Option<String>)> = [
            "fix-rounds",
            "findings-shown",
            "findings-traced",
            "findings-opinion",
            "findings-unlevelled",
        ]
        .iter()
        .map(|name| (*name, count(&got, "alpha", name)))
        .collect();
        assert_eq!(
            numbers,
            [
                ("fix-rounds", Some("1".to_owned())),
                ("findings-shown", Some("1".to_owned())),
                ("findings-traced", Some("0".to_owned())),
                ("findings-opinion", Some("0".to_owned())),
                ("findings-unlevelled", Some("1".to_owned())),
            ]
        );
        assert_eq!(
            review_numbers(&entries[2..], &findings),
            SliceMetrics::new()
        );
    }

    #[test]
    fn computed_numbers_win_over_a_record_of_the_same_name() {
        let run = crate::pure::run_record::read_run(
            r#"{"kind":"run","version":2,"session":"s1","agent":"a1","role":"maker","label":null,"goal":"demo","slice":"alpha","models":{"claude-sonnet-5-5":{"input":1010,"output":3000,"cache_write_5m":10000,"cache_write_1h":0,"cache_read":20000,"searches":0}},"turns":2,"minutes":1,"unread":0,"take":null,"shares":{},"time":"2026-11-29T10:02:00Z","tool":"shipit 0.1.0"}"#,
        )
        .expect("a run line");
        let records = [
            record(
                "alpha",
                "run-claude-sonnet-5-5-input",
                7,
                "2026-11-21T10:00:00Z",
            ),
            record("alpha", "clone-ratio", 3, "2026-11-21T10:00:00Z"),
        ];
        let got = kept(&goal(), &records, &[run], &[], &Findings::new());
        assert_eq!(
            count(&got.numbers, "alpha", "run-claude-sonnet-5-5-input").as_deref(),
            Some("1010")
        );
        assert_eq!(
            count(&got.numbers, "alpha", "clone-ratio").as_deref(),
            Some("3")
        );
        assert_eq!(
            got.models
                .get(&slice("alpha"))
                .and_then(|roles| roles.get("maker"))
                .map(String::as_str),
            Some("claude-sonnet-5-5")
        );
    }

    #[test]
    fn the_metrics_toml_for_a_known_goal() {
        let records = [
            record("alpha", "clone-ratio", 3, "2026-11-21T10:00:00Z"),
            record("alpha", "clone-ratio", 4, "2026-11-21T11:00:00Z"),
            record("beta", "cognitive-complexity", 31, "2026-11-21T10:00:00Z"),
        ];
        let planned = plan(
            &goal(),
            &roadmap(&["alpha", "beta"]),
            &[shipped("alpha"), shipped("beta")],
            &Findings::new(),
            &records,
            &[],
        )
        .expect("complete");
        assert_eq!(
            metrics_toml(
                &planned.kept,
                &["https://x/1".to_owned(), "https://x/2".to_owned()]
            ),
            "[slices.alpha]\nclone-ratio = 4\n\n[slices.beta]\ncognitive-complexity = 31\n\n[complete]\nissues = [\"https://x/1\", \"https://x/2\"]\n"
        );
    }

    #[test]
    fn a_slice_named_complete_keeps_its_metrics_beside_the_issues() {
        let records = [record("complete", "clone-ratio", 3, "2026-11-21T10:00:00Z")];
        let planned = plan(
            &goal(),
            &roadmap(&["complete"]),
            &[shipped("complete")],
            &Findings::new(),
            &records,
            &[],
        )
        .expect("complete");
        let text = metrics_toml(&planned.kept, &["https://x/1".to_owned()]);
        let table: Table = toml::from_str(&text).expect("valid TOML, no table twice");
        assert_eq!(
            recorded_issues(&table),
            Some(vec!["https://x/1".to_owned()])
        );
        let back = crate::pure::metric::parse_kept(goal(), &table).expect("kept");
        assert_eq!(back.slices, planned.kept.numbers);
        assert_eq!(back.slices.len(), 1);
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn the_models_per_role_round_trip_through_the_metrics_file(
            numbers in proptest::collection::vec((0_usize..3, 0_usize..3, 0_u32..1000), 0..8),
            models in proptest::collection::vec((0_usize..3, 0_usize..4, 0_usize..3), 0..8),
            issues in proptest::collection::vec("[a-z/:.0-9]{1,12}", 0..3),
        ) {
            let slices = ["alpha", "complete", "models"];
            let names = ["clone-ratio", "run-count", "findings-shown"];
            let roles = ["maker", "lead", "slice_lead", "informed_review"];
            let ids = ["claude-sonnet-5-5", "claude-opus-5-5, claude-zz-9", "claude-fable-5-2"];
            let mut kept = Kept { numbers: SliceMetrics::new(), models: Models::new() };
            for (slice_at, name, value) in &numbers {
                kept.numbers.entry(slice(slices[*slice_at])).or_default().insert(
                    MetricName::parse(names[*name]).expect("a name"),
                    MetricValue::parse(&value.to_string()).expect("a number"),
                );
            }
            for (slice_at, role, found) in &models {
                kept.models
                    .entry(slice(slices[*slice_at]))
                    .or_default()
                    .insert(roles[*role].to_owned(), ids[*found].to_owned());
            }
            let text = metrics_toml(&kept, &issues);
            let table: Table = toml::from_str(&text).expect("TOML with no table twice");
            let back = crate::pure::metric::parse_kept(goal(), &table).expect("kept");
            prop_assert_eq!(back.slices, kept.numbers);
            prop_assert_eq!(crate::pure::metric::kept_models(&table), kept.models);
            prop_assert_eq!(recorded_issues(&table), Some(issues));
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
    fn a_role_that_is_not_a_bare_key_is_quoted() {
        assert_eq!(role_key("maker"), "maker");
        assert_eq!(role_key("a b"), "\"a b\"");
        assert_eq!(role_key(""), "\"\"");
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
            &[],
            &[],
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
            entry: Entry::Note { text: note.note() },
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
            entry: Entry::Note { text: note.note() },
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
        plan(
            &goal(),
            &roadmap(&["alpha", "beta"]),
            entries,
            findings,
            &[],
            &[],
        )
        .expect("complete")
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
            &[],
            &[],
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
                    let verdict = |verdict: Verdict| Logged {
                        slice: slice(slices[at]),
                        entry: Entry::Note {
                            text: TraceVerdict {
                                kind: ReceiptKind::SecondOpinion,
                                finding: findings[finding].to_owned(),
                                key: keys[key].to_owned(),
                                by: "opus:high".to_owned(),
                                verdict,
                            }
                            .note(),
                        },
                    };
                    match act {
                        0 => answer(slices[at], findings[finding], "t"),
                        1 => verdict(Verdict::Dispute { reason: "no".to_owned() }),
                        2 => verdict(Verdict::Agree),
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
            let text = dry_run_text(&goal(), 2, &shown, (joined, fixed), 0, &ending);
            prop_assert_eq!(text.contains("Owner decisions ("), has_file);
            let counted = format!("GitHub issues to create ({}; {joined} joined, {fixed} fixed)", shown.len());
            prop_assert_eq!(text.contains(&counted), joined + fixed > 0);
            if !has_file {
                prop_assert!(!text.contains("decision"));
            }
            prop_assert_eq!(text.contains("Keeps: metrics of"), keep);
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
                        "goal demo is complete. Keeps: metrics of 2 slices (metrics/demo.toml). GitHub issues to create ({}): {listed}. Deletes: goals/demo/. Owner: confirm, then run it again with --confirm.",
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
            let none = dry_run_text(&goal(), 2, &shown, (joined, fixed), 0, &ending);
            let some = dry_run_text(&goal(), 2, &shown, (joined, fixed), n, &ending);
            let sentence = format!(" Folds: {count} into .shipit/coverage/demo.toml.");
            prop_assert_eq!(some.replacen(&sentence, "", 1), none);
            let (before, after) = some.split_once(&sentence).expect("the fold sentence");
            prop_assert!(before.contains("Deletes: ") && !before.contains("Owner"));
            prop_assert!(after.starts_with(" Owner"));
            let urls = ["https://x/1".to_owned()];
            prop_assert_eq!(
                done_text(&goal(), &urls, keep, n),
                format!(
                    "{}; {count} folded into .shipit/coverage/demo.toml and staged in this working copy: the lead commits them on plain/demo-coverage and opens a plain pull request",
                    done_text(&goal(), &urls, keep, 0)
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
            done_text(&goal(), &urls, true, 0),
            "goal demo completed: metrics kept, 1 issues created (https://x/1), goals/demo/ deleted"
        );
        assert_eq!(
            done_text(&goal(), &urls, false, 0),
            "goal demo completed: 1 issues created (https://x/1), goals/demo/ and metrics/demo.toml deleted"
        );
    }
}
