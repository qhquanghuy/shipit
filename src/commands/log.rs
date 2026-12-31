use std::ffi::{OsStr, OsString};
use std::io::Write;

use toml::Table;

use crate::commands::setup::load_setup_table;
use crate::edge::clock::now_utc;
use crate::edge::files::read_text;
use crate::edge::git::Git;
use crate::edge::goal_lock::lock_goal;
use crate::edge::goal_place::{repo_goals, slice_git, stand};
use crate::edge::places::{Goals, Repo};
use crate::edge::records::{
    append_logbook, load_goal, metrics_path, read_logbook_noting, receipt_findings, receipt_path,
};
use crate::edge::setup_file::setup_used;
use crate::edge::slice_git::{
    Merged, current_key, load_policy, merge_base, merged_tree, on_first_parent_line, parents,
    patch_id,
};
use crate::edge::store::read_json;
use crate::pure::base::BaseRef;
use crate::pure::complete::{keeps_made_issues, recorded_issues};
use crate::pure::failure::Failure;
use crate::pure::flags::{goal_flag, once, unknown_argument, worker_flag};
use crate::pure::goal::GoalName;
use crate::pure::goal_pick::{element_named, which_goal};
use crate::pure::goal_repo::GoalRepos;
use crate::pure::log_rules::{
    Case, Decided, Event, Merge, Seen, already_named_by, decide, needs_receipt, newest_review,
};
use crate::pure::logbook::{Entry, Logged, closed, is_shipped_by, line};
use crate::pure::receipt::Oid;
use crate::pure::review::{
    ReceiptKind, Verdict, counts, read_receipt, reviewed_from, stored_findings, tool,
};
use crate::pure::roadmap::{Roadmap, SliceName};
use crate::pure::setup::{HEAD, Setup, toml_table};
use crate::pure::ship_across::{entries_of, homes, recorded};

pub(crate) const HIDDEN: bool = false;
pub(crate) const NEEDS_SETUP: bool = true;
pub(crate) const USAGE: &str = "usage: shipit log <slice> <note|known-issue|answer|agree|dispute|no-wait|same|fixed|shipped|raise> [--text <t>] [--kind <k>] [--finding <Fn>] [--as <kind>:<Fn>] [--key <key>] [--as-key <key>] [--reason <t>] [--by <w>] [--merge <commit>] [--note <evidence>] [--unmatched] [--goal <name>]";
pub(crate) const SUMMARY: &str = "Appends one event to the goal's logbook.";
pub(crate) const EXITS: [&str; 4] = [
    "logged",
    "refused: no receipt of that kind for this version, no such finding, already closed, a finding that is not traced, a verdict or a no-wait on a plan-review finding, the same verdict again, no such known issue, already joined, already fixed, a fix of a finding open in more than one receipt, a shipped entry that does not match the merge, a split slice logged as shipped, a proof step whose slices have not all shipped, or a known issue, a fix or a join that changes an issue a half-done completion of the goal already made",
    "usage, setup, goal or logbook error, or the goal locked by another shipit log",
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
    key: Option<String>,
    as_key: Option<String>,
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
            Some("--key") => ("--key", &mut parsed.key),
            Some("--as-key") => ("--as-key", &mut parsed.as_key),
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

// A file that is no completion, or one whose first issue failed, made none: a rerun then opens
// every issue anew, so nothing it reads can be skipped.
fn issues_made<T: Default>(
    goals: &Goals,
    goal: &GoalName,
    read: impl FnOnce(&Table) -> Option<T>,
) -> T {
    read_text(&metrics_path(goals, goal))
        .ok()
        .and_then(|text| toml_table(text.as_bytes()).ok())
        .and_then(|table| read(&table))
        .unwrap_or_default()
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
    only(
        &args.given,
        &["--kind", "--finding", "--key", "--as", "--as-key", "--by"],
        event,
    )?;
    let by = worker_flag("--by", args.by.as_deref(), USAGE)?.to_string();
    let (as_kind, as_finding) = parse_as(&required(args.also, "--as", event)?)?;
    Ok(Event::Same {
        kind: receipt_kind(args.kind, event)?,
        finding: required(args.finding, "--finding", event)?,
        key: args.key,
        as_kind,
        as_finding,
        as_key: args.as_key,
        by,
    })
}

fn fixed_event(args: Args, event: &str) -> Result<Event, Failure> {
    only(
        &args.given,
        &["--kind", "--finding", "--key", "--by", "--text"],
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
        key: args.key,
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
                    Ok(Event::ShippedMerge(Merge {
                        commit: merge,
                        unmatched,
                        note,
                    }))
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

// The receipt of this kind for the slice's current version, when it is there and can be read.
// A shipped slice's check was judged before its merge, as in status: a later setup does not take
// it away.
fn read_seen(
    git: &Git,
    (goals, repo, entries): (&Goals, &Repo, &[Logged]),
    (goal, slice): (&GoalName, &SliceName),
    kind: ReceiptKind,
) -> Result<Option<Seen>, Failure> {
    let now = if is_shipped_by(entries, slice) {
        None
    } else {
        Some(setup_used(git)?)
    };
    let Some(key) = current_key(git, (goals, repo, now.as_ref()), (goal, slice), kind)? else {
        return Ok(None);
    };
    let docs = read_json(&receipt_path(goals, repo, kind, &key));
    let findings = match docs.as_deref() {
        Some([doc]) => stored_findings(doc),
        Some(_) | None => None,
    };
    Ok(findings.map(|findings| Seen { key, findings }))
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
// so it is wrong in both directions. A slice that stood on another one and was put on the base after
// its review is asked once more, from the commit it was reviewed from: seen from the base the change
// also holds the slice below, which the base has by another commit. A private slice's key also holds
// its map's hash, so the patch id never stands in for it: it is reviewed in its own clone, where the
// reviewed commit is.
fn is_the_reviewed_change(
    git: &Git,
    base_ref: &BaseRef,
    commit: &Oid,
    (key, reviewed, from): (&str, &str, Option<&Oid>),
) -> Result<Judged, Failure> {
    if let Some(here) = reviewed_here(git, reviewed) {
        return matches_by_trees(git, base_ref, commit, (&here, from));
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
    (reviewed, from): (&Oid, Option<&Oid>),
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
    let is_it = |merged: &Oid| *merged == own && *merged != before;
    let moved = || {
        from.filter(|from| !git.is_ancestor(from, &first))
            .is_some_and(
                |from| match merged_tree(git, &first, reviewed, Some(from)) {
                    Merged::Tree(merged) => is_it(&merged),
                    Merged::Conflict | Merged::NoMergeBase | Merged::LocalAttributes => false,
                },
            )
    };
    Ok(match merged_tree(git, &first, reviewed, None) {
        Merged::Tree(merged) => judged(is_it(&merged) || moved()),
        Merged::Conflict => judged(moved()),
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

// A rerun of `shipit complete --confirm` goes on by the count of issues it made, so what groups the
// issues stays as the failed run read it. Over several repositories each has its own count, and with
// an unknown one nobody can tell which issues are whose.
fn refuse_to_change_made_issues(
    (goals, repo): (&Goals, &Repo),
    (goal, roadmap, repos): (&GoalName, &Roadmap, Option<&GoalRepos>),
    (entries, slice, entry): (&[Logged], &SliceName, &Entry),
) -> Result<(), Failure> {
    let after: Vec<Logged> = entries
        .iter()
        .cloned()
        .chain([Logged {
            slice: slice.clone(),
            entry: entry.clone(),
        }])
        .collect();
    let (made, before, after) = match repos {
        None => {
            let made = issues_made(goals, goal, recorded_issues);
            (made.len(), entries.to_vec(), after)
        }
        Some(repos) => {
            let made = issues_made(goals, goal, |table| recorded(table, repos));
            if made.iter().all(|one| one.issues.is_empty()) {
                return Ok(());
            }
            let homes = homes(goal, repos, roadmap, &after)
                .map_err(|lost| Failure::usage(lost.join("\n")))?;
            let Some(own) = made.iter().find(|one| homes.is_in(slice, &one.name)) else {
                return Ok(());
            };
            let of_it = |all: &[Logged]| entries_of(&homes, &own.name, all);
            (own.issues.len(), of_it(entries), of_it(&after))
        }
    };
    if made == 0 {
        return Ok(());
    }
    let findings = receipt_findings(goals, repo, &after);
    if keeps_made_issues(goal, (&before, &after), &findings, made) {
        return Ok(());
    }
    Err(Failure::no(format!(
        "goal {goal} has a half-done completion (metrics/{goal}.toml): rerun shipit complete \
         {goal} --confirm before logging a known issue, a fix or a join"
    )))
}

pub(crate) fn run(
    args: &[OsString],
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), Failure> {
    let stand = stand(args)?;
    stand.gate()?;
    let args = parse_args(args)?;
    let [slice, name] = args.positional.as_slice() else {
        return Err(Failure::usage(USAGE));
    };
    let (slice_text, name) = (slice.clone(), name.clone());
    let flag_goal = args.goal.clone();
    let event = event(args, &name)?;
    let found = repo_goals(stand.git())?;
    let goals = found.goals();
    let goal = which_goal(
        flag_goal.as_ref(),
        stand.git().current_branch().as_deref(),
        &found.names(),
    )?;
    found.own(&goal)?;
    let roadmap = load_goal(goals, &goal)?;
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
    let git = slice_git(stand, &found, (&goal, &roadmap), &slice)?;
    let repo = Repo::of(&git.common_dir()?);
    // Read, decide and append under one lock, so a parallel `shipit log` decides on what it appends to.
    let _lock = lock_goal(goals, &goal)?;
    let (entries, unfinished) = read_logbook_noting(goals, &goal)?;
    if let Some(warning) = unfinished {
        writeln!(err, "shipit: {warning}").ok();
    }
    let seen = match needs_receipt(&event, element) {
        Some(kind) => read_seen(&git, (goals, &repo, &entries), (&goal, &slice), kind)?,
        None => None,
    };
    let case = Case {
        slice: &slice,
        element,
        entries: &entries,
        roadmap: &roadmap,
    };
    let entry = match decide(&case, event, seen)? {
        Decided::Entry(entry) => entry,
        Decided::Ship(merge) => {
            let (head, _table) = load_setup_table(&git, OsStr::new(HEAD))?;
            let (policy, base_ref) = load_policy(&git, head, err)?;
            let at = (&git, (goals, &repo), &policy, &base_ref);
            shipped_merge(at, (&slice, &entries), merge)?
        }
    };
    let of = (&goal, &roadmap, found.several(&goal));
    refuse_to_change_made_issues((goals, &repo), of, (&entries, &slice, &entry))?;
    let text = line(&entry, &slice, &now_utc(), &tool()).map_err(Failure::usage)?;
    append_logbook(goals, &goal, &text)?;
    writeln!(out, "logged {name} for {slice}").ok();
    Ok(())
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
    (goals, repo): (&Goals, &Repo),
    policy: &Setup,
    (slice, entries): (&SliceName, &[Logged]),
    kind: ReceiptKind,
    key: &str,
) -> bool {
    Oid::parse(key).is_some_and(|oid| {
        let docs = read_json(&receipt_path(goals, repo, kind, &oid));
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

// Both kinds of a review share their key, and either may be the one of the reviewed commit.
fn reviewed_from_receipts(
    (goals, repo): (&Goals, &Repo),
    key: &str,
    reviewed: &str,
) -> Option<Oid> {
    let key = Oid::parse(key)?;
    [ReceiptKind::InformedReview, ReceiptKind::SecondOpinion]
        .into_iter()
        .filter_map(|kind| read_json(&receipt_path(goals, repo, kind, &key)))
        .find_map(|docs| reviewed_from(docs.first()?, reviewed))
}

fn shipped_merge(
    (git, places, policy, base_ref): (&Git, (&Goals, &Repo), &Setup, &BaseRef),
    (slice, entries): (&SliceName, &[Logged]),
    Merge {
        commit: typed,
        unmatched,
        note,
    }: Merge,
) -> Result<Entry, Failure> {
    let typed = typed.as_str();
    let any = newest_review(entries, slice, |_kind, _key| true).ok_or_else(|| {
        Failure::no(format!(
            "{slice} has no review receipt: nothing was reviewed to ship"
        ))
    })?;
    let counting = newest_review(entries, slice, |kind, key| {
        review_counts(places, policy, (slice, entries), kind, key)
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
        let (key, reviewed) = counted;
        let from = reviewed_from_receipts(places, key, reviewed);
        match is_the_reviewed_change(git, base_ref, &commit, (key, reviewed, from.as_ref()))? {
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
