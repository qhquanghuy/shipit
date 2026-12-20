use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::path::Path;

use serde::Serialize;
use serde_json::Value;

use crate::commands::setup::load_setup_table;
use crate::edge::files::read_text;
use crate::edge::git::Git;
use crate::edge::records::{
    build_plan_path, coverage_record_path, exists, goal_dir, goal_text_of, kept_metrics,
    load_goals, metric_records, metrics_path, newest_roadmap, read_history, receipt_doc,
    receipt_path, runs_path, sessions_path, store_dir, transcript_bytes, used_path,
};
use crate::edge::slice_git::{
    Checked, Tip, branch_tip, changed_with_status, commits_beyond, file_hash, load_policy,
    map_paths_at, merge_base, slice_branches, tip_of,
};
use crate::edge::store::{check_receipt_path, read_json, versions};
use crate::edge::worktrees::{here, list as list_worktrees, size};
use crate::pure::base::BaseRef;
use crate::pure::branch::{parse_slice_branch, slice_branch};
use crate::pure::coverage_map::parse_map_file;
use crate::pure::failure::Failure;
use crate::pure::finding::Class;
use crate::pure::flags::{goal_flag, once, unknown_argument};
use crate::pure::goal::{GoalName, QualifiedDoneWhen};
use crate::pure::goal_pick::{element_name, element_named, which_goal};
use crate::pure::logbook::{Entry, Event, Logged, closed, fixed_notes};
use crate::pure::maker_context::{ContextSize, MakerContext, last_maker};
use crate::pure::metric::{history, outlier, read_record};
use crate::pure::receipt::Oid;
use crate::pure::review::{
    ReceiptKind, Stored, Verdict, check_base, claimed_of, latest_verdict, open_findings,
    read_receipt, stored_findings,
};
use crate::pure::risk::{DiffFacts, touched_tests};
use crate::pure::roadmap::{Element, Roadmap, SliceName, splits, unnamed_items};
use crate::pure::run_record::{
    RunLine, SessionLine, agent_transcript, last_reply, read_runs, read_sessions,
};
use crate::pure::setup::{HEAD, Setup, toml_table};
use crate::pure::state::{
    Check, Counts, Facts, GoalView, Kind, Leftovers, Plan, Policy, RoadmapReview, State, Unknown,
    View, Work, carried, is_shipped, open_in_goal, proven, render, roadmap_review, sort_branches,
    started_count, view,
};
use crate::pure::store_changes::{flag_line, flags, item_changes, span, span_line, started_at};
use crate::pure::store_path::OwnerFile;
use crate::pure::summary::{
    Answered, CheckRow, Disputed, Known, MetricLine, Row, SummaryInput, Unfixed, owner_runs,
    summary_md,
};
use crate::pure::tests_ran::{is_start_skeleton, map_path, recorded};
use crate::pure::worktrees::{place_worktree_lines, removable, removable_line};

pub(crate) use crate::edge::records::newest_goal_items;

pub(crate) const HIDDEN: bool = false;
pub(crate) const NEEDS_SETUP: bool = true;
pub(crate) const USAGE: &str = "usage: shipit status [--goal <name>] [--all] [--json] | shipit status --summary <slice> [--goal <name>]";
pub(crate) const SUMMARY: &str = "Shows each slice's state and next step, computed from receipts and the logbook, and writes nothing; with --summary it prints the pull-request summary of one slice; a stale branch of an abandoned slice counts as started until it is deleted; the branches of a completed goal do not count and give one line; it names each worktree of an ended agent and of a shipped slice, with its size and the command that removes it, under its first line; for a started slice it says whether the slice's last maker goes on or a new maker starts, from the context of the maker's last reply in its transcript, which it reads outside the repository.";
pub(crate) const EXITS: [&str; 4] = [
    "shown",
    "",
    "usage, setup, goal, roadmap or logbook error",
    "",
];

#[derive(Debug, Default)]
struct Args {
    goal: Option<GoalName>,
    all: bool,
    json: bool,
    summary: Option<String>,
}

fn parse_args(args: &[OsString]) -> Result<Args, Failure> {
    let mut parsed = Args::default();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.to_str() {
            Some("--goal") => goal_flag(&mut parsed.goal, rest.next(), USAGE)?,
            Some("--all") => parsed.all = true,
            Some("--json") => parsed.json = true,
            Some("--summary") => once(&mut parsed.summary, "--summary", rest.next(), USAGE)?,
            Some(_) | None => return Err(unknown_argument(arg, USAGE)),
        }
    }
    if parsed.summary.is_some() && (parsed.all || parsed.json) {
        return Err(Failure::usage(format!(
            "--summary does not go with --all or --json; {USAGE}"
        )));
    }
    Ok(parsed)
}

fn receipt_of(
    store: &Path,
    kind: ReceiptKind,
    key: &Oid,
) -> Option<crate::pure::review::ReceiptView> {
    read_receipt(read_json(&receipt_path(store, kind, key)).as_deref())
}

fn check_doc(common: &Path, tree: &Oid) -> Option<Value> {
    read_json(&check_receipt_path(common, tree))?
        .into_iter()
        .next()
}

// The base branch a check receipt names, with a remote part dropped: origin/main is main.
fn checked_branch(doc: &Value) -> Option<String> {
    let full = doc.get("base_ref")?.as_str()?;
    if let Some(name) = full.strip_prefix("refs/heads/") {
        return Some(name.to_owned());
    }
    let (_remote, name) = full.strip_prefix("refs/remotes/")?.split_once('/')?;
    Some(name.to_owned())
}

fn policy_branch(base_ref: &BaseRef) -> String {
    match base_ref {
        BaseRef::Local(name) | BaseRef::Origin(name) => name.to_string(),
    }
}

// The tests the coverage maps at `rev` name; a map that cannot be listed, read or parsed is
// named instead.
fn read_maps(
    git: &Git,
    rev: &OsStr,
    mapped: &mut BTreeSet<String>,
    unreadable: &mut BTreeSet<String>,
) {
    match map_paths_at(git, rev) {
        Err(_why) => {
            unreadable.insert(".shipit/coverage/".to_owned());
        }
        Ok(paths) => {
            for path in paths {
                let map = git
                    .show_file(rev, &path)
                    .and_then(|bytes| toml_table(&bytes).ok())
                    .and_then(|table| parse_map_file(&table).ok());
                match map {
                    Some(map) => mapped.extend(map.items.into_values().flat_map(|item| item.tests)),
                    None => {
                        unreadable.insert(path);
                    }
                }
            }
        }
    }
}

// What the mapped-test rule found: the tests edited or removed, the maps and the changed files
// it could not read.
struct MappedFacts {
    touched: Vec<String>,
    unreadable_maps: Vec<String>,
    unread_files: Vec<String>,
}

// The mapped tests the change edits or removes. The maps are read at the fork and at the base's
// tip, so a test mapped on the base after the fork still counts. Nothing here ends status: what
// cannot be read counts against the slice.
fn mapped_touched(
    git: &Git,
    (fork, tip, base): (&Oid, &Oid, &BaseRef),
    changed: &[(char, String)],
) -> MappedFacts {
    let edited: Vec<&str> = changed
        .iter()
        .filter(|(status, _)| *status != 'A')
        .map(|(_, path)| path.as_str())
        .collect();
    let mut found = MappedFacts {
        touched: Vec::new(),
        unreadable_maps: Vec::new(),
        unread_files: Vec::new(),
    };
    if edited.is_empty() {
        return found;
    }
    let at = OsStr::new(fork.as_str());
    let base_tip = base.full();
    let mut mapped = BTreeSet::new();
    let mut unreadable = BTreeSet::new();
    read_maps(git, at, &mut mapped, &mut unreadable);
    read_maps(git, OsStr::new(&base_tip), &mut mapped, &mut unreadable);
    found.unreadable_maps = unreadable.into_iter().collect();
    if mapped.is_empty() {
        return found;
    }
    let mut touched = BTreeSet::new();
    for path in edited {
        let Some(old) = git.show_file(at, path) else {
            found.unread_files.push(path.to_owned());
            continue;
        };
        let new = git
            .show_file(OsStr::new(tip.as_str()), path)
            .unwrap_or_default();
        touched.extend(touched_tests(
            &String::from_utf8_lossy(&old),
            &String::from_utf8_lossy(&new),
            &mapped,
        ));
    }
    found.touched = touched.into_iter().collect();
    found
}

fn diff_facts(
    git: &Git,
    common: &Path,
    base_ref: &BaseRef,
    (tip, checked): (&Tip, &Checked),
) -> Result<DiffFacts, Failure> {
    let changed = changed_with_status(git, &checked.merge_base, OsStr::new(tip.commit.as_str()))?;
    let doc = check_doc(common, &tip.tree);
    let base = doc.as_ref().and_then(check_base);
    let files = doc
        .as_ref()
        .and_then(|doc| doc.get("size")?.get("files")?.as_u64())
        .unwrap_or_else(|| u64::try_from(changed.len()).unwrap_or(u64::MAX));
    let given = doc.as_ref().and_then(|doc| doc.get("base_given")) == Some(&Value::Bool(true));
    let policy = policy_branch(base_ref);
    let branch = doc.as_ref().and_then(checked_branch);
    let other_base = match (&branch, &base) {
        (Some(branch), Some(base)) if *branch != policy => {
            Some((base.name.clone(), base_ref.to_string()))
        }
        (Some(_) | None, _) => None,
    };
    // A base given by hand that names the policy's branch (origin/main for main) changes nothing.
    let given_base = base
        .filter(|_| given && branch.as_ref() != Some(&policy))
        .map(|base| base.name);
    let found = mapped_touched(git, (&checked.merge_base, &tip.commit, base_ref), &changed);
    Ok(DiffFacts {
        names: changed.into_iter().map(|(_, path)| path).collect(),
        files,
        mapped: found.touched,
        unreadable: found.unreadable_maps,
        unread_files: found.unread_files,
        given_base,
        other_base,
    })
}

// The start's skeleton is the branch's one commit, and it changes at most the slice's own map, with no
// test named: that is not work yet. A read that fails counts as work.
fn only_the_skeleton(
    git: &Git,
    base_ref: &BaseRef,
    tip: &Oid,
    (goal, slice): (&GoalName, &SliceName),
) -> bool {
    let own = map_path(goal, slice);
    let Some(base) = git.commit_of(OsStr::new(&base_ref.full())) else {
        return false;
    };
    let Some(fork) = merge_base(git, &base, tip) else {
        return false;
    };
    let Ok(changes) = changed_with_status(git, &fork, OsStr::new(tip.as_str())) else {
        return false;
    };
    let map = git
        .show_file(OsStr::new(tip.as_str()), &own)
        .and_then(|bytes| toml_table(&bytes).ok())
        .and_then(|table| parse_map_file(&table).ok());
    is_start_skeleton(&changes, &own, map.as_ref())
}

// A shipped slice keeps its work, but its diff is never judged: status reads no diff for it.
fn work_of(
    git: &Git,
    common: &Path,
    base_ref: &BaseRef,
    (branch, shipped): (&str, bool),
    (goal, slice): (&GoalName, &SliceName),
) -> Result<Option<Work>, Failure> {
    let store = store_dir(common);
    let Some(commit) = branch_tip(git, branch) else {
        return Ok(None);
    };
    let pushed =
        git.commit_of(OsStr::new(&format!("refs/remotes/origin/{branch}"))) == Some(commit.clone());
    let beyond = commits_beyond(git, &commit, base_ref)?;
    let commits = if beyond == 1 && only_the_skeleton(git, base_ref, &commit, (goal, slice)) {
        0
    } else {
        beyond
    };
    let tip = tip_of(git, common, commit)?;
    let patch = tip
        .checked
        .as_ref()
        .and_then(|checked| checked.patch_id.clone());
    let tested = read_json(&coverage_record_path(&store, &tip.tree))
        .and_then(|docs| docs.into_iter().next())
        .and_then(|doc| recorded(&doc, goal, slice));
    let checked = match &tip.checked {
        Some(_) if shipped => Some(Check::Unjudged),
        Some(checked) => Some(Check::Judged(diff_facts(
            git,
            common,
            base_ref,
            (&tip, checked),
        )?)),
        None => None,
    };
    Ok(Some(Work {
        commits,
        checked,
        informed: patch
            .as_ref()
            .and_then(|key| receipt_of(&store, ReceiptKind::InformedReview, key)),
        second: patch
            .as_ref()
            .and_then(|key| receipt_of(&store, ReceiptKind::SecondOpinion, key)),
        drive: receipt_of(&store, ReceiptKind::TestDrive, &tip.tree),
        tested,
        pushed,
        patch_id: patch.map(|key| key.to_string()),
        tree: tip.tree.to_string(),
    }))
}

const OWNER_FILES: [OwnerFile; 2] = [OwnerFile::Goal, OwnerFile::Roadmap];

// What the goal's and roadmap's versions in the store say against the logbook: the lines of
// each version that is not recorded or was changed by hand.
fn flags_of(
    git: &Git,
    (store, goal): (&Path, &GoalName),
    history: &[Event],
    held: &[(OwnerFile, Vec<u64>)],
) -> Vec<String> {
    held.iter()
        .flat_map(|(kind, versions)| {
            let in_store: Vec<(u64, Option<Oid>)> = versions
                .iter()
                .map(|version| {
                    let path = goal_dir(store, goal).join(kind.name(*version));
                    (*version, file_hash(git, &path).ok())
                })
                .collect();
            flags(history, *kind, &in_store)
                .into_iter()
                .map(|(version, flag)| flag_line(*kind, version, flag))
                .collect::<Vec<_>>()
        })
        .collect()
}

// What changed in the goal and the roadmap since the slice started; nothing when no start is
// logged.
fn changes_of(
    (store, goal): (&Path, &GoalName),
    history: &[Event],
    held: &[(OwnerFile, Vec<u64>)],
    slice: &SliceName,
) -> Vec<String> {
    let Some(start) = started_at(history, slice) else {
        return Vec::new();
    };
    held.iter()
        .filter_map(|(kind, versions)| {
            let (from, to) = span(history, start, *kind, versions)?;
            let items = match (kind, from) {
                (OwnerFile::Goal, Some(from)) => Some(
                    goal_text_of(store, goal, from)
                        .and_then(|old| item_changes(&old, &goal_text_of(store, goal, to)?)),
                ),
                (OwnerFile::Goal, None) | (OwnerFile::Roadmap, _) => None,
            };
            Some(span_line(*kind, (from, to), items))
        })
        .collect()
}

// None when the run has no agent; a session or transcript that cannot be read gives no size.
fn maker_context(run: &RunLine, sessions: &BTreeMap<String, SessionLine>) -> Option<MakerContext> {
    let agent = run.agent.clone()?;
    let size = sessions.get(&run.session).and_then(|seen| {
        let path = agent_transcript(None, Some(&seen.transcript), &run.session, &agent)?;
        last_reply(&transcript_bytes(&path)?)
    });
    Some(MakerContext {
        agent,
        size: size.as_ref().map(ContextSize::of),
    })
}

// The facts of every element of a goal, read and not judged.
pub(crate) fn collect(
    git: &Git,
    common: &Path,
    base_ref: &BaseRef,
    (goal, roadmap): (&GoalName, &Roadmap),
) -> Result<(Vec<Facts>, Vec<String>), Failure> {
    let store = store_dir(common);
    let history = read_history(&store, goal)?;
    let logbook: Vec<Logged> = history
        .iter()
        .filter_map(|event| match event {
            Event::Logged(logged) => Some(logged.clone()),
            Event::Stored(_) => None,
        })
        .collect();
    let held: Vec<(OwnerFile, Vec<u64>)> = OWNER_FILES
        .iter()
        .map(|kind| (*kind, versions(&store, goal, *kind)))
        .collect();
    let at = (store.as_path(), goal);
    // A file that cannot be read counts as empty: no note, nothing refused.
    let runs = read_runs(&read_text(&runs_path(&store, goal)).unwrap_or_default());
    let sessions = read_sessions(&read_text(&sessions_path(&store)).unwrap_or_default());
    let mut all = Vec::new();
    for element in &roadmap.elements {
        let name = element_name(element).clone();
        let entries: Vec<Logged> = logbook
            .iter()
            .filter(|logged| logged.slice == name)
            .cloned()
            .collect();
        let branch = slice_branch(goal, &name);
        let plan_file = build_plan_path(&store, goal, &name);
        let (kind, after, meets, plan, work, owns) = match element {
            Element::Proof(proof) => (
                Kind::Proof,
                proof.after.clone(),
                proof.meets.clone(),
                None,
                None,
                Vec::new(),
            ),
            Element::Slice(slice) => {
                let plan = file_hash(git, &plan_file).ok().map(|key| Plan {
                    review: receipt_of(&store, ReceiptKind::PlanReview, &key),
                    key: key.to_string(),
                });
                (
                    Kind::Slice {
                        test_drive: slice.test_drive,
                    },
                    slice.after.clone(),
                    slice.meets.clone(),
                    plan,
                    work_of(
                        git,
                        common,
                        base_ref,
                        (&branch, is_shipped(&entries)),
                        (goal, &name),
                    )?,
                    slice.owns.clone(),
                )
            }
        };
        let (parts, unnamed) = match element {
            Element::Slice(slice) => (
                slice.split_into.clone(),
                unnamed_items(roadmap, &slice.name),
            ),
            Element::Proof(_) => (Vec::new(), Vec::new()),
        };
        let changes = changes_of(at, &history, &held, &name);
        let maker = work
            .as_ref()
            .filter(|_| !is_shipped(&entries))
            .and_then(|_| last_maker(&runs, &name))
            .and_then(|run| maker_context(run, &sessions));
        all.push(Facts {
            goal: goal.clone(),
            name,
            kind,
            after,
            meets,
            branch,
            plan_path: plan_file.display().to_string(),
            plan,
            work,
            entries,
            changes,
            owns,
            parts,
            unnamed,
            maker,
        });
    }
    Ok((all, flags_of(git, at, &history, &held)))
}

fn roadmap_review_of(git: &Git, common: &Path, policy: &Setup, goal: &GoalName) -> RoadmapReview {
    let store = store_dir(common);
    let Ok(file) = newest_roadmap(&store, goal) else {
        return RoadmapReview::NoRoadmap;
    };
    let Ok(key) = file_hash(git, &file) else {
        return RoadmapReview::Missing;
    };
    let receipt = receipt_of(&store, ReceiptKind::PlanReview, &key);
    roadmap_review(receipt.as_ref(), policy, key.as_str())
}

fn shipped_names(facts: &[Facts]) -> Vec<SliceName> {
    facts
        .iter()
        .filter(|fact| is_shipped(&fact.entries))
        .map(|fact| fact.name.clone())
        .collect()
}

// Every goal of the store, judged; the cap counts across all of them.
pub(crate) fn judge_goals(
    git: &Git,
    common: &Path,
    (policy, base_ref): (&Setup, &BaseRef),
    loaded: &[(GoalName, Roadmap)],
) -> Result<Vec<GoalView>, Failure> {
    let mut goals = Vec::new();
    for (goal, roadmap) in loaded {
        let (facts, flags) = collect(git, common, base_ref, (goal, roadmap))?;
        let splits = splits(roadmap);
        let done = shipped_names(&facts);
        let shipped = carried(&done, &splits);
        let proven = proven(&facts, &shipped);
        let elements: Vec<_> = facts
            .iter()
            .map(|fact| (&fact.name, fact.unnamed.as_slice()))
            .collect();
        let unfinished = open_in_goal(&elements, &done, &splits);
        let context = Policy {
            setup: policy,
            shipped: &shipped,
            splits: &splits,
            proven: &proven,
        };
        let views = facts.iter().map(|fact| view(fact, &context)).collect();
        goals.push(GoalView {
            goal: goal.clone(),
            roadmap: roadmap_review_of(git, common, policy, goal),
            flags,
            views,
            unfinished,
        });
    }
    Ok(goals)
}

// A worktree that cannot be listed adds no line and refuses nothing.
fn worktree_lines(git: &Git, common: &Path, shown: &[&GoalView]) -> Vec<String> {
    let Ok(listed) = list_worktrees(git) else {
        return Vec::new();
    };
    let store = store_dir(common);
    let ended: Vec<String> = shown
        .iter()
        .flat_map(|goal| read_runs(&read_text(&runs_path(&store, &goal.goal)).unwrap_or_default()))
        .filter_map(|run| run.agent)
        .collect();
    let shipped: Vec<(GoalName, SliceName)> = shown
        .iter()
        .flat_map(|goal| goal.views.iter())
        .filter(|view| view.state == State::Shipped)
        .map(|view| (view.goal.clone(), view.name.clone()))
        .collect();
    let Ok(top) = git.main_top() else {
        return Vec::new();
    };
    // Relative paths only where the permission list's form fits: status run at the top.
    let base = here().filter(|folder| *folder == top);
    removable(&listed, &top, &ended, &shipped)
        .iter()
        .map(|found| removable_line(found, base.as_deref(), size(&found.path)))
        .collect()
}

pub(crate) fn stray_branches(
    git: &Git,
    store: &Path,
    known: &[(GoalName, Roadmap)],
) -> Result<(Vec<Unknown>, Leftovers), Failure> {
    let listed = slice_branches(git)?;
    let names: Vec<(GoalName, Vec<SliceName>)> = known
        .iter()
        .map(|(goal, roadmap)| {
            let slices = roadmap.elements.iter().map(element_name).cloned().collect();
            (goal.clone(), slices)
        })
        .collect();
    let mut completed: Vec<GoalName> = listed
        .iter()
        .filter_map(|item| parse_slice_branch(&item.branch))
        .map(|(goal, _)| goal)
        .filter(|goal| exists(&metrics_path(store, goal)) || exists(&used_path(store, goal)))
        .collect();
    completed.sort();
    completed.dedup();
    Ok(sort_branches(&listed, &names, &completed))
}

// Everything the pull-request summary is made from, read and not judged.
struct Reading<'a> {
    common: &'a Path,
    fact: &'a Facts,
}

fn short(text: &str) -> String {
    text.get(..12).unwrap_or(text).to_owned()
}

fn check_row(reading: &Reading<'_>) -> Option<CheckRow> {
    let work = reading
        .fact
        .work
        .as_ref()
        .filter(|work| work.checked.is_some())?;
    let tree = Oid::parse(&work.tree)?;
    let doc = check_doc(reading.common, &tree)?;
    let size = doc.get("size")?;
    Some(CheckRow {
        tree: short(&work.tree),
        files: size.get("files")?.as_u64()?,
        cap: size.get("cap")?.as_u64()?,
        base: check_base(&doc)?.name,
    })
}

fn current_key(fact: &Facts, kind: &str) -> Option<String> {
    match kind {
        "plan-review" => fact.plan.as_ref().map(|plan| plan.key.clone()),
        "informed-review" | "second-opinion" => {
            let work = fact.work.as_ref()?;
            work.patch_id.clone()
        }
        "test-drive" => fact.work.as_ref().map(|work| work.tree.clone()),
        _ => None,
    }
}

fn counts_of(findings: &[Stored]) -> Counts {
    let mut counts = Counts::default();
    for finding in findings {
        counts.add(finding.class);
    }
    counts
}

fn rows_of(reading: &Reading<'_>) -> Vec<Row> {
    let store = store_dir(reading.common);
    let mut rows = Vec::new();
    for logged in &reading.fact.entries {
        let Entry::Receipt {
            kind,
            key,
            result,
            author,
            by,
            rank,
            ..
        } = &logged.entry
        else {
            continue;
        };
        let doc = receipt_doc(&store, kind, key);
        let flag = |name: &str| {
            let doc = doc.as_ref()?;
            doc.get(name)?.as_bool()
        };
        let not_the_role = if flag("author_is_maker") == Some(false) {
            Some("maker")
        } else if flag("author_is_planner") == Some(false) {
            Some("planner")
        } else {
            None
        };
        rows.push(Row {
            kind: kind.clone(),
            key: short(key),
            current: current_key(reading.fact, kind).as_deref() == Some(key.as_str()),
            by: by.clone(),
            author: author.clone(),
            not_the_role,
            claimed: doc.as_ref().map(claimed_of).unwrap_or_default(),
            rank: rank.clone(),
            result: result.clone(),
            counts: doc
                .as_ref()
                .and_then(stored_findings)
                .map_or_else(Counts::default, |findings| counts_of(&findings)),
        });
    }
    rows
}

fn known_issues(reading: &Reading<'_>) -> (Vec<Known>, Vec<Answered>) {
    let store = store_dir(reading.common);
    let (mut known, mut answers) = (Vec::new(), Vec::new());
    // A fixed known issue is no known issue: complete opens no issue for it either.
    let fixed = fixed_notes(&reading.fact.entries, &reading.fact.name);
    for (index, logged) in reading.fact.entries.iter().enumerate() {
        match &logged.entry {
            Entry::KnownIssue {
                kind, key, finding, ..
            } if fixed
                .iter()
                .any(|note| note.names() == (kind.as_str(), finding.as_str(), key.as_str())) => {}
            Entry::KnownIssue {
                kind,
                key,
                finding,
                reason,
                by,
            } => {
                let found = receipt_doc(&store, kind, key)
                    .as_ref()
                    .and_then(stored_findings)
                    .and_then(|all| all.into_iter().find(|stored| stored.id == *finding));
                known.push(Known {
                    kind: kind.clone(),
                    finding: finding.clone(),
                    class: found
                        .as_ref()
                        .map_or(Class::NiceToFix, |stored| stored.class),
                    by: by.clone(),
                    text: found
                        .map_or_else(|| "(receipt not found)".to_owned(), |stored| stored.text),
                    reason: reason.clone(),
                });
            }
            Entry::Answer {
                kind,
                key,
                finding,
                text,
                by,
            } => {
                let before = reading.fact.entries.get(..index).unwrap_or_default();
                let reason = match latest_verdict(before, &reading.fact.name, kind, key, finding) {
                    Some(Verdict::Dispute { reason }) => Some(reason),
                    Some(Verdict::Agree) | None => None,
                };
                let disputed = reason.map(|reason| {
                    let found = receipt_doc(&store, kind, key)
                        .as_ref()
                        .and_then(stored_findings)
                        .and_then(|all| all.into_iter().find(|stored| stored.id == *finding));
                    Disputed {
                        class: found.as_ref().map_or(Class::MustFix, |stored| stored.class),
                        text: found
                            .map_or_else(|| "(receipt not found)".to_owned(), |stored| stored.text),
                        reason,
                    }
                });
                answers.push(Answered {
                    kind: kind.clone(),
                    finding: finding.clone(),
                    by: by.clone(),
                    text: text.clone(),
                    disputed,
                });
            }
            Entry::Receipt { .. }
            | Entry::Note { .. }
            | Entry::ShippedMerge { .. }
            | Entry::ShippedProof { .. }
            | Entry::Started { .. }
            | Entry::Raise { .. }
            | Entry::Decision(_) => {}
        }
    }
    (known, answers)
}

// Open nice-to-fix findings of the current version that no known issue closed.
fn unfixed(fact: &Facts) -> Vec<Unfixed> {
    let work = fact.work.as_ref();
    let slots = [
        (
            "plan-review",
            fact.plan.as_ref().and_then(|plan| plan.review.as_ref()),
            fact.plan.as_ref().map(|plan| plan.key.as_str()),
        ),
        (
            "informed-review",
            work.and_then(|work| work.informed.as_ref()),
            work.and_then(|work| work.patch_id.as_deref()),
        ),
        (
            "second-opinion",
            work.and_then(|work| work.second.as_ref()),
            work.and_then(|work| work.patch_id.as_deref()),
        ),
        (
            "test-drive",
            work.and_then(|work| work.drive.as_ref()),
            work.map(|work| work.tree.as_str()),
        ),
    ];
    let mut found = Vec::new();
    for (kind, receipt, key) in slots {
        let (Some(receipt), Some(key)) = (receipt, key) else {
            continue;
        };
        let closed_ids = closed(&fact.entries, &fact.name, kind, key);
        for finding in open_findings(receipt, &closed_ids) {
            if finding.class == Class::NiceToFix {
                found.push(Unfixed {
                    kind: kind.to_owned(),
                    finding: finding.id.clone(),
                    text: finding.text.clone(),
                });
            }
        }
    }
    found
}

fn metrics_of(reading: &Reading<'_>, goal: &GoalName) -> Vec<MetricLine> {
    let Some(tree) = reading.fact.work.as_ref().map(|work| work.tree.clone()) else {
        return Vec::new();
    };
    let store = store_dir(reading.common);
    let records: Vec<_> = metric_records(&store)
        .iter()
        .filter_map(read_record)
        .collect();
    let (kept, _skipped) = kept_metrics(&store);
    let mut lines: Vec<MetricLine> = records
        .iter()
        .filter(|record| {
            record.key == tree && record.goal == *goal && record.slice == reading.fact.name
        })
        .map(|record| MetricLine {
            name: record.name.clone(),
            value: record.value,
            fence: outlier(
                record.value,
                &history(
                    &records,
                    &kept,
                    &record.name,
                    Some((goal, &reading.fact.name)),
                ),
            ),
        })
        .collect();
    lines.sort_by(|a, b| a.name.cmp(&b.name));
    lines
}

fn summary_for(
    common: &Path,
    (goal, fact, judged, flags): (&GoalName, &Facts, &View, &[String]),
    rechecked: bool,
) -> String {
    let reading = Reading { common, fact };
    let (known, answers) = known_issues(&reading);
    let item_texts = match newest_goal_items(&store_dir(common), goal) {
        Ok(Some((_, items))) => items
            .into_iter()
            .map(|(id, text)| (QualifiedDoneWhen::of(goal, id), text))
            .collect(),
        Ok(None) | Err(_) => BTreeMap::new(),
    };
    let state = match &judged.merge_note {
        Some(note) => format!("{} (merge not matched: {note})", judged.state),
        None => judged.state.to_string(),
    };
    summary_md(&SummaryInput {
        name: fact.name.clone(),
        state,
        map_path: map_path(goal, &fact.name),
        done_when: judged.items.clone(),
        item_texts,
        check: check_row(&reading),
        rows: rows_of(&reading),
        open: judged.open,
        owner_runs: owner_runs(&fact.entries, &fact.name),
        metrics: metrics_of(&reading, goal),
        known,
        unfixed: unfixed(fact),
        answers,
        changes: fact.changes.iter().chain(flags).cloned().collect(),
        review: judged.review.clone(),
        rechecked,
    })
}

fn summary_command(
    (git, common, policy, base_ref): (&Git, &Path, &Setup, &BaseRef),
    loaded: &[(GoalName, Roadmap)],
    (typed, flag_goal): (&str, Option<&GoalName>),
    out: &mut dyn Write,
) -> Result<(), Failure> {
    let names: Vec<GoalName> = loaded.iter().map(|(goal, _)| goal.clone()).collect();
    let goal = which_goal(flag_goal, git.current_branch().as_deref(), &names)?;
    let (_, roadmap) = loaded
        .iter()
        .find(|(name, _)| *name == goal)
        .ok_or_else(|| Failure::usage(format!("no goal named \"{goal}\" in the store")))?;
    let unknown = || {
        Failure::usage(format!(
            "no slice named \"{typed}\" in the roadmap of goal \"{goal}\""
        ))
    };
    let slice = SliceName::parse(typed).ok_or_else(unknown)?;
    match element_named(roadmap, &slice).ok_or_else(unknown)? {
        Element::Slice(_) => {}
        Element::Proof(_) => {
            return Err(Failure::usage(format!(
                "\"{typed}\" is a proof step: it has no work to summarise"
            )));
        }
    }
    let (facts, flags) = collect(git, common, base_ref, (&goal, roadmap))?;
    let splits = splits(roadmap);
    let shipped = carried(&shipped_names(&facts), &splits);
    let fact = facts
        .iter()
        .find(|fact| fact.name == slice)
        .ok_or_else(unknown)?;
    let proven = proven(&facts, &shipped);
    let judged = view(
        fact,
        &Policy {
            setup: policy,
            shipped: &shipped,
            splits: &splits,
            proven: &proven,
        },
    );
    write!(
        out,
        "{}",
        summary_for(common, (&goal, fact, &judged, &flags), policy.gate.recheck)
    )
    .ok();
    Ok(())
}

#[derive(Serialize)]
struct StartedJson {
    count: u64,
    cap: u64,
    over: bool,
}

#[derive(Serialize)]
struct RoadmapJson {
    reviewed: bool,
}

#[derive(Serialize)]
struct GoalJson<'a> {
    goal: &'a GoalName,
    roadmap: RoadmapJson,
    open: Counts,
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    version_flags: &'a [String],
    slices: &'a [View],
}

#[derive(Serialize)]
struct Json<'a> {
    open: Counts,
    started: StartedJson,
    unknown: &'a [Unknown],
    goals: Vec<GoalJson<'a>>,
}

pub(crate) fn run(
    args: &[OsString],
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), Failure> {
    let git = Git::find()?;
    let (head, _table) = load_setup_table(&git, OsStr::new(HEAD))?;
    let args = parse_args(args)?;
    let (policy, base_ref) = load_policy(&git, head, err)?;
    let common = git.common_dir()?;
    let loaded = load_goals(&common)?;
    if let Some(goal) = &args.goal
        && !loaded.iter().any(|(name, _)| name == goal)
    {
        return Err(Failure::usage(format!(
            "no goal named \"{goal}\" in the store"
        )));
    }
    if let Some(typed) = &args.summary {
        return summary_command(
            (&git, &common, &policy, &base_ref),
            &loaded,
            (typed, args.goal.as_ref()),
            out,
        );
    }
    let goals = judge_goals(&git, &common, (&policy, &base_ref), &loaded)?;
    let (unknown, leftovers) = stray_branches(&git, &store_dir(&common), &loaded)?;
    let all_views: Vec<_> = goals.iter().flat_map(|goal| goal.views.iter()).collect();
    let started = started_count(&all_views, unknown.len());
    let cap = u64::from(&policy.agents.parallel.slices);
    let shown: Vec<&GoalView> = goals
        .iter()
        .filter(|goal| args.goal.as_ref().is_none_or(|wanted| *wanted == goal.goal))
        .collect();
    let others: Vec<String> = unknown
        .iter()
        .filter(|item| args.goal.as_ref().is_none_or(|wanted| *wanted == item.goal))
        .map(Unknown::line)
        .chain(args.goal.is_none().then(|| leftovers.line()).flatten())
        .collect();
    if args.json {
        let open = shown
            .iter()
            .fold(Counts::default(), |all, goal| all.sum(goal.open()));
        let json = Json {
            open,
            started: StartedJson {
                count: started,
                cap,
                over: started > cap,
            },
            unknown: &unknown,
            goals: shown
                .iter()
                .map(|goal| GoalJson {
                    goal: &goal.goal,
                    roadmap: RoadmapJson {
                        reviewed: matches!(goal.roadmap, RoadmapReview::Reviewed(_)),
                    },
                    open: goal.open(),
                    version_flags: &goal.flags,
                    slices: &goal.views,
                })
                .collect(),
        };
        let text = serde_json::to_string(&json)
            .map_err(|why| Failure::usage(format!("cannot print the status: {why}")))?;
        writeln!(out, "{text}").ok();
        return Ok(());
    }
    // The worktree lines are the ones to act on, so they sit under the first line; the one cut
    // is made after they are placed.
    let worktrees = worktree_lines(&git, &common, &shown);
    let limit = (!args.all).then(|| u64::from(&policy.owner.status_update_max_lines));
    let lines = place_worktree_lines(render(&shown, &others, (started, cap)), worktrees, limit);
    for line in lines {
        writeln!(out, "{line}").ok();
    }
    Ok(())
}
