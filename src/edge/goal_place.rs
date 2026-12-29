#![expect(
    clippy::disallowed_methods,
    reason = "this module compares the canonical paths of the goals' repositories"
)]

use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};

use crate::edge::git::Git;
use crate::edge::git_hooks::{plan_hook, run_hook};
use crate::edge::home::user_folder;
use crate::edge::places::{Goals, Repo};
use crate::edge::records::{
    WriteNew, completed_here, completed_in_user_folder, exists, goal_has_history, goal_names,
    hinted, keep_beside, load_goal, old_goal_names, old_goals_dir, put_new, read_logbook,
    read_store_text, store_file, write_text_atomic,
};
use crate::edge::setup_file::{load_chosen, load_setup_table};
use crate::pure::failure::Failure;
use crate::pure::flags::goal_in;
use crate::pure::goal::GoalName;
use crate::pure::goal_pick::element_named;
use crate::pure::goal_repo::{
    Found, GoalRepo, GoalRepos, REPOS_FILE, Ready, RepoFacts, RepoName, Whereabouts, goal_line,
    kept_refusal, next_repos, no_copy_line, old_goals_refusal, own_refusal, parse_repos,
    repos_toml, runs_no_slice, same_repository, slice_repo, unrecorded_line, used_refusal,
};
use crate::pure::hooks::{GitHook, installed};
use crate::pure::logbook::Entry;
use crate::pure::roadmap::{Element, Roadmap, SliceName, repo_problems};
use crate::pure::session::project_of;
use crate::pure::setup::HEAD;
use crate::pure::user_folder::NO_USER_FOLDER;

// The goals of the user folder, seen from one repository.
pub(crate) struct RepoGoals {
    goals: Goals,
    here: GoalRepo,
    found: Vec<(GoalName, Whereabouts)>,
}

// The name is the folder of the main working copy; a name that is not UTF-8 is shown lossy.
fn this_repo(git: &Git) -> Result<GoalRepo, Failure> {
    let path = git.main_top()?;
    let name = project_of(&git.common_dir()?).unwrap_or_else(|| {
        path.file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    });
    Ok(GoalRepo { name, path })
}

// A symlinked folder is the same repository; a path that is gone compares as written.
pub(crate) fn canonical(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_why| path.to_path_buf())
}

fn repos_parts(goal: &GoalName) -> [String; 3] {
    ["goals".to_owned(), goal.to_string(), REPOS_FILE.to_owned()]
}

// The list of a goal's repos.toml; a file that is not there or cannot be read is an error.
pub(crate) fn recorded(goals: &Goals, goal: &GoalName) -> Result<GoalRepos, Failure> {
    let parts = repos_parts(goal);
    let text = read_store_text(goals, &parts)?;
    parse_repos(&text).map_err(|why| {
        let path = store_file(goals, &parts);
        Failure::usage(format!("{} cannot be read: {why}", path.display()))
    })
}

fn place_of(goals: &Goals, goal: &GoalName, here: Option<&Path>) -> Whereabouts {
    let Ok(repos) = recorded(goals, goal) else {
        return Whereabouts::Unrecorded;
    };
    if repos.is_several() {
        let here = repos
            .all()
            .any(|repo| Some(canonical(&repo.path).as_path()) == here);
        return Whereabouts::Several { repos, here };
    }
    let repo = repos.first().clone();
    match fs::canonicalize(&repo.path) {
        Err(_why) => Whereabouts::Missing(repo),
        Ok(path) if Some(path.as_path()) != here => Whereabouts::Elsewhere(repo),
        Ok(_path) if names_repositories(goals, goal) => {
            Whereabouts::Unlisted(store_file(goals, &repos_parts(goal)))
        }
        Ok(_path) => Whereabouts::Here,
    }
}

// A roadmap that cannot be read names none: the command that needs it says why.
fn names_repositories(goals: &Goals, goal: &GoalName) -> bool {
    load_goal(goals, goal).is_ok_and(|roadmap| !repo_problems(&roadmap, None).is_empty())
}

fn places(goals: &Goals, here: Option<&Path>) -> Vec<(GoalName, Whereabouts)> {
    goal_names(goals)
        .into_iter()
        .map(|goal| {
            let place = place_of(goals, &goal, here);
            (goal, place)
        })
        .collect()
}

pub(crate) fn user_goals() -> Result<Goals, Failure> {
    user_folder().ok_or_else(|| Failure::usage(NO_USER_FOLDER))
}

fn no_goal(goal: &GoalName) -> Failure {
    Failure::usage(format!("no goal named \"{goal}\" in the store"))
}

fn not_utf8(path: &Path) -> Failure {
    Failure::usage(format!("the path {} is not UTF-8", path.display()))
}

// A goal left in the repository by 0.3.0 stops every goal command there: read nowhere, it would
// look like no goal at all, and a check would pass without it.
pub(crate) fn repo_goals(git: &Git) -> Result<RepoGoals, Failure> {
    let repo = Repo::of(&git.common_dir()?);
    let old = old_goal_names(&repo);
    if !old.is_empty() {
        return Err(Failure::usage(old_goals_refusal(
            &old_goals_dir(&repo),
            &old,
        )));
    }
    let goals = user_goals()?;
    let here = this_repo(git)?;
    let found = places(&goals, Some(&canonical(&here.path)));
    Ok(RepoGoals { goals, here, found })
}

// The repository a command stands in: the folder's, whatever the goal is, else one of the goal's.
pub(crate) enum Stand {
    Inside(Git),
    Outside(Git),
}

impl Stand {
    pub(crate) const fn git(&self) -> &Git {
        match self {
            Self::Inside(git) | Self::Outside(git) => git,
        }
    }

    pub(crate) fn into_git(self) -> Git {
        match self {
            Self::Inside(git) | Self::Outside(git) => git,
        }
    }

    // The setup of the folder comes before every other error of a command that needs one. Outside
    // no folder has a setup, and a broken one never stops work in another repository of the goal.
    pub(crate) fn gate(&self) -> Result<(), Failure> {
        match self {
            Self::Inside(git) => load_setup_table(git, OsStr::new(HEAD)).map(|_loaded| ()),
            Self::Outside(_) => Ok(()),
        }
    }
}

// The goal is read early only outside a repository, so the order of the errors in one stays.
pub(crate) fn stand(args: &[OsString]) -> Result<Stand, Failure> {
    let outside = match Git::find() {
        Ok(git) => return Ok(Stand::Inside(git)),
        Err(failure) => failure,
    };
    let goal = goal_in(args).ok_or(outside)?;
    let goals = user_goals()?;
    if !goal_names(&goals).contains(&goal) {
        return Err(no_goal(&goal));
    }
    let repos = recorded(&goals, &goal).map_err(|_why| Failure::usage(unrecorded_line(&goal)))?;
    let first = repos.first();
    repos
        .all()
        .find_map(working_copy)
        .map(Stand::Outside)
        .ok_or_else(|| {
            let missing = Whereabouts::Missing(first.clone());
            Failure::usage(
                goal_line(&goal, &missing)
                    .filter(|_| !repos.is_several())
                    .unwrap_or_else(|| no_copy_line(&goal, &first.name, &first.path)),
            )
        })
}

// For a check that reads no repository unless a goal is named: outside one, with no goal, none.
pub(crate) fn stand_if_needed(args: &[OsString]) -> Result<Option<Stand>, Failure> {
    if goal_in(args).is_some() {
        return stand(args).map(Some);
    }
    Ok(Git::find().ok().map(Stand::Inside))
}

// The main working copy of a goal's repository. `Git::at` climbs: a plain folder inside another
// repository is no working copy.
pub(crate) fn working_copy(repo: &GoalRepo) -> Option<Git> {
    let git = Git::at(&repo.path).ok()?;
    let own = canonical(git.top()) == canonical(&repo.path);
    own.then(|| Git::at(&git.main_top().ok()?).ok()).flatten()
}

// The repository of the goal's own work: its roadmap, that one's plan review, a proof step.
pub(crate) fn goal_git(stand: Stand, found: &RepoGoals, goal: &GoalName) -> Result<Git, Failure> {
    match found.several(goal) {
        None => Ok(stand.into_git()),
        Some(repos) => git_of(stand, goal, repos.first()),
    }
}

// The repository that holds the slice; a proof step is the goal's own work.
pub(crate) fn slice_git(
    stand: Stand,
    found: &RepoGoals,
    of: (&GoalName, &Roadmap),
    slice: &SliceName,
) -> Result<Git, Failure> {
    match found.repo_of(of, slice)? {
        None => Ok(stand.into_git()),
        Some(repo) => git_of(stand, of.0, repo),
    }
}

// The folder's own working copy when it is that repository, so a linked worktree stays the one.
fn git_of(stand: Stand, goal: &GoalName, repo: &GoalRepo) -> Result<Git, Failure> {
    let git = stand.into_git();
    if canonical(&git.main_top()?) == canonical(&repo.path) {
        return Ok(git);
    }
    working_copy(repo).ok_or_else(|| Failure::usage(no_copy_line(goal, &repo.name, &repo.path)))
}

// Outside any repository: the goals over several, which have no one repository to go to, and one
// line for each other goal; each by name.
pub(crate) struct OpenGoals {
    pub(crate) goals: Goals,
    pub(crate) several: Vec<(GoalName, GoalRepos)>,
    pub(crate) lines: Vec<String>,
}

pub(crate) fn open_goals() -> Result<OpenGoals, Failure> {
    let goals = user_goals()?;
    let mut several = Vec::new();
    let mut lines = Vec::new();
    for (goal, place) in places(&goals, None) {
        match place {
            Whereabouts::Several { repos, .. } => several.push((goal, repos)),
            Whereabouts::Here
            | Whereabouts::Elsewhere(_)
            | Whereabouts::Missing(_)
            | Whereabouts::Unrecorded
            | Whereabouts::Unlisted(_) => lines.extend(goal_line(&goal, &place)),
        }
    }
    if several.is_empty() && lines.is_empty() {
        lines.push(format!("no open goal in {}", goals.dir().display()));
    }
    Ok(OpenGoals {
        goals,
        several,
        lines,
    })
}

impl RepoGoals {
    pub(crate) fn goals(&self) -> &Goals {
        &self.goals
    }

    pub(crate) fn here(&self) -> &GoalRepo {
        &self.here
    }

    pub(crate) fn names(&self) -> Vec<GoalName> {
        self.found
            .iter()
            .filter(|(_, place)| is_here(place))
            .map(|(goal, _)| goal.clone())
            .collect()
    }

    // The goals that are this repository's to show and that no command here can take.
    fn away(&self) -> impl Iterator<Item = &(GoalName, Whereabouts)> {
        self.found.iter().filter(|(_, place)| {
            matches!(
                place,
                Whereabouts::Missing(_) | Whereabouts::Unrecorded | Whereabouts::Unlisted(_)
            )
        })
    }

    // Filtered as the unknown branches are, though `own` has refused a named goal that is away.
    pub(crate) fn away_lines(&self, wanted: Option<&GoalName>) -> Vec<String> {
        self.away()
            .filter(|(goal, _)| wanted.is_none_or(|wanted| wanted == goal))
            .filter_map(|(goal, place)| goal_line(goal, place))
            .collect()
    }

    // A goal in `away` is in `away_lines` already.
    pub(crate) fn elsewhere_lines(&self) -> Vec<String> {
        self.found
            .iter()
            .filter(|(_, place)| {
                matches!(
                    place,
                    Whereabouts::Elsewhere(_) | Whereabouts::Several { here: false, .. }
                )
            })
            .filter_map(|(goal, place)| goal_line(goal, place))
            .collect()
    }

    pub(crate) fn away_names(&self) -> Vec<GoalName> {
        self.away().map(|(goal, _)| goal.clone()).collect()
    }

    fn place(&self, goal: &GoalName) -> Option<&Whereabouts> {
        self.found
            .iter()
            .find(|(name, _)| name == goal)
            .map(|(_, place)| place)
    }

    // A name with no folder passes: the loader then says the store has no such goal.
    pub(crate) fn own(&self, goal: &GoalName) -> Result<(), Failure> {
        let refusal = self.place(goal).and_then(|place| own_refusal(goal, place));
        refusal.map_or(Ok(()), |text| Err(Failure::usage(text)))
    }

    // `own` for a command that may load no goal: no loader refuses an unknown name after it.
    pub(crate) fn own_stored(&self, goal: &GoalName) -> Result<(), Failure> {
        self.own(goal)?;
        self.place(goal)
            .map_or_else(|| Err(no_goal(goal)), |_| Ok(()))
    }

    // `own`, but an unlisted goal passes: its goal and roadmap are stored and read here, and no
    // slice of it is judged.
    pub(crate) fn own_or_shared(&self, goal: &GoalName) -> Result<(), Failure> {
        if matches!(self.place(goal), Some(Whereabouts::Unlisted(_))) {
            return Ok(());
        }
        self.own(goal)
    }

    // `own` for the commands that run no slice of a goal over several yet.
    pub(crate) fn own_single(&self, goal: &GoalName) -> Result<(), Failure> {
        self.own(goal)?;
        self.several(goal).map_or(Ok(()), |repos| {
            Err(Failure::usage(runs_no_slice(goal, repos)))
        })
    }

    // A check judges the folder it runs in, so it never goes to the slice's repository.
    pub(crate) fn slice_here(
        &self,
        (goal, roadmap): (&GoalName, &Roadmap),
        slice: &SliceName,
    ) -> Result<(), Failure> {
        if element_named(roadmap, slice).is_none() {
            return Ok(());
        }
        match self.repo_of((goal, roadmap), slice)? {
            Some(repo) if canonical(&repo.path) != canonical(&self.here.path) => {
                Err(Failure::usage(format!(
                    "slice \"{slice}\" of goal \"{goal}\" is in repository {} ({}), not in this one",
                    repo.name,
                    repo.path.display()
                )))
            }
            Some(_) | None => Ok(()),
        }
    }

    // None in a goal of one repository, where nothing is to be found out.
    fn repo_of(
        &self,
        (goal, roadmap): (&GoalName, &Roadmap),
        slice: &SliceName,
    ) -> Result<Option<&GoalRepo>, Failure> {
        let Some(repos) = self.several(goal) else {
            return Ok(None);
        };
        let named = match element_named(roadmap, slice) {
            Some(Element::Slice(found)) => found.repo.as_ref(),
            Some(Element::Proof(_)) => return Ok(Some(repos.first())),
            None => {
                return Err(Failure::usage(format!(
                    "no slice named \"{slice}\" in the roadmap of goal \"{goal}\""
                )));
            }
        };
        let started = read_logbook(&self.goals, goal)?
            .iter()
            .any(|logged| logged.slice == *slice && matches!(logged.entry, Entry::Started { .. }));
        slice_repo(goal, repos, (slice, named), started)
            .map(Some)
            .map_err(Failure::usage)
    }

    // Each goal with its repositories: this one for a goal in one repository.
    pub(crate) fn with_repos(&self, loaded: Vec<(GoalName, Roadmap)>) -> Vec<StoredGoal> {
        loaded
            .into_iter()
            .map(|(goal, roadmap)| {
                let repos = self.several(&goal).cloned();
                let repos = repos.unwrap_or_else(|| GoalRepos::one(self.here.clone()));
                (goal, repos, roadmap)
            })
            .collect()
    }

    pub(crate) fn several(&self, goal: &GoalName) -> Option<&GoalRepos> {
        if let Some(Whereabouts::Several { repos, .. }) = self.place(goal) {
            Some(repos)
        } else {
            None
        }
    }
}

pub(crate) type StoredGoal = (GoalName, GoalRepos, Roadmap);

const fn is_here(place: &Whereabouts) -> bool {
    matches!(
        place,
        Whereabouts::Here | Whereabouts::Several { here: true, .. }
    )
}

// A goal whose repos.toml names this repository: the only goal a hook reads or writes, so that a
// note or a run never reaches a goal of the same name of another repository.
pub(crate) struct OwnedGoal {
    goals: Goals,
    goal: GoalName,
}

impl OwnedGoal {
    pub(crate) fn goals(&self) -> &Goals {
        &self.goals
    }

    pub(crate) fn name(&self) -> &GoalName {
        &self.goal
    }
}

// One goal's repos.toml only: a hook lists no other goal, and a goal left in the old place stops
// nothing.
pub(crate) fn owned_goal(git: &Git, goal: GoalName) -> Result<Option<OwnedGoal>, Failure> {
    let goals = user_goals()?;
    let here = canonical(&git.main_top()?);
    let owned = is_here(&place_of(&goals, &goal, Some(&here)));
    Ok(owned.then_some(OwnedGoal { goals, goal }))
}

// The goal's repos.toml names this repository (a later version of the same goal), or another.
fn judge_owner(found: &RepoGoals, goal: &GoalName) -> Result<GoalRepos, Failure> {
    let owner = recorded(&found.goals, goal)?;
    let here = canonical(&found.here.path);
    if owner.all().any(|repo| canonical(&repo.path) == here) {
        Ok(owner)
    } else {
        Err(Failure::usage(used_refusal(goal, &owner.first().path)))
    }
}

pub(crate) fn repository_at(path: &Path) -> Result<Git, Failure> {
    Git::at(path)
        .map_err(|_why| Failure::usage(format!("{} is not a git repository", path.display())))
}

// The --repo list: the main working copy of each path, each repository once, this one among them.
pub(crate) fn given_repos(
    found: &RepoGoals,
    flags: &[(RepoName, PathBuf)],
) -> Result<GoalRepos, Failure> {
    let entries = flags
        .iter()
        .map(|(name, path)| {
            Ok(GoalRepo {
                name: name.to_string(),
                path: repository_at(path)?.main_top()?,
            })
        })
        .collect::<Result<Vec<_>, Failure>>()?;
    let given = GoalRepos::of(entries).map_err(Failure::usage)?;
    each_once(&given)?;
    let here = canonical(&found.here.path);
    if !given.all().any(|repo| canonical(&repo.path) == here) {
        return Err(Failure::usage(format!(
            "this repository ({}) is not in the --repo list: store the goal from one of its repositories",
            found.here.path.display()
        )));
    }
    Ok(given)
}

// A goal names a repository once, whatever path leads to it.
pub(crate) fn each_once(repos: &GoalRepos) -> Result<(), Failure> {
    let paths: Vec<PathBuf> = repos.all().map(|repo| canonical(&repo.path)).collect();
    let named: Vec<(&str, &Path)> = repos
        .all()
        .zip(&paths)
        .map(|(repo, path)| (repo.name.as_str(), path.as_path()))
        .collect();
    same_repository(&named).map_or(Ok(()), |twice| Err(Failure::usage(twice)))
}

// Each repository as its main working copy is now, read only: the setup every command there
// reads, and then its git hooks. A path with no working copy to read is as good as gone.
pub(crate) fn repo_facts(repos: &GoalRepos) -> Result<Vec<RepoFacts>, Failure> {
    repos
        .all()
        .map(|repo| {
            let found = match working_copy(repo) {
                None => Found::Gone,
                Some(git) => Found::There {
                    canonical: canonical(git.top()),
                    setup: ready(&git)?,
                },
            };
            Ok(RepoFacts {
                name: repo.name.clone(),
                path: repo.path.clone(),
                found,
            })
        })
        .collect()
}

// The inner error is the message of loading the setup.
fn ready(git: &Git) -> Result<Result<Ready, String>, Failure> {
    let loaded = match load_chosen(git, OsStr::new(HEAD)) {
        Ok(loaded) => loaded,
        Err(why) => return Ok(Err(why.message)),
    };
    let hooks = [GitHook::Push, GitHook::Commit]
        .into_iter()
        .map(|hook| {
            let (manager, step) = plan_hook(git, hook)?;
            Ok((
                hook,
                installed(hook, &manager, &step, &run_hook(git, hook)?),
            ))
        })
        .collect::<Result<_, Failure>>()?;
    Ok(Ok(Ready {
        source: loaded.source,
        hooks,
    }))
}

// No completed goal of one of these repositories holds the name; `repo` is this repository's.
fn free_in<'a>(
    found: &RepoGoals,
    repo: &Repo,
    goal: &GoalName,
    entries: impl IntoIterator<Item = &'a GoalRepo>,
) -> Result<(), Failure> {
    let here = canonical(&found.here.path);
    for entry in entries {
        let used = if canonical(&entry.path) == here {
            completed_here(repo, goal)
        } else {
            completed_here(&Repo::of(&Git::at(&entry.path)?.common_dir()?), goal)
        };
        if used {
            return Err(Failure::usage(used_refusal(goal, &entry.path)));
        }
    }
    Ok(())
}

// A later version of a goal, put from one of its repositories. One entry, this repository alone,
// keeps the recorded list; a --repo list, of two or more, replaces it as far as next_repos allows.
fn relist(
    found: &RepoGoals,
    repo: &Repo,
    goal: &GoalName,
    given: &GoalRepos,
) -> Result<(), Failure> {
    let old = judge_owner(found, goal)?;
    if !given.is_several() {
        return Ok(());
    }
    let known = |path: &Path| {
        let path = canonical(path);
        old.all().find(|entry| canonical(&entry.path) == path)
    };
    let given = given.map_paths(|entry| known(&entry.path).unwrap_or(entry).path.clone());
    let added = given.all().filter(|entry| known(&entry.path).is_none());
    free_in(found, repo, goal, added)?;
    let started = read_logbook(&found.goals, goal)?
        .iter()
        .any(|logged| matches!(logged.entry, Entry::Started { .. }));
    let next =
        next_repos(&old, &given, started).ok_or_else(|| Failure::no(kept_refusal(goal, &old)))?;
    if next != old {
        set_repos(&found.goals, goal, &next)?;
    }
    Ok(())
}

pub(crate) fn claim(found: &RepoGoals, repo: &Repo, goal: &GoalName) -> Result<(), Failure> {
    claim_repos(found, repo, goal, &GoalRepos::one(found.here.clone()))
}

// The hard link of repos.toml is the claim: of two sessions that store one name at once exactly
// one links it. A bare folder, which a crash can leave, is taken by the next claim; a folder with
// a history and no repos.toml (the upgrade's mv before store repo) is not.
pub(crate) fn claim_repos(
    found: &RepoGoals,
    repo: &Repo,
    goal: &GoalName,
    given: &GoalRepos,
) -> Result<(), Failure> {
    let parts = repos_parts(goal);
    if exists(&store_file(&found.goals, &parts)) {
        return relist(found, repo, goal, given);
    }
    if let Some(by) = completed_in_user_folder(&found.goals, goal) {
        return Err(Failure::usage(used_refusal(goal, &by)));
    }
    free_in(found, repo, goal, given.all())?;
    if goal_has_history(&found.goals, goal) {
        return Err(Failure::usage(unrecorded_line(goal)));
    }
    match put_new(&found.goals, &parts, &file_text(given)?) {
        Ok(_path) => Ok(()),
        Err(WriteNew::Exists) => relist(found, repo, goal, given),
        Err(WriteNew::Cannot(failure)) => Err(hinted(&found.goals)(failure)),
    }
}

fn file_text(repos: &GoalRepos) -> Result<String, Failure> {
    repos_toml(repos).ok_or_else(|| {
        let odd = repos.all().find(|repo| repo.path.to_str().is_none());
        not_utf8(&odd.unwrap_or(repos.first()).path)
    })
}

// The whole list is written, so that no entry is lost; the old file is replaced whole.
pub(crate) fn set_repos(goals: &Goals, goal: &GoalName, repos: &GoalRepos) -> Result<(), Failure> {
    let file = store_file(goals, &repos_parts(goal));
    write_text_atomic(&file, &file_text(repos)?).map_err(hinted(goals))
}

// The main working copy of the repository becomes the goal's. A file that cannot be read may
// have listed several repositories, so it is kept beside the new one, at the path returned.
pub(crate) fn set_repo(
    goals: &Goals,
    goal: &GoalName,
    git: &Git,
) -> Result<(GoalRepo, Option<PathBuf>), Failure> {
    let repo = this_repo(git)?;
    let kept = if recorded(goals, goal).is_ok() {
        None
    } else {
        keep_beside(&store_file(goals, &repos_parts(goal))).map_err(hinted(goals))?
    };
    set_repos(goals, goal, &GoalRepos::one(repo.clone()))?;
    Ok((repo, kept))
}

#[cfg(test)]
#[expect(
    clippy::disallowed_methods,
    reason = "the test reads the scratch user folder"
)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::{Arc, Barrier};
    use std::thread;

    use super::*;
    use crate::edge::testing::scratch;

    // A property cannot draw a race: eight claims of one name meet at a barrier.
    #[test]
    fn two_sessions_that_store_one_goal_name_at_once_leave_one_owner() {
        let dir = scratch("claim-race");
        let user = dir.join("shipit");
        let gate = Arc::new(Barrier::new(8));
        let claims: Vec<_> = (0..8)
            .map(|n| {
                let (user, dir, gate) = (user.clone(), dir.clone(), Arc::clone(&gate));
                thread::spawn(move || {
                    let found = RepoGoals {
                        goals: Goals::user(user),
                        here: GoalRepo {
                            name: n.to_string(),
                            path: PathBuf::from(format!("/r/{n}")),
                        },
                        found: Vec::new(),
                    };
                    let goal = GoalName::parse("demo").expect("a goal name");
                    let repo = Repo::of(&dir.join(format!("r{n}")));
                    gate.wait();
                    (n, claim(&found, &repo, &goal))
                })
            })
            .collect();
        let results: Vec<_> = claims
            .into_iter()
            .map(|claim| claim.join().expect("a claim"))
            .collect();
        let winners: Vec<_> = results.iter().filter(|(_, got)| got.is_ok()).collect();
        assert_eq!(winners.len(), 1, "{results:?}");
        let winner = winners.first().map(|(n, _)| *n).expect("one winner");
        let refusal = Failure::usage(format!(
            "goal \"demo\" is already used (/r/{winner}): pick another goal name"
        ));
        for (n, got) in &results {
            if *n != winner {
                assert_eq!(got, &Err(Failure::usage(refusal.message.clone())));
            }
        }
        let folder = user.join("goals").join("demo");
        let text = fs::read_to_string(folder.join("repos.toml")).expect("the claim");
        assert!(text.contains(&format!("path = \"/r/{winner}\"")), "{text}");
        let left: Vec<_> = fs::read_dir(&folder)
            .expect("lists")
            .filter_map(Result::ok)
            .map(|entry| entry.file_name())
            .collect();
        assert_eq!(left, ["repos.toml"]);
        fs::remove_dir_all(&dir).ok();
    }
}
