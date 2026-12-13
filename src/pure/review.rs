use serde::Serialize;
use serde_json::Value;

use crate::pure::finding::{Class, Finding, Outcome, Proof, ResultKind};
use crate::pure::kinds::kind;
use crate::pure::logbook::{Entry, Logged};
use crate::pure::rank::{Basis, Rank, Worker, rank_verdict};
use crate::pure::receipt::Oid;
use crate::pure::roadmap::SliceName;
use crate::pure::setup::{Effort, Setup};
use crate::pure::template::{self, Context};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReceiptKind {
    PlanReview,
    InformedReview,
    SecondOpinion,
    TestDrive,
}

impl ReceiptKind {
    pub(crate) fn parse(text: &str) -> Option<Self> {
        match text {
            "plan-review" => Some(Self::PlanReview),
            "informed-review" => Some(Self::InformedReview),
            "second-opinion" => Some(Self::SecondOpinion),
            "test-drive" => Some(Self::TestDrive),
            _ => None,
        }
    }

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::PlanReview => "plan-review",
            Self::InformedReview => "informed-review",
            Self::SecondOpinion => "second-opinion",
            Self::TestDrive => "test-drive",
        }
    }

    pub(crate) const fn result_kind(self) -> ResultKind {
        match self {
            Self::PlanReview | Self::InformedReview | Self::SecondOpinion => ResultKind::Review,
            Self::TestDrive => ResultKind::TestDrive,
        }
    }
}

// The result and the findings of a form, read with the checks of `shipit validate`.
pub(crate) fn form_result(
    receipt: ReceiptKind,
    file: &str,
    text: &str,
) -> Result<(Outcome, Vec<Finding>), Vec<String>> {
    let spec = kind(receipt.name())
        .ok_or_else(|| vec![format!("no form of the kind {}", receipt.name())])?;
    let verdict = template::validate(spec, &Context { file, goal: None }, text)?;
    let outcome = Outcome::parse(&verdict.outcome).ok_or_else(|| {
        vec![format!(
            "header: outcome \"{}\" is not a review or test-drive result",
            verdict.outcome
        )]
    })?;
    Ok((outcome, verdict.findings.unwrap_or_default()))
}

pub(crate) fn tool() -> String {
    format!("shipit {}", env!("CARGO_PKG_VERSION"))
}

// A file for a plan; the branch, commit, tree and merge base for work.
#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub(crate) enum Subject {
    File {
        file: String,
    },
    Work {
        branch: String,
        commit: String,
        tree: String,
        merge_base: String,
    },
}

#[derive(Debug, Serialize)]
pub(crate) struct Receipt<'a> {
    pub(crate) kind: &'static str,
    pub(crate) version: u8,
    pub(crate) key: String,
    pub(crate) slice: Option<&'a SliceName>,
    pub(crate) subject: Subject,
    pub(crate) author: &'a Rank,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) author_agent: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) author_is_maker: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) author_is_planner: Option<bool>,
    pub(crate) by: &'a Rank,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) by_agent: Option<&'a str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) claimed: Vec<&'static str>,
    pub(crate) rank: Basis,
    pub(crate) result: Outcome,
    pub(crate) findings: &'a [Finding],
    pub(crate) time: String,
    pub(crate) tool: String,
}

// A side typed with no run of its role in the agent record.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Claimed {
    pub(crate) author: bool,
    pub(crate) by: bool,
}

impl Claimed {
    fn sides(self, by: &'static str) -> Vec<&'static str> {
        [(self.author, "author"), (self.by, by)]
            .into_iter()
            .filter_map(|(claimed, word)| claimed.then_some(word))
            .collect()
    }

    pub(crate) fn words(self) -> Vec<&'static str> {
        self.sides("by")
    }

    pub(crate) fn who(self) -> Option<String> {
        let sides = self.sides("reviewer");
        (!sides.is_empty()).then(|| sides.join(", "))
    }
}

// A receipt written before the agent record names no `claimed` field: it claims nothing.
pub(crate) fn claimed_of(doc: &Value) -> Claimed {
    let words: Vec<&str> = doc
        .get("claimed")
        .and_then(Value::as_array)
        .map(|words| words.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    Claimed {
        author: words.contains(&"author"),
        by: words.contains(&"by"),
    }
}

// The time of a receipt file that already exists, for the refusal that names it.
pub(crate) fn receipt_time(docs: Option<&[Value]>) -> Option<String> {
    let Some([doc]) = docs else {
        return None;
    };
    doc.get("time").and_then(Value::as_str).map(str::to_owned)
}

// A finding as a receipt file keeps it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Stored {
    pub(crate) id: String,
    pub(crate) is_question: bool,
    pub(crate) class: Class,
    pub(crate) proof: Option<Proof>,
    pub(crate) text: String,
}

fn parse_class(text: &str) -> Option<Class> {
    match text {
        "must fix" => Some(Class::MustFix),
        "must answer" => Some(Class::MustAnswer),
        "nice to fix" => Some(Class::NiceToFix),
        _ => None,
    }
}

pub(crate) fn stored_findings(doc: &Value) -> Option<Vec<Stored>> {
    doc.get("findings")?
        .as_array()?
        .iter()
        .map(|finding| {
            let text_of = |name: &str| finding.get(name)?.as_str();
            let proof = match finding.get("proof") {
                None => None,
                Some(word) => Some(Proof::parse(word.as_str()?)?),
            };
            Some(Stored {
                id: text_of("id")?.to_owned(),
                is_question: text_of("label")? == "question",
                class: parse_class(text_of("class")?)?,
                proof,
                text: text_of("text")?.to_owned(),
            })
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Verdict {
    Agree,
    Dispute { reason: String },
}

// The maker's word on a traced finding, kept as a plain note so a tool built before proof levels
// reads the line as a note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TraceVerdict {
    pub(crate) kind: ReceiptKind,
    pub(crate) finding: String,
    pub(crate) key: String,
    pub(crate) by: String,
    pub(crate) verdict: Verdict,
}

fn is_word(text: &str) -> bool {
    !text.is_empty() && !text.contains(' ')
}

fn is_finding_id(text: &str) -> bool {
    text.strip_prefix('F').is_some_and(|digits| {
        digits.chars().all(|c| c.is_ascii_digit()) && !digits.is_empty() && !digits.starts_with('0')
    })
}

impl TraceVerdict {
    pub(crate) fn note(&self) -> String {
        let head = format!(
            "{} {} at {} by {}",
            self.kind.name(),
            self.finding,
            self.key,
            self.by
        );
        match &self.verdict {
            Verdict::Agree => format!("agree: {head}"),
            Verdict::Dispute { reason } => format!("dispute: {head}: {reason}"),
        }
    }

    pub(crate) fn parse(text: &str) -> Option<Self> {
        let (word, rest) = text.split_once(": ")?;
        let (kind, rest) = rest.split_once(' ')?;
        let kind = ReceiptKind::parse(kind)?;
        let (finding, rest) = rest.split_once(" at ")?;
        let (key, tail) = rest.split_once(" by ")?;
        if !is_finding_id(finding) || !is_word(key) {
            return None;
        }
        let (by, verdict) = match word {
            "agree" => (tail, Verdict::Agree),
            "dispute" => {
                let (by, reason) = tail.split_once(": ")?;
                if reason.trim().is_empty() {
                    return None;
                }
                (
                    by,
                    Verdict::Dispute {
                        reason: reason.to_owned(),
                    },
                )
            }
            _ => return None,
        };
        is_word(by).then(|| Self {
            kind,
            finding: finding.to_owned(),
            key: key.to_owned(),
            by: by.to_owned(),
            verdict,
        })
    }
}

pub(crate) fn latest_verdict(
    entries: &[Logged],
    slice: &SliceName,
    kind: &str,
    key: &str,
    finding: &str,
) -> Option<Verdict> {
    entries
        .iter()
        .filter(|logged| logged.slice == *slice)
        .filter_map(|logged| match &logged.entry {
            Entry::Note { text } => TraceVerdict::parse(text),
            Entry::Receipt { .. }
            | Entry::KnownIssue { .. }
            | Entry::Answer { .. }
            | Entry::ShippedMerge { .. }
            | Entry::ShippedProof { .. }
            | Entry::Started { .. }
            | Entry::Raise { .. } => None,
        })
        .rfind(|found| found.kind.name() == kind && found.key == key && found.finding == finding)
        .map(|found| found.verdict)
}

// What status reads from a receipt file.
#[derive(Debug)]
pub(crate) struct ReceiptView {
    pub(crate) key: String,
    pub(crate) result: Outcome,
    pub(crate) author: Worker,
    pub(crate) by: Worker,
    // The role the receipt says its `--author` is not: a claim that status shows.
    pub(crate) not_the_role: Option<&'static str>,
    pub(crate) claimed: Claimed,
    pub(crate) findings: Vec<Stored>,
}

// A version 1 receipt also holds `tier` and `stand_in`; its worker reads by model and effort.
fn worker_of(value: &Value) -> Option<Worker> {
    Some(Worker {
        model: value.get("model")?.as_str()?.to_owned(),
        effort: Effort::parse(value.get("effort")?.as_str()?)?,
    })
}

pub(crate) fn read_receipt(docs: Option<&[Value]>) -> Option<ReceiptView> {
    let Some([doc]) = docs else {
        return None;
    };
    let flag = |name: &str| doc.get(name).and_then(Value::as_bool) == Some(false);
    let not_the_role = if flag("author_is_maker") {
        Some("maker")
    } else if flag("author_is_planner") {
        Some("planner")
    } else {
        None
    };
    // A receipt of an unknown kind is no receipt, though its view holds no kind.
    ReceiptKind::parse(doc.get("kind")?.as_str()?)?;
    Some(ReceiptView {
        key: doc.get("key")?.as_str()?.to_owned(),
        result: Outcome::parse(doc.get("result")?.as_str()?)?,
        author: worker_of(doc.get("author")?)?,
        by: worker_of(doc.get("by")?)?,
        not_the_role,
        claimed: claimed_of(doc),
        findings: stored_findings(doc)?,
    })
}

impl ReceiptView {
    pub(crate) fn is_rework(&self) -> bool {
        self.result == Outcome::Rework
    }
}

// The findings that no known issue or answer has closed.
pub(crate) fn open_findings<'a>(view: &'a ReceiptView, closed: &[String]) -> Vec<&'a Stored> {
    view.findings
        .iter()
        .filter(|finding| !closed.contains(&finding.id))
        .collect()
}

// A receipt counts for a version when it is that version's, its ranks still hold under the
// current setup, it is not a rework, and every blocking finding is closed.
pub(crate) fn counts(view: &ReceiptView, policy: &Setup, key: &str, closed: &[String]) -> bool {
    view.key == key
        && !view.is_rework()
        && rank_verdict(policy, &view.author, &view.by).is_ok()
        && open_findings(view, closed)
            .iter()
            .all(|finding| finding.class == Class::NiceToFix)
}

// What a check receipt says it was compared with: the ref's short name and the commit.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct CheckBase {
    pub(crate) name: String,
    pub(crate) commit: Oid,
}

pub(crate) fn check_base(doc: &Value) -> Option<CheckBase> {
    let full = doc.get("base_ref")?.as_str()?;
    let name = full
        .strip_prefix("refs/heads/")
        .or_else(|| full.strip_prefix("refs/remotes/"))?;
    Some(CheckBase {
        name: name.to_owned(),
        commit: Oid::parse(doc.get("base_commit")?.as_str()?)?,
    })
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::json;

    use super::*;
    use crate::pure::finding::parse_finding;

    const KINDS: [ReceiptKind; 4] = [
        ReceiptKind::PlanReview,
        ReceiptKind::InformedReview,
        ReceiptKind::SecondOpinion,
        ReceiptKind::TestDrive,
    ];

    #[test]
    fn a_note_that_is_not_in_the_exact_form_is_no_verdict() {
        for text in [
            "agree with the plan",
            "a note",
            "agree: informed-review F0 at k by w",
            "agree: nonsense F1 at k by w",
            "agree: informed-review F1 at k by w: extra",
            "agree: informed-review F1 at a key by w",
            "dispute: informed-review F1 at k by w",
        ] {
            assert_eq!(TraceVerdict::parse(text), None, "{text}");
        }
        assert_eq!(
            TraceVerdict::parse(
                "dispute: second-opinion F1 at 1de9 by sonnet:high: the lock is held"
            )
            .map(|found| found.verdict),
            Some(Verdict::Dispute {
                reason: "the lock is held".to_owned()
            })
        );
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_kind_parses_back_from_its_name(index in 0..KINDS.len(), junk in "[a-z-]{0,12}") {
            let kind = KINDS.get(index).copied().expect("a kind");
            prop_assert_eq!(ReceiptKind::parse(kind.name()), Some(kind));
            let known = KINDS.iter().any(|kind| kind.name() == junk);
            prop_assert_eq!(ReceiptKind::parse(&junk).is_some(), known);
        }

        #[test]
        fn a_stored_finding_reads_back_what_a_receipt_wrote(
            body in "[a-z][a-z ]{0,15}[a-z]",
            which in 0..4_usize,
            level in 0..4_usize,
        ) {
            let leads = [
                ("issue", Some("blocking")),
                ("suggestion", Some("non-blocking")),
                ("nitpick", None),
                ("question", None),
            ];
            let levels = [None, Some("shown"), Some("traced"), Some("opinion")];
            let (label, flag) = leads.get(which).copied().expect("a lead");
            let level = levels.get(level).copied().expect("a level");
            prop_assume!(!(which == 0 && level == Some("opinion")));
            let decorations: Vec<&str> = flag.into_iter().chain(level).collect();
            let head = if decorations.is_empty() {
                label.to_owned()
            } else {
                format!("{label} ({})", decorations.join(", "))
            };
            let finding = parse_finding(0, &format!("{head}: {body}")).expect("a finding");
            let doc = json!({"findings": [serde_json::to_value(&finding).expect("json")]});
            prop_assert_eq!(
                stored_findings(&doc),
                Some(vec![Stored {
                    id: "F1".to_owned(),
                    is_question: which == 3,
                    class: finding.class,
                    proof: level.and_then(Proof::parse),
                    text: body,
                }])
            );
            prop_assert_eq!(stored_findings(&json!({"findings": [{"id": "F1"}]})), None);
            let old = json!({"findings": [{"id": "F1", "label": "issue", "class": "must fix", "text": "t"}]});
            prop_assert_eq!(
                stored_findings(&old).and_then(|found| found.first().map(|stored| stored.proof)),
                Some(None)
            );
            let odd = json!({"findings": [{"id": "F1", "label": "issue", "class": "must fix", "text": "t", "proof": "maybe"}]});
            prop_assert_eq!(stored_findings(&odd), None);
        }

        #[test]
        fn a_trace_verdict_reads_back_from_its_note(
            kind in 0..KINDS.len(),
            finding in "F[1-9][0-9]{0,2}",
            key in "[0-9a-f]{40}",
            by in "(haiku|sonnet|opus|fable):(low|medium|high)(@[1-4])?",
            reason in "[ -~]{1,30}",
            agree in any::<bool>(),
        ) {
            prop_assume!(!reason.trim().is_empty());
            let verdict = TraceVerdict {
                kind: KINDS.get(kind).copied().expect("a kind"),
                finding,
                key,
                by,
                verdict: if agree { Verdict::Agree } else { Verdict::Dispute { reason } },
            };
            prop_assert_eq!(TraceVerdict::parse(&verdict.note()), Some(verdict));
        }

        #[test]
        fn a_receipt_counts_iff_its_rank_holds_and_its_blocking_findings_are_closed(
            author in 0..3_usize,
            by in 0..4_usize,
            result in 0..3_usize,
            classes in proptest::collection::vec(0..3_usize, 0..5),
            closed in proptest::collection::vec(any::<bool>(), 5),
            same_key in any::<bool>(),
        ) {
            let models = ["haiku", "sonnet", "opus", "fable"];
            let worker = |tier: usize| Worker {
                model: models.get(tier).copied().expect("a model").to_owned(),
                effort: Effort::High,
            };
            let all = [Class::MustFix, Class::MustAnswer, Class::NiceToFix];
            let results = [Outcome::Approve, Outcome::ApproveAfterFixes, Outcome::Rework];
            let findings: Vec<Stored> = classes
                .iter()
                .enumerate()
                .map(|(index, class)| Stored {
                    id: format!("F{index}"),
                    is_question: false,
                    class: all.get(*class).copied().expect("a class"),
                    proof: None,
                    text: "t".to_owned(),
                })
                .collect();
            let closed_ids: Vec<String> = findings
                .iter()
                .zip(&closed)
                .filter(|(_, closed)| **closed)
                .map(|(finding, _)| finding.id.clone())
                .collect();
            let blocking_closed = findings
                .iter()
                .all(|finding| finding.class == Class::NiceToFix || closed_ids.contains(&finding.id));
            let outcome = results.get(result).copied().expect("a result");
            let view = ReceiptView {
                key: "k".to_owned(),
                result: outcome,
                author: worker(author),
                by: worker(by),
                not_the_role: None,
                claimed: Claimed::default(),
                findings,
            };
            let policy = crate::pure::testing::setup_with(&[]);
            let expected = by >= author && outcome != Outcome::Rework && blocking_closed && same_key;
            let key = if same_key { "k" } else { "other" };
            prop_assert_eq!(counts(&view, &policy, key, &closed_ids), expected);
        }

        #[test]
        fn the_base_of_a_check_receipt_is_the_short_ref_and_the_commit(
            name in "[a-z][a-z0-9/-]{0,10}",
            origin in any::<bool>(),
        ) {
            let full = if origin {
                format!("refs/remotes/{name}")
            } else {
                format!("refs/heads/{name}")
            };
            let commit = "a".repeat(40);
            let doc = json!({"base_ref": full, "base_commit": commit});
            prop_assert_eq!(
                check_base(&doc),
                Some(CheckBase { name, commit: Oid::parse(&commit).expect("an oid") })
            );
            prop_assert_eq!(check_base(&json!({"base_ref": full})), None);
            prop_assert_eq!(check_base(&json!({"base_ref": "main", "base_commit": commit})), None);
        }
    }

    #[test]
    fn a_version_1_receipt_reads_by_its_model() {
        let doc = |version: u8, author: Value, by: Value, rank: &str| {
            json!({
                "kind": "informed-review", "version": version, "key": "k", "result": "approve",
                "author": author, "by": by, "rank": rank, "findings": [],
            })
        };
        let old = doc(
            1,
            json!({"model":"opus","effort":"high","tier":3,"stand_in":false}),
            json!({"model":"opus","effort":"high","tier":4,"stand_in":true}),
            "fresh",
        );
        let new = doc(
            2,
            json!({"model":"opus","effort":"high","place":3}),
            json!({"model":"opus","effort":"high","place":3}),
            "same",
        );
        let policy = crate::pure::testing::setup_with(&[]);
        for stored in [old, new] {
            let view = read_receipt(Some(&[stored])).expect("a receipt");
            let opus = Worker {
                model: "opus".to_owned(),
                effort: Effort::High,
            };
            assert_eq!((&view.author, &view.by), (&opus, &opus));
            assert!(counts(&view, &policy, "k", &[]));
        }
    }

    #[test]
    fn the_time_is_read_from_one_document_only() {
        let one = [json!({"time": "2026-11-21T10:00:00Z"})];
        assert_eq!(
            receipt_time(Some(&one)),
            Some("2026-11-21T10:00:00Z".to_owned())
        );
        assert_eq!(receipt_time(Some(&[json!({}), json!({})])), None);
        assert_eq!(receipt_time(None), None);
    }
}
