use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::path::Path;

use crate::commands::setup::load_setup_table;
use crate::edge::clock::now_utc;
use crate::edge::files::read_text;
use crate::edge::git::Git;
use crate::edge::records::{
    append_line, goal_names, load_goal, logbook_path, metrics_path, read_logbook, receipt_path,
    store_dir,
};
use crate::edge::slice_git::{
    Merged, current_key, load_policy, merge_base, merged_tree, on_first_parent_line, parents,
    patch_id,
};
use crate::edge::store::read_json;
use crate::pure::base::BaseRef;
use crate::pure::complete::{keeps_made_issues, recorded_issues};
use crate::pure::failure::Failure;
use crate::pure::finding::{Class, Proof};
use crate::pure::flags::{goal_flag, once, unknown_argument, worker_flag};
use crate::pure::goal::GoalName;
use crate::pure::goal_pick::{element_name, element_named, which_goal};
use crate::pure::logbook::{
    Entry, FixedNote, Logged, SameNote, closed, is_shipped_by, joined, line, newest_known_key,
    newest_unfixed_key, same_notes, unfixed_keys,
};
use crate::pure::receipt::Oid;
use crate::pure::review::{
    ReceiptKind, Stored, TraceVerdict, Verdict, counts, latest_verdict, read_receipt,
    stored_findings, tool,
};
use crate::pure::roadmap::{Element, Roadmap, SliceName, splits};
use crate::pure::setup::{HEAD, Setup, toml_table};
use crate::pure::state::{NoWait, carried, waiting_on};
use crate::pure::text::comma_list;

pub(crate) const HIDDEN: bool = false;
pub(crate) const NEEDS_SETUP: bool = true;
pub(crate) const USAGE: &str = "usage: shipit log <slice> <note|known-issue|answer|agree|dispute|no-wait|same|fixed|shipped|raise> [--text <t>] [--kind <k>] [--finding <Fn>] [--as <kind>:<Fn>] [--reason <t>] [--by <w>] [--merge <commit>] [--note <evidence>] [--unmatched] [--goal <name>]";
pub(crate) const SUMMARY: &str = "Appends one event to the goal's logbook.";
pub(crate) const EXITS: [&str; 4] = [
    "logged",
    "refused: no receipt of that kind for this version, no such finding, already closed, a finding that is not traced, a verdict or a no-wait on a plan-review finding, the same verdict again, no such known issue, already joined, already fixed, a fix of a finding open in more than one receipt, a shipped entry that does not match the merge, a split slice logged as shipped, a proof step whose slices have not all shipped, or a known issue, a fix or a join that changes an issue a half-done completion of the goal already made",
    "usage, setup, goal or logbook error",
    "",
];

#[derive(Debug, Default)]
struct Args {
    positional: Vec<String>,
    given: Vec<&'static str>,
    text: Option<String>,
    kind: Option<String>,
    finding: Option<String>,
    also: Option<String>,
    reason: Option<String>,
    by: Option<String>,
    merge: Option<String>,
    note: Option<String>,
    unmatched: bool,
    goal: Option<GoalName>,
}

fn parse_args(args: &[OsString]) -> Result<Args, Failure> {
    let mut parsed = Args::default();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let (name, slot): (&'static str, &mut Option<String>) = match arg.to_str() {
            Some("--text") => ("--text", &mut parsed.text),
            Some("--kind") => ("--kind", &mut parsed.kind),
            Some("--finding") => ("--finding", &mut parsed.finding),
            Some("--as") => ("--as", &mut parsed.also),
            Some("--reason") => ("--reason", &mut parsed.reason),
            Some("--by") => ("--by", &mut parsed.by),
            Some("--merge") => ("--merge", &mut parsed.merge),
            Some("--note") => ("--note", &mut parsed.note),
            Some("--unmatched") => {
                parsed.unmatched = true;
                parsed.given.push("--unmatched");
                continue;
            }
            Some("--goal") => {
                goal_flag(&mut parsed.goal, rest.next(), USAGE)?;
                continue;
            }
            Some(flag) if flag.starts_with("--") => return Err(unknown_argument(arg, USAGE)),
            Some(word) => {
                parsed.positional.push(word.to_owned());
                continue;
            }
            None => return Err(unknown_argument(arg, USAGE)),
        };
        once(slot, name, rest.next(), USAGE)?;
        parsed.given.push(name);
    }
    Ok(parsed)
}

#[derive(Debug)]
enum Event {
    Note {
        text: String,
    },
    KnownIssue {
        kind: ReceiptKind,
        finding: String,
        reason: String,
        by: String,
    },
    Answer {
        kind: ReceiptKind,
        finding: String,
        text: String,
        by: String,
    },
    Verdict {
        kind: ReceiptKind,
        finding: String,
        by: String,
        verdict: Verdict,
    },
    NoWait {
        kind: ReceiptKind,
        finding: String,
        by: String,
        reason: String,
    },
    Same {
        kind: ReceiptKind,
        finding: String,
        as_kind: ReceiptKind,
        as_finding: String,
        by: String,
    },
    Fixed {
        kind: ReceiptKind,
        finding: String,
        by: String,
        text: String,
    },
    ShippedMerge {
        merge: String,
        unmatched: bool,
        note: Option<String>,
    },
    ShippedProof {
        note: String,
    },
    Raise {
        reason: String,
    },
}

// A file that is no completion, or one whose first issue failed, made none: a rerun then opens
// every issue anew, so nothing it reads can be skipped.
fn issues_made(store: &Path, goal: &GoalName) -> usize {
    read_text(&metrics_path(store, goal))
        .ok()
        .and_then(|text| toml_table(text.as_bytes()).ok())
        .and_then(|table| recorded_issues(&table))
        .map_or(0, |issues| issues.len())
}

fn required(value: Option<String>, flag: &str, event: &str) -> Result<String, Failure> {
    value.ok_or_else(|| Failure::usage(format!("{event} needs {flag}; {USAGE}")))
}

fn receipt_kind(kind: Option<String>, event: &str) -> Result<ReceiptKind, Failure> {
    let kind = required(kind, "--kind", event)?;
    ReceiptKind::parse(&kind)
        .ok_or_else(|| Failure::usage(format!("unknown kind \"{kind}\"; {USAGE}")))
}

// The flags each event takes; any other is a mistake worth naming.
fn only(given: &[&str], allowed: &[&str], event: &str) -> Result<(), Failure> {
    match given.iter().find(|flag| !allowed.contains(flag)) {
        Some(flag) => Err(Failure::usage(format!(
            "{event} does not take {flag}; {USAGE}"
        ))),
        None => Ok(()),
    }
}

fn parse_as(text: &str) -> Result<(ReceiptKind, String), Failure> {
    let malformed = || {
        Failure::usage(format!(
            "--as takes <kind>:<Fn>, for example informed-review:F2; {USAGE}"
        ))
    };
    let (kind, finding) = text.split_once(':').ok_or_else(malformed)?;
    let kind = ReceiptKind::parse(kind).ok_or_else(malformed)?;
    if finding.is_empty() {
        return Err(malformed());
    }
    Ok((kind, finding.to_owned()))
}

fn same_event(args: Args, event: &str) -> Result<Event, Failure> {
    only(&args.given, &["--kind", "--finding", "--as", "--by"], event)?;
    let by = worker_flag("--by", args.by.as_deref(), USAGE)?.to_string();
    let (as_kind, as_finding) = parse_as(&required(args.also, "--as", event)?)?;
    Ok(Event::Same {
        kind: receipt_kind(args.kind, event)?,
        finding: required(args.finding, "--finding", event)?,
        as_kind,
        as_finding,
        by,
    })
}

fn fixed_event(args: Args, event: &str) -> Result<Event, Failure> {
    only(
        &args.given,
        &["--kind", "--finding", "--by", "--text"],
        event,
    )?;
    let text = required(args.text, "--text", event)?;
    if text.trim().is_empty() {
        return Err(Failure::usage(format!(
            "fixed needs a --text that says where it was fixed; {USAGE}"
        )));
    }
    let by = worker_flag("--by", args.by.as_deref(), USAGE)?.to_string();
    Ok(Event::Fixed {
        kind: receipt_kind(args.kind, event)?,
        finding: required(args.finding, "--finding", event)?,
        by,
        text,
    })
}

fn verdict_event(args: Args, event: &str) -> Result<Event, Failure> {
    let dispute = event == "dispute";
    let allowed: &[&str] = if dispute {
        &["--kind", "--finding", "--reason", "--by"]
    } else {
        &["--kind", "--finding", "--by"]
    };
    only(&args.given, allowed, event)?;
    let verdict = if dispute {
        let reason = required(args.reason, "--reason", event)?;
        // The owner reads the reason when the maker and the reviewer disagree, so it must say why.
        if reason.trim().is_empty() {
            return Err(Failure::usage(format!(
                "dispute needs a --reason that is not blank; {USAGE}"
            )));
        }
        Verdict::Dispute { reason }
    } else {
        Verdict::Agree
    };
    let by = worker_flag("--by", args.by.as_deref(), USAGE)?.to_string();
    Ok(Event::Verdict {
        kind: receipt_kind(args.kind, event)?,
        finding: required(args.finding, "--finding", event)?,
        by,
        verdict,
    })
}

fn no_wait_event(args: Args, event: &str) -> Result<Event, Failure> {
    only(
        &args.given,
        &["--kind", "--finding", "--reason", "--by"],
        event,
    )?;
    let reason = required(args.reason, "--reason", event)?;
    // The owner reads the reason when the reviewer says a finding may not wait, so it must say why.
    if reason.trim().is_empty() {
        return Err(Failure::usage(format!(
            "no-wait needs a --reason that is not blank; {USAGE}"
        )));
    }
    let by = worker_flag("--by", args.by.as_deref(), USAGE)?.to_string();
    Ok(Event::NoWait {
        kind: receipt_kind(args.kind, event)?,
        finding: required(args.finding, "--finding", event)?,
        by,
        reason,
    })
}

fn event(args: Args, event: &str) -> Result<Event, Failure> {
    match event {
        "agree" | "dispute" => verdict_event(args, event),
        "no-wait" => no_wait_event(args, event),
        "same" => same_event(args, event),
        "fixed" => fixed_event(args, event),
        "note" => {
            only(&args.given, &["--text"], event)?;
            Ok(Event::Note {
                text: required(args.text, "--text", event)?,
            })
        }
        "known-issue" => {
            only(
                &args.given,
                &["--kind", "--finding", "--reason", "--by"],
                event,
            )?;
            let by = worker_flag("--by", args.by.as_deref(), USAGE)?.to_string();
            Ok(Event::KnownIssue {
                kind: receipt_kind(args.kind, event)?,
                finding: required(args.finding, "--finding", event)?,
                reason: required(args.reason, "--reason", event)?,
                by,
            })
        }
        "answer" => {
            only(
                &args.given,
                &["--kind", "--finding", "--text", "--by"],
                event,
            )?;
            let by = worker_flag("--by", args.by.as_deref(), USAGE)?.to_string();
            Ok(Event::Answer {
                kind: receipt_kind(args.kind, event)?,
                finding: required(args.finding, "--finding", event)?,
                text: required(args.text, "--text", event)?,
                by,
            })
        }
        "shipped" => {
            only(&args.given, &["--merge", "--note", "--unmatched"], event)?;
            match (args.merge, args.note, args.unmatched) {
                (Some(merge), note, unmatched) => {
                    if unmatched && note.is_none() {
                        return Err(Failure::usage(format!(
                            "--unmatched needs --note <why the merge does not match>; {USAGE}"
                        )));
                    }
                    if !unmatched && note.is_some() {
                        return Err(Failure::usage(format!(
                            "--note is for a proof step; a slice ships with --merge \
                             (or --merge --unmatched --note <why>); {USAGE}"
                        )));
                    }
                    Ok(Event::ShippedMerge {
                        merge,
                        unmatched,
                        note,
                    })
                }
                (None, Some(note), false) => Ok(Event::ShippedProof { note }),
                (None, _, true) | (None, None, false) => Err(Failure::usage(format!(
                    "shipped needs --merge <commit> for a slice or --note <evidence> for a proof \
                     step; {USAGE}"
                ))),
            }
        }
        "raise" => {
            only(&args.given, &["--reason"], event)?;
            let reason = required(args.reason, "--reason", event)?;
            // A raise is read by people deciding the review, so it must say why.
            if reason.trim().is_empty() {
                return Err(Failure::usage(format!(
                    "raise needs a --reason that is not blank; {USAGE}"
                )));
            }
            Ok(Event::Raise { reason })
        }
        "receipt" => Err(Failure::usage(
            "\"receipt\" entries are written by shipit receipt".to_owned(),
        )),
        "started" => Err(Failure::usage(
            "\"started\" entries are written by shipit start".to_owned(),
        )),
        other => Err(Failure::usage(format!(
            "unknown event \"{other}\"; {USAGE}"
        ))),
    }
}

// The receipt of this kind for the slice's current version, and the findings it holds.
fn receipt_findings(
    git: &Git,
    common: &Path,
    (goal, slice): (&GoalName, &SliceName),
    kind: ReceiptKind,
) -> Result<(Oid, Vec<Stored>), Failure> {
    let refused = || {
        Failure::no(format!(
            "{slice} has no {} receipt for its current version",
            kind.name()
        ))
    };
    let key = current_key(git, common, (goal, slice), kind)?.ok_or_else(refused)?;
    let docs = read_json(&receipt_path(&store_dir(common), kind, &key));
    let findings = match docs.as_deref() {
        Some([doc]) => stored_findings(doc),
        Some(_) | None => None,
    };
    Ok((key, findings.ok_or_else(refused)?))
}

// Every check of `shipped --merge` but the trees of the merge.
fn merge_is_of_the_base(
    git: &Git,
    base_ref: &BaseRef,
    commit: &Oid,
    typed: &str,
) -> Result<(), Failure> {
    let on_base = git
        .commit_of(OsStr::new(&base_ref.full()))
        .is_some_and(|tip| git.is_ancestor(commit, &tip));
    if on_base {
        Ok(())
    } else {
        Err(Failure::no(format!(
            "{typed} is not a commit on {base_ref}"
        )))
    }
}

// A commit that came in through a merged branch is no commit of the base itself: only its own
// line, the first parents, holds what was merged there.
fn on_the_base_line(git: &Git, base_ref: &BaseRef, commit: &Oid) -> Result<(), Failure> {
    let on_line = git
        .commit_of(OsStr::new(&base_ref.full()))
        .is_some_and(|tip| on_first_parent_line(git, commit, &tip));
    if on_line {
        Ok(())
    } else {
        Err(Failure::no(format!(
            "{commit} is not on {base_ref}'s own line (its first parents)"
        )))
    }
}

// Where the reviewed change left the base: the newest commit both share.
fn fork_of(git: &Git, base_ref: &BaseRef, reviewed: &Oid) -> Option<Oid> {
    let tip = git.commit_of(OsStr::new(&base_ref.full()))?;
    merge_base(git, reviewed, &tip)
}

// The text is never resolved as a ref name: only a full object id that is a commit here.
fn reviewed_here(git: &Git, reviewed: &str) -> Option<Oid> {
    let id = Oid::parse(reviewed)?;
    git.commit_of(OsStr::new(id.as_str()))
}

enum Judged {
    Match,
    NoMatch,
    Cannot(String),
}

fn judged(is: bool) -> Judged {
    if is { Judged::Match } else { Judged::NoMatch }
}

// With the reviewed commit here, trees decide, in this order: (1) the reviewed commit itself
// matches only as a fast-forward, that is on the first-parent line of the base: as the second
// parent of a merge (a merge with an extra change, a merge of nothing) it is no match; (2) a
// commit at or before the fork never matches, even when it made the same change (a reverted
// squash that a later commit re-applies correctly does match); (3) the reviewed commit merged
// onto the first parent must give exactly the commit's tree, and that tree must differ from the
// parent's, so a commit that brings nothing never matches. Squash, rebase and merge commit are
// all that rule, and an unreviewed extra change is no match. A re-applied reverted merge (a
// revert of the revert) is no match either: merging the reviewed commit onto its parent gives the
// parent's own tree, not the commit's, so the owner ships it with --unmatched. The patch id
// only stands in for a reviewed commit that is missing: it drops whitespace and reads context,
// so it is wrong in both directions.
fn is_the_reviewed_change(
    git: &Git,
    base_ref: &BaseRef,
    commit: &Oid,
    (key, reviewed): (&str, &str),
) -> Result<Judged, Failure> {
    if let Some(here) = reviewed_here(git, reviewed) {
        return matches_by_trees(git, base_ref, commit, &here);
    }
    on_the_base_line(git, base_ref, commit)?;
    Ok(if matches_by_patch_id(git, commit, key)? {
        Judged::Match
    } else {
        Judged::Cannot(format!(
            "the reviewed commit {reviewed} is not in this clone"
        ))
    })
}

fn matches_by_trees(
    git: &Git,
    base_ref: &BaseRef,
    commit: &Oid,
    reviewed: &Oid,
) -> Result<Judged, Failure> {
    if commit == reviewed {
        let fast_forward = git
            .commit_of(OsStr::new(&base_ref.full()))
            .is_some_and(|tip| on_first_parent_line(git, commit, &tip));
        return Ok(judged(fast_forward));
    }
    on_the_base_line(git, base_ref, commit)?;
    if fork_of(git, base_ref, reviewed).is_some_and(|fork| git.is_ancestor(commit, &fork)) {
        return Ok(Judged::NoMatch);
    }
    let Some(first) = parents(git, commit)?.into_iter().next() else {
        return Ok(Judged::NoMatch);
    };
    let own = git.tree_of(OsStr::new(commit.as_str()))?;
    let before = git.tree_of(OsStr::new(first.as_str()))?;
    Ok(match merged_tree(git, &first, reviewed) {
        Merged::Tree(merged) => judged(merged == own && merged != before),
        Merged::Conflict => Judged::NoMatch,
        Merged::NoMergeBase => Judged::Cannot(format!(
            "this clone lacks the history that joins {first} and the reviewed commit {reviewed} \
             (a shallow clone?): fetch the full history and try again"
        )),
        Merged::LocalAttributes => Judged::Cannot(
            ".git/info/attributes has lines, which a merge reads and a commit does not carry: \
             empty it, or ship with --unmatched --note"
                .to_owned(),
        ),
    })
}

fn matches_by_patch_id(git: &Git, commit: &Oid, key: &str) -> Result<bool, Failure> {
    let same = |id: Option<Oid>| id.is_some_and(|id| id.as_str() == key);
    match parents(git, commit)?.as_slice() {
        [] => Ok(false),
        [only] => Ok(same(patch_id(git, only, commit)?)),
        [first, second, ..] => match merge_base(git, first, second) {
            Some(fork) => Ok(same(patch_id(git, &fork, second)?)),
            None => Ok(false),
        },
    }
}

// Both kinds of review name the reviewed change; a plan review or a test drive never does.
fn newest_review<'a>(
    entries: &'a [Logged],
    slice: &SliceName,
    counting: impl Fn(ReceiptKind, &str) -> bool,
) -> Option<(&'a str, &'a str)> {
    entries
        .iter()
        .rev()
        .filter(|logged| logged.slice == *slice)
        .find_map(|logged| match &logged.entry {
            Entry::Receipt {
                kind,
                key,
                commit: Some(commit),
                ..
            } => {
                let kind = ReceiptKind::parse(kind)?;
                match kind {
                    ReceiptKind::InformedReview | ReceiptKind::SecondOpinion => {
                        counting(kind, key).then_some((key.as_str(), commit.as_str()))
                    }
                    ReceiptKind::PlanReview | ReceiptKind::TestDrive => None,
                }
            }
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

fn already_named_by<'a>(entries: &'a [Logged], commit: &Oid) -> Option<&'a SliceName> {
    entries.iter().find_map(|logged| match &logged.entry {
        Entry::ShippedMerge {
            commit: shipped, ..
        } if shipped == commit.as_str() => Some(&logged.slice),
        Entry::ShippedMerge { .. }
        | Entry::Receipt { .. }
        | Entry::Note { .. }
        | Entry::KnownIssue { .. }
        | Entry::Answer { .. }
        | Entry::ShippedProof { .. }
        | Entry::Started { .. }
        | Entry::Raise { .. } => None,
    })
}

pub(crate) fn run(
    args: &[OsString],
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), Failure> {
    let git = Git::find()?;
    let (head, _table) = load_setup_table(&git, OsStr::new(HEAD))?;
    let args = parse_args(args)?;
    let [slice, name] = args.positional.as_slice() else {
        return Err(Failure::usage(USAGE));
    };
    let (slice_text, name) = (slice.clone(), name.clone());
    let flag_goal = args.goal.clone();
    let event = event(args, &name)?;
    let common = git.common_dir()?;
    let store = store_dir(&common);
    let goal = which_goal(
        flag_goal.as_ref(),
        git.current_branch().as_deref(),
        &goal_names(&store),
    )?;
    let roadmap = load_goal(&common, &goal)?;
    let slice = SliceName::parse(&slice_text).ok_or_else(|| {
        Failure::usage(format!(
            "no slice named \"{slice_text}\" in the roadmap of goal \"{goal}\""
        ))
    })?;
    let element = element_named(&roadmap, &slice).ok_or_else(|| {
        Failure::usage(format!(
            "no slice named \"{slice_text}\" in the roadmap of goal \"{goal}\""
        ))
    })?;
    let entries = read_logbook(&store, &goal)?;

    let entry = entry_for(
        (&git, &common, head, err),
        (&goal, &slice, element, (&entries, &roadmap)),
        event,
    )?;
    // A rerun of `shipit complete --confirm` goes on by the count of issues it made, so what
    // groups the issues stays as the failed run read it.
    let made = issues_made(&store, &goal);
    if made > 0 {
        let after: Vec<Logged> = entries
            .iter()
            .cloned()
            .chain([Logged {
                slice: slice.clone(),
                entry: entry.clone(),
            }])
            .collect();
        let findings = crate::edge::records::receipt_findings(&store, &after);
        if !keeps_made_issues(&goal, (&entries, &after), &findings, made) {
            return Err(Failure::no(format!(
                "goal {goal} has a half-done completion (metrics/{goal}.toml): rerun shipit complete \
                 {goal} --confirm before logging a known issue, a fix or a join"
            )));
        }
    }
    let text = line(&entry, &slice, &now_utc(), &tool()).map_err(Failure::usage)?;
    append_line(&logbook_path(&store, &goal), &text)?;
    writeln!(out, "logged {name} for {slice}").ok();
    Ok(())
}

// The receipt's key and the finding, after the refusals every event on a finding shares.
fn open_finding(
    git: &Git,
    common: &Path,
    (goal, slice, entries): (&GoalName, &SliceName, &[Logged]),
    kind: ReceiptKind,
    finding: &str,
) -> Result<(Oid, Stored), Failure> {
    let (key, findings) = receipt_findings(git, common, (goal, slice), kind)?;
    let found = findings
        .into_iter()
        .find(|stored| stored.id == finding)
        .ok_or_else(|| Failure::no(format!("{} has no finding {finding}", kind.name())))?;
    if closed(entries, slice, kind.name(), key.as_str())
        .iter()
        .any(|id| id == finding)
    {
        return Err(Failure::no(format!(
            "{} {finding} is already closed",
            kind.name()
        )));
    }
    Ok((key, found))
}

// The key of the receipt whose finding closes, after the refusals.
fn close_checks(
    git: &Git,
    common: &Path,
    (goal, slice, entries): (&GoalName, &SliceName, &[Logged]),
    kind: ReceiptKind,
    finding: &str,
    answering: bool,
) -> Result<String, Failure> {
    let (key, found) = open_finding(git, common, (goal, slice, entries), kind, finding)?;
    match (answering, found.is_question) {
        (true, false) => {
            // The owner's answer settles a trace the maker disputed.
            let disputed = found.class == Class::MustFix
                && found.proof == Some(Proof::Traced)
                && matches!(
                    latest_verdict(entries, slice, kind.name(), key.as_str(), finding),
                    Some(Verdict::Dispute { .. })
                );
            if disputed {
                Ok(key.to_string())
            } else {
                Err(Failure::no(format!(
                    "{finding} is not a question: fix it, or log it as a known issue"
                )))
            }
        }
        (false, true) => Err(Failure::no(format!(
            "{finding} is a question: answer it with shipit log {slice} answer"
        ))),
        (true, true) | (false, false) => Ok(key.to_string()),
    }
}

fn verdict_checks(
    git: &Git,
    common: &Path,
    (goal, slice, entries): (&GoalName, &SliceName, &[Logged]),
    (kind, finding, by, verdict): (ReceiptKind, String, String, Verdict),
) -> Result<Entry, Failure> {
    // Status never asks for a verdict on the plan: its findings are fixed in the plan.
    match kind {
        ReceiptKind::PlanReview => {
            return Err(Failure::no(
                "a plan-review finding is not agreed or disputed: fix the plan, or log it as a known issue",
            ));
        }
        ReceiptKind::InformedReview | ReceiptKind::SecondOpinion | ReceiptKind::TestDrive => {}
    }
    let (key, found) = open_finding(git, common, (goal, slice, entries), kind, &finding)?;
    if found.class != Class::MustFix || found.proof != Some(Proof::Traced) {
        return Err(Failure::no(format!(
            "{} {finding} is not traced: only a traced must-fix finding is agreed or disputed",
            kind.name()
        )));
    }
    let repeated = match (
        latest_verdict(entries, slice, kind.name(), key.as_str(), &finding),
        &verdict,
    ) {
        (Some(Verdict::Agree), Verdict::Agree) => Some("agreed"),
        (Some(Verdict::Dispute { .. }), Verdict::Dispute { .. }) => Some("disputed"),
        (
            Some(Verdict::Agree | Verdict::Dispute { .. }) | None,
            Verdict::Agree | Verdict::Dispute { .. },
        ) => None,
    };
    if let Some(word) = repeated {
        return Err(Failure::no(format!(
            "{} {finding} is already {word}",
            kind.name()
        )));
    }
    let text = TraceVerdict {
        kind,
        finding,
        key: key.to_string(),
        by,
        verdict,
    }
    .note();
    Ok(Entry::Note { text })
}

fn no_wait_entry(
    git: &Git,
    common: &Path,
    at: (&GoalName, &SliceName, &[Logged]),
    (kind, finding, by, reason): (ReceiptKind, String, String, String),
) -> Result<Entry, Failure> {
    // As for a verdict, status never asks the reviewer about the plan: its findings are fixed there.
    match kind {
        ReceiptKind::PlanReview => {
            return Err(Failure::no(
                "a plan-review finding takes no no-wait: fix the plan, or log it as a known issue",
            ));
        }
        ReceiptKind::InformedReview | ReceiptKind::SecondOpinion | ReceiptKind::TestDrive => {}
    }
    let key = close_checks(git, common, at, kind, &finding, false)?;
    let text = NoWait {
        kind,
        finding,
        key,
        by,
        reason,
    }
    .note();
    Ok(Entry::Note { text })
}

fn not_known(slice: &SliceName, kind: ReceiptKind, finding: &str) -> Failure {
    Failure::no(format!(
        "{} {finding} is not a known issue of {slice}",
        kind.name()
    ))
}

fn same_entry(
    (entries, slice): (&[Logged], &SliceName),
    (kind, finding): (ReceiptKind, String),
    (as_kind, as_finding): (ReceiptKind, String),
    by: String,
) -> Result<Entry, Failure> {
    let key = newest_known_key(entries, slice, kind.name(), &finding)
        .ok_or_else(|| not_known(slice, kind, &finding))?;
    let as_key = newest_known_key(entries, slice, as_kind.name(), &as_finding)
        .ok_or_else(|| not_known(slice, as_kind, &as_finding))?;
    let notes = same_notes(entries, slice);
    if joined(
        &notes,
        (kind.name(), &finding, key),
        (as_kind.name(), &as_finding, as_key),
    ) {
        return Err(Failure::no(format!(
            "{} {finding} is already joined with {} {as_finding}",
            kind.name(),
            as_kind.name()
        )));
    }
    let text = SameNote {
        kind: kind.name().to_owned(),
        finding,
        key: key.to_owned(),
        as_kind: as_kind.name().to_owned(),
        as_finding,
        as_key: as_key.to_owned(),
        by,
    }
    .note();
    Ok(Entry::Note { text })
}

fn fixed_entry(
    (entries, slice): (&[Logged], &SliceName),
    (kind, finding): (ReceiptKind, String),
    (by, text): (String, String),
) -> Result<Entry, Failure> {
    if newest_known_key(entries, slice, kind.name(), &finding).is_none() {
        return Err(not_known(slice, kind, &finding));
    }
    let key = newest_unfixed_key(entries, slice, kind.name(), &finding)
        .ok_or_else(|| Failure::no(format!("{} {finding} is already fixed", kind.name())))?;
    // Ids restart in each receipt: the newest is a guess when older rounds still have the id open.
    let open = unfixed_keys(entries, slice, kind.name(), &finding);
    if open.len() > 1 {
        return Err(Failure::no(format!(
            "{} {finding} is an open known issue at {} receipts ({}): log the one fixed as a note, fixed: {} {finding} at <key> by <w>: <where>",
            kind.name(),
            open.len(),
            open.join(", "),
            kind.name()
        )));
    }
    let text = FixedNote {
        kind: kind.name().to_owned(),
        finding,
        key: key.to_owned(),
        by,
        text,
    }
    .note();
    Ok(Entry::Note { text })
}

fn refuse_second_shipping(entries: &[Logged], slice: &SliceName) -> Result<(), Failure> {
    if is_shipped_by(entries, slice) {
        return Err(Failure::no(format!("{slice} is already shipped")));
    }
    Ok(())
}

fn refuse_a_split_slice(slice: &SliceName, parts: &[SliceName]) -> Result<(), Failure> {
    if parts.is_empty() {
        return Ok(());
    }
    Err(Failure::no(format!(
        "{slice} is split into {}: its parts ship, not {slice}",
        comma_list(parts)
    )))
}

fn refuse_before_its_slices(
    (entries, roadmap): (&[Logged], &Roadmap),
    (slice, after): (&SliceName, &[SliceName]),
) -> Result<(), Failure> {
    let shipped: Vec<SliceName> = roadmap
        .elements
        .iter()
        .map(element_name)
        .filter(|name| is_shipped_by(entries, name))
        .cloned()
        .collect();
    let splits = splits(roadmap);
    let waiting = waiting_on(slice, after, (&carried(&shipped, &splits), &splits));
    if waiting.is_empty() {
        return Ok(());
    }
    Err(Failure::no(format!(
        "{slice} is not ready: wait for {} to ship",
        comma_list(waiting)
    )))
}

// With no tree match the owner's word stands, but the commit must still come after the point
// where the reviewed change left the base: the root commit is nobody's merge of it.
fn refuse_a_commit_before_the_change(
    git: &Git,
    base_ref: &BaseRef,
    commit: &Oid,
    (typed, reviewed): (&str, &str),
) -> Result<(), Failure> {
    let fork = Oid::parse(reviewed).and_then(|reviewed| fork_of(git, base_ref, &reviewed));
    match fork {
        Some(fork) if git.is_ancestor(commit, &fork) => Err(Failure::no(format!(
            "{typed} is not after the reviewed change left {base_ref}"
        ))),
        Some(_) | None => Ok(()),
    }
}

// The receipt's rank must hold under the base's policy at log time, as status judges it.
fn review_counts(
    store: &Path,
    policy: &Setup,
    (slice, entries): (&SliceName, &[Logged]),
    kind: ReceiptKind,
    key: &str,
) -> bool {
    Oid::parse(key).is_some_and(|oid| {
        let docs = read_json(&receipt_path(store, kind, &oid));
        read_receipt(docs.as_deref()).is_some_and(|view| {
            counts(
                &view,
                policy,
                key,
                &closed(entries, slice, kind.name(), key),
            )
        })
    })
}

fn shipped_merge(
    (git, store, policy, base_ref): (&Git, &Path, &Setup, &BaseRef),
    (slice, entries): (&SliceName, &[Logged]),
    (typed, unmatched, note): (&str, bool, Option<String>),
) -> Result<Entry, Failure> {
    refuse_second_shipping(entries, slice)?;
    let any = newest_review(entries, slice, |_kind, _key| true).ok_or_else(|| {
        Failure::no(format!(
            "{slice} has no review receipt: nothing was reviewed to ship"
        ))
    })?;
    let counting = newest_review(entries, slice, |kind, key| {
        review_counts(store, policy, (slice, entries), kind, key)
    });
    let not_on_base = || Failure::no(format!("{typed} is not a commit on {base_ref}"));
    let commit = git.commit_of(OsStr::new(typed)).ok_or_else(not_on_base)?;
    merge_is_of_the_base(git, base_ref, &commit, typed)?;
    if let Some(other) = already_named_by(entries, &commit) {
        return Err(Failure::no(format!(
            "{typed} is already named by {other}'s shipped entry"
        )));
    }
    if unmatched {
        on_the_base_line(git, base_ref, &commit)?;
        let (_key, reviewed) = counting.unwrap_or(any);
        refuse_a_commit_before_the_change(git, base_ref, &commit, (typed, reviewed))?;
    } else {
        let counted =
            counting.ok_or_else(|| Failure::no(format!("{slice} has no review that counts")))?;
        let refusal =
            format!("{typed} is not the merge of {slice}'s reviewed change into {base_ref}");
        match is_the_reviewed_change(git, base_ref, &commit, counted)? {
            Judged::Match => {}
            Judged::NoMatch => return Err(Failure::no(refusal)),
            Judged::Cannot(cause) => return Err(Failure::no(format!("{refusal}: {cause}"))),
        }
    }
    Ok(Entry::ShippedMerge {
        commit: commit.to_string(),
        matched: !unmatched,
        note,
    })
}

// One tuple for the slice an event is for, so `entry_for` stays within the argument count lint.
type Target<'a> = (
    &'a GoalName,
    &'a SliceName,
    &'a Element,
    (&'a [Logged], &'a Roadmap),
);

#[expect(
    clippy::too_many_lines,
    reason = "one arm for each event and kind of element; split, each part would take the same arguments"
)]
fn entry_for(
    (git, common, head, err): (&Git, &Path, Setup, &mut dyn Write),
    (goal, slice, element, (entries, roadmap)): Target<'_>,
    event: Event,
) -> Result<Entry, Failure> {
    let closing = |kind, finding: &str, answering| {
        close_checks(
            git,
            common,
            (goal, slice, entries),
            kind,
            finding,
            answering,
        )
    };
    let entry = match (event, element) {
        (Event::Note { text }, _) => Entry::Note { text },
        (Event::Raise { reason }, Element::Slice(_)) => Entry::Raise { reason },
        (Event::Raise { .. }, Element::Proof(_)) => {
            return Err(Failure::usage(format!(
                "\"{slice}\" is a proof step: it has no review level"
            )));
        }
        (
            Event::KnownIssue {
                kind,
                finding,
                reason,
                by,
            },
            Element::Slice(_),
        ) => Entry::KnownIssue {
            kind: kind.name().to_owned(),
            key: closing(kind, &finding, false)?,
            finding,
            reason,
            by,
        },
        (
            Event::Answer {
                kind,
                finding,
                text,
                by,
            },
            Element::Slice(_),
        ) => Entry::Answer {
            kind: kind.name().to_owned(),
            key: closing(kind, &finding, true)?,
            finding,
            text,
            by,
        },
        (
            Event::Verdict {
                kind,
                finding,
                by,
                verdict,
            },
            Element::Slice(_),
        ) => verdict_checks(
            git,
            common,
            (goal, slice, entries),
            (kind, finding, by, verdict),
        )?,
        (
            Event::NoWait {
                kind,
                finding,
                by,
                reason,
            },
            Element::Slice(_),
        ) => no_wait_entry(
            git,
            common,
            (goal, slice, entries),
            (kind, finding, by, reason),
        )?,
        (
            Event::Same {
                kind,
                finding,
                as_kind,
                as_finding,
                by,
            },
            Element::Slice(_),
        ) => same_entry((entries, slice), (kind, finding), (as_kind, as_finding), by)?,
        (
            Event::Fixed {
                kind,
                finding,
                by,
                text,
            },
            Element::Slice(_),
        ) => fixed_entry((entries, slice), (kind, finding), (by, text))?,
        (
            Event::KnownIssue { .. }
            | Event::Answer { .. }
            | Event::Verdict { .. }
            | Event::NoWait { .. },
            Element::Proof(_),
        ) => {
            return Err(Failure::usage(format!(
                "\"{slice}\" is a proof step: it has no receipts"
            )));
        }
        (Event::Same { .. } | Event::Fixed { .. }, Element::Proof(_)) => {
            return Err(Failure::usage(format!(
                "\"{slice}\" is a proof step: it has no known issues"
            )));
        }
        (Event::ShippedProof { note }, Element::Proof(proof)) => {
            refuse_second_shipping(entries, slice)?;
            refuse_before_its_slices((entries, roadmap), (slice, &proof.after))?;
            Entry::ShippedProof { note }
        }
        (Event::ShippedProof { .. }, Element::Slice(_)) => {
            return Err(Failure::usage(format!(
                "\"{slice}\" is a slice: it ships with --merge <commit>"
            )));
        }
        (Event::ShippedMerge { .. }, Element::Proof(_)) => {
            return Err(Failure::usage(format!(
                "\"{slice}\" is a proof step: it ships with --note <evidence>"
            )));
        }
        (
            Event::ShippedMerge {
                merge,
                unmatched,
                note,
            },
            Element::Slice(found),
        ) => {
            refuse_a_split_slice(slice, &found.split_into)?;
            let (policy, base_ref) = load_policy(git, head, err)?;
            let store = store_dir(common);
            let at = (git, store.as_path(), &policy, &base_ref);
            shipped_merge(at, (slice, entries), (&merge, unmatched, note))?
        }
    };
    Ok(entry)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use proptest::collection::{btree_set, vec};
    use proptest::prelude::*;

    use super::*;

    const KINDS: [&str; 4] = [
        "plan-review",
        "informed-review",
        "second-opinion",
        "test-drive",
    ];

    fn slice(index: u8) -> SliceName {
        SliceName::parse(if index == 0 { "beta" } else { "gamma" }).expect("a slice name")
    }

    fn logged(place: usize, (of, kind, key, has_commit): (u8, u8, u8, bool)) -> Logged {
        let entry = match KINDS.get(usize::from(kind)) {
            Some(name) => Entry::Receipt {
                kind: (*name).to_owned(),
                key: format!("{key:040}"),
                tree: None,
                commit: has_commit.then(|| format!("c{place}")),
                result: "approve".to_owned(),
                findings: 0,
                author: "sonnet:high".to_owned(),
                by: "opus:high".to_owned(),
                rank: "ok".to_owned(),
            },
            None => Entry::Note {
                text: "a note".to_owned(),
            },
        };
        Logged {
            slice: slice(of),
            entry,
        }
    }

    proptest! {
        #[test]
        fn the_reviewed_change_is_the_newest_counting_review_of_either_kind(
            shape in vec((0_u8..2, 0_u8..5, 0_u8..4, any::<bool>()), 0..12),
            counting in btree_set((0_u8..4, 0_u8..4), 0..8),
        ) {
            let entries: Vec<Logged> = shape
                .iter()
                .enumerate()
                .map(|(place, one)| logged(place, *one))
                .collect();
            let set: &BTreeSet<(u8, u8)> = &counting;
            let found = newest_review(&entries, &slice(0), |kind, key| {
                let kind_index = KINDS.iter().position(|name| *name == kind.name());
                let key_index = key.parse::<u8>().ok();
                kind_index
                    .zip(key_index)
                    .is_some_and(|(k, n)| u8::try_from(k).is_ok_and(|k| set.contains(&(k, n))))
            });
            let expected = shape.iter().enumerate().rev().find_map(
                |(place, &(of, kind, key, has_commit))| {
                    (of == 0 && (kind == 1 || kind == 2) && has_commit && set.contains(&(kind, key)))
                        .then(|| (format!("{key:040}"), format!("c{place}")))
                },
            );
            prop_assert_eq!(
                found.map(|(key, commit)| (key.to_owned(), commit.to_owned())),
                expected
            );
        }
    }
}
