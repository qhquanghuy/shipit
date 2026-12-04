use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::path::Path;

use crate::commands::setup::load_setup_table;
use crate::commands::status::{judge_goals, newest_goal_items, unknown_branches};
use crate::edge::clock::now_utc;
use crate::edge::git::Git;
use crate::edge::records::{
    append_line, exists, first_logged, load_goals, logbook_path, metrics_path, named_records,
    read_logbook, store_dir,
};
use crate::edge::slice_git::{create_branch_with_file, load_policy, origin_branch_of};
use crate::edge::write;
use crate::pure::agent_ledger::seconds;
use crate::pure::branch::slice_branch;
use crate::pure::coverage_map::{CoverageMap, MapItem, to_toml};
use crate::pure::failure::Failure;
use crate::pure::flags::{goal_flag, unknown_argument};
use crate::pure::goal::{DoneWhen, GoalName, QualifiedDoneWhen};
use crate::pure::goal_pick::{element_name, element_named, which_goal};
use crate::pure::logbook::{Entry, line};
use crate::pure::review::tool;
use crate::pure::roadmap::{Element, SliceName};
use crate::pure::setup::HEAD;
use crate::pure::state::{StartFacts, State, start_refusal};
use crate::pure::tests_ran::map_path;

// Anchored and ending in a slash: it never matches `.shipit/coverage/`.
const WORKTREES: [&str; 2] = ["/.shipit/wt/", "/.claude/worktrees/"];

pub(crate) const HIDDEN: bool = false;
pub(crate) const NEEDS_SETUP: bool = true;
pub(crate) const USAGE: &str = "usage: shipit start <slice> [--goal <name>]";
pub(crate) const SUMMARY: &str = "Makes the slice's branch on the base's tip with one commit, the done-when map skeleton (each item's line from the newest goal, no tests yet), written without a checkout, and logs it, refused at the parallel cap, which counts all goals; fetch first, since a goal that another clone has not pushed is not seen, and two starts at the same moment can both pass the cap. It adds /.shipit/wt/ and /.claude/worktrees/ to the git common dir's info/exclude, so the worktree it names and the worktrees of isolated agents stay out of git.";
pub(crate) const EXITS: [&str; 4] = [
    "started",
    "refused: build plan not ready, an earlier slice not shipped, the branch exists, or the cap is reached",
    "usage, setup, goal or roadmap error, or a goal name that is already used",
    "",
];

fn parse_args(args: &[OsString]) -> Result<(String, Option<GoalName>), Failure> {
    let mut goal = None;
    let mut slice = Vec::new();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.to_str() {
            Some("--goal") => goal_flag(&mut goal, rest.next(), USAGE)?,
            Some(flag) if flag.starts_with("--") => return Err(unknown_argument(arg, USAGE)),
            Some(word) => slice.push(word.to_owned()),
            None => return Err(unknown_argument(arg, USAGE)),
        }
    }
    match slice.as_slice() {
        [only] => Ok((only.clone(), goal)),
        _ => Err(Failure::usage(USAGE)),
    }
}

// A record names an older goal of the same name when the goal has no logbook line yet, or when it
// is older than the first: the goal's own records come after its first stored version. A record
// with no readable time is skipped.
fn older_record(first: Option<i64>, records: &[(&'static str, String)]) -> Option<&'static str> {
    records
        .iter()
        .find(|(_where, time)| seconds(time).is_some_and(|at| first.is_none_or(|first| at < first)))
        .map(|(found, _time)| *found)
}

// The first start of a goal claims its name: a remote branch, a metrics file or a record of an older
// goal of that name is a goal already used, so a new goal never inherits its runs or its agents.
fn refuse_used_goal(
    git: &Git,
    common: &Path,
    store: &Path,
    goal: &GoalName,
) -> Result<(), Failure> {
    let first = !read_logbook(store, goal)?
        .iter()
        .any(|logged| matches!(logged.entry, Entry::Started { .. }));
    if !first {
        return Ok(());
    }
    let used = match origin_branch_of(git, goal)? {
        Some(branch) => Some(branch),
        None if exists(&metrics_path(store, goal)) => Some(format!("metrics/{goal}.toml")),
        None => older_record(
            first_logged(store, goal),
            &named_records(common, store, goal),
        )
        .map(str::to_owned),
    };
    match used {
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

pub(crate) fn run(
    args: &[OsString],
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), Failure> {
    let git = Git::find()?;
    let (head, _table) = load_setup_table(&git, OsStr::new(HEAD))?;
    let (typed, flag_goal) = parse_args(args)?;
    let (policy, base_ref) = load_policy(&git, head, err)?;
    let common = git.common_dir()?;
    let store = store_dir(&common);
    let loaded = load_goals(&common)?;
    let names: Vec<GoalName> = loaded.iter().map(|(goal, _)| goal.clone()).collect();
    let goal = which_goal(flag_goal.as_ref(), git.current_branch().as_deref(), &names)?;
    let (_, roadmap) = loaded
        .iter()
        .find(|(name, _)| *name == goal)
        .ok_or_else(|| Failure::usage(format!("no goal named \"{goal}\" in the store")))?;
    let unknown_slice = || {
        Failure::usage(format!(
            "no slice named \"{typed}\" in the roadmap of goal \"{goal}\""
        ))
    };
    let slice = SliceName::parse(&typed).ok_or_else(unknown_slice)?;
    let (after, meets) = match element_named(roadmap, &slice).ok_or_else(unknown_slice)? {
        Element::Slice(found) => (&found.after, &found.meets),
        Element::Proof(_) => {
            return Err(Failure::usage(format!(
                "\"{typed}\" is a proof step: it has no branch to start"
            )));
        }
    };

    let goals = judge_goals(&git, &common, (&policy, &base_ref), &loaded)?;
    let unknown = unknown_branches(&git, &loaded)?;
    let views: Vec<_> = goals.iter().flat_map(|goal| goal.views.iter()).collect();
    let this = views
        .iter()
        .find(|view| view.goal == goal && view.name == slice)
        .ok_or_else(unknown_slice)?;
    let waiting: Vec<&SliceName> = roadmap
        .elements
        .iter()
        .map(element_name)
        .filter(|name| after.contains(name))
        .filter(|name| {
            views.iter().any(|view| {
                view.goal == goal && view.name == **name && view.state != State::Shipped
            })
        })
        .collect();
    let started_goals: Vec<GoalName> = views
        .iter()
        .filter(|view| view.started)
        .map(|view| view.goal.clone())
        .chain(unknown.iter().map(|item| item.goal.clone()))
        .collect();
    let cap = u64::from(&policy.agents.parallel.slices);
    let facts = StartFacts {
        view: this,
        waiting: &waiting,
        started_goals: &started_goals,
        cap,
    };
    if let Some(why) = start_refusal(&facts) {
        return Err(Failure::no(why));
    }

    refuse_used_goal(&git, &common, &store, &goal)?;

    let items = newest_goal_items(&store, &goal)
        .map_err(Failure::usage)?
        .map(|(_, items)| items)
        .unwrap_or_default();
    let skeleton = skeleton_of(meets, &items);

    for folder in WORKTREES {
        write::append_line(&common.join("info").join("exclude"), folder)?;
    }
    let branch = slice_branch(&goal, &slice);
    create_branch_with_file(
        &git,
        &branch,
        &base_ref,
        (&map_path(&goal, &slice), to_toml(&skeleton).as_bytes()),
        &format!("shipit start: done-when map skeleton of {goal}/{slice}"),
    )?;
    let entry = Entry::Started {
        branch: branch.clone(),
    };
    let text = line(&entry, &slice, &now_utc(), &tool()).map_err(Failure::usage)?;
    append_line(&logbook_path(&store, &goal), &text)?;
    // The main working copy holds the folder, whatever folder or worktree the start ran in.
    let main_top = match (common.file_name(), common.parent()) {
        (Some(name), Some(parent)) if name == ".git" => parent,
        (Some(_) | None, Some(_) | None) => git.top(),
    };
    let worktree = main_top.join(".shipit").join("wt").join(slice.to_string());
    writeln!(
        out,
        "started {slice} on {branch}; for one session per slice make its working copy: git worktree add \
         {} {branch}; an isolated maker needs none (it switches to {branch})",
        worktree.display()
    )
    .ok();
    Ok(())
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use std::collections::BTreeMap;

    use crate::pure::agent_ledger::utc_text;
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

        #[test]
        fn a_record_names_an_older_goal_iff_it_is_older_than_the_first_logbook_line(
            first in proptest::option::of(0_i64..1000),
            times in proptest::collection::vec(0_i64..1000, 0..5),
        ) {
            let records: Vec<(&'static str, String)> =
                times.iter().map(|at| ("sessions.jsonl", utc_text(*at))).collect();
            let wanted = times.iter().any(|at| first.is_none_or(|first| *at < first));
            prop_assert_eq!(older_record(first, &records).is_some(), wanted);
        }
    }
}
