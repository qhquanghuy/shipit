use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::pure::claude_hook::{GateRole, owner_note};
use crate::pure::finding::Class;
use crate::pure::goal::{GoalName, QualifiedDoneWhen};
use crate::pure::logbook::{Entry, Logged};
use crate::pure::model_order::Choice;
use crate::pure::rank::effort_name;
use crate::pure::review::Claimed;
use crate::pure::risk::{Basis, Level, Risk};
use crate::pure::roadmap::SliceName;
use crate::pure::state::{Confirmation, Counts};
use crate::pure::text::{comma_list, plain};

#[derive(Debug)]
pub(crate) struct CheckRow {
    pub(crate) tree: String,
    pub(crate) files: u64,
    pub(crate) cap: u64,
    pub(crate) base: String,
}

#[derive(Debug)]
pub(crate) struct Row {
    pub(crate) kind: String,
    pub(crate) key: String,
    pub(crate) current: bool,
    pub(crate) by: String,
    pub(crate) author: String,
    pub(crate) not_the_role: Option<&'static str>,
    pub(crate) claimed: Claimed,
    pub(crate) rank: String,
    pub(crate) result: String,
    pub(crate) counts: Counts,
}

#[derive(Debug)]
pub(crate) struct Known {
    pub(crate) kind: String,
    pub(crate) finding: String,
    pub(crate) class: Class,
    pub(crate) by: String,
    pub(crate) text: String,
    pub(crate) reason: String,
}

#[derive(Debug)]
pub(crate) struct Answered {
    pub(crate) kind: String,
    pub(crate) finding: String,
    pub(crate) by: String,
    pub(crate) text: String,
    pub(crate) disputed: Option<Disputed>,
}

// A traced finding the maker disputed and the owner answered stays in view like a known issue.
#[derive(Debug)]
pub(crate) struct Disputed {
    pub(crate) class: Class,
    pub(crate) text: String,
    pub(crate) reason: String,
}

#[derive(Debug)]
pub(crate) struct Unfixed {
    pub(crate) kind: String,
    pub(crate) finding: String,
    pub(crate) text: String,
}

#[derive(Debug)]
pub(crate) struct SummaryInput {
    pub(crate) name: SliceName,
    pub(crate) state: String,
    // None for a goal in one repository.
    pub(crate) across: Option<Across>,
    pub(crate) map_path: String,
    pub(crate) done_when: Vec<(QualifiedDoneWhen, Confirmation)>,
    pub(crate) item_texts: BTreeMap<QualifiedDoneWhen, String>,
    pub(crate) check: Option<CheckRow>,
    pub(crate) rows: Vec<Row>,
    pub(crate) open: Counts,
    pub(crate) owner_runs: Vec<(GateRole, Choice)>,
    pub(crate) known: Vec<Known>,
    pub(crate) unfixed: Vec<Unfixed>,
    pub(crate) answers: Vec<Answered>,
    pub(crate) changes: Vec<String>,
    pub(crate) setup: Vec<String>,
    pub(crate) review: Option<Risk>,
    pub(crate) rechecked: bool,
}

// What the summary says of a goal over several repositories.
#[derive(Debug)]
pub(crate) struct Across {
    pub(crate) goal: GoalName,
    pub(crate) repos: String,
    pub(crate) here: String,
    pub(crate) after: Vec<Before>,
}

// What the slice comes after: a proof step has no pull request. `repo` is None for a slice whose
// repository is not known, `address` for a pull request that was not found.
#[derive(Debug)]
pub(crate) enum Before {
    Slice {
        slice: SliceName,
        repo: Option<String>,
        branch: String,
        address: Option<String>,
    },
    Proof(SliceName),
}

impl Before {
    fn text(&self) -> String {
        match self {
            Self::Slice {
                slice,
                repo,
                branch,
                address,
            } => {
                let home = repo.as_ref().map(|repo| format!(" in {repo}"));
                let found = match address {
                    Some(address) => address.clone(),
                    None => format!("pull request not found (branch {branch})"),
                };
                format!("{slice}{}, {found}", home.unwrap_or_default())
            }
            Self::Proof(name) => format!("proof step {name}"),
        }
    }
}

fn across_text(across: &Across) -> String {
    let before: Vec<String> = across.after.iter().map(Before::text).collect();
    let before = if before.is_empty() {
        "nothing".to_owned()
    } else {
        before.join("; ")
    };
    let first = format!(
        "Goal {}, over several repositories ({}). This pull request is in {}.",
        across.goal, across.repos, across.here
    );
    format!(
        "{}\n{}\n\n",
        plain(&first),
        plain(&format!("Comes after: {before}"))
    )
}

// The owner's models for one run: the notes of the slice's logbook, in logbook order.
pub(crate) fn owner_runs(entries: &[Logged], slice: &SliceName) -> Vec<(GateRole, Choice)> {
    entries
        .iter()
        .filter(|logged| logged.slice == *slice)
        .filter_map(|logged| match &logged.entry {
            Entry::Note { text } => owner_note(text),
            Entry::Receipt { .. }
            | Entry::KnownIssue { .. }
            | Entry::Answer { .. }
            | Entry::ShippedMerge { .. }
            | Entry::ShippedProof { .. }
            | Entry::Started { .. }
            | Entry::Raise { .. }
            | Entry::Decision(_) => None,
        })
        .collect()
}

// The receipt kinds a run of the role can change, in the order the summary lists them.
const fn affected(role: GateRole) -> &'static [&'static str] {
    match role {
        GateRole::Planner | GateRole::BuildPlanReviewer => &["plan-review"],
        GateRole::Maker => &["informed-review", "second-opinion", "test-drive"],
        GateRole::InformedReview => &["informed-review"],
        GateRole::SecondOpinion => &["second-opinion"],
        GateRole::Tester => &["test-drive"],
        GateRole::SliceLead | GateRole::Reader | GateRole::Scout | GateRole::ModelScout => &[],
    }
}

fn owner_line(input: &SummaryInput) -> String {
    let notes: Vec<String> = input
        .owner_runs
        .iter()
        .map(|(role, choice)| {
            let head = format!(
                "{} {} {}",
                role.key(),
                choice.model.as_str(),
                effort_name(choice.effort)
            );
            let seen: Vec<&str> = affected(*role)
                .iter()
                .copied()
                .filter(|kind| input.rows.iter().any(|row| row.kind == *kind))
                .collect();
            if seen.is_empty() {
                head
            } else {
                format!("{head} ({})", seen.join(", "))
            }
        })
        .collect();
    if notes.is_empty() {
        "Owner's model for one run: none".to_owned()
    } else {
        plain(&format!("Owner's model for one run: {}", notes.join("; ")))
    }
}

// The word a logbook line holds for the rank, read for people. The words `tier` and `fresh` are
// the old tool's; a second opinion on the author's own model is blind.
fn rank_cell(word: &str, kind: &str, author: &str) -> String {
    match word {
        "tier" | "above" => "above".to_owned(),
        "fresh" | "same" => {
            let model = author.split_once(':').map_or(author, |(model, _)| model);
            let blind = if kind == "second-opinion" {
                ", blind"
            } else {
                ""
            };
            format!("same rank as its author ({model}){blind}")
        }
        "other-vendor" => "another vendor's model, independent".to_owned(),
        other => other.to_owned(),
    }
}

// `opus:high` reads as `opus high`, for people.
fn spoken(worker: &str) -> String {
    plain(&worker.replacen(':', " ", 1))
}

fn tick_text(id: &QualifiedDoneWhen, confirmation: Confirmation) -> String {
    match confirmation {
        Confirmation::Tests(tests) => {
            let noun = if tests == 1 { "test" } else { "tests" };
            format!("{id} ✓ local ({tests} {noun})")
        }
        Confirmation::ProofStep => format!("{id} ✓ proof step shipped"),
        Confirmation::TestDrive => format!("{id} ✓ test drive passed"),
        Confirmation::KnownIssue => format!("{id} known issue, not proven"),
        Confirmation::RecordNotCounted => {
            format!("{id} ✗ (record not from a shipit coverage line of the setup)")
        }
        Confirmation::Missing => format!("{id} ✗ not confirmed for this version"),
    }
}

fn counts_text(counts: Counts) -> String {
    format!(
        "must fix {}, must answer {}, nice to fix {}",
        counts.must_fix, counts.must_answer, counts.nice_to_fix
    )
}

fn noted(worker: &str, notes: &[String]) -> String {
    if notes.is_empty() {
        spoken(worker)
    } else {
        format!("{} ({})", spoken(worker), notes.join("; "))
    }
}

fn row_line(row: &Row) -> String {
    let version = format!(
        "{} ({})",
        row.key,
        if row.current { "current" } else { "old" }
    );
    let author_notes: Vec<String> = row
        .not_the_role
        .map(|role| format!("not the setup's {role}"))
        .into_iter()
        .chain(row.claimed.author.then(|| "claimed".to_owned()))
        .collect();
    let author = noted(&row.author, &author_notes);
    let by_notes: Vec<String> = row
        .claimed
        .by
        .then(|| "claimed".to_owned())
        .into_iter()
        .collect();
    let by = noted(&row.by, &by_notes);
    let result = if row.counts == Counts::default() {
        row.result.clone()
    } else {
        let mut parts = Vec::new();
        for (label, n) in [
            ("must fix", row.counts.must_fix),
            ("must answer", row.counts.must_answer),
            ("nice to fix", row.counts.nice_to_fix),
        ] {
            if n > 0 {
                parts.push(format!("{label} {n}"));
            }
        }
        format!("{} ({})", row.result, comma_list(parts))
    };
    format!(
        "| {} | {version} | {by} | {author} | {} | {result} |",
        row.kind,
        rank_cell(&row.rank, &row.kind, &row.author)
    )
}

fn section(title: &str, lines: Vec<String>, out: &mut String) {
    if lines.is_empty() {
        writeln!(out, "{title} none").ok();
        return;
    }
    writeln!(out, "{title}").ok();
    for line in lines {
        writeln!(out, "- {}", plain(&line)).ok();
    }
}

// The level and why, with its blank line; nothing for a slice with no level.
fn review_paragraph(review: Option<&Risk>) -> String {
    let Some(risk) = review else {
        return String::new();
    };
    let label = match risk.basis() {
        Basis::Owns => "Review level (estimate from owns)",
        Basis::Diff => "Review level",
    };
    let level = match risk.level() {
        Level::Light => "light: one ranked review".to_owned(),
        Level::Full => format!(
            "full: the informed review and a blind second opinion, because {}",
            plain(&risk.reasons_text())
        ),
    };
    format!("{label}: {level}.\n\n")
}

pub(crate) fn summary_md(input: &SummaryInput) -> String {
    let suffix = if input.rechecked {
        ""
    } else {
        ", checked locally, not rechecked"
    };
    let mut out = format!(
        "### ShipIt: {} is {}{suffix}\n\n",
        input.name,
        plain(&input.state)
    );
    if let Some(across) = &input.across {
        out.push_str(&across_text(across));
    }
    if input.done_when.is_empty() {
        writeln!(out, "Done-when ({}): no done-when item", input.map_path).ok();
    } else {
        writeln!(out, "Done-when ({}):", input.map_path).ok();
        for (id, confirmation) in &input.done_when {
            let line = match input.item_texts.get(id) {
                Some(text) => format!("{} — {text}", tick_text(id, *confirmation)),
                None => tick_text(id, *confirmation),
            };
            writeln!(out, "- {}", plain(&line)).ok();
        }
        out.push('\n');
    }
    out.push_str(if input.rechecked {
        "(✓ local: this machine's run; CI's recheck prints the same coverage line on the pull request.)\n\n"
    } else {
        "(✓ local: this machine's run; CI recheck is off in the setup (gate.recheck = false), so no CI run confirms it.)\n\n"
    });
    out.push_str(&review_paragraph(input.review.as_ref()));
    if !input.changes.is_empty() {
        section(
            "Goal and roadmap versions:",
            input.changes.clone(),
            &mut out,
        );
        out.push('\n');
    }
    if !input.setup.is_empty() {
        section("Private setup:", input.setup.clone(), &mut out);
        out.push('\n');
    }
    out.push_str(
        "| Receipt | Version | By | Author | Rank | Result |\n|---|---|---|---|---|---|\n",
    );
    if let Some(check) = &input.check {
        writeln!(
            out,
            "| check | {} (current) | shipit | | | pass, size {} files (cap {}), base {} |",
            check.tree, check.files, check.cap, check.base
        )
        .ok();
    }
    for row in &input.rows {
        writeln!(out, "{}", plain(&row_line(row))).ok();
    }
    writeln!(out, "\nOpen findings: {}", counts_text(input.open)).ok();
    writeln!(out, "{}\n", owner_line(input)).ok();
    issue_sections(input, &mut out);
    out
}

// A disputed trace the owner answered is listed with the known issues, so it stays in view.
fn issue_sections(input: &SummaryInput, out: &mut String) {
    let disputed = input.answers.iter().filter_map(|answer| {
        answer.disputed.as_ref().map(|trace| {
            format!(
                "{} {} ({}), disputed: {}. Dispute: {}. Answered by {}: {}",
                answer.kind,
                answer.finding,
                trace.class,
                trace.text,
                trace.reason,
                answer.by,
                answer.text
            )
        })
    });
    section(
        "Known issues:",
        input
            .known
            .iter()
            .map(|issue| {
                format!(
                    "{} {} ({}), logged by {}: {}. Reason: {}",
                    issue.kind, issue.finding, issue.class, issue.by, issue.text, issue.reason
                )
            })
            .chain(disputed)
            .collect(),
        out,
    );
    out.push('\n');
    section(
        "Known issues (not fixed, nice to fix):",
        input
            .unfixed
            .iter()
            .map(|nice| format!("{} {}: {}", nice.kind, nice.finding, nice.text))
            .collect(),
        out,
    );
    out.push('\n');
    section(
        "Answers:",
        input
            .answers
            .iter()
            .filter(|answer| answer.disputed.is_none())
            .map(|answer| {
                format!(
                    "{} {}, answered by {}: {}",
                    answer.kind, answer.finding, answer.by, answer.text
                )
            })
            .collect(),
        out,
    );
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::pure::risk::{DiffFacts, estimate, judged};
    use crate::pure::testing::setup_with;

    const KINDS: [&str; 4] = [
        "plan-review",
        "informed-review",
        "second-opinion",
        "test-drive",
    ];

    fn slice(name: &str) -> SliceName {
        SliceName::parse(name).expect("a slice name")
    }

    fn id(text: &str) -> QualifiedDoneWhen {
        QualifiedDoneWhen::parse(text).expect("an id")
    }

    fn row(key: &str, current: bool) -> Row {
        Row {
            kind: "second-opinion".to_owned(),
            key: key.to_owned(),
            current,
            by: "opus:high".to_owned(),
            author: "sonnet:high".to_owned(),
            not_the_role: Some("maker"),
            claimed: Claimed::default(),
            rank: "tier".to_owned(),
            result: "rework".to_owned(),
            counts: Counts {
                must_fix: 1,
                must_answer: 0,
                nice_to_fix: 1,
            },
        }
    }

    fn input(rows: Vec<Row>) -> SummaryInput {
        SummaryInput {
            name: slice("beta"),
            state: "ready to ship".to_owned(),
            across: None,
            map_path: ".shipit/coverage/v1/beta.toml".to_owned(),
            done_when: vec![
                (id("v1:DW1"), Confirmation::Tests(3)),
                (id("v1:DW2"), Confirmation::ProofStep),
                (id("v1:DW3"), Confirmation::TestDrive),
                (id("v1:DW4"), Confirmation::KnownIssue),
                (id("v1:DW5"), Confirmation::RecordNotCounted),
                (id("v1:DW6"), Confirmation::Missing),
            ],
            item_texts: [
                (id("v1:DW1"), "The first item."),
                (id("v1:DW6"), "The sixth item."),
            ]
            .into_iter()
            .map(|(id, text)| (id, text.to_owned()))
            .collect(),
            check: Some(CheckRow {
                tree: "0123456789ab".to_owned(),
                files: 24,
                cap: 60,
                base: "origin/main".to_owned(),
            }),
            rows,
            open: Counts {
                must_fix: 0,
                must_answer: 0,
                nice_to_fix: 1,
            },
            owner_runs: Vec::new(),
            known: vec![Known {
                kind: "second-opinion".to_owned(),
                finding: "F1".to_owned(),
                class: Class::MustFix,
                by: "sonnet:high".to_owned(),
                text: "a problem".to_owned(),
                reason: "later".to_owned(),
            }],
            unfixed: vec![Unfixed {
                kind: "second-opinion".to_owned(),
                finding: "F2".to_owned(),
                text: "a detail".to_owned(),
            }],
            answers: Vec::new(),
            changes: Vec::new(),
            setup: Vec::new(),
            review: None,
            rechecked: true,
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn every_receipt_entry_appears_once(count in 0..8_usize, current in any::<bool>()) {
            let rows: Vec<Row> = (0..count)
                .map(|n| row(&format!("{n:012x}"), current))
                .collect();
            let text = summary_md(&input(rows));
            for n in 0..count {
                let key = format!("| {n:012x} (");
                prop_assert_eq!(text.matches(&key).count(), 1);
            }
            let table_lines = text.lines().filter(|line| line.starts_with("| ")).count();
            prop_assert_eq!(table_lines, count + 2);
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn the_summary_says_checked_locally_not_rechecked_iff_recheck_is_off(
            rechecked in any::<bool>(),
            count in 0..4_usize,
        ) {
            let rows: Vec<Row> = (0..count)
                .map(|n| row(&format!("{n:012x}"), true))
                .collect();
            let mut shown = input(rows);
            shown.rechecked = rechecked;
            let text = summary_md(&shown);
            let first = text.lines().next().unwrap_or_default();
            prop_assert_eq!(first.ends_with(", checked locally, not rechecked"), !rechecked);
            prop_assert_eq!(
                text.contains("CI's recheck prints the same coverage line on the pull request."),
                rechecked
            );
            prop_assert_eq!(text.contains("gate.recheck = false"), !rechecked);
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_claimed_worker_reads_claimed_in_its_row(
            author in any::<bool>(),
            by in any::<bool>(),
            not_maker in any::<bool>(),
        ) {
            let shown = Row {
                not_the_role: not_maker.then_some("maker"),
                claimed: Claimed { author, by },
                ..row("abcdef012345", true)
            };
            let line = row_line(&shown);
            let cells: Vec<&str> = line.split(" | ").collect();
            let author_cell = match (not_maker, author) {
                (true, true) => "sonnet high (not the setup's maker; claimed)",
                (true, false) => "sonnet high (not the setup's maker)",
                (false, true) => "sonnet high (claimed)",
                (false, false) => "sonnet high",
            };
            let by_cell = if by { "opus high (claimed)" } else { "opus high" };
            prop_assert_eq!(cells.get(2..4), Some(&[by_cell, author_cell][..]));
        }
    }

    #[test]
    fn the_rank_word_reads_as_above_same_or_another_vendor() {
        let cell = |word: &str, kind: &str| rank_cell(word, kind, "opus:high");
        for word in ["tier", "above"] {
            assert_eq!(cell(word, "informed-review"), "above");
        }
        for word in ["fresh", "same"] {
            assert_eq!(
                cell(word, "informed-review"),
                "same rank as its author (opus)"
            );
            assert_eq!(
                cell(word, "second-opinion"),
                "same rank as its author (opus), blind"
            );
        }
        assert_eq!(
            cell("other-vendor", "second-opinion"),
            "another vendor's model, independent"
        );
        assert_eq!(cell("odd", "informed-review"), "odd");
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn the_owners_model_for_one_run_is_shown_beside_the_receipts_it_affects(
            notes in proptest::collection::vec(
                (0..4_usize, 0..GateRole::ALL.len(), 0..3_usize, 0..3_usize),
                0..5,
            ),
            picked in proptest::collection::vec(0..KINDS.len(), 0..5),
        ) {
            let models = ["opus", "sonnet", "fable"];
            let efforts = ["low", "medium", "high"];
            let mut entries = Vec::new();
            let mut expected = Vec::new();
            for (selector, role, model, effort) in &notes {
                let key = GateRole::ALL[*role].key();
                let choice = format!("{}:{}", models[*model], efforts[*effort]);
                let (slice_name, text) = match selector {
                    0 => ("beta", format!("owner model: {key} {choice}")),
                    1 => ("beta", "a plain note".to_owned()),
                    2 => ("gamma", format!("owner model: {key} {choice}")),
                    _ => ("beta", format!("owner model: nobody {choice}")),
                };
                entries.push(Logged {
                    slice: slice(slice_name),
                    entry: Entry::Note { text },
                });
                if *selector == 0 {
                    expected.push((key, models[*model], efforts[*effort]));
                }
            }
            let rows: Vec<Row> = picked
                .iter()
                .map(|kind| Row { kind: KINDS[*kind].to_owned(), ..row("abcdef012345", true) })
                .collect();
            let mut shown = input(rows);
            shown.owner_runs = owner_runs(&entries, &slice("beta"));
            let text = summary_md(&shown);
            let line = text
                .lines()
                .find(|line| line.starts_with("Owner's model for one run:"))
                .expect("the owner line");
            if expected.is_empty() {
                prop_assert_eq!(line, "Owner's model for one run: none");
            } else {
                let affects = |key: &str| -> Vec<&str> {
                    let kinds: &[&str] = match key {
                        "planner" | "build_plan_reviewer" => &["plan-review"],
                        "maker" => &["informed-review", "second-opinion", "test-drive"],
                        "informed_review" => &["informed-review"],
                        "second_opinion" => &["second-opinion"],
                        "tester" => &["test-drive"],
                        _ => &[],
                    };
                    KINDS
                        .iter()
                        .copied()
                        .filter(|kind| kinds.contains(kind) && picked.iter().any(|at| KINDS[*at] == *kind))
                        .collect()
                };
                let parts: Vec<String> = expected
                    .iter()
                    .map(|(key, model, effort)| {
                        let kinds = affects(key);
                        if kinds.is_empty() {
                            format!("{key} {model} {effort}")
                        } else {
                            format!("{key} {model} {effort} ({})", kinds.join(", "))
                        }
                    })
                    .collect();
                prop_assert_eq!(line, format!("Owner's model for one run: {}", parts.join("; ")));
            }
        }
    }

    #[test]
    fn the_paragraph_of_several_repositories_says_what_comes_before() {
        let before = |name: &str, repo: Option<&str>, address: Option<&str>| Before::Slice {
            slice: slice(name),
            repo: repo.map(str::to_owned),
            branch: format!("slice/demo/{name}"),
            address: address.map(str::to_owned),
        };
        let text = |after: Vec<Before>| {
            across_text(&Across {
                goal: GoalName::parse("demo").expect("a goal name"),
                repos: "backend, frontend".to_owned(),
                here: "frontend".to_owned(),
                after,
            })
        };
        let first = "Goal demo, over several repositories (backend, frontend). This pull request is in frontend.\nComes after: ";
        assert_eq!(text(Vec::new()), format!("{first}nothing\n\n"));
        let after = vec![
            before(
                "alpha",
                Some("backend"),
                Some("https://example.invalid/pull/7"),
            ),
            before("gamma", Some("frontend"), None),
            before("delta", None, None),
            Before::Proof(slice("backend-live")),
        ];
        assert_eq!(
            text(after),
            format!(
                "{first}alpha in backend, https://example.invalid/pull/7; gamma in frontend, pull request not found (branch slice/demo/gamma); delta, pull request not found (branch slice/demo/delta); proof step backend-live\n\n"
            )
        );
    }

    #[test]
    fn typed_text_cannot_fake_a_line_or_act_on_a_screen() {
        let mut shown = input(vec![row("abcdef012345", true)]);
        shown.state =
            "shipped (merge not matched: x\n### ShipIt: alpha is ready to ship)".to_owned();
        if let Some(issue) = shown.known.first_mut() {
            issue.reason = "late\n| check | 0 (current) | shipit | | | pass |\u{1b}[31m".to_owned();
        }
        if let Some(row) = shown.rows.first_mut() {
            row.result = "ok\n| fake |".to_owned();
        }
        shown
            .item_texts
            .insert(id("v1:DW1"), "a line\u{1b}[31m".to_owned());
        let text = summary_md(&shown);
        assert!(!text.contains('\u{1b}'));
        assert_eq!(
            text.lines()
                .filter(|line| line.starts_with("### ShipIt:"))
                .count(),
            1
        );
        let check_rows = text.lines().filter(|line| line.starts_with("| check |"));
        assert_eq!(check_rows.count(), 1);
        assert_eq!(text.matches("| fake |").count(), 1);
        assert!(text.contains("\\u{1b}[31m"));
        assert!(text.contains("a line\\u{1b}[31m"));
    }

    #[test]
    fn the_private_setup_lines_have_their_own_part() {
        let mut shown = input(Vec::new());
        shown.changes = vec!["goal v3: stored by hand, not recorded".to_owned()];
        assert!(!summary_md(&shown).contains("Private setup"));
        shown.setup = vec![
            "private setup changed during the slice: gate.max_files".to_owned(),
            "private setup changed by hand, not recorded".to_owned(),
        ];
        let text = summary_md(&shown);
        assert!(
            text.contains(
                "Goal and roadmap versions:\n- goal v3: stored by hand, not recorded\n\n\
                 Private setup:\n- private setup changed during the slice: gate.max_files\n\
                 - private setup changed by hand, not recorded\n\n| Receipt |"
            ),
            "{text}"
        );
    }

    #[test]
    fn the_summary_for_a_known_walk() {
        let mut shown = input(vec![row("abcdef012345", false)]);
        shown.map_path = ".shipit/coverage/v1/beta.toml".to_owned();
        shown.changes = vec![
            "goal v1 -> v3 since start: DW2 reworded, DW3 removed".to_owned(),
            "goal v3: stored by hand, not recorded".to_owned(),
        ];
        let risky: toml::Table = toml::from_str("full_paths = [\"src/\"]").expect("a table");
        let setup = setup_with(&[("review", toml::Value::Table(risky))]);
        shown.review = Some(judged(
            &setup,
            &DiffFacts {
                names: vec!["src/a.rs".to_owned()],
                files: 14,
                mapped: Vec::new(),
                unreadable: Vec::new(),
                unreadable_private: Vec::new(),
                unread_files: Vec::new(),
                given_base: None,
                other_base: None,
            },
            &[],
        ));
        let expected = "\
### ShipIt: beta is ready to ship

Done-when (.shipit/coverage/v1/beta.toml):
- v1:DW1 ✓ local (3 tests) — The first item.
- v1:DW2 ✓ proof step shipped
- v1:DW3 ✓ test drive passed
- v1:DW4 known issue, not proven
- v1:DW5 ✗ (record not from a shipit coverage line of the setup)
- v1:DW6 ✗ not confirmed for this version — The sixth item.

(✓ local: this machine's run; CI's recheck prints the same coverage line on the pull request.)

Review level: full: the informed review and a blind second opinion, because risky path src/a.rs; 14 files, light allows 10.

Goal and roadmap versions:
- goal v1 -> v3 since start: DW2 reworded, DW3 removed
- goal v3: stored by hand, not recorded

| Receipt | Version | By | Author | Rank | Result |
|---|---|---|---|---|---|
| check | 0123456789ab (current) | shipit | | | pass, size 24 files (cap 60), base origin/main |
| second-opinion | abcdef012345 (old) | opus high | sonnet high (not the setup's maker) | above | rework (must fix 1, nice to fix 1) |

Open findings: must fix 0, must answer 0, nice to fix 1
Owner's model for one run: none

Known issues:
- second-opinion F1 (must fix), logged by sonnet:high: a problem. Reason: later

Known issues (not fixed, nice to fix):
- second-opinion F2: a detail

Answers: none
";
        assert_eq!(summary_md(&shown), expected);
        shown.changes.clear();
        assert!(!summary_md(&shown).contains("Goal and roadmap versions"));
        shown.review = None;
        assert!(!summary_md(&shown).contains("Review level"));
        shown.review = Some(estimate(&setup_with(&[]), &[], &[]));
        assert!(
            summary_md(&shown)
                .contains("\n\nReview level (estimate from owns): light: one ranked review.\n\n")
        );
    }

    #[test]
    fn an_answered_disputed_trace_stays_with_the_known_issues() {
        let mut shown = input(Vec::new());
        shown.answers = vec![
            Answered {
                kind: "second-opinion".to_owned(),
                finding: "F3".to_owned(),
                by: "fable:high".to_owned(),
                text: "owner: not a bug".to_owned(),
                disputed: Some(Disputed {
                    class: Class::MustFix,
                    text: "a race".to_owned(),
                    reason: "the lock is held".to_owned(),
                }),
            },
            Answered {
                kind: "second-opinion".to_owned(),
                finding: "F4".to_owned(),
                by: "fable:high".to_owned(),
                text: "owner: yes".to_owned(),
                disputed: None,
            },
        ];
        let text = summary_md(&shown);
        assert!(text.contains(
            "Known issues:\n\
             - second-opinion F1 (must fix), logged by sonnet:high: a problem. Reason: later\n\
             - second-opinion F3 (must fix), disputed: a race. Dispute: the lock is held. Answered by fable:high: owner: not a bug\n\n"
        ));
        assert!(
            text.ends_with("Answers:\n- second-opinion F4, answered by fable:high: owner: yes\n")
        );
    }
}
