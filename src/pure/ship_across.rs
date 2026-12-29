use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use toml::{Table, Value};

use crate::pure::base::BranchName;
use crate::pure::complete::{
    IssueDraft, PullRequest, counted_titles, coverage_body, coverage_branch, coverage_commands,
    coverage_state, coverage_title, decisions_text, folded_into, maps_noun, metrics_toml,
    recorded_issues,
};
use crate::pure::goal::GoalName;
use crate::pure::goal_pick::{element_name, element_named};
use crate::pure::goal_repo::{GoalRepo, GoalRepos, slice_repo, toml_string};
use crate::pure::logbook::{Entry, Logged, is_shipped_by};
use crate::pure::repo_path::RepoPath;
use crate::pure::roadmap::{Element, Roadmap, SliceName, splits};
use crate::pure::state::waiting_on;
use crate::pure::text::comma_list;

fn was_started(entries: &[Logged], slice: &SliceName) -> bool {
    entries
        .iter()
        .any(|logged| logged.slice == *slice && matches!(logged.entry, Entry::Started { .. }))
}

// The answer `shipit start` gives with the whole goal in hand, for a goal of which a repository
// cannot be read. `here` is the name the goal gives the repository that holds the slice's branch.
pub(crate) fn holds_a_place(
    (goal, repos): (&GoalName, &GoalRepos),
    (roadmap, entries): (&Roadmap, &[Logged]),
    here: &str,
    slice: &SliceName,
) -> bool {
    match element_named(roadmap, slice) {
        None => true,
        Some(Element::Proof(_)) => repos.first().name != here,
        Some(Element::Slice(found)) => {
            let started = was_started(entries, slice);
            let home = slice_repo(goal, repos, (slice, found.repo.as_ref()), started);
            let runs = found.split_into.is_empty() && !is_shipped_by(entries, slice);
            runs || home.map_or(true, |home| home.name != here)
        }
    }
}

// What a slice waits for, in roadmap order: a split slice stands for its parts.
pub(crate) fn comes_after<'a>(roadmap: &'a Roadmap, slice: &SliceName) -> Vec<&'a Element> {
    let after = match element_named(roadmap, slice) {
        None => return Vec::new(),
        Some(Element::Slice(found)) => &found.after,
        Some(Element::Proof(found)) => &found.after,
    };
    let splits = splits(roadmap);
    let before = waiting_on(slice, after, (&[], &splits));
    let elements = roadmap.elements.iter();
    elements
        .filter(|element| before.contains(&element_name(element)))
        .collect()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListedPullRequest {
    url: String,
    state: String,
    is_cross_repository: bool,
}

// The address of the first pull request in the list of `gh pr list --json` that is ours. Anyone can
// open one from a fork with the same branch name.
pub(crate) fn our_pull_request(json: &str) -> Option<String> {
    let listed: Vec<ListedPullRequest> = serde_json::from_str(json).ok()?;
    let ours = listed
        .into_iter()
        .find(|one| matches!(one.state.as_str(), "OPEN" | "MERGED") && !one.is_cross_repository);
    ours.map(|one| one.url)
}

const FOLDS: &str = ".shipit/coverage";
const PRIVATE_FOLDS: &str = ".git/shipit/coverage";
const NO_MAP: &str = "no coverage map to fold";

// The words of `fold` in the record that are no address.
const PRIVATE: &str = "private";
const NOTHING: &str = "none";

// What the coverage maps of a repository became.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Fold {
    Opened(String),
    Private,
    Nothing,
}

// What a completion over several repositories did in one of them. No `fold` until its part is done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Made {
    pub(crate) name: String,
    pub(crate) path: PathBuf,
    pub(crate) issues: Vec<String>,
    pub(crate) fold: Option<Fold>,
}

// The name of the repository of each name of the roadmap and the logbook. A proof step, and a slice
// the roadmap no longer has, are in the first.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Homes(BTreeMap<SliceName, String>);

impl Homes {
    pub(crate) fn is_in(&self, slice: &SliceName, repo: &str) -> bool {
        self.0.get(slice).is_some_and(|home| home == repo)
    }
}

// A slice of a repository the goal does not have is an error, so that nothing of it is ever put in a
// wrong one.
pub(crate) fn homes(
    goal: &GoalName,
    repos: &GoalRepos,
    roadmap: &Roadmap,
    entries: &[Logged],
) -> Result<Homes, Vec<String>> {
    let first = &repos.first().name;
    let mut found: BTreeMap<SliceName, String> = entries
        .iter()
        .map(|logged| (logged.slice.clone(), first.clone()))
        .collect();
    let mut lost = Vec::new();
    for element in &roadmap.elements {
        let name = element_name(element);
        let home = match element {
            Element::Proof(_) => Ok(repos.first()),
            // Only slices that have shipped are asked for, so each was started.
            Element::Slice(slice) => slice_repo(goal, repos, (name, slice.repo.as_ref()), true),
        };
        match home {
            Ok(repo) => {
                found.insert(name.clone(), repo.name.clone());
            }
            Err(why) => lost.push(why),
        }
    }
    if lost.is_empty() {
        Ok(Homes(found))
    } else {
        Err(lost)
    }
}

pub(crate) fn elements_by_repo(homes: &Homes, roadmap: Roadmap) -> BTreeMap<String, Vec<Element>> {
    let mut found: BTreeMap<String, Vec<Element>> = BTreeMap::new();
    for element in roadmap.elements {
        if let Some(home) = homes.0.get(element_name(&element)) {
            found.entry(home.clone()).or_default().push(element);
        }
    }
    found
}

pub(crate) fn entries_of(homes: &Homes, repo: &str, entries: &[Logged]) -> Vec<Logged> {
    entries
        .iter()
        .filter(|logged| homes.is_in(&logged.slice, repo))
        .cloned()
        .collect()
}

// The first keys are those of a record of one repository, which keep the goal's name taken.
pub(crate) fn record_toml(made: &[Made]) -> String {
    let addresses = |issues: &[String]| {
        let quoted: Vec<String> = issues.iter().map(|issue| toml_string(issue)).collect();
        quoted.join(", ")
    };
    let issues: Vec<String> = made.iter().flat_map(|one| one.issues.clone()).collect();
    let tables = made.iter().map(|one| {
        let fold = one.fold.as_ref().map(|fold| {
            let word = match fold {
                Fold::Opened(address) => address,
                Fold::Private => PRIVATE,
                Fold::Nothing => NOTHING,
            };
            format!("fold = {}\n", toml_string(word))
        });
        format!(
            "\n[[complete.repository]]\nname = {}\npath = {}\nissues = [{}]\n{}",
            toml_string(&one.name),
            toml_string(&one.path.to_string_lossy()),
            addresses(&one.issues),
            fold.unwrap_or_default()
        )
    });
    let first = made.first().map(|one| one.path.as_path());
    let head = metrics_toml(&issues, first.unwrap_or(Path::new("")));
    std::iter::once(head).chain(tables).collect()
}

fn made_in(table: &Value) -> Option<Made> {
    let text = |key: &str| table.get(key)?.as_str().map(str::to_owned);
    let issues = table.get("issues")?.as_array()?;
    let fold = match table.get("fold") {
        None => None,
        Some(word) => Some(match word.as_str()? {
            PRIVATE => Fold::Private,
            NOTHING => Fold::Nothing,
            address => Fold::Opened(address.to_owned()),
        }),
    };
    Some(Made {
        name: text("name")?,
        path: PathBuf::from(text("path")?),
        issues: issues
            .iter()
            .map(|issue| issue.as_str().map(str::to_owned))
            .collect::<Option<_>>()?,
        fold,
    })
}

// None for a record that is not a half-done completion of this goal. One of a goal that had one
// repository then gives its issues to the first.
pub(crate) fn recorded(table: &Table, repos: &GoalRepos) -> Option<Vec<Made>> {
    let issues = recorded_issues(table)?;
    let Some(tables) = table.get("complete")?.get("repository") else {
        let GoalRepo { name, path } = repos.first().clone();
        return Some(vec![Made {
            name,
            path,
            issues,
            fold: None,
        }]);
    };
    let made = tables
        .as_array()?
        .iter()
        .map(made_in)
        .collect::<Option<Vec<Made>>>()?;
    let names: BTreeSet<&str> = made.iter().map(|one| one.name.as_str()).collect();
    let known = names
        .iter()
        .all(|name| repos.all().any(|repo| repo.name == *name));
    (known && names.len() == made.len()).then_some(made)
}

// Whether the completion record stays: every repository of the goal has its say.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Record {
    Kept,
    KeptFor(Vec<String>),
    Deleted,
}

// Each repository with its `metrics.keep`; None when it cannot be asked, and then it did not say
// false, so the record stays.
pub(crate) fn record_end(says: &[(&str, Option<bool>)]) -> Record {
    let stay: Vec<String> = says
        .iter()
        .filter(|(_, keep)| *keep != Some(false))
        .map(|(name, _)| (*name).to_owned())
        .collect();
    if stay.is_empty() {
        Record::Deleted
    } else if stay.len() == says.len() {
        Record::Kept
    } else {
        Record::KeptFor(stay)
    }
}

// One repository of a dry run. `issues` are those still to make, `done` the fold of the record.
pub(crate) struct Part<'a> {
    pub(crate) repo: &'a GoalRepo,
    pub(crate) private: bool,
    pub(crate) issues: &'a [IssueDraft],
    pub(crate) counts: (u64, u64),
    pub(crate) maps: usize,
    pub(crate) done: Option<&'a Fold>,
    pub(crate) decisions: Option<(&'a RepoPath, Vec<String>)>,
}

pub(crate) fn dry_run_head(goal: &GoalName, repos: &GoalRepos, record: &Record) -> String {
    let (keeps, deletes) = match record {
        Record::Kept => (format!("metrics/{goal}.toml"), format!("goals/{goal}/")),
        Record::KeptFor(names) => (
            format!(
                "metrics/{goal}.toml (metrics.keep is not false in {})",
                comma_list(names)
            ),
            format!("goals/{goal}/"),
        ),
        Record::Deleted => (
            "nothing ([metrics] keep = false in every repository)".to_owned(),
            format!("goals/{goal}/ and metrics/{goal}.toml"),
        ),
    };
    format!(
        "goal {goal} is complete, over several repositories ({}). Keeps: {keeps}. Deletes: {deletes}.",
        repos.names()
    )
}

pub(crate) fn repo_label(repo: &GoalRepo) -> String {
    format!("repository {} ({})", repo.name, repo.path.display())
}

fn before_text(goal: &GoalName, fold: &Fold) -> String {
    match fold {
        Fold::Opened(address) => format!("done before: pull request {address}"),
        Fold::Private => format!("done before: folded into {PRIVATE_FOLDS}/{goal}.toml"),
        Fold::Nothing => format!("done before: {NO_MAP}"),
    }
}

pub(crate) fn dry_run_part(goal: &GoalName, part: &Part<'_>) -> String {
    let titles: Vec<&str> = part
        .issues
        .iter()
        .map(|issue| issue.title.as_str())
        .collect();
    let label = if part.private {
        "Known issues to print"
    } else {
        "GitHub issues to create"
    };
    let issues = format!("{label} {}.", counted_titles(&titles, part.counts));
    let work = match part.done {
        Some(fold) if titles.is_empty() => format!("{}.", before_text(goal, fold)),
        Some(fold) => format!("{}. {issues}", before_text(goal, fold)),
        None => {
            let maps = maps_noun(part.maps);
            let folds = if part.maps == 0 {
                "nothing".to_owned()
            } else if part.private {
                format!("{maps} into {PRIVATE_FOLDS}/{goal}.toml")
            } else {
                format!("{maps} into {FOLDS}/{goal}.toml, in a pull request of its own")
            };
            format!("{issues} Folds: {folds}.")
        }
    };
    let decisions = part
        .decisions
        .as_ref()
        .map(|(_path, lines)| decisions_text(lines));
    format!(
        "{}: {work}{}",
        repo_label(part.repo),
        decisions.unwrap_or_default()
    )
}

pub(crate) fn dry_run_owner(parts: &[Part<'_>]) -> String {
    let files: Vec<String> = parts
        .iter()
        .filter_map(|part| {
            let (path, lines) = part.decisions.as_ref()?;
            (!lines.is_empty()).then(|| format!("{} of {}", path.as_str(), part.repo.name))
        })
        .collect();
    let check = if files.is_empty() {
        String::new()
    } else {
        format!(
            "check that each owner decision is in {}, then ",
            files.join(" and in ")
        )
    };
    format!("Owner: {check}confirm, then run it again with --confirm.")
}

// The coverage branch of a repository, against its base branch. `Other`: ShipIt did not make it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Branch {
    Missing,
    Empty,
    HoldsTheFold,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ToFold {
    Nothing,
    Private,
    Committed(Branch),
}

// What is left of the fold of a repository. `reset`: the empty branch goes first. `Push`: the branch
// holds the fold and only its pull request is missing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Work {
    Done,
    Nothing,
    Private,
    Stage { reset: bool },
    Push,
    Blocked,
}

pub(crate) const fn work_left(done: Option<&Fold>, to_fold: ToFold) -> Work {
    match (done, to_fold) {
        (Some(_), _) => Work::Done,
        (None, ToFold::Nothing) => Work::Nothing,
        (None, ToFold::Private) => Work::Private,
        (None, ToFold::Committed(Branch::Missing)) => Work::Stage { reset: false },
        (None, ToFold::Committed(Branch::Empty)) => Work::Stage { reset: true },
        (None, ToFold::Committed(Branch::HoldsTheFold)) => Work::Push,
        (None, ToFold::Committed(Branch::Other)) => Work::Blocked,
    }
}

// `Created` holds every issue of the repository, and after `FoldEnd::Before` only the new ones.
pub(crate) enum Issues<'a> {
    Created(&'a [String]),
    Printed(usize),
}

// `Before`: the record had it as done. `folder`: where the commands that are left run.
pub(crate) enum FoldEnd<'a> {
    Before(&'a Fold),
    Nothing,
    Private {
        maps: usize,
    },
    Committed {
        maps: usize,
        base: &'a BranchName,
        folder: &'a str,
        pull_request: &'a PullRequest,
    },
}

pub(crate) fn finished_text(
    goal: &GoalName,
    repo: &GoalRepo,
    issues: &Issues<'_>,
    fold: &FoldEnd<'_>,
) -> String {
    let (count, made) = match issues {
        Issues::Created(urls) => (
            urls.len(),
            format!("{} issues created ({})", urls.len(), comma_list(*urls)),
        ),
        Issues::Printed(count) => (*count, format!("{count} known issues printed above")),
    };
    let done = match fold {
        FoldEnd::Before(fold) if count == 0 => before_text(goal, fold),
        FoldEnd::Before(fold) => format!("{}; {made}", before_text(goal, fold)),
        FoldEnd::Nothing => format!("{made}; {NO_MAP}"),
        FoldEnd::Private { maps } => {
            format!("{made}; {}", folded_into(goal, *maps, PRIVATE_FOLDS))
        }
        FoldEnd::Committed {
            maps,
            base,
            folder,
            pull_request,
        } => {
            let folded = folded_into(goal, *maps, FOLDS);
            let branch = coverage_branch(goal);
            match pull_request {
                PullRequest::Opened(address) => {
                    format!("{made}; {folded} and committed on {branch}: pull request {address}")
                }
                PullRequest::Left { why, next } => {
                    let urls: &[String] = match issues {
                        Issues::Created(urls) => urls,
                        Issues::Printed(_) => &[],
                    };
                    let title = coverage_title(goal, *maps);
                    let body = coverage_body(goal, *maps, urls);
                    let left: Vec<String> =
                        coverage_commands(&branch, base.as_str(), *next, &title, &body)
                            .iter()
                            .map(|command| in_folder(folder, command))
                            .collect();
                    format!(
                        "{made}; {folded}, {}, and no pull request is open ({why}); run each of these alone:\n{}",
                        coverage_state(goal, *next),
                        left.join("\n")
                    )
                }
            }
        }
    };
    format!("{}: {done}", repo_label(repo))
}

fn in_folder(folder: &str, command: &str) -> String {
    command.strip_prefix("git ").map_or_else(
        || format!("cd {folder} && {command}"),
        |rest| format!("git -C {folder} {rest}"),
    )
}

pub(crate) fn end_text(goal: &GoalName, repos: &GoalRepos, record: &Record) -> String {
    let end = match record {
        Record::Kept => format!("metrics/{goal}.toml kept, goals/{goal}/ deleted"),
        Record::KeptFor(names) => format!(
            "metrics/{goal}.toml kept (metrics.keep is not false in {}), goals/{goal}/ deleted",
            comma_list(names)
        ),
        Record::Deleted => format!("goals/{goal}/ and metrics/{goal}.toml deleted"),
    };
    format!(
        "goal {goal} completed over several repositories ({}): {end}",
        repos.names()
    )
}

pub(crate) fn stopped_text(goal: &GoalName, repo: &GoalRepo, why: &str, done: &[&str]) -> String {
    let done = if done.is_empty() {
        "none".to_owned()
    } else {
        comma_list(done)
    };
    format!(
        "{}: {why}; done: {done}; run shipit complete {goal} --confirm again, and it goes on from here",
        repo_label(repo)
    )
}

pub(crate) fn not_ready_text(goal: &GoalName, problems: &[String]) -> String {
    format!(
        "goal {goal} is not ready in every repository; this run changed nothing:\n{}",
        problems.join("\n")
    )
}

pub(crate) fn blocked_text(goal: &GoalName) -> String {
    let branch = coverage_branch(goal);
    format!(
        "the branch {branch} is there and is not this fold: rename it (git branch -m {branch} <new name>)"
    )
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::pure::complete::{
        Findings, Step, issue_drafts, metrics_toml, recorded_issues, recorded_repo,
    };
    use crate::pure::goal_repo::RepoName;
    use crate::pure::roadmap::{Proof, Slice};
    use crate::pure::setup::toml_table;

    const NAMES: [&str; 5] = ["s0", "s1", "s2", "s3", "s4"];

    fn goal() -> GoalName {
        GoalName::parse("demo").expect("a goal name")
    }

    fn slice(name: &str) -> SliceName {
        SliceName::parse(name).expect("a slice name")
    }

    // The repositories r0, r1, ... at /r0, /r1, ...
    fn repos(count: usize) -> GoalRepos {
        let entries = (0..count)
            .map(|at| GoalRepo {
                name: format!("r{at}"),
                path: PathBuf::from(format!("/r{at}")),
            })
            .collect();
        GoalRepos::of(entries).expect("a list of repositories")
    }

    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Kind {
        Whole,
        Split,
        Proof,
    }

    // One element of a roadmap: where it names its repository (r3 is none of the goal's), what it
    // is, and whether the logbook holds its start and its end.
    #[derive(Debug, Clone)]
    struct Drawn {
        repo: Option<usize>,
        kind: Kind,
        started: bool,
        shipped: bool,
    }

    fn drawn() -> impl Strategy<Value = Drawn> {
        let kind =
            prop_oneof![3 => Just(Kind::Whole), 1 => Just(Kind::Split), 1 => Just(Kind::Proof)];
        let repo = prop_oneof![4 => (0..4_usize).prop_map(Some), 1 => Just(None)];
        (repo, kind, any::<bool>(), any::<bool>()).prop_map(|(repo, kind, started, shipped)| {
            Drawn {
                repo,
                kind,
                started,
                shipped,
            }
        })
    }

    fn proof(name: &str, after: Vec<SliceName>) -> Element {
        Element::Proof(Proof {
            name: slice(name),
            after,
            meets: Vec::new(),
            how: "seen".to_owned(),
        })
    }

    fn element(at: usize, drawn: &Drawn) -> Element {
        let name = slice(NAMES[at]);
        match drawn.kind {
            Kind::Proof => proof(NAMES[at], Vec::new()),
            Kind::Whole | Kind::Split => Element::Slice(Slice {
                name,
                repo: drawn
                    .repo
                    .map(|repo| RepoName::parse(&format!("r{repo}")).expect("a name")),
                after: Vec::new(),
                meets: Vec::new(),
                owns: Vec::new(),
                test_drive: false,
                split_into: if drawn.kind == Kind::Split {
                    vec![slice(NAMES[(at + 1) % NAMES.len()])]
                } else {
                    Vec::new()
                },
            }),
        }
    }

    fn roadmap(all: &[Drawn]) -> Roadmap {
        Roadmap {
            goal: goal(),
            elements: all
                .iter()
                .enumerate()
                .map(|(at, one)| element(at, one))
                .collect(),
        }
    }

    fn logbook(all: &[Drawn]) -> Vec<Logged> {
        let mut entries = Vec::new();
        for (at, one) in all.iter().enumerate() {
            let mut log = |entry| {
                entries.push(Logged {
                    slice: slice(NAMES[at]),
                    entry,
                });
            };
            if one.started {
                log(Entry::Started {
                    branch: format!("slice/demo/{}", NAMES[at]),
                });
            }
            if one.shipped {
                log(Entry::ShippedMerge {
                    commit: "c".repeat(40),
                    matched: true,
                    note: None,
                });
            }
        }
        entries
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_branch_holds_a_place_unless_its_slice_shipped_or_was_split(
            all in proptest::collection::vec(drawn(), 1..5),
            here in 0..3_usize,
            at in 0..5_usize,
        ) {
            // The roadmap has at most four of the five names.
            let expected = match all.get(at) {
                None => true,
                Some(one) if one.kind == Kind::Proof => here != 0,
                Some(one) => {
                    let home = match one.repo {
                        Some(repo) => (repo < 3).then_some(repo),
                        None => one.started.then_some(0),
                    };
                    home != Some(here) || !(one.shipped || one.kind == Kind::Split)
                }
            };
            prop_assert_eq!(
                holds_a_place(
                    (&goal(), &repos(3)),
                    (&roadmap(&all), &logbook(&all)),
                    &format!("r{here}"),
                    &slice(NAMES[at]),
                ),
                expected
            );
        }

        #[test]
        fn a_slice_comes_after_proof_steps_and_the_parts_of_a_split_slice_each_named_once(
            drawn in proptest::collection::vec(
                (
                    proptest::bool::weighted(0.25),
                    proptest::collection::btree_set(0..5_usize, 0..4),
                    proptest::collection::btree_set(0..5_usize, 0..3),
                ),
                5,
            ),
            own in 0..5_usize,
        ) {
            // A slice is split only into later slices, so no split is a loop.
            let is_proof = |at: usize| at != own && drawn[at].0;
            let parts = |at: usize| -> Vec<usize> {
                let split = drawn[at].2.iter().copied();
                split.filter(|part| *part > at && !is_proof(at) && !is_proof(*part)).collect()
            };
            let after = |at: usize| -> Vec<usize> {
                drawn[at].1.iter().copied().filter(|other| *other != at).collect()
            };
            let names = |all: Vec<usize>| all.into_iter().map(|at| slice(NAMES[at])).collect();
            let elements = (0..5)
                .map(|at| {
                    if is_proof(at) {
                        return proof(NAMES[at], names(after(at)));
                    }
                    Element::Slice(Slice {
                        name: slice(NAMES[at]),
                        repo: None,
                        after: names(after(at)),
                        meets: Vec::new(),
                        owns: Vec::new(),
                        test_drive: false,
                        split_into: names(parts(at)),
                    })
                })
                .collect();
            let roadmap = Roadmap { goal: goal(), elements };
            // From the last to the first: what each name stands for, itself or all below its parts.
            let mut below: Vec<Vec<usize>> = vec![Vec::new(); 5];
            for at in (0..5).rev() {
                below[at] = parts(at).into_iter().flat_map(|part| {
                    std::iter::once(part).chain(below[part].clone())
                }).collect();
            }
            let expected: Vec<&str> = (0..5)
                .filter(|at| parts(*at).is_empty())
                .filter(|at| {
                    after(own).into_iter().any(|before| {
                        // A part does not come after the slice it is a part of.
                        (before == *at || below[before].contains(at)) && !below[before].contains(&own)
                    })
                })
                .map(|at| NAMES[at])
                .collect();
            let found: Vec<String> = comes_after(&roadmap, &slice(NAMES[own]))
                .into_iter()
                .map(|element| element_name(element).to_string())
                .collect();
            prop_assert_eq!(found, expected);
        }

        #[test]
        fn only_an_open_or_merged_pull_request_that_is_no_fork_is_taken(
            listed in proptest::collection::vec((0..4_usize, proptest::bool::weighted(0.4)), 0..5),
            broken in "[a-z\\[{ ]{0,8}",
        ) {
            let states = ["OPEN", "MERGED", "CLOSED", "DRAFT"];
            let address = |at: usize| format!("https://example.invalid/pull/{at}");
            let json: Vec<serde_json::Value> = listed
                .iter()
                .enumerate()
                .map(|(at, (state, fork))| {
                    serde_json::json!({
                        "url": address(at), "state": states[*state], "isCrossRepository": fork
                    })
                })
                .collect();
            let expected = listed.iter().position(|(state, fork)| *state < 2 && !fork).map(address);
            prop_assert_eq!(our_pull_request(&serde_json::Value::from(json).to_string()), expected);
            prop_assert_eq!(our_pull_request(&broken), None);
        }

        #[test]
        fn every_draft_is_in_exactly_one_repository_and_no_other_repository_changes_it(
            all in proptest::collection::vec(drawn(), 1..5),
            issues in proptest::collection::vec((0..5_usize, 1..9_u8), 0..8),
            extra in (0..5_usize, 1..9_u8),
        ) {
            // The same known issue logged twice is one.
            let mut seen = BTreeSet::new();
            let issues: Vec<(usize, u8)> =
                issues.into_iter().filter(|one| seen.insert(*one)).collect();
            let issue = |(at, finding): &(usize, u8)| Logged {
                slice: slice(NAMES[*at]),
                entry: Entry::KnownIssue {
                    kind: "informed-review".to_owned(),
                    key: "c".repeat(40),
                    finding: format!("F{finding}"),
                    reason: "later".to_owned(),
                    by: "opus:high".to_owned(),
                },
            };
            let title = |(at, finding): &(usize, u8)| {
                format!(
                    "demo/{}: informed-review F{finding}: (the receipt is not in the store)",
                    NAMES[*at]
                )
            };
            let titles = |entries: &[Logged]| -> Vec<String> {
                let (drafts, _, _) = issue_drafts(&goal(), entries, &Findings::new());
                drafts.into_iter().map(|draft| draft.title).collect()
            };
            let home = |at: usize| match all.get(at) {
                Some(Drawn { kind: Kind::Whole | Kind::Split, repo: Some(repo), .. }) => *repo,
                Some(_) | None => 0,
            };
            let roadmap = roadmap(&all);
            let mut entries = logbook(&all);
            entries.extend(issues.iter().map(issue));
            let lost: Vec<String> = (0..all.len())
                .filter(|at| home(*at) == 3)
                .map(|at| {
                    format!(
                        "slice \"{}\" is in repository \"r3\", which goal \"demo\" does not have (r0, r1, r2): store a roadmap version that names one of them",
                        NAMES[at]
                    )
                })
                .collect();
            let found = homes(&goal(), &repos(3), &roadmap, &entries);
            if !lost.is_empty() {
                prop_assert_eq!(found, Err(lost));
                return Ok(());
            }
            let found = found.expect("the repository of each slice");
            let mut together = Vec::new();
            let mut more = entries.clone();
            more.push(issue(&extra));
            let after = homes(&goal(), &repos(3), &roadmap, &more).expect("the same repositories");
            for repo in 0..3 {
                let name = format!("r{repo}");
                let own = titles(&entries_of(&found, &name, &entries));
                let expected: Vec<String> =
                    issues.iter().filter(|(at, _)| home(*at) == repo).map(title).collect();
                prop_assert_eq!(&own, &expected);
                if home(extra.0) != repo {
                    prop_assert_eq!(&titles(&entries_of(&after, &name, &more)), &own);
                }
                together.extend(own);
            }
            let mut whole = titles(&entries);
            whole.sort();
            together.sort();
            prop_assert_eq!(together, whole);
        }

        #[test]
        fn the_record_of_several_reads_back_and_keeps_the_name_for_the_first(
            drawn in proptest::collection::vec(
                (
                    "[a-z \"\\\\']{1,8}",
                    proptest::collection::vec("[a-z0-9/]{1,8}", 0..3),
                    0..4_usize,
                ),
                1..4,
            ),
        ) {
            let made: Vec<Made> = drawn
                .iter()
                .enumerate()
                .map(|(at, (path, issues, fold))| Made {
                    name: format!("r{at}"),
                    path: PathBuf::from(format!("/{path}")),
                    issues: issues
                        .iter()
                        .map(|issue| format!("https://example.invalid/{issue}"))
                        .collect(),
                    fold: match fold {
                        0 => None,
                        1 => Some(Fold::Private),
                        2 => Some(Fold::Nothing),
                        _ => Some(Fold::Opened(format!("https://example.invalid/pull/{at}"))),
                    },
                })
                .collect();
            let read = |text: &str| toml_table(text.as_bytes()).expect("a TOML record");
            let text = record_toml(&made);
            let table = read(&text);
            let issues: Vec<String> = made.iter().flat_map(|one| one.issues.clone()).collect();
            let first = made.first().expect("one repository");
            prop_assert_eq!(recorded_issues(&table), Some(issues.clone()));
            prop_assert_eq!(recorded_repo(&text), Some(first.path.clone()));
            prop_assert_eq!(recorded(&table, &repos(3)), Some(made.clone()));
            // A name twice, or one the goal does not have.
            let twice: Vec<Made> = made.iter().chain([first]).cloned().collect();
            prop_assert_eq!(recorded(&read(&record_toml(&twice)), &repos(3)), None);
            let last = Made { name: "r3".to_owned(), ..first.clone() };
            let unknown: Vec<Made> = made.iter().cloned().chain([last]).collect();
            prop_assert_eq!(recorded(&read(&record_toml(&unknown)), &repos(3)), None);
            // The record of the goal while it had one repository.
            let one = metrics_toml(&issues, &first.path);
            let to_first = Made {
                name: "r0".to_owned(),
                path: PathBuf::from("/r0"),
                issues,
                fold: None,
            };
            prop_assert_eq!(recorded(&read(&one), &repos(3)), Some(vec![to_first]));
        }

        #[test]
        fn the_record_goes_only_when_every_repository_says_so(
            drawn in prop_oneof![
                proptest::collection::vec(Just(Some(false)), 1..5),
                proptest::collection::vec(
                    prop_oneof![Just(Some(true)), Just(Some(false)), Just(None)],
                    1..5,
                ),
            ],
        ) {
            let says: Vec<(&str, Option<bool>)> = NAMES.into_iter().zip(drawn).collect();
            let stay: Vec<String> = says
                .iter()
                .filter(|(_, keep)| *keep != Some(false))
                .map(|(name, _)| (*name).to_owned())
                .collect();
            let expected = if stay.is_empty() {
                Record::Deleted
            } else if stay.len() == says.len() {
                Record::Kept
            } else {
                Record::KeptFor(stay)
            };
            prop_assert_eq!(record_end(&says), expected);
        }
    }

    fn two() -> GoalRepos {
        let repo = |name: &str| GoalRepo {
            name: name.to_owned(),
            path: PathBuf::from(format!("/p/{name}")),
        };
        GoalRepos::of(vec![repo("backend"), repo("frontend")]).expect("names that differ")
    }

    fn a_problem() -> IssueDraft {
        IssueDraft {
            title: "demo/alpha: second-opinion F1: a problem".to_owned(),
            body: String::new(),
        }
    }

    #[test]
    fn the_dry_run_says_each_text_of_the_contract() {
        let (goal, repos) = (goal(), two());
        let first = "goal demo is complete, over several repositories (backend, frontend). Keeps: ";
        for (record, end) in [
            (Record::Kept, "metrics/demo.toml. Deletes: goals/demo/."),
            (
                Record::KeptFor(vec!["frontend".to_owned(), "tools".to_owned()]),
                "metrics/demo.toml (metrics.keep is not false in frontend, tools). Deletes: goals/demo/.",
            ),
            (
                Record::Deleted,
                "nothing ([metrics] keep = false in every repository). Deletes: goals/demo/ and metrics/demo.toml.",
            ),
        ] {
            assert_eq!(
                dry_run_head(&goal, &repos, &record),
                format!("{first}{end}")
            );
        }

        let decisions = RepoPath::parse("docs/decisions.md").expect("a path");
        let issue = [a_problem()];
        let pull_request = Fold::Opened("https://example.invalid/pull/2".to_owned());
        let part = || Part {
            repo: repos.first(),
            private: false,
            issues: &[],
            counts: (0, 0),
            maps: 0,
            done: None,
            decisions: None,
        };
        let answer = "alpha second-opinion F2: owner: keep the name";
        for (part, end) in [
            (part(), "GitHub issues to create (0): none. Folds: nothing."),
            (
                Part {
                    issues: &issue,
                    counts: (2, 0),
                    maps: 1,
                    decisions: Some((&decisions, vec![answer.to_owned()])),
                    ..part()
                },
                "GitHub issues to create (1; 2 joined, 0 fixed): demo/alpha: second-opinion F1: a problem. Folds: 1 coverage map into .shipit/coverage/demo.toml, in a pull request of its own. Owner decisions (1): alpha second-opinion F2: owner: keep the name.",
            ),
            (
                Part {
                    private: true,
                    maps: 2,
                    decisions: Some((&decisions, Vec::new())),
                    ..part()
                },
                "Known issues to print (0): none. Folds: 2 coverage maps into .git/shipit/coverage/demo.toml. Owner decisions (0): none.",
            ),
            (
                Part {
                    done: Some(&pull_request),
                    ..part()
                },
                "done before: pull request https://example.invalid/pull/2.",
            ),
            (
                Part {
                    done: Some(&Fold::Nothing),
                    issues: &issue,
                    ..part()
                },
                "done before: no coverage map to fold. GitHub issues to create (1): demo/alpha: second-opinion F1: a problem.",
            ),
            (
                Part {
                    private: true,
                    done: Some(&Fold::Private),
                    issues: &issue,
                    ..part()
                },
                "done before: folded into .git/shipit/coverage/demo.toml. Known issues to print (1): demo/alpha: second-opinion F1: a problem.",
            ),
        ] {
            assert_eq!(
                dry_run_part(&goal, &part),
                format!("repository backend (/p/backend): {end}")
            );
        }

        let answers = |at: usize, lines: Vec<String>| Part {
            repo: repos.all().nth(at).expect("a repository"),
            decisions: Some((&decisions, lines)),
            ..part()
        };
        assert_eq!(
            dry_run_owner(&[answers(0, Vec::new()), part()]),
            "Owner: confirm, then run it again with --confirm."
        );
        assert_eq!(
            dry_run_owner(&[
                answers(0, vec![answer.to_owned()]),
                part(),
                answers(1, vec![answer.to_owned()]),
            ]),
            "Owner: check that each owner decision is in docs/decisions.md of backend and in docs/decisions.md of frontend, then confirm, then run it again with --confirm."
        );
    }

    #[test]
    fn a_rerun_does_what_the_record_and_the_branch_leave_and_nothing_twice() {
        let left = [
            (ToFold::Nothing, Work::Nothing),
            (ToFold::Private, Work::Private),
            (
                ToFold::Committed(Branch::Missing),
                Work::Stage { reset: false },
            ),
            (
                ToFold::Committed(Branch::Empty),
                Work::Stage { reset: true },
            ),
            (ToFold::Committed(Branch::HoldsTheFold), Work::Push),
            (ToFold::Committed(Branch::Other), Work::Blocked),
        ];
        let address = Fold::Opened("https://example.invalid/pull/2".to_owned());
        for (to_fold, work) in left {
            assert_eq!(work_left(None, to_fold), work, "{to_fold:?}");
            for done in [&address, &Fold::Private, &Fold::Nothing] {
                assert_eq!(work_left(Some(done), to_fold), Work::Done, "{to_fold:?}");
            }
        }
    }

    #[test]
    fn a_confirmed_run_says_each_text_of_the_contract() {
        let (goal, repos) = (goal(), two());
        let base = BranchName::parse("main").expect("a branch name");
        let issue = ["https://example.invalid/issues/1".to_owned()];
        let opened = PullRequest::Opened("https://example.invalid/pull/2".to_owned());
        let left = PullRequest::Left {
            why: "git push failed".to_owned(),
            next: Step::Push,
        };
        let address = Fold::Opened("https://example.invalid/pull/2".to_owned());
        let committed = |pull_request| FoldEnd::Committed {
            maps: 1,
            base: &base,
            folder: "backend",
            pull_request,
        };
        for (issues, fold, end) in [
            (
                Issues::Created(&issue),
                committed(&opened),
                "1 issues created (https://example.invalid/issues/1); 1 coverage map folded into .shipit/coverage/demo.toml and committed on plain/demo-coverage: pull request https://example.invalid/pull/2",
            ),
            (
                Issues::Created(&issue),
                committed(&left),
                "1 issues created (https://example.invalid/issues/1); 1 coverage map folded into .shipit/coverage/demo.toml, committed on plain/demo-coverage, and no pull request is open (git push failed); run each of these alone:\ngit -C backend push -u origin plain/demo-coverage\ncd backend && gh pr create --base main --head plain/demo-coverage --title 'Coverage demo: the 1 slice maps folded into .shipit/coverage/demo.toml (shipit complete demo)' --body 'shipit complete demo folded the 1 slice maps of goal demo into .shipit/coverage/demo.toml and removed them; GitHub issues made: https://example.invalid/issues/1.'",
            ),
            (
                Issues::Printed(0),
                FoldEnd::Private { maps: 2 },
                "0 known issues printed above; 2 coverage maps folded into .git/shipit/coverage/demo.toml",
            ),
            (
                Issues::Created(&issue),
                FoldEnd::Nothing,
                "1 issues created (https://example.invalid/issues/1); no coverage map to fold",
            ),
            (
                Issues::Created(&[]),
                FoldEnd::Before(&address),
                "done before: pull request https://example.invalid/pull/2",
            ),
            (
                Issues::Created(&issue),
                FoldEnd::Before(&Fold::Nothing),
                "done before: no coverage map to fold; 1 issues created (https://example.invalid/issues/1)",
            ),
            (
                Issues::Printed(1),
                FoldEnd::Before(&Fold::Private),
                "done before: folded into .git/shipit/coverage/demo.toml; 1 known issues printed above",
            ),
        ] {
            assert_eq!(
                finished_text(&goal, repos.first(), &issues, &fold),
                format!("repository backend (/p/backend): {end}")
            );
        }
        let first = "goal demo completed over several repositories (backend, frontend): ";
        for (record, end) in [
            (Record::Kept, "metrics/demo.toml kept, goals/demo/ deleted"),
            (
                Record::KeptFor(vec!["frontend".to_owned()]),
                "metrics/demo.toml kept (metrics.keep is not false in frontend), goals/demo/ deleted",
            ),
            (Record::Deleted, "goals/demo/ and metrics/demo.toml deleted"),
        ] {
            assert_eq!(end_text(&goal, &repos, &record), format!("{first}{end}"));
        }
        for (done, names) in [(vec![], "none"), (vec!["backend"], "backend")] {
            assert_eq!(
                stopped_text(&goal, repos.first(), "it broke", &done),
                format!(
                    "repository backend (/p/backend): it broke; done: {names}; run shipit complete demo --confirm again, and it goes on from here"
                )
            );
        }
    }
}
