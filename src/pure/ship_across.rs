use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use toml::{Table, Value};

use crate::pure::complete::{metrics_toml, recorded_issues};
use crate::pure::goal::GoalName;
use crate::pure::goal_pick::{element_name, element_named};
use crate::pure::goal_repo::{GoalRepo, GoalRepos, slice_repo, toml_string};
use crate::pure::logbook::{Entry, Logged, is_shipped_by};
use crate::pure::roadmap::{Element, Roadmap, SliceName, splits};
use crate::pure::state::waiting_on;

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

// The words of `fold` in the record that are no address.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the dry run over several repositories is the first caller"
    )
)]
const PRIVATE: &str = "private";
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the dry run over several repositories is the first caller"
    )
)]
const NOTHING: &str = "none";

// What the coverage maps of a repository became.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the dry run over several repositories is the first caller"
    )
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Fold {
    Opened(String),
    Private,
    Nothing,
}

// What a completion over several repositories did in one of them. No `fold` until its part is done.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the dry run over several repositories is the first caller"
    )
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Made {
    pub(crate) name: String,
    pub(crate) path: PathBuf,
    pub(crate) issues: Vec<String>,
    pub(crate) fold: Option<Fold>,
}

// The name of the repository of each name of the roadmap and the logbook. A proof step, and a slice
// the roadmap no longer has, are in the first.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the dry run over several repositories is the first caller"
    )
)]
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Homes(BTreeMap<SliceName, String>);

impl Homes {
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "the dry run over several repositories is the first caller"
        )
    )]
    fn is_in(&self, slice: &SliceName, repo: &str) -> bool {
        self.0.get(slice).is_some_and(|home| home == repo)
    }
}

// A slice of a repository the goal does not have is an error, so that nothing of it is ever put in a
// wrong one.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the dry run over several repositories is the first caller"
    )
)]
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

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the dry run over several repositories is the first caller"
    )
)]
pub(crate) fn entries_of(homes: &Homes, repo: &str, entries: &[Logged]) -> Vec<Logged> {
    entries
        .iter()
        .filter(|logged| homes.is_in(&logged.slice, repo))
        .cloned()
        .collect()
}

// The first keys are those of a record of one repository, which keep the goal's name taken.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "a confirmed run over several repositories is the first caller"
    )
)]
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

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the dry run over several repositories is the first caller"
    )
)]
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
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the dry run over several repositories is the first caller"
    )
)]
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

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::pure::complete::{
        Findings, issue_drafts, metrics_toml, recorded_issues, recorded_repo,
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
    }
}
