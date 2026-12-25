use std::collections::BTreeSet;
use std::path::PathBuf;

use serde_json::Value;

use crate::pure::complete::Rewrite;
use crate::pure::goal::GoalName;
use crate::pure::logbook::Logged;
use crate::pure::receipt::Oid;
use crate::pure::review::ReceiptKind;
use crate::pure::worktrees::{Listed, Removable};

// Receipts keyed by the work, which name no goal.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the completion calls it in a later commit of this slice"
    )
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WorkKind {
    Check,
    Coverage,
    RedRun,
}

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the completion calls it in a later commit of this slice"
    )
)]
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Held {
    pub(crate) commits: BTreeSet<Oid>,
    pub(crate) trees: BTreeSet<Oid>,
}

// The output of `git log --format='%H %T'`; None when a line is not two hashes, and then nothing
// is removed.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the completion calls it in a later commit of this slice"
    )
)]
pub(crate) fn parse_held(_text: &str) -> Option<Held> {
    None
}

// Check and coverage receipts are keyed by a tree, red runs by a commit.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the completion calls it in a later commit of this slice"
    )
)]
pub(crate) fn unheld(_kind: WorkKind, _keys: &[Oid], _held: &Held) -> Vec<Oid> {
    Vec::new()
}

// What stays after the completion, and the remote slice branches of the other open goals.
#[expect(dead_code, reason = "the stub reads no field until its code comes")]
pub(crate) struct Stays<'a> {
    pub(crate) local: &'a [String],
    pub(crate) worktrees: &'a [Listed],
    pub(crate) removed_branches: &'a [String],
    pub(crate) removed_worktrees: &'a [PathBuf],
    pub(crate) remote_slices: &'a [String],
    pub(crate) others: &'a [GoalName],
}

// The revisions whose commits hold work receipts. A remote slice branch holds only for another open
// goal: a slice in review whose local branch was deleted by hand.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the completion calls it in a later commit of this slice"
    )
)]
pub(crate) fn holders(_stays: &Stays<'_>) -> Vec<String> {
    Vec::new()
}

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the completion calls it in a later commit of this slice"
    )
)]
pub(crate) fn named_receipts(_entries: &[Logged]) -> BTreeSet<(String, String)> {
    BTreeSet::new()
}

#[expect(dead_code, reason = "the stub reads no field until its code comes")]
pub(crate) struct Found {
    pub(crate) kind: ReceiptKind,
    pub(crate) key: Oid,
    pub(crate) doc: Option<Value>,
}

// A goal name is used once on the machine, so a subject that names it names no other goal; the
// logbook finds old receipts with no subject. Another goal's logbook always wins.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the completion calls it in a later commit of this slice"
    )
)]
pub(crate) fn goal_receipts(
    _goal: &GoalName,
    _found: &[Found],
    _own: &BTreeSet<(String, String)>,
    _others: &BTreeSet<(String, String)>,
) -> Vec<(ReceiptKind, Oid)> {
    Vec::new()
}

// What the completion removes, as the edge found it; the dry run prints it and --confirm does it.
#[expect(dead_code, reason = "the stub reads no field until its code comes")]
pub(crate) struct Cleanup {
    pub(crate) worktrees: Vec<(Removable, bool, u64)>,
    pub(crate) branches: Vec<String>,
    pub(crate) held_branches: Vec<String>,
    pub(crate) drafts: Vec<String>,
    pub(crate) marks: Option<PathBuf>,
    pub(crate) receipts: Result<Vec<PathBuf>, String>,
    pub(crate) work: Result<WorkCount, String>,
    pub(crate) records: Vec<(PathBuf, Rewrite)>,
}

#[expect(dead_code, reason = "the stub reads no field until its code comes")]
pub(crate) struct WorkCount {
    pub(crate) check: usize,
    pub(crate) coverage: usize,
    pub(crate) red_runs: usize,
    pub(crate) dir: PathBuf,
}

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the completion calls it in a later commit of this slice"
    )
)]
pub(crate) fn dry_run_lines(_goal: &GoalName, _cleanup: &Cleanup) -> Vec<String> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::json;

    use super::*;
    use crate::pure::logbook::{Decision, Entry, FixedNote, SameNote};
    use crate::pure::roadmap::SliceName;
    use crate::pure::testing::oid;
    use crate::pure::worktrees::{Why, removable_line};

    fn goal(name: &str) -> GoalName {
        GoalName::parse(name).expect("a goal name")
    }

    fn pool() -> impl Strategy<Value = Oid> {
        (0..6_u8).prop_map(|n| oid(char::from(b'a' + n)))
    }

    fn kind_of(n: usize) -> ReceiptKind {
        match n % 4 {
            0 => ReceiptKind::PlanReview,
            1 => ReceiptKind::InformedReview,
            2 => ReceiptKind::SecondOpinion,
            _ => ReceiptKind::TestDrive,
        }
    }

    fn pick<'a>(names: &[&'a str], picks: &[bool]) -> Vec<&'a str> {
        names
            .iter()
            .zip(picks)
            .filter_map(|(name, picked)| picked.then_some(*name))
            .collect()
    }

    fn owned(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_work_receipt_goes_iff_no_holder_has_its_tree_or_commit(
            keys in proptest::collection::vec(pool(), 0..8),
            commits in proptest::collection::btree_set(pool(), 0..4),
            trees in proptest::collection::btree_set(pool(), 0..4),
            which in 0..3_u8,
        ) {
            let kind = match which {
                0 => WorkKind::Check,
                1 => WorkKind::Coverage,
                _ => WorkKind::RedRun,
            };
            let by = if kind == WorkKind::RedRun { commits.clone() } else { trees.clone() };
            let mut want: Vec<Oid> = Vec::new();
            for key in &keys {
                if !by.contains(key) && !want.contains(key) {
                    want.push(key.clone());
                }
            }
            let held = Held { commits, trees };
            prop_assert_eq!(unheld(kind, &keys, &held), want);
        }

        #[test]
        fn what_stays_and_the_slices_of_other_open_goals_hold_work_receipts(
            local in proptest::collection::vec(any::<bool>(), 5),
            removed in proptest::collection::vec(any::<bool>(), 5),
            worktrees in proptest::collection::vec((0..4_u8, proptest::option::of(pool())), 0..4),
            removed_worktrees in proptest::collection::vec(any::<bool>(), 4),
            remote in proptest::collection::vec(any::<bool>(), 5),
            others in proptest::collection::vec(any::<bool>(), 3),
        ) {
            let branches = ["main", "plain/x", "slice/demo/a", "slice/w2/b", "slice/w3/c"];
            let slices = ["slice/w2/b", "slice/demo/a", "slice/w3/c", "slice/w2", "slice/w4/d"];
            let paths: Vec<PathBuf> = (0..4).map(|n| PathBuf::from(format!("/r/w{n}"))).collect();
            let local = owned(&pick(&branches, &local));
            let removed = owned(&pick(&branches, &removed));
            let remote = owned(&pick(&slices, &remote));
            let others: Vec<GoalName> = pick(&["w2", "w3", "demo"], &others).into_iter().map(goal).collect();
            let listed: Vec<Listed> = worktrees
                .iter()
                .map(|(at, head)| Listed {
                    path: PathBuf::from(format!("/r/w{at}")),
                    branch: None,
                    prunable: false,
                    locked: false,
                    head: head.clone(),
                })
                .collect();
            let gone: Vec<PathBuf> = paths
                .iter()
                .zip(&removed_worktrees)
                .filter(|(_, picked)| **picked)
                .map(|(path, _)| path.clone())
                .collect();
            let mut want: Vec<String> = Vec::new();
            for branch in &local {
                if !removed.contains(branch) {
                    want.push(format!("refs/heads/{branch}"));
                }
            }
            for entry in &listed {
                if let (false, Some(head)) = (gone.contains(&entry.path), &entry.head) {
                    want.push(head.to_string());
                }
            }
            for branch in &remote {
                if others.iter().any(|other| branch.starts_with(&format!("slice/{other}/"))) {
                    want.push(format!("refs/remotes/origin/{branch}"));
                }
            }
            let stays = Stays {
                local: &local,
                worktrees: &listed,
                removed_branches: &removed,
                removed_worktrees: &gone,
                remote_slices: &remote,
                others: &others,
            };
            prop_assert_eq!(holders(&stays), want);
        }

        #[test]
        fn a_receipt_is_the_goals_when_its_subject_or_logbook_names_it_and_no_other_goal_does(
            found in proptest::collection::vec((0..4_usize, pool(), 0..7_u8), 0..8),
            own in proptest::collection::btree_set((0..4_usize, pool()), 0..4),
            others in proptest::collection::btree_set((0..4_usize, pool()), 0..4),
        ) {
            let pairs = |set: &BTreeSet<(usize, Oid)>| -> BTreeSet<(String, String)> {
                set.iter().map(|(kind, key)| (kind_of(*kind).name().to_owned(), key.to_string())).collect()
            };
            let (own, others) = (pairs(&own), pairs(&others));
            let found: Vec<(Found, bool)> = found
                .iter()
                .map(|(kind, key, subject)| {
                    let doc = match subject {
                        0 => Some(json!({"subject": {"branch": "slice/demo/a"}})),
                        1 => Some(json!({"subject": {"branch": "slice/demo2/a"}})),
                        2 => Some(json!({"subject": {"file": "goals/demo/roadmap.v1.md"}})),
                        3 => Some(json!({"subject": {"file": "goals/demo"}})),
                        4 => Some(json!({"kind": "x"})),
                        5 => Some(json!({"subject": "slice/demo/a"})),
                        _ => None,
                    };
                    (Found { kind: kind_of(*kind), key: key.clone(), doc }, matches!(subject, 0 | 2))
                })
                .collect();
            let mut want: Vec<(ReceiptKind, Oid)> = Vec::new();
            for (one, names) in &found {
                let pair = (one.kind.name().to_owned(), one.key.to_string());
                let item = (one.kind, one.key.clone());
                if (*names || own.contains(&pair)) && !others.contains(&pair) && !want.contains(&item) {
                    want.push(item);
                }
            }
            let found: Vec<Found> = found.into_iter().map(|(one, _)| one).collect();
            prop_assert_eq!(goal_receipts(&goal("demo"), &found, &own, &others), want);
        }

        #[test]
        fn the_logbook_names_each_kind_and_key_of_its_entries(
            drawn in proptest::collection::vec((0..13_u8, 0..4_usize, pool(), 0..4_usize, pool()), 0..10),
        ) {
            let mut want: BTreeSet<(String, String)> = BTreeSet::new();
            let entries: Vec<Logged> = drawn
                .iter()
                .map(|(variant, kind, key, as_kind, as_key)| {
                    let (kind, key) = (kind_of(*kind).name().to_owned(), key.to_string());
                    let (as_kind, as_key) = (kind_of(*as_kind).name().to_owned(), as_key.to_string());
                    let by = "opus:high".to_owned();
                    let finding = "F1".to_owned();
                    let text = "a text".to_owned();
                    let entry = match variant {
                        0 => Entry::Receipt { kind: kind.clone(), key: key.clone(), tree: None, commit: None,
                            result: "approve".to_owned(), findings: 0, author: by.clone(), by, rank: "x".to_owned() },
                        1 => Entry::KnownIssue { kind: kind.clone(), key: key.clone(), finding, reason: text, by },
                        2 => Entry::Answer { kind: kind.clone(), key: key.clone(), finding, text, by },
                        3 => Entry::Decision(Decision::Agree { kind: kind.clone(), finding, key: key.clone(), by }),
                        4 => Entry::Decision(Decision::Dispute { kind: kind.clone(), finding, key: key.clone(), by, reason: text }),
                        5 => Entry::Decision(Decision::NoWait { kind: kind.clone(), finding, key: key.clone(), by, reason: text }),
                        6 => Entry::Decision(Decision::Fixed(FixedNote { kind: kind.clone(), finding, key: key.clone(), by, text })),
                        7 => Entry::Decision(Decision::Same(SameNote { kind: kind.clone(), finding: finding.clone(),
                            key: key.clone(), as_kind: as_kind.clone(), as_finding: finding, as_key: as_key.clone(), by })),
                        8 => Entry::Note { text },
                        9 => Entry::ShippedMerge { commit: key.clone(), matched: true, note: None },
                        10 => Entry::ShippedProof { note: text },
                        11 => Entry::Started { branch: "slice/demo/a".to_owned() },
                        _ => Entry::Raise { reason: text },
                    };
                    if *variant <= 7 {
                        want.insert((kind, key));
                    }
                    if *variant == 7 {
                        want.insert((as_kind, as_key));
                    }
                    Logged { slice: SliceName::parse("alpha").expect("a slice name"), entry }
                })
                .collect();
            prop_assert_eq!(named_receipts(&entries), want);
        }

        #[test]
        fn the_log_of_the_holders_reads_back_or_holds_nothing(
            pairs in proptest::collection::vec(("[0-9a-f]{40}", "[0-9a-f]{40}"), 0..5),
            bad in proptest::option::of((0..4_u8, 0..6_usize)),
        ) {
            let mut lines: Vec<String> = pairs.iter().map(|(commit, tree)| format!("{commit} {tree}")).collect();
            if let Some((how, at)) = bad {
                let hash = "a".repeat(40);
                let line = match how {
                    0 => String::new(),
                    1 => hash,
                    2 => format!("{hash} main"),
                    _ => format!("{hash} {hash} {hash}"),
                };
                lines.insert(at.min(lines.len()), line);
            }
            let text: String = lines.iter().map(|line| format!("{line}\n")).collect::<Vec<_>>().concat();
            let want = bad.is_none().then(|| Held {
                commits: pairs.iter().map(|(commit, _)| Oid::parse(commit).expect("a hash")).collect(),
                trees: pairs.iter().map(|(_, tree)| Oid::parse(tree).expect("a hash")).collect(),
            });
            prop_assert_eq!(parse_held(&text), want);
        }

        #[test]
        fn the_dry_run_has_one_line_per_removal_in_the_order_of_remove(
            worktrees in proptest::collection::vec(("[a-z]{1,4}", any::<bool>(), 0..5000_u64), 0..3),
            branches in proptest::collection::vec("[a-z]{1,4}", 0..3),
            held in proptest::collection::vec("[a-z]{1,4}", 0..3),
            drafts in proptest::collection::vec("[a-z]{1,4}", 0..3),
            marks in any::<bool>(),
            receipts in proptest::option::of(proptest::collection::vec("[a-z]{1,4}", 0..4)),
            work in proptest::option::of((0..3_usize, 0..3_usize, 0..3_usize)),
            records in proptest::collection::vec(("[a-z]{1,4}", any::<bool>(), 0..3_usize), 0..3),
        ) {
            let demo = goal("demo");
            let removables: Vec<(Removable, bool, u64)> = worktrees
                .iter()
                .map(|(name, clean, size)| {
                    let removable = Removable {
                        path: PathBuf::from(format!("/r/.shipit/wt/demo/{name}")),
                        why: Why::SliceShipped(demo.clone(), SliceName::parse(name).expect("a slice name")),
                        locked: false,
                    };
                    (removable, *clean, *size)
                })
                .collect();
            let cleanup = Cleanup {
                worktrees: removables.clone(),
                branches: branches.iter().map(|name| format!("slice/demo/{name}")).collect(),
                held_branches: held.iter().map(|name| format!("slice/demo/{name}")).collect(),
                drafts: drafts.iter().map(|name| format!(".shipit/td/{name}")).collect(),
                marks: marks.then(|| PathBuf::from("/c/shipit/started/demo")),
                receipts: receipts
                    .clone()
                    .map(|names| names.iter().map(|name| PathBuf::from(format!("/c/{name}.json"))).collect())
                    .ok_or_else(|| "the logbook of goal w2 cannot be read".to_owned()),
                work: work
                    .map(|(check, coverage, red_runs)| WorkCount { check, coverage, red_runs, dir: PathBuf::from("/c/shipit") })
                    .ok_or_else(|| "git log failed".to_owned()),
                records: records
                    .iter()
                    .map(|(name, left, removed)| {
                        let kept = if *left { "a line\n".to_owned() } else { String::new() };
                        (PathBuf::from(format!("/u/{name}.jsonl")), Rewrite { kept, removed: *removed })
                    })
                    .collect(),
            };
            let plural = |count: usize, noun: &str| if count == 1 { format!("1 {noun}") } else { format!("{count} {noun}s") };
            let mut want: Vec<String> = Vec::new();
            for (removable, clean, size) in &removables {
                want.push(if *clean {
                    format!("- worktree {}", removable.path.display())
                } else {
                    format!("- kept, it has changes: {}", removable_line(removable, None, *size))
                });
            }
            want.extend(branches.iter().map(|name| format!("- branch slice/demo/{name}")));
            want.extend(held.iter().map(|name| format!("- kept branch slice/demo/{name}: a worktree has it checked out")));
            want.extend(drafts.iter().map(|name| format!("- drafts .shipit/td/{name}")));
            if marks {
                want.push("- start marks /c/shipit/started/demo".to_owned());
            }
            match &receipts {
                Some(names) => {
                    let mut sorted = names.clone();
                    sorted.sort();
                    want.extend(sorted.iter().map(|name| format!("- receipt /c/{name}.json")));
                }
                None => want.push("- kept the receipts of goal demo: the logbook of goal w2 cannot be read".to_owned()),
            }
            match work {
                Some((0, 0, 0)) => {}
                Some((check, coverage, red_runs)) => want.push(format!(
                    "- {}, {} and {} that no local branch or worktree holds, in /c/shipit",
                    plural(check, "check receipt"),
                    plural(coverage, "coverage receipt"),
                    plural(red_runs, "red run")
                )),
                None => want.push("- kept the check and coverage receipts and red runs: git log failed".to_owned()),
            }
            for (name, left, removed) in &records {
                match (removed, left) {
                    (0, _) => {}
                    (_, false) => want.push(format!("- /u/{name}.jsonl: no line of another goal is in it")),
                    (_, true) => want.push(format!("- {} of goal demo from /u/{name}.jsonl", plural(*removed, "line"))),
                }
            }
            if want.is_empty() {
                want.push("- nothing else".to_owned());
            }
            prop_assert_eq!(dry_run_lines(&demo, &cleanup), want);
        }
    }
}
