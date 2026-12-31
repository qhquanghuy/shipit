use serde::Serialize;
use serde_json::{Map, Value};

use crate::pure::receipt::Oid;
use crate::pure::review::ReceiptKind;
use crate::pure::roadmap::SliceName;
use crate::pure::store_path::OwnerFile;

// One write_all of at most this many bytes, newline included, is not interleaved with another
// writer's line.
const MAX_LINE: usize = 4096;

// The two kinds of `shipped` share one event name; a slice ships with the commit that merged it,
// a proof step with its evidence, so no entry holds both or neither.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "event", rename_all = "kebab-case")]
pub(crate) enum Entry {
    Receipt {
        kind: String,
        key: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        tree: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        commit: Option<String>,
        result: String,
        findings: u64,
        author: String,
        by: String,
        rank: String,
    },
    Note {
        text: String,
    },
    KnownIssue {
        kind: String,
        key: String,
        finding: String,
        reason: String,
        by: String,
    },
    Answer {
        kind: String,
        key: String,
        finding: String,
        text: String,
        by: String,
    },
    #[serde(rename = "shipped")]
    ShippedMerge {
        commit: String,
        matched: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        note: Option<String>,
    },
    #[serde(rename = "shipped")]
    ShippedProof {
        note: String,
    },
    Started {
        branch: String,
    },
    // Lifts the slice to the full review; no entry lowers it.
    Raise {
        reason: String,
    },
    // One variant for what the tool decides about a finding, so a note's text never reads as one.
    #[serde(untagged)]
    Decision(Decision),
}

// Each is written by its own `shipit log` event, with its own fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "event", rename_all = "kebab-case")]
pub(crate) enum Decision {
    Agree {
        kind: String,
        finding: String,
        key: String,
        by: String,
    },
    Dispute {
        kind: String,
        finding: String,
        key: String,
        by: String,
        reason: String,
    },
    NoWait {
        kind: String,
        finding: String,
        key: String,
        by: String,
        reason: String,
    },
    Same(SameNote),
    Fixed(FixedNote),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Logged {
    pub(crate) slice: SliceName,
    pub(crate) entry: Entry,
}

#[derive(Serialize)]
struct Line<'a> {
    slice: &'a SliceName,
    #[serde(flatten)]
    entry: &'a Entry,
    time: &'a str,
    tool: &'a str,
}

// The line with its newline, or the refusal.
pub(crate) fn line(
    entry: &Entry,
    slice: &SliceName,
    time: &str,
    tool: &str,
) -> Result<String, String> {
    let mut text = serde_json::to_string(&Line {
        slice,
        entry,
        time,
        tool,
    })
    .map_err(|why| why.to_string())?;
    text.push('\n');
    if text.len() > MAX_LINE {
        return Err("entry too long; shorten the text".to_owned());
    }
    Ok(text)
}

fn text_field(object: &Map<String, Value>, name: &str) -> Option<String> {
    object.get(name)?.as_str().map(str::to_owned)
}

fn parse_entry(object: &Map<String, Value>) -> Option<Entry> {
    let field = |name: &str| text_field(object, name);
    let entry = match object.get("event")?.as_str()? {
        "receipt" => Entry::Receipt {
            kind: field("kind")?,
            key: field("key")?,
            tree: field("tree"),
            commit: field("commit"),
            result: field("result")?,
            findings: object.get("findings")?.as_u64()?,
            author: field("author")?,
            by: field("by")?,
            rank: field("rank")?,
        },
        "note" => Entry::Note {
            text: field("text")?,
        },
        "known-issue" => Entry::KnownIssue {
            kind: field("kind")?,
            key: field("key")?,
            finding: field("finding")?,
            reason: field("reason")?,
            by: field("by")?,
        },
        "answer" => Entry::Answer {
            kind: field("kind")?,
            key: field("key")?,
            finding: field("finding")?,
            text: field("text")?,
            by: field("by")?,
        },
        "shipped" if object.contains_key("commit") => Entry::ShippedMerge {
            commit: field("commit")?,
            matched: object.get("matched")?.as_bool()?,
            note: field("note"),
        },
        "started" => Entry::Started {
            branch: field("branch")?,
        },
        "raise" => Entry::Raise {
            reason: field("reason")?,
        },
        "shipped" => Entry::ShippedProof {
            note: field("note")?,
        },
        named => Entry::Decision(parse_decision(named, object)?),
    };
    Some(entry)
}

// The same words the writer checks: a line that breaks them is damaged, not a note.
fn parse_decision(event: &str, object: &Map<String, Value>) -> Option<Decision> {
    let field = |name: &str| text_field(object, name);
    let word = |name: &str| field(name).filter(|text| is_word(text));
    let kind = |name: &str| field(name).filter(|text| is_kind(text));
    let finding = |name: &str| field(name).filter(|text| is_finding_id(text));
    let said = |name: &str| field(name).filter(|text| !text.trim().is_empty());
    let decision = match event {
        "agree" => Decision::Agree {
            kind: kind("kind")?,
            finding: finding("finding")?,
            key: word("key")?,
            by: word("by")?,
        },
        "dispute" => Decision::Dispute {
            kind: kind("kind")?,
            finding: finding("finding")?,
            key: word("key")?,
            by: word("by")?,
            reason: said("reason")?,
        },
        "no-wait" => Decision::NoWait {
            kind: kind("kind")?,
            finding: finding("finding")?,
            key: word("key")?,
            by: word("by")?,
            reason: said("reason")?,
        },
        "same" => Decision::Same(SameNote {
            kind: kind("kind")?,
            finding: finding("finding")?,
            key: word("key")?,
            as_kind: kind("as_kind")?,
            as_finding: finding("as_finding")?,
            as_key: word("as_key")?,
            by: word("by")?,
        }),
        "fixed" => Decision::Fixed(FixedNote {
            kind: kind("kind")?,
            finding: finding("finding")?,
            key: word("key")?,
            by: word("by")?,
            text: said("text")?,
        }),
        _ => return None,
    };
    Some(decision)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StoredVersion {
    pub(crate) kind: OwnerFile,
    pub(crate) version: u64,
    pub(crate) hash: Oid,
}

// A stored entry belongs to the goal, not to a slice, so it has no slice field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Event {
    Logged(Logged),
    Stored(StoredVersion),
}

#[derive(Serialize)]
struct StoredLine<'a> {
    event: &'static str,
    kind: &'static str,
    version: u64,
    hash: &'a str,
    time: &'a str,
    tool: &'a str,
}

// The line with its newline; its size is bounded by construction.
pub(crate) fn stored_line(
    stored: &StoredVersion,
    time: &str,
    tool: &str,
) -> Result<String, String> {
    let line = StoredLine {
        event: "stored",
        kind: stored.kind.stem(),
        version: stored.version,
        hash: stored.hash.as_str(),
        time,
        tool,
    };
    let mut text = serde_json::to_string(&line).map_err(|why| why.to_string())?;
    text.push('\n');
    Ok(text)
}

fn parse_stored(object: &Map<String, Value>) -> Option<StoredVersion> {
    let version = object
        .get("version")?
        .as_u64()
        .filter(|version| *version >= 1)?;
    Some(StoredVersion {
        kind: OwnerFile::parse(object.get("kind")?.as_str()?)?,
        version,
        hash: Oid::parse(object.get("hash")?.as_str()?)?,
    })
}

fn parse_event(text: &str) -> Option<Event> {
    let value: Value = serde_json::from_str(text).ok()?;
    let object = value.as_object()?;
    if object.get("event")?.as_str()? == "stored" {
        return parse_stored(object).map(Event::Stored);
    }
    Some(Event::Logged(Logged {
        slice: SliceName::parse(object.get("slice")?.as_str()?)?,
        entry: parse_entry(object)?,
    }))
}

// The stored entries and the slices' entries, in file order, and the number of the last line when
// it was ignored: a crash in the middle of a write leaves a last line with no newline that is no
// entry; the same line with its newline is damage, as is any line before the last.
pub(crate) fn read_noting(text: &str) -> Result<(Vec<Event>, Option<usize>), String> {
    let cut_short = !text.is_empty() && !text.ends_with('\n');
    let total = text.lines().count();
    let mut events = Vec::new();
    let mut ignored = None;
    for (index, line) in text.lines().enumerate() {
        match parse_event(line) {
            Some(event) => events.push(event),
            None if cut_short && index + 1 == total => ignored = Some(index + 1),
            None => return Err(format!("line {} is not a logbook entry", index + 1)),
        }
    }
    Ok((events, ignored))
}

pub(crate) fn read_history(text: &str) -> Result<Vec<Event>, String> {
    read_noting(text).map(|(events, _ignored)| events)
}

pub(crate) fn read_entries(text: &str) -> Result<Vec<Logged>, String> {
    read_history(text).map(|events| {
        events
            .into_iter()
            .filter_map(|event| match event {
                Event::Logged(logged) => Some(logged),
                Event::Stored(_) => None,
            })
            .collect()
    })
}

pub(crate) fn is_shipped_by(entries: &[Logged], slice: &SliceName) -> bool {
    entries.iter().any(|logged| {
        logged.slice == *slice
            && matches!(
                logged.entry,
                Entry::ShippedMerge { .. } | Entry::ShippedProof { .. }
            )
    })
}

pub(crate) fn merge_of(entries: &[Logged], slice: &SliceName) -> Option<Oid> {
    entries
        .iter()
        .filter(|logged| logged.slice == *slice)
        .find_map(|logged| match &logged.entry {
            Entry::ShippedMerge { commit, .. } => Oid::parse(commit),
            Entry::ShippedProof { .. }
            | Entry::Receipt { .. }
            | Entry::Note { .. }
            | Entry::KnownIssue { .. }
            | Entry::Answer { .. }
            | Entry::Started { .. }
            | Entry::Raise { .. }
            | Entry::Decision(_) => None,
        })
}

fn is_word(text: &str) -> bool {
    !text.is_empty() && !text.contains(' ')
}

fn is_finding_id(text: &str) -> bool {
    text.strip_prefix('F').is_some_and(|digits| {
        digits.chars().all(|c| c.is_ascii_digit()) && !digits.is_empty() && !digits.starts_with('0')
    })
}

fn is_kind(text: &str) -> bool {
    ReceiptKind::parse(text).is_some()
}

// A known issue as the entries name it: its kind, its finding and the key of its receipt.
pub(crate) type IssueRef<'a> = (&'a str, &'a str, &'a str);

// Two known issues of a slice that are one finding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct SameNote {
    pub(crate) kind: String,
    pub(crate) finding: String,
    pub(crate) key: String,
    pub(crate) as_kind: String,
    pub(crate) as_finding: String,
    pub(crate) as_key: String,
    pub(crate) by: String,
}

impl SameNote {
    pub(crate) fn sides(&self) -> (IssueRef<'_>, IssueRef<'_>) {
        (
            (&self.kind, &self.finding, &self.key),
            (&self.as_kind, &self.as_finding, &self.as_key),
        )
    }
}

// A known issue that a later change fixed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct FixedNote {
    pub(crate) kind: String,
    pub(crate) finding: String,
    pub(crate) key: String,
    pub(crate) by: String,
    pub(crate) text: String,
}

impl FixedNote {
    pub(crate) fn names(&self) -> IssueRef<'_> {
        (&self.kind, &self.finding, &self.key)
    }
}

// The decisions of one slice, in logbook order.
pub(crate) fn decisions<'a>(
    entries: &'a [Logged],
    slice: &'a SliceName,
) -> impl Iterator<Item = &'a Decision> {
    entries
        .iter()
        .filter(move |logged| logged.slice == *slice)
        .filter_map(|logged| match &logged.entry {
            Entry::Decision(decision) => Some(decision),
            Entry::Receipt { .. }
            | Entry::Note { .. }
            | Entry::KnownIssue { .. }
            | Entry::Answer { .. }
            | Entry::ShippedMerge { .. }
            | Entry::ShippedProof { .. }
            | Entry::Started { .. }
            | Entry::Raise { .. } => None,
        })
}

pub(crate) fn same_notes(entries: &[Logged], slice: &SliceName) -> Vec<SameNote> {
    decisions(entries, slice)
        .filter_map(|decision| match decision {
            Decision::Same(same) => Some(same.clone()),
            Decision::Agree { .. }
            | Decision::Dispute { .. }
            | Decision::NoWait { .. }
            | Decision::Fixed(_) => None,
        })
        .collect()
}

pub(crate) fn fixed_notes(entries: &[Logged], slice: &SliceName) -> Vec<FixedNote> {
    decisions(entries, slice)
        .filter_map(|decision| match decision {
            Decision::Fixed(fixed) => Some(fixed.clone()),
            Decision::Agree { .. }
            | Decision::Dispute { .. }
            | Decision::NoWait { .. }
            | Decision::Same(_) => None,
        })
        .collect()
}

// Whether a chain of notes joins the two known issues; a known issue is joined with itself.
pub(crate) fn joined<'a>(notes: &'a [SameNote], a: IssueRef<'a>, b: IssueRef<'a>) -> bool {
    let mut seen: Vec<IssueRef<'a>> = Vec::new();
    let mut queue = vec![a];
    while let Some(next) = queue.pop() {
        if seen.contains(&next) {
            continue;
        }
        seen.push(next);
        queue.extend(notes.iter().filter_map(|note| {
            let (x, y) = note.sides();
            if x == next {
                Some(y)
            } else if y == next {
                Some(x)
            } else {
                None
            }
        }));
    }
    seen.contains(&b)
}

// Ids restart in each receipt, so a kind and a finding can name known issues of several receipts;
// these are their keys, by when each was last logged, less any that a fix names.
fn known_keys<'a>(
    entries: &'a [Logged],
    (slice, kind, finding): (&SliceName, &str, &str),
    fixed: &[FixedNote],
) -> Vec<&'a str> {
    let mut keys: Vec<&'a str> = Vec::new();
    for key in entries
        .iter()
        .filter(|logged| logged.slice == *slice)
        .filter_map(|logged| match &logged.entry {
            Entry::KnownIssue {
                kind: k,
                key,
                finding: f,
                ..
            } if k == kind
                && f == finding
                && !fixed
                    .iter()
                    .any(|note| note.names() == (kind, finding, key.as_str())) =>
            {
                Some(key.as_str())
            }
            Entry::KnownIssue { .. }
            | Entry::Receipt { .. }
            | Entry::Note { .. }
            | Entry::Answer { .. }
            | Entry::ShippedMerge { .. }
            | Entry::ShippedProof { .. }
            | Entry::Started { .. }
            | Entry::Raise { .. }
            | Entry::Decision(_) => None,
        })
    {
        keys.retain(|seen| *seen != key);
        keys.push(key);
    }
    keys
}

pub(crate) fn all_known_keys<'a>(
    entries: &'a [Logged],
    slice: &SliceName,
    kind: &str,
    finding: &str,
) -> Vec<&'a str> {
    known_keys(entries, (slice, kind, finding), &[])
}

pub(crate) fn unfixed_keys<'a>(
    entries: &'a [Logged],
    slice: &SliceName,
    kind: &str,
    finding: &str,
) -> Vec<&'a str> {
    known_keys(
        entries,
        (slice, kind, finding),
        &fixed_notes(entries, slice),
    )
}

// The findings of one receipt (its kind and key) that a known issue or an answer closed.
pub(crate) fn closed(entries: &[Logged], slice: &SliceName, kind: &str, key: &str) -> Vec<String> {
    entries
        .iter()
        .filter(|logged| logged.slice == *slice)
        .filter_map(|logged| match &logged.entry {
            Entry::KnownIssue {
                kind: k,
                key: x,
                finding,
                ..
            }
            | Entry::Answer {
                kind: k,
                key: x,
                finding,
                ..
            } if k == kind && x == key => Some(finding.clone()),
            Entry::KnownIssue { .. }
            | Entry::Answer { .. }
            | Entry::Receipt { .. }
            | Entry::Note { .. }
            | Entry::ShippedMerge { .. }
            | Entry::ShippedProof { .. }
            | Entry::Started { .. }
            | Entry::Raise { .. }
            | Entry::Decision(_) => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::json;

    use super::*;

    fn text() -> impl Strategy<Value = String> {
        "[ -~]{0,12}"
    }

    fn entry() -> impl Strategy<Value = Entry> {
        prop_oneof![
            (
                text(),
                text(),
                proptest::option::of(text()),
                proptest::option::of(text())
            )
                .prop_flat_map(|(kind, key, tree, commit)| {
                    (text(), 0..9_u64, text(), text(), text()).prop_map(
                        move |(result, findings, author, by, rank)| Entry::Receipt {
                            kind: kind.clone(),
                            key: key.clone(),
                            tree: tree.clone(),
                            commit: commit.clone(),
                            result,
                            findings,
                            author,
                            by,
                            rank,
                        },
                    )
                }),
            text().prop_map(|text| Entry::Note { text }),
            (text(), text(), text(), text(), text()).prop_map(
                |(kind, key, finding, reason, by)| Entry::KnownIssue {
                    kind,
                    key,
                    finding,
                    reason,
                    by
                }
            ),
            (text(), text(), text(), text(), text()).prop_map(|(kind, key, finding, text, by)| {
                Entry::Answer {
                    kind,
                    key,
                    finding,
                    text,
                    by,
                }
            }),
            (text(), any::<bool>(), proptest::option::of(text())).prop_map(
                |(commit, matched, note)| Entry::ShippedMerge {
                    commit,
                    matched,
                    note
                }
            ),
            text().prop_map(|note| Entry::ShippedProof { note }),
            text().prop_map(|branch| Entry::Started { branch }),
            text().prop_map(|reason| Entry::Raise { reason }),
            decision().prop_map(Entry::Decision),
        ]
    }

    fn reason() -> impl Strategy<Value = String> {
        "[a-z][ -~]{0,20}"
    }

    fn decision() -> impl Strategy<Value = Decision> {
        prop_oneof![
            (kind(), finding_id(), word(), word()).prop_map(|(kind, finding, key, by)| {
                Decision::Agree {
                    kind,
                    finding,
                    key,
                    by,
                }
            }),
            (kind(), finding_id(), word(), word(), reason()).prop_map(
                |(kind, finding, key, by, reason)| Decision::Dispute {
                    kind,
                    finding,
                    key,
                    by,
                    reason
                }
            ),
            (kind(), finding_id(), word(), word(), reason()).prop_map(
                |(kind, finding, key, by, reason)| Decision::NoWait {
                    kind,
                    finding,
                    key,
                    by,
                    reason
                }
            ),
            same_note().prop_map(Decision::Same),
            fixed_note().prop_map(Decision::Fixed),
        ]
    }

    fn slice(name: &str) -> SliceName {
        SliceName::parse(name).expect("a slice name")
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn entries_round_trip_and_a_damaged_line_is_named(
            entries in proptest::collection::vec(entry(), 1..6),
            damaged in 0..6_usize,
        ) {
            let lines: Vec<String> = entries
                .iter()
                .map(|entry| line(entry, &slice("beta"), "2026-11-21T10:00:00Z", "shipit 0.3.0"))
                .collect::<Result<_, _>>()
                .expect("short entries");
            let logged: Vec<Logged> = entries
                .into_iter()
                .map(|entry| Logged { slice: slice("beta"), entry })
                .collect();
            prop_assert_eq!(read_entries(&lines.concat()), Ok(logged));
            let at = damaged % lines.len();
            let broken: String = lines
                .iter()
                .enumerate()
                .map(|(index, line)| if index == at { "{\n" } else { line.as_str() })
                .collect();
            prop_assert_eq!(
                read_entries(&broken),
                Err(format!("line {} is not a logbook entry", at + 1))
            );
            prop_assert_eq!(
                read_entries("{\"slice\":\"beta\",\"event\":\"raise\",\"time\":\"t\",\"tool\":\"shipit\"}\n"),
                Err("line 1 is not a logbook entry".to_owned())
            );
        }

        #[test]
        fn a_decision_with_a_field_that_breaks_its_words_is_a_damaged_line_not_a_note(
            decision in decision(),
            which in 0..8_usize,
        ) {
            let written = line(&Entry::Decision(decision), &slice("beta"), "t", "shipit")
                .expect("a short line");
            let mut object: Map<String, Value> =
                serde_json::from_str(&written).expect("a json object");
            let fields: Vec<String> = object
                .keys()
                .filter(|name| !["slice", "event", "time", "tool"].contains(&name.as_str()))
                .cloned()
                .collect();
            let broken = fields.get(which % fields.len()).expect("a field");
            object.insert(broken.clone(), json!(""));
            let text = format!("{}\n", Value::Object(object));
            prop_assert_eq!(
                read_entries(&text),
                Err("line 1 is not a logbook entry".to_owned())
            );
        }

        #[test]
        fn a_last_line_cut_short_is_ignored_and_named_but_a_finished_bad_line_is_damage(
            entries in proptest::collection::vec(entry(), 1..5),
            cut in 1..40_usize,
        ) {
            let lines: Vec<String> = entries
                .iter()
                .map(|entry| line(entry, &slice("beta"), "2026-11-21T10:00:00Z", "shipit 0.3.0"))
                .collect::<Result<_, _>>()
                .expect("short entries");
            let events = |entries: &[Entry]| -> Vec<Event> {
                entries
                    .iter()
                    .map(|entry| Event::Logged(Logged { slice: slice("beta"), entry: entry.clone() }))
                    .collect()
            };
            let count = lines.len();
            let (kept, last) = lines.split_at(count - 1);
            let last = last.concat();
            let fragment = last.get(..cut.min(last.len() - 2)).expect("ascii");
            let before = kept.concat();
            prop_assert_eq!(
                read_noting(&format!("{before}{fragment}")),
                Ok((events(&entries[..count - 1]), Some(count)))
            );
            prop_assert_eq!(
                read_noting(&format!("{before}{fragment}\n")),
                Err(format!("line {count} is not a logbook entry"))
            );
            prop_assert_eq!(
                read_noting(&format!("{before}{fragment}\n{last}")),
                Err(format!("line {count} is not a logbook entry"))
            );
            prop_assert_eq!(read_noting(&lines.concat()), Ok((events(&entries), None)));
            prop_assert_eq!(
                read_noting(lines.concat().trim_end_matches('\n')),
                Ok((events(&entries), None))
            );
        }

        #[test]
        fn stored_lines_keep_their_place_and_entries_skip_them(
            entries in proptest::collection::vec(entry(), 0..5),
            stored in proptest::collection::vec(
                (
                    prop_oneof![Just(OwnerFile::Goal), Just(OwnerFile::Roadmap)],
                    1_u64..,
                    "[0-9a-f]{40}",
                ),
                0..5,
            ),
            order in any::<u64>(),
        ) {
            let logged: Vec<Logged> = entries
                .into_iter()
                .map(|entry| Logged { slice: slice("beta"), entry })
                .collect();
            let versions: Vec<StoredVersion> = stored
                .into_iter()
                .map(|(kind, version, hash)| StoredVersion {
                    kind,
                    version,
                    hash: Oid::parse(&hash).expect("40 hex digits"),
                })
                .collect();
            let (mut next_logged, mut next_stored) = (logged.iter(), versions.iter());
            let mut events: Vec<Event> = Vec::new();
            for bit in 0..logged.len() + versions.len() {
                let prefer_stored = (order >> bit) & 1 == 1;
                let from_stored = if prefer_stored { next_stored.next() } else { None };
                match from_stored {
                    Some(found) => events.push(Event::Stored(found.clone())),
                    None => match next_logged.next() {
                        Some(found) => events.push(Event::Logged(found.clone())),
                        None => events.extend(next_stored.next().cloned().map(Event::Stored)),
                    },
                }
            }
            let text: String = events
                .iter()
                .map(|event| match event {
                    Event::Logged(found) => line(
                        &found.entry,
                        &found.slice,
                        "2026-11-21T10:00:00Z",
                        "shipit 0.3.0",
                    )
                    .expect("short entries"),
                    Event::Stored(found) => stored_line(found, "2026-11-21T10:00:00Z", "shipit 0.3.0")
                        .expect("a short line"),
                })
                .collect();
            prop_assert_eq!(read_history(&text), Ok(events));
            prop_assert_eq!(read_entries(&text), Ok(logged));
        }

        #[test]
        fn a_start_line_with_the_old_author_mark_still_reads(
            branch in "slice/[a-z]{1,5}/[a-z]{1,5}",
            mark in prop_oneof![Just(json!(true)), Just(json!(false)), Just(json!("x"))],
        ) {
            let text = json!({
                "slice": "beta", "event": "started", "branch": branch, "author_rule": mark,
                "time": "2026-11-21T10:00:00Z", "tool": "shipit 0.3.0",
            })
            .to_string();
            prop_assert_eq!(
                read_entries(&text),
                Ok(vec![Logged { slice: slice("beta"), entry: Entry::Started { branch } }])
            );
        }

        #[test]
        fn an_entry_is_one_line_within_the_limit_or_refused(key in "\\PC{0,5000}") {
            let entry = Entry::KnownIssue {
                kind: "second-opinion".to_owned(),
                key: key.clone(),
                finding: "F1".to_owned(),
                reason: "r".to_owned(),
                by: "opus:high".to_owned(),
            };
            match line(&entry, &slice("beta"), "2026-11-21T10:00:00Z", "shipit 0.3.0") {
                Ok(text) => {
                    prop_assert!(text.len() <= MAX_LINE);
                    prop_assert_eq!(text.matches('\n').count(), 1);
                    prop_assert!(text.ends_with('\n'));
                }
                Err(why) => prop_assert_eq!(why, "entry too long; shorten the text"),
            }
        }
    }

    fn kind() -> impl Strategy<Value = String> {
        prop_oneof![
            Just("plan-review".to_owned()),
            Just("informed-review".to_owned()),
            Just("second-opinion".to_owned()),
            Just("test-drive".to_owned()),
        ]
    }

    fn finding_id() -> impl Strategy<Value = String> {
        "F[1-9][0-9]{0,2}"
    }

    fn word() -> impl Strategy<Value = String> {
        prop_oneof![
            "[a-z0-9:]{1,8}",
            Just("at".to_owned()),
            Just("by".to_owned()),
            Just("as".to_owned()),
        ]
    }

    fn same_note() -> impl Strategy<Value = SameNote> {
        (
            (kind(), finding_id(), word()),
            (kind(), finding_id(), word()),
            word(),
        )
            .prop_map(
                |((kind, finding, key), (as_kind, as_finding, as_key), by)| SameNote {
                    kind,
                    finding,
                    key,
                    as_kind,
                    as_finding,
                    as_key,
                    by,
                },
            )
    }

    fn fixed_note() -> impl Strategy<Value = FixedNote> {
        (kind(), finding_id(), word(), word(), "[a-z][ -~]{0,20}").prop_map(
            |(kind, finding, key, by, text)| FixedNote {
                kind,
                finding,
                key,
                by,
                text,
            },
        )
    }

    fn fixed_logged(key: u8) -> Logged {
        Logged {
            slice: slice("beta"),
            entry: Entry::Decision(Decision::Fixed(FixedNote {
                kind: "second-opinion".to_owned(),
                finding: "F1".to_owned(),
                key: format!("k{key}"),
                by: "opus:high".to_owned(),
                text: "fixed".to_owned(),
            })),
        }
    }

    fn known(of: &str, key: &str) -> Logged {
        Logged {
            slice: slice(of),
            entry: Entry::KnownIssue {
                kind: "second-opinion".to_owned(),
                key: key.to_owned(),
                finding: "F1".to_owned(),
                reason: "later".to_owned(),
                by: "opus:high".to_owned(),
            },
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn every_known_key_of_a_finding_is_listed_oldest_first_whatever_was_fixed(
            keys in proptest::collection::vec(0..3_u8, 0..6),
            fixed in proptest::collection::vec(0..3_u8, 0..4),
        ) {
            let mut entries: Vec<Logged> = keys.iter().map(|key| known("beta", &format!("k{key}"))).collect();
            entries.push(known("gamma", "other"));
            entries.extend(fixed.iter().map(|key| fixed_logged(*key)));
            let mut want: Vec<String> = Vec::new();
            for key in &keys {
                want.retain(|seen| *seen != format!("k{key}"));
                want.push(format!("k{key}"));
            }
            prop_assert_eq!(
                all_known_keys(&entries, &slice("beta"), "second-opinion", "F1"),
                want.iter().map(String::as_str).collect::<Vec<_>>()
            );
            prop_assert!(all_known_keys(&entries, &slice("beta"), "informed-review", "F1").is_empty());
            prop_assert!(all_known_keys(&entries, &slice("delta"), "second-opinion", "F1").is_empty());
        }

        #[test]
        fn every_open_key_of_a_finding_is_listed_oldest_first(
            keys in proptest::collection::vec(0..4_u8, 0..8),
            fixed in proptest::collection::vec(0..4_u8, 0..4),
        ) {
            let mut entries: Vec<Logged> = keys.iter().map(|key| known("beta", &format!("k{key}"))).collect();
            entries.extend(fixed.iter().map(|key| fixed_logged(*key)));
            let mut want: Vec<String> = Vec::new();
            for key in keys.iter().filter(|key| !fixed.contains(key)) {
                want.retain(|seen| *seen != format!("k{key}"));
                want.push(format!("k{key}"));
            }
            let got = unfixed_keys(&entries, &slice("beta"), "second-opinion", "F1");
            prop_assert_eq!(got, want.iter().map(String::as_str).collect::<Vec<_>>());
        }

        #[test]
        fn two_known_issues_are_joined_by_notes_through_any_chain(
            pairs in proptest::collection::vec((0..5_usize, 0..5_usize), 0..6),
            from in 0..5_usize,
            to in 0..5_usize,
        ) {
            let notes: Vec<SameNote> = pairs
                .iter()
                .map(|(a, b)| SameNote {
                    kind: "second-opinion".to_owned(),
                    finding: format!("F{}", a + 1),
                    key: "k".to_owned(),
                    as_kind: "second-opinion".to_owned(),
                    as_finding: format!("F{}", b + 1),
                    as_key: "k".to_owned(),
                    by: "opus:high".to_owned(),
                })
                .collect();
            let mut reached = vec![from];
            loop {
                let more: Vec<usize> = pairs
                    .iter()
                    .flat_map(|(a, b)| [(*a, *b), (*b, *a)])
                    .filter(|(x, y)| reached.contains(x) && !reached.contains(y))
                    .map(|(_x, y)| y)
                    .collect();
                if more.is_empty() {
                    break;
                }
                reached.extend(more);
            }
            let id = |n: usize| format!("F{}", n + 1);
            prop_assert_eq!(
                joined(&notes, ("second-opinion", &id(from), "k"), ("second-opinion", &id(to), "k")),
                reached.contains(&to)
            );
        }
    }

    #[test]
    fn known_issue_and_answer_close_only_their_finding() {
        let issue = |slice_name: &str, kind: &str, key: &str, finding: &str| Logged {
            slice: slice(slice_name),
            entry: Entry::KnownIssue {
                kind: kind.to_owned(),
                key: key.to_owned(),
                finding: finding.to_owned(),
                reason: "later".to_owned(),
                by: "opus:high".to_owned(),
            },
        };
        let answer = Logged {
            slice: slice("beta"),
            entry: Entry::Answer {
                kind: "second-opinion".to_owned(),
                key: "k1".to_owned(),
                finding: "F2".to_owned(),
                text: "yes".to_owned(),
                by: "opus:high".to_owned(),
            },
        };
        let entries = [
            issue("beta", "second-opinion", "k1", "F1"),
            answer,
            issue("beta", "second-opinion", "k2", "F3"),
            issue("beta", "informed-review", "k1", "F4"),
            issue("gamma", "second-opinion", "k1", "F5"),
        ];
        assert_eq!(
            closed(&entries, &slice("beta"), "second-opinion", "k1"),
            ["F1", "F2"]
        );
    }
}
