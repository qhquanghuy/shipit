use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::path::PathBuf;

use serde::Serialize;
use serde_json::Value;

use crate::commands::init::shipit_exclude;
use crate::edge::check_env::under_recheck;
use crate::edge::files::read_text;
use crate::edge::git::Git;
use crate::edge::goal_place::{
    RepoGoals, Stand, StoredGoal, canonical, open_goals, repo_goals, slice_git, stand, user_goals,
    working_copy,
};
use crate::edge::merged_commit::merged_commit;
use crate::edge::places::{Goals, Repo};
use crate::edge::private_map::read_map_bytes;
use crate::edge::private_map::{guarded_maps, read_map_record};
use crate::edge::private_stop::goal_logs;
use crate::edge::projectfiles::path_exists;
use crate::edge::pull_request::of_branch;
use crate::edge::records::{
    build_plan_path, completed_here, completed_in_user_folder, coverage_record_path, goal_dir,
    goal_text_of, load_goal, load_goals, newest_roadmap, read_history, read_logbook, receipt_doc,
    receipt_path, runs_path, stored_goals,
};
use crate::edge::setup_file::{chosen, has_setup, private_record_file, setup_hint};
use crate::edge::site::{Site, Sites, shown_from_here, site_of};
use crate::edge::slice_git::{
    Checked, Tip, branch_tip, changed_with_status, commits_beyond, file_hash, map_paths_at,
    merge_base, slice_branches, tip_of,
};
use crate::edge::stands_on::{open_branch, read_below};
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
use crate::pure::goal_repo::{GoalRepos, slice_repo};
use crate::pure::lead_action::{Asked, lead_acts, question_path};
use crate::pure::logbook::{Entry, Event, Logged, closed, fixed_notes};
use crate::pure::map_record::{ChangeKind, MapChange, slice_map_lines, tests_during};
use crate::pure::next_command::{command_of, removal_elsewhere};
use crate::pure::private_stop::Undo;
use crate::pure::receipt::{Oid, SetupUsed};
use crate::pure::review::{
    ReceiptKind, Verdict, check_base, claimed_of, latest_verdict, open_findings, read_receipt,
    stored_findings,
};
use crate::pure::risk::{DiffFacts, PrivateRead, touched_tests};
use crate::pure::roadmap::{Element, Roadmap, SliceName, splits, unnamed_items};
use crate::pure::run_record::read_runs;
use crate::pure::setup::{HEAD, toml_table};
use crate::pure::setup_record::{SetupNow, slice_lines};
use crate::pure::setup_source::SetupSource;
use crate::pure::ship_across::{comes_after, holds_a_place};
use crate::pure::stands_on::{Below, Followed, made_on};
use crate::pure::state::{
    Check, Counts, Facts, Folder, GoalView, Kind, Leftovers, Open, Plan, Policy, RoadmapReview,
    SlicePlace, Splits, State, Unknown, View, Work, carried, is_shipped, open_in_goal, proven,
    render, render_with, roadmap_review, several_header, sort_branches, started_count, view,
    views_in, waiting_on,
};
use crate::pure::status_read::{
    base_notes, commits_made, counts_of, current_key, followed, merge_is_looked_for, shipped_names,
    short,
};
use crate::pure::store_changes::{flag_line, flags, item_changes, span, span_line, started_at};
use crate::pure::store_path::OwnerFile;
use crate::pure::summary::{
    Across, Answered, Before, CheckRow, Disputed, Known, Row, SummaryInput, Unfixed, owner_runs,
    summary_md,
};
use crate::pure::team_move::{TakeOver, pending_line, running_line};
use crate::pure::tests_ran::{is_start_skeleton, kept_lines, map_path, recorded};
use crate::pure::text::plain;
use crate::pure::worktrees::{held_worktrees, place_worktree_lines, removable, removable_line};

pub(crate) use crate::edge::records::newest_goal_items;

pub(crate) const HIDDEN: bool = false;
pub(crate) const NEEDS_SETUP: bool = true;
pub(crate) const USAGE: &str = "usage: shipit status [--goal <name>] [--all] [--json] | shipit status --summary <slice> [--goal <name>]";
pub(crate) const SUMMARY: &str = "Shows each slice's state and next step, computed from receipts and the logbook, and writes nothing; under the first line of each open goal, a `main lead:` line names what the main lead does next, which no slice lead does; with --summary it prints the pull-request summary of one slice; a stale branch of an abandoned slice counts as started until it is deleted; the branches of a completed goal do not count and give one line; it names each worktree of an ended agent and of a shipped slice, with its size and the command that removes it, under its first line; outside a git repository it shows each goal over several repositories in full and lists every other open goal with its cd line, and --goal shows one goal from any folder; --all shows every line, then the cd line of each open goal of another repository, and in a git repository with no setup it prints the same as outside one.";
pub(crate) const EXITS: [&str; 4] = [
    "shown",
    "",
    "usage, setup, goal, roadmap or logbook error, or a record of what a slice stands on that does not read",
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
    (base_ref, against): (&BaseRef, &BaseRef),
    (tip, checked): (&Tip, &Checked),
    guard: Option<&PrivateGuard<'_>>,
) -> Result<DiffFacts, Failure> {
    let changed = changed_with_status(git, &checked.merge_base, OsStr::new(tip.commit.as_str()))?;
    let doc = check_doc(repo, &tip.tree);
    let files = doc
        .as_ref()
        .and_then(|doc| doc.get("size")?.get("files")?.as_u64())
        .unwrap_or_else(|| u64::try_from(changed.len()).unwrap_or(u64::MAX));
    let (given_base, other_base) = base_notes(doc.as_ref(), against);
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
    (from, tip): (&Oid, &Oid),
    (goal, slice): (&GoalName, &SliceName),
) -> bool {
    let own = map_path(goal, slice);
    let Some(fork) = merge_base(git, from, tip) else {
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

// The commit a slice's own commits come after, the branch its check is held against, and the slice
// it stands on. A record whose commit is not in the branch's history says nothing here:
// `shipit check` tells it.
fn counted_from(
    git: &Git,
    base_ref: &BaseRef,
    tip: &Oid,
    (goal, slice): (&GoalName, &SliceName),
) -> Result<(Option<Oid>, BaseRef, Option<Below>), Failure> {
    let below = read_below(git, goal, slice)?.filter(|below| git.is_ancestor(&below.commit, tip));
    let (from, against) = match &below {
        Some(below) => (Some(below.commit.clone()), below.base_ref()),
        None => (
            git.commit_of(OsStr::new(&base_ref.full())),
            base_ref.clone(),
        ),
    };
    Ok((from, against, below))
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
    let (from, against, stands_on) = counted_from(git, base_ref, &commit, (goal, slice))?;
    let (beyond, from) = from
        .and_then(|from| Some((commits_beyond(git, &commit, &from)?, from)))
        .ok_or_else(|| {
            Failure::usage(format!(
                "cannot count the commits of {commit} beyond {against}"
            ))
        })?;
    let commits = commits_made(beyond, || {
        only_the_skeleton(git, (&from, &commit), (goal, slice))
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
            (base_ref, &against),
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
        stands_on,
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
// first, before the worktree lines. Only with the record of init --private or the private coverage
// folder, so a plain committed project reads nothing more; nothing here ends status.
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

// What the private records and the base say of one repository, read once for its slices of a goal.
struct Reads<'a> {
    site: &'a Site,
    record: Option<MapRecord>,
    logs: Option<Vec<GoalLog>>,
    left: Option<&'a str>,
}

fn reads_of(site: &Site) -> Reads<'_> {
    let (record, logs) = private_reads(&site.git, &site.now);
    Reads {
        site,
        record,
        logs,
        left: private_left(&site.git, &site.now, &site.base_ref),
    }
}

type History<'a> = (&'a [Event], &'a [(OwnerFile, Vec<u64>)]);

// The facts of one element, read in its repository. With none among those given only the roadmap
// and the logbook speak: no plan and no work.
fn facts_of(
    (goals, goal): (&Goals, &GoalName),
    (history, held): History<'_>,
    (roadmap, element): (&Roadmap, &Element),
    (place, reads): (SlicePlace, Option<&Reads<'_>>),
    entries: Vec<Logged>,
) -> Result<Facts, Failure> {
    let name = element_name(element).clone();
    let branch = slice_branch(goal, &name);
    let plan_file = build_plan_path(goals, goal, &name);
    let (kind, after, meets, owns, parts, unnamed) = match element {
        Element::Proof(proof) => (
            Kind::Proof,
            proof.after.clone(),
            proof.meets.clone(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        ),
        Element::Slice(slice) => (
            Kind::Slice {
                test_drive: slice.test_drive,
            },
            slice.after.clone(),
            slice.meets.clone(),
            slice.owns.clone(),
            slice.split_into.clone(),
            unnamed_items(roadmap, &slice.name),
        ),
    };
    let (plan, work) = match (element, reads) {
        (Element::Slice(_), Some(reads)) => {
            let site = reads.site;
            let guard = private_guard(
                (reads.record.as_ref(), reads.logs.as_deref()),
                (goal, &name),
            );
            let plan = file_hash(&site.git, &plan_file).ok().map(|key| Plan {
                review: receipt_of((goals, &site.repo), ReceiptKind::PlanReview, &key),
                key: key.to_string(),
            });
            let work = work_of(
                &site.git,
                (goals, &site.repo, &site.now.used),
                &site.base_ref,
                (&branch, is_shipped(&entries)),
                (goal, &name),
                guard.as_ref(),
            )?;
            (plan, work)
        }
        (Element::Slice(_), None) | (Element::Proof(_), _) => (None, None),
    };
    let running = was_started(&entries) && !is_shipped(&entries);
    let setup = reads.map_or_else(Vec::new, |reads| {
        let mut setup = setup_lines(
            &reads.site.repo,
            (&reads.site.now, reads.record.as_ref()),
            (goal, &name),
            (running, work.as_ref()),
        );
        let left = reads
            .left
            .filter(|_| running && map_left_behind(&reads.site.git, goal, &name));
        setup.extend(left.map(|base| running_line(goal, &name, base)));
        setup
    });
    Ok(Facts {
        goal: goal.clone(),
        changes: changes_of((goals, goal), history, held, &name),
        name,
        place,
        kind,
        after,
        meets,
        branch,
        plan_path: plan_file.display().to_string(),
        plan,
        work,
        entries,
        setup,
        owns,
        parts,
        unnamed,
    })
}

fn was_started(entries: &[Logged]) -> bool {
    entries
        .iter()
        .any(|logged| matches!(logged.entry, Entry::Started { .. }))
}

// Every element of a goal, read and not judged. `homes` has the repository of each, None for a
// slice that names one the goal does not have; `lost` says why.
struct Collected<'a> {
    facts: Vec<Facts>,
    sites: Vec<Option<&'a Site>>,
    flags: Vec<String>,
    lost: Vec<String>,
    homes: Vec<(SliceName, Option<PathBuf>)>,
}

fn collect<'a>(
    sites: &'a Sites<'_>,
    goals: &Goals,
    (goal, repos, roadmap): (&GoalName, &GoalRepos, &Roadmap),
) -> Result<Collected<'a>, Failure> {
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
    let reads: Vec<Reads<'_>> = sites.there().map(reads_of).collect();
    let mut all = Collected {
        facts: Vec::new(),
        sites: Vec::new(),
        flags: Vec::new(),
        lost: Vec::new(),
        homes: Vec::new(),
    };
    for element in &roadmap.elements {
        let name = element_name(element);
        let entries: Vec<Logged> = logbook
            .iter()
            .filter(|logged| logged.slice == *name)
            .cloned()
            .collect();
        let (home, several) = match element {
            Element::Proof(_) => (Ok(repos.first()), false),
            Element::Slice(slice) => (
                slice_repo(
                    goal,
                    repos,
                    (name, slice.repo.as_ref()),
                    was_started(&entries),
                ),
                repos.is_several(),
            ),
        };
        let place = match home {
            Ok(repo) => {
                let place = sites.place_of((repo, several), (goal, name));
                all.homes.push((name.clone(), Some(place.top.clone())));
                place
            }
            Err(why) => {
                all.lost.push(why);
                all.homes.push((name.clone(), None));
                SlicePlace::default()
            }
        };
        let reads = reads.iter().find(|reads| reads.site.top == place.top);
        all.sites.push(reads.map(|reads| reads.site));
        all.facts.push(facts_of(
            (goals, goal),
            (&history, &held),
            (roadmap, element),
            (place, reads),
            entries,
        )?);
    }
    // The versions are files of the user folder: any repository gives the same hash of them.
    if let Some(site) = sites.at(repos.first()).or_else(|| sites.there().next()) {
        all.flags = flags_of(&site.git, (goals, goal), &history, &held);
    }
    Ok(all)
}

// The roadmap is the goal's own work, so the site is the one of its first repository.
fn roadmap_review_of(site: &Site, goal: &GoalName) -> RoadmapReview {
    let goals = site.found.goals();
    let Ok(file) = newest_roadmap(goals, goal) else {
        return RoadmapReview::NoRoadmap;
    };
    let Ok(key) = file_hash(&site.git, &file) else {
        return RoadmapReview::Missing;
    };
    let receipt = receipt_of((goals, &site.repo), ReceiptKind::PlanReview, &key);
    roadmap_review(receipt.as_ref(), &site.policy, key.as_str())
}

// Nothing here ends status: a history that cannot be read counts as not merged.
fn merged_of(git: &Git, base_ref: &BaseRef, fact: &Facts) -> Option<Oid> {
    let tip = branch_tip(git, &fact.branch).filter(|_| merge_is_looked_for(fact))?;
    merged_commit(git, base_ref, &tip).ok().flatten()
}

// What the slices of one goal are, each judged by its own repository. A slice whose repository is
// not among those given has no view.
pub(crate) struct JudgedGoal {
    pub(crate) goal: GoalName,
    flags: Vec<String>,
    pub(crate) views: Vec<View>,
    unfinished: Vec<Open>,
    homes: Vec<(SliceName, Option<PathBuf>)>,
}

fn judged(fact: &Facts, policy: &Policy<'_>, merged: Option<Oid>) -> View {
    let mut seen = view(fact, policy);
    seen.command = command_of((fact, &seen), policy, merged.as_ref());
    seen.merged = merged.map(|commit| commit.to_string());
    seen
}

// The open slice that one with no branch can be made on: the one slice it still waits for, once
// that one only waits for the owner's merge and its branch holds all else that this one follows.
fn below_of(
    (fact, site): (&Facts, &Site),
    all: (&[Facts], &[Option<View>]),
    (shipped, splits): (&[SliceName], &Splits),
) -> Option<Below> {
    let to_make = matches!(fact.kind, Kind::Slice { .. })
        && fact.work.is_none()
        && fact.parts.is_empty()
        && !is_shipped(&fact.entries);
    let waits = |carried| waiting_on(&fact.name, &fact.after, (carried, splits));
    if !to_make || waits(shipped).len() != 1 {
        return None;
    }
    let names = waits(&[]);
    let follows: Vec<(&SliceName, Followed)> = names
        .into_iter()
        .map(|name| {
            let found = all
                .0
                .iter()
                .zip(all.1)
                .find(|(other, _)| other.name == *name);
            let how = found.map_or(Followed::Open, |(other, seen)| {
                followed(other, seen.as_ref(), &fact.place.top)
            });
            (name, how)
        })
        .collect();
    let (slice, merges) = made_on(&follows)?;
    open_branch(&site.git, (&fact.goal, slice), &merges)
}

// Each goal is judged twice: only the first pass tells which slices are ready to ship, and the
// second gives each slice that can be made on one of them that one.
pub(crate) fn judge_goals(
    sites: &Sites<'_>,
    goals: &Goals,
    loaded: &[StoredGoal],
) -> Result<Vec<JudgedGoal>, Failure> {
    let mut all = Vec::new();
    for (goal, repos, roadmap) in loaded {
        let found = collect(sites, goals, (goal, repos, roadmap))?;
        let splits = splits(roadmap);
        let done = shipped_names(&found.facts);
        let shipped = carried(&done, &splits);
        let proven = proven(&found.facts, &shipped);
        let elements: Vec<_> = found
            .facts
            .iter()
            .map(|fact| (&fact.name, fact.unnamed.as_slice()))
            .collect();
        let unfinished = open_in_goal(&elements, &done, &splits);
        let policy_of = |setup| Policy {
            setup,
            shipped: &shipped,
            splits: &splits,
            proven: &proven,
            below: None,
        };
        let read = || found.facts.iter().zip(found.sites.iter().copied());
        let first: Vec<Option<View>> = read()
            .map(|(fact, site)| {
                let merged = merged_of(&site?.git, &site?.base_ref, fact);
                Some(judged(fact, &policy_of(&site?.policy), merged))
            })
            .collect();
        let second: Vec<Option<View>> = read()
            .map(|(fact, site)| {
                let below = below_of((fact, site?), (&found.facts, &first), (&shipped, &splits))?;
                let policy = Policy {
                    below: Some(&below),
                    ..policy_of(&site?.policy)
                };
                Some(judged(fact, &policy, None))
            })
            .collect();
        let views = first
            .into_iter()
            .zip(second)
            .filter_map(|(first, second)| second.or(first))
            .collect();
        all.push(JudgedGoal {
            goal: goal.clone(),
            flags: found.flags.into_iter().chain(found.lost).collect(),
            views,
            unfinished,
            homes: found.homes,
        });
    }
    Ok(all)
}

// The slices whose question file holds text; one that is missing or cannot be read asks nothing.
fn asked_of(goals: &[GoalView]) -> Vec<Asked> {
    goals
        .iter()
        .flat_map(|goal| goal.views.iter())
        .filter_map(|view| {
            let own = question_path(&view.name);
            let file = view.place.top.join(&own);
            let holds = read_text(&file).is_ok_and(|text| !text.trim().is_empty());
            holds.then(|| Asked {
                goal: view.goal.clone(),
                slice: view.name.clone(),
                path: match view.place.folder {
                    Some(_) => shown_from_here(&file),
                    None => own,
                },
            })
        })
        .collect()
}

// A worktree that cannot be listed adds no line and refuses nothing.
fn worktree_lines(site: &Site, stands: bool, shown: &[&GoalView]) -> Vec<String> {
    let (git, goals) = (&site.git, site.found.goals());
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
        .filter(|view| view.state == State::Shipped && view.place.top == site.top)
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
            if !held.is_empty() {
                held_line(&found.path, &held)
            } else if stands {
                removable_line(found, base.as_deref(), size(&found.path))
            } else {
                let folder = Folder {
                    worktree: shown_from_here(&found.path),
                    top: shown_from_here(&top),
                };
                removal_elsewhere(found, &folder, size(&found.path))
            }
        })
        .collect()
}

// A goal of which no slice is judged. With what could be read of it, only a branch that start would
// count holds a place; with nothing read, every branch does.
pub(crate) struct Unjudged {
    goal: GoalName,
    read: Option<(GoalRepos, Roadmap, Vec<Logged>)>,
}

impl Unjudged {
    fn holds_no_place(&self, site: &Site, goal: &GoalName, slice: &SliceName) -> bool {
        self.goal == *goal
            && self.read.as_ref().is_some_and(|(repos, roadmap, entries)| {
                let here = repos.all().find(|repo| canonical(&repo.path) == site.top);
                here.is_some_and(|here| {
                    !holds_a_place((goal, repos), (roadmap, entries), &here.name, slice)
                })
            })
    }
}

// The branches of a goal whose repository is gone or not recorded, of a goal in `faulty` and of a
// slice with no known repository are left to that goal's own line: they are neither unknown nor
// leftovers, and they still count as started. A slice of another repository is unknown in this one.
pub(crate) fn stray_branches(
    site: &Site,
    judged: &[JudgedGoal],
    faulty: &[Unjudged],
) -> Result<(Vec<Unknown>, Vec<GoalName>, Leftovers), Failure> {
    let goals = site.found.goals();
    let away_goals = site.found.away_names();
    let holds_no_place = |branch: &str| {
        parse_slice_branch(branch).is_some_and(|(goal, slice)| {
            faulty
                .iter()
                .any(|unjudged| unjudged.holds_no_place(site, &goal, &slice))
        })
    };
    let is_lost = |goal: &GoalName, slice: &SliceName| {
        judged
            .iter()
            .filter(|judged| judged.goal == *goal)
            .flat_map(|judged| &judged.homes)
            .any(|(name, home)| name == slice && home.is_none())
    };
    let (away, listed): (Vec<_>, Vec<_>) = slice_branches(&site.git)?
        .into_iter()
        .filter(|item| !holds_no_place(&item.branch))
        .partition(|item| {
            parse_slice_branch(&item.branch).is_some_and(|(goal, slice)| {
                away_goals.contains(&goal)
                    || faulty.iter().any(|unjudged| unjudged.goal == goal)
                    || is_lost(&goal, &slice)
            })
        });
    let goal_of = |branch: &str| parse_slice_branch(branch).map(|(goal, _)| goal);
    let away = away
        .iter()
        .filter_map(|item| goal_of(&item.branch))
        .collect();
    let names: Vec<(GoalName, Vec<SliceName>)> = judged
        .iter()
        .map(|judged| {
            let here = judged
                .homes
                .iter()
                .filter(|(_, home)| home.as_ref() == Some(&site.top));
            let slices = here.map(|(name, _)| name.clone()).collect();
            (judged.goal.clone(), slices)
        })
        .collect();
    let mut completed: Vec<GoalName> = listed
        .iter()
        .filter_map(|item| goal_of(&item.branch))
        .filter(|goal| {
            completed_in_user_folder(goals, goal).is_some() || completed_here(&site.repo, goal)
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

// The goal and the pull requests before this one, asked from `gh` each time: a merge or a new one
// leaves no trace here. Nothing is asked for a goal in one repository.
fn across_of(
    (goal, repos, roadmap): (&GoalName, &GoalRepos, &Roadmap),
    facts: &[Facts],
    fact: &Facts,
) -> Option<Across> {
    let here = fact.place.repo.clone()?;
    let before = |element: &Element| match element {
        Element::Proof(proof) => Before::Proof(proof.name.clone()),
        Element::Slice(slice) => {
            let home = facts.iter().find(|other| other.name == slice.name);
            let repo = home.and_then(|home| home.place.repo.clone());
            let branch = slice_branch(goal, &slice.name);
            let address = repos
                .all()
                .find(|listed| Some(&listed.name) == repo.as_ref())
                .and_then(working_copy)
                .and_then(|git| of_branch(&git, &branch));
            Before::Slice {
                slice: slice.name.clone(),
                repo,
                branch,
                address,
            }
        }
    };
    Some(Across {
        goal: goal.clone(),
        repos: repos.names(),
        here,
        after: comes_after(roadmap, &fact.name)
            .into_iter()
            .map(before)
            .collect(),
    })
}

fn summary_for(
    (goals, repo): (&Goals, &Repo),
    (goal, fact, judged, flags): (&GoalName, &Facts, &View, &[String]),
    across: Option<Across>,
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
        across,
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

// The goals of the repository stood in, and the one named when it is over several others.
fn names_with(found: &RepoGoals, flag: Option<&GoalName>) -> Vec<GoalName> {
    let mut names = found.names();
    if let Some(goal) = flag.filter(|goal| found.several(goal).is_some()) {
        names.push(goal.clone());
    }
    names.sort();
    names.dedup();
    names
}

fn stored_flag(loaded: &[StoredGoal], flag: Option<&GoalName>) -> Result<(), Failure> {
    match flag.filter(|goal| !loaded.iter().any(|(name, _, _)| name == *goal)) {
        Some(goal) => Err(Failure::usage(format!(
            "no goal named \"{goal}\" in the store"
        ))),
        None => Ok(()),
    }
}

fn summary_command(
    stand: Stand,
    (typed, flag_goal): (&str, Option<&GoalName>),
    (out, err): (&mut dyn Write, &mut dyn Write),
) -> Result<(), Failure> {
    let found = repo_goals(stand.git())?;
    if let Some(goal) = flag_goal {
        found.own(goal)?;
    }
    let goals = found.goals();
    let loaded = found.with_repos(load_goals(goals, &names_with(&found, flag_goal))?);
    stored_flag(&loaded, flag_goal)?;
    let names: Vec<GoalName> = loaded.iter().map(|(goal, _, _)| goal.clone()).collect();
    let goal = which_goal(flag_goal, stand.git().current_branch().as_deref(), &names)?;
    let (_, repos, roadmap) = loaded
        .iter()
        .find(|(name, _, _)| *name == goal)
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
    let site = site_of(slice_git(stand, &found, (&goal, roadmap), &slice)?, err)?;
    let sites = Sites::one(&site);
    let found = collect(&sites, goals, (&goal, repos, roadmap))?;
    let splits = splits(roadmap);
    let shipped = carried(&shipped_names(&found.facts), &splits);
    let fact = found
        .facts
        .iter()
        .find(|fact| fact.name == slice)
        .ok_or_else(unknown)?;
    let proven = proven(&found.facts, &shipped);
    let judged = view(
        fact,
        &Policy {
            setup: &site.policy,
            shipped: &shipped,
            splits: &splits,
            proven: &proven,
            below: None,
        },
    );
    write!(
        out,
        "{}",
        summary_for(
            (goals, &site.repo),
            (&goal, fact, &judged, &found.flags),
            across_of((&goal, repos, roadmap), &found.facts, fact),
            (
                site.policy.gate.recheck,
                matches!(site.now.used, SetupUsed::Private { .. })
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
    unknown: Vec<&'a Unknown>,
    goals: Vec<GoalJson<'a>>,
}

// Outside a repository or, with --all, in one with no setup: every goal over several in full, and
// one line for each other goal.
fn every_goal(
    args: &Args,
    failure: Failure,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), Failure> {
    if args.goal.is_some() || args.json || args.summary.is_some() {
        return Err(failure);
    }
    let open = open_goals()?;
    if open.several.is_empty() {
        write_lines(out, open.lines);
        return Ok(());
    }
    let mut wanted = Vec::new();
    let mut away = Vec::new();
    for (goal, repos) in open.several {
        match load_goal(&open.goals, &goal) {
            Ok(roadmap) => wanted.push((goal, repos, roadmap)),
            Err(why) => away.push(format!("{goal}: {}", plain(&why.message))),
        }
    }
    let scene = Scene {
        goals: open.goals,
        stood: None,
        wanted,
        away,
        after: open.lines,
    };
    show(scene, args, out, err)
}

fn write_lines(out: &mut dyn Write, lines: impl IntoIterator<Item = String>) {
    for line in lines {
        writeln!(out, "{line}").ok();
    }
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
    every_goal(args, failure, out, err)?;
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

// What one status is about: the repository stood in, the goals to judge, the lines of goals that
// cannot be judged, and the lines after all others, which are never cut.
struct Scene {
    goals: Goals,
    stood: Option<Site>,
    wanted: Vec<StoredGoal>,
    away: Vec<String>,
    after: Vec<String>,
}

fn scene_inside(git: Git, args: &Args, err: &mut dyn Write) -> Result<Scene, Failure> {
    let site = site_of(git, err)?;
    let found = &site.found;
    let flag = args.goal.as_ref();
    if let Some(goal) = flag {
        found.own(goal)?;
    }
    let names = names_with(found, flag);
    let loaded = if flag.is_some() {
        load_goals(found.goals(), &names)?
    } else {
        stored_goals(found.goals(), &names)?
    };
    let wanted = found.with_repos(loaded);
    stored_flag(&wanted, flag)?;
    Ok(Scene {
        goals: user_goals()?,
        wanted,
        away: found.away_lines(flag),
        after: elsewhere_lines(found, args),
        stood: Some(site),
    })
}

fn scene_outside(git: &Git, goal: &GoalName) -> Result<Scene, Failure> {
    let found = repo_goals(git)?;
    found.own(goal)?;
    let roadmap = load_goal(found.goals(), goal)?;
    Ok(Scene {
        goals: user_goals()?,
        stood: None,
        wanted: found.with_repos(vec![(goal.clone(), roadmap)]),
        away: Vec::new(),
        after: Vec::new(),
    })
}

// The other goals of each repository: not shown, but their slices take places there. One that
// cannot be read stops nothing, and its branches still count.
fn goals_beside(
    sites: &Sites<'_>,
    goals: &Goals,
    wanted: &[StoredGoal],
) -> (Vec<StoredGoal>, Vec<Unjudged>) {
    let mut beside: Vec<StoredGoal> = Vec::new();
    let mut unread: Vec<Unjudged> = Vec::new();
    for site in sites.there() {
        for goal in site.found.names() {
            let known = wanted
                .iter()
                .chain(&beside)
                .any(|(name, _, _)| *name == goal)
                || unread.iter().any(|unread| unread.goal == goal);
            if known {
                continue;
            }
            match load_goal(goals, &goal) {
                Ok(roadmap) => beside.extend(site.found.with_repos(vec![(goal, roadmap)])),
                Err(_why) => unread.push(Unjudged { goal, read: None }),
            }
        }
    }
    (beside, unread)
}

// The slice branches of one repository that no goal's view speaks for.
struct Stray {
    top: PathBuf,
    unknown: Vec<Unknown>,
    away: usize,
    leftovers: Leftovers,
}

struct Seen {
    views: Vec<GoalView>,
    strays: Vec<Stray>,
    // A line for each repository that cannot be read, by goal.
    faults: Vec<(GoalName, String)>,
}

fn look(sites: &Sites<'_>, goals: &Goals, wanted: Vec<StoredGoal>) -> Result<Seen, Failure> {
    let (beside, mut unjudged) = goals_beside(sites, goals, &wanted);
    let mut faults = Vec::new();
    let mut loaded = beside;
    for (goal, repos, roadmap) in wanted {
        let told = sites.faults(&goal, &repos);
        if told.is_empty() {
            loaded.push((goal, repos, roadmap));
        } else {
            faults.extend(told.into_iter().map(|line| (goal.clone(), line)));
            let entries = read_logbook(goals, &goal).ok();
            unjudged.push(Unjudged {
                goal,
                read: entries.map(|entries| (repos, roadmap, entries)),
            });
        }
    }
    loaded.sort_by(|(one, _, _), (other, _, _)| one.cmp(other));
    let judged = judge_goals(sites, goals, &loaded)?;
    let strays = sites
        .there()
        .map(|site| {
            let (unknown, away, leftovers) = stray_branches(site, &judged, &unjudged)?;
            Ok(Stray {
                top: site.top.clone(),
                unknown,
                away: away.len(),
                leftovers,
            })
        })
        .collect::<Result<_, Failure>>()?;
    let views = judged
        .into_iter()
        .zip(&loaded)
        .map(|(judged, (_, repos, _))| GoalView {
            // A goal shown has its first repository here: else it is in `faults`.
            roadmap: sites
                .at(repos.first())
                .map_or(RoadmapReview::Missing, |site| {
                    roadmap_review_of(site, &judged.goal)
                }),
            goal: judged.goal,
            flags: judged.flags,
            views: judged.views,
            unfinished: judged.unfinished,
            acts: Vec::new(),
        })
        .collect();
    Ok(Seen {
        views,
        strays,
        faults,
    })
}

// A branch no goal knows is told for each repository, by its path where status does not stand.
fn unknown_lines(strays: &[Stray], stood: Option<&Site>, args: &Args) -> Vec<String> {
    strays
        .iter()
        .flat_map(|stray| {
            let here = stood.is_some_and(|site| site.top == stray.top);
            let of = (!here).then(|| format!(" (in {})", shown_from_here(&stray.top)));
            let of = of.unwrap_or_default();
            let leftovers = (here && args.goal.is_none())
                .then(|| stray.leftovers.line())
                .flatten();
            stray
                .unknown
                .iter()
                .filter(|item| args.goal.as_ref().is_none_or(|wanted| *wanted == item.goal))
                .map(move |item| format!("{}{of}", item.line()))
                .chain(leftovers)
        })
        .collect()
}

fn show(
    scene: Scene,
    args: &Args,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), Failure> {
    let Scene {
        goals,
        stood,
        wanted,
        away,
        after,
    } = scene;
    let is_shown = |goal: &GoalName| args.goal.as_ref().is_none_or(|wanted| wanted == goal);
    let names: Vec<GoalName> = wanted
        .iter()
        .map(|(goal, _, _)| goal.clone())
        .filter(is_shown)
        .collect();
    let lists: Vec<GoalRepos> = wanted.iter().map(|(_, repos, _)| repos.clone()).collect();
    let shown_repos: Vec<&GoalRepos> = wanted
        .iter()
        .zip(&lists)
        .filter(|((goal, _, _), _)| is_shown(goal))
        .map(|(_, repos)| repos)
        .collect();
    let sites = Sites::with(stood.as_ref(), &lists, err);
    let seen = look(&sites, &goals, wanted)?;
    let faults: Vec<String> = seen
        .faults
        .into_iter()
        .filter(|(goal, _)| is_shown(goal))
        .map(|(_, line)| line)
        .collect();
    let others = unknown_lines(&seen.strays, stood.as_ref(), args);
    let stands = stood.is_some();
    let sites: Vec<Site> = {
        let others: Vec<Site> = sites.others_in_use().collect();
        let stood = stood.map(Site::in_use).transpose()?;
        stood.into_iter().chain(others).collect()
    };
    // The repository stood in, or outside any the first of the goals'.
    let main = sites.first();
    let counts: Vec<(u64, u64)> = sites
        .iter()
        .map(|site| count_at(site, &seen.views, &seen.strays))
        .collect();
    let main_count = counts.first().copied().unwrap_or((0, 0));
    let free = sites
        .iter()
        .zip(&counts)
        .map(|(site, (started, cap))| (site.top.clone(), cap.saturating_sub(*started)))
        .collect();
    // Over every goal, before `--goal` picks one, so a goal's line is the same with and without it.
    let acts = lead_acts(&seen.views, &asked_of(&seen.views), &free);
    let judged: Vec<GoalView> = seen
        .views
        .into_iter()
        .zip(acts)
        .map(|(goal, acts)| GoalView { acts, ..goal })
        .collect();
    let shown: Vec<&GoalView> = judged
        .iter()
        .filter(|goal| names.contains(&goal.goal))
        .collect();
    if args.json {
        if args.goal.is_some() && !faults.is_empty() {
            return Err(Failure::usage(faults.join("\n")));
        }
        for line in faults {
            writeln!(err, "shipit: {line}").ok();
        }
        return write_json(out, &shown, main_count, &seen.strays);
    }
    // The worktree lines are the ones to act on, so they sit under the first line; the one cut
    // is made after they are placed.
    let worktrees = site_lines(&sites, stands, &shown);
    let limit = main
        .filter(|_| !args.all)
        .map(|main| u64::from(&main.policy.owner.status_update_max_lines));
    let away: Vec<String> = faults.into_iter().chain(away).collect();
    let rendered = if shown_repos.iter().any(|repos| repos.is_several()) {
        let started = named_counts(&sites, &counts, (stands, &shown_repos));
        render_with(&shown, &others, &away, |open| {
            several_header(open, &started)
        })
    } else {
        render(&shown, &others, &away, main_count)
    };
    write_lines(out, place_worktree_lines(rendered, worktrees, limit));
    write_lines(out, after);
    Ok(())
}

// How many slices are started in one repository, and its cap.
fn count_at(site: &Site, goals: &[GoalView], strays: &[Stray]) -> (u64, u64) {
    let views: Vec<&View> = goals.iter().flat_map(|goal| goal.views.iter()).collect();
    let strays = strays.iter().filter(|stray| stray.top == site.top);
    let beside = strays.map(|stray| stray.unknown.len() + stray.away).sum();
    (
        started_count(&views_in(&views, &site.top), beside),
        site.cap(),
    )
}

// The repository stood in and each one of the goals shown, by the name the goals give it; one that
// no goal shown names goes by its folder.
fn named_counts(
    sites: &[Site],
    counts: &[(u64, u64)],
    (stands, shown): (bool, &[&GoalRepos]),
) -> Vec<(String, u64, u64)> {
    let by_goal: Vec<(PathBuf, String)> = shown
        .iter()
        .flat_map(|repos| repos.all())
        .map(|repo| (canonical(&repo.path), repo.name.clone()))
        .collect();
    sites
        .iter()
        .zip(counts)
        .enumerate()
        .filter_map(|(index, (site, (started, cap)))| {
            let name = by_goal.iter().find(|(top, _)| *top == site.top);
            let folder = || {
                let own = site.top.file_name().filter(|_| stands && index == 0);
                own.map(|name| plain(&name.to_string_lossy()))
            };
            let name = name.map(|(_, name)| name.clone()).or_else(folder)?;
            Some((name, *started, *cap))
        })
        .collect()
}

// The lines on what is left behind: the take-over of the repository stood in, then the worktrees of
// it and of each repository with a slice that is shown.
fn site_lines(sites: &[Site], stands: bool, shown: &[&GoalView]) -> Vec<String> {
    let holds_a_slice = |site: &Site| {
        shown
            .iter()
            .flat_map(|goal| goal.views.iter())
            .any(|view| view.place.top == site.top)
    };
    let stood = sites.first().filter(|_| stands);
    let worktrees = sites
        .iter()
        .enumerate()
        .map(|(index, site)| (stands && index == 0, site))
        .filter(|(stood, site)| *stood || holds_a_slice(site))
        .flat_map(|(stood, site)| worktree_lines(site, stood, shown));
    stood
        .and_then(|site| take_over_line(&site.git, &site.policy.gate.base))
        .into_iter()
        .chain(worktrees)
        .collect()
}

fn write_json(
    out: &mut dyn Write,
    shown: &[&GoalView],
    (started, cap): (u64, u64),
    strays: &[Stray],
) -> Result<(), Failure> {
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
        unknown: strays.iter().flat_map(|stray| &stray.unknown).collect(),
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
    Ok(())
}

pub(crate) fn run(
    args: &[OsString],
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), Failure> {
    let typed = args;
    let args = parse_args(typed)?;
    let stand = match stand(typed) {
        Ok(stand) => stand,
        Err(failure) => return every_goal(&args, failure, out, err),
    };
    if let Err(failure) = stand.gate() {
        return no_setup(stand.git(), &args, failure, out, err);
    }
    if let Some(slice) = &args.summary {
        return summary_command(stand, (slice, args.goal.as_ref()), (out, err));
    }
    let scene = match (stand, &args.goal) {
        (Stand::Outside(git), Some(goal)) => scene_outside(&git, goal)?,
        (Stand::Inside(git) | Stand::Outside(git), _) => scene_inside(git, &args, err)?,
    };
    show(scene, &args, out, err)
}
