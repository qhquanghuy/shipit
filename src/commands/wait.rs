use std::ffi::{OsStr, OsString};
use std::io::Write;

use crate::commands::setup::load_setup_table;
use crate::edge::git::Git;
use crate::edge::goal_place::{repo_goals, slice_git, stand};
use crate::edge::merged_commit::merged_commit;
use crate::edge::records::{load_goal, read_logbook};
use crate::edge::slice_end::{fast_forward_base, fetch_base, pause, remove_slice};
use crate::edge::slice_git::{branch_tip, load_policy};
use crate::pure::branch::slice_branch;
use crate::pure::failure::Failure;
use crate::pure::flags::{goal_flag, once, unknown_argument};
use crate::pure::goal::GoalName;
use crate::pure::goal_pick::{element_named, which_goal};
use crate::pure::logbook::is_shipped_by;
use crate::pure::merged::{after_fetch, rounds, seconds, still_failing, was_reviewed};
use crate::pure::receipt::Oid;
use crate::pure::roadmap::{Element, SliceName};
use crate::pure::setup::HEAD;

pub(crate) const HIDDEN: bool = false;
pub(crate) const NEEDS_SETUP: bool = true;
pub(crate) const USAGE: &str =
    "usage: shipit wait <slice> [--timeout <secs>] [--every <secs>] [--goal <name>]";
pub(crate) const SUMMARY: &str = "Waits until the slice is merged into the base, fetching the base from origin before each look (every 30 seconds, for 1 hour at most, unless --every and --timeout say otherwise). A merge is a merge commit, a fast-forward, or a squash, found by the patch id of the slice's whole change; then it fast-forwards the local base in the main working copy when that is clean and on the base (it says why when not), logs the slice shipped with the merge commit as shipit log <slice> shipped --merge does, removes the slice's worktree when it is clean and not the folder it runs in, and deletes the slice's local branch, one line for each. Run it in the background after the pull request is open.";
pub(crate) const EXITS: [&str; 4] = [
    "merged and shipped",
    "refused: the slice has no review receipt, or the merge does not match its reviewed change; or the timeout ran out",
    "usage, setup, goal, roadmap or logbook error",
    "",
];

const TIMEOUT: u64 = 3600;
const EVERY: u64 = 30;

struct Args {
    slice: String,
    goal: Option<GoalName>,
    timeout: u64,
    every: u64,
}

fn parse_args(args: &[OsString]) -> Result<Args, Failure> {
    let (mut goal, mut timeout, mut every) = (None, None, None);
    let mut slice = Vec::new();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.to_str() {
            Some("--goal") => goal_flag(&mut goal, rest.next(), USAGE)?,
            Some("--timeout") => once(&mut timeout, "--timeout", rest.next(), USAGE)?,
            Some("--every") => once(&mut every, "--every", rest.next(), USAGE)?,
            Some(flag) if flag.starts_with("--") => return Err(unknown_argument(arg, USAGE)),
            Some(word) => slice.push(word.to_owned()),
            None => return Err(unknown_argument(arg, USAGE)),
        }
    }
    let [slice] = slice.as_slice() else {
        return Err(Failure::usage(USAGE));
    };
    let secs = |flag: &str, text: Option<String>, default: u64| match text {
        Some(text) => seconds(flag, &text, USAGE),
        None => Ok(default),
    };
    Ok(Args {
        slice: slice.clone(),
        goal,
        timeout: secs("--timeout", timeout, TIMEOUT)?,
        every: secs("--every", every, EVERY)?,
    })
}

// What a merge sets going, each step one line; a step that cannot go on its own stops nothing
// after it, but a refusal of the log does, as it does for `shipit log`.
fn ship(
    git: &Git,
    (goal, slice): (&GoalName, &SliceName),
    (commit, base): (&Oid, &crate::pure::base::BaseRef),
    (out, err): (&mut dyn Write, &mut dyn Write),
) -> Result<(), Failure> {
    writeln!(out, "{slice} is merged into {base} by {commit}").ok();
    writeln!(out, "{}", fast_forward_base(git, base)?).ok();
    let typed: Vec<OsString> = [
        slice.to_string().as_str(),
        "shipped",
        "--merge",
        commit.as_str(),
        "--goal",
        goal.to_string().as_str(),
    ]
    .iter()
    .map(OsString::from)
    .collect();
    crate::commands::log::run(&typed, out, err)?;
    for line in remove_slice(git, goal, slice) {
        writeln!(out, "{line}").ok();
    }
    Ok(())
}

pub(crate) fn run(
    args: &[OsString],
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), Failure> {
    let stand = stand(args)?;
    stand.gate()?;
    let args = parse_args(args)?;
    let found = repo_goals(stand.git())?;
    let goals = found.goals();
    let goal = which_goal(
        args.goal.as_ref(),
        stand.git().current_branch().as_deref(),
        &found.names(),
    )?;
    found.own(&goal)?;
    let roadmap = load_goal(goals, &goal)?;
    let unknown = || {
        Failure::usage(format!(
            "no slice named \"{}\" in the roadmap of goal \"{goal}\"",
            args.slice
        ))
    };
    let slice = SliceName::parse(&args.slice).ok_or_else(unknown)?;
    match element_named(&roadmap, &slice).ok_or_else(unknown)? {
        Element::Slice(_) => {}
        Element::Proof(_) => {
            return Err(Failure::usage(format!(
                "\"{slice}\" is a proof step: it is never merged"
            )));
        }
    }
    let git = slice_git(stand, &found, (&goal, &roadmap), &slice)?;
    let (head, _table) = load_setup_table(&git, OsStr::new(HEAD))?;
    let (_policy, base_ref) = load_policy(&git, head, err)?;
    let branch = slice_branch(&goal, &slice);
    let mut failing = None;
    for round in 0..rounds(args.timeout, args.every) {
        if round > 0 {
            pause(args.every);
        }
        let entries = read_logbook(goals, &goal)?;
        if is_shipped_by(&entries, &slice) {
            writeln!(out, "{slice} is already shipped").ok();
            return Ok(());
        }
        let own: Vec<_> = entries
            .into_iter()
            .filter(|logged| logged.slice == slice)
            .collect();
        if !was_reviewed(&own) {
            return Err(Failure::no(format!(
                "{slice} has no review receipt: nothing was reviewed to ship"
            )));
        }
        // A fetch that fails is told and tried again at the next look: the network may be back.
        let fetched = fetch_base(&git, &base_ref);
        let failure = fetched
            .as_ref()
            .err()
            .map(|failure| failure.message.as_str());
        let (next, lines) = after_fetch(failing, failure);
        failing = next;
        for line in lines {
            writeln!(err, "shipit: {line}").ok();
        }
        let merged = match branch_tip(&git, &branch) {
            Some(tip) => merged_commit(&git, &base_ref, &tip)?,
            None => None,
        };
        if let Some(commit) = merged {
            if let Some(line) = still_failing(failing) {
                writeln!(err, "shipit: {line}").ok();
            }
            return ship(&git, (&goal, &slice), (&commit, &base_ref), (out, err));
        }
    }
    if let Some(line) = still_failing(failing) {
        writeln!(err, "shipit: {line}").ok();
    }
    Err(Failure::no(format!(
        "timeout: {slice} is not merged into {base_ref} after {} seconds",
        args.timeout
    )))
}
