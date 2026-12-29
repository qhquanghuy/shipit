use std::ffi::OsStr;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::edge::git::Git;
use crate::edge::goal_place::{RepoGoals, canonical, repo_goals, working_copy};
use crate::edge::personal::{Fitted, applied, fitted, in_use};
use crate::edge::places::Repo;
use crate::edge::setup_file::{load_setup_table, setup_now};
use crate::edge::slice_git::load_policy;
use crate::edge::worktrees::here;
use crate::pure::base::BaseRef;
use crate::pure::failure::Failure;
use crate::pure::goal::GoalName;
use crate::pure::goal_repo::{GoalRepo, GoalRepos, broken_line, no_copy_line, shown_path};
use crate::pure::roadmap::SliceName;
use crate::pure::setup::{HEAD, Setup};
use crate::pure::setup_record::SetupNow;
use crate::pure::state::{Folder, SlicePlace};
use crate::pure::worktrees::slice_worktree;

// What status and start read once per repository. `top` is the canonical path of its main working
// copy: two paths are one repository by it, never by a name.
pub(crate) struct Site {
    pub(crate) git: Git,
    pub(crate) repo: Repo,
    pub(crate) found: RepoGoals,
    pub(crate) now: SetupNow,
    pub(crate) policy: Setup,
    pub(crate) base_ref: BaseRef,
    pub(crate) top: PathBuf,
}

pub(crate) fn site_of(git: Git, err: &mut dyn Write) -> Result<Site, Failure> {
    let (head, _table) = load_setup_table(&git, OsStr::new(HEAD))?;
    let (policy, base_ref) = load_policy(&git, head, err)?;
    let repo = Repo::of(&git.common_dir()?);
    let found = repo_goals(&git)?;
    let now = setup_now(&git)?;
    let top = canonical(&git.main_top()?);
    Ok(Site {
        git,
        repo,
        found,
        now,
        policy,
        base_ref,
        top,
    })
}

impl Site {
    // After the last reader of the team's setup: the cap and the line limit may be the person's,
    // and the file cannot change gate.base.
    pub(crate) fn in_use(self) -> Result<Self, Failure> {
        let policy = in_use(&self.git, self.policy)?;
        Ok(Self { policy, ..self })
    }

    pub(crate) fn cap(&self) -> u64 {
        u64::from(&self.policy.agents.parallel.slices)
    }
}

enum At {
    There(Box<Other>),
    Gone,
    // Why the site cannot be made: its setup, the personal settings for it, or an old goal there.
    Broken(String),
}

// The personal settings are read with the site: those that do not fit break this repository alone,
// and nothing is left to fail once the goals are judged.
struct Other {
    site: Site,
    mine: Option<Fitted>,
}

fn other_of(git: Git, err: &mut dyn Write) -> Result<Other, Failure> {
    let site = site_of(git, err)?;
    let mine = fitted(&site.git, &site.policy)?;
    Ok(Other { site, mine })
}

// The repository stood in, and each other repository of the goals once.
pub(crate) struct Sites<'a> {
    stood: Option<&'a Site>,
    others: Vec<(PathBuf, At)>,
}

impl<'a> Sites<'a> {
    pub(crate) const fn one(site: &'a Site) -> Self {
        Self {
            stood: Some(site),
            others: Vec::new(),
        }
    }

    pub(crate) fn with(stood: Option<&'a Site>, lists: &[GoalRepos], err: &mut dyn Write) -> Self {
        let mut others: Vec<(PathBuf, At)> = Vec::new();
        for repo in lists.iter().flat_map(GoalRepos::all) {
            let top = canonical(&repo.path);
            let known = stood.is_some_and(|site| site.top == top)
                || others.iter().any(|(other, _)| *other == top);
            if known {
                continue;
            }
            let at = match working_copy(repo) {
                None => At::Gone,
                Some(git) => match other_of(git, err) {
                    Ok(other) => At::There(Box::new(other)),
                    Err(why) => At::Broken(why.message),
                },
            };
            others.push((top, at));
        }
        Self { stood, others }
    }

    pub(crate) fn there(&self) -> impl Iterator<Item = &Site> {
        let others = self.others.iter().filter_map(|(_, at)| match at {
            At::There(other) => Some(&other.site),
            At::Gone | At::Broken(_) => None,
        });
        self.stood.into_iter().chain(others)
    }

    pub(crate) fn at(&self, repo: &GoalRepo) -> Option<&Site> {
        let top = canonical(&repo.path);
        self.there().find(|site| site.top == top)
    }

    // Each other repository as `Site::in_use` gives the one stood in.
    pub(crate) fn others_in_use(self) -> impl Iterator<Item = Site> {
        self.others.into_iter().filter_map(|(_, at)| match at {
            At::There(other) => Some(Site {
                policy: applied(other.site.policy, other.mine.as_ref()),
                ..other.site
            }),
            At::Gone | At::Broken(_) => None,
        })
    }

    // One line for each repository of the goal that cannot be read; the goal is then not judged.
    pub(crate) fn faults(&self, goal: &GoalName, repos: &GoalRepos) -> Vec<String> {
        repos
            .all()
            .filter_map(|repo| {
                let top = canonical(&repo.path);
                let (_, at) = self.others.iter().find(|(other, _)| *other == top)?;
                match at {
                    At::There(_) => None,
                    At::Gone => Some(format!(
                        "{goal}: {}",
                        no_copy_line(goal, &repo.name, &repo.path)
                    )),
                    At::Broken(why) => Some(format!("{goal}: {}", broken_line(repo, why))),
                }
            })
            .collect()
    }

    pub(crate) fn place_of(
        &self,
        (repo, several): (&GoalRepo, bool),
        (goal, slice): (&GoalName, &SliceName),
    ) -> SlicePlace {
        let top = canonical(&repo.path);
        let away = self.stood.is_none_or(|site| site.top != top);
        let folder = away.then(|| Folder {
            worktree: shown_from_here(&slice_worktree(&top, goal, slice)),
            top: shown_from_here(&top),
        });
        SlicePlace {
            repo: several.then(|| repo.name.clone()),
            top,
            folder,
        }
    }
}

// As a shell word: a path below the folder the command runs in is relative to it.
pub(crate) fn shown_from_here(path: &Path) -> String {
    shown_path(path, here().as_deref())
}
