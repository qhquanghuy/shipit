use std::ffi::{OsStr, OsString};
use std::io::Write;

use crate::commands::setup::load_setup_table;
use crate::edge::git::Git;
use crate::edge::goal_place::{Stand, goal_git, repo_goals, slice_git, stand};
use crate::edge::records::load_goal;
use crate::pure::failure::Failure;
use crate::pure::flags::{goal_flag, once};
use crate::pure::goal::GoalName;
use crate::pure::goal_pick::element_named;
use crate::pure::packs::pack_text;
use crate::pure::roadmap::SliceName;
use crate::pure::setup::HEAD;

pub(crate) const HIDDEN: bool = false;
pub(crate) const NEEDS_SETUP: bool = true;
pub(crate) const USAGE: &str = "usage: shipit pack [--goal <name> [--slice <name>]]";
pub(crate) const SUMMARY: &str = "Prints the setup's domain pack, then each add-on of packs.addons, in that order: the rules the maker, the planner and the informed reviewer read at their start. With --goal and --slice it reads the setup of the repository that holds the slice, with --goal alone that of the goal's first repository; with --goal it also runs from a folder outside any repository.";
pub(crate) const EXITS: [&str; 4] = [
    "printed",
    "",
    "usage error, a goal or slice that is not in the store or whose repository is not there, a missing or invalid setup file, or a domain pack this binary does not hold",
    "",
];

// The goal and the slice, in either order; a slice alone could be of any goal.
fn parse_args(args: &[OsString]) -> Result<Option<(GoalName, Option<String>)>, Failure> {
    let (mut goal, mut slice) = (None, None);
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--goal") => goal_flag(&mut goal, args.next(), USAGE)?,
            Some(flag @ "--slice") => once(&mut slice, flag, args.next(), USAGE)?,
            Some(_) | None => return Err(Failure::usage(USAGE)),
        }
    }
    match goal {
        Some(goal) => Ok(Some((goal, slice))),
        None if slice.is_none() => Ok(None),
        None => Err(Failure::usage(USAGE)),
    }
}

// The repository whose rules the work follows: the slice's, or the first one for the goal's own.
fn git_for(stand: Stand, goal: &GoalName, typed: Option<&str>) -> Result<Git, Failure> {
    let found = repo_goals(stand.git())?;
    found.own_stored(goal)?;
    let Some(typed) = typed else {
        return goal_git(stand, &found, goal);
    };
    let roadmap = load_goal(found.goals(), goal)?;
    let slice = SliceName::parse(typed)
        .filter(|slice| element_named(&roadmap, slice).is_some())
        .ok_or_else(|| {
            Failure::usage(format!(
                "no slice named \"{typed}\" in the roadmap of goal \"{goal}\""
            ))
        })?;
    slice_git(stand, &found, (goal, &roadmap), &slice)
}

pub(crate) fn run(
    args: &[OsString],
    out: &mut dyn Write,
    _err: &mut dyn Write,
) -> Result<(), Failure> {
    let asked = parse_args(args)?;
    let stand = stand(args)?;
    stand.gate()?;
    let git = match asked {
        Some((goal, slice)) => git_for(stand, &goal, slice.as_deref())?,
        None => stand.into_git(),
    };
    let (setup, _table) = load_setup_table(&git, OsStr::new(HEAD))?;
    let text = pack_text(setup.packs.domain.as_str(), &setup.packs.addons)?;
    write!(out, "{text}").ok();
    Ok(())
}
