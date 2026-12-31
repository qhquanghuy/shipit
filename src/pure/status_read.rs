use std::path::Path;

use serde_json::Value;

use crate::pure::base::BaseRef;
use crate::pure::logbook::merge_of;
use crate::pure::merged::was_reviewed;
use crate::pure::review::{Stored, check_base};
use crate::pure::roadmap::SliceName;
use crate::pure::stands_on::Followed;
use crate::pure::state::{Counts, Facts, Kind, Splits, State, View, is_shipped, waiting_on};

pub(crate) fn short(text: &str) -> String {
    text.get(..12).unwrap_or(text).to_owned()
}

// The base branch a check receipt names, with a remote part dropped: origin/main is main.
pub(crate) fn checked_branch(doc: &Value) -> Option<String> {
    let full = doc.get("base_ref")?.as_str()?;
    if let Some(name) = full.strip_prefix("refs/heads/") {
        return Some(name.to_owned());
    }
    let (_remote, name) = full.strip_prefix("refs/remotes/")?.split_once('/')?;
    Some(name.to_owned())
}

fn policy_branch(base_ref: &BaseRef) -> String {
    match base_ref {
        BaseRef::Local(name) | BaseRef::Origin(name) => name.to_string(),
    }
}

// What a check receipt's base says against the policy's: the base given by hand, and the other
// base it was compared with, as (name, the policy's).
pub(crate) fn base_notes(
    doc: Option<&Value>,
    base_ref: &BaseRef,
) -> (Option<String>, Option<(String, String)>) {
    let base = doc.and_then(check_base);
    let given = doc.and_then(|doc| doc.get("base_given")) == Some(&Value::Bool(true));
    let policy = policy_branch(base_ref);
    let branch = doc.and_then(checked_branch);
    let other_base = match (&branch, &base) {
        (Some(branch), Some(base)) if *branch != policy => {
            Some((base.name.clone(), base_ref.to_string()))
        }
        (Some(_) | None, _) => None,
    };
    // A base given by hand that names the policy's branch (origin/main for main) changes nothing.
    let given_base = base
        .filter(|_| given && branch.as_ref() != Some(&policy))
        .map(|base| base.name);
    (given_base, other_base)
}

// The start's skeleton is the branch's one commit and is not work yet; the check is made only
// for that one commit.
pub(crate) fn commits_made(beyond: u64, only_the_skeleton: impl FnOnce() -> bool) -> u64 {
    if beyond == 1 && only_the_skeleton() {
        0
    } else {
        beyond
    }
}

pub(crate) fn counts_of(findings: &[Stored]) -> Counts {
    let mut counts = Counts::default();
    for finding in findings {
        counts.add(finding.class);
    }
    counts
}

// The key the current version of a slice has for a kind of receipt.
pub(crate) fn current_key(fact: &Facts, kind: &str) -> Option<String> {
    match kind {
        "plan-review" => fact.plan.as_ref().map(|plan| plan.key.clone()),
        "informed-review" | "second-opinion" => {
            let work = fact.work.as_ref()?;
            work.patch_id.clone()
        }
        "test-drive" => fact.work.as_ref().map(|work| work.tree.clone()),
        _ => None,
    }
}

// Only an open slice with work to ship, not split, and with a review on record, can have been
// merged.
pub(crate) fn merge_is_looked_for(fact: &Facts) -> bool {
    matches!(fact.kind, Kind::Slice { .. })
        && fact.parts.is_empty()
        && !is_shipped(&fact.entries)
        && was_reviewed(&fact.entries)
}

// What a slice still to be made follows, when one open slice alone holds it back: only then may it be
// made on that one.
pub(crate) fn held_by_one<'a>(
    fact: &'a Facts,
    (carried, splits): (&[SliceName], &'a Splits),
) -> Option<Vec<&'a SliceName>> {
    let to_make = matches!(fact.kind, Kind::Slice { .. })
        && fact.work.is_none()
        && fact.parts.is_empty()
        && !is_shipped(&fact.entries);
    let open = waiting_on(&fact.name, &fact.after, (carried, splits));
    (to_make && open.len() == 1).then(|| waiting_on(&fact.name, &fact.after, (&[], splits)))
}

pub(crate) fn followed(fact: &Facts, seen: Option<&View>, top: &Path) -> Followed {
    let here = fact.place.top == top;
    if is_shipped(&fact.entries) {
        if matches!(fact.kind, Kind::Proof) || !here {
            return Followed::Elsewhere;
        }
        return merge_of(&fact.entries, &fact.name).map_or(Followed::Open, Followed::Merged);
    }
    let ready = seen.is_some_and(|view| view.state == State::ReadyToShip && view.merged.is_none());
    fact.work
        .as_ref()
        .filter(|_| here && ready)
        .map_or(Followed::Open, |work| Followed::Ready(work.commit.clone()))
}

pub(crate) fn shipped_names(facts: &[Facts]) -> Vec<SliceName> {
    facts
        .iter()
        .filter(|fact| is_shipped(&fact.entries))
        .map(|fact| fact.name.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::json;

    use super::*;
    use crate::pure::finding::Class;
    use crate::pure::goal::GoalName;
    use crate::pure::logbook::{Entry, Logged};
    use crate::pure::state::{Kind, Plan, Policy, SlicePlace, Work, carried, view};
    use crate::pure::testing::{name, oid, setup_with};

    fn config() -> ProptestConfig {
        ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        }
    }

    fn slice(text: &str) -> SliceName {
        SliceName::parse(text).expect("a slice name")
    }

    fn facts(
        text: &str,
        plan: Option<&str>,
        work: Option<(Option<&str>, &str)>,
        shipped: bool,
    ) -> Facts {
        Facts {
            goal: GoalName::parse("demo").expect("a goal name"),
            name: slice(text),
            place: SlicePlace::default(),
            kind: Kind::Slice { test_drive: false },
            after: Vec::new(),
            meets: Vec::new(),
            branch: format!("slice/demo/{text}"),
            plan_path: String::new(),
            plan: plan.map(|key| Plan {
                key: key.to_owned(),
                review: None,
            }),
            work: work.map(|(patch, tree)| Work {
                commit: oid('c'),
                commits: 1,
                checked: None,
                patch_id: patch.map(ToOwned::to_owned),
                tree: tree.to_owned(),
                informed: None,
                second: None,
                drive: None,
                tested: None,
                pushed: false,
                stale: None,
                stands_on: None,
            }),
            entries: if shipped {
                vec![Logged {
                    slice: slice(text),
                    entry: Entry::ShippedProof {
                        note: "shown".to_owned(),
                    },
                }]
            } else {
                Vec::new()
            },
            changes: Vec::new(),
            setup: Vec::new(),
            owns: Vec::new(),
            parts: Vec::new(),
            unnamed: Vec::new(),
        }
    }

    fn check_doc(base_ref: &str, given: bool) -> Value {
        json!({
            "base_ref": base_ref,
            "base_commit": "a".repeat(40),
            "base_given": given,
        })
    }

    proptest! {
        #![proptest_config(config())]

        #[test]
        fn a_short_key_is_twelve_characters_of_a_longer_one_and_a_short_one_whole(
            text in "[0-9a-f]{0,40}",
        ) {
            let shown = short(&text);
            prop_assert_eq!(shown.len(), text.len().min(12));
            prop_assert!(text.starts_with(&shown));
        }

        #[test]
        fn the_checked_branch_drops_the_ref_prefix_and_the_remote(
            branch in "[a-z]{1,5}(/[a-z]{1,5})?",
            remote in any::<bool>(),
        ) {
            let full = if remote {
                format!("refs/remotes/origin/{branch}")
            } else {
                format!("refs/heads/{branch}")
            };
            prop_assert_eq!(checked_branch(&json!({ "base_ref": full })), Some(branch));
            prop_assert_eq!(checked_branch(&json!({ "base_ref": "elsewhere/main" })), None);
        }

        #[test]
        fn a_base_other_than_the_policys_is_told_and_one_given_by_hand_only_when_it_is_other(
            checked in prop_oneof![Just("main"), Just("side")],
            remote in any::<bool>(),
            given in any::<bool>(),
            policy_origin in any::<bool>(),
        ) {
            let full = if remote {
                format!("refs/remotes/origin/{checked}")
            } else {
                format!("refs/heads/{checked}")
            };
            let doc = check_doc(&full, given);
            let policy = if policy_origin {
                BaseRef::Origin(name("main"))
            } else {
                BaseRef::Local(name("main"))
            };
            let (given_base, other_base) = base_notes(Some(&doc), &policy);
            let other = checked != "main";
            prop_assert_eq!(other_base.is_some(), other);
            prop_assert_eq!(given_base.is_some(), other && given);
            if let Some((seen, wanted)) = other_base {
                let shown = if remote { format!("origin/{checked}") } else { checked.to_owned() };
                prop_assert_eq!(seen, shown);
                prop_assert_eq!(wanted, policy.to_string());
            }
        }

        #[test]
        fn no_check_receipt_has_no_base_note(origin in any::<bool>()) {
            let policy = if origin { BaseRef::Origin(name("main")) } else { BaseRef::Local(name("main")) };
            prop_assert_eq!(base_notes(None, &policy), (None, None));
        }

        #[test]
        fn only_a_lone_skeleton_commit_is_no_work_and_the_check_is_made_only_for_it(
            beyond in 0_u64..5,
            skeleton in any::<bool>(),
        ) {
            let asked = std::cell::Cell::new(false);
            let made = commits_made(beyond, || {
                asked.set(true);
                skeleton
            });
            prop_assert_eq!(made, if beyond == 1 && skeleton { 0 } else { beyond });
            prop_assert_eq!(asked.get(), beyond == 1);
        }

        #[test]
        fn the_counts_hold_one_for_each_finding_of_its_class(
            classes in proptest::collection::vec(0_u8..3, 0..8),
        ) {
            let found: Vec<Stored> = classes
                .iter()
                .map(|class| Stored {
                    id: "F1".to_owned(),
                    is_question: false,
                    class: match class {
                        1 => Class::MustAnswer,
                        2 => Class::NiceToFix,
                        _ => Class::MustFix,
                    },
                    proof: None,
                    text: String::new(),
                })
                .collect();
            let counts = counts_of(&found);
            let of = |wanted: u8| -> u64 {
                classes.iter().filter(|class| **class == wanted).map(|_| 1).sum()
            };
            prop_assert_eq!(
                (counts.must_fix, counts.must_answer, counts.nice_to_fix),
                (of(0), of(1), of(2))
            );
        }

        #[test]
        fn a_kind_of_receipt_is_keyed_by_what_it_judges(
            plan in proptest::option::of("[a-f0-9]{6}"),
            patch in proptest::option::of("[a-f0-9]{6}"),
            tree in "[a-f0-9]{6}",
            with_work in any::<bool>(),
        ) {
            let fact = facts(
                "alpha",
                plan.as_deref(),
                with_work.then_some((patch.as_deref(), tree.as_str())),
                false,
            );
            prop_assert_eq!(current_key(&fact, "plan-review"), plan);
            let patch_key = if with_work { patch } else { None };
            prop_assert_eq!(current_key(&fact, "informed-review"), patch_key.clone());
            prop_assert_eq!(current_key(&fact, "second-opinion"), patch_key);
            prop_assert_eq!(current_key(&fact, "test-drive"), with_work.then_some(tree));
            prop_assert_eq!(current_key(&fact, "other"), None);
        }

        #[test]
        fn a_merge_is_looked_for_in_an_open_whole_slice_with_a_review_on_record(
            proof in any::<bool>(),
            split in any::<bool>(),
            shipped in any::<bool>(),
            reviewed in any::<bool>(),
        ) {
            let mut fact = facts("alpha", None, None, shipped);
            if proof {
                fact.kind = Kind::Proof;
            }
            if split {
                fact.parts = vec![slice("alpha-a")];
            }
            if reviewed {
                fact.entries.push(Logged {
                    slice: slice("alpha"),
                    entry: Entry::Receipt {
                        kind: "informed-review".to_owned(),
                        key: "k".to_owned(),
                        tree: None,
                        commit: None,
                        result: "approve".to_owned(),
                        findings: 0,
                        author: "a".to_owned(),
                        by: "b".to_owned(),
                        rank: "above".to_owned(),
                    },
                });
            }
            prop_assert_eq!(
                merge_is_looked_for(&fact),
                !proof && !split && !shipped && reviewed
            );
        }

        #[test]
        fn a_followed_slice_is_ready_open_merged_or_elsewhere(
            [proof, here, judged, merged] in any::<[bool; 4]>(),
            state in proptest::sample::select(vec![State::Made, State::Checked, State::ReadyToShip]),
            logged in proptest::option::of(proptest::sample::select(vec!["a full id", "a short id", "a note"])),
        ) {
            let mut fact = facts("alpha", None, Some((None, "tree")), false);
            fact.place.top = "/here".into();
            if proof {
                fact.kind = Kind::Proof;
            }
            let shipped = |commit: &str| Entry::ShippedMerge {
                commit: commit.to_owned(),
                matched: true,
                note: None,
            };
            fact.entries.extend(logged.map(|how| Logged {
                slice: slice("alpha"),
                entry: match how {
                    "a full id" => shipped(oid('d').as_str()),
                    "a short id" => shipped("d"),
                    _ => Entry::ShippedProof { note: "shown".to_owned() },
                },
            }));
            let setup = setup_with(&[]);
            let policy = Policy { setup: &setup, shipped: &[], splits: &[], proven: &[], below: None };
            let seen = View { state, merged: merged.then(|| "d".to_owned()), ..view(&fact, &policy) };
            let wanted = match logged {
                Some(_) if proof || !here => Followed::Elsewhere,
                Some("a full id") => Followed::Merged(oid('d')),
                None if here && judged && !merged && state == State::ReadyToShip => {
                    Followed::Ready(oid('c'))
                }
                Some(_) | None => Followed::Open,
            };
            let top = Path::new(if here { "/here" } else { "/there" });
            prop_assert_eq!(followed(&fact, judged.then_some(&seen), top), wanted);
        }

        #[test]
        fn a_slice_may_be_made_on_another_only_when_it_is_to_be_made_and_one_slice_holds_it_back(
            [proof, made, split, shipped, alpha_split] in any::<[bool; 5]>(),
            shipped_before in any::<[bool; 4]>(),
            after in proptest::sample::subsequence(vec![slice("alpha"), slice("gamma"), slice("omega")], 0..=3),
        ) {
            let mut fact = facts("beta", None, made.then_some((None, "tree")), shipped);
            if proof {
                fact.kind = Kind::Proof;
            }
            if split {
                fact.parts = vec![slice("beta-a")];
            }
            fact.after.clone_from(&after);
            let parts = vec![slice("alpha-a"), slice("alpha-b")];
            let splits = if alpha_split { vec![(slice("alpha"), parts.clone())] } else { Vec::new() };
            let follows: Vec<SliceName> = after
                .iter()
                .flat_map(|name| {
                    if alpha_split && *name == slice("alpha") { parts.clone() } else { vec![name.clone()] }
                })
                .collect();
            let done: Vec<SliceName> = follows
                .iter()
                .zip(shipped_before)
                .filter(|(_, done)| *done)
                .map(|(name, _)| name.clone())
                .collect();
            let to_make = !(proof || made || split || shipped);
            let wanted = (to_make && follows.len() == done.len() + 1)
                .then(|| follows.iter().collect::<Vec<_>>());
            prop_assert_eq!(held_by_one(&fact, (&carried(&done, &splits), &splits)), wanted);
        }

        #[test]
        fn the_shipped_names_are_those_of_the_slices_with_a_shipped_entry(
            flags in proptest::collection::vec(any::<bool>(), 0..5),
        ) {
            let names = ["alpha", "beta", "gamma", "delta", "omega"];
            let all: Vec<Facts> = flags
                .iter()
                .zip(names)
                .map(|(shipped, text)| facts(text, None, None, *shipped))
                .collect();
            let wanted: Vec<SliceName> = flags
                .iter()
                .zip(names)
                .filter(|(shipped, _)| **shipped)
                .map(|(_, text)| slice(text))
                .collect();
            prop_assert_eq!(shipped_names(&all), wanted);
        }
    }
}
