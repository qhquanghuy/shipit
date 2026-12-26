use std::collections::BTreeSet;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::pure::coverage_map::CoverageMap;
use crate::pure::goal::{DoneWhen, GoalName, QualifiedDoneWhen};
use crate::pure::roadmap::SliceName;
use crate::pure::setup_record::{fields_text, name_texts, read_lines, slice_names};

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "store and status call it in step 3")
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChangeKind {
    Removed,
    Added,
    Skipped,
}

impl ChangeKind {
    const fn word(self) -> &'static str {
        match self {
            Self::Removed => "removed",
            Self::Added => "added",
            Self::Skipped => "skipped",
        }
    }

    fn parse(word: &str) -> Option<Self> {
        [Self::Removed, Self::Added, Self::Skipped]
            .into_iter()
            .find(|kind| kind.word() == word)
    }
}

// Written as `<goal>:DW<n> removed|added|skipped "<test>"` and parsed once, so no reader cuts the
// text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TestChange {
    pub(crate) item: QualifiedDoneWhen,
    pub(crate) kind: ChangeKind,
    pub(crate) test: String,
}

impl TestChange {
    // The test is everything between the first and the last quote, so a name with spaces or quotes
    // reads back whole.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let (id, rest) = text.split_once(' ')?;
        let (word, quoted) = rest.split_once(' ')?;
        let name = quoted.strip_prefix('"')?.strip_suffix('"')?;
        Some(Self {
            item: QualifiedDoneWhen::parse(id)?,
            kind: ChangeKind::parse(word)?,
            test: name.to_owned(),
        })
    }
}

impl fmt::Display for TestChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {} \"{}\"", self.item, self.kind.word(), self.test)
    }
}

// One put or skip on a guarded map. `during` are the slices running when it was made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MapChange {
    pub(crate) map: String,
    pub(crate) changes: Vec<TestChange>,
    pub(crate) during: Vec<(GoalName, SliceName)>,
    pub(crate) time: String,
}

#[derive(Serialize)]
struct LineOut<'a> {
    map: &'a str,
    changes: Vec<String>,
    during: Vec<String>,
    time: &'a str,
    tool: &'a str,
}

#[derive(Deserialize)]
struct LineIn {
    map: String,
    changes: Vec<String>,
    during: Vec<String>,
    time: String,
}

fn tests_of(map: &CoverageMap, id: DoneWhen) -> &[String] {
    map.items
        .get(&id)
        .map(|item| item.tests.as_slice())
        .unwrap_or_default()
}

// A new name is a removed and an added test; a deleted line a removed one.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "store and status call it in step 3")
)]
pub(crate) fn map_changes(
    goal: &GoalName,
    before: &CoverageMap,
    after: &CoverageMap,
) -> Vec<TestChange> {
    let ids: BTreeSet<DoneWhen> = before
        .items
        .keys()
        .chain(after.items.keys())
        .copied()
        .collect();
    let mut changes = Vec::new();
    for id in ids {
        let (old, new) = (tests_of(before, id), tests_of(after, id));
        let change = |kind, test: &String| TestChange {
            item: QualifiedDoneWhen::of(goal, id),
            kind,
            test: test.clone(),
        };
        changes.extend(
            old.iter()
                .filter(|test| !new.contains(test))
                .map(|test| change(ChangeKind::Removed, test)),
        );
        changes.extend(
            new.iter()
                .filter(|test| !old.contains(test))
                .map(|test| change(ChangeKind::Added, test)),
        );
    }
    changes
}

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "store and status call it in step 3")
)]
pub(crate) fn skip_changes(goal: &GoalName, map: &CoverageMap, test: &str) -> Vec<TestChange> {
    map.items
        .iter()
        .filter(|(_, item)| item.tests.iter().any(|listed| listed == test))
        .map(|(id, _)| TestChange {
            item: QualifiedDoneWhen::of(goal, *id),
            kind: ChangeKind::Skipped,
            test: test.to_owned(),
        })
        .collect()
}

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "store and status call it in step 3")
)]
pub(crate) fn map_change_line(change: &MapChange, tool: &str) -> Result<String, String> {
    let line = LineOut {
        map: &change.map,
        changes: change.changes.iter().map(ToString::to_string).collect(),
        during: name_texts(&change.during),
        time: &change.time,
        tool,
    };
    let mut text = serde_json::to_string(&line).map_err(|why| why.to_string())?;
    text.push('\n');
    Ok(text)
}

fn parsed(line: &str) -> Option<MapChange> {
    let line: LineIn = serde_json::from_str(line).ok()?;
    Some(MapChange {
        map: line.map,
        changes: line
            .changes
            .iter()
            .map(|text| TestChange::parse(text))
            .collect::<Option<Vec<_>>>()?,
        during: slice_names(&line.during)?,
        time: line.time,
    })
}

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "store and status call it in step 3")
)]
pub(crate) fn read_map_changes(text: &str) -> Result<Vec<MapChange>, String> {
    read_lines(text, "a coverage map change", parsed)
}

fn made_during(change: &MapChange, (goal, slice): (&GoalName, &SliceName)) -> bool {
    change
        .during
        .iter()
        .any(|(named_goal, named_slice)| named_goal == goal && named_slice == slice)
}

// The lines go into the pull request: none names a private path.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "store and status call it in step 3")
)]
pub(crate) fn slice_map_lines(
    record: Option<&Result<Vec<MapChange>, String>>,
    slice: (&GoalName, &SliceName),
    running: bool,
) -> Vec<String> {
    match record {
        Some(Err(why)) if running => {
            vec![format!("guarded coverage map changes not readable: {why}")]
        }
        None | Some(Err(_)) => Vec::new(),
        Some(Ok(changes)) => changes
            .iter()
            .filter(|change| made_during(change, slice))
            .map(|change| {
                let texts: Vec<String> = change.changes.iter().map(ToString::to_string).collect();
                format!(
                    "guarded coverage map {}, the owner's choice during the slice: {}",
                    change.map,
                    fields_text(&texts)
                )
            })
            .collect(),
    }
}

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "store and status call it in step 3")
)]
pub(crate) fn tests_during(
    record: &[MapChange],
    slice: (&GoalName, &SliceName),
    kind: ChangeKind,
) -> BTreeSet<(String, String)> {
    record
        .iter()
        .filter(|change| made_during(change, slice))
        .flat_map(|change| {
            change
                .changes
                .iter()
                .filter(move |test| test.kind == kind)
                .map(|test| (change.map.clone(), test.test.clone()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use proptest::prelude::*;
    use serde_json::Value;

    use super::*;
    use crate::pure::coverage_map::MapItem;
    use crate::pure::goal::parse_done_when;

    const TOOL: &str = "shipit 0.3.2";
    const KINDS: [ChangeKind; 3] = [ChangeKind::Removed, ChangeKind::Added, ChangeKind::Skipped];

    fn goal(text: &str) -> GoalName {
        GoalName::parse(text).expect("a goal name")
    }

    fn slice(text: &str) -> SliceName {
        SliceName::parse(text).expect("a slice name")
    }

    fn item(goal_name: &str, n: u64) -> QualifiedDoneWhen {
        QualifiedDoneWhen::of(
            &goal(goal_name),
            parse_done_when(&format!("DW{n}")).expect("an id"),
        )
    }

    fn map_of(items: &BTreeMap<u64, Vec<String>>) -> CoverageMap {
        CoverageMap {
            items: items
                .iter()
                .filter_map(|(n, tests)| {
                    Some((
                        parse_done_when(&format!("DW{n}"))?,
                        MapItem {
                            text: None,
                            tests: tests.clone(),
                        },
                    ))
                })
                .collect(),
        }
    }

    fn example(items: &[(u64, &[&str])]) -> CoverageMap {
        map_of(
            &items
                .iter()
                .map(|(n, tests)| (*n, tests.iter().map(|test| (*test).to_owned()).collect()))
                .collect(),
        )
    }

    fn a_map() -> impl Strategy<Value = BTreeMap<u64, Vec<String>>> {
        proptest::collection::btree_map(
            1..5_u64,
            proptest::sample::subsequence(vec!["a", "b", "c", "d", "e"], 0..=4)
                .prop_shuffle()
                .prop_map(|tests| tests.into_iter().map(str::to_owned).collect()),
            0..4,
        )
    }

    fn known_slices() -> Vec<(GoalName, SliceName)> {
        vec![
            (goal("demo"), slice("beta")),
            (goal("demo"), slice("gamma")),
            (goal("other"), slice("beta")),
        ]
    }

    fn a_test_change() -> impl Strategy<Value = TestChange> {
        (
            prop::sample::select(vec!["demo", "old"]),
            1..5_u64,
            prop::sample::select(KINDS.to_vec()),
            "[a-c \"\\\\]{1,6}",
        )
            .prop_map(|(goal_name, n, kind, test)| TestChange {
                item: item(goal_name, n),
                kind,
                test,
            })
    }

    fn a_map_change() -> impl Strategy<Value = MapChange> {
        (
            prop::sample::select(vec!["demo/alpha", "old"]),
            proptest::collection::vec(a_test_change(), 0..3),
            proptest::sample::subsequence(known_slices(), 0..=3),
            10..29_u8,
        )
            .prop_map(|(map, changes, during, day)| MapChange {
                map: map.to_owned(),
                changes,
                during,
                time: format!("2026-12-{day:02}T10:00:00Z"),
            })
    }

    fn written(changes: &[MapChange]) -> String {
        changes
            .iter()
            .map(|change| map_change_line(change, TOOL).expect("serializes"))
            .collect::<Vec<_>>()
            .concat()
    }

    // A line that is not a change: bad JSON, a key missing, a slice name that is none, a change
    // text in no known form.
    fn no_change() -> impl Strategy<Value = String> {
        let as_json = |change: &MapChange| -> Value {
            let line = map_change_line(change, TOOL).expect("serializes");
            serde_json::from_str(line.trim_end()).unwrap_or(Value::Null)
        };
        prop_oneof![
            "[a-z{}:,\\[\\] ]{0,20}".prop_filter("not JSON", |text| {
                serde_json::from_str::<Value>(text).is_err()
            }),
            (
                a_map_change(),
                prop::sample::select(vec!["map", "changes", "during", "time"])
            )
                .prop_map(move |(change, key)| {
                    let mut doc = as_json(&change);
                    if let Some(map) = doc.as_object_mut() {
                        map.remove(key);
                    }
                    doc.to_string()
                }),
            (
                a_map_change(),
                prop::sample::select(vec!["demo", "Demo/beta", "demo/", "/beta"])
            )
                .prop_map(move |(change, name)| {
                    let mut doc = as_json(&change);
                    doc["during"] = Value::Array(vec![Value::String(name.to_owned())]);
                    doc.to_string()
                }),
            (
                a_map_change(),
                prop::sample::select(vec![
                    "demo:DW1 renamed \"a\"",
                    "demo:DW1 removed a",
                    "demo:DW1 removed \"a",
                    "DW1 removed \"a\"",
                    "demo:DW1",
                ])
            )
                .prop_map(move |(change, text)| {
                    let mut doc = as_json(&change);
                    doc["changes"] = Value::Array(vec![Value::String(text.to_owned())]);
                    doc.to_string()
                }),
        ]
    }

    fn names(change: &MapChange, (goal_name, slice_name): (&GoalName, &SliceName)) -> bool {
        change
            .during
            .iter()
            .any(|(named_goal, named_slice)| named_goal == goal_name && named_slice == slice_name)
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_map_change_names_each_test_removed_and_added_by_item(
            before in a_map(),
            after in a_map(),
        ) {
            let demo = goal("demo");
            let ids: BTreeSet<u64> = before.keys().chain(after.keys()).copied().collect();
            let mut expected = Vec::new();
            for n in ids {
                let old = before.get(&n).cloned().unwrap_or_default();
                let new = after.get(&n).cloned().unwrap_or_default();
                for test in old.iter().filter(|test| !new.contains(test)) {
                    expected.push(TestChange { item: item("demo", n), kind: ChangeKind::Removed, test: test.clone() });
                }
                for test in new.iter().filter(|test| !old.contains(test)) {
                    expected.push(TestChange { item: item("demo", n), kind: ChangeKind::Added, test: test.clone() });
                }
            }
            prop_assert_eq!(map_changes(&demo, &map_of(&before), &map_of(&after)), expected);
            let shown: Vec<String> = map_changes(
                &demo,
                &example(&[(1, &["a", "b"])]),
                &example(&[(1, &["b", "c"]), (2, &["d"])]),
            )
            .iter()
            .map(ToString::to_string)
            .collect();
            prop_assert_eq!(
                shown,
                vec![
                    "demo:DW1 removed \"a\"".to_owned(),
                    "demo:DW1 added \"c\"".to_owned(),
                    "demo:DW2 added \"d\"".to_owned(),
                ]
            );
        }

        #[test]
        fn a_skip_names_each_item_that_lists_the_test(
            map in a_map(),
            test in prop::sample::select(vec!["a", "b", "c", "d", "e", "f"]),
        ) {
            let old = goal("old");
            let expected: Vec<TestChange> = map
                .iter()
                .filter(|(_, tests)| tests.iter().any(|listed| listed == test))
                .map(|(n, _)| TestChange { item: item("old", *n), kind: ChangeKind::Skipped, test: test.to_owned() })
                .collect();
            prop_assert_eq!(skip_changes(&old, &map_of(&map), test), expected);
            let shown: Vec<String> = skip_changes(&old, &example(&[(1, &["a"]), (3, &["b", "a"])]), "a")
                .iter()
                .map(ToString::to_string)
                .collect();
            prop_assert_eq!(
                shown,
                vec!["old:DW1 skipped \"a\"".to_owned(), "old:DW3 skipped \"a\"".to_owned()]
            );
        }

        #[test]
        fn the_map_record_reads_back_what_was_written_and_stops_at_a_line_that_is_no_change(
            changes in proptest::collection::vec(a_map_change(), 0..5),
            bad in no_change(),
            at in 0..6_usize,
            newline: bool,
        ) {
            prop_assert_eq!(read_map_changes(&written(&changes)), Ok(changes.clone()));
            let at = at.min(changes.len());
            let (before, after) = changes.split_at(at);
            let mut text = written(before);
            text.push_str(&bad);
            let expected = if newline {
                text.push('\n');
                text.push_str(&written(after));
                Err(format!("line {} is not a coverage map change", at + 1))
            } else {
                Ok(before.to_vec())
            };
            prop_assert_eq!(read_map_changes(&text), expected);
            let line = "{\"map\":\"demo/alpha\",\"changes\":[\"demo:DW1 removed \\\"shipped one\\\"\",\"demo:DW1 added \\\"shipped two\\\"\"],\"during\":[\"demo/beta\"],\"time\":\"2026-12-26T10:00:00Z\",\"tool\":\"shipit 0.3.2\"}\n";
            let example = MapChange {
                map: "demo/alpha".to_owned(),
                changes: vec![
                    TestChange { item: item("demo", 1), kind: ChangeKind::Removed, test: "shipped one".to_owned() },
                    TestChange { item: item("demo", 1), kind: ChangeKind::Added, test: "shipped two".to_owned() },
                ],
                during: vec![(goal("demo"), slice("beta"))],
                time: "2026-12-26T10:00:00Z".to_owned(),
            };
            prop_assert_eq!(map_change_line(&example, TOOL), Ok(line.to_owned()));
            prop_assert_eq!(read_map_changes(line), Ok(vec![example]));
        }

        #[test]
        fn a_slice_shows_the_guarded_map_changes_made_while_it_ran(
            changes in proptest::collection::vec(a_map_change(), 0..6),
            (goal_name, slice_name) in prop::sample::select(known_slices()),
            running: bool,
            readable: bool,
            committed: bool,
        ) {
            let record: Result<Vec<MapChange>, String> = if readable {
                Ok(changes.clone())
            } else {
                Err("line 3 is not a coverage map change".to_owned())
            };
            let expected: Vec<String> = match (committed, readable) {
                (false, false) if running => {
                    vec!["guarded coverage map changes not readable: line 3 is not a coverage map change".to_owned()]
                }
                (true, _) | (false, false) => Vec::new(),
                (false, true) => changes
                    .iter()
                    .filter(|change| names(change, (&goal_name, &slice_name)))
                    .map(|change| {
                        let listed = if change.changes.is_empty() {
                            "its text only".to_owned()
                        } else {
                            change.changes.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ")
                        };
                        format!("guarded coverage map {}, the owner's choice during the slice: {listed}", change.map)
                    })
                    .collect(),
            };
            let given = (!committed).then_some(&record);
            prop_assert_eq!(slice_map_lines(given, (&goal_name, &slice_name), running), expected);
            let example = Ok(vec![MapChange {
                map: "demo/alpha".to_owned(),
                changes: vec![TestChange { item: item("demo", 1), kind: ChangeKind::Removed, test: "a".to_owned() }],
                during: vec![(goal("demo"), slice("beta"))],
                time: "2026-12-26T10:00:00Z".to_owned(),
            }]);
            prop_assert_eq!(
                slice_map_lines(Some(&example), (&goal("demo"), &slice("beta")), true),
                vec!["guarded coverage map demo/alpha, the owner's choice during the slice: demo:DW1 removed \"a\"".to_owned()]
            );
            prop_assert_eq!(
                slice_map_lines(Some(&example), (&goal("demo"), &slice("gamma")), true),
                Vec::<String>::new()
            );
        }

        #[test]
        fn the_tests_removed_or_skipped_while_a_slice_ran_are_read_back_by_map(
            changes in proptest::collection::vec(a_map_change(), 0..6),
            (goal_name, slice_name) in prop::sample::select(known_slices()),
            kind in prop::sample::select(KINDS.to_vec()),
        ) {
            let expected: BTreeSet<(String, String)> = changes
                .iter()
                .filter(|change| names(change, (&goal_name, &slice_name)))
                .flat_map(|change| {
                    change
                        .changes
                        .iter()
                        .filter(|test| test.kind == kind)
                        .map(|test| (change.map.clone(), test.test.clone()))
                })
                .collect();
            prop_assert_eq!(tests_during(&changes, (&goal_name, &slice_name), kind), expected);
            let during = vec![(goal("demo"), slice("beta"))];
            let example = [
                MapChange {
                    map: "demo/alpha".to_owned(),
                    changes: vec![
                        TestChange { item: item("demo", 1), kind: ChangeKind::Removed, test: "a".to_owned() },
                        TestChange { item: item("demo", 1), kind: ChangeKind::Added, test: "b".to_owned() },
                    ],
                    during: during.clone(),
                    time: "2026-12-26T10:00:00Z".to_owned(),
                },
                MapChange {
                    map: "old".to_owned(),
                    changes: vec![TestChange { item: item("old", 1), kind: ChangeKind::Skipped, test: "c".to_owned() }],
                    during,
                    time: "2026-12-26T11:00:00Z".to_owned(),
                },
            ];
            let pair = |map: &str, test: &str| (map.to_owned(), test.to_owned());
            let beta = (&goal("demo"), &slice("beta"));
            prop_assert_eq!(tests_during(&example, beta, ChangeKind::Removed), BTreeSet::from([pair("demo/alpha", "a")]));
            prop_assert_eq!(tests_during(&example, beta, ChangeKind::Skipped), BTreeSet::from([pair("old", "c")]));
            prop_assert_eq!(tests_during(&example, (&goal("demo"), &slice("gamma")), ChangeKind::Removed), BTreeSet::new());
        }
    }
}
