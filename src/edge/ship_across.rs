use crate::edge::git::Git;
use crate::edge::goal_place::{Stand, canonical, working_copy};
use crate::pure::goal::GoalName;
use crate::pure::goal_repo::{GoalRepo, GoalRepos, no_copy_line};

// The folder's own working copy when it is that repository, so that a completion from a slice's
// worktree is refused as in a goal of one repository; else the main one.
pub(crate) fn repo_gits(
    stand: &Stand,
    goal: &GoalName,
    repos: &GoalRepos,
) -> Vec<(GoalRepo, Result<Git, String>)> {
    let own = stand.git().main_top().ok().map(|top| canonical(&top));
    repos
        .all()
        .map(|repo| {
            let git = if own.as_deref() == Some(canonical(&repo.path).as_path()) {
                Git::at(stand.git().top()).ok()
            } else {
                working_copy(repo)
            };
            let git = git.ok_or_else(|| no_copy_line(goal, &repo.name, &repo.path));
            (repo.clone(), git)
        })
        .collect()
}
