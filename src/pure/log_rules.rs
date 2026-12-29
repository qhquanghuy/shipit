use crate::pure::failure::Failure;
use crate::pure::finding::{Class, Proof};
use crate::pure::goal_pick::element_name;
use crate::pure::logbook::{
    Decision, Entry, FixedNote, Logged, SameNote, all_known_keys, closed, is_shipped_by, joined,
    same_notes, unfixed_keys,
};
use crate::pure::receipt::Oid;
use crate::pure::review::{ReceiptKind, Stored, Verdict, latest_verdict};
use crate::pure::roadmap::{Element, Roadmap, SliceName, splits};
use crate::pure::state::{carried, waiting_on};
use crate::pure::text::comma_list;

#[derive(Debug)]
pub(crate) enum Event {
    Note {
        text: String,
    },
    KnownIssue {
        kind: ReceiptKind,
        finding: String,
        reason: String,
        by: String,
    },
    Answer {
        kind: ReceiptKind,
        finding: String,
        text: String,
        by: String,
    },
    Verdict {
        kind: ReceiptKind,
        finding: String,
        by: String,
        verdict: Verdict,
    },
    NoWait {
        kind: ReceiptKind,
        finding: String,
        by: String,
        reason: String,
    },
    Same {
        kind: ReceiptKind,
        finding: String,
        key: Option<String>,
        as_kind: ReceiptKind,
        as_finding: String,
        as_key: Option<String>,
        by: String,
    },
    Fixed {
        kind: ReceiptKind,
        finding: String,
        key: Option<String>,
        by: String,
        text: String,
    },
    ShippedMerge(Merge),
    ShippedProof {
        note: String,
    },
    Raise {
        reason: String,
    },
}

// What a slice that ships names: the commit, which the edge checks against the base.
#[derive(Debug)]
pub(crate) struct Merge {
    pub(crate) commit: String,
    pub(crate) unmatched: bool,
    pub(crate) note: Option<String>,
}

// The receipt of the slice's current version, as the edge read it.
#[derive(Debug)]
pub(crate) struct Seen {
    pub(crate) key: Oid,
    pub(crate) findings: Vec<Stored>,
}

#[derive(Debug)]
pub(crate) enum Decided {
    Entry(Entry),
    Ship(Merge),
}

#[derive(Clone, Copy)]
pub(crate) struct Case<'a> {
    pub(crate) slice: &'a SliceName,
    pub(crate) element: &'a Element,
    pub(crate) entries: &'a [Logged],
    pub(crate) roadmap: &'a Roadmap,
}

// The receipt kind the edge must read before the event is decided; a refusal that needs no receipt
// is made without one.
pub(crate) const fn needs_receipt(event: &Event, element: &Element) -> Option<ReceiptKind> {
    match (event, element) {
        (Event::KnownIssue { kind, .. } | Event::Answer { kind, .. }, Element::Slice(_)) => {
            Some(*kind)
        }
        (Event::Verdict { kind, .. } | Event::NoWait { kind, .. }, Element::Slice(_)) => match kind
        {
            ReceiptKind::PlanReview => None,
            ReceiptKind::InformedReview | ReceiptKind::SecondOpinion | ReceiptKind::TestDrive => {
                Some(*kind)
            }
        },
        (
            Event::Note { .. }
            | Event::Same { .. }
            | Event::Fixed { .. }
            | Event::ShippedMerge(_)
            | Event::ShippedProof { .. }
            | Event::Raise { .. },
            Element::Slice(_),
        )
        | (_, Element::Proof(_)) => None,
    }
}

pub(crate) fn decide(
    case: &Case<'_>,
    event: Event,
    seen: Option<Seen>,
) -> Result<Decided, Failure> {
    match case.element {
        Element::Slice(found) => on_a_slice(case, &found.split_into, event, seen),
        Element::Proof(proof) => on_a_proof_step(case, &proof.after, event),
    }
}

fn on_a_slice(
    case: &Case<'_>,
    parts: &[SliceName],
    event: Event,
    seen: Option<Seen>,
) -> Result<Decided, Failure> {
    let slice = case.slice;
    let entry = match event {
        Event::Note { text } => Entry::Note { text },
        Event::Raise { reason } => Entry::Raise { reason },
        Event::KnownIssue {
            kind,
            finding,
            reason,
            by,
        } => Entry::KnownIssue {
            kind: kind.name().to_owned(),
            key: close_checks(case, seen, kind, &finding, false)?,
            finding,
            reason,
            by,
        },
        Event::Answer {
            kind,
            finding,
            text,
            by,
        } => Entry::Answer {
            kind: kind.name().to_owned(),
            key: close_checks(case, seen, kind, &finding, true)?,
            finding,
            text,
            by,
        },
        Event::Verdict {
            kind,
            finding,
            by,
            verdict,
        } => verdict_entry(case, seen, (kind, finding, by), verdict)?,
        Event::NoWait {
            kind,
            finding,
            by,
            reason,
        } => no_wait_entry(case, seen, (kind, finding, by), reason)?,
        Event::Same {
            kind,
            finding,
            key,
            as_kind,
            as_finding,
            as_key,
            by,
        } => same_entry(
            case,
            ((kind, finding, key), (as_kind, as_finding, as_key)),
            by,
        )?,
        Event::Fixed {
            kind,
            finding,
            key,
            by,
            text,
        } => fixed_entry(case, (kind, finding, key), (by, text))?,
        Event::ShippedProof { .. } => {
            return Err(Failure::usage(format!(
                "\"{slice}\" is a slice: it ships with --merge <commit>"
            )));
        }
        Event::ShippedMerge(merge) => {
            refuse_a_split_slice(slice, parts)?;
            refuse_second_shipping(case.entries, slice)?;
            return Ok(Decided::Ship(merge));
        }
    };
    Ok(Decided::Entry(entry))
}

fn on_a_proof_step(case: &Case<'_>, after: &[SliceName], event: Event) -> Result<Decided, Failure> {
    let slice = case.slice;
    let usage = |what: &str| {
        Err(Failure::usage(format!(
            "\"{slice}\" is a proof step: {what}"
        )))
    };
    let entry = match event {
        Event::Note { text } => Entry::Note { text },
        Event::Raise { .. } => return usage("it has no review level"),
        Event::KnownIssue { .. }
        | Event::Answer { .. }
        | Event::Verdict { .. }
        | Event::NoWait { .. } => return usage("it has no receipts"),
        Event::Same { .. } | Event::Fixed { .. } => return usage("it has no known issues"),
        Event::ShippedMerge(_) => return usage("it ships with --note <evidence>"),
        Event::ShippedProof { note } => {
            refuse_second_shipping(case.entries, slice)?;
            refuse_before_its_slices((case.entries, case.roadmap), (slice, after))?;
            Entry::ShippedProof { note }
        }
    };
    Ok(Decided::Entry(entry))
}

fn no_receipt(slice: &SliceName, kind: ReceiptKind) -> Failure {
    Failure::no(format!(
        "{slice} has no {} receipt for its current version",
        kind.name()
    ))
}

// The receipt's key and the finding, after the refusals every event on a finding shares.
fn open_finding(
    case: &Case<'_>,
    seen: Option<Seen>,
    kind: ReceiptKind,
    finding: &str,
) -> Result<(Oid, Stored), Failure> {
    let Seen { key, findings } = seen.ok_or_else(|| no_receipt(case.slice, kind))?;
    let found = findings
        .into_iter()
        .find(|stored| stored.id == finding)
        .ok_or_else(|| Failure::no(format!("{} has no finding {finding}", kind.name())))?;
    if closed(case.entries, case.slice, kind.name(), key.as_str())
        .iter()
        .any(|id| id == finding)
    {
        return Err(Failure::no(format!(
            "{} {finding} is already closed",
            kind.name()
        )));
    }
    Ok((key, found))
}

// The key of the receipt whose finding closes, after the refusals.
fn close_checks(
    case: &Case<'_>,
    seen: Option<Seen>,
    kind: ReceiptKind,
    finding: &str,
    answering: bool,
) -> Result<String, Failure> {
    let (key, found) = open_finding(case, seen, kind, finding)?;
    match (answering, found.is_question) {
        (true, false) => {
            // The owner's answer settles a trace the maker disputed.
            let disputed = found.class == Class::MustFix
                && found.proof == Some(Proof::Traced)
                && matches!(
                    latest_verdict(case.entries, case.slice, kind.name(), key.as_str(), finding),
                    Some(Verdict::Dispute { .. })
                );
            if disputed {
                Ok(key.to_string())
            } else {
                Err(Failure::no(format!(
                    "{finding} is not a question: fix it, or log it as a known issue"
                )))
            }
        }
        (false, true) => Err(Failure::no(format!(
            "{finding} is a question: answer it with shipit log {} answer",
            case.slice
        ))),
        (true, true) | (false, false) => Ok(key.to_string()),
    }
}

fn verdict_entry(
    case: &Case<'_>,
    seen: Option<Seen>,
    (kind, finding, by): (ReceiptKind, String, String),
    verdict: Verdict,
) -> Result<Entry, Failure> {
    // Status never asks for a verdict on the plan: its findings are fixed in the plan.
    match kind {
        ReceiptKind::PlanReview => {
            return Err(Failure::no(
                "a plan-review finding is not agreed or disputed: fix the plan, or log it as a known issue",
            ));
        }
        ReceiptKind::InformedReview | ReceiptKind::SecondOpinion | ReceiptKind::TestDrive => {}
    }
    let (key, found) = open_finding(case, seen, kind, &finding)?;
    if found.class != Class::MustFix || found.proof != Some(Proof::Traced) {
        return Err(Failure::no(format!(
            "{} {finding} is not traced: only a traced must-fix finding is agreed or disputed",
            kind.name()
        )));
    }
    let latest = latest_verdict(
        case.entries,
        case.slice,
        kind.name(),
        key.as_str(),
        &finding,
    );
    let repeated = match (latest, &verdict) {
        (Some(Verdict::Agree), Verdict::Agree) => Some("agreed"),
        (Some(Verdict::Dispute { .. }), Verdict::Dispute { .. }) => Some("disputed"),
        (
            Some(Verdict::Agree | Verdict::Dispute { .. }) | None,
            Verdict::Agree | Verdict::Dispute { .. },
        ) => None,
    };
    if let Some(word) = repeated {
        return Err(Failure::no(format!(
            "{} {finding} is already {word}",
            kind.name()
        )));
    }
    let (kind, key) = (kind.name().to_owned(), key.to_string());
    Ok(Entry::Decision(match verdict {
        Verdict::Agree => Decision::Agree {
            kind,
            finding,
            key,
            by,
        },
        Verdict::Dispute { reason } => Decision::Dispute {
            kind,
            finding,
            key,
            by,
            reason,
        },
    }))
}

fn no_wait_entry(
    case: &Case<'_>,
    seen: Option<Seen>,
    (kind, finding, by): (ReceiptKind, String, String),
    reason: String,
) -> Result<Entry, Failure> {
    // As for a verdict, status never asks the reviewer about the plan: its findings are fixed there.
    match kind {
        ReceiptKind::PlanReview => {
            return Err(Failure::no(
                "a plan-review finding takes no no-wait: fix the plan, or log it as a known issue",
            ));
        }
        ReceiptKind::InformedReview | ReceiptKind::SecondOpinion | ReceiptKind::TestDrive => {}
    }
    let key = close_checks(case, seen, kind, &finding, false)?;
    Ok(Entry::Decision(Decision::NoWait {
        kind: kind.name().to_owned(),
        finding,
        key,
        by,
        reason,
    }))
}

fn not_known(slice: &SliceName, kind: ReceiptKind, finding: &str) -> Failure {
    Failure::no(format!(
        "{} {finding} is not a known issue of {slice}",
        kind.name()
    ))
}

// The key a known issue is named by: the one given, which must be one of its receipts, or the
// newest.
fn known_key(
    case: &Case<'_>,
    (kind, finding): (ReceiptKind, &str),
    given: Option<&str>,
) -> Result<String, Failure> {
    let known = all_known_keys(case.entries, case.slice, kind.name(), finding);
    let found = match given {
        Some(given) => known.iter().find(|key| **key == given),
        None => known.last(),
    };
    found
        .map(|key| (*key).to_owned())
        .ok_or_else(|| not_known(case.slice, kind, finding))
}

type Named = (ReceiptKind, String, Option<String>);

fn same_entry(
    case: &Case<'_>,
    ((kind, finding, key), (as_kind, as_finding, as_key)): (Named, Named),
    by: String,
) -> Result<Entry, Failure> {
    let key = known_key(case, (kind, &finding), key.as_deref())?;
    let as_key = known_key(case, (as_kind, &as_finding), as_key.as_deref())?;
    let notes = same_notes(case.entries, case.slice);
    if joined(
        &notes,
        (kind.name(), &finding, &key),
        (as_kind.name(), &as_finding, &as_key),
    ) {
        return Err(Failure::no(format!(
            "{} {finding} is already joined with {} {as_finding}",
            kind.name(),
            as_kind.name()
        )));
    }
    Ok(Entry::Decision(Decision::Same(SameNote {
        kind: kind.name().to_owned(),
        finding,
        key,
        as_kind: as_kind.name().to_owned(),
        as_finding,
        as_key,
        by,
    })))
}

fn fixed_entry(
    case: &Case<'_>,
    (kind, finding, given): Named,
    (by, text): (String, String),
) -> Result<Entry, Failure> {
    let known = known_key(case, (kind, &finding), given.as_deref())?;
    let open = unfixed_keys(case.entries, case.slice, kind.name(), &finding);
    let already = || Failure::no(format!("{} {finding} is already fixed", kind.name()));
    let key = match (&given, open.as_slice()) {
        (Some(_), open) => open.iter().find(|key| **key == known).ok_or_else(already)?,
        (None, [only]) => only,
        (None, []) => return Err(already()),
        // Ids restart in each receipt: the newest is a guess when older rounds still have the id open.
        (None, [_, _, ..]) => {
            return Err(Failure::no(format!(
                "{} {finding} is an open known issue at {} receipts ({}): say which was fixed with --key <key>",
                kind.name(),
                open.len(),
                open.join(", ")
            )));
        }
    };
    Ok(Entry::Decision(Decision::Fixed(FixedNote {
        kind: kind.name().to_owned(),
        finding,
        key: (*key).to_owned(),
        by,
        text,
    })))
}

fn refuse_second_shipping(entries: &[Logged], slice: &SliceName) -> Result<(), Failure> {
    if is_shipped_by(entries, slice) {
        return Err(Failure::no(format!("{slice} is already shipped")));
    }
    Ok(())
}

fn refuse_a_split_slice(slice: &SliceName, parts: &[SliceName]) -> Result<(), Failure> {
    if parts.is_empty() {
        return Ok(());
    }
    Err(Failure::no(format!(
        "{slice} is split into {}: its parts ship, not {slice}",
        comma_list(parts)
    )))
}

fn refuse_before_its_slices(
    (entries, roadmap): (&[Logged], &Roadmap),
    (slice, after): (&SliceName, &[SliceName]),
) -> Result<(), Failure> {
    let shipped: Vec<SliceName> = roadmap
        .elements
        .iter()
        .map(element_name)
        .filter(|name| is_shipped_by(entries, name))
        .cloned()
        .collect();
    let splits = splits(roadmap);
    let waiting = waiting_on(slice, after, (&carried(&shipped, &splits), &splits));
    if waiting.is_empty() {
        return Ok(());
    }
    Err(Failure::no(format!(
        "{slice} is not ready: wait for {} to ship",
        comma_list(waiting)
    )))
}

// Both kinds of review name the reviewed change; a plan review or a test drive never does.
pub(crate) fn newest_review<'a>(
    entries: &'a [Logged],
    slice: &SliceName,
    counting: impl Fn(ReceiptKind, &str) -> bool,
) -> Option<(&'a str, &'a str)> {
    entries
        .iter()
        .rev()
        .filter(|logged| logged.slice == *slice)
        .find_map(|logged| match &logged.entry {
            Entry::Receipt {
                kind,
                key,
                commit: Some(commit),
                ..
            } => {
                let kind = ReceiptKind::parse(kind)?;
                match kind {
                    ReceiptKind::InformedReview | ReceiptKind::SecondOpinion => {
                        counting(kind, key).then_some((key.as_str(), commit.as_str()))
                    }
                    ReceiptKind::PlanReview | ReceiptKind::TestDrive => None,
                }
            }
            Entry::Receipt { .. }
            | Entry::Note { .. }
            | Entry::KnownIssue { .. }
            | Entry::Answer { .. }
            | Entry::ShippedMerge { .. }
            | Entry::ShippedProof { .. }
            | Entry::Started { .. }
            | Entry::Raise { .. }
            | Entry::Decision(_) => None,
        })
}

pub(crate) fn already_named_by<'a>(entries: &'a [Logged], commit: &Oid) -> Option<&'a SliceName> {
    entries.iter().find_map(|logged| match &logged.entry {
        Entry::ShippedMerge {
            commit: shipped, ..
        } if shipped == commit.as_str() => Some(&logged.slice),
        Entry::ShippedMerge { .. }
        | Entry::Receipt { .. }
        | Entry::Note { .. }
        | Entry::KnownIssue { .. }
        | Entry::Answer { .. }
        | Entry::ShippedProof { .. }
        | Entry::Started { .. }
        | Entry::Raise { .. }
        | Entry::Decision(_) => None,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use proptest::collection::{btree_set, vec};
    use proptest::prelude::*;

    use super::*;
    use crate::pure::goal::GoalName;
    use crate::pure::roadmap::{Proof as ProofStep, Slice};

    const KINDS: [&str; 4] = [
        "plan-review",
        "informed-review",
        "second-opinion",
        "test-drive",
    ];

    fn name(text: &str) -> SliceName {
        SliceName::parse(text).expect("a slice name")
    }

    fn slice_element(text: &str, split_into: Vec<SliceName>) -> Element {
        Element::Slice(Slice {
            name: name(text),
            repo: None,
            after: Vec::new(),
            meets: Vec::new(),
            owns: Vec::new(),
            test_drive: false,
            split_into,
        })
    }

    fn proof_element(text: &str, after: &[&str]) -> Element {
        Element::Proof(ProofStep {
            name: name(text),
            after: after.iter().map(|each| name(each)).collect(),
            meets: Vec::new(),
            how: "by hand".to_owned(),
        })
    }

    fn roadmap(elements: Vec<Element>) -> Roadmap {
        Roadmap {
            goal: GoalName::parse("demo").expect("a goal name"),
            elements,
        }
    }

    fn receipt_key() -> Oid {
        Oid::parse(&"a".repeat(40)).expect("an object id")
    }

    fn stored(id: &str, class: Class, proof: Option<Proof>) -> Stored {
        Stored {
            id: id.to_owned(),
            is_question: false,
            class,
            proof,
            text: "a problem".to_owned(),
        }
    }

    fn seen(findings: Vec<Stored>) -> Seen {
        Seen {
            key: receipt_key(),
            findings,
        }
    }

    fn logged(entry: Entry) -> Logged {
        Logged {
            slice: name("beta"),
            entry,
        }
    }

    fn known(kind: &str, key: &str, finding: &str) -> Logged {
        logged(Entry::KnownIssue {
            kind: kind.to_owned(),
            key: key.to_owned(),
            finding: finding.to_owned(),
            reason: "later".to_owned(),
            by: "opus:high".to_owned(),
        })
    }

    fn fixed_at(key: &str) -> Logged {
        logged(Entry::Decision(Decision::Fixed(FixedNote {
            kind: "second-opinion".to_owned(),
            finding: "F1".to_owned(),
            key: key.to_owned(),
            by: "opus:high".to_owned(),
            text: "fixed".to_owned(),
        })))
    }

    fn decided(
        element: &Element,
        entries: &[Logged],
        event: Event,
        seen: Option<Seen>,
    ) -> Result<Decided, Failure> {
        let beta = name("beta");
        let roadmap = roadmap(vec![
            slice_element("alpha", Vec::new()),
            slice_element("beta", Vec::new()),
        ]);
        let case = Case {
            slice: &beta,
            element,
            entries,
            roadmap: &roadmap,
        };
        decide(&case, event, seen)
    }

    fn entry_of(decided: Result<Decided, Failure>) -> Result<Entry, String> {
        match decided {
            Ok(Decided::Entry(entry)) => Ok(entry),
            Ok(Decided::Ship(_)) => Err("ships".to_owned()),
            Err(failure) => Err(failure.message),
        }
    }

    fn kind_of(index: usize) -> ReceiptKind {
        ReceiptKind::parse(KINDS.get(index).copied().expect("a kind")).expect("a kind")
    }

    // One event of each name, by number.
    fn event_of(number: u8, kind: ReceiptKind) -> Event {
        let (finding, by) = ("F1".to_owned(), "opus:high".to_owned());
        match number {
            0 => Event::Note {
                text: "a note".to_owned(),
            },
            1 => Event::KnownIssue {
                kind,
                finding,
                reason: "r".to_owned(),
                by,
            },
            2 => Event::Answer {
                kind,
                finding,
                text: "t".to_owned(),
                by,
            },
            3 => Event::Verdict {
                kind,
                finding,
                by,
                verdict: Verdict::Agree,
            },
            4 => Event::NoWait {
                kind,
                finding,
                by,
                reason: "r".to_owned(),
            },
            5 => Event::Same {
                kind,
                finding: finding.clone(),
                key: None,
                as_kind: kind,
                as_finding: finding,
                as_key: None,
                by,
            },
            6 => Event::Fixed {
                kind,
                finding,
                key: None,
                by,
                text: "t".to_owned(),
            },
            7 => Event::ShippedMerge(Merge {
                commit: "c".repeat(40),
                unmatched: false,
                note: None,
            }),
            8 => Event::ShippedProof {
                note: "n".to_owned(),
            },
            _ => Event::Raise {
                reason: "r".to_owned(),
            },
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn only_an_event_on_a_finding_of_a_slice_needs_its_receipt(
            number in 0..10_u8,
            kind in 0..4_usize,
            proof_step in any::<bool>(),
        ) {
            let kind = kind_of(kind);
            let element = if proof_step {
                proof_element("beta", &[])
            } else {
                slice_element("beta", Vec::new())
            };
            let wanted = !proof_step
                && match number {
                    1 | 2 => true,
                    3 | 4 => kind != ReceiptKind::PlanReview,
                    _ => false,
                };
            prop_assert_eq!(
                needs_receipt(&event_of(number, kind), &element),
                wanted.then_some(kind)
            );
        }

        #[test]
        fn a_proof_step_takes_only_notes_and_its_own_shipping_and_a_slice_never_the_latter(
            number in 0..10_u8,
            kind in 0..4_usize,
        ) {
            let kind = kind_of(kind);
            let proof = entry_of(decided(&proof_element("beta", &[]), &[], event_of(number, kind), None));
            match number {
                0 => prop_assert_eq!(proof, Ok(Entry::Note { text: "a note".to_owned() })),
                8 => prop_assert_eq!(proof, Ok(Entry::ShippedProof { note: "n".to_owned() })),
                _ => prop_assert!(proof.is_err_and(|why| why.contains("is a proof step"))),
            }
            if number == 8 {
                let slice = entry_of(decided(&slice_element("beta", Vec::new()), &[], event_of(number, kind), None));
                prop_assert!(slice.is_err_and(|why| why.contains("is a slice")));
            }
        }

        #[test]
        fn a_slice_ships_once_and_never_while_split(already in any::<bool>(), parts in 0..3_usize) {
            let split: Vec<SliceName> = (0..parts).map(|at| name(&format!("part-{at}"))).collect();
            let entries = if already {
                vec![logged(Entry::ShippedProof { note: "x".to_owned() })]
            } else {
                Vec::new()
            };
            let got = entry_of(decided(&slice_element("beta", split), &entries, event_of(7, ReceiptKind::TestDrive), None));
            if parts > 0 {
                prop_assert!(got.is_err_and(|why| why.contains("is split into")));
            } else if already {
                prop_assert_eq!(got, Err("beta is already shipped".to_owned()));
            } else {
                prop_assert_eq!(got, Err("ships".to_owned()));
            }
        }

        #[test]
        fn a_proof_step_ships_only_after_its_slices(shipped in any::<bool>()) {
            let roadmap = roadmap(vec![slice_element("alpha", Vec::new()), proof_element("beta", &["alpha"])]);
            let entries = if shipped {
                vec![Logged {
                    slice: name("alpha"),
                    entry: Entry::ShippedMerge { commit: "c".repeat(40), matched: true, note: None },
                }]
            } else {
                Vec::new()
            };
            let beta = name("beta");
            let element = roadmap.elements.get(1).expect("the proof step");
            let case = Case { slice: &beta, element, entries: &entries, roadmap: &roadmap };
            let got = entry_of(decide(&case, event_of(8, ReceiptKind::TestDrive), None));
            if shipped {
                prop_assert_eq!(got, Ok(Entry::ShippedProof { note: "n".to_owned() }));
            } else {
                prop_assert_eq!(got, Err("beta is not ready: wait for alpha to ship".to_owned()));
            }
        }

        #[test]
        fn a_verdict_needs_an_open_traced_must_fix_and_is_never_the_newest_one_again(
            must_fix in any::<bool>(),
            traced in any::<bool>(),
            before in 0..3_u8,
            agree in any::<bool>(),
            kind in 1..4_usize,
        ) {
            let kind = kind_of(kind);
            let (class, proof) = (
                if must_fix { Class::MustFix } else { Class::NiceToFix },
                Some(if traced { Proof::Traced } else { Proof::Shown }),
            );
            let key = receipt_key().to_string();
            let said = |agreed: bool| {
                let (kind, finding, key, by) = (kind.name().to_owned(), "F1".to_owned(), key.clone(), "opus:high".to_owned());
                logged(Entry::Decision(if agreed {
                    Decision::Agree { kind, finding, key, by }
                } else {
                    Decision::Dispute { kind, finding, key, by, reason: "why".to_owned() }
                }))
            };
            let entries = match before {
                0 => Vec::new(),
                1 => vec![said(true)],
                _ => vec![said(false)],
            };
            let verdict = if agree { Verdict::Agree } else { Verdict::Dispute { reason: "why".to_owned() } };
            let event = Event::Verdict { kind, finding: "F1".to_owned(), by: "opus:high".to_owned(), verdict };
            let got = entry_of(decided(
                &slice_element("beta", Vec::new()),
                &entries,
                event,
                Some(seen(vec![stored("F1", class, proof)])),
            ));
            let repeated = (before == 1 && agree) || (before == 2 && !agree);
            if !(must_fix && traced) {
                prop_assert!(got.is_err_and(|why| why.contains("is not traced")));
            } else if repeated {
                prop_assert!(got.is_err_and(|why| why.contains("is already")));
            } else {
                let found = said(agree).entry;
                prop_assert_eq!(got, Ok(found));
            }
        }

        #[test]
        fn a_fix_names_the_one_open_receipt_or_the_one_given(
            open in btree_set(0..4_u8, 0..4),
            fixed in btree_set(0..4_u8, 0..3),
            given in proptest::option::of(0..4_u8),
        ) {
            let all: BTreeSet<u8> = open.union(&fixed).copied().collect();
            let unfixed: Vec<u8> = all.difference(&fixed).copied().collect();
            let mut entries: Vec<Logged> = all
                .iter()
                .map(|key| known("second-opinion", &format!("k{key}"), "F1"))
                .collect();
            entries.extend(fixed.iter().map(|key| fixed_at(&format!("k{key}"))));
            let event = Event::Fixed {
                kind: ReceiptKind::SecondOpinion,
                finding: "F1".to_owned(),
                key: given.map(|key| format!("k{key}")),
                by: "opus:high".to_owned(),
                text: "t".to_owned(),
            };
            let got = entry_of(decided(&slice_element("beta", Vec::new()), &entries, event, None));
            match (given, unfixed.as_slice()) {
                _ if all.is_empty() => prop_assert!(got.is_err_and(|why| why.contains("is not a known issue"))),
                (Some(key), _) if !all.contains(&key) => prop_assert!(got.is_err_and(|why| why.contains("is not a known issue"))),
                (Some(key), _) if fixed.contains(&key) => prop_assert!(got.is_err_and(|why| why.contains("is already fixed"))),
                (Some(key), _) => prop_assert_eq!(got.map(|_| key), Ok(key)),
                (None, []) => prop_assert!(got.is_err_and(|why| why.contains("is already fixed"))),
                (None, [only]) => prop_assert_eq!(
                    got.map(|entry| entry == Entry::Decision(Decision::Fixed(FixedNote {
                        kind: "second-opinion".to_owned(),
                        finding: "F1".to_owned(),
                        key: format!("k{only}"),
                        by: "opus:high".to_owned(),
                        text: "t".to_owned(),
                    }))),
                    Ok(true)
                ),
                (None, _) => prop_assert!(got.is_err_and(|why| why.contains("is an open known issue at"))),
            }
        }

        #[test]
        fn a_join_needs_two_known_issues_that_no_join_links_yet(
            a in 1..4_u8,
            b in 1..4_u8,
            first in (1..4_u8, 1..4_u8),
        ) {
            let id = |n: u8| format!("F{n}");
            let mut entries = vec![known("second-opinion", "k", "F1"), known("second-opinion", "k", "F2")];
            entries.push(logged(Entry::Decision(Decision::Same(SameNote {
                kind: "second-opinion".to_owned(),
                finding: id(first.0),
                key: "k".to_owned(),
                as_kind: "second-opinion".to_owned(),
                as_finding: id(first.1),
                as_key: "k".to_owned(),
                by: "opus:high".to_owned(),
            }))));
            let event = Event::Same {
                kind: ReceiptKind::SecondOpinion,
                finding: id(a),
                key: None,
                as_kind: ReceiptKind::SecondOpinion,
                as_finding: id(b),
                as_key: None,
                by: "opus:high".to_owned(),
            };
            let got = entry_of(decided(&slice_element("beta", Vec::new()), &entries, event, None));
            if a > 2 || b > 2 {
                prop_assert!(got.is_err_and(|why| why.contains("is not a known issue")));
            } else if a == b || (a, b) == first || (b, a) == first {
                prop_assert!(got.is_err_and(|why| why.contains("is already joined")));
            } else {
                prop_assert!(got.is_ok());
            }
        }
    }

    fn receipt(of: u8, kind: u8, key: u8, has_commit: bool, place: usize) -> Logged {
        let entry = match KINDS.get(usize::from(kind)) {
            Some(text) => Entry::Receipt {
                kind: (*text).to_owned(),
                key: format!("{key:040}"),
                tree: None,
                commit: has_commit.then(|| format!("c{place}")),
                result: "approve".to_owned(),
                findings: 0,
                author: "sonnet:high".to_owned(),
                by: "opus:high".to_owned(),
                rank: "ok".to_owned(),
            },
            None => Entry::Note {
                text: "a note".to_owned(),
            },
        };
        Logged {
            slice: name(if of == 0 { "beta" } else { "gamma" }),
            entry,
        }
    }

    proptest! {
        #[test]
        fn the_reviewed_change_is_the_newest_counting_review_of_either_kind(
            shape in vec((0_u8..2, 0_u8..5, 0_u8..4, any::<bool>()), 0..12),
            counting in btree_set((0_u8..4, 0_u8..4), 0..8),
        ) {
            let entries: Vec<Logged> = shape
                .iter()
                .enumerate()
                .map(|(place, &(of, kind, key, has_commit))| receipt(of, kind, key, has_commit, place))
                .collect();
            let set: &BTreeSet<(u8, u8)> = &counting;
            let found = newest_review(&entries, &name("beta"), |kind, key| {
                let kind_index = KINDS.iter().position(|text| *text == kind.name());
                let key_index = key.parse::<u8>().ok();
                kind_index
                    .zip(key_index)
                    .is_some_and(|(k, n)| u8::try_from(k).is_ok_and(|k| set.contains(&(k, n))))
            });
            let expected = shape.iter().enumerate().rev().find_map(
                |(place, &(of, kind, key, has_commit))| {
                    (of == 0 && (kind == 1 || kind == 2) && has_commit && set.contains(&(kind, key)))
                        .then(|| (format!("{key:040}"), format!("c{place}")))
                },
            );
            prop_assert_eq!(
                found.map(|(key, commit)| (key.to_owned(), commit.to_owned())),
                expected
            );
        }
    }

    #[test]
    fn a_commit_is_named_by_the_slice_whose_shipped_entry_holds_it() {
        let commit = Oid::parse(&"c".repeat(40)).expect("an object id");
        let entries = [Logged {
            slice: name("alpha"),
            entry: Entry::ShippedMerge {
                commit: commit.to_string(),
                matched: true,
                note: None,
            },
        }];
        assert_eq!(already_named_by(&entries, &commit), Some(&name("alpha")));
        let other = Oid::parse(&"d".repeat(40)).expect("an object id");
        assert_eq!(already_named_by(&entries, &other), None);
    }
}
