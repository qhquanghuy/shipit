use std::collections::BTreeSet;

use crate::pure::goal::QualifiedDoneWhen;
use crate::pure::receipt::Oid;
use crate::pure::tests_ran::{Found, find, is_coverage_line, passed_tests};
use crate::pure::text::{comma_list, plain};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Origin {
    Older,
    AddedAt(Oid),
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CommitKind {
    Plain,
    Merge,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Named {
    pub(crate) item: QualifiedDoneWhen,
    pub(crate) text: Option<String>,
    pub(crate) test: String,
    pub(crate) origin: Origin,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RedRun {
    pub(crate) commit: Oid,
    pub(crate) short: String,
    pub(crate) output: String,
}

// Whether a check runs the red runs and may write a receipt (shipit check), or skips them and
// writes none (shipit recheck).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RedRuns {
    Run,
    Skip,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Tally {
    pub(crate) red: usize,
    pub(crate) older: Vec<String>,
    pub(crate) named: usize,
}

impl Tally {
    // Tests whose red run passed before count as red without a new run.
    pub(crate) fn with_reused(self, reused: usize) -> Self {
        Self {
            red: self.red + reused,
            named: self.named + reused,
            ..self
        }
    }

    pub(crate) fn lines(&self, label: &str) -> Vec<String> {
        let head = format!(
            "red-green {label}: {} of {} named tests failed at the commit that added them; {} older than the slice",
            self.red,
            self.named,
            self.older.len()
        );
        if self.older.is_empty() {
            return vec![head];
        }
        let older = format!(
            "red-green {label}: older than the slice, not run: {}",
            comma_list(self.older.iter().map(|name| plain(name)))
        );
        vec![head, older]
    }
}

fn after_word(text: &str) -> &str {
    text.trim_start()
        .split_once(char::is_whitespace)
        .map_or("", |(_, rest)| rest)
}

// The words are split as is_coverage_line splits them, so the two agree on every line.
pub(crate) fn test_command(line: &str) -> Option<&str> {
    is_coverage_line(line).then(|| after_word(after_word(after_word(line))).trim_start())
}

// tests_ran keeps its own skip reader private, and it must not change in this slice.
fn skipped(rest: &str) -> bool {
    let lower = rest.to_ascii_lowercase();
    lower.contains("# skip") || lower.contains("# todo")
}

fn failed_name(line: &str) -> Option<&str> {
    let line = line.trim();
    if let Some(rest) = line.strip_prefix("test ") {
        return rest.strip_suffix(" ... FAILED");
    }
    if let Some(rest) = line.strip_prefix("FAIL ") {
        return rest.split_whitespace().last();
    }
    let rest = line.strip_prefix("not ok ")?;
    let (number, name) = rest.split_once(' ')?;
    if number.is_empty() || !number.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let name = name.strip_prefix("- ").unwrap_or(name);
    (!skipped(name)).then_some(name)
}

// No Nix log prefix is read away: the red run is the wrapped command itself.
pub(crate) fn failed_tests(output: &str) -> BTreeSet<String> {
    output
        .lines()
        .filter_map(failed_name)
        .map(str::to_owned)
        .collect()
}

pub(crate) fn searched(name: &str) -> &str {
    name.rsplit_once("::").map_or(name, |(_, last)| last)
}

// A rise, not a first appearance: a second test of an older name is added where its count rises.
// A merge brings the base's work: it moves the count but never adds a test, and a name it brings is
// older than the slice.
pub(crate) fn origin(at_fork: u64, counts: &[(Oid, u64, CommitKind)]) -> Origin {
    let mut before = at_fork;
    let mut brought = at_fork > 0;
    for (commit, count, kind) in counts {
        match kind {
            CommitKind::Plain if *count > before => return Origin::AddedAt(commit.clone()),
            CommitKind::Plain => {}
            CommitKind::Merge => brought = brought || *count > 0,
        }
        before = *count;
    }
    if brought {
        Origin::Older
    } else {
        Origin::Unknown
    }
}

pub(crate) fn runs(named: &[Named]) -> Vec<(Oid, Vec<&Named>)> {
    let mut groups: Vec<(Oid, Vec<&Named>)> = Vec::new();
    for test in named {
        match &test.origin {
            Origin::AddedAt(commit) => match groups.iter_mut().find(|(at, _)| at == commit) {
                Some((_, tests)) => tests.push(test),
                None => groups.push((commit.clone(), vec![test])),
            },
            Origin::Older | Origin::Unknown => {}
        }
    }
    groups
}

// A passed line wins over a failed one, and no line is not red.
fn is_red(test: &str, output: &str) -> Option<bool> {
    if find(test, &passed_tests(output)) == Found::Ran {
        return Some(false);
    }
    (find(test, &failed_tests(output)) == Found::Ran).then_some(true)
}

pub(crate) fn verdict(named: &[Named], runs: &[RedRun]) -> Result<Tally, Vec<String>> {
    let mut problems = Vec::new();
    let mut red = 0;
    let mut older = Vec::new();
    for test in named {
        let text = test
            .text
            .as_deref()
            .map(|text| format!(" \"{}\"", plain(text)))
            .unwrap_or_default();
        let head = format!("red-green: {}{text}: {}", test.item, plain(&test.test));
        match &test.origin {
            Origin::Older => older.push(test.test.clone()),
            Origin::Unknown => problems.push(format!(
                "{head}: no commit of the slice adds this name to a file outside .shipit/coverage/, so the commit that added it is unknown; name the test as its source writes it"
            )),
            Origin::AddedAt(commit) => {
                let run = runs.iter().find(|run| run.commit == *commit);
                let short = run.map_or_else(
                    || commit.as_str().chars().take(7).collect(),
                    |run| run.short.clone(),
                );
                match run.and_then(|run| is_red(&test.test, &run.output)) {
                    Some(true) => red += 1,
                    Some(false) => problems.push(format!(
                        "{head} passed at {short}, the commit that added it; commit the test failing before its code"
                    )),
                    None => problems.push(format!(
                        "{head} did not fail at {short}, the commit that added it (a build error is not red); in that commit give the code under test a stub, so that the test compiles and fails"
                    )),
                }
            }
        }
    }
    if problems.is_empty() {
        Ok(Tally {
            red,
            older,
            named: named.len(),
        })
    } else {
        Err(problems)
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn commit(index: usize) -> Oid {
        Oid::parse(&format!("{index:040x}")).expect("40 hex digits")
    }

    fn abbreviated(index: usize) -> String {
        commit(index).as_str().chars().take(7).collect()
    }

    fn named(n: u64, line: Option<&str>, name: &str, origin: Origin) -> Named {
        Named {
            item: QualifiedDoneWhen::parse(&format!("demo:DW{n}")).expect("a qualified id"),
            text: line.map(str::to_owned),
            test: name.to_owned(),
            origin,
        }
    }

    fn drawn_origin(kind: u8, at: usize) -> Origin {
        match kind {
            0 => Origin::Older,
            1 => Origin::Unknown,
            _ => Origin::AddedAt(commit(at)),
        }
    }

    #[derive(Debug, Clone, Copy)]
    enum Printed {
        Failed,
        Passed,
        Both,
        Nothing,
    }

    fn printed() -> impl Strategy<Value = Printed> {
        prop_oneof![
            Just(Printed::Failed),
            Just(Printed::Passed),
            Just(Printed::Both),
            Just(Printed::Nothing),
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_failed_test_is_read_from_its_libtest_nextest_or_tap_line_and_from_no_other_line(
            a in "[a-z][a-z0-9_:]{0,10}",
            b in "[a-z][a-z0-9_:]{0,10}",
            c in "[a-z][a-z0-9_]{0,10}",
            d in "[a-z][a-z ]{0,9}",
            e in "[a-z][a-z0-9_]{0,10}",
            lead in " {0,4}",
            skip in "(skip|SKIP|Skip|todo|TODO|ToDo)",
        ) {
            let d = d.trim().to_owned();
            let output = format!(
                "{lead}test {a} ... FAILED\n        FAIL [   0.010s] shipit {b}\n{lead}not ok 3 {c}\nnot ok 4 - {d}\n\
                 test {e} ... ok\nok 5 {e}\nPASS [ 0.1s] x {e}\ntest {e} ... ignored\n\
                 not ok 6 {e} # {skip} why\nnot ok 7 - {e} # {skip}\nnot ok x7 {e}\ntest result: FAILED. 0 passed\n"
            );
            let expected: BTreeSet<String> = [a, b, c, d].into_iter().collect();
            prop_assert_eq!(failed_tests(&output), expected);
        }

        #[test]
        fn a_coverage_line_gives_the_command_it_wraps(
            path in "(|/nix/store/x/bin/)",
            lead in "[ ]{0,2}",
            gaps in proptest::collection::vec("[ \t]{1,3}", 3),
            command in "[a-z][a-z '-]{0,12}",
            other in "(cargo test|shipit coverage x|shipit lint -- x|xshipit coverage -- x)",
        ) {
            let line = format!(
                "{lead}{path}shipit{}coverage{}--{}{command}",
                gaps[0], gaps[1], gaps[2]
            );
            prop_assert_eq!(test_command(&line), Some(command.as_str()));
            prop_assert_eq!(test_command(&line).is_some(), is_coverage_line(&line));
            prop_assert_eq!(test_command(&other), None);
            prop_assert_eq!(
                test_command("shipit coverage -- env -u A bash -c 'cargo test'"),
                Some("env -u A bash -c 'cargo test'")
            );
            prop_assert_eq!(test_command("/nix/store/x/bin/shipit coverage -- bash suite"), Some("bash suite"));
            prop_assert_eq!(test_command("shipit coverage --\tbash suite"), Some("bash suite"));
        }

        #[test]
        fn the_searched_text_is_the_test_name_after_its_last_path_separator(
            parts in proptest::collection::vec("[a-z][a-z0-9_ -]{0,8}", 1..4),
        ) {
            let name = parts.join("::");
            prop_assert_eq!(searched(&name), parts[parts.len() - 1].as_str());
            prop_assert_eq!(searched("pure::red_green::tests::adds"), "adds");
            prop_assert_eq!(searched("red-green: a test"), "red-green: a test");
        }

        #[test]
        fn the_commit_that_added_a_test_is_the_first_that_raises_the_count_of_its_name(
            at_fork in 0u64..4,
            drops in proptest::collection::vec(0u64..2, 0..4),
            rise in 1u64..3,
            tail in proptest::collection::vec(0u64..5, 0..3),
        ) {
            let mut before = at_fork;
            let mut flat = Vec::new();
            for (index, drop) in drops.iter().enumerate() {
                before = before.saturating_sub(*drop);
                flat.push((commit(index), before, CommitKind::Plain));
            }
            let kept = if at_fork > 0 { Origin::Older } else { Origin::Unknown };
            prop_assert_eq!(origin(at_fork, &flat), kept);
            let mut counts = flat.clone();
            counts.push((commit(flat.len()), before + rise, CommitKind::Plain));
            for (offset, count) in tail.iter().enumerate() {
                counts.push((commit(flat.len() + 1 + offset), *count, CommitKind::Plain));
            }
            prop_assert_eq!(origin(at_fork, &counts), Origin::AddedAt(commit(flat.len())));

            let (c1, c2, c3) = (commit(1), commit(2), commit(3));
            prop_assert_eq!(
                origin(0, &[(c1.clone(), 0, CommitKind::Plain), (c2.clone(), 1, CommitKind::Plain), (c3.clone(), 2, CommitKind::Plain)]),
                Origin::AddedAt(c2.clone())
            );
            prop_assert_eq!(origin(1, &[(c1.clone(), 1, CommitKind::Plain), (c2.clone(), 2, CommitKind::Plain)]), Origin::AddedAt(c2.clone()));
            prop_assert_eq!(
                origin(1, &[(c1.clone(), 1, CommitKind::Plain), (c2, 0, CommitKind::Plain), (c3.clone(), 1, CommitKind::Plain)]),
                Origin::AddedAt(c3)
            );
            prop_assert_eq!(origin(2, &[(c1.clone(), 2, CommitKind::Plain)]), Origin::Older);
            prop_assert_eq!(origin(0, &[(c1, 0, CommitKind::Plain)]), Origin::Unknown);
            prop_assert_eq!(origin(0, &[]), Origin::Unknown);
        }

        #[test]
        fn a_merge_commit_moves_the_count_but_never_adds_a_test(
            at_fork in 0u64..3,
            drops in proptest::collection::vec(0u64..2, 0..3),
            rise in 0u64..3,
            tail in proptest::collection::vec(0u64..2, 0..3),
            added in any::<bool>(),
        ) {
            let mut before = at_fork;
            let mut counts = Vec::new();
            for drop in &drops {
                before = before.saturating_sub(*drop);
                counts.push((commit(counts.len()), before, CommitKind::Plain));
            }
            before += rise;
            counts.push((commit(counts.len()), before, CommitKind::Merge));
            for drop in &tail {
                before = before.saturating_sub(*drop);
                counts.push((commit(counts.len()), before, CommitKind::Plain));
            }
            if added {
                counts.push((commit(counts.len()), before + 1, CommitKind::Plain));
                prop_assert_eq!(origin(at_fork, &counts), Origin::AddedAt(commit(counts.len() - 1)));
            } else if at_fork == 0 && rise == 0 {
                prop_assert_eq!(origin(at_fork, &counts), Origin::Unknown);
            } else {
                prop_assert_eq!(origin(at_fork, &counts), Origin::Older);
            }
        }

        #[test]
        fn each_commit_runs_once_with_every_test_it_added(
            drawn in proptest::collection::vec((0u8..4, 0usize..3), 0..6),
            last in 0usize..3,
        ) {
            let tests: Vec<Named> = drawn
                .iter()
                .map(|(kind, at)| drawn_origin(*kind, *at))
                .chain([Origin::AddedAt(commit(last))])
                .enumerate()
                .map(|(index, origin)| named(2, None, &format!("t{index}"), origin))
                .collect();
            let groups = runs(&tests);
            let mut order: Vec<Oid> = Vec::new();
            for added in tests.iter().filter_map(|test| match &test.origin {
                Origin::AddedAt(at) => Some(at),
                Origin::Older | Origin::Unknown => None,
            }) {
                if !order.contains(added) {
                    order.push(added.clone());
                }
            }
            prop_assert_eq!(groups.iter().map(|(at, _)| at.clone()).collect::<Vec<_>>(), order);
            for (at, group) in &groups {
                let expected: Vec<&Named> = tests
                    .iter()
                    .filter(|test| test.origin == Origin::AddedAt(at.clone()))
                    .collect();
                prop_assert_eq!(group, &expected);
            }

            let (c1, c2) = (commit(1), commit(2));
            let example = [
                named(2, None, "a", Origin::AddedAt(c1.clone())),
                named(2, None, "b", Origin::Older),
                named(3, None, "c", Origin::AddedAt(c1.clone())),
                named(3, None, "d", Origin::AddedAt(c2.clone())),
                named(3, None, "e", Origin::Unknown),
            ];
            let names: Vec<(Oid, Vec<&str>)> = runs(&example)
                .into_iter()
                .map(|(at, group)| (at, group.iter().map(|test| test.test.as_str()).collect()))
                .collect();
            prop_assert_eq!(names, vec![(c1, vec!["a", "c"]), (c2, vec!["d"])]);
        }

        #[test]
        fn a_named_test_is_red_only_when_it_failed_and_did_not_pass_at_the_commit_that_added_it(
            drawn in proptest::collection::vec(
                (
                    0u8..4,
                    0usize..3,
                    printed(),
                    1u64..5,
                    proptest::option::of("[a-z ]{0,6}[\\x01-\\x08\\x0e-\\x1f\\x7f]?"),
                    "[a-z][a-z0-9_]{0,6}[\\x01-\\x08\\x0e-\\x1f\\x7f]?",
                ),
                1..6,
            ),
            ran in proptest::collection::vec(any::<bool>(), 3),
        ) {
            let tests: Vec<Named> = drawn
                .iter()
                .enumerate()
                .map(|(index, (kind, at, _, n, text, base))| {
                    named(*n, text.as_deref(), &format!("{base}_{index}"), drawn_origin(*kind, *at))
                })
                .collect();
            let has_run = |at: usize| ran.get(at) == Some(&true);
            let red_runs: Vec<RedRun> = (0..3)
                .filter(|at| has_run(*at))
                .map(|at| {
                    let output: String = tests
                        .iter()
                        .zip(&drawn)
                        .filter(|(_, (kind, added, ..))| *kind >= 2 && *added == at)
                        .map(|(test, (_, _, shown, ..))| {
                            let name = &test.test;
                            match shown {
                                Printed::Failed => format!("test t::{name} ... FAILED\n"),
                                Printed::Passed => format!("test t::{name} ... ok\n"),
                                Printed::Both => {
                                    format!("test t::{name} ... FAILED\ntest t::{name} ... ok\n")
                                }
                                Printed::Nothing => String::new(),
                            }
                        })
                        .collect::<Vec<_>>()
                        .concat();
                    RedRun { commit: commit(at), short: format!("r{at}"), output }
                })
                .collect();

            let mut problems = Vec::new();
            let mut red = 0;
            let mut older = Vec::new();
            for (test, (_, at, shown, ..)) in tests.iter().zip(&drawn) {
                let text = test
                    .text
                    .as_deref()
                    .map(|text| format!(" \"{}\"", plain(text)))
                    .unwrap_or_default();
                let head = format!("red-green: {}{text}: {}", test.item, plain(&test.test));
                match &test.origin {
                    Origin::Older => older.push(test.test.clone()),
                    Origin::Unknown => problems.push(format!(
                        "{head}: no commit of the slice adds this name to a file outside .shipit/coverage/, so the commit that added it is unknown; name the test as its source writes it"
                    )),
                    Origin::AddedAt(_) => {
                        let (short, shown) = if has_run(*at) {
                            (format!("r{at}"), *shown)
                        } else {
                            (abbreviated(*at), Printed::Nothing)
                        };
                        match shown {
                            Printed::Passed | Printed::Both => problems.push(format!(
                                "{head} passed at {short}, the commit that added it; commit the test failing before its code"
                            )),
                            Printed::Failed => red += 1,
                            Printed::Nothing => problems.push(format!(
                                "{head} did not fail at {short}, the commit that added it (a build error is not red); in that commit give the code under test a stub, so that the test compiles and fails"
                            )),
                        }
                    }
                }
            }
            let got = verdict(&tests, &red_runs);
            let lines = match &got {
                Ok(tally) => tally.lines("demo/beta"),
                Err(found) => found.clone(),
            };
            prop_assert!(lines.iter().all(|line| !line.chars().any(char::is_control)));
            if problems.is_empty() {
                let mut expected_lines = vec![format!(
                    "red-green demo/beta: {red} of {} named tests failed at the commit that added them; {} older than the slice",
                    tests.len(),
                    older.len()
                )];
                if !older.is_empty() {
                    expected_lines.push(format!(
                        "red-green demo/beta: older than the slice, not run: {}",
                        comma_list(older.iter().map(|name| plain(name)))
                    ));
                }
                prop_assert_eq!(got, Ok(Tally { red, older, named: tests.len() }));
                prop_assert_eq!(lines, expected_lines);
            } else {
                prop_assert_eq!(got, Err(problems));
            }

            let a = [named(2, None, "a", Origin::AddedAt(commit(1)))];
            let run = |output: &str| {
                [RedRun { commit: commit(1), short: "abc1234".to_owned(), output: output.to_owned() }]
            };
            prop_assert_eq!(
                verdict(&a, &run("test t::a ... ok")),
                Err(vec!["red-green: demo:DW2: a passed at abc1234, the commit that added it; commit the test failing before its code".to_owned()])
            );
            let tally = verdict(&a, &run("test t::a ... FAILED"));
            prop_assert_eq!(&tally, &Ok(Tally { red: 1, older: Vec::new(), named: 1 }));
            prop_assert_eq!(
                tally.map(|tally| tally.lines("demo/beta")),
                Ok(vec!["red-green demo/beta: 1 of 1 named tests failed at the commit that added them; 0 older than the slice".to_owned()])
            );
        }
    }
}
