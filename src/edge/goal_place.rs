use crate::edge::git::Git;
use crate::edge::home::user_folder;
use crate::edge::places::{Goals, Repo};
use crate::edge::records::goal_names;
use crate::pure::failure::Failure;
use crate::pure::goal::GoalName;
use crate::pure::goal_repo::GoalRepo;
use crate::pure::session::project_of;
use crate::pure::user_folder::NO_USER_FOLDER;

// The goals of the user folder, seen from one repository.
pub(crate) struct RepoGoals {
    goals: Goals,
    #[expect(dead_code, reason = "a stub: claim reads it once it is made")]
    here: GoalRepo,
    found: Vec<GoalName>,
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

pub(crate) fn repo_goals(git: &Git) -> Result<RepoGoals, Failure> {
    let goals = user_folder().ok_or_else(|| Failure::usage(NO_USER_FOLDER))?;
    let here = this_repo(git)?;
    let found = goal_names(&goals);
    Ok(RepoGoals { goals, here, found })
}

impl RepoGoals {
    pub(crate) fn goals(&self) -> &Goals {
        &self.goals
    }

    pub(crate) fn names(&self) -> Vec<GoalName> {
        self.found.clone()
    }
}

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "a stub until store put goal calls it")
)]
#[expect(clippy::unnecessary_wraps, reason = "a stub until the next commit")]
pub(crate) fn claim(_found: &RepoGoals, _repo: &Repo, _goal: &GoalName) -> Result<(), Failure> {
    Ok(())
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
