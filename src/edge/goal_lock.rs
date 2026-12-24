#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "this is the module that holds a goal's lock file"
)]

use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::Duration;

use crate::edge::places::Goals;
use crate::edge::records::{goal_dir, hinted};
use crate::pure::failure::Failure;
use crate::pure::goal::GoalName;

const TRIES: u32 = 40;
const PAUSE: Duration = Duration::from_millis(50);

// The lock is the file's existence, so it is made with create_new and gone when this drops.
#[derive(Debug)]
pub(crate) struct GoalLock {
    path: PathBuf,
}

impl Drop for GoalLock {
    fn drop(&mut self) {
        fs::remove_file(&self.path).ok();
    }
}

pub(crate) fn lock_path(goals: &Goals, goal: &GoalName) -> PathBuf {
    goal_dir(goals, goal).join("logbook.lock")
}

// A holder that was killed leaves the file, and a dead process is not told from a live one here,
// so the message names the file for the owner to delete.
fn held(path: &Path, goal: &GoalName) -> Failure {
    let by = fs::read_to_string(path).unwrap_or_default();
    let pid = by.trim();
    let who = if pid.is_empty() {
        String::new()
    } else {
        format!(" (process {pid})")
    };
    Failure::usage(format!(
        "goal {goal} is locked by another shipit log{who}: {} exists; try again, and if no \
         shipit log is running, delete that file",
        path.display()
    ))
}

pub(crate) fn lock_goal(goals: &Goals, goal: &GoalName) -> Result<GoalLock, Failure> {
    let path = lock_path(goals, goal);
    for attempt in 0..TRIES {
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                let lock = GoalLock { path };
                file.write_all(std::process::id().to_string().as_bytes())
                    .map_err(|_why| hinted(goals)(cannot(&lock.path)))?;
                return Ok(lock);
            }
            Err(why) if why.kind() == ErrorKind::AlreadyExists => {
                if attempt + 1 < TRIES {
                    sleep(PAUSE);
                }
            }
            Err(_why) => return Err(hinted(goals)(cannot(&path))),
        }
    }
    Err(held(&path, goal))
}

fn cannot(path: &Path) -> Failure {
    Failure::usage(format!("cannot lock {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edge::testing::scratch;

    #[test]
    fn a_held_lock_refuses_a_second_and_a_dropped_one_lets_it_in() {
        let root = scratch("lock");
        let goals = Goals::user(root.join("shipit"));
        let goal = GoalName::parse("demo").expect("a goal name");
        fs::create_dir_all(goal_dir(&goals, &goal)).expect("makes the goal");
        let first = lock_goal(&goals, &goal).expect("locks");
        let refused = lock_goal(&goals, &goal).expect_err("held");
        assert!(
            refused.message.contains("delete that file"),
            "{}",
            refused.message
        );
        drop(first);
        assert!(!lock_path(&goals, &goal).exists());
        drop(lock_goal(&goals, &goal).expect("locks again"));
        fs::remove_dir_all(&root).ok();
    }
}
