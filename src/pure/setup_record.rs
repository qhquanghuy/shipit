use serde::{Deserialize, Serialize};

use crate::pure::goal::GoalName;
use crate::pure::receipt::{Oid, SetupUsed};
use crate::pure::roadmap::SliceName;

pub(crate) const RECORD_LABEL: &str = ".git/shipit/setup-changes.jsonl";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChangedBy {
    Init,
    Put,
    // Seen by a put: the file was changed since the newest recorded change.
    Hand,
}

impl ChangedBy {
    const fn word(self) -> &'static str {
        match self {
            Self::Init => "init --private",
            Self::Put => "store put setup",
            Self::Hand => "by hand",
        }
    }

    fn parse(word: &str) -> Option<Self> {
        [Self::Init, Self::Put, Self::Hand]
            .into_iter()
            .find(|by| by.word() == word)
    }
}

// One change of the private setup. `during` are the slices running when it was made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RecordedChange {
    pub(crate) by: ChangedBy,
    pub(crate) fields: Vec<String>,
    pub(crate) during: Vec<(GoalName, SliceName)>,
    pub(crate) hash: Oid,
    pub(crate) time: String,
}

#[derive(Serialize)]
struct LineOut<'a> {
    by: &'static str,
    fields: &'a [String],
    during: Vec<String>,
    hash: &'a Oid,
    time: &'a str,
    tool: &'a str,
}

#[derive(Deserialize)]
struct LineIn {
    by: String,
    fields: Vec<String>,
    during: Vec<String>,
    hash: String,
    time: String,
}

pub(crate) fn name_texts(slices: &[(GoalName, SliceName)]) -> Vec<String> {
    slices
        .iter()
        .map(|(goal, slice)| format!("{goal}/{slice}"))
        .collect()
}

pub(crate) fn slice_names(names: &[String]) -> Option<Vec<(GoalName, SliceName)>> {
    names
        .iter()
        .map(|name| {
            let (goal, slice) = name.split_once('/')?;
            Some((GoalName::parse(goal)?, SliceName::parse(slice)?))
        })
        .collect()
}

pub(crate) fn change_line(change: &RecordedChange, tool: &str) -> Result<String, String> {
    let line = LineOut {
        by: change.by.word(),
        fields: &change.fields,
        during: name_texts(&change.during),
        hash: &change.hash,
        time: &change.time,
        tool,
    };
    let mut text = serde_json::to_string(&line).map_err(|why| why.to_string())?;
    text.push('\n');
    Ok(text)
}

fn parsed(line: &str) -> Option<RecordedChange> {
    let line: LineIn = serde_json::from_str(line).ok()?;
    Some(RecordedChange {
        by: ChangedBy::parse(&line.by)?,
        fields: line.fields,
        during: slice_names(&line.during)?,
        hash: Oid::parse(&line.hash)?,
        time: line.time,
    })
}

// A last line with no newline that is no `what` was cut short, as in the logbook: the next
// append drops it.
pub(crate) fn read_lines<T>(
    text: &str,
    what: &str,
    parse: impl Fn(&str) -> Option<T>,
) -> Result<Vec<T>, String> {
    let mut found = Vec::new();
    for (at, line) in text.split_inclusive('\n').enumerate() {
        let Some(whole) = line.strip_suffix('\n') else {
            found.extend(parse(line));
            break;
        };
        found.push(parse(whole).ok_or_else(|| format!("line {} is not {what}", at + 1))?);
    }
    Ok(found)
}

pub(crate) fn read_changes(text: &str) -> Result<Vec<RecordedChange>, String> {
    read_lines(text, "a setup change", parsed)
}

// The private file has no history: bytes the newest line does not name were not written by
// ShipIt, so a put keeps them first. Named by their hash, so no copy replaces another.
pub(crate) fn kept_name(changes: &[RecordedChange], file: &Oid) -> Option<String> {
    changes
        .last()
        .is_none_or(|newest| newest.hash != *file)
        .then(|| format!("setup-by-hand-{file}.toml"))
}

pub(crate) fn fields_text(fields: &[String]) -> String {
    if fields.is_empty() {
        "its text only".to_owned()
    } else {
        fields.join(", ")
    }
}

// The setup in use, and its record once read: None with a committed setup.
#[derive(Debug)]
pub(crate) struct SetupNow {
    pub(crate) used: SetupUsed,
    pub(crate) record: Option<Result<Vec<RecordedChange>, String>>,
}

// The lines go into the pull request: none names a private path.
pub(crate) fn slice_lines(
    now: &SetupNow,
    (goal, slice): (&GoalName, &SliceName),
    running: bool,
) -> Vec<String> {
    let (SetupUsed::Private { setup: file }, Some(record)) = (&now.used, &now.record) else {
        return Vec::new();
    };
    let changes = match record {
        Ok(changes) => changes,
        Err(why) if running => return vec![format!("private setup changes not readable: {why}")],
        Err(_) => return Vec::new(),
    };
    let names = |change: &RecordedChange| {
        change
            .during
            .iter()
            .any(|(named_goal, named_slice)| named_goal == goal && named_slice == slice)
    };
    let mut lines = Vec::new();
    let made: Vec<&RecordedChange> = changes
        .iter()
        .filter(|change| match change.by {
            ChangedBy::Init | ChangedBy::Put => names(change),
            ChangedBy::Hand => false,
        })
        .collect();
    if !made.is_empty() {
        let mut fields: Vec<String> = Vec::new();
        for field in made.iter().flat_map(|change| &change.fields) {
            if !fields.contains(field) {
                fields.push(field.clone());
            }
        }
        lines.push(format!(
            "private setup changed during the slice: {}",
            fields_text(&fields)
        ));
    }
    // What changed by hand is never known, so the line stays after a later put.
    let by_hand = changes
        .iter()
        .any(|change| change.by == ChangedBy::Hand && names(change));
    let unrecorded = running && changes.last().is_some_and(|newest| newest.hash != *file);
    if by_hand || unrecorded {
        lines.push("private setup changed by hand, not recorded".to_owned());
    }
    lines
}

fn date(time: &str) -> &str {
    time.split_once('T').map_or(time, |(day, _)| day)
}

pub(crate) fn listed(changes: &[RecordedChange], now: &Oid) -> Vec<String> {
    let mut lines: Vec<String> = changes
        .iter()
        .map(|change| {
            let what = match change.by {
                ChangedBy::Init => "init --private".to_owned(),
                ChangedBy::Put => format!("store put setup: {}", fields_text(&change.fields)),
                ChangedBy::Hand => "changed by hand, seen by store put setup".to_owned(),
            };
            let during = if change.during.is_empty() {
                String::new()
            } else {
                let names: Vec<String> = change
                    .during
                    .iter()
                    .map(|(goal, slice)| format!("{goal}/{slice}"))
                    .collect();
                format!(" (during {})", names.join(", "))
            };
            format!("{} {what}{during}", date(&change.time))
        })
        .collect();
    if let Some(newest) = changes.last().filter(|newest| newest.hash != *now) {
        lines.push(format!(
            "changed by hand after {}, not recorded",
            date(&newest.time)
        ));
    }
    lines
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::Value;

    use super::*;
    use crate::pure::testing::oid;

    const TOOL: &str = "shipit 0.3.2";

    fn goal(text: &str) -> GoalName {
        GoalName::parse(text).expect("a goal name")
    }

    fn slice(text: &str) -> SliceName {
        SliceName::parse(text).expect("a slice name")
    }

    fn change(
        by: ChangedBy,
        fields: &[&str],
        during: &[(&str, &str)],
        (hash, day): (char, u8),
    ) -> RecordedChange {
        RecordedChange {
            by,
            fields: fields.iter().map(|field| (*field).to_owned()).collect(),
            during: during.iter().map(|(g, s)| (goal(g), slice(s))).collect(),
            hash: oid(hash),
            time: format!("2026-12-{day:02}T10:00:00Z"),
        }
    }

    fn a_change() -> impl Strategy<Value = RecordedChange> {
        let names = proptest::collection::vec(("[a-z][a-z0-9]{0,5}", "[a-z][a-z0-9]{0,5}"), 0..3);
        (
            proptest::sample::select(vec![ChangedBy::Init, ChangedBy::Put, ChangedBy::Hand]),
            proptest::sample::subsequence(
                vec![
                    "gate.max_files",
                    "gate.check",
                    "agents.roles",
                    "agents.order",
                ],
                0..=4,
            ),
            names.prop_filter_map("valid names", |names| {
                names
                    .iter()
                    .map(|(g, s)| Some((GoalName::parse(g)?, SliceName::parse(s)?)))
                    .collect::<Option<Vec<_>>>()
            }),
            proptest::sample::select(vec!['1', '2', '3']),
            10..29_u8,
        )
            .prop_map(|(by, fields, during, hash, day)| RecordedChange {
                by,
                fields: fields.into_iter().map(str::to_owned).collect(),
                during,
                hash: oid(hash),
                time: format!("2026-12-{day:02}T10:00:00Z"),
            })
    }

    fn written(changes: &[RecordedChange]) -> String {
        changes
            .iter()
            .map(|change| change_line(change, TOOL).expect("serializes"))
            .collect::<Vec<_>>()
            .concat()
    }

    // A line that is not a change: bad JSON, a key missing, an unknown `by`, a hash that is no oid.
    fn no_change() -> impl Strategy<Value = String> {
        let as_json = |change: &RecordedChange| -> Value {
            let line = change_line(change, TOOL).expect("serializes");
            serde_json::from_str(line.trim_end()).unwrap_or(Value::Null)
        };
        prop_oneof![
            "[a-z{}:,\\[\\] ]{0,20}".prop_filter("not JSON", |text| {
                serde_json::from_str::<Value>(text).is_err()
            }),
            (
                a_change(),
                proptest::sample::select(vec!["by", "fields", "during", "hash", "time"])
            )
                .prop_map(move |(change, key)| {
                    let mut doc = as_json(&change);
                    if let Some(map) = doc.as_object_mut() {
                        map.remove(key);
                    }
                    doc.to_string()
                }),
            (a_change(), "[a-z ]{0,12}")
                .prop_filter("an unknown by", |(_, by)| {
                    !["init --private", "store put setup", "by hand"].contains(&by.as_str())
                })
                .prop_map(move |(change, by)| {
                    let mut doc = as_json(&change);
                    doc["by"] = Value::String(by);
                    doc.to_string()
                }),
            (a_change(), "[0-9a-z]{0,39}").prop_map(move |(change, hash)| {
                let mut doc = as_json(&change);
                doc["hash"] = Value::String(hash);
                doc.to_string()
            }),
        ]
    }

    fn date(change: &RecordedChange) -> &str {
        change.time.split_once('T').map_or("", |(day, _)| day)
    }

    fn slices(change: &RecordedChange) -> String {
        if change.during.is_empty() {
            return String::new();
        }
        let names: Vec<String> = change
            .during
            .iter()
            .map(|(goal, slice)| format!("{goal}/{slice}"))
            .collect();
        format!(" (during {})", names.join(", "))
    }

    fn known_slices() -> Vec<(GoalName, SliceName)> {
        vec![
            (goal("demo"), slice("beta")),
            (goal("demo"), slice("alpha")),
            (goal("other"), slice("beta")),
        ]
    }

    // A change that names some of three slices, so a slice is often named.
    fn a_named_change() -> impl Strategy<Value = RecordedChange> {
        (
            a_change(),
            proptest::sample::subsequence(known_slices(), 0..=3),
        )
            .prop_map(|(change, during)| RecordedChange { during, ..change })
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_slice_shows_the_changes_made_while_it_ran_and_a_change_by_hand(
            changes in proptest::collection::vec(a_named_change(), 0..6),
            (goal_name, slice_name) in proptest::sample::select(known_slices()),
            running: bool,
            same: bool,
            readable: bool,
            committed: bool,
        ) {
            let file = match (same, changes.last()) {
                (true, Some(newest)) => newest.hash.clone(),
                (true | false, Some(_) | None) => oid('9'),
            };
            let now = SetupNow {
                used: if committed { SetupUsed::Committed } else { SetupUsed::Private { setup: file.clone() } },
                record: (!committed).then(|| {
                    if readable { Ok(changes.clone()) } else { Err("line 3 is not a setup change".to_owned()) }
                }),
            };
            let named = |change: &&RecordedChange| change.during.contains(&(goal_name.clone(), slice_name.clone()));
            let made: Vec<&RecordedChange> = changes
                .iter()
                .filter(|change| matches!(change.by, ChangedBy::Init | ChangedBy::Put))
                .filter(named)
                .collect();
            let mut fields: Vec<String> = Vec::new();
            for field in made.iter().flat_map(|change| &change.fields) {
                if !fields.contains(field) {
                    fields.push(field.clone());
                }
            }
            let mut expected = Vec::new();
            if !made.is_empty() {
                let listed = if fields.is_empty() { "its text only".to_owned() } else { fields.join(", ") };
                expected.push(format!("private setup changed during the slice: {listed}"));
            }
            let hand = changes.iter().filter(|change| change.by == ChangedBy::Hand).any(|change| named(&change));
            let unrecorded = running && changes.last().is_some_and(|newest| newest.hash != file);
            if hand || unrecorded {
                expected.push("private setup changed by hand, not recorded".to_owned());
            }
            if !readable {
                expected = if running {
                    vec!["private setup changes not readable: line 3 is not a setup change".to_owned()]
                } else {
                    Vec::new()
                };
            }
            if committed {
                expected = Vec::new();
            }
            prop_assert_eq!(slice_lines(&now, (&goal_name, &slice_name), running), expected);
            let example = SetupNow {
                used: SetupUsed::Private { setup: oid('3') },
                record: Some(Ok(vec![
                    change(ChangedBy::Put, &["gate.max_files"], &[("demo", "beta")], ('1', 20)),
                    change(ChangedBy::Put, &["agents.roles"], &[("demo", "alpha")], ('2', 21)),
                    change(ChangedBy::Put, &["gate.check", "gate.max_files"], &[("demo", "beta")], ('3', 22)),
                ])),
            };
            prop_assert_eq!(
                slice_lines(&example, (&goal("demo"), &slice("beta")), true),
                vec!["private setup changed during the slice: gate.max_files, gate.check".to_owned()]
            );
        }

        #[test]
        fn the_record_reads_back_what_was_written(
            changes in proptest::collection::vec(a_change(), 0..6),
        ) {
            prop_assert_eq!(read_changes(&written(&changes)), Ok(changes));
            prop_assert_eq!(read_changes(""), Ok(Vec::new()));
            let hash = "1".repeat(40);
            let line = format!(
                "{{\"by\":\"store put setup\",\"fields\":[\"gate.max_files\"],\"during\":[\"demo/beta\"],\"hash\":\"{hash}\",\"time\":\"2026-12-26T10:00:00Z\",\"tool\":\"shipit 0.3.2\"}}\n"
            );
            let example = change(ChangedBy::Put, &["gate.max_files"], &[("demo", "beta")], ('1', 26));
            prop_assert_eq!(read_changes(&line), Ok(vec![example.clone()]));
            prop_assert_eq!(change_line(&example, TOOL), Ok(line));
        }

        #[test]
        fn a_line_that_is_no_change_stops_the_read_with_its_number(
            changes in proptest::collection::vec(a_change(), 0..4),
            bad in no_change(),
            at in 0..5_usize,
            newline: bool,
        ) {
            let at = at.min(changes.len());
            let (before, after) = changes.split_at(at);
            let mut text = written(before);
            text.push_str(&bad);
            let expected = if newline {
                text.push('\n');
                text.push_str(&written(after));
                Err(format!("line {} is not a setup change", at + 1))
            } else {
                Ok(before.to_vec())
            };
            prop_assert_eq!(read_changes(&text), expected);
            let example = format!("{}{{\"by\":\"store put setup\"}}\n", written(&[change(ChangedBy::Init, &[], &[], ('1', 20))]));
            prop_assert_eq!(read_changes(&example), Err("line 2 is not a setup change".to_owned()));
        }

        #[test]
        fn the_changes_are_listed_oldest_first_with_their_fields_and_slices(
            changes in proptest::collection::vec(a_change(), 0..6),
            same in any::<bool>(),
        ) {
            let now = match (same, changes.last()) {
                (true, Some(newest)) => newest.hash.clone(),
                (true | false, Some(_) | None) => oid('9'),
            };
            let mut expected: Vec<String> = changes
                .iter()
                .map(|change| {
                    let kind = match change.by {
                        ChangedBy::Init => "init --private".to_owned(),
                        ChangedBy::Put if change.fields.is_empty() => {
                            "store put setup: its text only".to_owned()
                        }
                        ChangedBy::Put => format!("store put setup: {}", change.fields.join(", ")),
                        ChangedBy::Hand => "changed by hand, seen by store put setup".to_owned(),
                    };
                    format!("{} {kind}{}", date(change), slices(change))
                })
                .collect();
            if let Some(newest) = changes.last().filter(|newest| newest.hash != now) {
                expected.push(format!("changed by hand after {}, not recorded", date(newest)));
            }
            prop_assert_eq!(listed(&changes, &now), expected);
            let example = [
                change(ChangedBy::Init, &[], &[], ('1', 20)),
                change(ChangedBy::Put, &[], &[("demo", "beta")], ('2', 21)),
                change(ChangedBy::Hand, &[], &[], ('3', 22)),
                change(ChangedBy::Put, &["gate.max_files"], &[], ('4', 23)),
            ];
            prop_assert_eq!(
                listed(&example, &oid('4')),
                vec![
                    "2026-12-20 init --private".to_owned(),
                    "2026-12-21 store put setup: its text only (during demo/beta)".to_owned(),
                    "2026-12-22 changed by hand, seen by store put setup".to_owned(),
                    "2026-12-23 store put setup: gate.max_files".to_owned(),
                ]
            );
        }
    }
}
