use std::ffi::OsStr;
use std::io::Write;

use crate::edge::git::Git;
use crate::edge::goal_place::{RepoGoals, Stand, repo_goals, slice_git};
use crate::edge::records::load_goal;
use crate::edge::setup_file::load_setup_table;
use crate::edge::slice_git::load_policy;
use crate::pure::base::BaseRef;
use crate::pure::failure::Failure;
use crate::pure::goal::GoalName;
use crate::pure::goal_pick::{element_named, which_goal};
use crate::pure::roadmap::{Element, Roadmap, SliceName};
use crate::pure::setup::HEAD;

// One slice of a stored goal, in its own repository, with the base it is merged into.
pub(crate) struct OpenSlice {
    pub(crate) found: RepoGoals,
    pub(crate) goal: GoalName,
    pub(crate) slice: SliceName,
    pub(crate) git: Git,
    pub(crate) base_ref: BaseRef,
    pub(crate) roadmap: Roadmap,
}

pub(crate) fn open_slice(
    stand: Stand,
    (typed, flag): (&str, Option<&GoalName>),
    why_no_proof: &str,
    err: &mut dyn Write,
) -> Result<OpenSlice, Failure> {
    let found = repo_goals(stand.git())?;
    let goal = which_goal(
        flag,
        stand.git().current_branch().as_deref(),
        &found.names(),
    )?;
    found.own(&goal)?;
    let roadmap = load_goal(found.goals(), &goal)?;
    let unknown = || {
        Failure::usage(format!(
            "no slice named \"{typed}\" in the roadmap of goal \"{goal}\""
        ))
    };
    let slice = SliceName::parse(typed).ok_or_else(unknown)?;
    match element_named(&roadmap, &slice).ok_or_else(unknown)? {
        Element::Slice(_) => {}
        Element::Proof(_) => {
            return Err(Failure::usage(format!(
                "\"{slice}\" is a proof step: {why_no_proof}"
            )));
        }
    }
    let git = slice_git(stand, &found, (&goal, &roadmap), &slice)?;
    let (head, _table) = load_setup_table(&git, OsStr::new(HEAD))?;
    let (_policy, base_ref) = load_policy(&git, head, err)?;
    Ok(OpenSlice {
        found,
        goal,
        slice,
        git,
        base_ref,
        roadmap,
    })
}
