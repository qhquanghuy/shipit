use std::fmt;

use serde::Serialize;
use serde_json::Value;

use crate::pure::goal::GoalName;
use crate::pure::roadmap::SliceName;
use crate::pure::setup::Cap;
use crate::pure::setup_source::SetupSource;
use crate::pure::stands_on::Below;

// The documents of a receipt file: more or fewer than one make it invalid, so all are read.
pub(crate) fn json_values(bytes: &[u8]) -> Option<Vec<Value>> {
    serde_json::Deserializer::from_slice(bytes)
        .into_iter::<Value>()
        .collect::<Result<Vec<_>, _>>()
        .ok()
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub(crate) struct Oid(String);

impl Oid {
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let hex = text.bytes().all(|byte| byte.is_ascii_hexdigit());
        (hex && matches!(text.len(), 40 | 64)).then(|| Self(text.to_owned()))
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Oid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Serialize)]
struct ReceiptSize {
    files: u64,
    cap: Cap,
}

// The setup was changed by the slice itself, and nothing else was: the owner approves it by
// merging (docs/setup.md).
#[derive(Debug, Serialize)]
struct SetupChange {
    setup_change: bool,
    setup_fields: Vec<String>,
}

// Who named the base of a check. A record can change or go after the check, so a check that counted
// from one cannot be written without the slice whose record it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum BaseFrom {
    Setup,
    Flag,
    Record(GoalName, SliceName),
}

// The ref the slice was compared with (the full name) and the commit it was at.
#[derive(Debug)]
pub(crate) struct BaseUsed {
    pub(crate) name: String,
    pub(crate) commit: Oid,
    pub(crate) from: BaseFrom,
}

// The setup a check ran with. A committed one is in the tree the receipt is keyed by; a private
// one is not, so the hash of its bytes is kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SetupUsed {
    Committed,
    Private { setup: Oid },
}

// The private coverage map a check ran with: per slice, so apart from the setup. No hash: the
// slice had no map file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MapUsed {
    pub(crate) goal: GoalName,
    pub(crate) slice: SliceName,
    pub(crate) hash: Option<Oid>,
}

// Why a receipt of this content no longer counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stale {
    Setup,
    Record,
}

impl Stale {
    pub(crate) const fn reason(self) -> &'static str {
        match self {
            Self::Setup => "the private setup changed after this check",
            Self::Record => "the record of what the slice stands on changed after this check",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Counted {
    Missing,
    Stale(Stale),
    Valid(Valid),
}

#[derive(Debug, Serialize)]
struct SetupKeys {
    setup_source: SetupSource,
    #[serde(skip_serializing_if = "Option::is_none")]
    setup_hash: Option<Oid>,
}

impl From<SetupUsed> for SetupKeys {
    fn from(used: SetupUsed) -> Self {
        match used {
            SetupUsed::Committed => Self {
                setup_source: SetupSource::Committed,
                setup_hash: None,
            },
            SetupUsed::Private { setup } => Self {
                setup_source: SetupSource::Private,
                setup_hash: Some(setup),
            },
        }
    }
}

#[derive(Debug, Serialize)]
struct MapKeys {
    map_slice: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    map_hash: Option<Oid>,
}

impl From<MapUsed> for MapKeys {
    fn from(used: MapUsed) -> Self {
        Self {
            map_slice: format!("{}/{}", used.goal, used.slice),
            map_hash: used.hash,
        }
    }
}

// Field order is the file's order (docs/store.md).
#[derive(Debug, Serialize)]
pub(crate) struct CheckReceipt {
    kind: &'static str,
    version: u8,
    key: Oid,
    commit: Oid,
    base_ref: String,
    base_commit: Oid,
    base_given: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    stacked_slice: Option<String>,
    size: ReceiptSize,
    commands: Vec<String>,
    #[serde(flatten)]
    setup: SetupKeys,
    #[serde(flatten)]
    map: Option<MapKeys>,
    #[serde(flatten)]
    setup_change: Option<SetupChange>,
    time: String,
    tool: String,
}

impl CheckReceipt {
    pub(crate) fn new(
        (tree, commit): (Oid, Oid),
        base: BaseUsed,
        (files, cap): (u64, Cap),
        (commands, setup, map): (Vec<String>, SetupUsed, Option<MapUsed>),
        setup_fields: Option<Vec<String>>,
        time: String,
    ) -> Self {
        Self {
            kind: "check",
            version: 1,
            key: tree,
            commit,
            base_ref: base.name,
            base_commit: base.commit,
            base_given: base.from == BaseFrom::Flag,
            stacked_slice: match base.from {
                BaseFrom::Setup | BaseFrom::Flag => None,
                BaseFrom::Record(goal, slice) => Some(format!("{goal}/{slice}")),
            },
            size: ReceiptSize { files, cap },
            commands,
            setup: setup.into(),
            map: map.map(Into::into),
            setup_change: setup_fields.map(|setup_fields| SetupChange {
                setup_change: true,
                setup_fields,
            }),
            time,
            tool: format!("shipit {}", env!("CARGO_PKG_VERSION")),
        }
    }
}

// What verify reads from a valid receipt: whether the slice changed the setup, and the ref
// `--base` named when the receipt says it was given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Valid {
    setup_change: bool,
    given_base: Option<String>,
}

// Valid only for exactly one value: an object with kind "check", version 1 and key equal to the
// tree. A receipt without `base_given`, or with one that is not a boolean, is an old receipt:
// the base was not given.
fn receipt_validity(docs: Option<&[Value]>, tree: &Oid) -> Option<Valid> {
    let Some([doc]) = docs else {
        return None;
    };
    let valid = doc.get("kind").and_then(Value::as_str) == Some("check")
        && doc.get("version").and_then(Value::as_f64) == Some(1.0)
        && doc.get("key").and_then(Value::as_str) == Some(tree.as_str());
    valid.then(|| Valid {
        setup_change: doc.get("setup_change") == Some(&Value::Bool(true)),
        given_base: if doc.get("base_given") == Some(&Value::Bool(true)) {
            doc.get("base_ref")
                .and_then(Value::as_str)
                .map(str::to_owned)
        } else {
            None
        },
    })
}

// A receipt with no `setup_source` was written before it was recorded (0.3.1), when every setup
// was committed. A switch of source also ends a receipt: its checks ran with another setup.
pub(crate) fn receipt_state(
    docs: Option<&[Value]>,
    tree: &Oid,
    now: Option<&SetupUsed>,
) -> Counted {
    let Some(valid) = receipt_validity(docs, tree) else {
        return Counted::Missing;
    };
    let Some(recorded) = docs.and_then(<[_]>::first).and_then(recorded_setup) else {
        return Counted::Missing;
    };
    match now {
        Some(now) if *now != recorded => Counted::Stale(Stale::Setup),
        Some(_) | None => Counted::Valid(valid),
    }
}

fn recorded_setup(doc: &Value) -> Option<SetupUsed> {
    let Some(source) = doc.get("setup_source") else {
        return Some(SetupUsed::Committed);
    };
    match source.as_str()? {
        "committed" => Some(SetupUsed::Committed),
        "private" => doc
            .get("setup_hash")
            .and_then(Value::as_str)
            .and_then(Oid::parse)
            .map(|setup| SetupUsed::Private { setup }),
        _ => None,
    }
}

// A changed map reads as a changed setup: the design's one message for both. A check that counted
// from a record left the changes of the slice below out, so it ends with that record.
pub(crate) fn judged_receipt(
    docs: Option<&[Value]>,
    tree: &Oid,
    now: Option<&SetupUsed>,
    map_now: impl Fn(&GoalName, &SliceName) -> Option<Oid>,
    below_now: impl Fn(&GoalName, &SliceName) -> Option<Below>,
) -> Counted {
    let doc = docs.and_then(<[_]>::first);
    let (Ok(map), Ok(stacked)) = (
        doc.map_or(Ok(None), recorded_map),
        doc.map_or(Ok(None), |doc| recorded_slice(doc, "stacked_slice")),
    ) else {
        return Counted::Missing;
    };
    let state = receipt_state(docs, tree, now);
    if now.is_none() || !matches!(state, Counted::Valid(_)) {
        return state;
    }
    if map.is_some_and(|map| map_now(&map.goal, &map.slice) != map.hash) {
        return Counted::Stale(Stale::Setup);
    }
    let changed = |(goal, slice): (GoalName, SliceName)| {
        !below_now(&goal, &slice)
            .is_some_and(|below| doc.is_some_and(|doc| counted_from(doc, &below)))
    };
    if stacked.is_some_and(changed) {
        return Counted::Stale(Stale::Record);
    }
    state
}

fn counted_from(doc: &Value, below: &Below) -> bool {
    let text_of = |name: &str| doc.get(name).and_then(Value::as_str);
    text_of("base_ref") == Some(&below.base_ref().full())
        && text_of("base_commit") == Some(below.commit.as_str())
}

// No key: none recorded. One that does not read is a garbled receipt.
fn recorded_slice(doc: &Value, name: &str) -> Result<Option<(GoalName, SliceName)>, ()> {
    doc.get(name)
        .map(|value| {
            let (goal, slice) = value.as_str()?.split_once('/')?;
            Some((GoalName::parse(goal)?, SliceName::parse(slice)?))
        })
        .map(|read| read.ok_or(()))
        .transpose()
}

// No map keys: no map recorded. Keys that do not read are a garbled receipt.
pub(crate) fn recorded_map(doc: &Value) -> Result<Option<MapUsed>, ()> {
    let hash = doc.get("map_hash");
    let Some((goal, slice)) = recorded_slice(doc, "map_slice")? else {
        return if hash.is_none() { Ok(None) } else { Err(()) };
    };
    let hash = match hash {
        None => None,
        Some(value) => Some(value.as_str().and_then(Oid::parse).ok_or(())?),
    };
    Ok(Some(MapUsed { goal, slice, hash }))
}

pub(crate) fn valid_line(short: &str, valid: &Valid) -> String {
    let mut notes: Vec<String> = Vec::new();
    if valid.setup_change {
        notes.push("setup change".to_owned());
    }
    if let Some(base_ref) = &valid.given_base {
        notes.push(format!("--base {base_ref}"));
    }
    if notes.is_empty() {
        format!("valid receipt for {short}")
    } else {
        format!("valid receipt for {short} ({})", notes.join("; "))
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::pure::testing::{cap, name, oid};

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_receipt_is_valid_for_its_key_and_for_no_other(
            a in "[0-9a-f]{40}",
            b in "[0-9a-f]{40}",
        ) {
            prop_assume!(a != b);
            let (a, b) = (Oid::parse(&a).expect("hex"), Oid::parse(&b).expect("hex"));
            let docs = [receipt_for(a.clone())];
            prop_assert_eq!(receipt_validity(Some(&docs), &a), Some(plain()));
            prop_assert_eq!(receipt_validity(Some(&docs), &b), None);
        }

        #[test]
        fn a_kind_other_than_check_is_invalid(kind in "[a-z]{0,8}") {
            prop_assume!(kind != "check");
            let key = "a".repeat(40);
            let text = format!("{{\"kind\":\"{kind}\",\"version\":1,\"key\":\"{key}\"}}");
            prop_assert!(!valid(&parsed(&text), &oid('a')));
        }

        #[test]
        fn a_version_other_than_1_is_invalid(version in any::<i64>()) {
            prop_assume!(version != 1);
            let key = "a".repeat(40);
            let text = format!("{{\"kind\":\"check\",\"version\":{version},\"key\":\"{key}\"}}");
            prop_assert!(!valid(&parsed(&text), &oid('a')));
        }

        #[test]
        fn an_oid_is_exactly_40_or_64_hex_digits(
            text in prop_oneof!["[0-9a-fA-Fg ]{0,70}", "\\PC{0,80}"],
        ) {
            let expected = matches!(text.len(), 40 | 64)
                && text.bytes().all(|byte| byte.is_ascii_hexdigit());
            prop_assert_eq!(Oid::parse(&text).is_some(), expected);
        }

        #[test]
        fn any_40_or_64_hex_digits_are_an_oid(
            text in prop_oneof!["[0-9a-f]{40}", "[0-9a-f]{64}"],
        ) {
            prop_assert_eq!(Oid::parse(&text).map(|oid| oid.to_string()), Some(text));
        }

        #[test]
        fn a_missing_base_given_reads_as_not_given(
            base_ref in "[a-z/]{1,12}",
            mark in proptest::sample::select(vec![
                None, Some("true"), Some("false"), Some("1"), Some("\"true\""), Some("null"),
            ]),
        ) {
            let key = "a".repeat(40);
            let given = mark.map_or_else(String::new, |mark| format!(",\"base_given\":{mark}"));
            let text = format!(
                "{{\"kind\":\"check\",\"version\":1,\"key\":\"{key}\",\"base_ref\":\"{base_ref}\"{given}}}"
            );
            let expected = (mark == Some("true")).then_some(base_ref);
            prop_assert_eq!(
                receipt_validity(Some(&parsed(&text)), &oid('a')),
                Some(Valid { setup_change: false, given_base: expected })
            );
        }
    }

    // The setup keys of a receipt, and what they read as: None for a garbled one.
    fn recorded_setup() -> impl Strategy<Value = (String, Option<SetupUsed>)> {
        let hash = || proptest::sample::select(vec!['1', '2']);
        prop_oneof![
            Just((String::new(), Some(SetupUsed::Committed))),
            Just((
                ",\"setup_source\":\"committed\"".to_owned(),
                Some(SetupUsed::Committed)
            )),
            hash().prop_map(|c| (
                format!(
                    ",\"setup_source\":\"private\",\"setup_hash\":\"{}\"",
                    oid(c)
                ),
                Some(SetupUsed::Private { setup: oid(c) })
            )),
            Just((",\"setup_source\":\"private\"".to_owned(), None)),
            "[0-9a-z]{0,39}".prop_map(|bad| (
                format!(",\"setup_source\":\"private\",\"setup_hash\":\"{bad}\""),
                None
            )),
            "[a-z]{0,10}"
                .prop_filter("an unknown word", |word| word != "committed"
                    && word != "private")
                .prop_map(|word| (format!(",\"setup_source\":\"{word}\""), None)),
            Just((",\"setup_source\":null".to_owned(), None)),
        ]
    }

    fn setup_now() -> impl Strategy<Value = Option<SetupUsed>> {
        prop_oneof![
            Just(None),
            Just(Some(SetupUsed::Committed)),
            proptest::sample::select(vec!['1', '2'])
                .prop_map(|c| Some(SetupUsed::Private { setup: oid(c) })),
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_receipt_counts_only_with_the_setup_it_was_checked_with(
            (keys, recorded) in recorded_setup(),
            now in setup_now(),
        ) {
            let key = "a".repeat(40);
            let text = format!("{{\"kind\":\"check\",\"version\":1,\"key\":\"{key}\"{keys}}}");
            let expected = match recorded {
                None => Counted::Missing,
                Some(recorded) => match &now {
                    Some(now) if *now != recorded => Counted::Stale(Stale::Setup),
                    Some(_) | None => Counted::Valid(plain()),
                },
            };
            prop_assert_eq!(
                receipt_state(Some(&parsed(&text)), &oid('a'), now.as_ref()),
                expected
            );
        }
    }

    #[derive(Debug, Clone)]
    enum MapKeys {
        None,
        Map(Option<char>),
        Garbled(String),
    }

    fn map_keys() -> impl Strategy<Value = MapKeys> {
        let hash = || proptest::sample::select(vec!['1', '2']);
        prop_oneof![
            Just(MapKeys::None),
            proptest::option::of(hash()).prop_map(MapKeys::Map),
            prop_oneof![
                Just(",\"map_slice\":\"demo\"".to_owned()),
                Just(",\"map_slice\":\"demo/alpha/x\"".to_owned()),
                Just(",\"map_slice\":7".to_owned()),
                hash().prop_map(|c| format!(",\"map_hash\":\"{}\"", oid(c))),
                "[0-9a-z]{0,39}".prop_map(|bad| format!(
                    ",\"map_slice\":\"demo/alpha\",\"map_hash\":\"{bad}\""
                )),
            ]
            .prop_map(MapKeys::Garbled),
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_receipt_counts_only_with_the_map_it_was_checked_with(
            (setup_keys, _) in recorded_setup().prop_filter("setup keys that read", |(_, recorded)| recorded.is_some()),
            map in map_keys(),
            now in setup_now(),
            map_now in proptest::option::of(proptest::sample::select(vec!['1', '2'])),
        ) {
            let key = "a".repeat(40);
            let keys = match &map {
                MapKeys::None => String::new(),
                MapKeys::Map(None) => ",\"map_slice\":\"demo/alpha\"".to_owned(),
                MapKeys::Map(Some(c)) => format!(",\"map_slice\":\"demo/alpha\",\"map_hash\":\"{}\"", oid(*c)),
                MapKeys::Garbled(keys) => keys.clone(),
            };
            let text = format!("{{\"kind\":\"check\",\"version\":1,\"key\":\"{key}\"{setup_keys}{keys}}}");
            let docs = parsed(&text);
            // Another slice's map is never this receipt's.
            let map_hash_now = |goal: &GoalName, slice: &SliceName| {
                if goal.to_string() == "demo" && slice.to_string() == "alpha" {
                    map_now.map(oid)
                } else {
                    Some(oid('3'))
                }
            };
            let state = receipt_state(Some(&docs), &oid('a'), now.as_ref());
            let expected = match &map {
                MapKeys::Garbled(_) => Counted::Missing,
                MapKeys::Map(hash)
                    if matches!(state, Counted::Valid(_))
                        && now.is_some()
                        && hash.map(oid) != map_now.map(oid) =>
                {
                    Counted::Stale(Stale::Setup)
                }
                MapKeys::None | MapKeys::Map(_) => state,
            };
            prop_assert_eq!(
                judged_receipt(Some(&docs), &oid('a'), now.as_ref(), map_hash_now, |_goal, _slice| None),
                expected
            );
        }

        #[test]
        fn a_receipt_counted_from_a_record_counts_only_while_that_record_says_the_same(
            slice in proptest::sample::select(vec![
                None, Some("\"demo/beta\""), Some("\"demo\""), Some("\"demo/beta/x\""), Some("7"),
            ]),
            now in setup_now(),
            record in proptest::option::of((
                proptest::sample::select(vec!["alpha", "gamma"]),
                proptest::sample::select(vec!['c', 'd']),
            )),
        ) {
            let (key, commit) = (oid('a'), oid('c'));
            let of = slice.map_or_else(String::new, |of| format!(",\"stacked_slice\":{of}"));
            let docs = parsed(&format!(
                "{{\"kind\":\"check\",\"version\":1,\"key\":\"{key}\",\
                 \"base_ref\":\"refs/heads/slice/demo/alpha\",\"base_commit\":\"{commit}\"{of}}}"
            ));
            let below = |slice: &str, commit: char| Below {
                slice: SliceName::parse(slice).expect("a slice name"),
                branch: name(&format!("slice/demo/{slice}")),
                commit: oid(commit),
            };
            // Another slice's record is never this receipt's.
            let below_now = |goal: &GoalName, slice: &SliceName| {
                if goal.to_string() == "demo" && slice.to_string() == "beta" {
                    record.map(|(slice, commit)| below(slice, commit))
                } else {
                    Some(below("alpha", 'c'))
                }
            };
            let state = receipt_state(Some(&docs), &key, now.as_ref());
            let expected = match slice {
                Some("\"demo/beta\"")
                    if matches!(state, Counted::Valid(_))
                        && now.is_some()
                        && record != Some(("alpha", 'c')) =>
                {
                    Counted::Stale(Stale::Record)
                }
                None | Some("\"demo/beta\"") => state,
                Some(_) => Counted::Missing,
            };
            prop_assert_eq!(
                judged_receipt(Some(&docs), &key, now.as_ref(), |_goal, _slice| None, below_now),
                expected
            );
        }
    }

    #[test]
    fn a_private_receipt_names_its_map_after_the_setup_hash() {
        let (a, b) = ("a".repeat(40), "b".repeat(40));
        let written = |hash: Option<Oid>| {
            let receipt = CheckReceipt::new(
                (oid('a'), oid('b')),
                base(false),
                (3, cap(60)),
                (
                    vec!["true".to_owned()],
                    SetupUsed::Private { setup: oid('a') },
                    Some(MapUsed {
                        goal: GoalName::parse("demo").expect("a goal name"),
                        slice: SliceName::parse("alpha").expect("a slice name"),
                        hash,
                    }),
                ),
                None,
                "2026-11-21T10:00:00Z".to_owned(),
            );
            serde_json::to_string(&receipt).expect("serializes")
        };
        let text = written(Some(oid('b')));
        assert!(
            text.contains(&format!(
                "\"setup_source\":\"private\",\"setup_hash\":\"{a}\",\"map_slice\":\"demo/alpha\",\"map_hash\":\"{b}\",\"time\":"
            )),
            "{text}"
        );
        let text = written(None);
        assert!(
            text.contains("\"map_slice\":\"demo/alpha\",\"time\":"),
            "{text}"
        );
    }

    fn base(given: bool) -> BaseUsed {
        BaseUsed {
            name: "refs/heads/main".to_owned(),
            commit: oid('c'),
            from: if given {
                BaseFrom::Flag
            } else {
                BaseFrom::Setup
            },
        }
    }

    fn plain() -> Valid {
        Valid {
            setup_change: false,
            given_base: None,
        }
    }

    fn receipt(tree: Oid, setup_fields: Option<Vec<String>>) -> CheckReceipt {
        receipt_given(tree, setup_fields, false)
    }

    fn receipt_given(tree: Oid, setup_fields: Option<Vec<String>>, given: bool) -> CheckReceipt {
        receipt_with(tree, setup_fields, given, SetupUsed::Committed)
    }

    fn receipt_with(
        tree: Oid,
        setup_fields: Option<Vec<String>>,
        given: bool,
        setup: SetupUsed,
    ) -> CheckReceipt {
        CheckReceipt::new(
            (tree, oid('b')),
            base(given),
            (3, cap(60)),
            (vec!["true".to_owned()], setup, None),
            setup_fields,
            "2026-11-21T10:00:00Z".to_owned(),
        )
    }

    fn receipt_for(tree: Oid) -> Value {
        let text = serde_json::to_string(&receipt(tree, None)).expect("serializes");
        serde_json::from_str(&text).expect("reads back")
    }

    fn parsed(text: &str) -> Vec<Value> {
        json_values(text.as_bytes()).expect("valid JSON")
    }

    fn valid(docs: &[Value], tree: &Oid) -> bool {
        receipt_validity(Some(docs), tree).is_some()
    }

    #[test]
    fn no_file_is_no_receipt() {
        assert_eq!(receipt_validity(None, &oid('a')), None);
    }

    #[test]
    fn receipts_of_the_wrong_shape_are_invalid() {
        let key = "a".repeat(40);
        let bad = [
            "[]".to_owned(),
            "null".to_owned(),
            "\"text\"".to_owned(),
            "42".to_owned(),
            String::new(),
            format!("{{\"kind\":\"check\",\"version\":\"1\",\"key\":\"{key}\"}}"),
            "{\"kind\":\"check\",\"version\":1}".to_owned(),
            format!("{{\"version\":1,\"key\":\"{key}\"}}"),
            format!(
                "{{\"kind\":\"check\",\"version\":1,\"key\":\"{key}\"}}{{\"kind\":\"check\",\"version\":1,\"key\":\"{key}\"}}"
            ),
        ];
        for text in &bad {
            assert!(!valid(&parsed(text), &oid('a')), "{text} must be invalid");
        }
    }

    #[test]
    fn a_version_written_as_1_point_0_is_valid_as_in_jq() {
        let key = "a".repeat(40);
        let text = format!("{{\"kind\":\"check\",\"version\":1.0,\"key\":\"{key}\"}}");
        assert!(valid(&parsed(&text), &oid('a')));
    }

    #[test]
    fn the_receipt_serializes_in_the_documented_order() {
        let (a, b, c) = ("a".repeat(40), "b".repeat(40), "c".repeat(40));
        let tool = env!("CARGO_PKG_VERSION");
        assert_eq!(
            serde_json::to_string(&receipt(oid('a'), None)).ok(),
            Some(format!(
                "{{\"kind\":\"check\",\"version\":1,\"key\":\"{a}\",\"commit\":\"{b}\",\
                 \"base_ref\":\"refs/heads/main\",\"base_commit\":\"{c}\",\"base_given\":false,\
                 \"size\":{{\"files\":3,\"cap\":60}},\"commands\":[\"true\"],\
                 \"setup_source\":\"committed\",\
                 \"time\":\"2026-11-21T10:00:00Z\",\"tool\":\"shipit {tool}\"}}"
            ))
        );
        let stacked = CheckReceipt::new(
            (oid('a'), oid('b')),
            BaseUsed {
                name: "refs/heads/slice/demo/alpha".to_owned(),
                commit: oid('c'),
                from: BaseFrom::Record(
                    GoalName::parse("demo").expect("a goal name"),
                    SliceName::parse("beta").expect("a slice name"),
                ),
            },
            (3, cap(60)),
            (vec!["true".to_owned()], SetupUsed::Committed, None),
            None,
            "2026-11-21T10:00:00Z".to_owned(),
        );
        let text = serde_json::to_string(&stacked).expect("serializes");
        assert!(
            text.contains("\"base_given\":false,\"stacked_slice\":\"demo/beta\",\"size\":"),
            "{text}"
        );
        let private = receipt_with(
            oid('a'),
            None,
            false,
            SetupUsed::Private { setup: oid('a') },
        );
        let text = serde_json::to_string(&private).expect("serializes");
        assert!(
            text.contains(&format!(
                "\"commands\":[\"true\"],\"setup_source\":\"private\",\"setup_hash\":\"{a}\",\"time\":"
            )),
            "{text}"
        );
    }

    #[test]
    fn a_setup_change_is_marked_with_its_fields_and_verify_sees_the_mark() {
        let marked = receipt(oid('a'), Some(vec!["cap".to_owned(), "check".to_owned()]));
        let text = serde_json::to_string(&marked).expect("serializes");
        assert!(
            text.contains("\"commands\":[\"true\"],\"setup_source\":\"committed\",\"setup_change\":true,\"setup_fields\":[\"cap\",\"check\"],\"time\""),
            "{text}"
        );
        assert_eq!(
            receipt_validity(Some(&parsed(&text)), &oid('a')),
            Some(Valid {
                setup_change: true,
                given_base: None
            })
        );
    }

    #[test]
    fn a_receipt_made_with_base_reads_back_as_given() {
        let text = serde_json::to_string(&receipt_given(oid('a'), None, true)).expect("serializes");
        assert_eq!(
            receipt_validity(Some(&parsed(&text)), &oid('a')),
            Some(Valid {
                setup_change: false,
                given_base: Some("refs/heads/main".to_owned())
            })
        );
    }

    #[test]
    fn valid_line_forms() {
        let line = |setup_change, given: Option<&str>| {
            valid_line(
                "abc1234",
                &Valid {
                    setup_change,
                    given_base: given.map(str::to_owned),
                },
            )
        };
        assert_eq!(line(false, None), "valid receipt for abc1234");
        assert_eq!(line(true, None), "valid receipt for abc1234 (setup change)");
        assert_eq!(
            line(false, Some("refs/heads/main")),
            "valid receipt for abc1234 (--base refs/heads/main)"
        );
        assert_eq!(
            line(true, Some("refs/heads/main")),
            "valid receipt for abc1234 (setup change; --base refs/heads/main)"
        );
    }

    #[test]
    fn only_the_boolean_true_marks_a_setup_change() {
        let key = "a".repeat(40);
        for mark in ["false", "1", "\"true\"", "null"] {
            let text = format!(
                "{{\"kind\":\"check\",\"version\":1,\"key\":\"{key}\",\"setup_change\":{mark}}}"
            );
            assert_eq!(
                receipt_validity(Some(&parsed(&text)), &oid('a')),
                Some(plain()),
                "{mark}"
            );
        }
    }
}
