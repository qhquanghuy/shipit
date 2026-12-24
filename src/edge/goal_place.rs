use crate::edge::git::Git;
use crate::edge::home::user_folder;
use crate::edge::places::Goals;
use crate::edge::records::goal_names;
use crate::pure::failure::Failure;
use crate::pure::goal::GoalName;
use crate::pure::user_folder::NO_USER_FOLDER;

// The goals of the user folder, seen from one repository.
pub(crate) struct RepoGoals {
    goals: Goals,
    found: Vec<GoalName>,
}

pub(crate) fn repo_goals(_git: &Git) -> Result<RepoGoals, Failure> {
    let goals = user_folder().ok_or_else(|| Failure::usage(NO_USER_FOLDER))?;
    let found = goal_names(&goals);
    Ok(RepoGoals { goals, found })
}

impl RepoGoals {
    pub(crate) fn goals(&self) -> &Goals {
        &self.goals
    }

    pub(crate) fn names(&self) -> Vec<GoalName> {
        self.found.clone()
    }
}
