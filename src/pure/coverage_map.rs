use std::collections::BTreeMap;

use serde::{Serialize, Serializer};
use toml::{Table, Value};

use crate::pure::goal::{DoneWhen, GoalName, parse_done_when};
use crate::pure::messages::{
    LISTED_TWICE, MAP_ARRAY, MAP_KEY, MAP_NONE, NAME_HAS_ID, NOT_EMPTY, say,
};
use crate::pure::quote::json_string;
use crate::pure::rules::{Parsed, Problem, Problems, fail, non_empty, object_at, shape};
use crate::pure::tests_ran::MapPlace;

// The goal's line is optional: a bare item has none. The tests of a table item may be empty: that is the skeleton `shipit start` writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MapItem {
    pub(crate) text: Option<String>,
    pub(crate) tests: Vec<String>,
}

impl Serialize for MapItem {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        #[serde(untagged)]
        enum Form<'a> {
            Bare(&'a [String]),
            Texted { text: &'a str, tests: &'a [String] },
        }
        match &self.text {
            None => Form::Bare(&self.tests),
            Some(text) => Form::Texted {
                text,
                tests: &self.tests,
            },
        }
        .serialize(serializer)
    }
}

// An empty map is valid: the change meets no done-when item.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub(crate) struct CoverageMap {
    pub(crate) items: BTreeMap<DoneWhen, MapItem>,
}

impl CoverageMap {
    pub(crate) fn tests(&self) -> BTreeMap<DoneWhen, &[String]> {
        self.items
            .iter()
            .map(|(id, item)| (*id, item.tests.as_slice()))
            .collect()
    }
}
// A test name never carries a done-when id: ids live in the plan, not in the code.
fn carries_done_when_id(name: &str) -> bool {
    name.to_ascii_lowercase()
        .split("dw")
        .skip(1)
        .any(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
}

fn parse_names(value: &Value, path: &str, may_be_empty: bool) -> Parsed<Vec<String>> {
    let Some(items) = value.as_array() else {
        return fail(path, MAP_ARRAY);
    };
    if items.is_empty() && !may_be_empty {
        return fail(path, MAP_NONE);
    }
    let mut problems = Vec::new();
    let mut found: Vec<String> = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let here = format!("{path}[{index}]");
        match non_empty(item) {
            None => problems.push(Problem::new(here, NOT_EMPTY)),
            Some(name) if carries_done_when_id(name) => {
                problems.push(Problem::new(here, NAME_HAS_ID));
            }
            Some(name) if found.iter().any(|seen| seen == name) => {
                problems.push(Problem::new(here, say(LISTED_TWICE, &[("item", &name)])));
            }
            Some(name) => found.push(name.to_owned()),
        }
    }
    if problems.is_empty() {
        Ok(found)
    } else {
        Err(problems)
    }
}

// Empty tests are the skeleton `shipit start` commits, so only the committed map file may hold
// them; a build plan's block always names its tests. A folded file is a record for a teammate: every
// item is a table with its text and at least one test.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    MapFile,
    PlanBlock,
    Folded,
}

fn parse_item(table: &Table, path: &str, source: Source) -> Parsed<MapItem> {
    let mut problems = Problems::default();
    let (required, optional): (&[&str], &[&str]) = match source {
        Source::Folded => (&["text", "tests"], &[]),
        Source::MapFile | Source::PlanBlock => (&["tests"], &["text"]),
    };
    problems.add(shape(path, table, required, optional));
    let text = match table.get("text") {
        None => Some(None),
        Some(value) => {
            if let Some(line) = non_empty(value) {
                Some(Some(line.to_owned()))
            } else {
                problems.push(Problem::new(format!("{path}.text"), NOT_EMPTY));
                None
            }
        }
    };
    let tests = table.get("tests").and_then(|value| {
        let skeleton = value.as_array().is_some_and(Vec::is_empty);
        match source {
            Source::PlanBlock | Source::Folded if skeleton => {
                problems.push(Problem::new(path, MAP_ARRAY));
                None
            }
            Source::PlanBlock | Source::MapFile | Source::Folded => {
                problems.take(parse_names(value, &format!("{path}.tests"), true))
            }
        }
    });
    problems.finish(|| {
        Some(MapItem {
            text: text?,
            tests: tests?,
        })
    })
}

fn parse_value(value: &Value, path: &str, source: Source) -> Parsed<MapItem> {
    match source {
        Source::Folded => {
            let table = object_at(value, path)?;
            parse_item(table, path, source)
        }
        Source::MapFile | Source::PlanBlock => match value {
            Value::Table(table) => parse_item(table, path, source),
            Value::String(_)
            | Value::Integer(_)
            | Value::Float(_)
            | Value::Boolean(_)
            | Value::Datetime(_)
            | Value::Array(_) => {
                parse_names(value, path, false).map(|tests| MapItem { text: None, tests })
            }
        },
    }
}

fn parse_from(table: &Table, source: Source) -> Parsed<CoverageMap> {
    let mut problems = Problems::default();
    let mut items = BTreeMap::new();
    for (key, value) in table {
        if source == Source::Folded && key == "goal" {
            continue;
        }
        let path = format!(".{key}");
        match parse_done_when(key) {
            None => problems.push(Problem::new(path, MAP_KEY)),
            Some(id) => {
                if let Some(item) = problems.take(parse_value(value, &path, source)) {
                    items.insert(id, item);
                }
            }
        }
    }
    problems.finish(|| Some(CoverageMap { items }))
}

pub(crate) fn parse_map(table: &Table) -> Parsed<CoverageMap> {
    parse_from(table, Source::PlanBlock)
}

// A table with a top-level `goal` key is a folded file, so status and `shipit format map` read both forms.
pub(crate) fn parse_map_file(table: &Table) -> Parsed<CoverageMap> {
    if table.contains_key("goal") {
        parse_folded(table).map(|folded| folded.map)
    } else {
        parse_from(table, Source::MapFile)
    }
}

// The goal's line is `<name>: <aim>`, or the name alone.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Folded {
    pub(crate) goal: String,
    pub(crate) map: CoverageMap,
}

// `goal` comes first in the problems and is never an item.
pub(crate) fn parse_folded(table: &Table) -> Parsed<Folded> {
    let mut problems = Problems::default();
    let goal = match table.get("goal") {
        None => {
            problems.push(Problem::new(".goal", "missing"));
            None
        }
        Some(value) => non_empty(value).map(str::to_owned).or_else(|| {
            problems.push(Problem::new(".goal", NOT_EMPTY));
            None
        }),
    };
    let map = problems.take(parse_from(table, Source::Folded));
    problems.finish(|| {
        Some(Folded {
            goal: goal?,
            map: map?,
        })
    })
}

// JSON leaves U+007F raw, and TOML does not allow it in a string.
fn toml_string(text: &str) -> String {
    json_string(text).replace('\u{7f}', "\\u007F")
}

// Every item as a table, so that a text and an empty list of tests print; a bare map is never
// printed, only read.
pub(crate) fn to_toml(map: &CoverageMap) -> String {
    map.items
        .iter()
        .map(|(id, item)| {
            let text = item
                .text
                .as_deref()
                .map(|line| format!("text = {}\n", toml_string(line)))
                .unwrap_or_default();
            let tests = item
                .tests
                .iter()
                .map(|name| toml_string(name))
                .collect::<Vec<_>>()
                .join(", ");
            format!("[{id}]\n{text}tests = [{tests}]\n")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

// Each id any map names becomes one item: its text is the newest goal's line and never a map's own,
// its tests are every test the maps name, once. An id with no line or no test is a gap, and a gap
// never becomes a half item.
pub(crate) fn fold(
    goal: &GoalName,
    aim: Option<&str>,
    (version, newest): (u64, &[(DoneWhen, String)]),
    maps: &[(MapPlace, &CoverageMap)],
) -> Result<Folded, Vec<String>> {
    // The first path comes with the entry, so every named id has one.
    let mut named: BTreeMap<DoneWhen, (Vec<String>, &MapPlace, Vec<String>)> = BTreeMap::new();
    for (place, map) in maps {
        let path = place.path();
        for (id, item) in &map.items {
            let (tests, _, _) = named
                .entry(*id)
                .and_modify(|(_, _, more)| more.push(path.clone()))
                .or_insert_with(|| (Vec::new(), place, Vec::new()));
            for test in &item.tests {
                if !tests.contains(test) {
                    tests.push(test.clone());
                }
            }
        }
    }
    let mut items = BTreeMap::new();
    let mut gaps = Vec::new();
    for (id, (tests, place, more)) in named {
        let (first, way_out) = (place.path(), place.way_out());
        let line = newest
            .iter()
            .find(|(found, _)| *found == id)
            .map(|(_, line)| line)
            .filter(|line| !line.trim().is_empty());
        match line {
            None => gaps.push(format!(
                "{id} of {first} has no line in goal v{version}: ask the owner to restore the item, or take it out of {first} {way_out}"
            )),
            Some(_) if tests.is_empty() => gaps.push(format!(
                "{id} names no test in {}: name its tests there, or take it out, {way_out}",
                std::iter::once(first).chain(more).collect::<Vec<_>>().join(", ")
            )),
            Some(line) => {
                items.insert(
                    id,
                    MapItem {
                        text: Some(line.clone()),
                        tests,
                    },
                );
            }
        }
    }
    if !gaps.is_empty() {
        return Err(gaps);
    }
    let goal = aim.map_or_else(|| goal.to_string(), |aim| format!("{goal}: {aim}"));
    Ok(Folded {
        goal,
        map: CoverageMap { items },
    })
}

const COMMITTED_FOLD_LINE: &str = "# If CI fails on a test named here: it was renamed (write its new name here) or removed (name here the test that now proves the item).";

// No CI runs a private fold: its second line says where it is kept instead.
fn private_fold_line(goal: &GoalName) -> String {
    format!(
        "# Kept in the git folder by a private setup, and in no commit: if a test named here was renamed or removed, ask the owner for the test that now proves the item, and put this map with shipit store put coverage-map <draft> --goal {goal}."
    )
}

pub(crate) fn folded_toml(goal: &GoalName, folded: &Folded) -> String {
    folded_with(goal, folded, COMMITTED_FOLD_LINE)
}

pub(crate) fn private_folded_toml(goal: &GoalName, folded: &Folded) -> String {
    folded_with(goal, folded, &private_fold_line(goal))
}

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the take-over calls it in a later commit")
)]
pub(crate) fn committed_fold(goal: &GoalName, text: &str) -> String {
    let Some((first, rest)) = text.split_once('\n') else {
        return text.to_owned();
    };
    match rest.split_once('\n') {
        Some((second, tail)) if second == private_fold_line(goal) => {
            format!("{first}\n{COMMITTED_FOLD_LINE}\n{tail}")
        }
        Some(_) | None => text.to_owned(),
    }
}

// The header is built from the goal's name only: the free text of the goal's line could hold a line break.
fn folded_with(goal: &GoalName, folded: &Folded, second: &str) -> String {
    let items = to_toml(&folded.map);
    let gap = if items.is_empty() { "" } else { "\n" };
    format!(
        "# The done-when items of goal {goal}, each with the tests that prove it. shipit complete wrote this file from the slices' coverage maps when the goal was completed.\n\
         {second}\n\
         # The words (goal, done-when, slice) are explained in docs/vocab.md of ShipIt: https://github.com/qhquanghuy/shipit\n\
         goal = {}\n{gap}{items}",
        toml_string(&folded.goal)
    )
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::pure::roadmap::SliceName;
    use crate::pure::setup::toml_table;
    use crate::pure::tests_ran::MapPlace;

    fn names_or_empty() -> impl Strategy<Value = Vec<String>> {
        proptest::collection::btree_set("[a-z][a-z :,_-]{0,12}", 0..4)
            .prop_map(|set| set.into_iter().collect::<Vec<_>>())
    }

    fn folds() -> impl Strategy<Value = Folded> {
        (
            any::<String>().prop_filter("non-empty", |text| !text.is_empty()),
            proptest::collection::btree_map(
                1_u64..40,
                (
                    any::<String>().prop_filter("non-empty", |text| !text.is_empty()),
                    names_or_empty().prop_filter("non-empty", |names| !names.is_empty()),
                ),
                0..6,
            ),
        )
            .prop_map(|(goal, items)| Folded {
                goal,
                map: CoverageMap {
                    items: items
                        .into_iter()
                        .filter_map(|(n, (text, tests))| {
                            Some((
                                parse_done_when(&format!("DW{n}"))?,
                                MapItem {
                                    text: Some(text),
                                    tests,
                                },
                            ))
                        })
                        .collect(),
                },
            })
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn an_item_reads_in_the_bare_or_the_table_form(
            items in proptest::collection::btree_map(
                1_u64..40,
                (0_u8..3, "[^\u{0}-\u{1f}\u{7f}]{1,20}", names_or_empty()),
                0..6,
            ),
        ) {
            let mut table = Table::new();
            let mut wanted: BTreeMap<DoneWhen, MapItem> = BTreeMap::new();
            let mut json = serde_json::Map::new();
            for (n, (form, text, tests)) in &items {
                let form = if *form == 0 && tests.is_empty() { 2 } else { *form };
                let names = Value::Array(tests.iter().map(|name| Value::String(name.clone())).collect());
                let key = format!("DW{n}");
                let id = parse_done_when(&key).expect("an id");
                if form == 0 {
                    table.insert(key.clone(), names);
                    json.insert(key, serde_json::json!(tests));
                    wanted.insert(id, MapItem { text: None, tests: tests.clone() });
                } else {
                    let mut item = Table::new();
                    if form == 1 {
                        item.insert("text".to_owned(), Value::String(text.clone()));
                    }
                    item.insert("tests".to_owned(), names);
                    table.insert(key.clone(), Value::Table(item));
                    if form == 1 {
                        json.insert(key, serde_json::json!({ "text": text, "tests": tests }));
                        wanted.insert(id, MapItem { text: Some(text.clone()), tests: tests.clone() });
                    } else {
                        json.insert(key, serde_json::json!(tests));
                        wanted.insert(id, MapItem { text: None, tests: tests.clone() });
                    }
                }
            }
            let printed = toml::to_string(&table).expect("a table prints");
            let table = toml_table(printed.as_bytes()).expect("it prints valid toml");
            let parsed = parse_map_file(&table).expect("a valid map parses");
            prop_assert_eq!(&parsed.items, &wanted);
            prop_assert_eq!(serde_json::to_value(&parsed).expect("json"), serde_json::Value::Object(json));
            let mut skeletons: Vec<String> = items
                .iter()
                .filter(|(_, (_, _, tests))| tests.is_empty())
                .map(|(n, _)| format!(".DW{n}: must be an array of non-empty strings"))
                .collect();
            skeletons.sort();
            let mut in_plan: Vec<String> = parse_map(&table)
                .err()
                .unwrap_or_default()
                .iter()
                .map(ToString::to_string)
                .collect();
            in_plan.sort();
            prop_assert_eq!(&in_plan, &skeletons);
            if skeletons.is_empty() {
                prop_assert_eq!(parse_map(&table).expect("a plan block parses"), parsed);
            }
        }
        #[test]
        fn a_folded_file_reads_as_its_goal_line_and_items(
            goal_line in "[^\u{0}-\u{1f}\u{7f}]{1,30}",
            items in proptest::collection::btree_map(
                1_u64..40,
                (
                    "[^\u{0}-\u{1f}\u{7f}]{1,30}",
                    names_or_empty().prop_filter("non-empty", |names| !names.is_empty()),
                ),
                0..6,
            ),
            comments in proptest::collection::vec("[ -~]{0,20}", 0..3),
        ) {
            let mut table = Table::new();
            table.insert("goal".to_owned(), Value::String(goal_line.clone()));
            let mut wanted: BTreeMap<DoneWhen, MapItem> = BTreeMap::new();
            for (n, (text, tests)) in &items {
                let key = format!("DW{n}");
                let id = parse_done_when(&key).expect("an id");
                let mut item = Table::new();
                item.insert("text".to_owned(), Value::String(text.clone()));
                item.insert(
                    "tests".to_owned(),
                    Value::Array(tests.iter().map(|name| Value::String(name.clone())).collect()),
                );
                table.insert(key, Value::Table(item));
                wanted.insert(id, MapItem { text: Some(text.clone()), tests: tests.clone() });
            }
            let header = comments
                .iter()
                .map(|comment| format!("# {comment}\n"))
                .collect::<Vec<_>>()
                .concat();
            let printed = format!("{header}{}", toml::to_string(&table).expect("a table prints"));
            let table = toml_table(printed.as_bytes()).expect("it prints valid toml");
            prop_assert_eq!(&parse_map_file(&table).expect("read as a map file").items, &wanted);
            prop_assert_eq!(
                parse_folded(&table).expect("a folded file parses"),
                Folded { goal: goal_line, map: CoverageMap { items: wanted } }
            );
        }
        #[test]
        fn a_fold_takes_each_items_newest_line_and_every_test_its_maps_name_once(
            // Map ids are drawn mostly from the goal's ids, whose lines mostly have words, and most
            // items name a test: so most cases fold, and two maps often name one test for one id.
            (lines, maps) in proptest::collection::btree_map(
                1_u64..8,
                prop_oneof![1 => Just(String::new()), 9 => "[a-z]{1,6}( [a-z]{1,6}){0,2}"],
                1..8,
            )
            .prop_flat_map(|lines| {
                let ids: Vec<u64> = lines.keys().copied().collect();
                let maps = proptest::collection::vec(
                    proptest::collection::btree_map(
                        prop_oneof![9 => proptest::sample::select(ids), 1 => 8_u64..10],
                        (
                            proptest::option::of("[a-z]{1,5}"),
                            prop_oneof![
                                1 => proptest::collection::vec(0_usize..4, 0..1),
                                9 => proptest::collection::vec(0_usize..4, 1..4),
                            ],
                        ),
                        0..4,
                    ),
                    1..4,
                );
                (Just(lines), maps)
            }),
            aim in proptest::option::of("[a-z]{1,8}"),
            version in 1_u64..5,
        ) {
            let pool = ["one", "two", "three", "four"];
            let demo = GoalName::parse("demo").expect("a goal name");
            let id = |n: u64| parse_done_when(&format!("DW{n}")).expect("an id");
            let mut tests: BTreeMap<u64, Vec<String>> = BTreeMap::new();
            let mut paths: BTreeMap<u64, Vec<String>> = BTreeMap::new();
            let mut built: Vec<(MapPlace, CoverageMap)> = Vec::new();
            for (at, items) in maps.iter().enumerate() {
                let slice = SliceName::parse(&format!("s{at}")).expect("a slice name");
                let place = MapPlace::Slice(demo.clone(), slice);
                let mut map = CoverageMap { items: BTreeMap::new() };
                for (n, (text, picks)) in items {
                    let mut names: Vec<String> = Vec::new();
                    for pick in picks {
                        let name = (*pool.get(*pick).expect("a pool name")).to_owned();
                        if !names.contains(&name) {
                            names.push(name);
                        }
                    }
                    let seen = tests.entry(*n).or_default();
                    for name in &names {
                        if !seen.contains(name) {
                            seen.push(name.clone());
                        }
                    }
                    paths.entry(*n).or_default().push(place.path());
                    map.items.insert(id(*n), MapItem { text: text.clone(), tests: names });
                }
                built.push((place, map));
            }
            let mut gaps = Vec::new();
            let mut wanted = BTreeMap::new();
            for (n, found) in &tests {
                let line = lines.get(n).filter(|line| !line.trim().is_empty());
                let named = paths.get(n).expect("a path per id");
                match (line, found.is_empty()) {
                    (None, _) => {
                        let first = named.first().expect("a first path");
                        gaps.push(format!(
                            "DW{n} of {first} has no line in goal v{version}: ask the owner to restore the item, or take it out of {first} in a plain pull request"
                        ));
                    }
                    (Some(_), true) => gaps.push(format!(
                        "DW{n} names no test in {}: name its tests there, or take it out, in a plain pull request",
                        named.join(", ")
                    )),
                    (Some(line), false) => {
                        wanted.insert(id(*n), MapItem { text: Some(line.clone()), tests: found.clone() });
                    }
                }
            }
            let newest: Vec<(DoneWhen, String)> =
                lines.iter().map(|(n, line)| (id(*n), line.clone())).collect();
            let refs: Vec<(MapPlace, &CoverageMap)> =
                built.iter().map(|(place, map)| (place.clone(), map)).collect();
            let got = fold(&demo, aim.as_deref(), (version, &newest), &refs);
            if gaps.is_empty() {
                let goal = aim.as_ref().map_or_else(|| "demo".to_owned(), |aim| format!("demo: {aim}"));
                prop_assert_eq!(got, Ok(Folded { goal, map: CoverageMap { items: wanted } }));
            } else {
                prop_assert_eq!(got, Err(gaps));
            }
        }
        #[test]
        fn a_gap_in_a_private_place_names_how_to_fix_it_there(
            name in "[a-z][a-z0-9-]{0,8}",
            slices in proptest::collection::btree_set("[a-z][a-z0-9]{0,4}", 1..4),
            in_fold in any::<bool>(),
            version in 1_u64..5,
        ) {
            prop_assume!(!slices.contains("roadmap"));
            let goal = GoalName::parse(&name).expect("a goal name");
            let id = |n: u64| parse_done_when(&format!("DW{n}")).expect("an id");
            let untested = || MapItem { text: None, tests: Vec::new() };
            let tested = || MapItem { text: None, tests: vec!["t".to_owned()] };
            let mut built: Vec<(MapPlace, CoverageMap)> = slices
                .iter()
                .map(|slice| {
                    let place = MapPlace::Private(goal.clone(), SliceName::parse(slice).expect("a slice name"));
                    (place, CoverageMap { items: BTreeMap::from([(id(1), untested())]) })
                })
                .collect();
            let first = if in_fold {
                let place = MapPlace::PrivateFolded(goal.clone());
                built.insert(0, (place.clone(), CoverageMap { items: BTreeMap::from([(id(2), tested())]) }));
                place
            } else {
                let (place, map) = built.first_mut().expect("a slice map");
                map.items.insert(id(2), tested());
                place.clone()
            };
            let how = "with shipit store put coverage-map";
            let paths: Vec<String> = built
                .iter()
                .filter(|(_, map)| map.items.contains_key(&id(1)))
                .map(|(place, _)| place.path())
                .collect();
            let first = first.path();
            let newest = vec![(id(1), "a line".to_owned())];
            let refs: Vec<(MapPlace, &CoverageMap)> =
                built.iter().map(|(place, map)| (place.clone(), map)).collect();
            prop_assert_eq!(
                fold(&goal, None, (version, &newest), &refs),
                Err(vec![
                    format!(
                        "DW1 names no test in {}: name its tests there, or take it out, with shipit store put coverage-map",
                        paths.join(", ")
                    ),
                    format!(
                        "DW2 of {first} has no line in goal v{version}: ask the owner to restore the item, or take it out of {first} {how}"
                    ),
                ])
            );
        }
        #[test]
        fn a_printed_folded_file_parses_back_to_itself(
            folded in folds(),
            name in "[a-z][a-z0-9-]{0,8}",
        ) {
            let goal = GoalName::parse(&name).expect("a goal name");
            let printed = folded_toml(&goal, &folded);
            let header = format!(
                "# The done-when items of goal {name}, each with the tests that prove it. shipit complete wrote this file from the slices' coverage maps when the goal was completed.\n# If CI fails on a test named here: it was renamed (write its new name here) or removed (name here the test that now proves the item).\n# The words (goal, done-when, slice) are explained in docs/vocab.md of ShipIt: https://github.com/qhquanghuy/shipit\n"
            );
            prop_assert!(printed.starts_with(&header));
            let table = toml_table(printed.as_bytes()).expect("it prints valid toml");
            prop_assert_eq!(parse_folded(&table).expect("a printed folded file parses"), folded);
        }
        #[test]
        fn a_private_fold_is_carried_with_the_committed_second_line(
            folded in folds(),
            name in "[a-z][a-z0-9-]{0,8}",
            other in "[a-z][a-z0-9-]{0,8}",
            text in any::<String>(),
        ) {
            let goal = GoalName::parse(&name).expect("a goal name");
            let committed = folded_toml(&goal, &folded);
            prop_assert_eq!(committed_fold(&goal, &private_folded_toml(&goal, &folded)), committed.clone());
            prop_assert_eq!(committed_fold(&goal, &committed), committed);
            let other = GoalName::parse(&other).expect("a goal name");
            if other != goal {
                let theirs = private_folded_toml(&other, &folded);
                prop_assert_eq!(committed_fold(&goal, &theirs), theirs);
            }
            let by_hand = format!("goal = {}\n\n{}", json_string(&folded.goal), to_toml(&folded.map));
            prop_assert_eq!(committed_fold(&goal, &by_hand), by_hand.clone());
            prop_assert_eq!(committed_fold(&goal, &text), text.clone());
        }
        #[test]
        fn a_printed_map_parses_back_to_itself(
            items in proptest::collection::btree_map(
                1_u64..40,
                (
                    proptest::option::of(any::<String>().prop_filter("non-empty", |s| !s.is_empty())),
                    names_or_empty(),
                ),
                0..6,
            ),
        ) {
            let map = CoverageMap {
                items: items
                    .into_iter()
                    .filter_map(|(n, (text, tests))| {
                        Some((parse_done_when(&format!("DW{n}"))?, MapItem { text, tests }))
                    })
                    .collect(),
            };
            let printed = to_toml(&map);
            let table = toml_table(printed.as_bytes()).expect("it prints valid toml");
            prop_assert_eq!(parse_map_file(&table).expect("a printed map parses"), map);
        }
        #[test]
        fn a_name_with_a_done_when_id_is_refused(
            before in "[a-z ]{0,5}",
            case in prop::sample::select(vec!["dw", "DW", "Dw", "dW"]),
            digits in 0_u64..1000,
            after in "[a-z ]{0,5}",
        ) {
            let bad = format!("{before}{case}{digits}{after}");
            let mut table = Table::new();
            table.insert(
                "DW4".to_owned(),
                Value::Array(vec![Value::String("fine".to_owned()), Value::String(bad)]),
            );
            let problems = parse_map(&table).expect_err("an id in a name is refused");
            prop_assert_eq!(
                problems.iter().map(ToString::to_string).collect::<Vec<_>>(),
                vec![".DW4[1]: a test name must not carry a done-when id".to_owned()]
            );
            let mut fine = Table::new();
            fine.insert(
                "DW4".to_owned(),
                Value::Array(vec![Value::String(format!("{before}dwarf{after}"))]),
            );
            prop_assert!(parse_map(&fine).is_ok());
        }
    }

    fn map_of(items: Vec<(&str, MapItem)>) -> CoverageMap {
        CoverageMap {
            items: items
                .into_iter()
                .filter_map(|(key, item)| Some((parse_done_when(key)?, item)))
                .collect(),
        }
    }

    #[test]
    fn a_printed_map_escapes_u007f_and_keeps_its_shape() {
        let escaped = map_of(vec![(
            "DW1",
            MapItem {
                text: Some("say \"hi\" \\ \u{7f}".to_owned()),
                tests: Vec::new(),
            },
        )]);
        let printed = to_toml(&escaped);
        assert_eq!(
            printed,
            "[DW1]\ntext = \"say \\\"hi\\\" \\\\ \\u007F\"\ntests = []\n"
        );
        assert_eq!(
            parse_map_file(&toml_table(printed.as_bytes()).expect("toml")).expect("a map"),
            escaped
        );
        let two = map_of(vec![
            (
                "DW10",
                MapItem {
                    text: None,
                    tests: vec!["one".to_owned()],
                },
            ),
            (
                "DW2",
                MapItem {
                    text: Some("a".to_owned()),
                    tests: Vec::new(),
                },
            ),
        ]);
        assert_eq!(
            to_toml(&two),
            "[DW2]\ntext = \"a\"\ntests = []\n\n[DW10]\ntests = [\"one\"]\n"
        );
        assert_eq!(
            to_toml(&CoverageMap {
                items: BTreeMap::new()
            }),
            ""
        );
    }
    #[test]
    fn the_problems_of_a_broken_folded_file() {
        let table = toml_table(
            b"other = 1\nDW1 = [\"a\"]\n[DW2]\ntests = [\"a\"]\n[DW3]\ntext = \"x\"\ntests = []\n",
        )
        .expect("toml");
        let problems = parse_folded(&table).expect_err("broken");
        assert_eq!(
            problems.iter().map(ToString::to_string).collect::<Vec<_>>(),
            [
                ".goal: missing",
                ".other: must be a done-when id such as \"DW4\"",
                ".DW1: must be an object",
                ".DW2.text: missing",
                ".DW3: must be an array of non-empty strings",
            ]
        );
        let empty = toml_table(b"goal = \"\"\n").expect("toml");
        let problems = parse_folded(&empty).expect_err("empty goal line");
        assert_eq!(
            problems.iter().map(ToString::to_string).collect::<Vec<_>>(),
            [".goal: must be a non-empty string"]
        );
    }
    #[test]
    fn the_problems_of_a_broken_map() {
        let table = toml_table(
            b"DW4 = []\nDW5 = [\"a\", \"a\", \"\", 3]\nDW6 = \"x\"\nDW07 = [\"a\"]\nother = [\"a\"]\n[DW8]\ntext = \"\"\ntests = [\"a\", \"dw1\"]\nextra = 1\n[DW9]\ntext = \"x\"\n[DW10]\ntests = 3\n",
        )
        .expect("toml");
        let problems = parse_map(&table).expect_err("broken");
        assert_eq!(
            problems.iter().map(ToString::to_string).collect::<Vec<_>>(),
            [
                ".DW4: must list at least one test name",
                ".DW5[1]: \"a\" is listed twice",
                ".DW5[2]: must be a non-empty string",
                ".DW5[3]: must be a non-empty string",
                ".DW6: must be an array of non-empty strings",
                ".DW07: must be a done-when id such as \"DW4\"",
                ".other: must be a done-when id such as \"DW4\"",
                ".DW8.extra: unknown key",
                ".DW8.text: must be a non-empty string",
                ".DW8.tests[1]: a test name must not carry a done-when id",
                ".DW9.tests: missing",
                ".DW10.tests: must be an array of non-empty strings",
            ]
        );
    }
}
