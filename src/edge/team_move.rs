use std::ffi::OsStr;
use std::io::Write;
use std::path::Path;

use crate::edge::files::read_text;
use crate::edge::git::Git;
use crate::edge::places::Repo;
use crate::edge::private_map::{PrivateMap, private_folds, read_bytes, running_now};
use crate::edge::private_stop::goal_logs;
use crate::edge::projectfiles::{is_link, path_exists};
use crate::edge::slice_git::branch_tip;
use crate::edge::write::write_new;
use crate::pure::base::BranchName;
use crate::pure::branch::slice_branch;
use crate::pure::complete::{Step, coverage_commands};
use crate::pure::coverage_map::committed_fold;
use crate::pure::failure::Failure;
use crate::pure::goal::GoalName;
use crate::pure::logbook::is_shipped_by;
use crate::pure::messages::{NOT_UTF8, say};
use crate::pure::roadmap::SliceName;
use crate::pure::team_move::{
    Carry, CarryTo, TAKE_OVER_BODY, TAKE_OVER_BRANCH, TakeOver, Target, take_over_title,
};
use crate::pure::tests_ran::{MapPlace, map_path};

// A file to carry: its label, its text and where it goes.
type Found = (String, String, CarryTo);
// The running slices' files, and the slices whose worktree is missing.
type Running = (Vec<Found>, Vec<(GoalName, SliceName)>);

// Only then are the logbooks read: a committed project with no private maps reads no user folder.
pub(crate) fn has_private_coverage(git: &Git) -> Result<bool, Failure> {
    Ok(path_exists(
        &Repo::of(&git.common_dir()?).dir().join("coverage"),
    ))
}

fn private_text(git: &Git, map: &PrivateMap) -> Result<Option<String>, Failure> {
    let Some(bytes) = read_bytes(git, map)? else {
        return Ok(None);
    };
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|_why| Failure::usage(say(NOT_UTF8, &[("path", &map.place().path())])))
}

// A running slice drops out once its branch tip holds the committed map.
fn running_carries(
    git: &Git,
    top: &Path,
    running: Vec<(GoalName, SliceName)>,
) -> Result<Running, Failure> {
    let mut found = Vec::new();
    let mut no_worktree = Vec::new();
    for (goal, slice) in running {
        let committed = map_path(&goal, &slice);
        let held = branch_tip(git, &slice_branch(&goal, &slice))
            .is_some_and(|tip| git.file_exists(OsStr::new(tip.as_str()), &committed));
        if held {
            continue;
        }
        let Some(text) = private_text(git, &PrivateMap::Slice(goal.clone(), slice.clone()))? else {
            continue;
        };
        let worktree = format!(".shipit/wt/{goal}/{slice}");
        if path_exists(&top.join(&worktree)) {
            found.push((
                format!("{worktree}/{committed}"),
                text,
                CarryTo::Worktree(goal, slice),
            ));
        } else {
            no_worktree.push((goal, slice));
        }
    }
    Ok((found, no_worktree))
}

// The outermost link on the way to `label`, the file included.
fn link_on_the_way(top: &Path, label: &str) -> Option<String> {
    let parts: Vec<&Path> = Path::new(label)
        .ancestors()
        .filter(|part| !part.as_os_str().is_empty())
        .collect();
    parts
        .into_iter()
        .rev()
        .find(|part| is_link(&top.join(part)))
        .map(|part| part.display().to_string())
}

// A base file the tree lacks waits while the take-over's pull request carries it, or once its merge
// is on `origin/<base>` and not yet in the local base. A link anywhere on the way is refused, as the
// private map readers do, so nothing is read or written through one. `main` is the main working
// copy, whose index the take-over stages: none beside a bare `.git`, where the take-over is
// refused, so no file is `Unstaged` there.
fn target_of(
    git: &Git,
    main: Option<&Git>,
    top: &Path,
    base: &BranchName,
    (label, text, to): (&str, &str, &CarryTo),
) -> Result<Target, Failure> {
    if let Some(link) = link_on_the_way(top, label) {
        return Err(Failure::usage(format!(
            "{link} is a symbolic link: ShipIt writes no coverage map through a link"
        )));
    }
    let path = top.join(label);
    if path_exists(&path) {
        return Ok(if !read_text(&path).is_ok_and(|have| have == text) {
            Target::Differs
        } else if *to == CarryTo::Base
            && main.is_some_and(|main| !main.file_exists(OsStr::new(""), label))
        {
            Target::Unstaged
        } else {
            Target::Same
        });
    }
    let carried = [
        format!("refs/heads/{TAKE_OVER_BRANCH}"),
        format!("refs/remotes/origin/{TAKE_OVER_BRANCH}"),
        format!("refs/remotes/origin/{base}"),
    ]
    .iter()
    .any(|rev| git.file_exists(OsStr::new(rev), label));
    Ok(if *to == CarryTo::Base && carried {
        Target::Waiting
    } else {
        Target::Missing
    })
}

// Every fact of the take-over, read before any write. `exclude`: the `.shipit/` line is still to
// go. A private fold gets the committed second line; a slice's map is carried byte for byte.
pub(crate) fn take_over(git: &Git, base: &BranchName, exclude: bool) -> Result<TakeOver, Failure> {
    if !has_private_coverage(git)? {
        return Ok(TakeOver {
            exclude,
            carries: Vec::new(),
            no_worktree: Vec::new(),
        });
    }
    let top = git.main_top()?;
    let logs = goal_logs(git)?.logs;
    let mut found: Vec<Found> = Vec::new();
    for goal in private_folds(git)? {
        if let Some(text) = private_text(git, &PrivateMap::Fold(goal.clone()))? {
            let label = MapPlace::Folded(goal.clone()).path();
            found.push((label, committed_fold(&goal, &text), CarryTo::Base));
        }
    }
    for (goal, entries) in &logs {
        let mut shipped: Vec<&SliceName> = entries
            .iter()
            .map(|logged| &logged.slice)
            .filter(|slice| is_shipped_by(entries, slice))
            .collect();
        shipped.sort();
        shipped.dedup();
        for slice in shipped {
            if let Some(text) = private_text(git, &PrivateMap::Slice(goal.clone(), slice.clone()))?
            {
                found.push((map_path(goal, slice), text, CarryTo::Base));
            }
        }
    }
    let (running, no_worktree) = running_carries(git, &top, running_now(git, &logs))?;
    found.extend(running);
    let main = Git::at(&top).ok();
    let carries = found
        .into_iter()
        .map(|(label, text, to)| {
            let target = target_of(git, main.as_ref(), &top, base, (&label, &text, &to))?;
            Ok(Carry {
                label,
                text,
                to,
                target,
            })
        })
        .collect::<Result<_, Failure>>()?;
    Ok(TakeOver {
        exclude,
        carries,
        no_worktree,
    })
}

// New files only; the base files, with those an earlier run wrote and could not stage, are staged
// in the main working copy for one plain pull request, whose commands are printed: init never
// pushes. The maps of running slices are their makers' to commit.
pub(crate) fn apply(
    git: &Git,
    plan: &TakeOver,
    base: &BranchName,
    out: &mut dyn Write,
) -> Result<(), Failure> {
    let top = git.top();
    let missing: Vec<&Carry> = plan
        .carries
        .iter()
        .filter(|carry| carry.target == Target::Missing)
        .collect();
    for carry in &missing {
        let exists = format!("{} already exists; init never overwrites it", carry.label);
        write_new(&top.join(&carry.label), &carry.text, false, &exists)?;
    }
    for line in plan.lines() {
        writeln!(out, "{line}").ok();
    }
    let staged: Vec<&str> = plan
        .carries
        .iter()
        .filter(|carry| {
            carry.to == CarryTo::Base && matches!(carry.target, Target::Missing | Target::Unstaged)
        })
        .map(|carry| carry.label.as_str())
        .collect();
    let Some(first) = staged.first() else {
        return Ok(());
    };
    let args: Vec<&OsStr> = ["add", "--"]
        .into_iter()
        .chain(staged.iter().copied())
        .map(OsStr::new)
        .collect();
    git.output(&args).map_err(|_why| {
        Failure::usage(format!(
            "cannot stage the coverage files: git add failed; take out the ignore rule that matches {first} (git check-ignore -v {first} names it), or wait for the git command that holds the index, then run it again"
        ))
    })?;
    let mut goals: Vec<GoalName> = staged
        .iter()
        .filter_map(|label| MapPlace::parse(label))
        .map(|place| place.goal().clone())
        .collect();
    goals.sort();
    goals.dedup();
    writeln!(
        out,
        "staged {} coverage files in this working copy; run each of these alone:",
        staged.len()
    )
    .ok();
    let title = take_over_title(&goals);
    for command in coverage_commands(
        TAKE_OVER_BRANCH,
        base.as_str(),
        Step::Branch,
        &title,
        TAKE_OVER_BODY,
    ) {
        writeln!(out, "{command}").ok();
    }
    Ok(())
}
