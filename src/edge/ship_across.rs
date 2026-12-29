use std::ffi::OsStr;

use crate::edge::git::Git;
use crate::edge::goal_place::{Stand, canonical, working_copy};
use crate::edge::slice_git::{map_paths_at, parents};
use crate::pure::complete::coverage_branch;
use crate::pure::goal::GoalName;
use crate::pure::goal_repo::{GoalRepo, GoalRepos, no_copy_line};
use crate::pure::receipt::Oid;
use crate::pure::setup::HEAD;
use crate::pure::ship_across::Branch;

// Read against HEAD, which is the base branch here. What git cannot tell is somebody else's.
pub(crate) fn coverage_branch_now(git: &Git, goal: &GoalName, folded: &str) -> Branch {
    let name = format!("refs/heads/{}", coverage_branch(goal));
    let Some(tip) = git.commit_of(OsStr::new(&name)) else {
        return Branch::Missing;
    };
    let on_base = |commit: &Oid| {
        git.commit_of(OsStr::new(HEAD))
            .is_some_and(|head| git.is_ancestor(commit, &head))
    };
    if on_base(&tip) {
        return Branch::Empty;
    }
    let one_commit = parents(git, &tip).is_ok_and(|before| match before.as_slice() {
        [parent] => on_base(parent),
        _ => false,
    });
    let rev = OsStr::new(tip.as_str());
    let holds = git.show_file(rev, &format!(".shipit/coverage/{goal}.toml"))
        == Some(folded.as_bytes().to_vec());
    let slice_maps = format!(".shipit/coverage/{goal}/");
    let folded_all = map_paths_at(git, rev)
        .is_ok_and(|paths| !paths.iter().any(|path| path.starts_with(&slice_maps)));
    if one_commit && holds && folded_all {
        Branch::HoldsTheFold
    } else {
        Branch::Other
    }
}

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
