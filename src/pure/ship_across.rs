use serde::Deserialize;

use crate::pure::goal::GoalName;
use crate::pure::goal_pick::{element_name, element_named};
use crate::pure::goal_repo::{GoalRepos, slice_repo};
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

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use proptest::prelude::*;

    use super::*;
    use crate::pure::goal_repo::{GoalRepo, RepoName};
    use crate::pure::roadmap::{Proof, Slice};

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
    }
}
