use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::io::Write;

use serde::Serialize;
use serde_json::Value;

use crate::commands::init::shipit_exclude;
use crate::commands::setup::load_setup_table;
use crate::edge::check_env::under_recheck;
use crate::edge::files::read_text;
use crate::edge::git::Git;
use crate::edge::goal_place::{RepoGoals, open_goal_lines, repo_goals};
use crate::edge::merged_commit::merged_commit;
use crate::edge::personal::in_use;
use crate::edge::places::{Goals, Repo};
use crate::edge::private_map::read_map_bytes;
use crate::edge::private_map::{guarded_maps, read_map_record};
use crate::edge::private_stop::goal_logs;
use crate::edge::projectfiles::path_exists;
use crate::edge::records::{
    build_plan_path, completed_here, completed_in_user_folder, coverage_record_path, goal_dir,
    goal_text_of, load_goals, newest_roadmap, read_history, receipt_doc, receipt_path, runs_path,
    stored_goals,
};
use crate::edge::setup_file::{chosen, has_setup, private_record_file, setup_hint, setup_now};
use crate::edge::slice_git::{
    Checked, Tip, branch_tip, changed_with_status, commits_beyond, file_hash, load_policy,
    map_paths_at, merge_base, slice_branches, tip_of,
};
use crate::edge::store::{check_receipt_path, read_json, versions};
use crate::edge::team_move::{has_private_coverage, take_over};
use crate::edge::worktrees::{here, list as list_worktrees, size};
use crate::pure::base::{BaseRef, BranchName};
use crate::pure::branch::{parse_slice_branch, slice_branch};
use crate::pure::cleanup::held_line;
use crate::pure::coverage_map::parse_map_file;
use crate::pure::failure::Failure;
use crate::pure::finding::Class;
use crate::pure::flags::{goal_flag, once, unknown_argument};
use crate::pure::goal::{GoalName, QualifiedDoneWhen};
use crate::pure::goal_pick::{element_name, element_named, which_goal};
use crate::pure::lead_action::{lead_acts, question_path};
use crate::pure::logbook::{Entry, Event, Logged, closed, fixed_notes};
use crate::pure::map_record::{ChangeKind, MapChange, slice_map_lines, tests_during};
use crate::pure::next_command::command_of;
use crate::pure::private_stop::Undo;
use crate::pure::receipt::{Oid, SetupUsed};
use crate::pure::review::{
    ReceiptKind, Verdict, check_base, claimed_of, latest_verdict, open_findings, read_receipt,
    stored_findings,
};
use crate::pure::risk::{DiffFacts, PrivateRead, touched_tests};
use crate::pure::roadmap::{Element, Roadmap, SliceName, splits, unnamed_items};
use crate::pure::run_record::read_runs;
use crate::pure::setup::{HEAD, Setup, toml_table};
use crate::pure::setup_record::{SetupNow, slice_lines};
use crate::pure::setup_source::SetupSource;
use crate::pure::state::{
    Check, Counts, Facts, GoalView, Kind, Leftovers, Plan, Policy, RoadmapReview, SlicePlace,
    State, Unknown, View, Work, carried, is_shipped, open_in_goal, proven, render, roadmap_review,
    sort_branches, started_count, view,
};
use crate::pure::status_read::{
    base_notes, commits_made, counts_of, current_key, merge_is_looked_for, shipped_names, short,
};
use crate::pure::store_changes::{flag_line, flags, item_changes, span, span_line, started_at};
use crate::pure::store_path::OwnerFile;
use crate::pure::summary::{
    Answered, CheckRow, Disputed, Known, Row, SummaryInput, Unfixed, owner_runs, summary_md,
};
use crate::pure::team_move::{TakeOver, pending_line, running_line};
use crate::pure::tests_ran::{is_start_skeleton, kept_lines, map_path, recorded};
use crate::pure::worktrees::{held_worktrees, place_worktree_lines, removable, removable_line};

pub(crate) use crate::edge::records::newest_goal_items;

pub(crate) const HIDDEN: bool = false;
pub(crate) const NEEDS_SETUP: bool = true;
pub(crate) const USAGE: &str = "usage: shipit status [--goal <name>] [--all] [--json] | shipit status --summary <slice> [--goal <name>]";
pub(crate) const SUMMARY: &str = "Shows each slice's state and next step, computed from receipts and the logbook, and writes nothing; under the first line of each open goal, a `main lead:` line names what the main lead does next, which no slice lead does; with --summary it prints the pull-request summary of one slice; a stale branch of an abandoned slice counts as started until it is deleted; the branches of a completed goal do not count and give one line; it names each worktree of an ended agent and of a shipped slice, with its size and the command that removes it, under its first line; outside a git repository it lists every open goal with its cd line; --all shows every line, then the cd line of each open goal of another repository, and in a git repository with no setup it lists every open goal.";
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
    (goals, repo): (&Goals, &Repo),
    kind: ReceiptKind,
    key: &Oid,
) -> Option<crate::pure::review::ReceiptView> {
    read_receipt(read_json(&receipt_path(goals, repo, kind, key)).as_deref())
}

fn check_doc(repo: &Repo, tree: &Oid) -> Option<Value> {
    read_json(&check_receipt_path(repo, tree))?
        .into_iter()
        .next()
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
    unreadable_private: Vec<PrivateRead>,
    unread_files: Vec<String>,
}

// What the risky rule reads with a private setup. `logs` is None when they could not be read;
// `removed` holds the tests the owner's choices took out of a guarded map while the slice ran,
// None when the record could not be read.
struct PrivateGuard<'a> {
    own: (&'a GoalName, &'a SliceName),
    logs: Option<&'a [GoalLog]>,
    removed: Option<BTreeSet<String>>,
}

// The mapped tests the change edits or removes. The maps are read at the fork and at the base's
// tip, so a test mapped on the base after the fork still counts. With a private setup the guarded
// maps count too, and so do the names the owner's choices took out of them: a guarded map has one
// version only, so after the put only the record still names the old test. Nothing here ends
// status: what cannot be read counts against the slice.
fn mapped_touched(
    git: &Git,
    (fork, tip, base): (&Oid, &Oid, &BaseRef),
    changed: &[(char, String)],
    guard: Option<&PrivateGuard<'_>>,
) -> MappedFacts {
    let edited: Vec<&str> = changed
        .iter()
        .filter(|(status, _)| *status != 'A')
        .map(|(_, path)| path.as_str())
        .collect();
    let mut found = MappedFacts {
        touched: Vec::new(),
        unreadable_maps: Vec::new(),
        unreadable_private: Vec::new(),
        unread_files: Vec::new(),
    };
    if edited.is_empty() {
        return found;
    }
    let at = OsStr::new(fork.as_str());
    let base_tip = base.full();
    let mut mapped = BTreeSet::new();
    let mut unreadable = BTreeSet::new();
    let mut private = BTreeSet::new();
    read_maps(git, at, &mut mapped, &mut unreadable);
    read_maps(git, OsStr::new(&base_tip), &mut mapped, &mut unreadable);
    if let Some(guard) = guard {
        match guard
            .logs
            .map(|logs| guarded_maps(git, logs, fork, guard.own))
        {
            Some(Ok(maps)) => mapped.extend(
                maps.into_iter()
                    .flat_map(|(_, map)| map.items.into_values().flat_map(|item| item.tests)),
            ),
            Some(Err(_)) | None => {
                private.insert(PrivateRead::Maps);
            }
        }
        match &guard.removed {
            Some(removed) => mapped.extend(removed.iter().cloned()),
            None => {
                private.insert(PrivateRead::Changes);
            }
        }
    }
    found.unreadable_maps = unreadable.into_iter().collect();
    found.unreadable_private = private.into_iter().collect();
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
    repo: &Repo,
    base_ref: &BaseRef,
    (tip, checked): (&Tip, &Checked),
    guard: Option<&PrivateGuard<'_>>,
) -> Result<DiffFacts, Failure> {
    let changed = changed_with_status(git, &checked.merge_base, OsStr::new(tip.commit.as_str()))?;
    let doc = check_doc(repo, &tip.tree);
    let files = doc
        .as_ref()
        .and_then(|doc| doc.get("size")?.get("files")?.as_u64())
        .unwrap_or_else(|| u64::try_from(changed.len()).unwrap_or(u64::MAX));
    let (given_base, other_base) = base_notes(doc.as_ref(), base_ref);
    let found = mapped_touched(
        git,
        (&checked.merge_base, &tip.commit, base_ref),
        &changed,
        guard,
    );
    Ok(DiffFacts {
        names: changed.into_iter().map(|(_, path)| path).collect(),
        files,
        mapped: found.touched,
        unreadable: found.unreadable_maps,
        unreadable_private: found.unreadable_private,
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

fn coverage_doc(repo: &Repo, tree: &Oid) -> Option<Value> {
    let docs = read_json(&coverage_record_path(repo, tree))?;
    docs.into_iter().next()
}

// A shipped slice keeps its work, but its diff is never judged: status reads no diff for it.
fn work_of(
    git: &Git,
    (goals, repo, now): (&Goals, &Repo, &SetupUsed),
    base_ref: &BaseRef,
    (branch, shipped): (&str, bool),
    (goal, slice): (&GoalName, &SliceName),
    guard: Option<&PrivateGuard<'_>>,
) -> Result<Option<Work>, Failure> {
    let Some(commit) = branch_tip(git, branch) else {
        return Ok(None);
    };
    let pushed =
        git.commit_of(OsStr::new(&format!("refs/remotes/origin/{branch}"))) == Some(commit.clone());
    let beyond = commits_beyond(git, &commit, base_ref)?;
    let commits = commits_made(beyond, || {
        only_the_skeleton(git, base_ref, &commit, (goal, slice))
    });
    // A shipped slice's check was judged before its merge: a later setup does not take it away.
    let tip = tip_of(git, (repo, (!shipped).then_some(now)), commit)?;
    let patch = tip
        .checked
        .as_ref()
        .and_then(|checked| checked.patch_id.clone());
    let tested = coverage_doc(repo, &tip.tree).and_then(|doc| recorded(&doc, goal, slice));
    let checked = match &tip.checked {
        Some(_) if shipped => Some(Check::Unjudged),
        Some(checked) => Some(Check::Judged(diff_facts(
            git,
            repo,
            base_ref,
            (&tip, checked),
            guard,
        )?)),
        None => None,
    };
    Ok(Some(Work {
        commits,
        checked,
        informed: patch
            .as_ref()
            .and_then(|key| receipt_of((goals, repo), ReceiptKind::InformedReview, key)),
        second: patch
            .as_ref()
            .and_then(|key| receipt_of((goals, repo), ReceiptKind::SecondOpinion, key)),
        drive: receipt_of((goals, repo), ReceiptKind::TestDrive, &tip.tree),
        tested,
        pushed,
        stale: tip.stale,
        patch_id: patch.map(|key| key.to_string()),
        tree: tip.tree.to_string(),
    }))
}

const OWNER_FILES: [OwnerFile; 2] = [OwnerFile::Goal, OwnerFile::Roadmap];

// What the goal's and roadmap's versions in the store say against the logbook: the lines of
// each version that is not recorded or was changed by hand.
fn flags_of(
    git: &Git,
    (goals, goal): (&Goals, &GoalName),
    history: &[Event],
    held: &[(OwnerFile, Vec<u64>)],
) -> Vec<String> {
    held.iter()
        .flat_map(|(kind, versions)| {
            let in_store: Vec<(u64, Option<Oid>)> = versions
                .iter()
                .map(|version| {
                    let path = goal_dir(goals, goal).join(kind.name(*version));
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
    (goals, goal): (&Goals, &GoalName),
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
                    goal_text_of(goals, goal, from)
                        .and_then(|old| item_changes(&old, &goal_text_of(goals, goal, to)?)),
                ),
                (OwnerFile::Goal, None) | (OwnerFile::Roadmap, _) => None,
            };
            Some(span_line(*kind, (from, to), items))
        })
        .collect()
}

type MapRecord = Result<Vec<MapChange>, String>;
type GoalLog = (GoalName, Vec<Logged>);

// The record of guarded map changes and the logbooks, read once per goal and only with a private
// setup; what cannot be read is kept, never stops status.
fn private_reads(git: &Git, now: &SetupNow) -> (Option<MapRecord>, Option<Vec<GoalLog>>) {
    if !matches!(now.used, SetupUsed::Private { .. }) {
        return (None, None);
    }
    let record =
        read_map_record(git).unwrap_or_else(|_why| Err("the record cannot be read".to_owned()));
    (Some(record), goal_logs(git).ok().map(|found| found.logs))
}

// Some only with a private setup, the only time the record is read.
fn private_guard<'a>(
    (record, logs): (Option<&MapRecord>, Option<&'a [GoalLog]>),
    own: (&'a GoalName, &'a SliceName),
) -> Option<PrivateGuard<'a>> {
    record.map(|record| PrivateGuard {
        own,
        logs,
        removed: record.as_ref().ok().map(|changes| {
            tests_during(changes, own, ChangeKind::Removed)
                .into_iter()
                .map(|(_, test)| test)
                .collect()
        }),
    })
}

// The private setup lines of a slice: the setup's changes and the guarded map changes made while
// it ran, then the tests the newest check of its version kept with a warning.
fn setup_lines(
    repo: &Repo,
    (now, record): (&SetupNow, Option<&MapRecord>),
    slice: (&GoalName, &SliceName),
    (running, work): (bool, Option<&Work>),
) -> Vec<String> {
    let kept = record.map_or_else(Vec::new, |record| {
        let skipped = record
            .as_ref()
            .map(|changes| tests_during(changes, slice, ChangeKind::Skipped))
            .unwrap_or_default();
        work.and_then(|work| Oid::parse(&work.tree))
            .and_then(|tree| coverage_doc(repo, &tree))
            .map(|doc| kept_lines(&doc, &skipped))
            .unwrap_or_default()
    });
    slice_lines(now, slice, running)
        .into_iter()
        .chain(slice_map_lines(record, slice, running))
        .chain(kept)
        .collect()
}

// A running slice started with the private setup whose branch does not hold its committed map yet.
fn map_left_behind(git: &Git, goal: &GoalName, slice: &SliceName) -> bool {
    read_map_bytes(git, goal, slice).ok().flatten().is_some()
        && branch_tip(git, &slice_branch(goal, slice))
            .is_some_and(|tip| !git.file_exists(OsStr::new(tip.as_str()), &map_path(goal, slice)))
}

// The base's name, with a committed setup while private maps are left in the git folder. Under
// recheck the committed setup counts and nothing private is read.
fn private_left<'a>(git: &Git, now: &SetupNow, base_ref: &'a BaseRef) -> Option<&'a str> {
    let left = matches!(now.used, SetupUsed::Committed)
        && !under_recheck()
        && has_private_coverage(git).unwrap_or(false);
    left.then_some(match base_ref {
        BaseRef::Local(name) | BaseRef::Origin(name) => name.as_str(),
    })
}

// With a committed setup, while what the private setup left is not taken over yet, its line comes
// first, before the worktree lines. Only with the
// record of init --private or the private coverage folder, so a plain committed project reads
// nothing more; nothing here ends status.
fn with_take_over(git: &Git, base: &BranchName, worktrees: Vec<String>) -> Vec<String> {
    take_over_line(git, base)
        .into_iter()
        .chain(worktrees)
        .collect()
}

fn take_over_line(git: &Git, base: &BranchName) -> Option<String> {
    if under_recheck() || chosen(git).ok()? != SetupSource::Committed {
        return None;
    }
    if !path_exists(&private_record_file(git).ok()?) && !has_private_coverage(git).ok()? {
        return None;
    }
    let exclude = shipit_exclude(git).ok()?;
    take_over(git, base, matches!(exclude.undo, Undo::Write(_)))
        .ok()
        .filter(TakeOver::pending)
        .map(|_| pending_line(base.as_str()))
}

// The facts of every element of a goal, read and not judged.
pub(crate) fn collect(
    git: &Git,
    (goals, repo, now): (&Goals, &Repo, &SetupNow),
    base_ref: &BaseRef,
    (goal, roadmap): (&GoalName, &Roadmap),
) -> Result<(Vec<Facts>, Vec<String>), Failure> {
    let history = read_history(goals, goal)?;
    let logbook: Vec<Logged> = history
        .iter()
        .filter_map(|event| match event {
            Event::Logged(logged) => Some(logged.clone()),
            Event::Stored(_) => None,
        })
        .collect();
    let held: Vec<(OwnerFile, Vec<u64>)> = OWNER_FILES
        .iter()
        .map(|kind| (*kind, versions(goals, goal, *kind)))
        .collect();
    let at = (goals, goal);
    let (record, logs) = private_reads(git, now);
    let left = private_left(git, now, base_ref);
    let mut all = Vec::new();
    for element in &roadmap.elements {
        let name = element_name(element).clone();
        let entries: Vec<Logged> = logbook
            .iter()
            .filter(|logged| logged.slice == name)
            .cloned()
            .collect();
        let branch = slice_branch(goal, &name);
        let plan_file = build_plan_path(goals, goal, &name);
        let guard = private_guard((record.as_ref(), logs.as_deref()), (goal, &name));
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
                    review: receipt_of((goals, repo), ReceiptKind::PlanReview, &key),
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
                        (goals, repo, &now.used),
                        base_ref,
                        (&branch, is_shipped(&entries)),
                        (goal, &name),
                        guard.as_ref(),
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
        let running = entries
            .iter()
            .any(|logged| matches!(logged.entry, Entry::Started { .. }))
            && !is_shipped(&entries);
        let mut setup = setup_lines(
            repo,
            (now, record.as_ref()),
            (goal, &name),
            (running, work.as_ref()),
        );
        if let Some(base) = left.filter(|_| running && map_left_behind(git, goal, &name)) {
            setup.push(running_line(goal, &name, base));
        }
        all.push(Facts {
            goal: goal.clone(),
            name,
            place: SlicePlace::default(),
            kind,
            after,
            meets,
            branch,
            plan_path: plan_file.display().to_string(),
            plan,
            work,
            entries,
            changes,
            setup,
            owns,
            parts,
            unnamed,
        });
    }
    Ok((all, flags_of(git, at, &history, &held)))
}

fn roadmap_review_of(
    git: &Git,
    (goals, repo): (&Goals, &Repo),
    policy: &Setup,
    goal: &GoalName,
) -> RoadmapReview {
    let Ok(file) = newest_roadmap(goals, goal) else {
        return RoadmapReview::NoRoadmap;
    };
    let Ok(key) = file_hash(git, &file) else {
        return RoadmapReview::Missing;
    };
    let receipt = receipt_of((goals, repo), ReceiptKind::PlanReview, &key);
    roadmap_review(receipt.as_ref(), policy, key.as_str())
}

// Nothing here ends status: a history that cannot be read counts as not merged.
fn merged_of(git: &Git, base_ref: &BaseRef, fact: &Facts) -> Option<Oid> {
    let tip = branch_tip(git, &fact.branch).filter(|_| merge_is_looked_for(fact))?;
    merged_commit(git, base_ref, &tip).ok().flatten()
}

// Every goal of the store, judged; the cap counts across all of them.
pub(crate) fn judge_goals(
    git: &Git,
    (goals, repo): (&Goals, &Repo),
    (policy, base_ref): (&Setup, &BaseRef),
    loaded: &[(GoalName, Roadmap)],
) -> Result<Vec<GoalView>, Failure> {
    let now = setup_now(git)?;
    let mut all = Vec::new();
    for (goal, roadmap) in loaded {
        let (facts, flags) = collect(git, (goals, repo, &now), base_ref, (goal, roadmap))?;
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
        let mut views: Vec<View> = facts.iter().map(|fact| view(fact, &context)).collect();
        for (fact, judged) in facts.iter().zip(views.iter_mut()) {
            let merged = merged_of(git, base_ref, fact);
            judged.command = command_of((fact, &*judged), &context, merged.as_ref());
            judged.merged = merged.map(|commit| commit.to_string());
        }
        all.push(GoalView {
            goal: goal.clone(),
            roadmap: roadmap_review_of(git, (goals, repo), policy, goal),
            flags,
            views,
            unfinished,
            acts: Vec::new(),
        });
    }
    Ok(all)
}

// The slices whose question file holds text; one that is missing or cannot be read asks nothing.
fn asked_of(git: &Git, goals: &[GoalView]) -> Vec<SliceName> {
    let Ok(top) = git.main_top() else {
        return Vec::new();
    };
    goals
        .iter()
        .flat_map(|goal| goal.views.iter())
        .map(|view| &view.name)
        .filter(|name| {
            read_text(&top.join(question_path(name))).is_ok_and(|text| !text.trim().is_empty())
        })
        .cloned()
        .collect()
}

// A worktree that cannot be listed adds no line and refuses nothing.
fn worktree_lines(git: &Git, goals: &Goals, shown: &[&GoalView]) -> Vec<String> {
    let Ok(listed) = list_worktrees(git) else {
        return Vec::new();
    };
    let ended: Vec<String> = shown
        .iter()
        .flat_map(|goal| read_runs(&read_text(&runs_path(goals, &goal.goal)).unwrap_or_default()))
        .map(|run| run.agent)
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
        .map(|found| {
            let held = held_worktrees(&listed, &found.path, |_| false);
            if held.is_empty() {
                removable_line(found, base.as_deref(), size(&found.path))
            } else {
                held_line(&found.path, &held)
            }
        })
        .collect()
}

// The branches of a goal whose repository is gone or not recorded are left to that goal's own line:
// they are neither unknown nor leftovers, and they still count as started.
pub(crate) fn stray_branches(
    git: &Git,
    (found, repo): (&RepoGoals, &Repo),
    known: &[(GoalName, Roadmap)],
) -> Result<(Vec<Unknown>, Vec<GoalName>, Leftovers), Failure> {
    let goals = found.goals();
    let away_goals = found.away_names();
    let goal_of = |branch: &str| parse_slice_branch(branch).map(|(goal, _)| goal);
    let (away, listed): (Vec<_>, Vec<_>) = slice_branches(git)?
        .into_iter()
        .partition(|item| goal_of(&item.branch).is_some_and(|goal| away_goals.contains(&goal)));
    let away = away
        .iter()
        .filter_map(|item| goal_of(&item.branch))
        .collect();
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
        .filter(|goal| {
            completed_in_user_folder(goals, goal).is_some() || completed_here(repo, goal)
        })
        .collect();
    completed.sort();
    completed.dedup();
    let (unknown, leftovers) = sort_branches(&listed, &names, &completed);
    Ok((unknown, away, leftovers))
}

// Everything the pull-request summary is made from, read and not judged.
struct Reading<'a> {
    goals: &'a Goals,
    repo: &'a Repo,
    fact: &'a Facts,
}

fn check_row(reading: &Reading<'_>) -> Option<CheckRow> {
    let work = reading
        .fact
        .work
        .as_ref()
        .filter(|work| work.checked.is_some())?;
    let tree = Oid::parse(&work.tree)?;
    let doc = check_doc(reading.repo, &tree)?;
    let size = doc.get("size")?;
    Some(CheckRow {
        tree: short(&work.tree),
        files: size.get("files")?.as_u64()?,
        cap: size.get("cap")?.as_u64()?,
        base: check_base(&doc)?.name,
    })
}

fn rows_of(reading: &Reading<'_>) -> Vec<Row> {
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
        let doc = receipt_doc(reading.goals, reading.repo, kind, key);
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
                let found = receipt_doc(reading.goals, reading.repo, kind, key)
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
                    let found = receipt_doc(reading.goals, reading.repo, kind, key)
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

fn summary_for(
    (goals, repo): (&Goals, &Repo),
    (goal, fact, judged, flags): (&GoalName, &Facts, &View, &[String]),
    (rechecked, private): (bool, bool),
) -> String {
    let reading = Reading { goals, repo, fact };
    let (known, answers) = known_issues(&reading);
    let item_texts = match newest_goal_items(goals, goal) {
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
        // The summary goes into the pull request, which names no private path.
        map_path: if private {
            "private coverage map".to_owned()
        } else {
            map_path(goal, &fact.name)
        },
        done_when: judged.items.clone(),
        item_texts,
        check: check_row(&reading),
        rows: rows_of(&reading),
        open: judged.open,
        owner_runs: owner_runs(&fact.entries, &fact.name),
        known,
        unfixed: unfixed(fact),
        answers,
        changes: fact.changes.iter().chain(flags).cloned().collect(),
        setup: fact.setup.clone(),
        review: judged.review.clone(),
        rechecked,
    })
}

fn summary_command(
    (git, (goals, repo), policy, base_ref): (&Git, (&Goals, &Repo), &Setup, &BaseRef),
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
    let now = setup_now(git)?;
    let (facts, flags) = collect(git, (goals, repo, &now), base_ref, (&goal, roadmap))?;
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
        summary_for(
            (goals, repo),
            (&goal, fact, &judged, &flags),
            (
                policy.gate.recheck,
                matches!(now.used, SetupUsed::Private { .. })
            )
        )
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

// With no flag but --all, outside a repository or in one with no setup every open goal is listed.
fn every_goal(args: &Args, failure: Failure, out: &mut dyn Write) -> Result<(), Failure> {
    if args.goal.is_some() || args.json || args.summary.is_some() {
        return Err(failure);
    }
    for line in open_goal_lines()? {
        writeln!(out, "{line}").ok();
    }
    Ok(())
}

// A setup that is there but broken stops even --all. One committed elsewhere is named with --all
// too, in the message plain status stops with, so status always says what to do.
fn no_setup(
    git: &Git,
    args: &Args,
    failure: Failure,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), Failure> {
    if !args.all || has_setup(git, OsStr::new(HEAD)) {
        return Err(failure);
    }
    let hinted = matches!(setup_hint(git), Ok(Some(_))).then(|| failure.message.clone());
    every_goal(args, failure, out)?;
    if let Some(message) = hinted {
        writeln!(err, "shipit: {message}").ok();
    }
    Ok(())
}

// --all adds the goals of other repositories under this one's status; --goal shows one goal.
fn elsewhere_lines(found: &RepoGoals, args: &Args) -> Vec<String> {
    if args.all && args.goal.is_none() {
        found.elsewhere_lines()
    } else {
        Vec::new()
    }
}

// After the last reader of the team's setup: the cap and the line limit may be the person's, and
// the file cannot change gate.base, which the take-over line reads.
fn cap_in_use(git: &Git, policy: Setup) -> Result<(u64, Setup), Failure> {
    let policy = in_use(git, policy)?;
    Ok((u64::from(&policy.agents.parallel.slices), policy))
}

pub(crate) fn run(
    args: &[OsString],
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), Failure> {
    let args = parse_args(args)?;
    let git = match Git::find() {
        Ok(git) => git,
        Err(failure) => return every_goal(&args, failure, out),
    };
    let (head, _table) = match load_setup_table(&git, OsStr::new(HEAD)) {
        Ok(loaded) => loaded,
        Err(failure) => return no_setup(&git, &args, failure, out, err),
    };
    let (policy, base_ref) = load_policy(&git, head, err)?;
    let repo = Repo::of(&git.common_dir()?);
    let found = repo_goals(&git)?;
    if let Some(goal) = &args.goal {
        found.own(goal)?;
    }
    let (goals, names) = (found.goals(), found.names());
    let loaded = if args.goal.is_some() || args.summary.is_some() {
        load_goals(goals, &names)?
    } else {
        stored_goals(goals, &names)?
    };
    if let Some(goal) = &args.goal
        && !loaded.iter().any(|(name, _)| name == goal)
    {
        return Err(Failure::usage(format!(
            "no goal named \"{goal}\" in the store"
        )));
    }
    if let Some(typed) = &args.summary {
        return summary_command(
            (&git, (goals, &repo), &policy, &base_ref),
            &loaded,
            (typed, args.goal.as_ref()),
            out,
        );
    }
    let judged = judge_goals(&git, (goals, &repo), (&policy, &base_ref), &loaded)?;
    let (unknown, away, leftovers) = stray_branches(&git, (&found, &repo), &loaded)?;
    let all_views: Vec<_> = judged.iter().flat_map(|goal| goal.views.iter()).collect();
    let started = started_count(&all_views, unknown.len() + away.len());
    let (cap, policy) = cap_in_use(&git, policy)?;
    // Over every goal, before `--goal` picks one, so a goal's line is the same with and without it.
    let acts = lead_acts(
        &judged,
        &asked_of(&git, &judged),
        cap.saturating_sub(started),
    );
    let judged: Vec<GoalView> = judged
        .into_iter()
        .zip(acts)
        .map(|(goal, acts)| GoalView { acts, ..goal })
        .collect();
    let shown: Vec<&GoalView> = judged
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
    let worktrees = with_take_over(&git, &policy.gate.base, worktree_lines(&git, goals, &shown));
    let limit = (!args.all).then(|| u64::from(&policy.owner.status_update_max_lines));
    let away_lines = found.away_lines(args.goal.as_ref());
    let rendered = render(&shown, &others, &away_lines, (started, cap));
    let lines = place_worktree_lines(rendered, worktrees, limit);
    for line in lines.into_iter().chain(elsewhere_lines(&found, &args)) {
        writeln!(out, "{line}").ok();
    }
    Ok(())
}
