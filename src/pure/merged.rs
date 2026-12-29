use std::path::PathBuf;

use crate::pure::failure::Failure;
use crate::pure::logbook::{Entry, Logged};
use crate::pure::receipt::Oid;

// A commit of the base's own line since the slice left it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Candidate {
    pub(crate) commit: Oid,
    // The slice's head is in the commit's history: a fast-forward or a merge commit.
    pub(crate) holds_slice: bool,
    // The id of the commit's change against its first parent.
    pub(crate) patch: Option<Oid>,
}

// History decides first, as it needs no guess. A squash leaves no history, so it shows as the
// first commit whose change has the id of the slice's whole change.
pub(crate) fn merged_by(whole: Option<&Oid>, line: &[Candidate]) -> Option<Oid> {
    line.iter()
        .find(|candidate| candidate.holds_slice)
        .or_else(|| {
            let whole = whole?;
            line.iter()
                .find(|candidate| candidate.patch.as_ref() == Some(whole))
        })
        .map(|candidate| candidate.commit.clone())
}

// A branch that was never reviewed cannot ship, and a fresh branch sits on the base's tip, so a
// merge is looked for only once a review is on record.
pub(crate) fn was_reviewed(entries: &[Logged]) -> bool {
    entries.iter().any(|logged| match &logged.entry {
        Entry::Receipt { kind, .. } => kind == "informed-review" || kind == "second-opinion",
        Entry::Note { .. }
        | Entry::KnownIssue { .. }
        | Entry::Answer { .. }
        | Entry::ShippedMerge { .. }
        | Entry::ShippedProof { .. }
        | Entry::Started { .. }
        | Entry::Raise { .. }
        | Entry::Decision(_) => false,
    })
}

// The first look is at once, then one after each pause.
pub(crate) fn rounds(timeout: u64, every: u64) -> u64 {
    (timeout / every.max(1)).saturating_add(1)
}

pub(crate) fn seconds(flag: &str, text: &str, usage: &str) -> Result<u64, Failure> {
    text.parse::<u64>()
        .ok()
        .filter(|secs| *secs >= 1)
        .ok_or_else(|| {
            Failure::usage(format!(
                "{flag} must be a whole number of seconds, 1 or more; {usage}"
            ))
        })
}

// The looks in a row whose fetch failed with one message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Failing {
    message: String,
    looks: u64,
}

fn counted(failing: &Failing, after: &str) -> Option<String> {
    (failing.looks > 1)
        .then(|| format!("{}: {} looks failed{after}", failing.message, failing.looks))
}

// What a look's fetch leaves to say: a failure is told once, and counted when it ends.
pub(crate) fn after_fetch(
    failing: Option<Failing>,
    failure: Option<&str>,
) -> (Option<Failing>, Vec<String>) {
    match (failing, failure) {
        (Some(before), Some(message)) if before.message == message => {
            let looks = before.looks.saturating_add(1);
            (Some(Failing { looks, ..before }), Vec::new())
        }
        (before, Some(message)) => {
            let mut lines: Vec<String> = before
                .and_then(|before| counted(&before, ""))
                .into_iter()
                .collect();
            lines.push(message.to_owned());
            let message = message.to_owned();
            (Some(Failing { message, looks: 1 }), lines)
        }
        (before, None) => {
            let line = before.and_then(|before| counted(&before, ", then the fetch worked"));
            (None, line.into_iter().collect())
        }
    }
}

// Said when the looks end while the fetch still fails.
pub(crate) fn still_failing(failing: Option<Failing>) -> Option<String> {
    counted(&failing?, "")
}

// The local base moves only in the main working copy, when it is clean and on the base: any
// other state is somebody's work.
pub(crate) fn fast_forward(base: &str, on: Option<&str>, clean: bool) -> Result<(), String> {
    match on {
        Some(branch) if branch == base => {
            if clean {
                Ok(())
            } else {
                Err("the main working copy has uncommitted changes".to_owned())
            }
        }
        Some(branch) => Err(format!(
            "the main working copy is on {branch}, not on {base}"
        )),
        None => Err(format!(
            "the main working copy is on no branch, not on {base}"
        )),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Removal {
    Absent,
    Remove,
    Keep(&'static str),
}

// A worktree is removed only when nobody works in it: it is not the folder the command runs in
// and holds no change, nor another worktree, which git would delete with it.
pub(crate) const fn worktree_removal(
    present: bool,
    here: bool,
    clean: bool,
    held: &[PathBuf],
) -> Removal {
    if !present {
        Removal::Absent
    } else if here {
        Removal::Keep("it is the folder this command runs in")
    } else if !clean {
        Removal::Keep("it has uncommitted changes")
    } else if !held.is_empty() {
        Removal::Keep("it holds another worktree")
    } else {
        Removal::Remove
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::pure::roadmap::SliceName;
    use crate::pure::testing::oid;

    fn config() -> ProptestConfig {
        ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        }
    }

    const LETTERS: [char; 6] = ['a', 'b', 'c', 'd', 'e', 'f'];

    fn id() -> impl Strategy<Value = Oid> {
        (0..LETTERS.len()).prop_map(|at| oid(LETTERS.get(at).copied().unwrap_or('a')))
    }

    // Commits are told apart by their place, which the id of the commit carries by its letter.
    fn line() -> impl Strategy<Value = Vec<Candidate>> {
        proptest::collection::vec((any::<bool>(), proptest::option::of(id())), 0..6).prop_map(
            |found| {
                found
                    .into_iter()
                    .enumerate()
                    .map(|(at, (holds_slice, patch))| Candidate {
                        commit: oid(LETTERS.get(at).copied().unwrap_or('f')),
                        holds_slice,
                        patch,
                    })
                    .collect()
            },
        )
    }

    proptest! {
        #![proptest_config(config())]

        #[test]
        fn a_fetch_failure_is_said_once_and_counted_only_when_it_went_on(
            looks in proptest::collection::vec(
                proptest::option::of(prop_oneof![Just("one"), Just("two")]),
                0..12,
            ),
        ) {
            let mut said = Vec::new();
            let mut failing = None;
            for look in &looks {
                let (next, lines) = after_fetch(failing, *look);
                failing = next;
                said.extend(lines);
            }
            said.extend(still_failing(failing));
            let mut expected = Vec::new();
            let runs: Vec<&[Option<&str>]> = looks.chunk_by(|a, b| a == b).collect();
            for (at, run) in runs.iter().enumerate() {
                let Some(Some(message)) = run.first() else {
                    continue;
                };
                expected.push((*message).to_owned());
                if run.len() > 1 {
                    let worked = runs.get(at + 1).is_some_and(|next| next.first() == Some(&None));
                    let after = if worked { ", then the fetch worked" } else { "" };
                    expected.push(format!("{message}: {} looks failed{after}", run.len()));
                }
            }
            prop_assert_eq!(said, expected);
        }
    }

    proptest! {
        #![proptest_config(config())]

        #[test]
        fn history_decides_first_and_the_first_commit_holding_the_slice_is_the_merge(
            whole in proptest::option::of(id()),
            line in line(),
        ) {
            let first = line.iter().find(|candidate| candidate.holds_slice);
            if let Some(first) = first {
                prop_assert_eq!(merged_by(whole.as_ref(), &line), Some(first.commit.clone()));
            }
        }

        #[test]
        fn without_history_the_first_commit_with_the_slices_patch_id_is_the_squash(
            whole in id(),
            line in line(),
        ) {
            let line: Vec<Candidate> = line
                .into_iter()
                .map(|candidate| Candidate { holds_slice: false, ..candidate })
                .collect();
            let first = line.iter().find(|candidate| candidate.patch.as_ref() == Some(&whole));
            prop_assert_eq!(
                merged_by(Some(&whole), &line),
                first.map(|candidate| candidate.commit.clone())
            );
        }

        #[test]
        fn a_slice_with_no_change_and_no_history_in_the_base_is_never_merged(line in line()) {
            let line: Vec<Candidate> = line
                .into_iter()
                .map(|candidate| Candidate { holds_slice: false, ..candidate })
                .collect();
            prop_assert_eq!(merged_by(None, &line), None);
        }

        #[test]
        fn a_look_is_made_at_once_and_after_each_pause(timeout in 0_u64..10_000, every in 1_u64..500) {
            let rounds = rounds(timeout, every);
            prop_assert!(rounds >= 1);
            prop_assert!((rounds - 1) * every <= timeout);
            prop_assert!(rounds * every > timeout);
        }

        #[test]
        fn seconds_are_whole_numbers_of_one_or_more(secs in 1_u64..1_000_000) {
            prop_assert_eq!(seconds("--every", &secs.to_string(), "usage"), Ok(secs));
        }

        #[test]
        fn anything_else_is_a_usage_error_naming_the_flag(text in "(0|-[0-9]+|[a-z.]{1,4}| )") {
            let failure = seconds("--timeout", &text, "usage: x").expect_err("refused");
            prop_assert!(failure.message.starts_with("--timeout must be"));
            prop_assert!(failure.message.ends_with("usage: x"));
        }

        #[test]
        fn the_local_base_moves_only_when_it_is_checked_out_clean(
            on in proptest::option::of("(main|side)"),
            clean in any::<bool>(),
        ) {
            let moved = fast_forward("main", on.as_deref(), clean);
            prop_assert_eq!(moved.is_ok(), on.as_deref() == Some("main") && clean);
        }

        #[test]
        fn a_worktree_goes_only_when_present_elsewhere_clean_and_holding_no_other_worktree(
            present in any::<bool>(),
            here in any::<bool>(),
            clean in any::<bool>(),
            holds in any::<bool>(),
        ) {
            let wanted = if !present {
                Removal::Absent
            } else if here {
                Removal::Keep("it is the folder this command runs in")
            } else if !clean {
                Removal::Keep("it has uncommitted changes")
            } else if holds {
                Removal::Keep("it holds another worktree")
            } else {
                Removal::Remove
            };
            let held = if holds { vec![PathBuf::from("/r/a/.claude/worktrees/b")] } else { Vec::new() };
            prop_assert_eq!(worktree_removal(present, here, clean, &held), wanted);
        }
    }

    fn entry(kind: &str) -> Logged {
        Logged {
            slice: SliceName::parse("alpha").expect("a slice name"),
            entry: Entry::Receipt {
                kind: kind.to_owned(),
                key: "k".to_owned(),
                tree: None,
                commit: None,
                result: "approve".to_owned(),
                findings: 0,
                author: "a".to_owned(),
                by: "b".to_owned(),
                rank: "above".to_owned(),
            },
        }
    }

    proptest! {
        #![proptest_config(config())]

        #[test]
        fn only_a_work_review_counts_as_reviewed(kinds in proptest::collection::vec(
            "(plan-review|informed-review|second-opinion|test-drive)", 0..5,
        )) {
            let entries: Vec<Logged> = kinds.iter().map(|kind| entry(kind)).collect();
            let wanted = kinds.iter().any(|kind| kind == "informed-review" || kind == "second-opinion");
            prop_assert_eq!(was_reviewed(&entries), wanted);
        }
    }
}
