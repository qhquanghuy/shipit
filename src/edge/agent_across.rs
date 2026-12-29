use std::ffi::OsStr;
use std::path::Path;

use crate::edge::git::Git;
use crate::edge::goal_place::{
    Stand, canonical, goal_git, recorded, repo_goals, repository_at, slice_git, user_goals,
    working_copy,
};
use crate::edge::hook_process::{exists, shipit_project};
use crate::edge::records::{goal_dir, goal_names, load_goal};
use crate::edge::setup_file::has_setup;
use crate::pure::agent_across::{By, GoalIs, Named, Work, judged_by};
use crate::pure::failure::Failure;
use crate::pure::goal::GoalName;
use crate::pure::goal_repo::{GoalRepos, REPOS_FILE, Whereabouts, goal_line, no_copy_line};
use crate::pure::roadmap::repo_problems;
use crate::pure::setup::{HEAD, SETUP_PATH};

// Which repository judges an agent of a role: the session's folder, with what the store says of the
// goal that the start names, or another one.
pub(crate) enum Judged {
    Here(GoalIs),
    There(Git),
}

// In the words of the goal commands.
fn refused(goal: &GoalName, place: &Whereabouts) -> Failure {
    Failure::usage(goal_line(goal, place).unwrap_or_default())
}

// The repositories of the goal that the start names, when the store has it. With no user folder
// there is no store, and in a repository the gates of the folder then give the first message.
fn stored(goal: &GoalName, inside: bool) -> Result<Option<GoalRepos>, Failure> {
    let goals = match user_goals() {
        Ok(goals) => goals,
        Err(_why) if inside => return Ok(None),
        Err(why) => return Err(why),
    };
    if !goal_names(&goals).contains(goal) {
        return Ok(None);
    }
    let file = goal_dir(&goals, goal).join(REPOS_FILE);
    if !exists(&file) {
        return Err(refused(goal, &Whereabouts::Unrecorded));
    }
    let repos = recorded(&goals, goal)?;
    // A slice can belong to a repository that a list of one lost, so no folder may judge it.
    let lost = !repos.is_several()
        && load_goal(&goals, goal).is_ok_and(|roadmap| !repo_problems(&roadmap, None).is_empty());
    if lost {
        return Err(refused(goal, &Whereabouts::Unlisted(file)));
    }
    Ok(Some(repos))
}

fn main_copy(path: &Path) -> Result<Git, Failure> {
    Git::at(&repository_at(path)?.main_top()?)
}

fn only_repository(goal: &GoalName, repos: &GoalRepos) -> Result<Git, Failure> {
    let repo = repos.first();
    working_copy(repo).ok_or_else(|| refused(goal, &Whereabouts::Missing(repo.clone())))
}

fn one_of_several(work: &Work, repos: &GoalRepos, here: Option<Git>) -> Result<Git, Failure> {
    let stand = match here {
        Some(git) => Stand::Inside(git),
        None => Stand::Outside(repos.all().find_map(working_copy).ok_or_else(|| {
            let first = repos.first();
            Failure::usage(no_copy_line(work.goal(), &first.name, &first.path))
        })?),
    };
    let found = repo_goals(stand.git())?;
    match work {
        Work::Goal(goal) => goal_git(stand, &found, goal),
        Work::Slice(goal, slice) => {
            let roadmap = load_goal(found.goals(), goal)?;
            slice_git(stand, &found, (goal, &roadmap), slice)
        }
    }
}

// The line of the prompt never moves the work of a goal: it may only repeat its repository.
fn same_as_line(line: Option<&str>, cwd: &Path, work: &Work, git: &Git) -> Result<(), Failure> {
    let Some(path) = line else {
        return Ok(());
    };
    let (named, own) = (main_copy(&cwd.join(path))?.main_top()?, git.main_top()?);
    if canonical(&named) == canonical(&own) {
        return Ok(());
    }
    Err(Failure::usage(format!(
        "the shipit-repo line names {}, and {work} is in {}",
        named.display(),
        own.display()
    )))
}

fn same_repository(git: &Git, other: &Git) -> Result<bool, Failure> {
    Ok(canonical(&git.common_dir()?) == canonical(&other.common_dir()?))
}

// The repository that judged the start of an agent of the goal, by its git folder in the record:
// `here` when it is that one, else the goal's.
pub(crate) fn judged_then(
    goal: &GoalName,
    common: &Path,
    here: Option<Git>,
) -> Result<Git, Failure> {
    let common = canonical(common);
    let own = |git: &Git| git.common_dir().is_ok_and(|dir| canonical(&dir) == common);
    if let Some(git) = here.filter(own) {
        return Ok(git);
    }
    let repos = recorded(&user_goals()?, goal)?;
    let found = repos.all().filter_map(working_copy).find(own);
    found.ok_or_else(|| {
        Failure::usage(format!(
            "goal {goal} has no git working copy of {}",
            common.display()
        ))
    })
}

// Outside the table of `judged_by` nothing falls back to the session's folder, and never to the
// first repository: a start judged by the setup of another repository would show no error. So a goal
// whose list of repositories cannot be read, or lost one, is refused from any folder.
pub(crate) fn judged(named: &Named<'_>, cwd: &Path) -> Result<Judged, String> {
    find(named, cwd).map_err(|failure| failure.message)
}

fn find(named: &Named<'_>, cwd: &Path) -> Result<Judged, Failure> {
    let here = Git::at(cwd).ok();
    let work = named.work.as_ref();
    let found = work.map_or(Ok(None), |work| stored(work.goal(), here.is_some()))?;
    let goal = match &found {
        None => GoalIs::Unknown,
        Some(repos) if repos.is_several() => GoalIs::Several,
        Some(_) => GoalIs::One,
    };
    let by = judged_by(named, here.is_some(), goal).map_err(Failure::usage)?;
    let git = match (by, work, &found) {
        (By::Folder, _, _) => return Ok(Judged::Here(goal)),
        (By::Line(path), _, _) => main_copy(&cwd.join(path))?,
        (By::First | By::Slice, Some(work), Some(repos)) => {
            let git = if repos.is_several() {
                one_of_several(work, repos, Git::at(cwd).ok())?
            } else {
                only_repository(work.goal(), repos)?
            };
            same_as_line(named.line.unwrap_or_default(), cwd, work, &git)?;
            git
        }
        (By::NoGoal, Some(work), _) => {
            return Err(Failure::usage(format!(
                "no goal named \"{}\" in the store",
                work.goal()
            )));
        }
        (By::First | By::Slice | By::NoGoal, _, _) => {
            return Err(Failure::usage("the start names no goal"));
        }
    };
    if let Some(here) = &here
        && same_repository(here, &git)?
    {
        return Ok(Judged::Here(goal));
    }
    // A line never takes a start out of the gates of the project that the session is in.
    let needs_setup = !matches!(by, By::Line(_)) || here.as_ref().is_some_and(shipit_project);
    if needs_setup && !has_setup(&git, OsStr::new(HEAD)) && !exists(&git.top().join(SETUP_PATH)) {
        return Err(Failure::usage(format!(
            "no ShipIt setup in {}",
            git.top().display()
        )));
    }
    Ok(Judged::There(git))
}
