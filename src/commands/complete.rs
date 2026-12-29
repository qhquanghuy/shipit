use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::path::{Path, PathBuf};

use toml::Table;

use crate::commands::coverage::committed_maps;
use crate::commands::status::newest_goal_items;
use crate::edge::base::base_ref;
use crate::edge::git::Git;
use crate::edge::github::create_issue;
use crate::edge::goal_leftovers::{self, Belongs};
use crate::edge::goal_place::{RepoGoals, Stand, repo_goals, stand};
use crate::edge::places::{Goals, Repo};
use crate::edge::private_map::{goal_maps, remove_slice_maps, write_fold};
use crate::edge::pull_request;
use crate::edge::records::{
    goal_runs, kept_files, load_goal, mark_used, read_logbook, read_store_text, receipt_findings,
    remove_goal, remove_kept, write_completion, write_text_atomic,
};
use crate::edge::setup_file::{Loaded, load_chosen};
use crate::edge::ship_across::{coverage_branch_now, repo_gits};
use crate::edge::site::shown_from_here;
use crate::pure::base::BranchName;
use crate::pure::cleanup::{Cleanup, dry_run_lines, named_receipts};
use crate::pure::complete::{
    Ending, Findings, IssueDraft, PullRequest, coverage_body, coverage_branch, coverage_title,
    done_text, dry_run_text, issue_drafts, maps_refusal, metrics_toml, not_complete_text,
    owner_decisions, plan, printed_issues, private_done_text, private_dry_run_text,
    recorded_issues,
};
use crate::pure::coverage_map::{CoverageMap, Folded, fold, folded_toml, private_folded_toml};
use crate::pure::failure::{Exit, Failure};
use crate::pure::flags::unknown_argument;
use crate::pure::goal::{GoalName, goal_aim};
use crate::pure::goal_pick::element_name;
use crate::pure::goal_repo::{GoalRepo, GoalRepos, broken_line};
use crate::pure::logbook::{Logged, is_shipped_by};
use crate::pure::roadmap::{Element, Roadmap, SliceName};
use crate::pure::run_record::RunLine;
use crate::pure::setup::{HEAD, Setup, toml_table};
use crate::pure::setup_source::SetupSource;
use crate::pure::ship_across::{
    Fold, FoldEnd, Homes, Issues, Made, Part, Record, ToFold, Work, blocked_text, dry_run_head,
    dry_run_owner, dry_run_part, elements_by_repo, end_text, entries_of, finished_text, homes,
    not_ready_text, record_end, record_toml, recorded, repo_label, stopped_text, work_left,
};
use crate::pure::store_path::OwnerFile;
use crate::pure::tests_ran::MapPlace;
use crate::pure::text::comma_list;

pub(crate) const HIDDEN: bool = false;
pub(crate) const NEEDS_SETUP: bool = true;
pub(crate) const USAGE: &str = "usage: shipit complete <goal> [--confirm]";
pub(crate) const SUMMARY: &str = "For a goal whose every slice and proof step has shipped (a split slice through its parts or a slice after it, which name each of its items), prints what it would keep, create, fold and delete (on the base branch at its newest commit only); with --confirm (the owner's yes, which the tool cannot check) it folds the goal's coverage maps into .shipit/coverage/<goal>.toml and stages the change in this working copy, keeps its record, metrics/<goal>.toml (unless the setup's metrics.keep is false, when it deletes it last), opens one GitHub issue per distinct finding without a fix, then deletes the goal's own files. With a private setup it folds the maps, and an earlier private fold of the goal first, into .git/shipit/coverage/<goal>.toml, prints the known issues with their bodies instead of opening them, and opens no pull request. For a goal over several repositories it runs from any folder and checks every repository before it changes one; then each gets its own fold, issues and pull request, metrics/<goal>.toml goes only when metrics.keep is false in every one, and a run that stopped goes on where it was when it is run again.";
pub(crate) const EXITS: [&str; 4] = [
    "plan printed, or goal completed",
    "the goal is not complete, its maps cannot be folded, or a GitHub call failed (the goal's files kept; a staged fold stays staged; what is done in other repositories stays done)",
    "usage, setup or goal error, not on the base tip, a repository of the goal is not ready, or the fold cannot be written or staged",
    "",
];

fn parse_args(args: &[OsString]) -> Result<(GoalName, bool), Failure> {
    let mut confirm = false;
    let mut names = Vec::new();
    for arg in args {
        match arg.to_str() {
            Some("--confirm") => confirm = true,
            Some(flag) if flag.starts_with("--") => return Err(unknown_argument(arg, USAGE)),
            Some(word) => names.push(word),
            None => return Err(unknown_argument(arg, USAGE)),
        }
    }
    match names.as_slice() {
        [name] => GoalName::parse(name)
            .map(|goal| (goal, confirm))
            .ok_or_else(|| Failure::usage(format!("'{name}' is not a goal name; {USAGE}"))),
        _ => Err(Failure::usage(USAGE)),
    }
}

// What a half-done run recorded, as `read` takes it. A kept file that is not one is somebody else's.
fn recorded_so_far<T>(
    goals: &Goals,
    goal: &GoalName,
    read: impl FnOnce(&Table) -> Option<T>,
) -> Result<Option<T>, Failure> {
    let Some((_, text)) = kept_files(goals).into_iter().find(|(name, _)| name == goal) else {
        return Ok(None);
    };
    let not_ours = || {
        Failure::usage(format!(
            "metrics/{goal}.toml exists and is not a half-done completion of this goal"
        ))
    };
    let table = text
        .and_then(|text| toml_table(text.as_bytes()).ok())
        .ok_or_else(not_ours)?;
    read(&table).map(Some).ok_or_else(not_ours)
}

// The fold reads the maps at HEAD, so HEAD must be the base branch holding every commit of its base
// ref: a local base that lacks the goal's merges would fold nothing in silence. The last fetch decides.
fn on_base_tip(git: &Git, goal: &GoalName, base: &BranchName) -> Result<(), Failure> {
    let base_ref = base_ref(git, base)?;
    let refused = || {
        Failure::usage(format!(
            "the fold of goal {goal} reads its coverage maps at HEAD: run shipit complete on the branch {base} with every commit of {base_ref} in it (git switch {base}, then git pull)"
        ))
    };
    if git.current_branch().as_deref() != Some(base.as_str()) {
        return Err(refused());
    }
    let head = git.commit_of(OsStr::new(HEAD)).ok_or_else(refused)?;
    let tip = git
        .commit_of(OsStr::new(&base_ref.full()))
        .ok_or_else(refused)?;
    if git.is_ancestor(&tip, &head) {
        Ok(())
    } else {
        Err(refused())
    }
}

// The slice maps of this goal at HEAD, and the folded file that takes them; none when no slice map
// is left to fold (a folded file alone is not folded again).
fn goal_fold(
    git: &Git,
    goals: &Goals,
    goal: &GoalName,
    base: &BranchName,
) -> Result<Option<(usize, Folded)>, Failure> {
    on_base_tip(git, goal, base)?;
    let maps: Vec<_> = committed_maps(git)?
        .into_iter()
        .filter(|(place, _)| place.goal() == goal)
        .collect();
    fold_of(goals, goal, &maps)
}

// The private maps are not at HEAD, so their fold needs no base tip.
fn chosen_fold(
    git: &Git,
    goals: &Goals,
    goal: &GoalName,
    (slices, private, base): (&[SliceName], bool, &BranchName),
) -> Result<Option<(usize, Folded)>, Failure> {
    if private {
        fold_of(goals, goal, &goal_maps(git, goal, slices)?)
    } else {
        goal_fold(git, goals, goal, base)
    }
}

// The fold of a goal's maps, its folded file first; none when no slice map is left to fold.
fn fold_of(
    goals: &Goals,
    goal: &GoalName,
    maps: &[(MapPlace, CoverageMap)],
) -> Result<Option<(usize, Folded)>, Failure> {
    let slice_maps = maps
        .iter()
        .filter(|(place, _)| matches!(place, MapPlace::Slice(..) | MapPlace::Private(..)))
        .count();
    if slice_maps == 0 {
        return Ok(None);
    }
    // The newest goal version is picked only by newest_goal_items, which status uses too, so the fold
    // cannot drift to another version; the aim is read from that same version's file.
    let (version, items) = newest_goal_items(goals, goal)
        .map_err(Failure::usage)?
        .ok_or_else(|| {
            Failure::usage(format!(
                "goal {goal} has coverage maps but no goal version in the store: the fold takes each item's line from the newest one"
            ))
        })?;
    let parts = [
        "goals".to_owned(),
        goal.to_string(),
        OwnerFile::Goal.name(version),
    ];
    let text = read_store_text(goals, &parts)
        .map_err(|_why| Failure::usage(format!("goal v{version} cannot be read")))?;
    let refs: Vec<_> = maps
        .iter()
        .map(|(place, map)| (place.clone(), map))
        .collect();
    fold(goal, goal_aim(&text).as_deref(), (version, &items), &refs)
        .map(|folded| Some((slice_maps, folded)))
        .map_err(|gaps| Failure::no(maps_refusal(goal, &gaps)))
}

const STORE_UNCHANGED: &str = "; nothing in the store was changed";

// `git rm` first, then the file, then `git add`: a failed `git add` leaves the maps removed in this
// working copy and no advice to commit, since the rerun folds them again from HEAD.
fn stage_fold(git: &Git, goal: &GoalName, text: &str) -> Result<(), Failure> {
    let dir = format!(".shipit/coverage/{goal}/");
    let file = format!(".shipit/coverage/{goal}.toml");
    git.output(&[
        OsStr::new("rm"),
        OsStr::new("-r"),
        OsStr::new("-q"),
        OsStr::new("--ignore-unmatch"),
        OsStr::new("--"),
        OsStr::new(&dir),
    ])
    .map_err(|_why| {
        Failure::usage(format!(
            "cannot stage the fold of goal {goal}: git rm failed; commit or restore the changes to the maps under {dir} that are not committed, or wait for the git command that holds the index, then run it again{STORE_UNCHANGED}"
        ))
    })?;
    write_text_atomic(&git.top().join(&file), text)?;
    git.output(&[OsStr::new("add"), OsStr::new("--"), OsStr::new(&file)])
        .map(|_staged| ())
        .map_err(|_why| {
            Failure::usage(format!(
                "cannot stage the fold of goal {goal}: git add failed; take out the ignore rule that matches .shipit/coverage/{goal}.toml (git check-ignore -v .shipit/coverage/{goal}.toml names it), or wait for the git command that holds the index, then run it again{STORE_UNCHANGED}"
            ))
        })
}

fn shipped_slices(roadmap: &Roadmap, entries: &[Logged]) -> Vec<SliceName> {
    roadmap
        .elements
        .iter()
        .map(|element| element_name(element).clone())
        .filter(|name| is_shipped_by(entries, name))
        .collect()
}

// From what run read at its start: --confirm deletes the logbook before the leftovers go.
fn belongs<'a>(
    goal: &'a GoalName,
    (roadmap, shipped): (&'a Roadmap, &'a [SliceName]),
    (entries, runs): (&[Logged], &[RunLine]),
) -> Belongs<'a> {
    Belongs {
        goal,
        roadmap,
        shipped,
        run_agents: runs.iter().map(|run| run.agent.clone()).collect(),
        own: named_receipts(entries),
    }
}

// The plan, then the removals, then with a private setup the issues it would print: the lines that
// start with a dash come first.
fn print_dry_run(
    git: &Git,
    (common, goals): (&Path, &Goals),
    (goal, of, head, entries): (&GoalName, &Belongs<'_>, &Setup, &[Logged]),
    (remaining, counts, maps_folded, private): (&[IssueDraft], (u64, u64), usize, bool),
    out: &mut dyn Write,
) {
    let titles: Vec<&str> = remaining.iter().map(|issue| issue.title.as_str()).collect();
    let ending = Ending {
        keep: head.metrics.keep,
        decisions: head
            .owner
            .decisions
            .as_ref()
            .map(|path| (path, owner_decisions(entries))),
    };
    let text = if private {
        private_dry_run_text
    } else {
        dry_run_text
    };
    writeln!(out, "{}", text(goal, &titles, counts, maps_folded, &ending)).ok();
    let cleanup = goal_leftovers::gather(git, (common, goals), of, &head.gate.base);
    for line in dry_run_lines(goal, &cleanup) {
        writeln!(out, "{line}").ok();
    }
    if private {
        for line in printed_issues(remaining) {
            writeln!(out, "{line}").ok();
        }
    }
}

// With a private setup the fold stays in the git folder, no issue is opened, and there is no pull
// request. The printed issues are their only copy, so they come before anything of the goal goes.
fn confirm_private(
    git: &Git,
    (common, goals, here): (&Path, &Goals, &Path),
    (goal, of, base): (&GoalName, &Belongs<'_>, &BranchName),
    (folded, slices): (Option<&(usize, Folded)>, &[SliceName]),
    (issues, urls, keep, recorded): (&[IssueDraft], &[String], bool, bool),
    out: &mut dyn Write,
) -> Result<(), Failure> {
    for line in printed_issues(issues) {
        writeln!(out, "{line}").ok();
    }
    let maps_folded = folded.map_or(0, |(count, _)| *count);
    if let Some((_, folded)) = folded {
        write_fold(git, goal, &private_folded_toml(goal, folded))?;
        remove_slice_maps(git, goal, slices, out)?;
    }
    if !recorded {
        write_completion(goals, goal, &metrics_toml(urls, here))?;
    }
    remove_goal(goals, goal)?;
    if !keep {
        mark_used(goals, goal, here)?;
        remove_kept(goals, goal)?;
    }
    goal_leftovers::remove(git, (common, goals), of, base, out);
    writeln!(
        out,
        "{}",
        private_done_text(goal, issues.len(), keep, maps_folded)
    )
    .ok();
    Ok(())
}

fn open_coverage_pr(
    git: &Git,
    goal: &GoalName,
    base: &BranchName,
    maps: usize,
    urls: &[String],
) -> PullRequest {
    let title = coverage_title(goal, maps);
    pull_request::open(git, goal, base, &title, &coverage_body(goal, maps, urls))
}

// The maps are already removed in the working copy once the fold is staged, so "nothing was deleted"
// would not be true then; a commit before the rerun would put the fold on the base branch.
fn issue_failed(issue: &IssueDraft, why: &str, urls: &[String], staged: bool) -> String {
    let made = if urls.is_empty() {
        "none".to_owned()
    } else {
        comma_list(urls)
    };
    let kept = if staged {
        "the coverage fold is staged in this working copy and nothing else was deleted: do not commit it before the rerun"
    } else {
        "nothing was deleted"
    };
    format!(
        "cannot create the issue \"{}\": {why}; issues created so far: {made}; {kept}",
        issue.title
    )
}

// One repository of the goal, as the check of all found it: only what is its own.
struct Ready {
    repo: GoalRepo,
    git: Git,
    common: PathBuf,
    head: Setup,
    private: bool,
    entries: Vec<Logged>,
    roadmap: Roadmap,
    shipped: Vec<SliceName>,
    issues: Vec<IssueDraft>,
    counts: (u64, u64),
    done: Option<Fold>,
    folded: Option<(usize, Folded)>,
    work: Work,
}

impl Ready {
    fn part(&self) -> Part<'_> {
        Part {
            repo: &self.repo,
            private: self.private,
            issues: &self.issues,
            counts: self.counts,
            maps: self.folded.as_ref().map_or(0, |(count, _)| *count),
            done: self.done.as_ref(),
            decisions: self
                .head
                .owner
                .decisions
                .as_ref()
                .map(|path| (path, owner_decisions(&self.entries))),
        }
    }
}

// A repository whose fold is recorded is not asked for its base or its maps: its pull request may
// be merged already.
fn ready(
    goals: &Goals,
    (goal, elements, entries): (&GoalName, Vec<Element>, &[Logged]),
    (homes, made): (&Homes, Option<&Made>),
    (repo, git, loaded): (GoalRepo, Git, Loaded),
) -> Result<Ready, Failure> {
    let (head, private) = (loaded.setup, loaded.source == SetupSource::Private);
    let common = git.common_dir()?;
    let roadmap = Roadmap {
        goal: goal.clone(),
        elements,
    };
    let slices: Vec<SliceName> = roadmap.elements.iter().map(element_name).cloned().collect();
    let done = made.and_then(|made| made.fold.clone());
    let folded = if done.is_some() {
        None
    } else {
        chosen_fold(&git, goals, goal, (&slices, private, &head.gate.base))?
    };
    let to_fold = match &folded {
        None => ToFold::Nothing,
        Some(_) if private => ToFold::Private,
        Some((_, folded)) => {
            ToFold::Committed(coverage_branch_now(&git, goal, &folded_toml(goal, folded)))
        }
    };
    let work = work_left(done.as_ref(), to_fold);
    if work == Work::Blocked {
        return Err(Failure::usage(blocked_text(goal)));
    }
    let own = entries_of(homes, &repo.name, entries);
    let findings = receipt_findings(goals, &Repo::of(&common), &own);
    let (issues, joined, fixed) = issue_drafts(goal, &own, &findings);
    let urls = made.map_or(0, |made| made.issues.len());
    if urls > issues.len() {
        return Err(more_recorded(goal));
    }
    Ok(Ready {
        shipped: shipped_slices(&roadmap, &own),
        issues: issues.into_iter().skip(urls).collect(),
        counts: (joined, fixed),
        entries: own,
        repo,
        git,
        common,
        head,
        private,
        roadmap,
        done,
        folded,
        work,
    })
}

fn more_recorded(goal: &GoalName) -> Failure {
    Failure::usage(format!(
        "metrics/{goal}.toml records more issues than the goal has known issues"
    ))
}

type Asked = Result<(Git, Loaded), String>;

fn ask(stand: &Stand, goal: &GoalName, repos: &GoalRepos) -> Vec<(GoalRepo, Asked)> {
    repo_gits(stand, goal, repos)
        .into_iter()
        .map(|(repo, git)| {
            let loaded = git.and_then(|git| match load_chosen(&git, OsStr::new(HEAD)) {
                Ok(loaded) => Ok((git, loaded)),
                Err(why) => Err(broken_line(&repo, &why.message)),
            });
            (repo, loaded)
        })
        .collect()
}

// A repository that is neither the first nor holds a slice only says whether the record stays.
fn run_several(
    stand: &Stand,
    goals: &Goals,
    (goal, repos, confirm): (&GoalName, &GoalRepos, bool),
    out: &mut dyn Write,
) -> Result<(), Failure> {
    let roadmap = load_goal(goals, goal)?;
    let entries = read_logbook(goals, goal)?;
    let runs = goal_runs(goals, goal);
    plan(goal, &roadmap, &entries, &Findings::new())
        .map_err(|open| Failure::no(not_complete_text(goal, &open)))?;
    let made = recorded_so_far(goals, goal, |table| recorded(table, repos))?.unwrap_or_default();
    let homes = homes(goal, repos, &roadmap, &entries)
        .map_err(|lost| not_ready(goal, lost.into_iter().map(Failure::usage).collect()))?;
    let asked = ask(stand, goal, repos);
    let says: Vec<(&str, Option<bool>)> = asked
        .iter()
        .map(|(repo, asked)| {
            let keep = asked.as_ref().map(|(_, loaded)| loaded.setup.metrics.keep);
            (repo.name.as_str(), keep.ok())
        })
        .collect();
    let record = record_end(&says);
    let mut elements = elements_by_repo(&homes, roadmap);
    let mut all = Vec::new();
    let mut problems = Vec::new();
    let checked = asked
        .into_iter()
        .filter_map(|(repo, asked)| {
            let own = elements.remove(&repo.name);
            let taken = own.is_some() || repo == *repos.first();
            taken.then(|| (repo, own.unwrap_or_default(), asked))
        })
        .map(|(repo, own, asked)| {
            let (git, loaded) = asked.map_err(Failure::usage)?;
            let made = made.iter().find(|made| made.name == repo.name);
            let label = repo.clone();
            ready(
                goals,
                (goal, own, &entries),
                (&homes, made),
                (repo, git, loaded),
            )
            .map_err(|why| Failure {
                exit: why.exit,
                message: broken_line(&label, &why.message),
            })
        });
    for found in checked {
        match found {
            Ok(ready) => all.push(ready),
            Err(why) => problems.push(why),
        }
    }
    if !problems.is_empty() {
        return Err(not_ready(goal, problems));
    }
    let of = (goal, repos, &record);
    if confirm {
        return confirm_several(goals, of, (&entries, &runs), (&all, made), out);
    }
    print_several(goals, of, (&entries, &runs), &all, out);
    Ok(())
}

// Exit 1 only when a plain pull request with test names is all that is missing.
fn not_ready(goal: &GoalName, problems: Vec<Failure>) -> Failure {
    let gaps = problems.iter().all(|why| why.exit == Exit::No);
    let lines: Vec<String> = problems.into_iter().map(|why| why.message).collect();
    Failure {
        exit: if gaps { Exit::No } else { Exit::Usage },
        message: not_ready_text(goal, &lines),
    }
}

// The completion record of a goal over several while it is made, written after every change.
struct Book<'a> {
    goals: &'a Goals,
    goal: &'a GoalName,
    made: Vec<Made>,
}

impl Book<'_> {
    fn of(&self, repo: &GoalRepo) -> Option<&Made> {
        self.made.iter().find(|made| made.name == repo.name)
    }

    fn write(&mut self, new: &Made) -> Result<(), Failure> {
        match self.made.iter_mut().find(|made| made.name == new.name) {
            Some(old) => *old = new.clone(),
            None => self.made.push(new.clone()),
        }
        write_completion(self.goals, self.goal, &record_toml(&self.made))
    }
}

fn begin_fold(goal: &GoalName, ready: &Ready, out: &mut dyn Write) -> Result<(), Failure> {
    let git = &ready.git;
    match (ready.work, ready.folded.as_ref()) {
        (Work::Stage { reset }, Some((_, folded))) => {
            if reset {
                drop_empty_branch(git, goal)?;
            }
            stage_fold(git, goal, &folded_toml(goal, folded)).map_err(|why| Failure {
                exit: why.exit,
                message: without_store_line(&why.message),
            })?;
        }
        (Work::Private, Some((_, folded))) => {
            write_fold(git, goal, &private_folded_toml(goal, folded))?;
            let slices: Vec<SliceName> = ready
                .roadmap
                .elements
                .iter()
                .map(element_name)
                .cloned()
                .collect();
            remove_slice_maps(git, goal, &slices, out)?;
        }
        (
            Work::Stage { .. }
            | Work::Private
            | Work::Done
            | Work::Nothing
            | Work::Push
            | Work::Blocked,
            _,
        ) => {}
    }
    Ok(())
}

// The part of one repository, to its end: the fold, the record, the issues, the pull request. A
// pull request that cannot be opened stops nothing, and its fold is not recorded, so that a rerun
// tries it again.
fn finish(book: &mut Book<'_>, ready: &Ready, out: &mut dyn Write) -> Result<(), Failure> {
    let (goal, git) = (book.goal, &ready.git);
    let fold = ready.folded.as_ref();
    let maps = fold.map_or(0, |(count, _)| *count);
    let staged = matches!(ready.work, Work::Stage { .. });
    begin_fold(goal, ready, out)?;
    let known = book.of(&ready.repo).cloned();
    let mut made = Made {
        name: ready.repo.name.clone(),
        path: ready.repo.path.clone(),
        issues: known
            .as_ref()
            .map_or_else(Vec::new, |known| known.issues.clone()),
        fold: ready.done.clone(),
    };
    if known.is_none() {
        book.write(&made)?;
    }
    let before = made.issues.len();
    if ready.private {
        for line in printed_issues(&ready.issues) {
            writeln!(out, "{line}").ok();
        }
    } else {
        for issue in &ready.issues {
            let url = create_issue(git.top(), &issue.title, &issue.body)
                .map_err(|why| Failure::no(issue_failed(issue, &why, &made.issues, staged)))?;
            made.issues.push(url);
            book.write(&made)?;
        }
    }
    let base = &ready.head.gate.base;
    let pull_request = match ready.work {
        Work::Stage { .. } => Some(open_coverage_pr(git, goal, base, maps, &made.issues)),
        Work::Push => {
            let body = coverage_body(goal, maps, &made.issues);
            let title = coverage_title(goal, maps);
            Some(pull_request::go_on(git, goal, base, &title, &body))
        }
        Work::Done | Work::Nothing | Work::Private | Work::Blocked => None,
    };
    let folder = shown_from_here(git.top());
    let end = match (&ready.done, &pull_request) {
        (Some(fold), _) => FoldEnd::Before(fold),
        (None, Some(pull_request)) => FoldEnd::Committed {
            maps,
            base,
            folder: &folder,
            pull_request,
        },
        (None, None) if maps == 0 => FoldEnd::Nothing,
        (None, None) => FoldEnd::Private { maps },
    };
    let fold = match &end {
        FoldEnd::Before(_) => None,
        FoldEnd::Nothing => Some(Fold::Nothing),
        FoldEnd::Private { .. } => Some(Fold::Private),
        FoldEnd::Committed { pull_request, .. } => match pull_request {
            PullRequest::Opened(address) => Some(Fold::Opened(address.clone())),
            PullRequest::Left { .. } => None,
        },
    };
    if fold.is_some() {
        made.fold = fold;
        book.write(&made)?;
    }
    let new = if ready.done.is_some() { before } else { 0 };
    let issues = if ready.private {
        Issues::Printed(ready.issues.len())
    } else {
        Issues::Created(made.issues.get(new..).unwrap_or_default())
    };
    writeln!(out, "{}", finished_text(goal, &ready.repo, &issues, &end)).ok();
    Ok(())
}

// Not true once an earlier repository is recorded.
fn without_store_line(message: &str) -> String {
    let told = message.strip_suffix(STORE_UNCHANGED);
    told.unwrap_or(message).to_owned()
}

// `-d`, never `-D`: git itself refuses a branch with commits of its own.
fn drop_empty_branch(git: &Git, goal: &GoalName) -> Result<(), Failure> {
    let branch = coverage_branch(goal);
    git.output(&[OsStr::new("branch"), OsStr::new("-d"), OsStr::new(&branch)])
        .map(|_deleted| ())
        .map_err(|_why| Failure::usage(blocked_text(goal)))
}

// The leftovers go after the goal: they take the receipts, and a rerun groups the known issues by
// the texts in them.
fn confirm_several(
    goals: &Goals,
    (goal, repos, record): (&GoalName, &GoalRepos, &Record),
    (entries, runs): (&[Logged], &[RunLine]),
    (all, made): (&[Ready], Vec<Made>),
    out: &mut dyn Write,
) -> Result<(), Failure> {
    let mut book = Book { goals, goal, made };
    for ready in all {
        finish(&mut book, ready, out).map_err(|why| {
            let done: Vec<&str> = book
                .made
                .iter()
                .filter(|made| made.fold.is_some())
                .map(|made| made.name.as_str())
                .collect();
            Failure {
                exit: why.exit,
                message: stopped_text(goal, &ready.repo, &why.message, &done),
            }
        })?;
    }
    remove_goal(goals, goal)?;
    match record {
        Record::Kept | Record::KeptFor(_) => {}
        Record::Deleted => {
            mark_used(goals, goal, &repos.first().path)?;
            remove_kept(goals, goal)?;
        }
    }
    for ready in all {
        let of = belongs(goal, (&ready.roadmap, &ready.shipped), (entries, runs));
        let place = (ready.common.as_path(), goals);
        let mut told: Vec<u8> = Vec::new();
        goal_leftovers::remove(&ready.git, place, &of, &ready.head.gate.base, &mut told);
        if !told.is_empty() {
            writeln!(out, "{}:", repo_label(&ready.repo)).ok();
            out.write_all(&told).ok();
        }
    }
    writeln!(out, "{}", end_text(goal, repos, record)).ok();
    Ok(())
}

// The plan reviews are in the user folder, where every repository finds them: each path is told once.
fn print_several(
    goals: &Goals,
    (goal, repos, record): (&GoalName, &GoalRepos, &Record),
    (entries, runs): (&[Logged], &[RunLine]),
    all: &[Ready],
    out: &mut dyn Write,
) {
    writeln!(out, "{}", dry_run_head(goal, repos, record)).ok();
    let mut told: BTreeSet<PathBuf> = BTreeSet::new();
    let parts: Vec<Part<'_>> = all.iter().map(Ready::part).collect();
    for (ready, part) in all.iter().zip(&parts) {
        writeln!(out, "{}", dry_run_part(goal, part)).ok();
        let of = belongs(goal, (&ready.roadmap, &ready.shipped), (entries, runs));
        let place = (ready.common.as_path(), goals);
        let found = goal_leftovers::gather(&ready.git, place, &of, &ready.head.gate.base);
        let cleanup = Cleanup {
            receipts: found.receipts.map(|paths| {
                let new = paths.into_iter();
                new.filter(|path| told.insert(path.clone())).collect()
            }),
            ..found
        };
        for line in dry_run_lines(goal, &cleanup) {
            writeln!(out, "{line}").ok();
        }
        if ready.private {
            for line in printed_issues(&ready.issues) {
                writeln!(out, "{line}").ok();
            }
        }
    }
    writeln!(out, "{}", dry_run_owner(&parts)).ok();
}

// The goal is the first word here, not `--goal`: `stand` gets it as the flag.
fn stand_of(args: &[OsString]) -> Result<Stand, Failure> {
    let words = parse_args(args).map_or_else(
        |_why| Vec::new(),
        |(goal, _)| vec!["--goal".into(), goal.to_string().into()],
    );
    stand(&words)
}

// The setup of the folder, then the arguments, then the goal. Outside a repository there is no such
// folder, and a goal in one repository then still says what is wrong with its own.
pub(crate) fn run(
    args: &[OsString],
    out: &mut dyn Write,
    _err: &mut dyn Write,
) -> Result<(), Failure> {
    let stand = stand_of(args)?;
    let loaded = match (&stand, load_chosen(stand.git(), OsStr::new(HEAD))) {
        (Stand::Inside(_), Err(why)) => return Err(why),
        (Stand::Inside(_) | Stand::Outside(_), loaded) => loaded,
    };
    let (goal, confirm) = parse_args(args)?;
    let found = repo_goals(stand.git())?;
    found.own(&goal)?;
    if let Some(repos) = found.several(&goal) {
        return run_several(&stand, found.goals(), (&goal, repos, confirm), out);
    }
    let outside = match &stand {
        Stand::Inside(_) => None,
        Stand::Outside(git) => Some(shown_from_here(git.top())),
    };
    let of = (goal, confirm, outside.as_deref());
    run_one(&stand.into_git(), loaded?, &found, of, out)
}

fn run_one(
    git: &Git,
    loaded: Loaded,
    found: &RepoGoals,
    (goal, confirm, outside): (GoalName, bool, Option<&str>),
    out: &mut dyn Write,
) -> Result<(), Failure> {
    let (head, private) = (loaded.setup, loaded.source == SetupSource::Private);
    let common = git.common_dir()?;
    let repo = Repo::of(&common);
    let goals = found.goals();
    let here = &found.here().path;
    let roadmap = load_goal(goals, &goal)?;
    let entries = read_logbook(goals, &goal)?;
    let runs = goal_runs(goals, &goal);
    let findings = receipt_findings(goals, &repo, &entries);
    let planned = plan(&goal, &roadmap, &entries, &findings)
        .map_err(|open| Failure::no(not_complete_text(&goal, &open)))?;
    let slices: Vec<SliceName> = roadmap.elements.iter().map(element_name).cloned().collect();
    let folded = chosen_fold(git, goals, &goal, (&slices, private, &head.gate.base))?;
    let maps_folded = folded.as_ref().map_or(0, |(count, _)| *count);
    let recorded = recorded_so_far(goals, &goal, recorded_issues)?;
    let mut urls = recorded.clone().unwrap_or_default();
    if urls.len() > planned.issues.len() {
        return Err(more_recorded(&goal));
    }
    let remaining = planned.issues.get(urls.len()..).unwrap_or_default();
    let shipped = shipped_slices(&roadmap, &entries);
    let of = belongs(&goal, (&roadmap, &shipped), (&entries, &runs));

    let keep = head.metrics.keep;
    if !confirm {
        print_dry_run(
            git,
            (&common, goals),
            (&goal, &of, &head, &entries),
            (
                remaining,
                (planned.joined, planned.fixed),
                maps_folded,
                private,
            ),
            out,
        );
        return Ok(());
    }
    if private {
        return confirm_private(
            git,
            (&common, goals, here),
            (&goal, &of, &head.gate.base),
            (folded.as_ref(), &slices),
            (remaining, &urls, keep, recorded.is_some()),
            out,
        );
    }

    if let Some((_, folded)) = &folded {
        stage_fold(git, &goal, &folded_toml(&goal, folded))?;
    }
    if recorded.is_none() {
        write_completion(goals, &goal, &metrics_toml(&urls, here))?;
    }
    for issue in remaining {
        match create_issue(git.top(), &issue.title, &issue.body) {
            Ok(url) => {
                urls.push(url);
                write_completion(goals, &goal, &metrics_toml(&urls, here))?;
            }
            Err(why) => {
                return Err(Failure::no(issue_failed(
                    issue,
                    &why,
                    &urls,
                    folded.is_some(),
                )));
            }
        }
    }
    remove_goal(goals, &goal)?;
    if !keep {
        mark_used(goals, &goal, here)?;
        remove_kept(goals, &goal)?;
    }
    // The goal is already deleted: what cannot be removed is told, and nothing stops the completion.
    goal_leftovers::remove(git, (&common, goals), &of, &head.gate.base, out);
    let pull_request = folded
        .as_ref()
        .map(|_| open_coverage_pr(git, &goal, &head.gate.base, maps_folded, &urls));
    let left_in = (head.gate.base.as_str(), outside);
    let pull_request = pull_request.as_ref();
    let done = done_text(&goal, &urls, keep, maps_folded, left_in, pull_request);
    writeln!(out, "{done}").ok();
    Ok(())
}
