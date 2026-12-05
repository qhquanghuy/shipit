use std::fmt;

use serde::{Serialize, Serializer};

use crate::pure::markdown::{Kind, Line, lines, section};
use crate::pure::messages::{GOAL_NONE, GOAL_PROBLEM, GOAL_TWICE, say};

const HEADING: &str = "## Done-when";
const AIM_HEADINGS: [&str; 2] = ["## The goal", "## Goal"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct DoneWhen(u64);

impl fmt::Display for DoneWhen {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DW{}", self.0)
    }
}

impl Serialize for DoneWhen {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub(crate) struct GoalName(String);

// Goals and slices share this one pattern; a slice name only adds a reserved word.
pub(crate) fn is_name(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(|first| first.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

impl GoalName {
    pub(crate) fn parse(text: &str) -> Option<Self> {
        is_name(text).then(|| Self(text.to_owned()))
    }
}

impl fmt::Display for GoalName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

// The form for views that span goals; inside one goal a plain `DW<n>` means its own.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct QualifiedDoneWhen {
    pub(crate) goal: GoalName,
    pub(crate) id: DoneWhen,
}

impl QualifiedDoneWhen {
    pub(crate) fn of(goal: &GoalName, id: DoneWhen) -> Self {
        Self {
            goal: goal.clone(),
            id,
        }
    }

    pub(crate) fn parse(text: &str) -> Option<Self> {
        let (goal, id) = text.split_once(':')?;
        Some(Self {
            goal: GoalName::parse(goal)?,
            id: parse_done_when(id)?,
        })
    }
}

impl fmt::Display for QualifiedDoneWhen {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.goal, self.id)
    }
}

impl Serialize for QualifiedDoneWhen {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

// No sign, no leading zero: "01" and "1" must not name the same item.
fn number(digits: &str) -> Option<u64> {
    let first = digits.chars().next()?;
    if first == '0' || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

pub(crate) fn parse_done_when(text: &str) -> Option<DoneWhen> {
    number(text.strip_prefix("DW")?).map(DoneWhen)
}

fn item(line: &str) -> Option<DoneWhen> {
    let (digits, _text) = line.split_once(". ")?;
    number(digits).map(DoneWhen)
}

// An item's words run over the prose lines that follow it, at any indent, to a blank line, the
// next item or a fence; every run of whitespace is one space.
pub(crate) fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

// A goal that cannot be read with certainty is an error: a dropped item would pass `DW3: no slice`.
pub(crate) fn goal_item_texts(text: &str) -> Result<Vec<(DoneWhen, String)>, String> {
    let problem = |why: String| say(GOAL_PROBLEM, &[("why", &why)]);
    let all = lines(text).map_err(problem)?;
    let under = section(&all, HEADING).map_err(problem)?;
    let mut items: Vec<(DoneWhen, String)> = Vec::new();
    let mut running = false;
    for line in under {
        if !matches!(line.kind, Kind::Prose) {
            running = false;
        } else if let Some(found) = item(line.text) {
            if items.iter().any(|(id, _)| *id == found) {
                return Err(say(GOAL_TWICE, &[("n", &found.0)]));
            }
            let words = line.text.split_once(". ").map_or("", |(_, rest)| rest);
            items.push((found, collapse(words)));
            running = true;
        } else if line.text.trim().is_empty() {
            running = false;
        } else if running && let Some((_, words)) = items.last_mut() {
            let more = collapse(line.text);
            if !words.is_empty() {
                words.push(' ');
            }
            words.push_str(&more);
        }
    }
    if items.is_empty() {
        Err(GOAL_NONE.to_owned())
    } else {
        Ok(items)
    }
}

fn first_paragraph(under: &[Line<'_>]) -> Option<String> {
    let prose = |line: &&Line<'_>| matches!(line.kind, Kind::Prose) && !line.text.trim().is_empty();
    let words: Vec<&str> = under
        .iter()
        .skip_while(|line| !prose(line))
        .take_while(prose)
        .map(|line| line.text)
        .collect();
    (!words.is_empty()).then(|| collapse(&words.join(" ")))
}

// Goal v1 has `## Goal` and no `## The goal`; a goal that cannot be read has no aim, and
// `goal_item_texts` has already refused it.
pub(crate) fn goal_aim(text: &str) -> Option<String> {
    let all = lines(text).ok()?;
    AIM_HEADINGS.iter().find_map(|heading| {
        let under = section(&all, heading).ok()?;
        first_paragraph(under)
    })
}

pub(crate) fn goal_items(text: &str) -> Result<Vec<DoneWhen>, String> {
    goal_item_texts(text).map(|items| items.into_iter().map(|(id, _)| id).collect())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::fmt::Write as _;

    use proptest::prelude::*;

    use super::*;

    fn distinct_numbers() -> impl Strategy<Value = Vec<u64>> {
        proptest::collection::btree_set(1_u64..1000, 1..8)
            .prop_map(|numbers| numbers.into_iter().collect::<Vec<_>>())
            .prop_shuffle()
    }

    // Inside a longer fence, a shorter fence line is only text.
    fn fence_with(numbers: &[u64], len: usize) -> String {
        let mut text = format!("{}\n", "`".repeat(len));
        for n in numbers {
            writeln!(text, "{n}. inside").ok();
        }
        writeln!(text, "{}", "`".repeat(len - 1)).ok();
        writeln!(text, "{}", "`".repeat(len)).ok();
        text
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn items_are_read_only_under_done_when(
            numbers in distinct_numbers(),
            noise in proptest::collection::vec(1_u64..1000, 0..4),
            len in 4_usize..8,
        ) {
            let mut text = format!("# Goal\n\n1. before the heading\n{HEADING}\n\n");
            for n in &numbers {
                writeln!(text, "{n}. item").ok();
                text.push_str(&fence_with(&noise, len));
            }
            text.push_str("## Next\n\n");
            text.push_str(&fence_with(&noise, len));
            text.push_str("1. after the section\n");
            let wanted: Vec<DoneWhen> = numbers.iter().copied().map(DoneWhen).collect();
            prop_assert_eq!(goal_items(&text), Ok(wanted));
        }

        #[test]
        fn an_item_reads_its_words_across_lines(
            words in proptest::collection::vec("[a-z]{1,6}", 1..8),
            breaks in proptest::collection::vec(0_u8..3, 8),
            direct in any::<bool>(),
        ) {
            let mut item_text = String::new();
            for (word, space) in words.iter().zip(&breaks) {
                item_text.push_str(word);
                item_text.push_str(match space {
                    0 => " ",
                    1 => "\n",
                    _ => "\n   ",
                });
            }
            let item_text = item_text.trim_end();
            let between = if direct { "\n" } else { "\n\nstray words\n" };
            let text = format!(
                "{HEADING}\n\n1. {item_text}{between}2. second\n```\nfenced words\n```\n"
            );
            prop_assert_eq!(
                goal_item_texts(&text),
                Ok(vec![
                    (DoneWhen(1), words.join(" ")),
                    (DoneWhen(2), "second".to_owned()),
                ])
            );
        }

        #[test]
        fn a_done_when_heading_inside_a_fenced_example_is_not_the_section(
            numbers in distinct_numbers(),
            fake in distinct_numbers(),
            len in 3_usize..8,
        ) {
            let mut text = format!("{}markdown\n{HEADING}\n\n", "`".repeat(len));
            for n in &fake {
                writeln!(text, "{n}. an example").ok();
            }
            writeln!(text, "{}", "`".repeat(len)).ok();
            writeln!(text, "{HEADING}").ok();
            for n in &numbers {
                writeln!(text, "{n}. real").ok();
            }
            let wanted: Vec<DoneWhen> = numbers.iter().copied().map(DoneWhen).collect();
            prop_assert_eq!(goal_items(&text), Ok(wanted));
        }

        #[test]
        fn a_fence_that_never_closes_is_an_error_wherever_it_is(
            numbers in distinct_numbers(),
            len in 3_usize..8,
            before in any::<bool>(),
        ) {
            let items = numbers.iter().fold(String::new(), |mut all, n| {
                writeln!(all, "{n}. item").ok();
                all
            });
            let open = format!("{}\n", "`".repeat(len));
            let text = if before {
                format!("{open}{HEADING}\n{items}")
            } else {
                format!("{HEADING}\n{items}{open}9999. lost\n")
            };
            let line = if before { 1 } else { numbers.len() + 2 };
            prop_assert_eq!(
                goal_items(&text),
                Err(format!("goal: a fence opened at line {line} is never closed"))
            );
        }

        #[test]
        fn done_when_prints_and_serializes_as_dw_n(n in 1_u64..u64::MAX, m in 1_u64..u64::MAX) {
            let id = format!("DW{n}");
            prop_assert_eq!(parse_done_when(&id), Some(DoneWhen(n)));
            prop_assert_eq!(DoneWhen(n).to_string(), id.clone());
            prop_assert_eq!(serde_json::to_string(&DoneWhen(n)).ok(), Some(format!("\"{id}\"")));
            prop_assert_eq!(DoneWhen(n) < DoneWhen(m), n < m);
            let map = BTreeMap::from([(DoneWhen(n.min(m)), 0_u8)]);
            prop_assert_eq!(
                serde_json::to_string(&map).ok(),
                Some(format!("{{\"DW{}\":0}}", n.min(m)))
            );
        }

        #[test]
        fn ids_outside_the_pattern_are_refused(n in 1_u64..1000, junk in "[a-z]{1,3}") {
            for text in [
                format!("dw{n}"),
                format!("DW0{n}"),
                format!("DW{n}{junk}"),
                format!("DW-{n}"),
                format!(" DW{n}"),
                "DW".to_owned(),
                "DW0".to_owned(),
                "DW99999999999999999999999".to_owned(),
            ] {
                prop_assert_eq!(parse_done_when(&text), None, "{}", text);
            }
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn goal_names_and_qualified_ids_round_trip(
            goal in "[a-z][a-z0-9-]{0,8}",
            n in 1_u64..u64::MAX,
            bad in "[^a-z0-9:-]",
            digit_first in "[0-9-][a-z0-9-]{0,5}",
        ) {
            let text = format!("{goal}:DW{n}");
            let parsed = QualifiedDoneWhen::parse(&text).expect("a qualified id");
            prop_assert_eq!(parsed.to_string(), text.clone());
            prop_assert_eq!(parsed.goal.to_string(), goal.clone());
            prop_assert_eq!(
                serde_json::to_string(&parsed).ok(),
                Some(format!("\"{text}\""))
            );
            prop_assert_eq!(
                QualifiedDoneWhen::of(&GoalName::parse(&goal).expect("a goal"), DoneWhen(n)),
                parsed
            );
            for refused in [
                format!("{goal}{bad}DW{n}"),
                format!("{bad}{goal}:DW{n}"),
                format!("{digit_first}:DW{n}"),
                format!("{goal}:{n}"),
                format!("{goal}:DW0"),
                format!(":DW{n}"),
                format!("{goal}:{goal}:DW{n}"),
                format!("DW{n}"),
            ] {
                prop_assert_eq!(QualifiedDoneWhen::parse(&refused), None, "{}", refused);
            }
            prop_assert_eq!(GoalName::parse(&format!("{goal}{bad}")), None);
            prop_assert_eq!(GoalName::parse(&digit_first), None);
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn the_aim_is_the_first_paragraph_under_the_goal_heading(
            words in proptest::collection::vec("[a-z]{1,6}", 1..8),
            breaks in proptest::collection::vec(0_u8..3, 8),
            pick in 0_u8..5,
            blanks in 0_usize..3,
            fenced in any::<bool>(),
        ) {
            let mut paragraph = String::new();
            for (word, space) in words.iter().zip(&breaks) {
                paragraph.push_str(word);
                paragraph.push_str(match space {
                    0 => " ",
                    1 => "\n",
                    _ => "\n   ",
                });
            }
            let paragraph = paragraph.trim_end();
            let fence = if fenced { "```\nfenced words\n```\n" } else { "" };
            let body = format!("{}{fence}{paragraph}\n\nmore words\n", "\n".repeat(blanks));
            let text = match pick {
                0 => format!("# Title\n\n## The goal\n{body}"),
                1 => format!("# Title\n\n## Goal\n{body}"),
                2 => format!("## The goal\n{body}\n## Goal\nother words\n"),
                3 => format!("## The goal\n\n## Goal\n{body}"),
                _ => format!("# Title\n\n{paragraph}\n"),
            };
            let wanted = (pick < 4).then(|| words.join(" "));
            prop_assert_eq!(goal_aim(&text), wanted);
        }
    }

    #[test]
    fn a_comment_above_the_heading_cannot_hide_an_item() {
        let text = "<!--\n## Done-when\n1. a\n2. b\n-->\n## Done-when \n1. a\n2. b\n3. c\n";
        assert_eq!(
            goal_items(text),
            Err("goal: raw HTML opens at line 1, which hides text from the reader".to_owned())
        );
    }

    #[test]
    fn a_repeated_number_is_refused() {
        let text = format!("{HEADING}\n\n1. a\n2. b\n1. c\n2. d\n");
        assert_eq!(
            goal_items(&text),
            Err("goal: DW1 is numbered twice".to_owned())
        );
    }

    #[test]
    fn no_numbered_items_are_refused() {
        let text = format!("{HEADING}\n\n- a bullet\n## Next\n1. elsewhere\n");
        let message = Err("goal: no numbered items under \"## Done-when\"".to_owned());
        assert_eq!(goal_items(&text), message);
        assert_eq!(goal_items("1. no heading\n"), message);
    }
}
