use std::ffi::OsStr;

use crate::edge::git::Git;
use crate::edge::run::run_words;
use crate::pure::base::BranchName;
use crate::pure::complete::{PullRequest, Step, coverage_branch};
use crate::pure::goal::GoalName;
use crate::pure::ship_across::our_pull_request;

fn gh(git: &Git, args: &[&str]) -> Result<String, String> {
    let words: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
    let mut kept: Vec<u8> = Vec::new();
    let (code, _) = run_words(git.top(), OsStr::new("gh"), &words, &[], Some(&mut kept))
        .map_err(|not_started| not_started.message)?;
    let text = String::from_utf8_lossy(&kept);
    let last = text
        .lines()
        .map(str::trim)
        .rfind(|line| !line.is_empty())
        .unwrap_or_default()
        .to_owned();
    if code == 0 {
        Ok(last)
    } else {
        Err(format!(
            "gh {} failed (exit {code}): {last}",
            args.join(" ")
        ))
    }
}

fn git_ok(git: &Git, args: &[&str]) -> bool {
    let words: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
    git.output(&words).is_ok()
}

// The pull request of a branch of this repository; None also with no `gh`, login or network.
pub(crate) fn of_branch(git: &Git, branch: &str) -> Option<String> {
    let listed = gh(
        git,
        &[
            "pr",
            "list",
            "--head",
            branch,
            "--state",
            "all",
            "--json",
            "url,state,isCrossRepository",
        ],
    );
    our_pull_request(&listed.ok()?)
}

// The only place that runs gh for a pull request. The fold is already staged; gh and the remote are
// checked before the branch is made, so a machine without them keeps the staged fold as it is.
pub(crate) fn open(
    git: &Git,
    goal: &GoalName,
    base: &BranchName,
    title: &str,
    body: &str,
) -> PullRequest {
    let left = |why: &str, next: Step| PullRequest::Left {
        why: why.to_owned(),
        next,
    };
    if gh(git, &["auth", "status"]).is_err() {
        return left("gh is not on the PATH or not logged in", Step::Branch);
    }
    if !git_ok(git, &["remote", "get-url", "origin"]) {
        return left("the repository has no remote named origin", Step::Branch);
    }
    let branch = coverage_branch(goal);
    if !git_ok(git, &["switch", "-c", &branch]) {
        return left(&format!("git switch -c {branch} failed"), Step::Branch);
    }
    if !git_ok(git, &["commit", "-m", title]) {
        return left("git commit failed", Step::Commit);
    }
    let pushed = git_ok(git, &["push", "-u", "origin", &branch]);
    let opened = if pushed {
        gh(
            git,
            &[
                "pr",
                "create",
                "--base",
                base.as_str(),
                "--head",
                &branch,
                "--title",
                title,
                "--body",
                body,
            ],
        )
        .map_or_else(
            |why| PullRequest::Left {
                why,
                next: Step::Pr,
            },
            PullRequest::Opened,
        )
    } else {
        left("git push failed", Step::Push)
    };
    // The working copy goes back to the base; a failed switch leaves it on the branch.
    git_ok(git, &["switch", base.as_str()]);
    opened
}
