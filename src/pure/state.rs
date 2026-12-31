use std::collections::BTreeSet;
use std::fmt::{self, Write as _};
use std::path::{Path, PathBuf};

use serde::{Serialize, Serializer};

use crate::pure::branch::parse_slice_branch;
use crate::pure::complete::not_complete_text;
use crate::pure::finding::{Class, Outcome, Proof};
use crate::pure::goal::{GoalName, QualifiedDoneWhen, parse_done_when};
use crate::pure::lead_action::{LeadAct, LeadFacts};
use crate::pure::logbook::{Decision, Entry, Logged, closed, decisions};
use crate::pure::next_command::{onto_base_command, push_command};
use crate::pure::rank::rank_verdict;
use crate::pure::receipt::{Oid, Stale};
use crate::pure::repo_path::RepoPath;
use crate::pure::review::{
    Claimed, ReceiptView, Stored, Verdict, counts, latest_verdict, open_findings,
};
use crate::pure::risk::{Basis, DiffFacts, Level, Risk, estimate, judged};
use crate::pure::roadmap::SliceName;
use crate::pure::setup::Setup;
use crate::pure::stands_on::Below;
use crate::pure::status_read::short;
use crate::pure::tests_ran::{Tested, is_coverage_line};
use crate::pure::text::{comma_list, plain};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum State {
    Planned,
    BuildPlanReady,
    Made,
    Checked,
    ReadyToShip,
    Shipped,
    Split,
}

impl fmt::Display for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Planned => "planned",
            Self::BuildPlanReady => "build plan ready",
            Self::Made => "made",
            Self::Checked => "checked",
            Self::ReadyToShip => "ready to ship",
            Self::Shipped => "shipped",
            Self::Split => "split",
        })
    }
}

impl Serialize for State {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

// The owner is named only through these, the moments `shipit status` can see, and through
// `LeadAct::Ask` in the main lead's line: a new line that names the owner needs a new variant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum OwnerAct {
    Answer {
        disputed: Vec<String>,
        asked: Vec<String>,
        held: Vec<String>,
    },
    Merge,
    Release(GoalName),
}

impl fmt::Display for OwnerAct {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Answer {
                disputed,
                asked,
                held,
            } => {
                let said: Vec<String> = [
                    (!disputed.is_empty())
                        .then(|| format!("answer disputed {}", comma_list(disputed))),
                    (!asked.is_empty()).then(|| format!("answer {}", comma_list(asked))),
                    (!held.is_empty()).then(|| format!("decide {}", comma_list(held))),
                ]
                .into_iter()
                .flatten()
                .collect();
                f.write_str(&said.join("; "))
            }
            Self::Merge => f.write_str("merge the pull request"),
            Self::Release(goal) => write!(f, "shipit complete {goal} --confirm"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Part {
    Owner(OwnerAct),
    Lead(String),
    Planner(String),
    PlanReviewer(String),
    Maker(String),
    Reviewer(String),
    Plain(String),
}

impl fmt::Display for Part {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Owner(act) => write!(f, "owner: {act}"),
            Self::Lead(text) => write!(f, "lead: {text}"),
            Self::Planner(text) => write!(f, "planner: {text}"),
            Self::PlanReviewer(text) => write!(f, "build plan reviewer: {text}"),
            Self::Maker(text) => write!(f, "maker: {text}"),
            Self::Reviewer(text) => write!(f, "reviewer: {text}"),
            Self::Plain(text) => f.write_str(text),
        }
    }
}

// Who acts next, each part naming who; a line has at most one owner part.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Next(Vec<Part>);

impl Next {
    fn one(part: Part) -> Self {
        Self(vec![part])
    }
}

impl fmt::Display for Next {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let parts: Vec<String> = self.0.iter().map(ToString::to_string).collect();
        f.write_str(&parts.join("; "))
    }
}

impl Serialize for Next {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize)]
pub(crate) struct Counts {
    pub(crate) must_fix: u64,
    pub(crate) must_answer: u64,
    pub(crate) nice_to_fix: u64,
}

impl Counts {
    pub(crate) fn add(&mut self, class: Class) {
        match class {
            Class::MustFix => self.must_fix += 1,
            Class::MustAnswer => self.must_answer += 1,
            Class::NiceToFix => self.nice_to_fix += 1,
        }
    }

    pub(crate) const fn sum(self, other: Self) -> Self {
        Self {
            must_fix: self.must_fix + other.must_fix,
            must_answer: self.must_answer + other.must_answer,
            nice_to_fix: self.nice_to_fix + other.nice_to_fix,
        }
    }

    pub(crate) const fn is_empty(self) -> bool {
        self.must_fix == 0 && self.must_answer == 0 && self.nice_to_fix == 0
    }

    // Only the classes that are not zero, as "must fix 1, nice to fix 2".
    fn listed(self) -> String {
        let parts = [
            ("must fix", self.must_fix),
            ("must answer", self.must_answer),
            ("nice to fix", self.nice_to_fix),
        ];
        comma_list(
            parts
                .iter()
                .filter(|(_, n)| *n > 0)
                .map(|(label, n)| format!("{label} {n}")),
        )
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Kind {
    Slice { test_drive: bool },
    Proof,
}

#[derive(Debug)]
pub(crate) struct Plan {
    pub(crate) key: String,
    pub(crate) review: Option<ReceiptView>,
}

// A checked version: its diff facts, read for every slice but a shipped one, which is never
// judged.
#[derive(Debug)]
pub(crate) enum Check {
    Judged(DiffFacts),
    Unjudged,
}

// What is known about the branch of a slice: its tip, and the receipts for that version.
#[derive(Debug)]
pub(crate) struct Work {
    // The commit all of this was read at: a slice made on this one stands on it, and on no newer one.
    pub(crate) commit: Oid,
    pub(crate) commits: u64,
    pub(crate) checked: Option<Check>,
    pub(crate) patch_id: Option<String>,
    pub(crate) tree: String,
    pub(crate) informed: Option<ReceiptView>,
    pub(crate) second: Option<ReceiptView>,
    pub(crate) drive: Option<ReceiptView>,
    pub(crate) tested: Option<Tested>,
    // Origin's remote-tracking ref, which `git push -u` moves, so no fetch is needed.
    pub(crate) pushed: bool,
    // Why the receipt of this version no longer counts; `checked` is then None.
    pub(crate) stale: Option<Stale>,
    // The slice that this one was made on, until `shipit onto-base` has moved it.
    pub(crate) stands_on: Option<Below>,
}

// Two paths as shell words, as they are read in the folder status runs in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Folder {
    pub(crate) worktree: String,
    pub(crate) top: String,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct SlicePlace {
    // The repository's name, only when the goal has several.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) repo: Option<String>,
    // Its main working copy: counts and free places go by it, never by the name.
    #[serde(skip)]
    pub(crate) top: PathBuf,
    // None where status stands in that repository.
    #[serde(skip)]
    pub(crate) folder: Option<Folder>,
}

#[derive(Debug)]
pub(crate) struct Facts {
    pub(crate) goal: GoalName,
    pub(crate) name: SliceName,
    pub(crate) place: SlicePlace,
    pub(crate) kind: Kind,
    pub(crate) after: Vec<SliceName>,
    pub(crate) meets: Vec<QualifiedDoneWhen>,
    pub(crate) branch: String,
    pub(crate) plan_path: String,
    pub(crate) plan: Option<Plan>,
    pub(crate) work: Option<Work>,
    pub(crate) entries: Vec<Logged>,
    pub(crate) changes: Vec<String>,
    // What the private setup did while the slice ran; shown after `changes`.
    pub(crate) setup: Vec<String>,
    pub(crate) owns: Vec<RepoPath>,
    // The slice's `split_into`, and the items of its that no part and no slice after it names;
    // both empty for a proof step and for a slice that is not split.
    pub(crate) parts: Vec<SliceName>,
    pub(crate) unnamed: Vec<QualifiedDoneWhen>,
}

#[derive(Debug, Serialize)]
pub(crate) struct View {
    pub(crate) goal: GoalName,
    pub(crate) name: SliceName,
    #[serde(flatten)]
    pub(crate) place: SlicePlace,
    pub(crate) state: State,
    pub(crate) next: Next,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) parts: Vec<SliceName>,
    pub(crate) open: Counts,
    pub(crate) started: bool,
    pub(crate) without_start: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) merge_note: Option<String>,
    // The base commit that merged the slice, while the logbook does not say shipped yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) merged: Option<String>,
    // The one command of the next step, when a command does it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) command: Option<String>,
    // What the receipts of this version claim that the setup does not bear out.
    pub(crate) claims: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) changes: Vec<String>,
    pub(crate) branch: Option<String>,
    // A reviewer's worktree is on no branch, so it cannot find the record: `--json` gives it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) stands_on: Option<Below>,
    // The slice that this one can be made on: `shipit start` takes it from here.
    #[serde(skip)]
    pub(crate) below: Option<Below>,
    pub(crate) test_drive: bool,
    pub(crate) meets: Vec<QualifiedDoneWhen>,
    #[serde(skip)]
    pub(crate) items: Vec<(QualifiedDoneWhen, Confirmation)>,
    pub(crate) unconfirmed: Vec<QualifiedDoneWhen>,
    // Only an unshipped slice has a review level; a proof step has no review.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) review: Option<Risk>,
    #[serde(skip)]
    pub(crate) lead: LeadFacts,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Confirmation {
    Tests(usize),
    ProofStep,
    TestDrive,
    KnownIssue,
    RecordNotCounted,
    Missing,
}

impl Confirmation {
    pub(crate) const fn confirms(self) -> bool {
        match self {
            Self::Tests(_) | Self::ProofStep | Self::TestDrive | Self::KnownIssue => true,
            Self::RecordNotCounted | Self::Missing => false,
        }
    }
}

pub(crate) type Splits = [(SliceName, Vec<SliceName>)];

// The shipped names plus every split slice all of whose parts are carried, repeated until nothing
// is added: a part may itself be split, and a loop of splits is never carried.
pub(crate) fn carried(shipped: &[SliceName], splits: &Splits) -> Vec<SliceName> {
    let mut found = shipped.to_vec();
    loop {
        let more: Vec<SliceName> = splits
            .iter()
            .filter(|(name, parts)| {
                !found.contains(name)
                    && !parts.is_empty()
                    && parts.iter().all(|part| found.contains(part))
            })
            .map(|(name, _)| name.clone())
            .collect();
        if more.is_empty() {
            return found;
        }
        found.extend(more);
    }
}

fn parts_of<'a>(name: &SliceName, splits: &'a Splits) -> &'a [SliceName] {
    splits
        .iter()
        .find(|(split, _)| split == name)
        .map_or(&[], |(_, parts)| parts.as_slice())
}

// Each slice once, so a hand-made loop of splits ends.
fn below<'a>(root: &SliceName, splits: &'a Splits) -> Vec<&'a SliceName> {
    let mut found: Vec<&SliceName> = Vec::new();
    let mut stack: Vec<&SliceName> = parts_of(root, splits).iter().collect();
    while let Some(next) = stack.pop() {
        if !found.contains(&next) {
            found.push(next);
            stack.extend(parts_of(next, splits));
        }
    }
    found
}

fn unfinished<'a>(
    name: &'a SliceName,
    (carried, splits): (&[SliceName], &'a Splits),
    (seen, found): (&mut Vec<&'a SliceName>, &mut Vec<&'a SliceName>),
) {
    if carried.contains(name) || seen.contains(&name) {
        return;
    }
    seen.push(name);
    let parts = parts_of(name, splits);
    if parts.is_empty() {
        found.push(name);
    }
    for part in parts {
        unfinished(part, (carried, splits), (&mut *seen, &mut *found));
    }
}

// What a slice waits for: each name it follows that is not carried, a split one by its parts
// that are not. A part never waits for a split slice it is a part of, directly or through nested
// splits: that slice carries only once the part has shipped.
pub(crate) fn waiting_on<'a>(
    own: &SliceName,
    after: &'a [SliceName],
    (carried, splits): (&[SliceName], &'a Splits),
) -> Vec<&'a SliceName> {
    let (mut seen, mut found) = (Vec::new(), Vec::new());
    for name in after {
        if !below(name, splits).contains(&own) {
            unfinished(name, (carried, splits), (&mut seen, &mut found));
        }
    }
    found
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Open {
    NotShipped(SliceName),
    Unnamed(SliceName, Vec<QualifiedDoneWhen>),
}

// The one rule for `shipit status` and `shipit complete`: a split slice is done only when its
// parts carry it (a loop of splits never is) and they name every item it had. A split slice not
// carried counts as not shipped only when nothing below it is left to ship, so a loop is named and
// a slice whose parts are still to ship is named by its parts alone. Each element is its name and
// the items no part names.
pub(crate) fn open_in_goal(
    elements: &[(&SliceName, &[QualifiedDoneWhen])],
    shipped: &[SliceName],
    splits: &Splits,
) -> Vec<Open> {
    let carried = carried(shipped, splits);
    let mut open = Vec::new();
    for (name, unnamed) in elements {
        let parts = parts_of(name, splits);
        let looped = !parts.is_empty()
            && !carried.contains(name)
            && below(name, splits)
                .iter()
                .all(|slice| !parts_of(slice, splits).is_empty() || shipped.contains(slice));
        if (parts.is_empty() && !shipped.contains(name)) || looped {
            open.push(Open::NotShipped((*name).clone()));
        }
        if !parts.is_empty() && !unnamed.is_empty() {
            open.push(Open::Unnamed((*name).clone(), unnamed.to_vec()));
        }
    }
    open
}

// A proof step is not tied to a version of the work, so it counts only once all it follows has
// shipped; a split slice has shipped once its parts have (`carried`).
pub(crate) fn proven(facts: &[Facts], carried: &[SliceName]) -> Vec<QualifiedDoneWhen> {
    facts
        .iter()
        .filter(|fact| {
            matches!(fact.kind, Kind::Proof)
                && carried.contains(&fact.name)
                && fact.after.iter().all(|name| carried.contains(name))
        })
        .flat_map(|fact| fact.meets.iter().cloned())
        .collect()
}

// A whole word, bare or qualified: DW21 and other:DW2 do not name DW2, and a bare id is of the
// slice's own goal.
fn names(text: &str, item: &QualifiedDoneWhen, own: &GoalName) -> bool {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == ':' || c == '-'))
        .map(|word| word.trim_matches(|c| c == ':' || c == '-'))
        .any(|word| {
            (item.goal == *own && parse_done_when(word) == Some(item.id))
                || QualifiedDoneWhen::parse(word).as_ref() == Some(item)
        })
}

// The reviewer's finding names the item, not the lead's reason; the tie of a known issue to a
// version is the one `closed` uses.
fn known_issue_names(facts: &Facts, item: &QualifiedDoneWhen) -> bool {
    let Some(work) = facts.work.as_ref() else {
        return false;
    };
    facts.entries.iter().any(|logged| match &logged.entry {
        Entry::KnownIssue {
            kind, key, finding, ..
        } => {
            let receipt = match kind.as_str() {
                "informed-review" if Some(key.as_str()) == work.patch_id.as_deref() => {
                    work.informed.as_ref()
                }
                "second-opinion" if Some(key.as_str()) == work.patch_id.as_deref() => {
                    work.second.as_ref()
                }
                "test-drive" if *key == work.tree => work.drive.as_ref(),
                _ => None,
            };
            logged.slice == facts.name
                && receipt
                    .and_then(|receipt| {
                        receipt.findings.iter().find(|stored| stored.id == *finding)
                    })
                    .is_some_and(|stored| names(&stored.text, item, &facts.goal))
        }
        Entry::Receipt { .. }
        | Entry::Note { .. }
        | Entry::Answer { .. }
        | Entry::ShippedMerge { .. }
        | Entry::ShippedProof { .. }
        | Entry::Started { .. }
        | Entry::Raise { .. }
        | Entry::Decision(_) => false,
    })
}

fn confirmation(
    item: &QualifiedDoneWhen,
    facts: &Facts,
    policy: &Policy<'_>,
    drive_passed: bool,
) -> Confirmation {
    let recorded = facts.work.as_ref().and_then(|work| {
        let tested = work.tested.as_ref().filter(|_| item.goal == facts.goal)?;
        let tests = *tested.items.get(&item.id)?;
        let counts = tested.key == work.tree
            && is_coverage_line(&tested.check)
            && policy
                .setup
                .gate
                .check
                .iter()
                .any(|line| line.as_str() == tested.check);
        Some((tests, counts))
    });
    if let Some((tests, true)) = recorded {
        Confirmation::Tests(tests)
    } else if policy.proven.contains(item) {
        Confirmation::ProofStep
    } else if drive_passed {
        Confirmation::TestDrive
    } else if known_issue_names(facts, item) {
        Confirmation::KnownIssue
    } else if recorded.is_some() {
        Confirmation::RecordNotCounted
    } else {
        Confirmation::Missing
    }
}

// Why an owner's merge was accepted without a patch id match, when that is how it shipped.
pub(crate) fn merge_note(entries: &[Logged]) -> Option<String> {
    entries.iter().find_map(|logged| match &logged.entry {
        Entry::ShippedMerge {
            matched: false,
            note,
            ..
        } => Some(note.clone().unwrap_or_default()),
        Entry::ShippedMerge { matched: true, .. }
        | Entry::Receipt { .. }
        | Entry::Note { .. }
        | Entry::KnownIssue { .. }
        | Entry::Answer { .. }
        | Entry::ShippedProof { .. }
        | Entry::Started { .. }
        | Entry::Raise { .. }
        | Entry::Decision(_) => None,
    })
}

pub(crate) fn is_shipped(entries: &[Logged]) -> bool {
    entries.iter().any(|logged| match &logged.entry {
        Entry::ShippedMerge { .. } | Entry::ShippedProof { .. } => true,
        Entry::Receipt { .. }
        | Entry::Note { .. }
        | Entry::KnownIssue { .. }
        | Entry::Answer { .. }
        | Entry::Started { .. }
        | Entry::Raise { .. }
        | Entry::Decision(_) => false,
    })
}

// The trees whose reviews or test drive did not pass: each is one round of fixes.
pub(crate) fn rounds_used(entries: &[Logged]) -> u64 {
    let trees: BTreeSet<&str> = entries
        .iter()
        .filter_map(|logged| match &logged.entry {
            Entry::Receipt {
                kind,
                tree: Some(tree),
                result,
                ..
            } if kind != "plan-review" && result != "approve" && result != "pass" => {
                Some(tree.as_str())
            }
            Entry::Receipt { .. }
            | Entry::Note { .. }
            | Entry::KnownIssue { .. }
            | Entry::Answer { .. }
            | Entry::ShippedMerge { .. }
            | Entry::ShippedProof { .. }
            | Entry::Started { .. }
            | Entry::Raise { .. }
            | Entry::Decision(_) => None,
        })
        .collect();
    u64::try_from(trees.len()).unwrap_or(u64::MAX)
}

// One receipt of the current version: does it count, and which of its findings are still open.
struct Slot<'a> {
    kind: &'static str,
    label: &'static str,
    receipt: Option<&'a ReceiptView>,
    key: &'a str,
}

// Who acts next on an open blocking finding: the maker fixes it, the maker agrees with or
// disputes a traced one, or the owner answers a disputed trace, a question or an opinion, or
// decides a finding the reviewer said may not wait. A question and an opinion go to the owner,
// so they never start a fix round on their own.
#[derive(Debug, Clone, Copy)]
enum Turn {
    Fix,
    Decide,
    Owner,
    Answer,
    Held,
}

#[derive(Debug)]
struct Blocking {
    name: String,
    turn: Turn,
    by: String,
}

pub(crate) fn said_no_wait(
    entries: &[Logged],
    slice: &SliceName,
    kind: &str,
    key: &str,
    finding: &str,
) -> bool {
    decisions(entries, slice).any(|decision| match decision {
        Decision::NoWait {
            kind: k,
            finding: f,
            key: x,
            ..
        } => k == kind && x == key && f == finding,
        Decision::Agree { .. }
        | Decision::Dispute { .. }
        | Decision::Same(_)
        | Decision::Fixed(_) => false,
    })
}

struct Judged {
    counts: bool,
    open_blocking: Vec<Blocking>,
    rework: bool,
    tally: Counts,
    claims: Vec<String>,
}

impl Judged {
    // At light the second opinion is not asked, but one that was done still blocks.
    fn passes_unasked(&self) -> bool {
        self.open_blocking.is_empty() && !self.rework
    }
}

fn turn_of(facts: &Facts, slot: &Slot<'_>, finding: &Stored) -> Turn {
    if finding.class == Class::MustAnswer || finding.proof == Some(Proof::Opinion) {
        return Turn::Answer;
    }
    if said_no_wait(
        &facts.entries,
        &facts.name,
        slot.kind,
        slot.key,
        &finding.id,
    ) {
        return Turn::Held;
    }
    if finding.class != Class::MustFix || finding.proof != Some(Proof::Traced) {
        return Turn::Fix;
    }
    match latest_verdict(
        &facts.entries,
        &facts.name,
        slot.kind,
        slot.key,
        &finding.id,
    ) {
        None => Turn::Decide,
        Some(Verdict::Agree) => Turn::Fix,
        Some(Verdict::Dispute { .. }) => Turn::Owner,
    }
}

fn judge(slot: &Slot<'_>, facts: &Facts, policy: &Setup) -> Judged {
    let mut judged = Judged {
        counts: false,
        open_blocking: Vec::new(),
        rework: false,
        tally: Counts::default(),
        claims: Vec::new(),
    };
    let Some(receipt) = slot.receipt else {
        return judged;
    };
    let closed_ids = closed(&facts.entries, &facts.name, slot.kind, slot.key);
    for finding in open_findings(receipt, &closed_ids) {
        judged.tally.add(finding.class);
        if finding.class != Class::NiceToFix {
            judged.open_blocking.push(Blocking {
                name: format!("{} {}", slot.kind, finding.id),
                turn: turn_of(facts, slot, finding),
                by: receipt.by.to_string(),
            });
        }
    }
    judged.rework = receipt.is_rework();
    judged.counts = counts(receipt, policy, slot.key, &closed_ids);
    if let Some(role) = receipt.not_the_role {
        judged
            .claims
            .push(format!("{} author is not the setup's {role}", slot.kind));
    }
    if let Some(who) = receipt.claimed.who() {
        judged.claims.push(format!("{} claimed: {who}", slot.kind));
    }
    judged
}

// The merges that one slice needs before it leaves the one it stands on. `shipit status` and
// `shipit onto-base` both ask here, by the record: a newer roadmap may say that it follows
// others. Never empty, so a hand-made loop of splits is never read as shipped.
pub(crate) fn parts_below<'a>(
    own: &SliceName,
    below: &'a Below,
    splits: &'a Splits,
) -> Vec<&'a SliceName> {
    let parts = waiting_on(own, std::slice::from_ref(&below.slice), (&[], splits));
    if parts.is_empty() {
        vec![&below.slice]
    } else {
        parts
    }
}

fn stood_on(facts: &Facts) -> Option<&Below> {
    facts.work.as_ref()?.stands_on.as_ref()
}

// What must ship before this slice goes on; nothing when it can be made on the one it waits for.
pub(crate) fn waits_for<'a>(facts: &'a Facts, policy: &'a Policy<'_>) -> Vec<&'a SliceName> {
    match (stood_on(facts), policy.below) {
        (Some(below), _) => parts_below(&facts.name, below, policy.splits)
            .into_iter()
            .filter(|part| !policy.shipped.contains(part))
            .collect(),
        (None, Some(_)) => Vec::new(),
        (None, None) => waiting_on(&facts.name, &facts.after, (policy.shipped, policy.splits)),
    }
}

// It stands on a slice that has shipped since, a split one with all its parts.
pub(crate) fn move_due(facts: &Facts, policy: &Policy<'_>) -> bool {
    stood_on(facts).is_some() && waits_for(facts, policy).is_empty()
}

fn wait_for(facts: &Facts, policy: &Policy<'_>) -> Option<Next> {
    let waiting = waits_for(facts, policy);
    (!waiting.is_empty()).then(|| {
        Next::one(Part::Plain(format!(
            "wait for {} to ship",
            comma_list(waiting)
        )))
    })
}

fn plan_step(facts: &Facts, plan_open: &[Blocking]) -> Next {
    if facts.plan.is_none() {
        return Next::one(Part::Planner(format!(
            "write the build plan at {}",
            facts.plan_path
        )));
    }
    let (asked, fixable): (Vec<&Blocking>, Vec<&Blocking>) = plan_open
        .iter()
        .partition(|open| matches!(open.turn, Turn::Answer));
    let names = |blocking: &[&Blocking]| -> Vec<String> {
        blocking.iter().map(|open| open.name.clone()).collect()
    };
    let reviewer = (asked.is_empty() || !fixable.is_empty()).then(|| {
        let open = if fixable.is_empty() {
            String::new()
        } else {
            format!(" (open: {})", names(&fixable).join(", "))
        };
        Part::PlanReviewer(format!(
            "review the build plan, then shipit receipt plan-review {} --goal {}{open}",
            facts.name, facts.goal
        ))
    });
    let owner = (!asked.is_empty()).then(|| {
        Part::Owner(OwnerAct::Answer {
            disputed: Vec::new(),
            asked: names(&asked),
            held: Vec::new(),
        })
    });
    Next([reviewer, owner].into_iter().flatten().collect())
}

pub(crate) struct Policy<'a> {
    pub(crate) setup: &'a Setup,
    // The `carried` names, not only the shipped ones.
    pub(crate) shipped: &'a [SliceName],
    pub(crate) splits: &'a Splits,
    pub(crate) proven: &'a [QualifiedDoneWhen],
    // The open slice that this one can be made on; it then waits for nothing.
    pub(crate) below: Option<&'a Below>,
}

fn chain(facts: &Facts, shipped: bool, plan_ok: bool, work_ok: bool) -> State {
    let made = facts.work.as_ref().is_some_and(|work| work.commits >= 1);
    let checked = facts
        .work
        .as_ref()
        .is_some_and(|work| work.checked.is_some());
    if shipped {
        State::Shipped
    } else if !plan_ok || matches!(facts.kind, Kind::Proof) {
        State::Planned
    } else if !made {
        State::BuildPlanReady
    } else if !checked {
        State::Made
    } else if !work_ok {
        State::Checked
    } else {
        State::ReadyToShip
    }
}

fn rolled_up(all: &[&Judged]) -> (Counts, Vec<String>) {
    let open = all
        .iter()
        .fold(Counts::default(), |sum, judged| sum.sum(judged.tally));
    let claims = all
        .iter()
        .flat_map(|judged| judged.claims.iter().cloned())
        .collect();
    (open, claims)
}

// The items of a slice with how each is confirmed; a drive receipt passes only with a `pass` result,
// and only a slice marked for a test drive has one. A shipped slice keeps no items.
fn confirmed_items(
    facts: &Facts,
    policy: &Policy<'_>,
    shipped: bool,
    drive_counts: bool,
) -> (
    Vec<(QualifiedDoneWhen, Confirmation)>,
    Vec<QualifiedDoneWhen>,
) {
    let drive_passed = drive_counts
        && facts
            .work
            .as_ref()
            .and_then(|work| work.drive.as_ref())
            .is_some_and(|receipt| receipt.result == Outcome::Pass);
    let items: Vec<(QualifiedDoneWhen, Confirmation)> = match facts.kind {
        Kind::Slice { .. } if !shipped => facts
            .meets
            .iter()
            .map(|item| {
                (
                    item.clone(),
                    confirmation(item, facts, policy, drive_passed),
                )
            })
            .collect(),
        Kind::Slice { .. } | Kind::Proof => Vec::new(),
    };
    let unconfirmed = items
        .iter()
        .filter(|(_, confirmation)| !confirmation.confirms())
        .map(|(item, _)| item.clone())
        .collect();
    (items, unconfirmed)
}

fn raised(entries: &[Logged]) -> Vec<String> {
    entries
        .iter()
        .filter_map(|logged| match &logged.entry {
            Entry::Raise { reason } => Some(reason.clone()),
            Entry::Receipt { .. }
            | Entry::Note { .. }
            | Entry::KnownIssue { .. }
            | Entry::Answer { .. }
            | Entry::ShippedMerge { .. }
            | Entry::ShippedProof { .. }
            | Entry::Started { .. }
            | Entry::Decision(_) => None,
        })
        .collect()
}

// A raise after the start comes from the work review and must not send made work back to
// planned; work made without `shipit start` has no start to count from, so no raise counts.
fn raised_before_start(facts: &Facts) -> Vec<String> {
    let start = facts
        .entries
        .iter()
        .position(|logged| matches!(logged.entry, Entry::Started { .. }));
    let before = match start {
        Some(at) => facts.entries.get(..at).unwrap_or_default(),
        None if facts.work.is_some() => &[],
        None => &facts.entries,
    };
    raised(before)
}

// The plan review only helps before the make, so the owns and early raises decide, never the diff.
fn plan_owed(facts: &Facts, setup: &Setup) -> bool {
    estimate(setup, &facts.owns, &raised_before_start(facts)).level() == Level::Full
}

// The diff decides once the version is checked; before, the owns give an estimate. The slice's
// raises come last, in logbook order.
fn review_of(facts: &Facts, setup: &Setup) -> Risk {
    let raised = raised(&facts.entries);
    match facts.work.as_ref().and_then(|work| work.checked.as_ref()) {
        Some(Check::Judged(diff)) => judged(setup, diff, &raised),
        Some(Check::Unjudged) | None => estimate(setup, &facts.owns, &raised),
    }
}

fn lead_facts(facts: &Facts, waits: bool) -> LeadFacts {
    LeadFacts {
        kind: facts.kind,
        waits,
        planned: facts.plan.is_some(),
        pushed: facts.work.as_ref().is_some_and(|work| work.pushed),
        unnamed: facts.unnamed.clone(),
    }
}

// The chain of conditions, each reached only with all before it; `shipped` overrides.
#[expect(
    clippy::too_many_lines,
    reason = "one chain reads every slot and the review level; split, it would pass them all around"
)]
pub(crate) fn view(facts: &Facts, policy: &Policy<'_>) -> View {
    let shipped = is_shipped(&facts.entries);
    let test_drive = matches!(facts.kind, Kind::Slice { test_drive: true });
    if !shipped && !facts.parts.is_empty() {
        return split_view(facts, test_drive);
    }
    let review = (!shipped && matches!(facts.kind, Kind::Slice { .. }))
        .then(|| review_of(facts, policy.setup));
    let full = review
        .as_ref()
        .is_none_or(|risk| risk.level() == Level::Full);
    let work = facts.work.as_ref();
    let none = String::new();
    let plan_key = facts.plan.as_ref().map_or(&none, |plan| &plan.key);
    let patch = work.and_then(|work| work.patch_id.as_deref()).unwrap_or("");
    let tree = work.map_or("", |work| work.tree.as_str());
    let plan_slot = Slot {
        kind: "plan-review",
        label: "build plan review",
        receipt: facts.plan.as_ref().and_then(|plan| plan.review.as_ref()),
        key: plan_key,
    };
    let informed_slot = Slot {
        kind: "informed-review",
        label: "informed review",
        receipt: work.and_then(|work| work.informed.as_ref()),
        key: patch,
    };
    let second_slot = Slot {
        kind: "second-opinion",
        label: "second opinion",
        receipt: work.and_then(|work| work.second.as_ref()),
        key: patch,
    };
    let drive_slot = Slot {
        kind: "test-drive",
        label: "test drive",
        receipt: work.and_then(|work| work.drive.as_ref()),
        key: tree,
    };
    let judge_it = |slot| judge(slot, facts, policy.setup);
    let plan = judge_it(&plan_slot);
    let informed = judge_it(&informed_slot);
    let second = judge_it(&second_slot);
    let drive = judge_it(&drive_slot);
    let (open, claims) = rolled_up(&[&plan, &informed, &second, &drive]);
    let (items, unconfirmed) = confirmed_items(facts, policy, shipped, test_drive && drive.counts);
    let second_ok = if full {
        second.counts
    } else {
        second.passes_unasked()
    };
    let work_ok =
        informed.counts && second_ok && (!test_drive || drive.counts) && unconfirmed.is_empty();
    // A review on record counts at both levels, so a light plan sent back for rework stays planned.
    let plan_ok = facts.plan.as_ref().is_some_and(|filed| match filed.review {
        Some(_) => plan.counts,
        None => !plan_owed(facts, policy.setup),
    });
    // A slice that stands on another is never ready to ship: its pull request opens after the move.
    let stands_on = work.and_then(|work| work.stands_on.clone());
    let state = chain(facts, shipped, plan_ok, work_ok && stands_on.is_none());
    let started = !shipped && matches!(facts.kind, Kind::Slice { .. }) && work.is_some();
    let without_start = started
        && !facts
            .entries
            .iter()
            .any(|logged| matches!(logged.entry, Entry::Started { .. }));
    // A slice with a branch is started, whatever it follows; one that stands on another waits once
    // nothing but that merge is missing.
    let only_the_merge = stands_on.is_some() && state == State::Checked && work_ok;
    let waiting = wait_for(facts, policy).filter(|_| !shipped && (!started || only_the_merge));
    let waits = waiting.is_some();
    let next = match (&facts.kind, state) {
        (_, State::Shipped) => Next::one(Part::Plain("nothing".to_owned())),
        (Kind::Proof, _) => waiting.unwrap_or_else(|| {
            Next::one(Part::Lead(format!(
                "show it as the roadmap says, then shipit log {} shipped --note <evidence> --goal {}",
                facts.name, facts.goal
            )))
        }),
        (Kind::Slice { .. }, State::Planned) => plan_step(facts, &plan.open_blocking),
        (Kind::Slice { .. }, State::BuildPlanReady | State::Made | State::Checked)
            if move_due(facts, policy) =>
        {
            Next::one(Part::Lead(onto_base_command(&facts.goal, &facts.name)))
        }
        (Kind::Slice { .. }, State::BuildPlanReady) if work.is_some() => {
            Next::one(Part::Maker(format!("make the slice on {}", facts.branch)))
        }
        (Kind::Slice { .. }, State::BuildPlanReady) => {
            waiting.unwrap_or_else(|| {
                let on = policy.below.map_or_else(String::new, |below| {
                    format!("; it is made on {} until that one is merged", below.branch)
                });
                Next::one(Part::Lead(format!(
                    "start it with shipit start {} --goal {}{on}",
                    facts.name, facts.goal
                )))
            })
        }
        (Kind::Slice { .. }, State::Made) => {
            let check = format!("run shipit check on {}", facts.branch);
            Next::one(Part::Plain(
                match facts.work.as_ref().and_then(|work| work.stale) {
                    Some(why) => format!("{}: {check}", why.reason()),
                    None => check,
                },
            ))
        }
        (Kind::Slice { .. }, State::Checked) => waiting.unwrap_or_else(|| {
            checked_step(
                facts,
                policy.setup,
                [
                    (&informed, &informed_slot),
                    (&second, &second_slot),
                    (&drive, &drive_slot),
                ],
                (test_drive, full),
                &unconfirmed,
            )
        }),
        (Kind::Slice { .. }, State::Split) => split_next(facts),
        (Kind::Slice { .. }, State::ReadyToShip) => {
            let push = facts
                .work
                .as_ref()
                .is_some_and(|work| !work.pushed)
                .then(|| Part::Lead(push_command(&facts.branch, facts.place.folder.as_ref())));
            Next(
                push.into_iter()
                    .chain([
                        Part::Owner(OwnerAct::Merge),
                        Part::Lead(format!(
                            "shipit log {} shipped --merge <merge commit> --goal {}",
                            facts.name, facts.goal
                        )),
                    ])
                    .collect(),
            )
        }
    };
    View {
        goal: facts.goal.clone(),
        name: facts.name.clone(),
        place: facts.place.clone(),
        state,
        next,
        parts: Vec::new(),
        open,
        started,
        without_start,
        merge_note: merge_note(&facts.entries),
        merged: None,
        command: None,
        claims,
        changes: facts.changes.iter().chain(&facts.setup).cloned().collect(),
        branch: work.map(|_| facts.branch.clone()),
        stands_on,
        below: policy.below.cloned(),
        test_drive,
        meets: facts.meets.clone(),
        items,
        unconfirmed,
        review,
        lead: lead_facts(facts, waits),
    }
}

// A split slice is closed: its work and items moved to its parts, so it has no receipts to judge,
// no review level, and does not count toward the cap.
fn split_next(facts: &Facts) -> Next {
    Next::one(if facts.unnamed.is_empty() {
        Part::Plain(format!(
            "nothing: its work moved to {}",
            comma_list(&facts.parts)
        ))
    } else {
        Part::Planner(format!(
            "name {} in the meets of a part or of a slice after {} in a new roadmap version",
            comma_list(&facts.unnamed),
            facts.name
        ))
    })
}

fn split_view(facts: &Facts, test_drive: bool) -> View {
    View {
        goal: facts.goal.clone(),
        name: facts.name.clone(),
        place: facts.place.clone(),
        state: State::Split,
        next: split_next(facts),
        parts: facts.parts.clone(),
        open: Counts::default(),
        started: false,
        without_start: false,
        merge_note: None,
        merged: None,
        command: None,
        claims: Vec::new(),
        changes: facts.changes.iter().chain(&facts.setup).cloned().collect(),
        branch: facts.work.as_ref().map(|_| facts.branch.clone()),
        stands_on: None,
        below: None,
        test_drive,
        meets: facts.meets.clone(),
        items: Vec::new(),
        unconfirmed: Vec::new(),
        review: None,
        lead: lead_facts(facts, false),
    }
}

// What each part of a checked line must act on; the reviewer's items only exist past the limit.
#[derive(Default)]
struct Asks {
    fix: Vec<String>,
    decide: Vec<String>,
    disputed: Vec<String>,
    asked: Vec<String>,
    held: Vec<String>,
    reviewer: Vec<String>,
    missing: Vec<String>,
}

impl Asks {
    fn is_empty(&self) -> bool {
        self.fix.is_empty()
            && self.decide.is_empty()
            && self.disputed.is_empty()
            && self.asked.is_empty()
            && self.held.is_empty()
            && self.reviewer.is_empty()
    }

    // A rework receipt past the limit has no finding the reviewer could say may wait.
    fn sort(&mut self, open: &Blocking, (past, rework): (bool, bool)) {
        let name = open.name.clone();
        match open.turn {
            Turn::Fix | Turn::Decide if past => {
                if !rework {
                    self.reviewer.push(format!("{name} ({})", open.by));
                }
            }
            Turn::Fix => self.fix.push(name),
            Turn::Decide => self.decide.push(name),
            Turn::Owner => self.disputed.push(name),
            Turn::Answer => self.asked.push(name),
            Turn::Held => self.held.push(name),
        }
    }
}

fn checked_step(
    facts: &Facts,
    policy: &Setup,
    works: [(&Judged, &Slot<'_>); 3],
    (test_drive, full): (bool, bool),
    unconfirmed: &[QualifiedDoneWhen],
) -> Next {
    let limit = policy.agents.max_fix_rounds;
    let rounds = rounds_used(&facts.entries);
    let past = rounds > limit;
    let mut asks = Asks::default();
    for (index, (judged, slot)) in works.iter().enumerate() {
        let unasked = index == 1 && !full && judged.passes_unasked();
        if judged.counts || (index == 2 && !test_drive) || unasked {
            continue;
        }
        if past && judged.rework {
            asks.held.push(format!("{} rework", slot.kind));
        }
        if !judged.open_blocking.is_empty() {
            for open in &judged.open_blocking {
                asks.sort(open, (past, judged.rework));
            }
        } else if judged.rework {
            if !past {
                asks.fix.push(slot.kind.to_owned());
            }
        } else {
            asks.missing.push(slot.label.to_owned());
        }
    }
    if asks.is_empty() {
        let [.., (drive, _)] = &works;
        let mut missing = asks.missing;
        if !test_drive || drive.counts {
            missing.extend(unconfirmed.iter().map(|item| format!("proof of {item}")));
        }
        return Next::one(Part::Plain(format!("missing: {}", comma_list(missing))));
    }
    // The reviewer who raised a finding says past the limit whether it may wait; the owner
    // decides a no, so no maker and no lead part is left.
    let reviewer_part = (!asks.reviewer.is_empty()).then(|| {
        Part::Reviewer(format!(
            "fix-round limit ({limit}) reached: say whether {} may wait as known issues",
            comma_list(asks.reviewer)
        ))
    });
    let maker: Vec<String> = [
        (!asks.fix.is_empty())
            .then(|| format!("fix {} or log them as known issues", comma_list(asks.fix))),
        (!asks.decide.is_empty())
            .then(|| format!("agree with or dispute traced {}", comma_list(asks.decide))),
    ]
    .into_iter()
    .flatten()
    .collect();
    let maker_part = (!maker.is_empty()).then(|| {
        Part::Maker(format!(
            "fix round {rounds} of {limit}: {}",
            maker.join("; ")
        ))
    });
    let owner_part = (!asks.disputed.is_empty() || !asks.asked.is_empty() || !asks.held.is_empty())
        .then_some(Part::Owner(OwnerAct::Answer {
            disputed: asks.disputed,
            asked: asks.asked,
            held: asks.held,
        }));
    Next(
        [reviewer_part, maker_part, owner_part]
            .into_iter()
            .flatten()
            .collect(),
    )
}

pub(crate) struct StartFacts<'a> {
    pub(crate) view: &'a View,
    pub(crate) waiting: &'a [&'a SliceName],
    // One goal name for each slice started and not shipped, in every goal.
    pub(crate) started_goals: &'a [GoalName],
    pub(crate) cap: u64,
}

// The first rule that stops `shipit start`, in this order.
pub(crate) fn start_refusal(facts: &StartFacts<'_>) -> Option<String> {
    let view = facts.view;
    if view.state == State::Shipped {
        return Some(format!("{} is shipped", view.name));
    }
    if view.state == State::Split {
        return Some(format!(
            "{} is split into {}: start one of its parts",
            view.name,
            comma_list(&view.parts)
        ));
    }
    if view.state == State::Planned {
        return Some(format!(
            "{} is {}: its build plan needs a counting review first",
            view.name, view.state
        ));
    }
    if !facts.waiting.is_empty() {
        return Some(format!(
            "wait for {} to ship",
            comma_list(facts.waiting.iter().copied())
        ));
    }
    if view.started {
        let branch = view.branch.as_deref().unwrap_or_default();
        return Some(format!("{branch} already exists: the slice is started"));
    }
    let started = u64::try_from(facts.started_goals.len()).unwrap_or(u64::MAX);
    if started >= facts.cap {
        let mut goals = facts.started_goals.to_vec();
        goals.sort();
        goals.dedup();
        return Some(format!(
            "{started} slices are started and not shipped, in {} ([agents.parallel] slices = \
             {}): ship one first",
            comma_list(goals),
            facts.cap
        ));
    }
    None
}

pub(crate) fn started_count(views: &[&View], unknown: usize) -> u64 {
    let started = views.iter().filter(|view| view.started).count() + unknown;
    u64::try_from(started).unwrap_or(u64::MAX)
}

// The views of one repository: a slice counts only where it runs.
pub(crate) fn views_in<'a>(views: &[&'a View], top: &Path) -> Vec<&'a View> {
    let here = views.iter().filter(|view| view.place.top == top);
    here.copied().collect()
}

fn findings_text(open: Counts) -> String {
    format!(
        "open findings: must fix {}, must answer {}, nice to fix {}",
        open.must_fix, open.must_answer, open.nice_to_fix
    )
}

pub(crate) fn header(open: Counts, started: u64, cap: u64) -> String {
    let over = if started > cap { ", over the cap" } else { "" };
    format!(
        "{} · started: {started} of {cap}{over}",
        findings_text(open)
    )
}

// Each repository by its name, how many slices are started there, and its cap; none when no
// repository of the goals can be read.
pub(crate) fn several_header(open: Counts, started: &[(String, u64, u64)]) -> String {
    let counts = comma_list(started.iter().map(|(name, count, cap)| {
        let over = if count > cap { " (over the cap)" } else { "" };
        format!("{name} {count} of {cap}{over}")
    }));
    if started.is_empty() {
        findings_text(open)
    } else {
        format!("{} · started: {counts}", findings_text(open))
    }
}

#[derive(Debug, Serialize)]
pub(crate) struct Unknown {
    pub(crate) goal: GoalName,
    pub(crate) branch: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) slice: Option<SliceName>,
}

impl Unknown {
    pub(crate) fn line(&self) -> String {
        match &self.slice {
            None => format!(
                "unknown goal {}: {}. Next: put its roadmap in the store, or delete the branch",
                self.goal, self.branch
            ),
            Some(slice) => format!(
                "unknown slice {slice} in goal {}: {}. Next: add it to the roadmap, or delete the \
                 branch",
                self.goal, self.branch
            ),
        }
    }
}

// One slice branch as git lists it: local when `refs/heads/<branch>` exists, else only on origin.
#[derive(Debug, Clone)]
pub(crate) struct Listed {
    pub(crate) branch: String,
    pub(crate) local: bool,
}

// The branches of goals that `shipit complete` finished: they never count against the cap.
#[derive(Debug)]
pub(crate) struct Leftovers {
    goals: Vec<GoalName>,
    branches: Vec<Listed>,
}

impl Leftovers {
    // An origin-only branch is never named for deletion: the prune removes its ref.
    pub(crate) fn line(&self) -> Option<String> {
        if self.branches.is_empty() {
            return None;
        }
        let mut local: Vec<&str> = self
            .branches
            .iter()
            .filter(|item| item.local)
            .map(|item| item.branch.as_str())
            .collect();
        local.sort_unstable();
        let mut goals = self.goals.clone();
        goals.sort();
        goals.dedup();
        let line = format!(
            "old slice branches of completed goals ({}): {}, not counted against the cap. Next: \
             git fetch --prune",
            comma_list(&goals),
            self.branches.len()
        );
        Some(if local.is_empty() {
            line
        } else {
            format!(
                "{line}, then delete the local branches {}",
                comma_list(local)
            )
        })
    }
}

// A known goal is matched before the completed list, so a goal stored again after its
// completion still counts its branches.
pub(crate) fn sort_branches(
    listed: &[Listed],
    known: &[(GoalName, Vec<SliceName>)],
    completed: &[GoalName],
) -> (Vec<Unknown>, Leftovers) {
    let mut unknown = Vec::new();
    let mut leftovers = Leftovers {
        goals: Vec::new(),
        branches: Vec::new(),
    };
    for item in listed {
        let Some((goal, slice)) = parse_slice_branch(&item.branch) else {
            continue;
        };
        match known.iter().find(|(name, _)| *name == goal) {
            Some((_, slices)) => {
                if !slices.contains(&slice) {
                    unknown.push(Unknown {
                        goal,
                        branch: item.branch.clone(),
                        slice: Some(slice),
                    });
                }
            }
            None if completed.contains(&goal) => {
                leftovers.goals.push(goal);
                leftovers.branches.push(item.clone());
            }
            None => unknown.push(Unknown {
                goal,
                branch: item.branch.clone(),
                slice: None,
            }),
        }
    }
    (unknown, leftovers)
}

// A roadmap review reads no findings: a roadmap has no slice logbook to close them, and the
// owner's approval of the roadmap is the decision point that settles them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RoadmapReview {
    Missing,
    Reviewed(Claimed),
    NotApproved(Outcome),
    Below(String),
    NoRoadmap,
}

pub(crate) fn roadmap_review(
    receipt: Option<&ReceiptView>,
    policy: &Setup,
    key: &str,
) -> RoadmapReview {
    let Some(receipt) = receipt.filter(|receipt| receipt.key == key) else {
        return RoadmapReview::Missing;
    };
    if let Err(failure) = rank_verdict(policy, &receipt.author, &receipt.by) {
        return RoadmapReview::Below(failure.message);
    }
    match receipt.result {
        Outcome::Approve | Outcome::ApproveAfterFixes => RoadmapReview::Reviewed(receipt.claimed),
        Outcome::Rework | Outcome::Pass | Outcome::Findings => {
            RoadmapReview::NotApproved(receipt.result)
        }
    }
}

#[derive(Debug)]
pub(crate) struct GoalView {
    pub(crate) goal: GoalName,
    pub(crate) roadmap: RoadmapReview,
    pub(crate) flags: Vec<String>,
    pub(crate) views: Vec<View>,
    pub(crate) unfinished: Vec<Open>,
    // Filled by `shipit status` alone, which knows the free places over every goal.
    pub(crate) acts: Vec<LeadAct>,
}

impl GoalView {
    pub(crate) fn open(&self) -> Counts {
        self.views
            .iter()
            .fold(Counts::default(), |all, view| all.sum(view.open))
    }
}

// The name of a slice, with its repository when the goal has several.
fn named(view: &View) -> String {
    match &view.place.repo {
        Some(repo) => format!("{} ({repo})", view.name),
        None => view.name.to_string(),
    }
}

// A merged slice says so and names the log of its merge; any other names its next command under
// its line, after its worktree when that is in another repository.
fn slice_lines(goal: &GoalName, view: &View, notes: &str) -> Vec<String> {
    let slice = named(view);
    let dot = if notes.is_empty() { "" } else { "." };
    match (&view.merged, &view.command) {
        (Some(commit), Some(command)) => vec![format!(
            "{goal}/{slice}: merged into the base at {}, not logged shipped. Next: lead: {command}",
            short(commit)
        )],
        (None | Some(_), command) => {
            let line = format!(
                "{goal}/{slice}: {}. Next: {}{dot}{notes}",
                view.state, view.next
            );
            let worktree = view
                .place
                .folder
                .as_ref()
                .filter(|_| view.started)
                .map(|folder| format!("  worktree: {}", folder.worktree));
            let run = command.as_ref().map(|command| format!("  run: {command}"));
            [Some(line), worktree, run].into_iter().flatten().collect()
        }
    }
}

fn goal_lines(goal: &GoalView, lines: &mut Vec<String>) {
    let name = &goal.goal;
    let mut head = match &goal.roadmap {
        RoadmapReview::Missing => format!(
            "goal {name}: roadmap needs a review (shipit receipt plan-review roadmap --goal {name})"
        ),
        RoadmapReview::Reviewed(claimed) => match claimed.who() {
            Some(who) => format!("goal {name}: roadmap reviewed (claimed: {who})"),
            None => format!("goal {name}: roadmap reviewed"),
        },
        RoadmapReview::NotApproved(result) => format!(
            "goal {name}: roadmap review says {result}: store a new roadmap version, then review it"
        ),
        RoadmapReview::Below(why) => {
            format!("goal {name}: roadmap review does not count: {}", plain(why))
        }
        RoadmapReview::NoRoadmap => format!("goal {name}: one slice, no roadmap"),
    };
    if !goal.flags.is_empty() {
        write!(head, ". {}.", plain(&goal.flags.join("; "))).ok();
    }
    lines.push(head);
    if !goal.acts.is_empty() {
        let acts: Vec<String> = goal.acts.iter().map(ToString::to_string).collect();
        lines.push(format!("  main lead: {}", acts.join("; ")));
    }
    for view in goal
        .views
        .iter()
        .filter(|view| view.state != State::Shipped)
    {
        let mut notes = String::new();
        if !view.open.is_empty() {
            write!(notes, " Open: {}.", view.open.listed()).ok();
        }
        let not_proven: Vec<&QualifiedDoneWhen> = view
            .items
            .iter()
            .filter(|(_, confirmation)| *confirmation == Confirmation::KnownIssue)
            .map(|(item, _)| item)
            .collect();
        if !not_proven.is_empty() {
            write!(notes, " Not proven: {}.", plain(&comma_list(not_proven))).ok();
        }
        if !view.claims.is_empty() {
            write!(notes, " Claims: {}.", plain(&view.claims.join("; "))).ok();
        }
        if !view.changes.is_empty() {
            write!(notes, " Changed: {}.", plain(&view.changes.join("; "))).ok();
        }
        if let Some(risk) = view
            .review
            .as_ref()
            .filter(|risk| risk.level() == Level::Full)
        {
            let label = match risk.basis() {
                Basis::Owns => "Review estimate",
                Basis::Diff => "Review",
            };
            write!(notes, " {label}: full ({}).", plain(&risk.reasons_text())).ok();
        }
        if view.without_start {
            notes.push_str(" Started without shipit start.");
        }
        lines.extend(slice_lines(name, view, &notes));
    }
    let done: Vec<String> = goal
        .views
        .iter()
        .filter(|view| view.state == State::Shipped)
        .map(|view| match &view.merge_note {
            Some(note) => format!("{} (merge not matched: {})", named(view), plain(note)),
            None => named(view),
        })
        .collect();
    if !done.is_empty() {
        lines.push(format!("shipped ({name}): {}", comma_list(done)));
    }
    if goal.unfinished.is_empty() {
        let release = Next(vec![
            Part::Lead(format!("shipit complete {name} (a dry run)")),
            Part::Owner(OwnerAct::Release(name.clone())),
        ]);
        lines.push(format!("goal {name} is shipped. Next: {release}"));
    } else if goal
        .views
        .iter()
        .all(|view| view.state == State::Shipped || view.state == State::Split)
    {
        // A hand-made loop of splits, or a split slice with a shipped entry of its own, names
        // nobody in its line; the goal then says what keeps it open, as `shipit complete` does.
        lines.push(not_complete_text(name, &goal.unfinished));
    }
}

const NO_GOAL: &str =
    "no goal in the store. Next: main lead: write the goal with the owner (skill shipit-roadmap)";

// A goal whose repository is gone or not recorded is still this repository's goal: its away line
// says what to do, and no goal is to be written.
pub(crate) fn render(
    shown: &[&GoalView],
    others: &[String],
    away: &[String],
    (started, cap): (u64, u64),
) -> Vec<String> {
    render_with(shown, others, away, |open| header(open, started, cap))
}

pub(crate) fn render_with(
    shown: &[&GoalView],
    others: &[String],
    away: &[String],
    head: impl FnOnce(Counts) -> String,
) -> Vec<String> {
    let open = shown
        .iter()
        .fold(Counts::default(), |all, goal| all.sum(goal.open()));
    let mut lines = vec![head(open)];
    if shown.is_empty() && away.is_empty() {
        lines.push(NO_GOAL.to_owned());
    }
    for goal in shown {
        goal_lines(goal, &mut lines);
    }
    lines.extend(others.iter().cloned());
    lines.extend(away.iter().cloned());
    lines
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use std::collections::BTreeMap;

    use toml::Value;

    use super::*;
    use crate::pure::next_command::command_of;
    use crate::pure::rank::parse_worker;
    use crate::pure::review::ReceiptKind;
    use crate::pure::testing::{name as branch_name, oid, setup_with};

    const MODELS: [&str; 4] = ["haiku", "sonnet", "opus", "fable"];
    const EFFORTS: [&str; 3] = ["low", "medium", "high"];

    fn name(text: &str) -> SliceName {
        SliceName::parse(text).expect("a slice name")
    }

    fn id(text: &str) -> QualifiedDoneWhen {
        QualifiedDoneWhen::parse(text).expect("a done-when id")
    }

    fn goal() -> GoalName {
        GoalName::parse("demo").expect("a goal name")
    }

    fn finding(id: &str, class: Class) -> Stored {
        Stored {
            id: id.to_owned(),
            is_question: class == Class::MustAnswer,
            class,
            proof: None,
            text: "text".to_owned(),
        }
    }

    // A receipt that counts for `key`: a fable review of sonnet work (above every role).
    fn counting(key: &str) -> ReceiptView {
        ReceiptView {
            key: key.to_owned(),
            result: Outcome::Approve,
            author: parse_worker("sonnet:high").expect("a worker"),
            by: parse_worker("fable:high").expect("a worker"),
            not_the_role: None,
            claimed: Claimed::default(),
            findings: Vec::new(),
        }
    }

    fn rework(key: &str, findings: Vec<Stored>) -> ReceiptView {
        ReceiptView {
            result: Outcome::Rework,
            findings,
            ..counting(key)
        }
    }

    #[derive(Debug, Clone, Copy)]
    #[expect(
        clippy::struct_excessive_bools,
        reason = "a table of independent switches"
    )]
    struct Given {
        plan_file: bool,
        plan_ok: bool,
        made: bool,
        checked: bool,
        informed: bool,
        second: bool,
        drive: bool,
        test_drive: bool,
        shipped: bool,
        full: bool,
    }

    // A checked version of 11 files is full by the default `light_max_files` of 10.
    fn diff(full: bool) -> DiffFacts {
        DiffFacts {
            names: vec![],
            files: if full { 11 } else { 1 },
            mapped: vec![],
            unreadable: vec![],
            unreadable_private: vec![],
            unread_files: vec![],
            given_base: None,
            other_base: None,
        }
    }

    fn facts(given: &Given) -> Facts {
        let work = given.made.then(|| Work {
            commit: oid('b'),
            commits: 1,
            checked: given.checked.then(|| Check::Judged(diff(given.full))),
            patch_id: Some("patch".to_owned()),
            tree: "tree".to_owned(),
            informed: given.informed.then(|| counting("patch")),
            second: given.second.then(|| counting("patch")),
            drive: given.drive.then(|| counting("tree")),
            tested: None,
            pushed: true,
            stale: None,
            stands_on: None,
        });
        let entries = if given.shipped {
            vec![Logged {
                slice: name("beta"),
                entry: Entry::ShippedMerge {
                    commit: "c".to_owned(),
                    matched: true,
                    note: None,
                },
            }]
        } else {
            Vec::new()
        };
        Facts {
            goal: goal(),
            name: name("beta"),
            place: SlicePlace::default(),
            kind: Kind::Slice {
                test_drive: given.test_drive,
            },
            after: Vec::new(),
            meets: Vec::new(),
            branch: "slice/demo/beta".to_owned(),
            plan_path: "/store/goals/demo/slices/beta/build-plan.md".to_owned(),
            plan: given.plan_file.then(|| Plan {
                key: "plan".to_owned(),
                review: given.plan_ok.then(|| counting("plan")),
            }),
            work,
            entries,
            changes: Vec::new(),
            setup: Vec::new(),
            owns: Vec::new(),
            parts: Vec::new(),
            unnamed: Vec::new(),
        }
    }

    fn judged_in(
        facts: &Facts,
        (shipped, splits): (&[SliceName], &Splits),
        proven: &[QualifiedDoneWhen],
    ) -> View {
        let setup = setup_with(&[]);
        view(
            facts,
            &Policy {
                setup: &setup,
                shipped,
                splits,
                proven,
                below: None,
            },
        )
    }

    fn on_alpha() -> Below {
        Below {
            slice: name("alpha"),
            branch: branch_name("slice/demo/alpha"),
            commit: oid('c'),
        }
    }

    // The view with its command, when the slice can be made on `below`.
    fn seen_on(facts: &Facts, below: Option<&Below>) -> View {
        let policy = Policy {
            setup: &setup_with(&[]),
            shipped: &[],
            splits: &[],
            proven: &[],
            below,
        };
        let seen = view(facts, &policy);
        let command = command_of((facts, &seen), &policy, None);
        View { command, ..seen }
    }

    fn judged_with(facts: &Facts, shipped: &[SliceName], proven: &[QualifiedDoneWhen]) -> View {
        judged_in(facts, (shipped, &[]), proven)
    }

    fn judged(facts: &Facts, shipped: &[SliceName]) -> View {
        judged_with(facts, shipped, &[])
    }

    fn src_files(count: usize) -> Vec<RepoPath> {
        (0..count)
            .filter_map(|n| RepoPath::parse(&format!("src/f{n}.rs")))
            .collect()
    }

    // One file over the default `light_max_files` of 10, so the estimate is full.
    fn full_owns() -> Vec<RepoPath> {
        src_files(11)
    }

    const fn no_lead() -> LeadFacts {
        LeadFacts {
            kind: Kind::Proof,
            waits: false,
            planned: false,
            pushed: false,
            unnamed: Vec::new(),
        }
    }

    fn given() -> impl Strategy<Value = Given> {
        (any::<[bool; 9]>(), any::<bool>()).prop_map(|(flags, shipped)| {
            let [
                plan_file,
                plan_ok,
                made,
                checked,
                informed,
                second,
                drive,
                test_drive,
                full,
            ] = flags;
            Given {
                plan_file,
                plan_ok: plan_ok && plan_file,
                made,
                checked: checked && made,
                informed: informed && made,
                second: second && made,
                drive: drive && made,
                test_drive,
                shipped,
                full,
            }
        })
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_proof_step_line_names_the_next_step_in_a_few_words(
            step_name in "[a-z][a-z0-9-]{0,8}",
            alpha_shipped in any::<bool>(),
            step_shipped in any::<bool>(),
        ) {
            prop_assume!(step_name != "roadmap" && step_name != "alpha");
            let given = Given {
                plan_file: false,
                plan_ok: false,
                made: false,
                checked: false,
                informed: false,
                second: false,
                drive: false,
                test_drive: false,
                shipped: step_shipped,
                full: false,
            };
            let mut step = facts(&given);
            step.name = name(&step_name);
            step.kind = Kind::Proof;
            step.after = vec![name("alpha")];
            let shipped = if alpha_shipped { vec![name("alpha")] } else { Vec::new() };
            let expected = if step_shipped {
                "nothing".to_owned()
            } else if alpha_shipped {
                format!(
                    "lead: show it as the roadmap says, then shipit log {step_name} shipped --note <evidence> --goal demo"
                )
            } else {
                "wait for alpha to ship".to_owned()
            };
            prop_assert_eq!(judged(&step, &shipped).next.to_string(), expected);
        }

        #[test]
        fn a_slice_that_can_be_made_on_another_waits_for_nothing(drawn in given()) {
            let given = Given {
                made: false, checked: false, informed: false, second: false, drive: false, ..drawn
            };
            let free = facts(&given);
            let mut follows = facts(&given);
            follows.after = vec![name("alpha")];
            let (free, on) = (seen_on(&free, None), seen_on(&follows, Some(&on_alpha())));
            let made_on = if on.state == State::BuildPlanReady {
                "; it is made on slice/demo/alpha until that one is merged"
            } else {
                ""
            };
            prop_assert_eq!(on.next.to_string(), format!("{}{made_on}", free.next));
            prop_assert_eq!(&on.below, &Some(on_alpha()));
            let rest = |seen: View| format!("{:?}", View { next: Next(Vec::new()), below: None, ..seen });
            prop_assert_eq!(rest(on), rest(free));
        }

        #[test]
        fn a_slice_that_stands_on_another_waits_for_its_merge_and_then_only_moves(
            drawn in given(),
            pushed in any::<bool>(),
            shape in 0..3_u8,
            merged in any::<[bool; 2]>(),
            // A newer roadmap may no longer let it follow alpha, or let it follow one more slice.
            after in proptest::sample::subsequence(vec![name("alpha"), name("gamma")], 0..=2),
        ) {
            let halves = vec![name("alpha-a"), name("alpha-b")];
            let (parts, splits) = match shape {
                0 => (vec![name("alpha")], Vec::new()),
                1 => (halves.clone(), vec![(name("alpha"), halves)]),
                // A hand-made loop of splits never ships.
                _ => (vec![name("alpha")], vec![(name("alpha"), vec![name("alpha")])]),
            };
            let shipped: Vec<SliceName> = parts
                .iter()
                .zip(merged)
                .filter(|(_, done)| *done && shape != 2)
                .map(|(part, _)| part.clone())
                .collect();
            let left: Vec<&SliceName> = parts.iter().filter(|part| !shipped.contains(part)).collect();
            let carried = carried(&shipped, &splits);
            let look = |stands_on: Option<Below>| {
                let mut facts = facts(&Given { made: true, shipped: false, ..drawn });
                facts.after.clone_from(&after);
                facts.work = facts.work.map(|work| Work { pushed, stands_on, ..work });
                let setup = setup_with(&[]);
                let policy =
                    Policy { setup: &setup, shipped: &carried, splits: &splits, proven: &[], below: None };
                let seen = view(&facts, &policy);
                let command = command_of((&facts, &seen), &policy, None);
                (seen.state, seen.next.to_string(), command, seen.lead.waits)
            };
            let on_the_base = look(None);
            let seen = look(Some(on_alpha()));
            let complete = on_the_base.0 == State::ReadyToShip;
            let state = if complete { State::Checked } else { on_the_base.0 };
            let wanted = if left.is_empty() && state != State::Planned {
                let moves = "shipit onto-base beta --goal demo".to_owned();
                (state, format!("lead: {moves}"), Some(moves), false)
            } else if complete {
                (state, format!("wait for {} to ship", comma_list(left)), None, true)
            } else {
                on_the_base
            };
            prop_assert!(!wanted.1.contains("git push") && !wanted.1.contains("merge the pull request"));
            prop_assert_eq!(seen, wanted);
        }

        #[test]
        fn the_main_lead_knows_what_waits_is_planned_is_pushed_or_misses_an_item(
            given in given(),
            is_proof in any::<bool>(),
            alpha_shipped in any::<bool>(),
            split in any::<bool>(),
        ) {
            let mut facts = facts(&given);
            facts.after = vec![name("alpha")];
            if is_proof {
                facts.kind = Kind::Proof;
                facts.work = None;
            } else if split {
                facts.parts = vec![name("beta-a")];
                facts.unnamed = vec![id("demo:DW1")];
            }
            let shipped = if alpha_shipped { vec![name("alpha")] } else { Vec::new() };
            let seen = judged(&facts, &shipped);
            let open = !given.shipped && (is_proof || !(given.made || split));
            prop_assert_eq!(seen.lead.waits, open && !alpha_shipped);
            prop_assert!(seen.lead.waits || !seen.next.to_string().starts_with("wait for "));
            prop_assert_eq!(seen.lead.planned, given.plan_file);
            prop_assert_eq!(seen.lead.pushed, given.made && !is_proof);
            prop_assert_eq!(seen.lead.unnamed, facts.unnamed);
        }

        #[test]
        fn a_completed_goals_branches_never_count_and_give_one_line(
            refs in proptest::collection::vec((0..4_usize, 0..3_usize, any::<bool>()), 0..10),
            demo_marked in any::<bool>(),
        ) {
            const GOALS: [&str; 4] = ["demo", "gone", "old", "ghost"];
            const SLICES: [&str; 3] = ["alpha", "beta", "nowhere"];
            let mut drawn: BTreeMap<String, bool> = BTreeMap::new();
            for (g, s, local) in &refs {
                let branch = format!("slice/{}/{}", GOALS[*g], SLICES[*s]);
                *drawn.entry(branch).or_insert(false) |= *local;
            }
            let listed: Vec<Listed> = drawn
                .iter()
                .map(|(branch, local)| Listed { branch: branch.clone(), local: *local })
                .collect();
            let known = vec![(goal(), vec![name("alpha"), name("beta")])];
            let mut completed = vec![
                GoalName::parse("gone").expect("a goal name"),
                GoalName::parse("old").expect("a goal name"),
            ];
            if demo_marked {
                completed.push(goal());
            }
            let (unknown, leftovers) = sort_branches(&listed, &known, &completed);

            let expected_unknown: Vec<String> = drawn
                .keys()
                .filter_map(|branch| {
                    if branch.starts_with("slice/ghost/") {
                        Some(format!(
                            "unknown goal ghost: {branch}. Next: put its roadmap in the store, or delete the branch"
                        ))
                    } else if branch == "slice/demo/nowhere" {
                        Some(format!(
                            "unknown slice nowhere in goal demo: {branch}. Next: add it to the roadmap, or delete the branch"
                        ))
                    } else {
                        None
                    }
                })
                .collect();
            let lines: Vec<String> = unknown.iter().map(Unknown::line).collect();
            prop_assert_eq!(lines, expected_unknown);

            let old: Vec<(&String, &bool)> = drawn
                .iter()
                .filter(|(branch, _)| branch.starts_with("slice/gone/") || branch.starts_with("slice/old/"))
                .collect();
            let line = leftovers.line();
            if old.is_empty() {
                prop_assert_eq!(line, None);
            } else {
                let goals: Vec<&str> = ["gone", "old"]
                    .into_iter()
                    .filter(|g| old.iter().any(|(branch, _)| branch.starts_with(&format!("slice/{g}/"))))
                    .collect();
                let local: Vec<&str> = old
                    .iter()
                    .filter(|(_, local)| **local)
                    .map(|(branch, _)| branch.as_str())
                    .collect();
                let mut expected = format!(
                    "old slice branches of completed goals ({}): {}, not counted against the cap. Next: git fetch --prune",
                    goals.join(", "),
                    old.len()
                );
                if !local.is_empty() {
                    expected = format!("{expected}, then delete the local branches {}", local.join(", "));
                }
                prop_assert!(!expected.contains('\n'));
                prop_assert_eq!(line, Some(expected));
            }
        }

        #[test]
        fn the_state_is_the_longest_chain_that_holds(
            given in given(),
            confirmed in proptest::collection::vec(any::<bool>(), 0..4),
        ) {
            let item = |n: usize| id(&format!("demo:DW{}", n + 1));
            let mut facts = facts(&given);
            facts.owns = full_owns();
            facts.meets = (0..confirmed.len()).map(item).collect();
            let proven: Vec<QualifiedDoneWhen> = confirmed
                .iter()
                .enumerate()
                .filter(|(_, flag)| **flag)
                .map(|(n, _)| item(n))
                .collect();
            let unconfirmed: Vec<QualifiedDoneWhen> = confirmed
                .iter()
                .enumerate()
                .filter(|(_, flag)| !**flag)
                .map(|(n, _)| item(n))
                .collect();
            let ready = given.informed && (given.second || !given.full) && (!given.test_drive || given.drive);
            let expected = if given.shipped {
                State::Shipped
            } else if !given.plan_ok {
                State::Planned
            } else if !given.made {
                State::BuildPlanReady
            } else if !given.checked {
                State::Made
            } else if !ready || !unconfirmed.is_empty() {
                State::Checked
            } else {
                State::ReadyToShip
            };
            let seen = judged_with(&facts, &[], &proven);
            prop_assert_eq!(seen.state, expected);
            let listed = if given.shipped { Vec::new() } else { unconfirmed.clone() };
            prop_assert_eq!(&seen.unconfirmed, &listed);
            prop_assert_eq!(seen.items.is_empty(), given.shipped || confirmed.is_empty());
            if expected == State::Checked && ready {
                let proofs = unconfirmed.iter().map(|item| format!("proof of {item}"));
                prop_assert_eq!(seen.next.to_string(), format!("missing: {}", comma_list(proofs)));
            }
            let waits_for_drive = given.plan_ok && given.made && given.checked && given.informed
                && (given.second || !given.full) && given.test_drive && !given.drive && !given.shipped;
            if waits_for_drive {
                prop_assert_eq!(seen.next.to_string(), "missing: test drive");
            }
        }

        #[test]
        fn a_build_plan_review_is_owed_only_at_the_full_estimate(
            count in 1..=15_usize,
            risky in any::<bool>(),
            made in any::<bool>(),
            started in any::<bool>(),
            raise in 0..3_u8,
            receipt in 0..3_u8,
            plan_file in any::<bool>(),
            checked in any::<bool>(),
            full_diff in any::<bool>(),
        ) {
            let started = started && made;
            // 0: none, 1: before the start, 2: after it; with no Started entry, after is none.
            let raise = if raise == 2 && !started { 0 } else { raise };
            let mut facts = facts(&Given {
                plan_file, plan_ok: false, made, checked: checked && made,
                informed: false, second: false, drive: false, test_drive: false, shipped: false,
                full: full_diff,
            });
            facts.owns = src_files(count);
            if risky {
                facts.owns.extend(RepoPath::parse(".config/shipit.toml"));
            }
            if let Some(plan) = facts.plan.as_mut() {
                plan.review = match receipt {
                    1 => Some(counting("plan")),
                    2 => Some(rework("plan", Vec::new())),
                    _ => None,
                };
            }
            let raised = Logged { slice: name("beta"), entry: Entry::Raise { reason: "why".to_owned() } };
            let start = Logged { slice: name("beta"), entry: Entry::Started { branch: "slice/demo/beta".to_owned() } };
            facts.entries = match (started, raise) {
                (true, 1) => vec![raised, start],
                (true, 2) => vec![start, raised],
                (true, _) => vec![start],
                (false, 1) => vec![raised],
                (false, _) => Vec::new(),
            };
            let full = count > 10 || risky || (raise == 1 && (!made || started));
            let ready = plan_file && match receipt {
                1 => true,
                2 => false,
                _ => !full,
            };
            prop_assert_eq!(judged(&facts, &[]).state == State::Planned, !ready);
        }

        #[test]
        fn an_item_is_confirmed_by_the_first_source_that_holds(
            record in 0..5_usize,
            tests in 1..5_usize,
            proof in any::<bool>(),
            drive in any::<bool>(),
            known in 0..7_usize,
            text_names in any::<bool>(),
            other_goal in any::<bool>(),
        ) {
            let [coverage, flake] = ["shipit coverage -- cargo test", "nix flake check --print-build-logs"];
            let setup = setup_with(&[(
                "gate.check",
                Value::Array(vec![Value::String(coverage.to_owned()), Value::String(flake.to_owned())]),
            )]);
            let item = id(if other_goal { "other:DW1" } else { "demo:DW1" });
            let mut facts = facts(&Given {
                plan_file: true, plan_ok: true, made: true, checked: true,
                informed: true, second: true, drive: true, test_drive: true, shipped: false, full: false,
            });
            let (check, key) = match record {
                1 => (Some(coverage), "tree"),
                2 => (Some(flake), "tree"),
                3 => (Some("shipit coverage -- other"), "tree"),
                4 => (Some(coverage), "old"),
                _ => (None, "tree"),
            };
            if let Some(work) = facts.work.as_mut() {
                work.tested = check.map(|check| Tested {
                    key: key.to_owned(),
                    check: check.to_owned(),
                    items: BTreeMap::from([(item.id, tests)]),
                });
                let said = if text_names { format!("waits: {item}") } else { "waits for later".to_owned() };
                for receipt in [work.informed.as_mut(), work.second.as_mut(), work.drive.as_mut()].into_iter().flatten() {
                    receipt.findings = vec![Stored { text: said.clone(), ..finding("F1", Class::NiceToFix) }];
                }
            }
            let issue = |kind: &str, key: &str| Logged {
                slice: name("beta"),
                entry: Entry::KnownIssue {
                    kind: kind.to_owned(),
                    key: key.to_owned(),
                    finding: "F1".to_owned(),
                    reason: format!("waits: {item}"),
                    by: "opus:high".to_owned(),
                },
            };
            match known {
                1 => facts.entries.push(issue("informed-review", "patch")),
                2 => facts.entries.push(issue("plan-review", "plan")),
                3 => facts.entries.push(issue("informed-review", "old-patch")),
                4 => facts.entries.push(issue("second-opinion", "patch")),
                5 => facts.entries.push(issue("test-drive", "tree")),
                6 => facts.entries.push(issue("test-drive", "old-tree")),
                _ => {}
            }
            let proven = if proof { vec![item.clone()] } else { Vec::new() };
            let policy = Policy { setup: &setup, shipped: &[], splits: &[], proven: &proven, below: None };
            let counted = record == 1 && !other_goal;
            let expected = if counted {
                Confirmation::Tests(tests)
            } else if proof {
                Confirmation::ProofStep
            } else if drive {
                Confirmation::TestDrive
            } else if matches!(known, 1 | 4 | 5) && text_names {
                Confirmation::KnownIssue
            } else if record >= 2 && !other_goal {
                Confirmation::RecordNotCounted
            } else {
                Confirmation::Missing
            };
            prop_assert_eq!(confirmation(&item, &facts, &policy, drive), expected);
        }

        #[test]
        fn a_known_issue_names_an_item_only_as_a_whole_word(
            before in "[a-z ]{0,6}",
            after in "[a-z ]{0,6}",
            n in 1..40_u64,
            extra in proptest::option::of(0..10_u64),
            prefix in 0..3_usize,
            tail in prop::sample::select(vec!["", ":", ".", "-"]),
            own in any::<bool>(),
        ) {
            let lead = ["", "demo:", "other:"].get(prefix).copied().expect("a prefix");
            let extra_text = extra.map(|digit| digit.to_string()).unwrap_or_default();
            let text = format!("{before} {lead}DW{n}{extra_text}{tail} {after}");
            let theirs = if own { goal() } else { GoalName::parse("mine").expect("a goal name") };
            let wanted = extra.is_none() && match prefix {
                0 => own,
                1 => true,
                _ => false,
            };
            prop_assert_eq!(names(&text, &id(&format!("demo:DW{n}")), &theirs), wanted);
        }

        #[test]
        fn a_test_drive_confirms_only_a_passing_drive_on_a_marked_slice(
            pass in any::<bool>(),
            marked in any::<bool>(),
        ) {
            let mut facts = facts(&Given {
                plan_file: true, plan_ok: true, made: true, checked: true,
                informed: true, second: true, drive: true, test_drive: marked, shipped: false, full: false,
            });
            facts.meets = vec![id("demo:DW1")];
            if let Some(work) = facts.work.as_mut() {
                work.drive = Some(ReceiptView {
                    result: if pass { Outcome::Pass } else { Outcome::Findings },
                    ..counting("tree")
                });
            }
            let confirmed = judged(&facts, &[])
                .items
                .iter()
                .any(|(_, how)| *how == Confirmation::TestDrive);
            prop_assert_eq!(confirmed, pass && marked);
        }

        #[test]
        fn a_shipped_proof_step_confirms_the_items_it_meets(
            slices in any::<[bool; 2]>(),
            steps in proptest::collection::vec((any::<bool>(), 0..4_usize, 1..9_u64), 0..4),
        ) {
            let [alpha_shipped, beta_shipped] = slices;
            let bare = |shipped| Given {
                plan_file: false, plan_ok: false, made: false, checked: false,
                informed: false, second: false, drive: false, test_drive: false, shipped, full: false,
            };
            let element = |text: &str, kind: Kind, after: &[&str], meets: Vec<QualifiedDoneWhen>, shipped: bool| {
                let mut fact = facts(&bare(shipped));
                fact.name = name(text);
                fact.kind = kind;
                fact.after = after.iter().map(|each| name(each)).collect();
                fact.meets = meets;
                fact
            };
            let mut all = vec![
                element("alpha", Kind::Slice { test_drive: false }, &[], Vec::new(), alpha_shipped),
                element("beta", Kind::Slice { test_drive: false }, &[], Vec::new(), beta_shipped),
            ];
            let mut expected = Vec::new();
            for (index, (shipped, follows, number)) in steps.iter().enumerate() {
                let after: &[&str] = match follows {
                    0 => &[],
                    1 => &["alpha"],
                    2 => &["beta"],
                    _ => &["alpha", "beta"],
                };
                let meets = vec![id(&format!("demo:DW{number}"))];
                let all_shipped = after.iter().all(|each| {
                    if *each == "alpha" { alpha_shipped } else { beta_shipped }
                });
                if *shipped && all_shipped {
                    expected.extend(meets.clone());
                }
                all.push(element(
                    &format!("step{index}"),
                    Kind::Proof,
                    after,
                    meets,
                    *shipped,
                ));
            }
            let shipped: Vec<SliceName> = all
                .iter()
                .filter(|fact| is_shipped(&fact.entries))
                .map(|fact| fact.name.clone())
                .collect();
            prop_assert_eq!(proven(&all, &shipped), expected);
        }

        #[test]
        fn open_findings_are_counted_by_class(
            classes in proptest::collection::vec(0..3_usize, 0..8),
            closed_mask in proptest::collection::vec(any::<bool>(), 8),
        ) {
            let all = [Class::MustFix, Class::MustAnswer, Class::NiceToFix];
            let findings: Vec<Stored> = classes
                .iter()
                .enumerate()
                .map(|(index, class)| finding(&format!("F{}", index + 1), all.get(*class).copied().expect("a class")))
                .collect();
            let mut facts = facts(&Given {
                plan_file: true, plan_ok: true, made: true, checked: true,
                informed: true, second: true, drive: true, test_drive: false, shipped: false, full: false,
            });
            let mut review = counting("patch");
            review.findings = findings;
            let ids: Vec<String> = review.findings.iter().map(|f| f.id.clone()).collect();
            if let Some(work) = facts.work.as_mut() {
                work.informed = Some(review);
            }
            for (id, closed) in ids.iter().zip(&closed_mask) {
                if *closed {
                    facts.entries.push(Logged {
                        slice: name("beta"),
                        entry: Entry::KnownIssue {
                            kind: "informed-review".to_owned(),
                            key: "patch".to_owned(),
                            finding: id.clone(),
                            reason: "later".to_owned(),
                            by: "opus:high".to_owned(),
                        },
                    });
                }
            }
            let mut expected = Counts::default();
            for ((class, id), closed) in classes.iter().zip(&ids).zip(&closed_mask) {
                if !*closed {
                    expected.add(all.get(*class).copied().expect("a class"));
                }
                let _ = id;
            }
            let seen = judged(&facts, &[]);
            prop_assert_eq!(seen.open, expected);
            let blocking_open = expected.must_fix + expected.must_answer;
            let want = if blocking_open == 0 { State::ReadyToShip } else { State::Checked };
            prop_assert_eq!(seen.state, want);
        }

        #[test]
        fn over_the_cap_iff_started_exceeds_the_cap(started in 0..9_u64, cap in 1..9_u64) {
            prop_assert_eq!(
                header(Counts::default(), started, cap).ends_with(", over the cap"),
                started > cap
            );
        }

        #[test]
        fn started_counts_every_goal_and_status_of_one_goal_keeps_the_total(
            first in proptest::collection::vec(any::<bool>(), 0..4),
            second in proptest::collection::vec(any::<bool>(), 0..4),
            unknown in 0..3_usize,
        ) {
            let make = |flags: &[bool]| -> Vec<View> {
                flags
                    .iter()
                    .map(|started| View {
                        goal: goal(),
                        name: name("beta"),
                        place: SlicePlace::default(),
                        state: State::Planned,
                        next: Next(Vec::new()),
                        parts: Vec::new(),
                        open: Counts::default(),
                        started: *started,
                        without_start: false,
                        merge_note: None,
                        merged: None,
                        command: None,
                        claims: Vec::new(),
                        changes: Vec::new(),
                        branch: None,
                        stands_on: None,
                        below: None,
                        test_drive: false,
                        meets: Vec::new(),
                        items: Vec::new(),
                        unconfirmed: Vec::new(),
                        review: None,
                        lead: no_lead(),
                    })
                    .collect()
            };
            let (a, b) = (make(&first), make(&second));
            let every: Vec<&View> = a.iter().chain(&b).collect();
            let total = started_count(&every, unknown);
            let one: Vec<&View> = a.iter().collect();
            prop_assert_eq!(
                total,
                started_count(&one, 0) + started_count(&b.iter().collect::<Vec<_>>(), unknown)
            );
            let shown = GoalView { goal: goal(), roadmap: RoadmapReview::Reviewed(Claimed::default()), flags: Vec::new(), views: a, unfinished: Vec::new(), acts: Vec::new() };
            let lines = render(&[&shown], &[], &[], (total, 3));
            let wanted = format!("started: {total} of 3");
            prop_assert!(lines.first().is_some_and(|line| line.contains(&wanted)));
        }

        #[test]
        fn a_start_is_refused_in_the_order_of_the_rules(
            state in 0..7_usize,
            waiting in any::<bool>(),
            started in any::<bool>(),
            count in 0..6_usize,
            cap in 1..5_u64,
        ) {
            let all = [
                State::Planned,
                State::BuildPlanReady,
                State::Made,
                State::Checked,
                State::ReadyToShip,
                State::Shipped,
                State::Split,
            ];
            let state = all.get(state).copied().expect("a state");
            let parts = if state == State::Split {
                vec![name("alpha-a"), name("alpha-b")]
            } else {
                Vec::new()
            };
            let view = View {
                goal: goal(),
                name: name("beta"),
                place: SlicePlace::default(),
                state,
                next: Next(Vec::new()),
                parts,
                open: Counts::default(),
                started,
                without_start: false,
                merge_note: None,
                merged: None,
                command: None,
                claims: Vec::new(),
                changes: Vec::new(),
                branch: started.then(|| "slice/demo/beta".to_owned()),
                stands_on: None,
                below: None,
                test_drive: false,
                meets: Vec::new(),
                items: Vec::new(),
                unconfirmed: Vec::new(),
                review: None,
                lead: no_lead(),
            };
            let before = [name("alpha")];
            let waits: Vec<&SliceName> = if waiting { before.iter().collect() } else { Vec::new() };
            let goals: Vec<GoalName> = (0..count).map(|_| goal()).collect();
            let said = start_refusal(&StartFacts {
                view: &view,
                waiting: &waits,
                started_goals: &goals,
                cap,
            });
            let wanted = if state == State::Shipped {
                Some("beta is shipped".to_owned())
            } else if state == State::Split {
                Some("beta is split into alpha-a, alpha-b: start one of its parts".to_owned())
            } else if state == State::Planned {
                Some("beta is planned: its build plan needs a counting review first".to_owned())
            } else if waiting {
                Some("wait for alpha to ship".to_owned())
            } else if started {
                Some("slice/demo/beta already exists: the slice is started".to_owned())
            } else if u64::try_from(count).unwrap_or(0) >= cap {
                Some(format!("{count} slices are started and not shipped, in demo ([agents.parallel] slices = {cap}): ship one first"))
            } else {
                None
            };
            prop_assert_eq!(said, wanted);
        }
    }

    #[test]
    fn shipped_overrides_the_chain() {
        let seen = judged(
            &facts(&Given {
                plan_file: false,
                plan_ok: false,
                made: false,
                checked: false,
                informed: false,
                second: false,
                drive: false,
                test_drive: true,
                shipped: true,
                full: false,
            }),
            &[],
        );
        assert_eq!(
            (seen.state, seen.next.to_string().as_str(), seen.started),
            (State::Shipped, "nothing", false)
        );
    }

    #[test]
    fn a_check_the_private_setup_outdated_asks_for_a_new_check() {
        let mut outdated = facts(&Given {
            plan_file: true,
            plan_ok: true,
            made: true,
            checked: false,
            informed: false,
            second: false,
            drive: false,
            test_drive: false,
            shipped: false,
            full: false,
        });
        if let Some(work) = outdated.work.as_mut() {
            work.stale = Some(Stale::Setup);
        }
        let view = judged(&outdated, &[]);
        assert_eq!(view.state.to_string(), "made");
        assert_eq!(
            view.next.to_string(),
            "the private setup changed after this check: run shipit check on slice/demo/beta"
        );
    }

    #[test]
    fn the_next_step_texts() {
        let none = Given {
            plan_file: false,
            plan_ok: false,
            made: false,
            checked: false,
            informed: false,
            second: false,
            drive: false,
            test_drive: false,
            shipped: false,
            full: false,
        };
        let next =
            |given: &Given, shipped: &[SliceName]| judged(&facts(given), shipped).next.to_string();
        assert_eq!(
            next(&none, &[]),
            "planner: write the build plan at /store/goals/demo/slices/beta/build-plan.md"
        );
        let filed = Given {
            plan_file: true,
            ..none
        };
        let mut filed_full = facts(&filed);
        filed_full.owns = full_owns();
        assert_eq!(
            judged(&filed_full, &[]).next.to_string(),
            "build plan reviewer: review the build plan, then shipit receipt plan-review beta --goal demo"
        );
        let ready = Given {
            plan_ok: true,
            ..filed
        };
        assert_eq!(
            next(&ready, &[]),
            "lead: start it with shipit start beta --goal demo"
        );
        let mut waiting = facts(&ready);
        waiting.after = vec![name("alpha")];
        assert_eq!(
            judged(&waiting, &[]).next.to_string(),
            "wait for alpha to ship"
        );
        assert_eq!(
            judged(&waiting, &[name("alpha")]).next.to_string(),
            "lead: start it with shipit start beta --goal demo"
        );
        let made = Given {
            made: true,
            ..ready
        };
        assert_eq!(next(&made, &[]), "run shipit check on slice/demo/beta");
        let checked = Given {
            checked: true,
            ..made
        };
        assert_eq!(next(&checked, &[]), "missing: informed review");
        assert_eq!(
            next(
                &Given {
                    full: true,
                    ..checked
                },
                &[]
            ),
            "missing: informed review, second opinion"
        );
        let both = Given {
            informed: true,
            second: true,
            test_drive: true,
            ..checked
        };
        assert_eq!(next(&both, &[]), "missing: test drive");
        let done = Given {
            drive: true,
            ..both
        };
        assert_eq!(
            next(&done, &[]),
            "owner: merge the pull request; lead: shipit log beta shipped --merge <merge commit> --goal demo"
        );
    }

    fn verdict_note(
        slice: &str,
        (kind, finding, key): (ReceiptKind, &str, &str),
        agree: bool,
    ) -> Logged {
        let (kind, finding, key, by) = (
            kind.name().to_owned(),
            finding.to_owned(),
            key.to_owned(),
            "sonnet:high".to_owned(),
        );
        let decision = if agree {
            Decision::Agree {
                kind,
                finding,
                key,
                by,
            }
        } else {
            Decision::Dispute {
                kind,
                finding,
                key,
                by,
                reason: "why".to_owned(),
            }
        };
        Logged {
            slice: name(slice),
            entry: Entry::Decision(decision),
        }
    }

    // A checked slice whose informed review asks for fixes (round 1); `second` is asked only at full.
    fn traced_scenario(informed: Vec<Stored>, second: Option<Vec<Stored>>) -> Facts {
        let mut scenario = facts(&Given {
            plan_file: true,
            plan_ok: true,
            made: true,
            checked: true,
            informed: false,
            second: false,
            drive: false,
            test_drive: false,
            shipped: false,
            full: second.is_some(),
        });
        if let Some(work) = scenario.work.as_mut() {
            work.informed = Some(ReceiptView {
                result: Outcome::ApproveAfterFixes,
                findings: informed,
                ..counting("patch")
            });
            work.second = second.map(|findings| ReceiptView {
                result: Outcome::ApproveAfterFixes,
                findings,
                ..counting("patch")
            });
        }
        scenario.entries.push(Logged {
            slice: name("beta"),
            entry: Entry::Receipt {
                kind: "informed-review".to_owned(),
                key: "patch".to_owned(),
                tree: Some("t1".to_owned()),
                commit: None,
                result: "approve-after-fixes".to_owned(),
                findings: 1,
                author: "sonnet:high".to_owned(),
                by: "opus:high".to_owned(),
                rank: "tier".to_owned(),
            },
        });
        scenario
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_traced_finding_waits_for_the_maker_then_blocks_or_goes_to_the_owner(
            proof in prop::sample::select(vec![None, Some(Proof::Shown), Some(Proof::Traced)]),
            verdicts in proptest::collection::vec(any::<bool>(), 0..4),
            closed in any::<bool>(),
            question in any::<bool>(),
        ) {
            let informed = ReceiptKind::InformedReview;
            let class = if question { Class::MustAnswer } else { Class::MustFix };
            let one = Stored { proof, ..finding("F1", class) };
            let mut scenario = traced_scenario(vec![one], None);
            for agree in &verdicts {
                scenario.entries.push(verdict_note("beta", (informed, "F1", "patch"), *agree));
            }
            let last = verdicts.last().copied();
            scenario.entries.push(Logged {
                slice: name("beta"),
                entry: Entry::Note { text: "agree with the plan".to_owned() },
            });
            scenario.entries.push(verdict_note("beta", (informed, "F2", "patch"), !last.unwrap_or(false)));
            scenario.entries.push(verdict_note("beta", (informed, "F1", "old"), !last.unwrap_or(false)));
            scenario.entries.push(verdict_note("alpha", (informed, "F1", "patch"), !last.unwrap_or(false)));
            if closed {
                scenario.entries.push(Logged {
                    slice: name("beta"),
                    entry: Entry::Answer {
                        kind: "informed-review".to_owned(),
                        key: "patch".to_owned(),
                        finding: "F1".to_owned(),
                        text: "owner: not a bug".to_owned(),
                        by: "fable:high".to_owned(),
                    },
                });
            }
            let seen = judged(&scenario, &[]);
            if closed {
                prop_assert_eq!(seen.state, State::ReadyToShip);
            } else {
                let expected = match (proof, last) {
                    _ if question => "owner: answer informed-review F1",
                    (Some(Proof::Traced), None) => {
                        "maker: fix round 1 of 2: agree with or dispute traced informed-review F1"
                    }
                    (Some(Proof::Traced), Some(false)) => "owner: answer disputed informed-review F1",
                    (None | Some(Proof::Shown | Proof::Opinion), _) | (Some(Proof::Traced), Some(true)) => {
                        "maker: fix round 1 of 2: fix informed-review F1 or log them as known issues"
                    }
                };
                prop_assert_eq!(seen.state, State::Checked);
                prop_assert_eq!(seen.next.to_string(), expected);
            }
        }

        #[test]
        fn an_opinion_goes_to_the_owner_and_never_starts_a_fix_round(
            picks in proptest::collection::vec(0..4_usize, 1..6),
        ) {
            let made: Vec<Stored> = picks
                .iter()
                .enumerate()
                .map(|(index, pick)| {
                    let id = format!("F{}", index + 1);
                    match pick {
                        0 => Stored { proof: Some(Proof::Shown), ..finding(&id, Class::MustFix) },
                        1 => finding(&id, Class::MustAnswer),
                        2 => Stored { proof: Some(Proof::Opinion), ..finding(&id, Class::MustAnswer) },
                        _ => Stored { proof: Some(Proof::Opinion), ..finding(&id, Class::NiceToFix) },
                    }
                })
                .collect();
            let named = |wanted: &[usize]| -> Vec<String> {
                picks
                    .iter()
                    .enumerate()
                    .filter(|(_, pick)| wanted.contains(pick))
                    .map(|(index, _)| format!("informed-review F{}", index + 1))
                    .collect()
            };
            let (fix, ask) = (named(&[0]), named(&[1, 2]));
            let fixes = picks.contains(&0);
            let (result, word) = if fixes {
                (Outcome::ApproveAfterFixes, "approve-after-fixes")
            } else {
                (Outcome::Approve, "approve")
            };
            let mut scenario = traced_scenario(made, None);
            if let Some(informed) = scenario.work.as_mut().and_then(|work| work.informed.as_mut()) {
                informed.result = result;
            }
            if let Some(Logged { entry: Entry::Receipt { result, .. }, .. }) = scenario.entries.last_mut() {
                *result = word.to_owned();
            }
            let seen = judged(&scenario, &[]);
            let maker = (!fix.is_empty()).then(|| {
                format!(
                    "maker: fix round {} of 2: fix {} or log them as known issues",
                    u8::from(fixes),
                    comma_list(&fix)
                )
            });
            let owner = (!ask.is_empty()).then(|| format!("owner: answer {}", comma_list(&ask)));
            let parts: Vec<String> = [maker, owner].into_iter().flatten().collect();
            if parts.is_empty() {
                prop_assert_eq!(seen.state, State::ReadyToShip);
            } else {
                prop_assert_eq!(seen.state, State::Checked);
                prop_assert_eq!(seen.next.to_string(), parts.join("; "));
            }
        }
    }

    fn stored(id: &str, class: Class, proof: Option<Proof>) -> Stored {
        Stored {
            proof,
            ..finding(id, class)
        }
    }

    const CLASSES: [Class; 3] = [Class::MustFix, Class::MustAnswer, Class::NiceToFix];
    const PROOFS: [Option<Proof>; 4] = [
        None,
        Some(Proof::Shown),
        Some(Proof::Traced),
        Some(Proof::Opinion),
    ];

    fn owner_acts(next: &Next) -> Vec<&OwnerAct> {
        next.0
            .iter()
            .filter_map(|part| match part {
                Part::Owner(act) => Some(act),
                Part::Lead(_)
                | Part::Planner(_)
                | Part::PlanReviewer(_)
                | Part::Maker(_)
                | Part::Reviewer(_)
                | Part::Plain(_) => None,
            })
            .collect()
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_ready_slice_names_the_push_command_until_it_is_pushed(
            given in given(),
            ready in any::<bool>(),
        ) {
            let given = if ready {
                Given {
                    plan_file: true,
                    plan_ok: true,
                    made: true,
                    checked: true,
                    informed: true,
                    second: true,
                    drive: true,
                    shipped: false,
                    ..given
                }
            } else {
                given
            };
            let pushed = facts(&given);
            let mut unpushed = facts(&given);
            if let Some(work) = unpushed.work.as_mut() {
                work.pushed = false;
            }
            let (with, without) = (judged(&pushed, &[]), judged(&unpushed, &[]));
            if ready {
                prop_assert_eq!(without.state, State::ReadyToShip);
            }
            let (with_text, without_text) = (with.next.to_string(), without.next.to_string());
            if without.state == State::ReadyToShip {
                prop_assert_eq!(
                    without_text,
                    format!("lead: git push -u origin slice/demo/beta; {with_text}")
                );
            } else {
                prop_assert_eq!(without_text, with_text);
            }
        }

        #[test]
        fn the_owner_is_named_only_to_answer_confirm_or_merge(
            given in given(),
            is_proof in any::<bool>(),
            found in proptest::collection::vec((0..3_usize, 0..4_usize), 0..4),
            verdicts in proptest::collection::vec(0..3_usize, 4),
            answered in proptest::collection::vec(any::<bool>(), 4),
        ) {
            let fresh = || -> Vec<Stored> {
                found
                    .iter()
                    .enumerate()
                    .map(|(index, (class, proof))| {
                        stored(
                            &format!("F{}", index + 1),
                            CLASSES.get(*class).copied().expect("a class"),
                            PROOFS.get(*proof).copied().expect("a proof"),
                        )
                    })
                    .collect()
            };
            let mut facts = facts(&given);
            if is_proof {
                facts.kind = Kind::Proof;
            }
            if let Some(review) = facts.plan.as_mut().and_then(|plan| plan.review.as_mut()) {
                review.findings = fresh();
            }
            if let Some(work) = facts.work.as_mut() {
                for review in [work.informed.as_mut(), work.second.as_mut(), work.drive.as_mut()]
                    .into_iter()
                    .flatten()
                {
                    review.findings = fresh();
                }
            }
            for index in 0..found.len() {
                let id = format!("F{}", index + 1);
                let verdict = verdicts.get(index).copied().unwrap_or(0);
                let slots = [
                    (ReceiptKind::PlanReview, "plan"),
                    (ReceiptKind::InformedReview, "patch"),
                ];
                for (kind, key) in slots {
                    if verdict > 0 {
                        facts.entries.push(verdict_note("beta", (kind, &id, key), verdict == 1));
                    }
                    if answered.get(index).copied().unwrap_or(false) {
                        facts.entries.push(Logged {
                            slice: name("beta"),
                            entry: Entry::Answer {
                                kind: kind.name().to_owned(),
                                key: key.to_owned(),
                                finding: id.clone(),
                                text: "owner: settled".to_owned(),
                                by: "fable:high".to_owned(),
                            },
                        });
                    }
                }
            }
            let seen = judged(&facts, &[]);
            let owners = owner_acts(&seen.next);
            prop_assert!(owners.len() <= 1);
            prop_assert_eq!(seen.next.to_string().matches("owner: ").count(), owners.len());
            let allowed = match (is_proof, seen.state) {
                (
                    true,
                    _,
                )
                | (
                    false,
                    State::BuildPlanReady | State::Made | State::Shipped | State::Split,
                ) => {
                    owners.is_empty()
                }
                (false, State::ReadyToShip) => owners == [&OwnerAct::Merge],
                (false, State::Planned | State::Checked) => owners.iter().all(|act| match act {
                    OwnerAct::Answer {
                        disputed,
                        asked,
                        held,
                    } => !disputed.is_empty() || !asked.is_empty() || !held.is_empty(),
                    OwnerAct::Merge | OwnerAct::Release(_) => false,
                }),
            };
            prop_assert!(allowed, "{:?}: {}", seen.state, seen.next);
        }

        #[test]
        fn a_question_goes_to_the_owner_and_never_to_the_maker(
            on_plan in any::<bool>(),
            items in proptest::collection::vec((any::<bool>(), 0..4_usize), 1..4),
        ) {
            let slot = if on_plan { "plan-review" } else { "informed-review" };
            let fresh = || -> Vec<Stored> {
                items
                    .iter()
                    .enumerate()
                    .map(|(index, (question, proof))| {
                        let class = if *question { Class::MustAnswer } else { Class::MustFix };
                        stored(
                            &format!("F{}", index + 1),
                            class,
                            PROOFS.get(*proof).copied().expect("a proof"),
                        )
                    })
                    .collect()
            };
            let scenario = if on_plan {
                let mut planned = facts(&Given {
                    plan_file: true, plan_ok: true, made: false, checked: false,
                    informed: false, second: false, drive: false, test_drive: false,
                    shipped: false, full: false,
                });
                if let Some(plan) = planned.plan.as_mut() {
                    plan.review = Some(rework("plan", fresh()));
                }
                planned
            } else {
                traced_scenario(fresh(), None)
            };
            let seen = judged(&scenario, &[]);
            prop_assert_eq!(seen.state, if on_plan { State::Planned } else { State::Checked });
            let asked: Vec<String> = owner_acts(&seen.next)
                .into_iter()
                .flat_map(|act| match act {
                    OwnerAct::Answer { asked, .. } => asked.clone(),
                    OwnerAct::Merge | OwnerAct::Release(_) => Vec::new(),
                })
                .collect();
            let maker: Vec<&str> = seen
                .next
                .0
                .iter()
                .filter_map(|part| match part {
                    Part::Maker(text) | Part::PlanReviewer(text) => Some(text.as_str()),
                    Part::Owner(_)
                    | Part::Lead(_)
                    | Part::Planner(_)
                    | Part::Reviewer(_)
                    | Part::Plain(_) => None,
                })
                .collect();
            let maker = maker.join(" ");
            for (index, (question, proof)) in items.iter().enumerate() {
                let name = format!("{slot} F{}", index + 1);
                let to_owner = *question || PROOFS.get(*proof).copied() == Some(Some(Proof::Opinion));
                prop_assert_eq!(asked.contains(&name), to_owner, "{}", seen.next);
                prop_assert_eq!(maker.contains(&name), !to_owner, "{}", seen.next);
            }
        }
    }

    #[test]
    fn open_findings_of_every_turn_are_named_together() {
        let traced = |id: &str| Stored {
            proof: Some(Proof::Traced),
            ..finding(id, Class::MustFix)
        };
        let shown = Stored {
            proof: Some(Proof::Shown),
            ..finding("F2", Class::MustFix)
        };
        let mut scenario = traced_scenario(vec![traced("F1"), shown], Some(vec![traced("F1")]));
        scenario.entries.push(verdict_note(
            "beta",
            (ReceiptKind::InformedReview, "F1", "patch"),
            false,
        ));
        assert_eq!(
            judged(&scenario, &[]).next.to_string(),
            "maker: fix round 1 of 2: fix informed-review F2 or log them as known issues; agree with or dispute traced second-opinion F1; owner: answer disputed informed-review F1"
        );
        let mut alone = traced_scenario(vec![traced("F1")], Some(Vec::new()));
        alone.entries.push(verdict_note(
            "beta",
            (ReceiptKind::InformedReview, "F1", "patch"),
            false,
        ));
        assert_eq!(
            judged(&alone, &[]).next.to_string(),
            "owner: answer disputed informed-review F1"
        );
    }

    #[test]
    fn a_fix_round_and_the_limit() {
        let mut blocked = facts(&Given {
            plan_file: true,
            plan_ok: true,
            made: true,
            checked: true,
            informed: false,
            second: true,
            drive: false,
            test_drive: false,
            shipped: false,
            full: false,
        });
        if let Some(work) = blocked.work.as_mut() {
            work.informed = Some(ReceiptView {
                result: Outcome::ApproveAfterFixes,
                ..rework(
                    "patch",
                    vec![
                        finding("F1", Class::MustFix),
                        finding("F2", Class::MustAnswer),
                    ],
                )
            });
        }
        let receipt = |tree: &str| Logged {
            slice: name("beta"),
            entry: Entry::Receipt {
                kind: "informed-review".to_owned(),
                key: "patch".to_owned(),
                tree: Some(tree.to_owned()),
                commit: None,
                result: "rework".to_owned(),
                findings: 2,
                author: "sonnet:high".to_owned(),
                by: "opus:high".to_owned(),
                rank: "tier".to_owned(),
            },
        };
        blocked.entries.push(receipt("t1"));
        assert_eq!(
            judged(&blocked, &[]).next.to_string(),
            "maker: fix round 1 of 2: fix informed-review F1 or log them as known issues; owner: answer informed-review F2"
        );
        blocked.entries.push(receipt("t2"));
        assert_eq!(
            judged(&blocked, &[]).next.to_string(),
            "maker: fix round 2 of 2: fix informed-review F1 or log them as known issues; owner: answer informed-review F2"
        );
        blocked.entries.push(receipt("t3"));
        assert_eq!(
            judged(&blocked, &[]).next.to_string(),
            "reviewer: fix-round limit (2) reached: say whether informed-review F1 (fable:high) may wait as known issues; owner: answer informed-review F2"
        );
    }

    const KIND_LIST: [ReceiptKind; 4] = [
        ReceiptKind::PlanReview,
        ReceiptKind::InformedReview,
        ReceiptKind::SecondOpinion,
        ReceiptKind::TestDrive,
    ];

    fn no_wait_note(kind: ReceiptKind, finding: &str) -> Logged {
        Logged {
            slice: name("beta"),
            entry: Entry::Decision(Decision::NoWait {
                kind: kind.name().to_owned(),
                finding: finding.to_owned(),
                key: "patch".to_owned(),
                by: "opus:high".to_owned(),
                reason: "breaks the build".to_owned(),
            }),
        }
    }

    // One reviewer's receipt for the checked version, with the notes its findings draw.
    fn drawn_review(
        (kind, by, rework): (ReceiptKind, &str, bool),
        drawn: &[(usize, usize, usize, bool)],
    ) -> (ReceiptView, Vec<Logged>) {
        let mut notes = Vec::new();
        let mut findings = Vec::new();
        for (index, (class, proof, verdict, no_wait)) in drawn.iter().enumerate() {
            let id = format!("F{}", index + 1);
            findings.push(stored(
                &id,
                CLASSES.get(*class).copied().expect("a class"),
                PROOFS.get(*proof).copied().expect("a proof"),
            ));
            if *verdict > 0 {
                notes.push(verdict_note("beta", (kind, &id, "patch"), *verdict == 1));
            }
            if *no_wait {
                notes.push(no_wait_note(kind, &id));
            }
        }
        let view = ReceiptView {
            result: if rework {
                Outcome::Rework
            } else {
                Outcome::ApproveAfterFixes
            },
            by: parse_worker(by).expect("a worker"),
            findings,
            ..counting("patch")
        };
        (view, notes)
    }

    // The oracle of one receipt: what the reviewer, the maker and the owner are asked, in order.
    #[derive(Default)]
    struct Expected {
        reviewer: Vec<String>,
        maker: Vec<String>,
        held: Vec<String>,
    }

    fn expect_review(
        (kind, by, rework): (ReceiptKind, &str, bool),
        drawn: &[(usize, usize, usize, bool)],
        past: bool,
        out: &mut Expected,
    ) {
        if past && rework {
            out.held.push(format!("{} rework", kind.name()));
        }
        for (index, (class, proof, verdict, no_wait)) in drawn.iter().enumerate() {
            let label = format!("{} F{}", kind.name(), index + 1);
            let (class, proof) = (
                CLASSES.get(*class).copied().expect("a class"),
                PROOFS.get(*proof).copied().expect("a proof"),
            );
            let asked = class == Class::MustAnswer || proof == Some(Proof::Opinion);
            let disputed = proof == Some(Proof::Traced) && *verdict == 2;
            if class != Class::MustFix || asked {
                continue;
            }
            if *no_wait {
                out.held.push(label);
            } else if !disputed && !past {
                out.maker.push(label);
            } else if !disputed && !rework {
                out.reviewer.push(format!("{label} ({by})"));
            }
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn past_the_fix_round_limit_each_open_must_fix_names_its_reviewer(
            rounds in 0..5_u8,
            informed_rework in any::<bool>(),
            second_rework in any::<bool>(),
            informed in proptest::collection::vec((0..3_usize, 0..4_usize, 0..3_usize, any::<bool>()), 1..3),
            second in proptest::collection::vec((0..3_usize, 0..4_usize, 0..3_usize, any::<bool>()), 1..3),
        ) {
            let mut scenario = facts(&Given {
                plan_file: true, plan_ok: true, made: true, checked: true,
                informed: false, second: false, drive: false, test_drive: false,
                shipped: false, full: true,
            });
            let reviews = [
                ((ReceiptKind::InformedReview, "opus:high", informed_rework), &informed),
                ((ReceiptKind::SecondOpinion, "fable:high", second_rework), &second),
            ];
            let [(first, first_notes), (other, other_notes)] =
                reviews.map(|(who, drawn)| drawn_review(who, drawn));
            if let Some(work) = scenario.work.as_mut() {
                work.informed = Some(first);
                work.second = Some(other);
            }
            scenario.entries.extend(first_notes.into_iter().chain(other_notes));
            for round in 1..=rounds {
                scenario.entries.push(Logged {
                    slice: name("beta"),
                    entry: Entry::Receipt {
                        kind: "informed-review".to_owned(),
                        key: "patch".to_owned(),
                        tree: Some(format!("t{round}")),
                        commit: None,
                        result: "rework".to_owned(),
                        findings: 2,
                        author: "sonnet:high".to_owned(),
                        by: "opus:high".to_owned(),
                        rank: "tier".to_owned(),
                    },
                });
            }
            let past = rounds > 2;
            let mut expected = Expected::default();
            for (who, drawn) in reviews {
                expect_review(who, drawn, past, &mut expected);
            }
            let seen = judged(&scenario, &[]);
            let owed = reviews
                .iter()
                .any(|((_, _, rework), drawn)| *rework || drawn.iter().any(|(class, ..)| *class != 2));
            prop_assert_eq!(seen.state == State::Checked, owed);
            let line = seen.next.to_string();
            prop_assume!(owed);
            prop_assert!(!line.contains("lead:"), "{line}");
            if past {
                prop_assert!(!line.contains("maker:"), "{line}");
            }
            let said = format!(
                "reviewer: fix-round limit (2) reached: say whether {} may wait as known issues",
                expected.reviewer.join(", ")
            );
            prop_assert_eq!(line.contains(&said), !expected.reviewer.is_empty(), "{}", line);
            prop_assert_eq!(line.contains("reviewer:"), !expected.reviewer.is_empty(), "{}", line);
            if !expected.held.is_empty() {
                let held = format!("decide {}", expected.held.join(", "));
                prop_assert!(line.contains(&held), "{held} in {line}");
            }
        }

        #[test]
        fn only_a_typed_no_wait_of_that_receipt_and_finding_holds(
            kind in proptest::sample::select(KIND_LIST.to_vec()),
            number in 1..4_u32,
            typed in any::<bool>(),
        ) {
            let id = format!("F{number}");
            let held = if typed {
                no_wait_note(kind, &id)
            } else {
                Logged {
                    slice: name("beta"),
                    entry: Entry::Note {
                        text: format!("no-wait: {} {id} at patch by opus:high: breaks the build", kind.name()),
                    },
                }
            };
            let said = |kind: &ReceiptKind, key: &str, id: &str| {
                said_no_wait(std::slice::from_ref(&held), &name("beta"), kind.name(), key, id)
            };
            prop_assert_eq!(said(&kind, "patch", &id), typed);
            prop_assert!(!said(&kind, "other", &id));
            prop_assert!(!said(&kind, "patch", "F9"));
        }
    }

    #[test]
    fn a_claimed_author_shows_in_the_line() {
        let mut claimed = facts(&Given {
            plan_file: true,
            plan_ok: true,
            made: true,
            checked: true,
            informed: true,
            second: true,
            drive: false,
            test_drive: false,
            shipped: false,
            full: false,
        });
        if let Some(work) = claimed.work.as_mut()
            && let Some(review) = work.informed.as_mut()
        {
            review.not_the_role = Some("maker");
        }
        let seen = judged(&claimed, &[]);
        assert_eq!(
            seen.claims,
            ["informed-review author is not the setup's maker"]
        );
        let shown = GoalView {
            goal: goal(),
            roadmap: RoadmapReview::Reviewed(Claimed::default()),
            flags: Vec::new(),
            views: vec![seen],
            unfinished: vec![Open::NotShipped(name("beta"))],
            acts: Vec::new(),
        };
        let lines = render(&[&shown], &[], &[], (1, 3));
        assert!(
            lines.iter().any(|line| {
                line.ends_with(
            "Claims: informed-review author is not the setup's maker. Started without shipit start."
        )
            }),
            "{lines:?}"
        );
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_claimed_model_shows_in_the_status_line(
            slot in 0..4_usize,
            author in any::<bool>(),
            by in any::<bool>(),
        ) {
            let claimed = Claimed { author, by };
            let mut facts = facts(&Given {
                plan_file: true,
                plan_ok: true,
                made: true,
                checked: true,
                informed: true,
                second: true,
                drive: true,
                test_drive: true,
                shipped: false,
                full: false,
            });
            let plan = facts.plan.as_mut().and_then(|plan| plan.review.as_mut());
            let (kind, receipt) = match (slot, facts.work.as_mut()) {
                (0, _) => ("plan-review", plan),
                (1, Some(work)) => ("informed-review", work.informed.as_mut()),
                (2, Some(work)) => ("second-opinion", work.second.as_mut()),
                (_, Some(work)) => ("test-drive", work.drive.as_mut()),
                (_, None) => ("none", None),
            };
            if let Some(receipt) = receipt {
                receipt.claimed = claimed;
            }
            let shown = GoalView {
                goal: goal(),
                roadmap: roadmap_review(
                    Some(&ReceiptView { claimed, ..counting("now") }),
                    &setup_with(&[]),
                    "now",
                ),
                flags: Vec::new(),
                views: vec![judged(&facts, &[])],
                unfinished: vec![Open::NotShipped(name("beta"))],
                acts: Vec::new(),
            };
            let lines = render(&[&shown], &[], &[], (1, 3));
            let line = lines.iter().find(|line| line.starts_with("demo/beta:")).cloned().unwrap_or_default();
            let head = lines.get(1).cloned().unwrap_or_default();
            if let Some(who) = claimed.who() {
                prop_assert!(line.contains(&format!(" Claims: {kind} claimed: {who}.")), "{line}");
                prop_assert_eq!(head, format!("goal demo: roadmap reviewed (claimed: {who})"));
            } else {
                prop_assert!(!line.contains("Claims:"), "{line}");
                prop_assert_eq!(head, "goal demo: roadmap reviewed".to_owned());
            }
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_slice_line_names_a_repository_exactly_when_the_goal_has_several(
            given in given(),
            several in any::<bool>(),
            away in any::<bool>(),
            merged in any::<bool>(),
        ) {
            let lines = |place: SlicePlace| {
                let mut facts = facts(&given);
                facts.place = place;
                let mut seen = judged(&facts, &[]);
                seen.merged = (merged && seen.started).then(|| "1a2b".to_owned());
                seen.command = seen.started.then(|| "the command".to_owned());
                let mut lines = Vec::new();
                goal_lines(
                    &GoalView {
                        goal: goal(),
                        roadmap: RoadmapReview::Missing,
                        flags: Vec::new(),
                        views: vec![seen],
                        unfinished: vec![Open::NotShipped(name("beta"))],
                        acts: Vec::new(),
                    },
                    &mut lines,
                );
                lines
            };
            let placed = lines(SlicePlace {
                repo: several.then(|| "frontend".to_owned()),
                top: PathBuf::new(),
                folder: away.then(|| Folder {
                    worktree: "frontend/wt".to_owned(),
                    top: "frontend".to_owned(),
                }),
            });
            let mut wanted: Vec<String> = lines(SlicePlace::default())
                .into_iter()
                .map(|line| {
                    let named = ["demo/beta", "shipped (demo): beta"]
                        .into_iter()
                        .find(|start| several && line.starts_with(start));
                    named.map_or(line.clone(), |start| {
                        line.replacen(start, &format!("{start} (frontend)"), 1)
                    })
                })
                .collect();
            if away && given.made && !given.shipped && !merged {
                wanted.insert(2, "  worktree: frontend/wt".to_owned());
            }
            prop_assert_eq!(placed, wanted);
        }
    }

    #[test]
    fn the_lines_of_a_goal() {
        let mut view = judged(
            &facts(&Given {
                plan_file: true,
                plan_ok: true,
                made: true,
                checked: false,
                informed: false,
                second: false,
                drive: false,
                test_drive: false,
                shipped: false,
                full: false,
            }),
            &[],
        );
        view.open = Counts {
            must_fix: 1,
            must_answer: 0,
            nice_to_fix: 2,
        };
        view.without_start = true;
        view.changes = vec!["goal v1 -> v3 since start: DW2 reworded, DW3 removed".to_owned()];
        let owns = [RepoPath::parse("src/a.rs").expect("a path")];
        let risky: toml::Table = toml::from_str("full_paths = [\"src/\"]").expect("a table");
        view.review = Some(estimate(
            &setup_with(&[("review", Value::Table(risky))]),
            &owns,
            &[],
        ));
        let mut checked = facts(&Given {
            plan_file: true,
            plan_ok: true,
            made: true,
            checked: true,
            informed: false,
            second: false,
            drive: false,
            test_drive: false,
            shipped: false,
            full: false,
        });
        checked.name = name("gamma");
        if let Some(work) = checked.work.as_mut() {
            work.checked = Some(Check::Judged(DiffFacts {
                names: vec!["Cargo.lock".to_owned()],
                ..diff(false)
            }));
        }
        let mut gamma = judged(&checked, &[]);
        gamma.without_start = false;
        let gamma_line = "demo/gamma: checked. Next: missing: informed review, second opinion. Review: full (lock file Cargo.lock).";
        let mut shown = GoalView {
            goal: goal(),
            roadmap: RoadmapReview::Missing,
            flags: vec!["goal v3: stored by hand, not recorded".to_owned()],
            views: vec![view, gamma],
            unfinished: vec![
                Open::NotShipped(name("beta")),
                Open::NotShipped(name("gamma")),
            ],
            acts: vec![
                LeadAct::ReviewRoadmap(goal()),
                LeadAct::Ask(".shipit/td/beta/question.md".to_owned()),
            ],
        };
        let head = [
            "open findings: must fix 1, must answer 0, nice to fix 2 · started: 1 of 3",
            "goal demo: roadmap needs a review (shipit receipt plan-review roadmap --goal demo). goal v3: stored by hand, not recorded.",
            "  main lead: shipit receipt plan-review roadmap --author <model>:<effort> --from <file> --goal demo; ask the owner: .shipit/td/beta/question.md",
        ];
        let line = "demo/beta: made. Next: run shipit check on slice/demo/beta. Open: must fix 1, nice to fix 2. Changed: goal v1 -> v3 since start: DW2 reworded, DW3 removed.";
        assert_eq!(
            render(&[&shown], &[], &[], (1, 3)),
            [
                head[0].to_owned(),
                head[1].to_owned(),
                head[2].to_owned(),
                format!(
                    "{line} Review estimate: full (risky path src/a.rs). Started without shipit start."
                ),
                gamma_line.to_owned(),
            ]
        );
        if let Some(view) = shown.views.first_mut() {
            view.review = Some(estimate(&setup_with(&[]), &owns, &[]));
        }
        assert_eq!(
            render(&[&shown], &[], &[], (1, 3)),
            [
                head[0].to_owned(),
                head[1].to_owned(),
                head[2].to_owned(),
                format!("{line} Started without shipit start."),
                gamma_line.to_owned(),
            ]
        );
    }

    #[test]
    fn a_goal_with_nothing_left_to_work_on_says_why_it_is_not_complete() {
        let stuck = GoalView {
            goal: goal(),
            roadmap: RoadmapReview::Reviewed(Claimed::default()),
            flags: Vec::new(),
            views: vec![judged(
                &facts(&Given {
                    plan_file: false,
                    plan_ok: false,
                    made: false,
                    checked: false,
                    informed: false,
                    second: false,
                    drive: false,
                    test_drive: false,
                    shipped: true,
                    full: false,
                }),
                &[],
            )],
            unfinished: vec![Open::NotShipped(name("x")), Open::NotShipped(name("y"))],
            acts: Vec::new(),
        };
        assert_eq!(
            render(&[&stuck], &[], &[], (0, 3))
                .last()
                .map(String::as_str),
            Some("goal demo is not complete: x, y not shipped")
        );
    }

    #[test]
    fn a_shipped_goal_names_the_lead_then_the_owner() {
        let done = GoalView {
            goal: goal(),
            roadmap: RoadmapReview::Reviewed(Claimed::default()),
            flags: Vec::new(),
            views: vec![judged(
                &facts(&Given {
                    plan_file: false,
                    plan_ok: false,
                    made: false,
                    checked: false,
                    informed: false,
                    second: false,
                    drive: false,
                    test_drive: false,
                    shipped: true,
                    full: false,
                }),
                &[],
            )],
            unfinished: Vec::new(),
            acts: Vec::new(),
        };
        assert_eq!(
            render(&[&done], &[], &[], (0, 3))
                .last()
                .map(String::as_str),
            Some(
                "goal demo is shipped. Next: lead: shipit complete demo (a dry run); owner: shipit complete demo --confirm"
            )
        );
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn the_roadmap_head_says_why_a_review_does_not_count(
            has_receipt in any::<bool>(),
            same_key in any::<bool>(),
            result in proptest::sample::select(vec![
                Outcome::Approve,
                Outcome::ApproveAfterFixes,
                Outcome::Rework,
            ]),
            author in (0..MODELS.len(), 0..EFFORTS.len()),
            by in (0..MODELS.len(), 0..EFFORTS.len()),
        ) {
            let worker = |(model, effort): (usize, usize)| {
                parse_worker(&format!(
                    "{}:{}",
                    MODELS.get(model).copied().unwrap_or("haiku"),
                    EFFORTS.get(effort).copied().unwrap_or("low")
                ))
                .expect("a worker")
            };
            let (author_worker, by_worker) = (worker(author), worker(by));
            let receipt = ReceiptView {
                result,
                author: author_worker.clone(),
                by: by_worker.clone(),
                ..counting(if same_key { "now" } else { "before" })
            };
            let policy = setup_with(&[]);
            let found = roadmap_review(has_receipt.then_some(&receipt), &policy, "now");
            let (expected, head) = if !has_receipt || !same_key {
                (
                    RoadmapReview::Missing,
                    "goal demo: roadmap needs a review (shipit receipt plan-review roadmap --goal demo)".to_owned(),
                )
            } else if by.0 < author.0 {
                let why = format!(
                    "{by_worker} ranks below its author {author_worker} in the setup's order: use {} or a model above it",
                    author_worker.model
                );
                (
                    RoadmapReview::Below(why.clone()),
                    format!("goal demo: roadmap review does not count: {why}"),
                )
            } else if result == Outcome::Rework {
                (
                    RoadmapReview::NotApproved(Outcome::Rework),
                    "goal demo: roadmap review says rework: store a new roadmap version, then review it".to_owned(),
                )
            } else {
                (RoadmapReview::Reviewed(Claimed::default()), "goal demo: roadmap reviewed".to_owned())
            };
            prop_assert_eq!(&found, &expected);
            let shown = GoalView {
                goal: goal(),
                roadmap: found,
                flags: Vec::new(),
                views: Vec::new(),
                unfinished: Vec::new(),
                acts: Vec::new(),
            };
            let lines = render(&[&shown], &[], &[], (0, 3));
            prop_assert_eq!(lines.get(1), Some(&head));
        }

        #[test]
        fn a_second_opinion_done_at_light_still_blocks(
            class in proptest::sample::select(vec![Class::MustFix, Class::MustAnswer, Class::NiceToFix]),
            rework_result in any::<bool>(),
        ) {
            let mut facts = facts(&Given {
                plan_file: true,
                plan_ok: true,
                made: true,
                checked: true,
                informed: true,
                second: false,
                drive: false,
                test_drive: false,
                shipped: false,
                full: false,
            });
            if let Some(work) = facts.work.as_mut() {
                let found = vec![finding("F1", class)];
                work.second = Some(if rework_result {
                    rework("patch", found)
                } else {
                    ReceiptView { findings: found, ..counting("patch") }
                });
            }
            let seen = judged(&facts, &[]);
            if class == Class::NiceToFix && !rework_result {
                prop_assert_eq!(seen.state, State::ReadyToShip);
            } else {
                prop_assert_eq!(seen.state, State::Checked);
                let named = if class == Class::NiceToFix { "second-opinion" } else { "second-opinion F1" };
                let line = seen.next.to_string();
                prop_assert!(line.contains(named), "{line}");
            }
        }

        #[test]
        fn raises_are_read_from_the_slice_entries(
            mixed in proptest::collection::vec((0_u8..3, "[a-z ]{1,8}"), 0..8),
            checked in any::<bool>(),
        ) {
            let mut facts = facts(&Given {
                plan_file: true,
                plan_ok: true,
                made: true,
                checked,
                informed: true,
                second: false,
                drive: false,
                test_drive: false,
                shipped: false,
                full: false,
            });
            let raises: Vec<&String> = mixed
                .iter()
                .filter(|(kind, _)| *kind == 0)
                .map(|(_, text)| text)
                .take(3)
                .collect();
            let mut left = 3_usize;
            for (kind, text) in &mixed {
                let entry = match kind {
                    0 if left > 0 => {
                        left -= 1;
                        Entry::Raise { reason: text.clone() }
                    }
                    0 => continue,
                    1 => Entry::Note { text: text.clone() },
                    _ => Entry::Receipt {
                        kind: "informed-review".to_owned(),
                        key: "patch".to_owned(),
                        tree: Some("tree".to_owned()),
                        commit: None,
                        result: "approve".to_owned(),
                        findings: 0,
                        author: "sonnet:high".to_owned(),
                        by: "opus:high".to_owned(),
                        rank: "tier".to_owned(),
                    },
                };
                facts.entries.push(Logged { slice: name("beta"), entry });
            }
            let seen = judged(&facts, &[]);
            let shown = serde_json::to_value(&seen.review).expect("json");
            let reasons: Vec<String> = shown["reasons"]
                .as_array()
                .expect("reasons")
                .iter()
                .filter_map(|reason| reason.as_str().map(str::to_owned))
                .collect();
            let wanted: Vec<String> = raises.iter().map(|text| format!("raised: {text}")).collect();
            prop_assert_eq!(reasons, wanted);
            prop_assert_eq!(&shown["level"], if raises.is_empty() { "light" } else { "full" });
        }
    }
    // Two tops, each split into up to three children, each of those into up to two: the pairs are
    // (name, parts) of every split slice, and `all` holds every name.
    fn split_tree(
        shape: &[(usize, Vec<usize>)],
    ) -> (Vec<(SliceName, Vec<SliceName>)>, Vec<SliceName>) {
        let mut splits = Vec::new();
        let mut all = Vec::new();
        for (top, (children, grand)) in shape.iter().enumerate() {
            let top_name = format!("t{top}");
            all.push(name(&top_name));
            let kids: Vec<String> = (0..*children)
                .map(|kid| format!("{top_name}c{kid}"))
                .collect();
            for (index, kid) in kids.iter().enumerate() {
                all.push(name(kid));
                let count = grand.get(index).copied().unwrap_or(0);
                let leaves: Vec<String> = (0..count).map(|leaf| format!("{kid}g{leaf}")).collect();
                all.extend(leaves.iter().map(|leaf| name(leaf)));
                if !leaves.is_empty() {
                    splits.push((name(kid), leaves.iter().map(|leaf| name(leaf)).collect()));
                }
            }
            if !kids.is_empty() {
                splits.push((name(&top_name), kids.iter().map(|kid| name(kid)).collect()));
            }
        }
        (splits, all)
    }

    fn carried_by_the_book(
        of: &SliceName,
        shipped: &[SliceName],
        splits: &[(SliceName, Vec<SliceName>)],
    ) -> bool {
        shipped.contains(of)
            || splits.iter().any(|(split, parts)| {
                split == of
                    && parts
                        .iter()
                        .all(|part| carried_by_the_book(part, shipped, splits))
            })
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_split_slice_counts_as_shipped_once_all_its_parts_have(
            shape in proptest::collection::vec(
                (0..4_usize, proptest::collection::vec(0..3_usize, 3)),
                2,
            ),
            mask in proptest::collection::vec(any::<bool>(), 24),
        ) {
            let (splits, all) = split_tree(&shape);
            let shipped: Vec<SliceName> = all
                .iter()
                .zip(&mask)
                .filter(|(_, shipped)| **shipped)
                .map(|(each, _)| each.clone())
                .collect();
            let found = carried(&shipped, &splits);
            for each in &all {
                prop_assert_eq!(
                    found.contains(each),
                    carried_by_the_book(each, &shipped, &splits),
                    "{}", each
                );
            }
        }

        #[test]
        fn a_split_slice_is_closed_and_names_its_parts(
            given in given(),
            parts in 1..4_usize,
            unnamed in proptest::collection::btree_set(1..4_u64, 0..3),
        ) {
            let mut fact = facts(&given);
            fact.parts = (0..parts).map(|part| name(&format!("beta-{part}"))).collect();
            fact.unnamed = unnamed.iter().map(|n| id(&format!("demo:DW{n}"))).collect();
            let seen = judged(&fact, &[]);
            if given.shipped {
                prop_assert_eq!(seen.state, State::Shipped);
            } else {
                prop_assert_eq!(seen.state, State::Split);
                prop_assert!(!seen.started && !seen.without_start);
                prop_assert!(seen.items.is_empty() && seen.unconfirmed.is_empty());
                prop_assert!(seen.open.is_empty() && seen.review.is_none());
                prop_assert_eq!(&seen.parts, &fact.parts);
                let wanted = if unnamed.is_empty() {
                    format!("nothing: its work moved to {}", comma_list(&fact.parts))
                } else {
                    format!(
                        "planner: name {} in the meets of a part or of a slice after {} in a new \
                         roadmap version",
                        comma_list(&fact.unnamed),
                        fact.name
                    )
                };
                prop_assert_eq!(seen.next.to_string(), wanted);
            }
        }

        #[test]
        fn a_goal_is_done_iff_every_slice_below_has_shipped_and_its_parts_name_every_item(
            shape in proptest::collection::vec(
                (0..4_usize, proptest::collection::vec(0..3_usize, 3)),
                2,
            ),
            mask in proptest::collection::vec(any::<bool>(), 24),
            looped in any::<bool>(),
            unnamed in proptest::collection::vec(any::<bool>(), 24),
        ) {
            let (mut splits, mut all) = split_tree(&shape);
            if looped {
                splits.push((name("x"), vec![name("y")]));
                splits.push((name("y"), vec![name("x")]));
                all.extend([name("x"), name("y")]);
            }
            let is_split = |each: &SliceName| splits.iter().any(|(split, _)| split == each);
            let shipped: Vec<SliceName> = all
                .iter()
                .zip(&mask)
                .filter(|(each, shipped)| **shipped && !is_split(each))
                .map(|(each, _)| each.clone())
                .collect();
            let items = [id("demo:DW1")];
            let elements: Vec<(&SliceName, &[QualifiedDoneWhen])> = all
                .iter()
                .zip(unnamed.iter().chain(std::iter::repeat(&false)))
                .map(|(each, gap)| {
                    let own: &[QualifiedDoneWhen] = if *gap { &items } else { &[] };
                    (each, own)
                })
                .collect();
            let open = open_in_goal(&elements, &shipped, &splits);
            let mut wanted: Vec<SliceName> = all
                .iter()
                .filter(|each| !is_split(each) && !shipped.contains(each))
                .cloned()
                .collect();
            if looped {
                wanted.extend([name("x"), name("y")]);
            }
            let not_shipped: Vec<SliceName> = open
                .iter()
                .filter_map(|why| match why {
                    Open::NotShipped(each) => Some(each.clone()),
                    Open::Unnamed(..) => None,
                })
                .collect();
            prop_assert_eq!(&not_shipped, &wanted);
            let gaps: Vec<&SliceName> = elements
                .iter()
                .filter(|(each, own)| is_split(each) && !own.is_empty())
                .map(|(each, _)| *each)
                .collect();
            let named: Vec<&SliceName> = open
                .iter()
                .filter_map(|why| match why {
                    Open::Unnamed(each, _) => Some(each),
                    Open::NotShipped(_) => None,
                })
                .collect();
            prop_assert_eq!(&named, &gaps);
        }
    }

    #[test]
    fn a_part_never_waits_for_its_own_split_slice() {
        let splits = [
            (name("alpha"), vec![name("alpha-a"), name("alpha-b")]),
            (name("alpha-b"), vec![name("alpha-b1")]),
        ];
        let ready = Given {
            plan_file: true,
            plan_ok: true,
            made: false,
            checked: false,
            informed: false,
            second: false,
            drive: false,
            test_drive: false,
            shipped: false,
            full: false,
        };
        let next = |text: &str, after: &[&str]| {
            let mut fact = facts(&ready);
            fact.name = name(text);
            fact.after = after.iter().map(|each| name(each)).collect();
            let shipped = carried(&[], &splits);
            judged_in(&fact, (&shipped, &splits), &[]).next.to_string()
        };
        let start = |text: &str| format!("lead: start it with shipit start {text} --goal demo");
        assert_eq!(next("alpha-a", &["alpha"]), start("alpha-a"));
        assert_eq!(
            next("alpha-b", &["alpha", "alpha-a"]),
            "wait for alpha-a to ship"
        );
        assert_eq!(next("alpha-b1", &["alpha"]), start("alpha-b1"));
        assert_eq!(
            next("beta", &["alpha"]),
            "wait for alpha-a, alpha-b1 to ship"
        );
    }
}
