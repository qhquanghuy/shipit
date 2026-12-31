#![expect(
    clippy::disallowed_methods,
    reason = "this is the module that removes what a completed goal leaves in the working copies, the stores and the record files"
)]

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use crate::edge::agent_store::lock_record;
use crate::edge::base::base_ref;
use crate::edge::claude_session::current_session;
use crate::edge::files::read_text;
use crate::edge::git::Git;
use crate::edge::places::{Goals, Repo};
use crate::edge::records::{
    coverage_record_dir, exists, listed_goal_names, load_goal, makers_path, read_logbook,
    receipt_dir, receipt_doc, receipt_path, sessions_path, started_dir, write_text_atomic,
};
use crate::edge::red_memo::memo_dir;
use crate::edge::slice_git::slice_branches;
use crate::edge::stands_on::records_dir;
use crate::edge::store::check_receipt_dir;
use crate::edge::worktrees::{list as list_worktrees, size};
use crate::pure::base::BranchName;
use crate::pure::branch::slice_branch;
use crate::pure::cleanup::{
    Cleanup, Found, Held, KeptBranch, KeptWhy, Stays, WorkCount, WorkKind, agent_branches,
    goal_receipts, held_drafts_line, held_line, holders, kept_branch_line, kept_receipts_line,
    kept_work_line, kept_worktree_line, named_receipts, parse_held, unheld, work_text,
};
use crate::pure::complete::{Rewrite, branches_to_delete, draft_names, rewrite_line, trim_records};
use crate::pure::goal::GoalName;
use crate::pure::goal_pick::element_name;
use crate::pure::receipt::Oid;
use crate::pure::review::ReceiptKind;
use crate::pure::roadmap::{Roadmap, SliceName};
use crate::pure::session::ClaudeSession;
use crate::pure::user_folder::sandbox_hint;
use crate::pure::worktrees::{Removable, held_worktrees, removable};

// The slices of the goal and the agents its runs name, from the store.
pub(crate) struct Belongs<'a> {
    pub(crate) goal: &'a GoalName,
    pub(crate) roadmap: &'a Roadmap,
    pub(crate) shipped: &'a [SliceName],
    pub(crate) run_agents: Vec<String>,
    // The kind and key pairs the goal's logbook names, read before --confirm deletes it.
    pub(crate) own: BTreeSet<(String, String)>,
}

// --no-optional-locks: the dry run writes nothing, not even an index refresh.
// --untracked-files=normal and --ignore-submodules=none: an untracked file and work inside a
// submodule are work, whatever status.showUntrackedFiles and the submodule settings say.
pub(crate) fn clean(git: &Git, path: &Path) -> bool {
    git.output(&[
        OsStr::new("--no-optional-locks"),
        OsStr::new("-C"),
        path.as_os_str(),
        OsStr::new("status"),
        OsStr::new("--porcelain"),
        OsStr::new("--untracked-files=normal"),
        OsStr::new("--ignore-submodules=none"),
    ])
    .is_ok_and(|status| status.is_empty())
}

// What the completion removes, found without changing anything.
pub(crate) fn gather(
    git: &Git,
    (common, goals): (&Path, &Goals),
    of: &Belongs<'_>,
    base: &BranchName,
) -> Cleanup {
    let repo = Repo::of(common);
    // A worktree that holds another is kept before its changes are looked at.
    let worktrees: Vec<(Removable, bool, u64, Vec<PathBuf>)> =
        removable_worktrees(git, goals, common, of)
            .into_iter()
            .map(|(found, held)| {
                let clean = held.is_empty() && clean(git, &found.path);
                let size = if clean || !held.is_empty() {
                    0
                } else {
                    size(&found.path)
                };
                (found, clean, size, held)
            })
            .collect();
    let gone: Vec<PathBuf> = worktrees
        .iter()
        .filter(|(_, clean, _, _)| *clean)
        .map(|(found, _, _, _)| found.path.clone())
        .collect();
    let (branches, kept_branches) =
        branch_plan(git, (common, goals), of, base, &gone).unwrap_or_default();
    let work =
        work_files(git, (&repo, goals), of, base, (&branches, &gone)).map(|files| WorkCount {
            check: files.check.len(),
            coverage: files.coverage.len(),
            red_runs: files.red_runs.len(),
            dir: repo.dir().to_path_buf(),
        });
    Cleanup {
        worktrees,
        branches,
        kept_branches,
        drafts: draft_folders(git, goals, of),
        marks: marks(&repo, of.goal),
        receipts: goal_receipt_paths(goals, &repo, of),
        work,
        records: record_plan(goals, common, of.goal),
    }
}

// Nothing here stops the completion, which is already done: what cannot be removed is told with the
// command that does it. The work receipts are found again after the branches step, from what is
// really left, so a worktree that turned out to have changes keeps its branch and its receipts.
pub(crate) fn remove(
    git: &Git,
    (common, goals): (&Path, &Goals),
    of: &Belongs<'_>,
    base: &BranchName,
    out: &mut dyn Write,
) {
    let repo = Repo::of(common);
    for (worktree, held) in &removable_worktrees(git, goals, common, of) {
        if held.is_empty() {
            remove_worktree(git, worktree, out);
        } else {
            writeln!(out, "{}", held_line(&worktree.path, held)).ok();
        }
    }
    if let Ok(main) = git.main_top() {
        fs::remove_dir(main.join(".shipit").join("wt").join(of.goal.to_string())).ok();
    }
    branches(git, (common, goals), of, base, out);
    for (shown, held) in &draft_folders(git, goals, of) {
        if !held.is_empty() {
            writeln!(out, "{}", held_drafts_line(shown, held)).ok();
        } else if own_folder(&git.top().join(shown))
            && fs::remove_dir_all(git.top().join(shown)).is_ok()
        {
            writeln!(out, "removed drafts {shown}").ok();
        }
    }
    for marks in &marks(&repo, of.goal) {
        say_removal(
            &removal(fs::remove_dir_all(marks)),
            "removed start marks",
            marks,
            out,
        );
    }
    match &goal_receipt_paths(goals, &repo, of) {
        Ok(paths) => remove_receipts(goals, &repo, paths, out),
        Err(why) => {
            writeln!(out, "{}", kept_receipts_line(of.goal, why)).ok();
        }
    }
    match work_files(git, (&repo, goals), of, base, (&[], &[])) {
        Ok(files) => remove_work(&repo, &files, out),
        Err(why) => {
            writeln!(out, "{}", kept_work_line(&why)).ok();
        }
    }
    trim_files(
        &makers_path(goals),
        &sessions_path(goals),
        of.goal,
        common,
        out,
    );
}

enum Removal {
    Done,
    // Another session removed it first.
    Gone,
    Failed,
}

fn removal(result: std::io::Result<()>) -> Removal {
    match result {
        Ok(()) => Removal::Done,
        Err(why) if why.kind() == ErrorKind::NotFound => Removal::Gone,
        Err(_why) => Removal::Failed,
    }
}

fn say_removal(removal: &Removal, done: &str, path: &Path, out: &mut dyn Write) {
    match removal {
        Removal::Done => writeln!(out, "{done} {}", path.display()).ok(),
        Removal::Gone => None,
        Removal::Failed => writeln!(out, "kept {}: it cannot be removed", path.display()).ok(),
    };
}

fn remove_receipts(goals: &Goals, repo: &Repo, paths: &[PathBuf], out: &mut dyn Write) {
    let reviews = receipt_dir(goals, repo, ReceiptKind::InformedReview);
    let mut sorted: Vec<&PathBuf> = paths.iter().collect();
    sorted.sort();
    for path in sorted {
        let done = removal(fs::remove_file(path));
        say_removal(&done, "removed receipt", path, out);
        if let Some(folder) = path
            .parent()
            .filter(|folder| folder.parent() == Some(&reviews))
        {
            // Only an emptied folder goes.
            fs::remove_dir(folder).ok();
        }
    }
}

fn remove_work(repo: &Repo, files: &WorkFiles, out: &mut dyn Write) {
    let mut count = |paths: &[PathBuf]| {
        paths
            .iter()
            .filter(|path| {
                let done = removal(fs::remove_file(path));
                if matches!(done, Removal::Failed) {
                    say_removal(&done, "", path, out);
                }
                matches!(done, Removal::Done)
            })
            .count()
    };
    let removed = WorkCount {
        check: count(&files.check),
        coverage: count(&files.coverage),
        red_runs: count(&files.red_runs),
        dir: repo.dir().to_path_buf(),
    };
    if let Some(text) = work_text(&removed) {
        writeln!(out, "removed {text}").ok();
    }
}

// The agents of the goal: those its runs name and those its lines in the maker record name.
pub(crate) fn goal_agents(
    goals: &Goals,
    common: &Path,
    goal: &GoalName,
    run_agents: &[String],
) -> Vec<String> {
    let lines = read_text(&makers_path(goals)).unwrap_or_default();
    let mut agents: Vec<String> = trim_records(&lines, "", goal, common, None)
        .agents
        .into_iter()
        .collect();
    agents.extend(run_agents.iter().cloned());
    agents
}

// Each with the listed worktrees it holds, from one listing.
fn removable_worktrees(
    git: &Git,
    goals: &Goals,
    common: &Path,
    of: &Belongs<'_>,
) -> Vec<(Removable, Vec<PathBuf>)> {
    let (Ok(listed), Ok(main)) = (list_worktrees(git), git.main_top()) else {
        return Vec::new();
    };
    let agents = goal_agents(goals, common, of.goal, &of.run_agents);
    let shipped: Vec<_> = of
        .shipped
        .iter()
        .map(|slice| (of.goal.clone(), slice.clone()))
        .collect();
    removable(&listed, &main, &agents, &shipped)
        .into_iter()
        .filter(|found| found.path != git.top())
        .map(|found| {
            let held = held_worktrees(&listed, &found.path, |_| false);
            (found, held)
        })
        .collect()
}

fn remove_worktree(git: &Git, found: &Removable, out: &mut dyn Write) {
    let removed = clean(git, &found.path)
        && git
            .output(&[
                OsStr::new("worktree"),
                OsStr::new("remove"),
                found.path.as_os_str(),
            ])
            .is_ok();
    let line = if removed {
        format!("removed worktree {}", found.path.display())
    } else {
        kept_worktree_line(found, size(&found.path))
    };
    writeln!(out, "{line}").ok();
}

// Nothing is planned when git cannot list the branches or the worktrees.
fn branch_plan(
    git: &Git,
    (common, goals): (&Path, &Goals),
    of: &Belongs<'_>,
    base: &BranchName,
    gone: &[PathBuf],
) -> Option<(Vec<String>, Vec<KeptBranch>)> {
    let (Ok(found), Ok(listed), Ok(all_local)) = (
        slice_branches(git),
        list_worktrees(git),
        local_branches(git),
    ) else {
        return None;
    };
    let local: Vec<String> = found
        .into_iter()
        .filter(|one| one.local)
        .map(|one| one.branch)
        .collect();
    let held: Vec<String> = listed
        .into_iter()
        .filter(|one| !gone.contains(&one.path))
        .filter_map(|one| one.branch)
        .collect();
    let checked_out = |branch: String| KeptBranch {
        branch,
        why: KeptWhy::CheckedOut,
    };
    let mut kept: Vec<KeptBranch> = of
        .shipped
        .iter()
        .map(|slice| slice_branch(of.goal, slice))
        .filter(|branch| held.contains(branch) && local.contains(branch))
        .map(checked_out)
        .collect();
    let mut delete = branches_to_delete(of.goal, of.shipped, &local, &held);
    let (held_agents, free): (Vec<String>, Vec<String>) = agent_branches(
        &goal_agents(goals, common, of.goal, &of.run_agents),
        &all_local,
    )
    .into_iter()
    .partition(|branch| held.contains(branch));
    kept.extend(held_agents.into_iter().map(checked_out));
    let stay: Vec<String> = all_local
        .into_iter()
        .filter(|branch| !delete.contains(branch) && !free.contains(branch))
        .collect();
    let base = base_ref(git, base).ok().map(|found| found.full());
    for branch in free {
        match base
            .as_deref()
            .and_then(|base| own_commits(git, &branch, base, &stay))
        {
            Some(false) => delete.push(branch),
            Some(true) => kept.push(KeptBranch {
                branch,
                why: KeptWhy::OwnCommits,
            }),
            None => kept.push(KeptBranch {
                branch,
                why: KeptWhy::Unknown,
            }),
        }
    }
    Some((delete, kept))
}

// A commit of its own is one that neither the base nor a branch that stays has.
fn own_commits(git: &Git, branch: &str, base: &str, stay: &[String]) -> Option<bool> {
    let mut input = format!("refs/heads/{branch}\n^{base}\n");
    for other in stay {
        input.push_str("^refs/heads/");
        input.push_str(other);
        input.push('\n');
    }
    git.output_fed(
        &[
            OsStr::new("rev-list"),
            OsStr::new("--max-count=1"),
            OsStr::new("--stdin"),
        ],
        Some(input.as_bytes()),
    )
    .ok()
    .map(|bytes| !bytes.is_empty())
}

fn branches(
    git: &Git,
    (common, goals): (&Path, &Goals),
    of: &Belongs<'_>,
    base: &BranchName,
    out: &mut dyn Write,
) {
    let Some((delete, kept)) = branch_plan(git, (common, goals), of, base, &[]) else {
        return;
    };
    for branch in delete {
        let deleted = git
            .output(&[OsStr::new("branch"), OsStr::new("-D"), OsStr::new(&branch)])
            .is_ok();
        let line = if deleted {
            format!("deleted branch {branch}")
        } else {
            format!("kept branch {branch}: git refused to delete it (git branch -D {branch})")
        };
        writeln!(out, "{line}").ok();
    }
    for branch in &kept {
        writeln!(out, "{}", kept_branch_line(branch)).ok();
    }
}

// A link is not followed: only a folder of the project's own is removed.
pub(crate) fn own_folder(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|found| found.is_dir())
}

// A goal whose roadmap cannot be read leaves its slice names in doubt, so only the goal's own
// folder goes then. Each with the worktrees it holds; none goes when git cannot list them.
fn draft_folders(git: &Git, goals: &Goals, of: &Belongs<'_>) -> Vec<(String, Vec<PathBuf>)> {
    let Ok(listed) = list_worktrees(git) else {
        return Vec::new();
    };
    let slices: Vec<SliceName> = of
        .roadmap
        .elements
        .iter()
        .map(|element| element_name(element).clone())
        .collect();
    let others: Result<BTreeSet<SliceName>, ()> = other_goals(goals, of.goal)
        .map_err(|_why| ())
        .and_then(|names| {
            names.iter().try_fold(BTreeSet::new(), |mut all, other| {
                let roadmap = load_goal(goals, other).map_err(|_why| ())?;
                all.extend(
                    roadmap
                        .elements
                        .iter()
                        .map(|element| element_name(element).clone()),
                );
                Ok(all)
            })
        });
    let names = match &others {
        Ok(others) => draft_names(of.goal, &slices, others),
        Err(()) => draft_names(of.goal, &[], &BTreeSet::new()),
    };
    names
        .iter()
        .flat_map(|name| ["td", "drive"].map(|kind| format!(".shipit/{kind}/{name}")))
        .filter(|shown| own_folder(&git.top().join(shown)))
        .map(|shown| {
            let held = held_worktrees(&listed, &git.top().join(&shown), |_| false);
            (shown, held)
        })
        .collect()
}

fn other_goals(goals: &Goals, goal: &GoalName) -> Result<Vec<GoalName>, String> {
    listed_goal_names(goals).map(|names| names.into_iter().filter(|other| other != goal).collect())
}

fn marks(repo: &Repo, goal: &GoalName) -> Vec<PathBuf> {
    [started_dir(repo, goal), records_dir(repo, goal)]
        .into_iter()
        .filter(|dir| own_folder(dir))
        .collect()
}

// The files of a folder named `<hash>.json`; any other name, a temporary file and a link are never
// touched.
fn hashed_files(dir: &Path) -> Vec<(Oid, PathBuf)> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            Some((Oid::parse(name.strip_suffix(".json")?)?, entry.path()))
        })
        .collect()
}

fn found_receipts(goals: &Goals, repo: &Repo) -> Vec<Found> {
    let doc = |kind: ReceiptKind, key: &Oid| receipt_doc(goals, repo, kind.name(), key.as_str());
    let mut found: Vec<Found> = Vec::new();
    for kind in [ReceiptKind::PlanReview, ReceiptKind::TestDrive] {
        found.extend(
            hashed_files(&receipt_dir(goals, repo, kind))
                .into_iter()
                .map(|(key, _)| Found {
                    kind,
                    doc: doc(kind, &key),
                    key,
                }),
        );
    }
    let reviews = receipt_dir(goals, repo, ReceiptKind::InformedReview);
    let keys: Vec<Oid> = fs::read_dir(&reviews)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
                .filter_map(|entry| Oid::parse(entry.file_name().to_str()?))
                .collect()
        })
        .unwrap_or_default();
    for key in keys {
        for kind in [ReceiptKind::InformedReview, ReceiptKind::SecondOpinion] {
            let path = receipt_path(goals, repo, kind, &key);
            if fs::symlink_metadata(&path).is_ok_and(|found| found.is_file()) {
                found.push(Found {
                    kind,
                    doc: doc(kind, &key),
                    key: key.clone(),
                });
            }
        }
    }
    found
}

fn goal_receipt_paths(
    goals: &Goals,
    repo: &Repo,
    of: &Belongs<'_>,
) -> Result<Vec<PathBuf>, String> {
    let mut others = BTreeSet::new();
    for other in &other_goals(goals, of.goal)? {
        let entries = read_logbook(goals, other)
            .map_err(|_why| format!("the logbook of goal {other} cannot be read"))?;
        others.extend(named_receipts(&entries));
    }
    let found = found_receipts(goals, repo);
    Ok(goal_receipts(of.goal, &found, &of.own, &others)
        .iter()
        .map(|(kind, key)| receipt_path(goals, repo, *kind, key))
        .collect())
}

struct WorkFiles {
    check: Vec<PathBuf>,
    coverage: Vec<PathBuf>,
    red_runs: Vec<PathBuf>,
}

// The files are listed before git is asked what holds them, so a receipt written in between is
// never counted as held by nothing.
fn work_files(
    git: &Git,
    (repo, goals): (&Repo, &Goals),
    of: &Belongs<'_>,
    base: &BranchName,
    removed: (&[String], &[PathBuf]),
) -> Result<WorkFiles, String> {
    let check = hashed_files(&check_receipt_dir(repo));
    let coverage = hashed_files(&coverage_record_dir(repo));
    let red_runs = hashed_files(&memo_dir(repo));
    let held = held(git, goals, of, base, removed)?;
    let pick = |kind: WorkKind, files: Vec<(Oid, PathBuf)>| -> Vec<PathBuf> {
        let keys: Vec<Oid> = files.iter().map(|(key, _)| key.clone()).collect();
        let unheld = unheld(kind, &keys, &held);
        files
            .into_iter()
            .filter(|(key, _)| unheld.contains(key))
            .map(|(_, path)| path)
            .collect()
    };
    Ok(WorkFiles {
        check: pick(WorkKind::Check, check),
        coverage: pick(WorkKind::Coverage, coverage),
        red_runs: pick(WorkKind::RedRun, red_runs),
    })
}

// A failed list is never read as an empty one, which would mean that nothing holds a receipt.
fn held(
    git: &Git,
    goals: &Goals,
    of: &Belongs<'_>,
    base: &BranchName,
    (removed_branches, removed_worktrees): (&[String], &[PathBuf]),
) -> Result<Held, String> {
    let worktrees = list_worktrees(git).map_err(|why| why.message)?;
    let local = local_branches(git)?;
    let remote_slices: Vec<String> = slice_branches(git)
        .map_err(|why| why.message)?
        .into_iter()
        .filter(|one| !one.local)
        .map(|one| one.branch)
        .collect();
    let others = other_goals(goals, of.goal)?;
    let revisions = holders(&Stays {
        local: &local,
        worktrees: &worktrees,
        removed_branches,
        removed_worktrees,
        remote_slices: &remote_slices,
        others: &others,
    });
    let base = base_ref(git, base).map_err(|why| why.message)?.full();
    // Each tip holds, the base's too, so a branch that stays keeps its receipts after a merge.
    // Behind the tips the base subtracts: a squash commit with a slice's tree holds nothing.
    let mut tips: Vec<String> = revisions.clone();
    tips.push(base.clone());
    let mut held = logged(git, true, &tips)?;
    if !revisions.is_empty() {
        let mut behind = revisions;
        behind.push(format!("^{base}"));
        let more = logged(git, false, &behind)?;
        held.commits.extend(more.commits);
        held.trees.extend(more.trees);
    }
    Ok(held)
}

fn logged(git: &Git, tips_only: bool, revisions: &[String]) -> Result<Held, String> {
    let mut input = revisions.join("\n");
    input.push('\n');
    let mut args = vec![
        OsStr::new("log"),
        OsStr::new("--no-show-signature"),
        OsStr::new("--format=%H %T"),
        OsStr::new("--stdin"),
    ];
    if tips_only {
        args.push(OsStr::new("--no-walk"));
    }
    let bytes = git
        .output_fed(&args, Some(input.as_bytes()))
        .map_err(|_why| "git log failed".to_owned())?;
    parse_held(&String::from_utf8_lossy(&bytes))
        .ok_or_else(|| "git log printed a line that is not a commit and a tree".to_owned())
}

fn local_branches(git: &Git) -> Result<Vec<String>, String> {
    let cannot = || "cannot list the local branches".to_owned();
    let bytes = git
        .output(&[
            OsStr::new("for-each-ref"),
            OsStr::new("--format=%(refname)"),
            OsStr::new("refs/heads/"),
        ])
        .map_err(|_why| cannot())?;
    String::from_utf8_lossy(&bytes)
        .lines()
        .map(|line| {
            line.strip_prefix("refs/heads/")
                .map(str::to_owned)
                .ok_or_else(cannot)
        })
        .collect()
}

// One read and no lock: what the record step would remove now.
fn record_plan(goals: &Goals, common: &Path, goal: &GoalName) -> Vec<(PathBuf, Rewrite)> {
    let (makers, sessions) = (makers_path(goals), sessions_path(goals));
    let (Some(maker_lines), Some(session_lines)) = (record_of(&makers), record_of(&sessions))
    else {
        return Vec::new();
    };
    let session = current_session("complete");
    let current = session.as_ref().map(ClaudeSession::id);
    let trimmed = trim_records(&maker_lines, &session_lines, goal, common, current);
    [(makers, trimmed.makers), (sessions, trimmed.sessions)]
        .into_iter()
        .filter(|(_, rewrite)| rewrite.removed > 0)
        .collect()
}

// Both records are read again and written under their locks: every session of the machine appends
// to them, and a line appended since the first read must not be lost. No other code takes both
// locks, and they are taken only when a line must go.
fn trim_files(makers: &Path, sessions: &Path, goal: &GoalName, repo: &Path, out: &mut dyn Write) {
    let session = current_session("complete");
    let current = session.as_ref().map(ClaudeSession::id);
    let unlocked =
        record_of(makers)
            .zip(record_of(sessions))
            .map(|(maker_lines, session_lines)| {
                trim_records(&maker_lines, &session_lines, goal, repo, current)
            });
    if unlocked.is_some_and(|trimmed| trimmed.makers.removed == 0 && trimmed.sessions.removed == 0)
    {
        return;
    }
    let Ok(_makers_lock) = lock_record(makers) else {
        return kept(makers, out);
    };
    let Ok(_sessions_lock) = lock_record(sessions) else {
        return kept(sessions, out);
    };
    let Some(maker_lines) = record_of(makers) else {
        return kept(makers, out);
    };
    let Some(session_lines) = record_of(sessions) else {
        return kept(sessions, out);
    };
    let trimmed = trim_records(&maker_lines, &session_lines, goal, repo, current);
    records(goal, makers, &trimmed.makers, out);
    records(goal, sessions, &trimmed.sessions, out);
}

fn record_of(path: &Path) -> Option<String> {
    if exists(path) {
        read_text(path).ok()
    } else {
        Some(String::new())
    }
}

fn kept(path: &Path, out: &mut dyn Write) {
    let hint = sandbox_hint(path.parent().unwrap_or(path));
    writeln!(out, "kept {}: it cannot be written. {hint}", path.display()).ok();
}

fn records(goal: &GoalName, path: &Path, found: &Rewrite, out: &mut dyn Write) {
    if found.removed == 0 {
        return;
    }
    let file = path.display().to_string();
    let done = if found.kept.trim().is_empty() {
        fs::remove_file(path).is_ok()
    } else {
        write_text_atomic(path, &found.kept).is_ok()
    };
    if done {
        writeln!(out, "{}", rewrite_line(goal, &file, found)).ok();
    } else {
        kept(path, out);
    }
}

#[cfg(test)]
mod tests {
    use std::thread;
    use std::time::Duration;

    use serde_json::json;

    use super::*;
    use crate::edge::testing::scratch;

    #[test]
    fn the_record_step_waits_for_the_record_lock() {
        let dir = scratch("record-step");
        let makers = dir.join("shipit-makers.jsonl");
        let sessions = dir.join("sessions.jsonl");
        let repo = dir.join("repo.git");
        let admitted = |goal: &str, call: &str| {
            let line = json!({"repo": repo.to_str(), "event": "admitted", "session": "s1",
                "call": call, "role": "maker", "model": "sonnet", "effort": "medium",
                "label": "a label", "goal": goal, "slice": "alpha", "owner_model": false,
                "time": "2026-12-24T09:00:00Z"});
            format!("{line}\n")
        };
        let (ours, other) = (admitted("demo", "t1"), admitted("other", "t2"));
        let both = format!("{ours}{other}");
        fs::write(&makers, &both).expect("writes");
        let held = lock_record(&makers).expect("locks");
        let step = thread::spawn({
            let (makers, sessions, repo) = (makers.clone(), sessions, repo.clone());
            move || {
                let goal = GoalName::parse("demo").expect("a goal name");
                let mut out = Vec::new();
                trim_files(&makers, &sessions, &goal, &repo, &mut out);
                String::from_utf8(out).expect("UTF-8")
            }
        });
        thread::sleep(Duration::from_millis(200));
        assert_eq!(fs::read_to_string(&makers).expect("reads"), both);
        drop(held);
        let told = step.join().expect("joins");
        assert_eq!(fs::read_to_string(&makers).expect("reads"), other);
        assert_eq!(
            told,
            format!("removed 1 line of goal demo from {}\n", makers.display())
        );
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_record_step_with_no_line_to_remove_takes_no_lock_and_writes_nothing() {
        let dir = scratch("record-step-none");
        let makers = dir.join("shipit-makers.jsonl");
        let sessions = dir.join("sessions.jsonl");
        let repo = dir.join("repo.git");
        let line = json!({"repo": repo.to_str(), "event": "admitted", "session": "s1",
            "call": "t1", "role": "maker", "model": "sonnet", "effort": "medium",
            "label": "a label", "goal": "other", "slice": "alpha", "owner_model": false,
            "time": "2026-12-24T09:00:00Z"});
        let text = format!("{line}\n");
        fs::write(&makers, &text).expect("writes");
        let goal = GoalName::parse("demo").expect("a goal name");
        let mut out = Vec::new();
        trim_files(&makers, &sessions, &goal, &repo, &mut out);
        assert_eq!(String::from_utf8(out).expect("UTF-8"), "");
        assert_eq!(fs::read_to_string(&makers).expect("reads"), text);
        let names: Vec<String> = fs::read_dir(&dir)
            .expect("lists")
            .map(|entry| {
                entry
                    .expect("an entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(names, ["shipit-makers.jsonl"]);
        fs::remove_dir_all(&dir).ok();
    }
}
