use crate::pure::goal::GoalName;
use crate::pure::goal_pick::element_named;
use crate::pure::goal_repo::{GoalRepos, slice_repo};
use crate::pure::logbook::{Entry, Logged, is_shipped_by};
use crate::pure::roadmap::{Element, Roadmap, SliceName};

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

    fn element(at: usize, drawn: &Drawn) -> Element {
        let name = slice(NAMES[at]);
        match drawn.kind {
            Kind::Proof => Element::Proof(Proof {
                name,
                after: Vec::new(),
                meets: Vec::new(),
                how: "seen".to_owned(),
            }),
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
    }
}
