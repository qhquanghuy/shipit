use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::path::Path;

use crate::commands::status::{judge_goals, newest_goal_items, stray_branches};
use crate::edge::clock::now_utc;
use crate::edge::files::read_text;
use crate::edge::git::Git;
use crate::edge::goal_place::{StoredGoal, repo_goals, slice_git, stand};
use crate::edge::places::Goals;
use crate::edge::private_map::{map_label, read_map_bytes, write_map};
use crate::edge::records::{
    append_logbook, build_plan_path, exists, load_goal, load_goals, mark_started, metrics_path,
    old_metrics_path, old_used_path, read_logbook, used_path,
};
use crate::edge::setup_file::{Loaded, load_chosen};
use crate::edge::site::{Site, Sites, site_of};
use crate::edge::slice_git::{
    changed_with_status, create_branch_at, create_branch_with_file, origin_branch_of,
};
use crate::edge::stands_on::record_below;
use crate::edge::worktrees::ensure_slice_worktree;
use crate::edge::write;
use crate::pure::base::BaseRef;
use crate::pure::branch::slice_branch;
use crate::pure::complete::{NameTraces, used_by};
use crate::pure::coverage_map::{CoverageMap, MapItem, to_toml};
use crate::pure::failure::Failure;
use crate::pure::flags::slice_and_goal;
use crate::pure::goal::{DoneWhen, GoalName, QualifiedDoneWhen};
use crate::pure::goal_pick::{element_name, element_named, which_goal};
use crate::pure::logbook::{Entry, Logged, is_shipped_by, line};
use crate::pure::overlap::{Owner, overlap_refusal};
use crate::pure::plan_files::{PlanFiles, files_of};
use crate::pure::receipt::Oid;
use crate::pure::review::tool;
use crate::pure::roadmap::{Element, Roadmap, SliceName, splits};
use crate::pure::setup::HEAD;
use crate::pure::setup_source::SetupSource;
use crate::pure::stands_on::Below;
use crate::pure::state::{StartFacts, View, carried, start_refusal, waiting_on};
use crate::pure::tests_ran::map_path;
use crate::pure::text::comma_list;
use crate::pure::worktrees::slice_worktree;

// Anchored and ending in a slash: it never matches `.shipit/coverage/`.
const WORKTREES: [&str; 2] = ["/.shipit/wt/", "/.claude/worktrees/"];

pub(crate) const HIDDEN: bool = false;
pub(crate) const NEEDS_SETUP: bool = true;
pub(crate) const USAGE: &str = "usage: shipit start <slice> [--goal <name>]";
pub(crate) const SUMMARY: &str = "Makes the slice's branch on the base's tip with one commit, the done-when map skeleton (each item's line from the newest goal, no tests yet), written without a checkout, and logs it, and makes the slice's worktree on that branch at .shipit/wt/<goal>/<slice> under the main working copy (when git cannot, it warns and the start stands), refused at the parallel cap, which counts all goals but the branches of completed goals, and while a started, unshipped slice of any goal owns paths that overlap its own, or when a file that its build plan names has changed on the base since the plan was read (a build plan that names no files starts with a note); a slice that waits for one other slice only, of the same repository, is made on the open branch of that one once it is ready to ship and its branch here holds the merge of every other slice that this one follows: the branch then starts at that head, .git/shipit/stands-on/<goal>/<slice>.toml records it, the build plan is compared with it, and the paths of that one slice may overlap; fetch first, since a goal that another clone has not pushed is not seen, and two starts at the same moment can both pass the cap. It adds /.shipit/wt/ and /.claude/worktrees/ to the git common dir's info/exclude, so the worktree it makes and the worktrees of isolated agents stay out of git. With a private setup the branch is that starting commit with no commit of its own, and the map skeleton is .git/shipit/coverage/<goal>/<slice>.toml, written only when no file is there. With --goal it also runs from a folder outside any repository. A slice of a goal over several repositories is started in its own repository, by that repository's setup.";
pub(crate) const EXITS: [&str; 4] = [
    "started",
    "refused: a split slice, build plan not ready, a slice it follows that is neither shipped nor ready to ship, the branch exists, the cap is reached, a started slice owns overlapping paths, or a file its build plan names has changed",
    "usage, setup, goal or roadmap error, a build plan whose list of files cannot be read, or a goal name that is already used",
    "",
];

// A started branch whose goal or slice the store no longer lists has no paths to compare.
fn started_owner<'a>(loaded: &'a [StoredGoal], view: &'a View) -> Option<Owner<'a>> {
    let (_, _, roadmap) = loaded.iter().find(|(name, _, _)| *name == view.goal)?;
    match element_named(roadmap, &view.name)? {
        Element::Slice(slice) => Some(Owner {
            goal: &view.goal,
            slice: &view.name,
            owns: &slice.owns,
        }),
        Element::Proof(_) => None,
    }
}

fn overlap_with_started(
    loaded: &[StoredGoal],
    views: &[&View],
    (this, below): (&Owner<'_>, Option<&Below>),
) -> Option<String> {
    // The files of the slice it is made on are in its branch already.
    let is_below =
        |view: &View| below.is_some_and(|on| view.goal == *this.goal && view.name == on.slice);
    let started: Vec<Owner<'_>> = views
        .iter()
        .filter(|view| view.started && !is_below(view))
        .filter_map(|view| started_owner(loaded, view))
        .collect();
    overlap_refusal(this, &started)
}

// Over several repositories each one counts its own starts for its remote branch and old files, so
// that a start in one leaves that guard on in the others. Only the name of a view is read: a
// shipped slice no longer reads as started.
fn refuse_used_goal(
    site: &Site,
    (entries, views): (&[Logged], &[&View]),
    goal: &GoalName,
) -> Result<(), Failure> {
    let (git, repo, goals) = (&site.git, &site.repo, site.found.goals());
    let several = site.found.several(goal).is_some();
    let here = |slice: &SliceName| {
        !several
            || views
                .iter()
                .any(|view| view.goal == *goal && view.name == *slice)
    };
    let starts = || {
        entries
            .iter()
            .filter(|logged| matches!(logged.entry, Entry::Started { .. }))
    };
    // The record and the mark in the user folder are the whole goal's: a start anywhere claims them.
    let unclaimed = starts().next().is_none();
    let traces = NameTraces {
        started: starts().any(|logged| here(&logged.slice)),
        branch: origin_branch_of(git, goal)?,
        kept: unclaimed && exists(&metrics_path(goals, goal))
            || exists(&old_metrics_path(repo, goal)),
        marked: unclaimed && exists(&used_path(goals, goal)) || exists(&old_used_path(repo, goal)),
    };
    match used_by(goal, traces) {
        Some(used) => Err(Failure::usage(format!(
            "goal \"{goal}\" is already used ({used}): pick another goal name; if the remote \
             branches are new, fetch first"
        ))),
        None => Ok(()),
    }
}

// One item for each id the slice meets: the goal's line when the goal has the id and the line has
// words (a map's text is never empty), and no test yet.
fn skeleton_of(meets: &[QualifiedDoneWhen], items: &[(DoneWhen, String)]) -> CoverageMap {
    CoverageMap {
        items: meets
            .iter()
            .map(|item| {
                let text = items
                    .iter()
                    .find(|(id, line)| *id == item.id && !line.is_empty())
                    .map(|(_, line)| line.clone());
                (
                    item.id,
                    MapItem {
                        text,
                        tests: Vec::new(),
                    },
                )
            })
            .collect(),
    }
}

fn tip_of(git: &Git, base: &BaseRef) -> Result<Oid, Failure> {
    git.commit_of(OsStr::new(&base.full()))
        .ok_or_else(|| Failure::usage(format!("{base} is not a commit")))
}

// What a slice waits for, in the roadmap's order. By the logbook: a slice it follows may be in
// another repository, which has no view here.
fn still_open<'a>(
    roadmap: &'a Roadmap,
    (slice, after): (&SliceName, &[SliceName]),
    entries: &[Logged],
) -> Vec<&'a SliceName> {
    let splits = splits(roadmap);
    let names = || roadmap.elements.iter().map(element_name);
    let shipped: Vec<SliceName> = names()
        .filter(|name| is_shipped_by(entries, name))
        .cloned()
        .collect();
    let unfinished = waiting_on(slice, after, (&carried(&shipped, &splits), &splits));
    names().filter(|name| unfinished.contains(name)).collect()
}

// A build plan from before the Files part was asked for has nothing to compare: a note, no refusal.
fn refuse_old_plan(
    site: &Site,
    (goal, slice): (&GoalName, &SliceName),
    target: &Oid,
    err: &mut dyn Write,
) -> Result<(), Failure> {
    let text = read_text(&build_plan_path(site.found.goals(), goal, slice))?;
    let plan = files_of(&text).map_err(|problems| {
        Failure::usage(format!(
            "the build plan of {slice} has a Files part that cannot be read: {}",
            problems.join("; ")
        ))
    })?;
    let Some(plan) = plan else {
        writeln!(
            err,
            "shipit: the build plan of {slice} names no files, so changes since its review are not looked for"
        )
        .ok();
        return Ok(());
    };
    match plan_out_of_date(&site.git, (slice, &plan), target)? {
        Some(why) => Err(Failure::no(why)),
        None => Ok(()),
    }
}

// The refusal, or None when the build plan is up to date with the target. The trees are compared,
// so the commit it was read at need not be an ancestor of the target.
fn plan_out_of_date(
    git: &Git,
    (slice, plan): (&SliceName, &PlanFiles),
    target: &Oid,
) -> Result<Option<String>, Failure> {
    let commit = &plan.commit;
    if git.commit_of(OsStr::new(commit.as_str())).is_none() {
        return Ok(Some(format!(
            "the build plan of {slice} was read at {commit}, which this repository does not have; update the build plan to {target} first (shipit-slice, step 2)"
        )));
    }
    let changed: Vec<String> = changed_with_status(git, commit, OsStr::new(target.as_str()))?
        .into_iter()
        .map(|(_status, path)| path)
        .collect();
    let touched = plan.touched(&changed);
    Ok((!touched.is_empty()).then(|| {
        format!(
            "files that the build plan of {slice} names changed since {commit}: {}; update the build plan to {target} first (shipit-slice, step 2)",
            comma_list(&touched)
        )
    }))
}

fn log_start(
    goals: &Goals,
    (goal, slice): (&GoalName, &SliceName),
    branch: String,
) -> Result<(), Failure> {
    let entry = Entry::Started { branch };
    let text = line(&entry, slice, &now_utc(), &tool()).map_err(Failure::usage)?;
    append_logbook(goals, goal, &text)
}

// The start stands whether or not git could make the folder; each failure text says what to do.
fn tell_started(
    git: &Git,
    (slice, branch, below): (&SliceName, &str, Option<&Below>),
    worktree: &Path,
    (out, err): (&mut dyn Write, &mut dyn Write),
) {
    let on = below.map_or_else(String::new, |below| {
        format!(", made on {} until that one is merged", below.branch)
    });
    let told = match ensure_slice_worktree(git, worktree, branch) {
        Ok(path) => writeln!(
            out,
            "started {slice} on {branch}{on}; its worktree: {}",
            path.display()
        ),
        Err(failure) => {
            writeln!(
                err,
                "shipit: could not make the slice's worktree: {}",
                failure.message
            )
            .ok();
            writeln!(out, "started {slice} on {branch}{on}")
        }
    };
    told.ok();
}

// A committed setup's branch gets one commit with the map skeleton. A private one's map goes to
// the git folder first: a rerun keeps a map with no branch, and refuses a branch that exists. A
// map already there is somebody's: the skeleton would drop its tests.
fn make_branch(
    git: &Git,
    source: SetupSource,
    (goal, slice, branch): (&GoalName, &SliceName, &str),
    (at, skeleton): ((&BaseRef, &Oid), &CoverageMap),
    out: &mut dyn Write,
) -> Result<(), Failure> {
    match source {
        SetupSource::Committed => create_branch_with_file(
            git,
            branch,
            at,
            (&map_path(goal, slice), to_toml(skeleton).as_bytes()),
            &format!("shipit start: done-when map skeleton of {goal}/{slice}"),
        ),
        SetupSource::Private => {
            if read_map_bytes(git, goal, slice)?.is_some() {
                writeln!(
                    out,
                    "kept the coverage map already at {}",
                    map_label(goal, slice)
                )
                .ok();
            } else {
                write_map(git, goal, slice, &to_toml(skeleton))?;
            }
            create_branch_at(git, branch, at)
        }
    }
}

pub(crate) fn run(
    args: &[OsString],
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), Failure> {
    let stand = stand(args)?;
    stand.gate()?;
    let (typed, flag_goal) = slice_and_goal(args, USAGE)?;
    let found = repo_goals(stand.git())?;
    let branch = stand.git().current_branch();
    let goal = which_goal(flag_goal.as_ref(), branch.as_deref(), &found.names())?;
    found.own(&goal)?;
    let roadmap = load_goal(found.goals(), &goal)?;
    let unknown_slice = || {
        Failure::usage(format!(
            "no slice named \"{typed}\" in the roadmap of goal \"{goal}\""
        ))
    };
    let slice = SliceName::parse(&typed).ok_or_else(unknown_slice)?;
    let (after, meets, owns) = match element_named(&roadmap, &slice).ok_or_else(unknown_slice)? {
        Element::Slice(found) => (&found.after, &found.meets, &found.owns),
        Element::Proof(_) => {
            return Err(Failure::usage(format!(
                "\"{typed}\" is a proof step: it has no branch to start"
            )));
        }
    };

    // From here on only the slice's repository is read: its setup, base, store and branches.
    let git = slice_git(stand, &found, (&goal, &roadmap), &slice)?;
    let Loaded { source, .. } = load_chosen(&git, OsStr::new(HEAD))?;
    let site = site_of(git, err)?;
    let found = &site.found;
    let goals = found.goals();
    let loaded = found.with_repos(load_goals(goals, &found.names())?);
    let judged = judge_goals(&Sites::one(&site), goals, &loaded)?;
    let (unknown, away, _leftovers) = stray_branches(&site, &judged, &[])?;
    let views: Vec<_> = judged.iter().flat_map(|goal| goal.views.iter()).collect();
    let this = views
        .iter()
        .find(|view| view.goal == goal && view.name == slice)
        .ok_or_else(unknown_slice)?;
    let entries = read_logbook(goals, &goal)?;
    let waiting = match &this.below {
        Some(_) => Vec::new(),
        None => still_open(&roadmap, (&slice, after), &entries),
    };
    let started_goals: Vec<GoalName> = views
        .iter()
        .filter(|view| view.started)
        .map(|view| view.goal.clone())
        .chain(unknown.into_iter().map(|item| item.goal).chain(away))
        .collect();
    let site = site.in_use()?;
    let (git, repo, goals) = (&site.git, &site.repo, site.found.goals());
    let facts = StartFacts {
        view: this,
        waiting: &waiting,
        started_goals: &started_goals,
        cap: site.cap(),
    };
    if let Some(why) = start_refusal(&facts) {
        return Err(Failure::no(why));
    }
    let this_owner = Owner {
        goal: &goal,
        slice: &slice,
        owns,
    };
    if let Some(why) = overlap_with_started(&loaded, &views, (&this_owner, this.below.as_ref())) {
        return Err(Failure::no(why));
    }

    refuse_used_goal(&site, (&entries, &views), &goal)?;
    // One commit for the comparison, the record and the branch: the open branch may move meanwhile.
    let (from, target) = match &this.below {
        Some(below) => (below.base_ref(), below.commit.clone()),
        None => (site.base_ref.clone(), tip_of(git, &site.base_ref)?),
    };
    refuse_old_plan(&site, (&goal, &slice), &target, err)?;

    let items = newest_goal_items(goals, &goal)
        .map_err(Failure::usage)?
        .map(|(_, items)| items)
        .unwrap_or_default();
    let skeleton = skeleton_of(meets, &items);

    let branch = slice_branch(&goal, &slice);
    mark_started(repo, &goal, &slice)?;
    // Before the branch, so that none is ever there without the record of what it stands on.
    record_below(git, (&goal, &slice), this.below.as_ref())?;
    make_branch(
        git,
        source,
        (&goal, &slice, &branch),
        ((&from, &target), &skeleton),
        out,
    )?;
    log_start(goals, (&goal, &slice), branch.clone())?;
    // After the branch: a failed start leaves no exclude lines; the branch plumbing never read them.
    let exclude = git.common_dir()?.join("info").join("exclude");
    for folder in WORKTREES {
        write::append_line(&exclude, folder)?;
    }
    // The main working copy holds the folder, whatever folder or worktree the start ran in.
    let worktree = slice_worktree(&git.main_top()?, &goal, &slice);
    tell_started(
        git,
        (&slice, &branch, this.below.as_ref()),
        &worktree,
        (out, err),
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use std::collections::BTreeMap;

    use crate::pure::goal::parse_done_when;

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_skeleton_item_carries_the_goal_line_when_it_has_words(
            meets in proptest::collection::btree_set(1_u64..8, 0..5),
            goal in proptest::collection::btree_map(1_u64..8, "( ?[a-z]{1,4}){0,3}", 0..6),
        ) {
            let id = |n: &u64| parse_done_when(&format!("DW{n}")).expect("an id");
            let name = GoalName::parse("demo").expect("a goal name");
            let meets: Vec<QualifiedDoneWhen> =
                meets.iter().map(|n| QualifiedDoneWhen::of(&name, id(n))).collect();
            let items: Vec<(DoneWhen, String)> =
                goal.iter().map(|(n, line)| (id(n), line.clone())).collect();
            let skeleton = skeleton_of(&meets, &items);
            let wanted: BTreeMap<DoneWhen, MapItem> = meets
                .iter()
                .map(|item| {
                    let text = items
                        .iter()
                        .find(|(known, line)| *known == item.id && !line.is_empty())
                        .map(|(_, line)| line.clone());
                    (item.id, MapItem { text, tests: Vec::new() })
                })
                .collect();
            prop_assert_eq!(skeleton.items, wanted);
        }
    }
}
