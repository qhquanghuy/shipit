use crate::pure::finding::ResultKind;
use crate::pure::template::{Check, Contradiction, Embedded, Outcome, Spec};
use crate::pure::text::comma_list;

const ANSWER: Check = Check::Answer(&["none found: ", "concern: ", "not relevant: "]);

// The claims every review and report ends with: what ran, what was reasoned, what could not be
// checked. Each may be the single item `none`; only Verified must name the command or test, in a
// code span.
const VERIFIED: (&str, Check) = ("Verified", Check::CodeSpan);
const INFERRED: (&str, Check) = ("Inferred", Check::Item);
const UNVERIFIABLE: (&str, Check) = ("Unverifiable", Check::Item);
const CLAIMS_LAST: &[&str] = &["Verified", "Inferred", "Unverifiable"];

const TEACH_BACK: (&str, Check) = (
    "Teach-back",
    Check::Answer(&["[matches] ", "[wrong] ", "[unclear] "]),
);
const READING_PATH: (&str, Check) = ("Reading path", Check::Place);
const LOOK_HERE: (&str, Check) = ("Look here", Check::Place);
// A group of files on no path says how much care it needs.
const OTHER_FILES: (&str, Check) = (
    "Other files",
    Check::Contains(&["risk: high", "risk: medium", "risk: low"]),
);

// A concern is a finding in waiting: an approval that holds one says two things, even when a
// non-blocking finding names it, so it is approve-after-fixes.
const CONCERN_CORRECTNESS: Contradiction = Contradiction {
    outcome: "approve",
    part: "Correctness",
    start: "concern: ",
};
const CONCERN_SECURITY: Contradiction = Contradiction {
    outcome: "approve",
    part: "Security",
    start: "concern: ",
};
const CONCERN_PERFORMANCE: Contradiction = Contradiction {
    outcome: "approve",
    part: "Performance",
    start: "concern: ",
};

// Sorted by kind; the blank forms are data/templates/<kind>.md.
pub(crate) const KINDS: &[Spec] = &[
    Spec {
        kind: "build-plan",
        outcomes: &[Outcome {
            name: "ready-for-review",
            parts: &[
                "Goal",
                "Architecture",
                "Files",
                "Global constraints",
                "Done-when coverage",
                "Review focus",
                "Steps",
                "Needs from other slices",
                "Decisions for the owner",
            ],
        }],
        flows: &[],
        last: &[],
        checks: &[],
        findings: None,
        none_allowed: &[],
        embedded: Embedded::BuildPlan,
        contradicts: &[],
    },
    Spec {
        kind: "informed-review",
        outcomes: &[
            Outcome {
                name: "approve",
                parts: &[
                    "Summary",
                    "Teach-back",
                    "Reading path",
                    "Other files",
                    "Look here",
                    "Simple code",
                    "Correctness",
                    "Security",
                    "Performance",
                    "Verified",
                    "Inferred",
                    "Unverifiable",
                ],
            },
            Outcome {
                name: "approve-after-fixes",
                parts: &[
                    "Summary",
                    "Teach-back",
                    "Reading path",
                    "Other files",
                    "Look here",
                    "Simple code",
                    "Correctness",
                    "Security",
                    "Performance",
                    "Findings",
                    "Verified",
                    "Inferred",
                    "Unverifiable",
                ],
            },
            Outcome {
                name: "rework",
                parts: &[
                    "Summary",
                    "Teach-back",
                    "Reading path",
                    "Other files",
                    "Look here",
                    "Simple code",
                    "Correctness",
                    "Security",
                    "Performance",
                    "Findings",
                    "Verified",
                    "Inferred",
                    "Unverifiable",
                ],
            },
        ],
        flows: &["Reading path"],
        last: CLAIMS_LAST,
        checks: &[
            TEACH_BACK,
            READING_PATH,
            OTHER_FILES,
            LOOK_HERE,
            ("Correctness", ANSWER),
            ("Security", ANSWER),
            ("Performance", ANSWER),
            VERIFIED,
            INFERRED,
            UNVERIFIABLE,
        ],
        findings: Some(("Findings", ResultKind::Review)),
        none_allowed: &[
            "Reading path",
            "Other files",
            "Verified",
            "Inferred",
            "Unverifiable",
        ],
        embedded: Embedded::Nothing,
        contradicts: &[CONCERN_CORRECTNESS, CONCERN_SECURITY, CONCERN_PERFORMANCE],
    },
    Spec {
        kind: "plan-review",
        outcomes: &[
            Outcome {
                name: "approve",
                parts: &[
                    "Summary",
                    "Done-when",
                    "Verified",
                    "Inferred",
                    "Unverifiable",
                ],
            },
            Outcome {
                name: "approve-after-fixes",
                parts: &[
                    "Summary",
                    "Done-when",
                    "Findings",
                    "Verified",
                    "Inferred",
                    "Unverifiable",
                ],
            },
            Outcome {
                name: "rework",
                parts: &[
                    "Summary",
                    "Done-when",
                    "Findings",
                    "Verified",
                    "Inferred",
                    "Unverifiable",
                ],
            },
        ],
        flows: &[],
        last: CLAIMS_LAST,
        checks: &[
            (
                "Done-when",
                Check::AnswerForDoneWhen(&["[covered] ", "[gap] "]),
            ),
            VERIFIED,
            INFERRED,
            UNVERIFIABLE,
        ],
        findings: Some(("Findings", ResultKind::Review)),
        none_allowed: &["Verified", "Inferred", "Unverifiable"],
        embedded: Embedded::Nothing,
        contradicts: &[Contradiction {
            outcome: "approve",
            part: "Done-when",
            start: "[gap] ",
        }],
    },
    Spec {
        kind: "review",
        outcomes: &[
            Outcome {
                name: "approve",
                parts: &[
                    "Summary",
                    "Claim",
                    "Teach-back",
                    "Reading path",
                    "Other files",
                    "Look here",
                    "Correctness",
                    "Security",
                    "Performance",
                    "Skipped",
                    "Verified",
                    "Inferred",
                    "Unverifiable",
                ],
            },
            Outcome {
                name: "approve-after-fixes",
                parts: &[
                    "Summary",
                    "Claim",
                    "Teach-back",
                    "Reading path",
                    "Other files",
                    "Look here",
                    "Findings",
                    "Correctness",
                    "Security",
                    "Performance",
                    "Skipped",
                    "Verified",
                    "Inferred",
                    "Unverifiable",
                ],
            },
            Outcome {
                name: "rework",
                parts: &[
                    "Summary",
                    "Claim",
                    "Teach-back",
                    "Reading path",
                    "Other files",
                    "Look here",
                    "Findings",
                    "Correctness",
                    "Security",
                    "Performance",
                    "Skipped",
                    "Verified",
                    "Inferred",
                    "Unverifiable",
                ],
            },
        ],
        flows: &["Reading path"],
        last: CLAIMS_LAST,
        checks: &[
            TEACH_BACK,
            READING_PATH,
            OTHER_FILES,
            LOOK_HERE,
            ("Correctness", ANSWER),
            ("Security", ANSWER),
            ("Performance", ANSWER),
            ("Skipped", Check::Item),
            VERIFIED,
            INFERRED,
            UNVERIFIABLE,
        ],
        findings: Some(("Findings", ResultKind::Review)),
        none_allowed: &[
            "Reading path",
            "Other files",
            "Skipped",
            "Verified",
            "Inferred",
            "Unverifiable",
        ],
        embedded: Embedded::Nothing,
        contradicts: &[CONCERN_CORRECTNESS, CONCERN_SECURITY, CONCERN_PERFORMANCE],
    },
    Spec {
        kind: "roadmap",
        outcomes: &[Outcome {
            name: "ready-for-review",
            parts: &[
                "Goal",
                "Slices",
                "Shared contracts",
                "Owner decisions",
                "Risks",
            ],
        }],
        flows: &[],
        last: &[],
        checks: &[
            (
                "Shared contracts",
                Check::NamesElement(&["lands first in slice "]),
            ),
            ("Owner decisions", Check::NamesElement(&["before slice "])),
            (
                "Risks",
                Check::NamesElement(&["settled by slice ", "settled by spike "]),
            ),
        ],
        findings: None,
        none_allowed: &["Shared contracts", "Owner decisions", "Risks"],
        embedded: Embedded::Roadmap,
        contradicts: &[],
    },
    Spec {
        kind: "second-opinion",
        outcomes: &[
            Outcome {
                name: "approve",
                parts: &[
                    "Summary",
                    "Correctness",
                    "Security",
                    "Performance",
                    "Verified",
                    "Inferred",
                    "Unverifiable",
                ],
            },
            Outcome {
                name: "approve-after-fixes",
                parts: &[
                    "Summary",
                    "Correctness",
                    "Security",
                    "Performance",
                    "Findings",
                    "Verified",
                    "Inferred",
                    "Unverifiable",
                ],
            },
            Outcome {
                name: "rework",
                parts: &[
                    "Summary",
                    "Correctness",
                    "Security",
                    "Performance",
                    "Findings",
                    "Verified",
                    "Inferred",
                    "Unverifiable",
                ],
            },
        ],
        flows: &[],
        last: CLAIMS_LAST,
        checks: &[
            ("Correctness", ANSWER),
            ("Security", ANSWER),
            ("Performance", ANSWER),
            VERIFIED,
            INFERRED,
            UNVERIFIABLE,
        ],
        findings: Some(("Findings", ResultKind::Review)),
        none_allowed: &["Verified", "Inferred", "Unverifiable"],
        embedded: Embedded::Nothing,
        contradicts: &[CONCERN_CORRECTNESS, CONCERN_SECURITY, CONCERN_PERFORMANCE],
    },
    Spec {
        kind: "test-drive",
        outcomes: &[
            Outcome {
                name: "pass",
                parts: &[
                    "Done-when",
                    "Exploration",
                    "Verified",
                    "Inferred",
                    "Unverifiable",
                ],
            },
            Outcome {
                name: "findings",
                parts: &[
                    "Done-when",
                    "Exploration",
                    "Findings",
                    "Verified",
                    "Inferred",
                    "Unverifiable",
                ],
            },
        ],
        flows: &[],
        last: CLAIMS_LAST,
        checks: &[
            ("Done-when", Check::Answer(&["[pass] ", "[fail] "])),
            VERIFIED,
            INFERRED,
            UNVERIFIABLE,
        ],
        findings: Some(("Findings", ResultKind::TestDrive)),
        none_allowed: &["Verified", "Inferred", "Unverifiable"],
        embedded: Embedded::Nothing,
        contradicts: &[Contradiction {
            outcome: "pass",
            part: "Done-when",
            start: "[fail] ",
        }],
    },
];

pub(crate) fn kind(name: &str) -> Option<&'static Spec> {
    KINDS.iter().find(|spec| spec.kind == name)
}

pub(crate) fn kind_names() -> String {
    comma_list(KINDS.iter().map(|spec| spec.kind))
}

pub(crate) fn form(name: &str) -> Option<&'static str> {
    let key = format!("templates/{name}.md");
    crate::DATA
        .iter()
        .find(|(path, _)| *path == key)
        .map(|(_, text)| *text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pure::markdown::lines;
    use crate::pure::template::{header, parts};

    #[test]
    fn the_kinds_are_sorted_and_the_forms_are_exactly_the_kinds() {
        let names: Vec<&str> = KINDS.iter().map(|spec| spec.kind).collect();
        let mut sorted = names.clone();
        sorted.sort_unstable();
        assert_eq!(names, sorted);
        let forms: Vec<&str> = crate::DATA
            .iter()
            .filter_map(|(path, _)| path.strip_prefix("templates/")?.strip_suffix(".md"))
            .collect();
        assert_eq!(forms, names);
    }

    #[test]
    fn every_form_agrees_with_its_spec() {
        for spec in KINDS {
            let text = form(spec.kind).expect("a form for every kind");
            let head = header(spec.kind, text).expect("the form's header is valid");
            assert_eq!(head.kind, spec.kind);
            let listed: Vec<&str> = head.outcome.split(" | ").collect();
            let wanted: Vec<&str> = spec.outcomes.iter().map(|outcome| outcome.name).collect();
            assert_eq!(listed, wanted, "{}", spec.kind);
            let found = parts(spec, lines(text).expect("closed fences"));
            for name in spec.part_names() {
                assert!(
                    found.iter().any(|part| part.name == name),
                    "{}: no marker for {name}",
                    spec.kind
                );
            }
        }
    }
}
