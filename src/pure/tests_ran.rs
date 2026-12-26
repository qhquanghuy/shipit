use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::Value;

use crate::pure::baseline::is_adoption_file;
use crate::pure::coverage_map::CoverageMap;
use crate::pure::goal::{DoneWhen, GoalName, QualifiedDoneWhen, collapse, parse_done_when};
use crate::pure::repo_path::RepoPath;
use crate::pure::roadmap::SliceName;
use crate::pure::setup::SETUP_PATH;
use crate::pure::text::comma_list;

const MAP_DIR: &str = ".shipit/coverage/";
// A label in messages, never a path in a tree.
const PRIVATE_MAP_DIR: &str = ".git/shipit/coverage/";

// A map at `.shipit/coverage/<goal>/<slice>.toml`; any other path is no map.
pub(crate) fn parse_map_path(path: &str) -> Option<(GoalName, SliceName)> {
    let rest = path.strip_prefix(MAP_DIR)?.strip_suffix(".toml")?;
    let (goal, slice) = rest.split_once('/')?;
    Some((GoalName::parse(goal)?, SliceName::parse(slice)?))
}

pub(crate) fn map_path(goal: &GoalName, slice: &SliceName) -> String {
    format!("{MAP_DIR}{goal}/{slice}.toml")
}

// Where a map sits: a slice's own file while the goal runs, or the goal's folded file after it.
// A private one sits in the git folder and is never read from a tree, so `parse` never gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MapPlace {
    Slice(GoalName, SliceName),
    Folded(GoalName),
    Private(GoalName, SliceName),
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "complete uses it from commit 4")
    )]
    PrivateFolded(GoalName),
}

impl MapPlace {
    pub(crate) fn parse(path: &str) -> Option<Self> {
        if let Some((goal, slice)) = parse_map_path(path) {
            return Some(Self::Slice(goal, slice));
        }
        let rest = path.strip_prefix(MAP_DIR)?.strip_suffix(".toml")?;
        Some(Self::Folded(GoalName::parse(rest)?))
    }

    pub(crate) fn path(&self) -> String {
        match self {
            Self::Slice(goal, slice) => map_path(goal, slice),
            Self::Folded(goal) => format!("{MAP_DIR}{goal}.toml"),
            Self::Private(goal, slice) => format!("{PRIVATE_MAP_DIR}{goal}/{slice}.toml"),
            Self::PrivateFolded(goal) => format!("{PRIVATE_MAP_DIR}{goal}.toml"),
        }
    }

    pub(crate) fn goal(&self) -> &GoalName {
        match self {
            Self::Slice(goal, _)
            | Self::Folded(goal)
            | Self::Private(goal, _)
            | Self::PrivateFolded(goal) => goal,
        }
    }

    // The key of the coverage record and the name in the `coverage …:` line.
    pub(crate) fn label(&self) -> String {
        match self {
            Self::Slice(goal, slice) | Self::Private(goal, slice) => format!("{goal}/{slice}"),
            Self::Folded(goal) | Self::PrivateFolded(goal) => goal.to_string(),
        }
    }

    // How a gap of a fold is fixed in the map the place names.
    pub(crate) const fn way_out(&self) -> &'static str {
        match self {
            Self::Slice(..) | Self::Folded(_) => "in a plain pull request",
            Self::Private(..) => "with shipit store put coverage-map",
            // A private fold holds only items with tests: only an item the goal no longer has
            // reaches it.
            Self::PrivateFolded(_) => "by hand",
        }
    }
}

// The Nix build log puts `<derivation>> ` before every line.
fn without_log_prefix(line: &str) -> &str {
    match line.split_once("> ") {
        Some((word, rest)) if !word.is_empty() && !word.contains(char::is_whitespace) => rest,
        Some(_) | None => line,
    }
}

fn skipped(rest: &str) -> bool {
    let lower = rest.to_ascii_lowercase();
    lower.contains("# skip") || lower.contains("# todo")
}

fn passed_name(line: &str) -> Option<&str> {
    let line = line.trim();
    if let Some(rest) = line.strip_prefix("test ") {
        return rest.strip_suffix(" ... ok");
    }
    if let Some(rest) = line.strip_prefix("PASS ") {
        return rest.split_whitespace().last();
    }
    let rest = line.strip_prefix("ok ")?;
    let (number, name) = rest.split_once(' ')?;
    if number.is_empty() || !number.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let name = name.strip_prefix("- ").unwrap_or(name);
    (!skipped(name)).then_some(name)
}

// The forms are the contract of docs/formats.md, Test lines; a bats test holds its examples to this reader.
pub(crate) fn passed_tests(output: &str) -> BTreeSet<String> {
    output
        .lines()
        .filter_map(|line| passed_name(without_log_prefix(line)))
        .map(str::to_owned)
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Found {
    Ran,
    Missing,
    Ambiguous(Vec<String>),
}

// An equal name wins; else exactly one passed name that ends with `::<named>`.
pub(crate) fn find(named: &str, passed: &BTreeSet<String>) -> Found {
    if passed.contains(named) {
        return Found::Ran;
    }
    let tail = format!("::{named}");
    let matches: Vec<String> = passed
        .iter()
        .filter(|name| name.ends_with(&tail))
        .cloned()
        .collect();
    match matches.as_slice() {
        [] => Found::Missing,
        [_] => Found::Ran,
        [_, _, ..] => Found::Ambiguous(matches),
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Covered {
    pub(crate) place: MapPlace,
    pub(crate) items: Vec<(DoneWhen, usize)>,
}

impl Covered {
    // `coverage <goal>/<slice>: <goal>:DW4 ✓ (3 tests), ...`, or `coverage <goal>: …` for a folded file
    pub(crate) fn line(&self) -> String {
        let head = format!("coverage {}:", self.place.label());
        if self.items.is_empty() {
            return format!("{head} no done-when item");
        }
        let items = comma_list(self.items.iter().map(|(id, tests)| {
            let noun = if *tests == 1 { "test" } else { "tests" };
            format!(
                "{} ✓ ({tests} {noun})",
                QualifiedDoneWhen::of(self.place.goal(), *id)
            )
        }));
        format!("{head} {items}")
    }
}

pub(crate) type Maps = [(MapPlace, CoverageMap)];

pub(crate) fn verdict(maps: &Maps, passed: &BTreeSet<String>) -> Result<Vec<Covered>, Vec<String>> {
    let mut problems = Vec::new();
    let mut covered = Vec::new();
    for (place, map) in maps {
        let mut items = Vec::new();
        for (id, item) in &map.items {
            let names = &item.tests;
            if names.is_empty() {
                problems.push(format!(
                    "{}: names no test yet: list its tests in {}",
                    QualifiedDoneWhen::of(place.goal(), *id),
                    place.path()
                ));
            }
            for named in names {
                match find(named, passed) {
                    Found::Ran => {}
                    Found::Missing => {
                        let text = item
                            .text
                            .as_deref()
                            .map(|line| format!(" \"{line}\""))
                            .unwrap_or_default();
                        problems.push(format!(
                            "{}{text}: test not found: {named} ({}); if it was renamed, write its new name there; if it was removed, name there the test that now proves this item",
                            QualifiedDoneWhen::of(place.goal(), *id),
                            place.path()
                        ));
                    }
                    Found::Ambiguous(all) => problems.push(format!(
                        "{named}: matches several tests ({}): give the path",
                        comma_list(all)
                    )),
                }
            }
            items.push((*id, names.len()));
        }
        covered.push(Covered {
            place: place.clone(),
            items,
        });
    }
    if problems.is_empty() {
        Ok(covered)
    } else {
        Err(problems)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum MapRule {
    NotNeeded,
    Added,
    Missing,
}

// An empty change, a change of the setup file and the files the base lists alone, and an adoption
// (the setup file added since the merge base, with the CI job and .claude/settings.json only) need
// no map; any other change must add one, an empty map included. The branch `slice/<goal>/<slice>`
// names its own map, so another slice's map added, or an older one removed, does not count.
// The adoption signal is the merge base's, where check reads the base tip (check.rs, recheck.rs):
// when the base adopted after the fork no map is asked of a diff of the three files, and when the
// base dropped its setup after the fork a map is asked, which fails closed. Neither lets code skip
// a map, since the exemption covers only a diff of the three files.
pub(crate) fn map_rule(
    changes: &[(char, String)],
    own: Option<(&GoalName, &SliceName)>,
    setup_files: &[RepoPath],
) -> MapRule {
    let adopts = changes
        .iter()
        .any(|(status, path)| *status == 'A' && path == SETUP_PATH)
        && changes
            .iter()
            .all(|(_, path)| is_adoption_file(path.as_bytes()));
    if adopts
        || changes.iter().all(|(_, path)| {
            path == SETUP_PATH
                || setup_files
                    .iter()
                    .any(|listed| listed.touches(path.as_bytes()))
        })
    {
        return MapRule::NotNeeded;
    }
    let added: Vec<(GoalName, SliceName)> = changes
        .iter()
        .filter(|(status, _)| *status == 'A')
        .filter_map(|(_, path)| parse_map_path(path))
        .collect();
    let has_own = own.is_none_or(|(goal, slice)| added.contains(&(goal.clone(), slice.clone())));
    if added.is_empty() || !has_own {
        MapRule::Missing
    } else {
        MapRule::Added
    }
}

// What the store's roadmap and build plan add to the committed map; they are not in CI.
pub(crate) fn local_problems(
    map: &CoverageMap,
    meets: &[QualifiedDoneWhen],
    plan_block: Option<&CoverageMap>,
) -> Vec<String> {
    let mut problems = Vec::new();
    for item in meets {
        if !map.items.contains_key(&item.id) {
            problems.push(format!("{}: in meets but not in the map", item.id));
        }
    }
    for id in map.items.keys() {
        if !meets.iter().any(|item| item.id == *id) {
            problems.push(format!("{id}: in the map but not in meets"));
        }
    }
    if plan_block.is_some_and(|block| block.tests() != map.tests()) {
        problems.push(
            "the map differs from the build plan's \"## Done-when coverage\" block".to_owned(),
        );
    }
    problems
}

// The map held against the newest goal version, for the slice under check only: an id the goal does
// not have is the owner's to settle (ids are never renumbered); a text is compared with every run of
// whitespace read as one space; a bare item has no text to compare.
pub(crate) fn text_problems(
    map: &CoverageMap,
    version: u64,
    goal: &[(DoneWhen, String)],
) -> Vec<String> {
    map.items
        .iter()
        .filter_map(|(id, item)| {
            let Some((_, line)) = goal.iter().find(|(known, _)| known == id) else {
                return Some(format!(
                    "{id}: not a done-when item of goal v{version}: ids are never renumbered; ask the owner to restore the item or to rule on the slice"
                ));
            };
            let text = item.text.as_deref()?;
            (collapse(text) != *line).then(|| {
                format!("{id}: text differs from goal v{version}; copy its line: {line}")
            })
        })
        .collect()
}

// The change since the fork is the start's skeleton: the slice's own map added, or the base's map at
// that path replaced or kept as it was, and no test named in it yet. Anything more is work.
pub(crate) fn is_start_skeleton(
    changes: &[(char, String)],
    own: &str,
    map: Option<&CoverageMap>,
) -> bool {
    let only_own = match changes {
        [] => true,
        [(status, path)] => matches!(status, 'A' | 'M') && path == own,
        _ => false,
    };
    only_own && map.is_some_and(|map| map.items.values().all(|item| item.tests.is_empty()))
}

// The coverage record of one version for one slice: its key, the check line that wrote it, and how many tests each item of the slice's map named.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Tested {
    pub(crate) key: String,
    pub(crate) check: String,
    pub(crate) items: BTreeMap<DoneWhen, usize>,
}

pub(crate) fn recorded(doc: &Value, goal: &GoalName, slice: &SliceName) -> Option<Tested> {
    let key = doc.get("key")?.as_str()?.to_owned();
    let check = doc.get("check")?.as_str()?.to_owned();
    let items = doc
        .get("maps")
        .and_then(|maps| maps.get(format!("{goal}/{slice}")))
        .and_then(Value::as_object)
        .map(|map| {
            map.iter()
                .filter_map(|(id, names)| Some((parse_done_when(id)?, names.as_array()?.len())))
                .collect()
        })
        .unwrap_or_default();
    Some(Tested { key, check, items })
}

// Only a coverage line writes a record whose tests ran; any other setup line could write the file by hand.
pub(crate) fn is_coverage_line(line: &str) -> bool {
    let mut words = line.split_whitespace();
    matches!(
        (words.next(), words.next(), words.next()),
        (Some(program), Some("coverage"), Some("--")) if program.rsplit('/').next() == Some("shipit")
    )
}

#[derive(Debug, Serialize)]
pub(crate) struct CoverageRecord<'a> {
    kind: &'static str,
    version: u8,
    key: String,
    check: &'a str,
    maps: BTreeMap<String, BTreeMap<DoneWhen, &'a [String]>>,
    time: String,
    tool: String,
}

impl<'a> CoverageRecord<'a> {
    pub(crate) fn new(
        key: String,
        check: &'a str,
        maps: &'a Maps,
        (time, tool): (String, String),
    ) -> Self {
        Self {
            kind: "coverage",
            version: 1,
            key,
            check,
            maps: maps
                .iter()
                .map(|(place, map)| (place.label(), map.tests()))
                .collect(),
            time,
            tool,
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::pure::coverage_map::MapItem;

    fn goal(text: &str) -> GoalName {
        GoalName::parse(text).expect("a goal name")
    }

    fn slice(text: &str) -> SliceName {
        SliceName::parse(text).expect("a slice name")
    }

    fn texted_map(text: Option<&str>, names: &[&str]) -> CoverageMap {
        let mut items = BTreeMap::new();
        if let Some(id) = parse_done_when("DW4") {
            items.insert(
                id,
                MapItem {
                    text: text.map(str::to_owned),
                    tests: names.iter().map(|name| (*name).to_owned()).collect(),
                },
            );
        }
        CoverageMap { items }
    }

    fn map_of(names: &[&str]) -> CoverageMap {
        texted_map(None, names)
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn passed_lines_are_read_in_libtest_nextest_and_tap_forms(
            name in "[a-z][a-z0-9_:]{0,10}",
            words in "[a-z][a-z ]{0,9}",
            prefix in proptest::option::of("[a-z-]{1,8}"),
        ) {
            let lead = prefix.map(|word| format!("{word}> ")).unwrap_or_default();
            let tap = words.trim().to_owned();
            let output = format!(
                "{lead}test {name} ... ok\n{lead}        PASS [   0.004s] crate {name}\n{lead}ok 3 {tap}\n{lead}ok 4 - {tap}\n"
            );
            let found = passed_tests(&output);
            prop_assert!(found.contains(&name));
            prop_assert!(found.contains(&tap));
        }

        #[test]
        fn a_line_in_no_documented_form_never_counts(
            name in "[a-z][a-z0-9_:]{0,10}",
            head in "(Test|TEST|tests|pass|Pass|PASSED|FAIL|Ok|OK|oks|[A-Za-z]{1,6})"
                .prop_filter("a documented head", |word| !matches!(word.as_str(), "test" | "PASS" | "ok")),
            status in prop_oneof![Just("FAILED"), Just("ignored"), Just("bench")],
            number in "[0-9]{0,2}[a-z.-][0-9a-z]{0,2}",
            directive in prop_oneof![Just("# skip"), Just("# SKIP why"), Just("# todo"), Just("# Todo later")],
            prefix in proptest::option::of("[a-z-]{1,8}"),
            spaced in "[a-n]{1,4} [a-n]{1,4}",
        ) {
            let lead = prefix.map(|word| format!("{word}> ")).unwrap_or_default();
            let lines = [
                format!("{lead}{head} {name} ... ok"),
                format!("{lead}{head} [ 0.1s] crate {name}"),
                format!("{lead}test {name} ... {status}"),
                format!("{lead}not ok 1 {name}"),
                format!("{lead}ok {number} {name}"),
                format!("{lead}ok 2 {name} {directive}"),
                format!("{lead}ok 3 - {name} {directive}"),
                format!("{spaced}> test {name} ... ok"),
                format!("{spaced}> ok 4 {name}"),
                "test result: ok. 3 passed".to_owned(),
                "ok".to_owned(),
            ];
            prop_assert!(passed_tests(&lines.join("\n")).is_empty());
        }

        #[test]
        fn a_named_test_matches_exactly_or_as_a_unique_path_suffix(
            leaf in "[a-z][a-z0-9_]{0,8}",
            parents in proptest::collection::btree_set("[a-z]{1,4}", 0..4),
        ) {
            let passed: BTreeSet<String> = parents.iter().map(|parent| format!("{parent}::{leaf}")).collect();
            let found = find(&leaf, &passed);
            match passed.len() {
                0 => prop_assert_eq!(found, Found::Missing),
                1 => prop_assert_eq!(found, Found::Ran),
                _ => prop_assert_eq!(found, Found::Ambiguous(passed.iter().cloned().collect())),
            }
            let mut with_exact = passed;
            with_exact.insert(leaf.clone());
            prop_assert_eq!(find(&leaf, &with_exact), Found::Ran);
        }

        #[test]
        fn a_change_of_only_the_own_map_naming_no_test_is_the_start_skeleton(
            changes in proptest::collection::vec(
                (
                    prop_oneof![Just('A'), Just('M'), Just('D')],
                    prop_oneof![
                        Just(".shipit/coverage/demo/alpha.toml".to_owned()),
                        Just("src/x.rs".to_owned()),
                    ],
                ),
                0..3,
            ),
            items in proptest::option::of(proptest::collection::btree_map(
                1_u64..5,
                proptest::collection::vec("[a-z]{1,5}", 0..2),
                0..3,
            )),
        ) {
            let own = ".shipit/coverage/demo/alpha.toml";
            let map = items.as_ref().map(|items| CoverageMap {
                items: items
                    .iter()
                    .filter_map(|(n, tests)| {
                        Some((
                            parse_done_when(&format!("DW{n}"))?,
                            MapItem { text: None, tests: tests.clone() },
                        ))
                    })
                    .collect(),
            });
            let wanted = (changes.is_empty() || changes == [('A', own.to_owned())] || changes == [('M', own.to_owned())])
                && items.is_some_and(|items| items.values().all(Vec::is_empty));
            prop_assert_eq!(is_start_skeleton(&changes, own, map.as_ref()), wanted);
        }

        #[test]
        fn a_map_is_needed_unless_the_change_is_empty_or_setup_only(
            others in proptest::collection::vec("[a-z]{1,6}(/[a-z]{1,6}){0,2}", 0..3),
            statuses in proptest::collection::vec(prop_oneof![Just('A'), Just('M'), Just('D')], 3),
            with_map in any::<bool>(),
            with_setup in any::<bool>(),
            listed_changed in any::<bool>(),
            listed_dropped in any::<bool>(),
            above_changed in any::<bool>(),
        ) {
            let listed = RepoPath::parse("deny.toml").unwrap();
            let nested = RepoPath::parse("conf/lint.toml").unwrap();
            // The files the base lists; a path that only looks like one is a code change.
            let lists = if listed_dropped { Vec::new() } else { vec![listed, nested] };
            let mut changes: Vec<(char, String)> = others
                .iter()
                .zip(&statuses)
                .map(|(path, status)| (*status, format!("src/{path}")))
                .collect();
            if with_setup {
                changes.push(('M', ".config/shipit.toml".to_owned()));
            }
            if listed_changed {
                changes.push(('M', "deny.toml".to_owned()));
            }
            if above_changed {
                changes.push(('A', "conf".to_owned()));
            }
            if with_map {
                changes.push(('A', ".shipit/coverage/demo/beta.toml".to_owned()));
            }
            let code = !others.is_empty()
                || ((listed_changed || above_changed) && listed_dropped);
            let expected = if !code && !with_map {
                MapRule::NotNeeded
            } else if with_map {
                MapRule::Added
            } else {
                MapRule::Missing
            };
            prop_assert_eq!(map_rule(&changes, None, &lists), expected);
        }

        #[test]
        fn an_adoption_change_needs_no_map(
            setup in proptest::option::of(prop_oneof![Just('A'), Just('M')]),
            ci in proptest::option::of(prop_oneof![Just('A'), Just('M')]),
            permissions in proptest::option::of(prop_oneof![Just('A'), Just('M')]),
            others in proptest::collection::vec("src/[a-z]{1,6}", 0..2),
            with_map in any::<bool>(),
        ) {
            let mut changes: Vec<(char, String)> = Vec::new();
            for (status, path) in [
                (setup, ".config/shipit.toml"),
                (ci, ".github/workflows/shipit.yml"),
                (permissions, ".claude/settings.json"),
            ] {
                if let Some(status) = status {
                    changes.push((status, path.to_owned()));
                }
            }
            changes.extend(others.iter().map(|path| ('M', path.clone())));
            if with_map {
                changes.push(('A', ".shipit/coverage/demo/beta.toml".to_owned()));
            }
            let adoption = setup == Some('A') && others.is_empty() && !with_map;
            // Without the new rule the setup file alone is the only change that needs no map.
            let today_not_needed = others.is_empty()
                && !with_map
                && ci.is_none()
                && permissions.is_none();
            let expected = if adoption || today_not_needed {
                MapRule::NotNeeded
            } else if with_map {
                MapRule::Added
            } else {
                MapRule::Missing
            };
            prop_assert_eq!(map_rule(&changes, None, &[]), expected);
        }

        #[test]
        fn only_this_branchs_own_map_counts_as_the_added_map(
            other in "[a-z]{1,5}",
            removed in any::<bool>(),
            own_added in any::<bool>(),
        ) {
            let (demo, beta) = (goal("demo"), slice("beta"));
            let mut changes = vec![
                ('A', format!(".shipit/coverage/{other}/zz.toml")),
                ('M', "src/a.rs".to_owned()),
            ];
            if removed {
                changes.push(('D', ".shipit/coverage/v1/old.toml".to_owned()));
            }
            if own_added {
                changes.push(('A', ".shipit/coverage/demo/beta.toml".to_owned()));
            }
            let expected = if own_added { MapRule::Added } else { MapRule::Missing };
            prop_assert_eq!(map_rule(&changes, Some((&demo, &beta)), &[]), expected);
        }

        #[test]
        fn a_map_path_parses_back_to_its_goal_and_slice(
            g in "[a-z][a-z0-9-]{0,6}",
            s in "[a-z][a-z0-9-]{0,6}",
        ) {
            prop_assume!(s != "roadmap");
            let (goal, slice) = (goal(&g), slice(&s));
            prop_assert_eq!(parse_map_path(&map_path(&goal, &slice)), Some((goal.clone(), slice.clone())));
            prop_assert_eq!(parse_map_path(&format!(".shipit/coverage/{g}/{s}/x.toml")), None);
            prop_assert_eq!(parse_map_path(&format!(".shipit/coverage/{g}.toml")), None);
            let place = MapPlace::Slice(goal.clone(), slice);
            prop_assert_eq!(MapPlace::parse(&place.path()), Some(place));
            let folded = MapPlace::Folded(goal);
            prop_assert_eq!(MapPlace::parse(&folded.path()), Some(folded));
            prop_assert_eq!(MapPlace::parse(&format!(".shipit/coverage/{g}/{s}/x.toml")), None);
        }

        #[test]
        fn a_private_map_is_named_by_its_place_in_the_git_folder_and_recorded_like_a_slice_map(
            g in "[a-z][a-z0-9-]{0,6}",
            s in "[a-z][a-z0-9-]{0,6}",
        ) {
            prop_assume!(s != "roadmap");
            let (goal, slice) = (goal(&g), slice(&s));
            let private = MapPlace::Private(goal.clone(), slice.clone());
            prop_assert_eq!(private.path(), format!(".git/shipit/coverage/{g}/{s}.toml"));
            prop_assert_eq!(private.label(), MapPlace::Slice(goal.clone(), slice).label());
            prop_assert_eq!(private.goal(), &goal);
            prop_assert_eq!(MapPlace::parse(&private.path()), None);
        }

        #[test]
        fn a_private_fold_is_named_by_its_place_in_the_git_folder(g in "[a-z][a-z0-9-]{0,6}") {
            let goal = goal(&g);
            let private = MapPlace::PrivateFolded(goal.clone());
            let folded = MapPlace::Folded(goal);
            prop_assert_eq!(private.path(), format!(".git/shipit/coverage/{g}.toml"));
            prop_assert_eq!(private.label(), folded.label());
            prop_assert_eq!(private.goal(), folded.goal());
            prop_assert_eq!(MapPlace::parse(&private.path()), None);
        }
    }

    fn counts() -> impl Strategy<Value = BTreeMap<u64, usize>> {
        proptest::collection::btree_map(1..9_u64, 1..4_usize, 0..4)
    }

    fn map_from(counts: &BTreeMap<u64, usize>) -> CoverageMap {
        CoverageMap {
            items: counts
                .iter()
                .filter_map(|(n, count)| {
                    let id = parse_done_when(&format!("DW{n}"))?;
                    let text = (n % 2 == 1).then(|| format!("line {n}"));
                    let tests = (0..*count).map(|i| format!("test_{i}")).collect();
                    Some((id, MapItem { text, tests }))
                })
                .collect(),
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_coverage_record_reads_back_as_the_items_of_its_slice(
            mine in counts(),
            other in counts(),
            folded in counts(),
            key in "[0-9a-f]{40}",
            check in "[a-z ]{1,12}",
        ) {
            let (demo, beta) = (goal("demo"), slice("beta"));
            let maps = [
                (MapPlace::Slice(demo.clone(), beta.clone()), map_from(&mine)),
                (MapPlace::Slice(demo.clone(), slice("gamma")), map_from(&other)),
                (MapPlace::Folded(demo.clone()), map_from(&folded)),
            ];
            let record = CoverageRecord::new(key.clone(), &check, &maps, ("time".to_owned(), "tool".to_owned()));
            let doc = serde_json::to_value(record).expect("a record is JSON");
            let items = map_from(&mine)
                .items
                .iter()
                .map(|(id, item)| (*id, item.tests.len()))
                .collect();
            let shown = doc["maps"]["demo/beta"].as_object().expect("a map of arrays");
            prop_assert!(shown.values().all(Value::is_array));
            prop_assert_eq!(
                &doc["maps"]["demo"],
                &serde_json::to_value(map_from(&folded).tests()).expect("tests are JSON")
            );
            prop_assert_eq!(recorded(&doc, &demo, &beta), Some(Tested { key: key.clone(), check: check.clone(), items }));
            let elsewhere = recorded(&doc, &demo, &slice("delta")).map(|tested| tested.items);
            prop_assert_eq!(elsewhere, Some(BTreeMap::new()));
            let mut bare = doc;
            if let Some(object) = bare.as_object_mut() {
                object.remove("check");
            }
            prop_assert_eq!(recorded(&bare, &demo, &beta), None);
        }

        #[test]
        fn a_coverage_line_is_shipit_coverage_and_a_double_dash(
            dir in proptest::option::of("/[a-z]{1,5}(/[a-z]{1,5}){0,2}"),
            rest in "[a-z ]{0,10}",
            word in 0..4_usize,
            sub in prop::sample::select(vec!["coverage", "lint"]),
            dashes in any::<bool>(),
        ) {
            let words = ["shipit", "shipitx", "xshipit", "nix"];
            let program = words.get(word).copied().expect("a program word");
            let path = dir.map_or_else(|| program.to_owned(), |dir| format!("{dir}/{program}"));
            let dd = if dashes { "--" } else { "-x" };
            let line = format!("{path} {sub} {dd} {rest}");
            prop_assert_eq!(
                is_coverage_line(&line),
                program == "shipit" && sub == "coverage" && dashes
            );
        }

        #[test]
        fn a_map_item_text_is_held_against_the_newest_goal_line(
            goal in proptest::collection::btree_map(1_u64..20, "[a-z]{1,6}( [a-z]{1,6}){0,4}", 1..6),
            picks in proptest::collection::btree_map(1_u64..30, 0_u8..3, 0..6),
            gaps in proptest::collection::vec(prop::sample::select(vec![" ", "  ", "\t", "\n "]), 8),
            version in 1_u64..50,
        ) {
            let lines: Vec<(DoneWhen, String)> = goal
                .iter()
                .filter_map(|(n, line)| Some((parse_done_when(&format!("DW{n}"))?, line.clone())))
                .collect();
            let mut items = BTreeMap::new();
            let mut wanted = Vec::new();
            for (n, pick) in &picks {
                let id = parse_done_when(&format!("DW{n}")).expect("an id");
                let line = goal.get(n);
                let text = match (pick, line) {
                    (0, _) => None,
                    (1, Some(line)) => Some(
                        line.split(' ')
                            .zip(gaps.iter().cycle())
                            .flat_map(|(word, gap)| [word, gap])
                            .collect::<String>(),
                    ),
                    (_, Some(line)) => Some(format!("{line} x")),
                    (_, None) => Some("anything".to_owned()),
                };
                match line {
                    None => wanted.push(format!(
                        "DW{n}: not a done-when item of goal v{version}: ids are never renumbered; ask the owner to restore the item or to rule on the slice"
                    )),
                    Some(line) if *pick == 2 => wanted.push(format!(
                        "DW{n}: text differs from goal v{version}; copy its line: {line}"
                    )),
                    Some(_) => {}
                }
                items.insert(id, MapItem { text, tests: vec!["t".to_owned()] });
            }
            prop_assert_eq!(text_problems(&CoverageMap { items }, version, &lines), wanted);
        }
    }

    #[test]
    fn the_coverage_problems() {
        let maps = [(
            MapPlace::Slice(goal("demo"), slice("beta")),
            map_of(&["one", "two"]),
        )];
        let passed: BTreeSet<String> = ["a::two", "b::two", "one"].map(str::to_owned).into();
        assert_eq!(
            verdict(&maps, &passed),
            Err(vec![
                "two: matches several tests (a::two, b::two): give the path".to_owned()
            ])
        );
        let passed: BTreeSet<String> = ["a::two"].map(str::to_owned).into();
        assert_eq!(
            verdict(&maps, &passed),
            Err(vec![
                "demo:DW4: test not found: one (.shipit/coverage/demo/beta.toml); if it was renamed, write its new name there; if it was removed, name there the test that now proves this item".to_owned()
            ])
        );
        let folded = [(
            MapPlace::Folded(goal("demo")),
            texted_map(Some("The fourth item."), &["two"]),
        )];
        let passed: BTreeSet<String> = ["one"].map(str::to_owned).into();
        assert_eq!(
            verdict(&folded, &passed),
            Err(vec![
                "demo:DW4 \"The fourth item.\": test not found: two (.shipit/coverage/demo.toml); if it was renamed, write its new name there; if it was removed, name there the test that now proves this item".to_owned()
            ])
        );
        let passed: BTreeSet<String> = ["a::two"].map(str::to_owned).into();
        assert_eq!(
            verdict(&folded, &passed).expect("every test ran")[0].line(),
            "coverage demo: demo:DW4 ✓ (1 test)"
        );
        let passed: BTreeSet<String> = ["one", "a::two"].map(str::to_owned).into();
        let covered = verdict(&maps, &passed).expect("every test ran");
        assert_eq!(
            covered.iter().map(Covered::line).collect::<Vec<_>>(),
            ["coverage demo/beta: demo:DW4 ✓ (2 tests)"]
        );
        let empty = [(
            MapPlace::Slice(goal("demo"), slice("beta")),
            CoverageMap {
                items: BTreeMap::new(),
            },
        )];
        assert_eq!(
            verdict(&empty, &passed).expect("nothing to confirm")[0].line(),
            "coverage demo/beta: no done-when item"
        );
        let meets = [QualifiedDoneWhen::parse("demo:DW2").expect("an id")];
        let skeleton = texted_map(Some("x"), &[]);
        assert_eq!(
            verdict(
                &[(MapPlace::Slice(goal("demo"), slice("beta")), skeleton)],
                &passed
            ),
            Err(vec![
                "demo:DW4: names no test yet: list its tests in .shipit/coverage/demo/beta.toml"
                    .to_owned()
            ])
        );
        let texted = texted_map(Some("x"), &["one"]);
        let meets_dw4 = [QualifiedDoneWhen::parse("demo:DW4").expect("an id")];
        assert_eq!(
            local_problems(&texted, &meets_dw4, Some(&map_of(&["one"]))),
            Vec::<String>::new()
        );
        let problems = local_problems(&map_of(&["one"]), &meets, Some(&map_of(&["two"])));
        assert_eq!(
            problems,
            [
                "DW2: in meets but not in the map",
                "DW4: in the map but not in meets",
                "the map differs from the build plan's \"## Done-when coverage\" block",
            ]
        );
    }
}
