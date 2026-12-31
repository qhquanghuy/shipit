use std::ffi::{OsStr, OsString};
use std::io::Write;

use crate::edge::git::Git;
use crate::edge::goal_place::stand;
use crate::edge::places::Repo;
use crate::edge::records::read_logbook;
use crate::edge::slice_git::refuse_unclean_work;
use crate::edge::slice_open::{OpenSlice, open_slice};
use crate::edge::stands_on::{
    AtConflict, Rebased, forget_below, read_below, rebase_left, rebase_onto,
};
use crate::edge::store::drop_check_receipt;
use crate::edge::worktrees::ensure_slice_worktree;
use crate::pure::branch::slice_branch;
use crate::pure::failure::Failure;
use crate::pure::flags::slice_and_goal;
use crate::pure::logbook::{Logged, merge_of};
use crate::pure::next_command::onto_base_command;
use crate::pure::receipt::Oid;
use crate::pure::roadmap::splits;
use crate::pure::stands_on::{Below, Move, MoveFacts, merge_below, next_move, sits};
use crate::pure::state::waiting_on;
use crate::pure::worktrees::slice_worktree;

pub(crate) const HIDDEN: bool = false;
pub(crate) const NEEDS_SETUP: bool = true;
pub(crate) const USAGE: &str = "usage: shipit onto-base <slice> [--goal <name>] [--leave-conflict]";
const LEAVE: &str = "--leave-conflict";
pub(crate) const SUMMARY: &str = "Puts a slice that stands on another one onto the base, once that one is merged and logged shipped (every part, when it was split): rebases only the slice's own commits onto the base's tip, in the slice's worktree, then removes the check receipt of the version it ends on and the record of what it stood on, so shipit check must run again. A branch that already is on the base only loses the record and the receipt. It never moves the branch below or a pushed branch, and a rebase that stops is taken back, or with --leave-conflict left in the slice's worktree to be settled there. It fetches nothing: shipit wait did when it logged the merge.";
pub(crate) const EXITS: [&str; 4] = [
    "moved, or only its record removed, or it stands on no other slice",
    "refused, the branch and its record are as before: the slice below has not shipped, its merge is not on the base here, the branch holds neither the slice below nor its merge, the branch was pushed or is checked out elsewhere, the slice's worktree is on another branch or cannot be made, or the rebase stopped (with --leave-conflict it is left in the slice's worktree)",
    "usage, setup, goal, roadmap or logbook error, a record that does not read, no such branch here, or a rebase that could not be taken back",
    "uncommitted changes in the slice's worktree, or a tracked file hidden from git",
];

fn facts<'a>(
    open: &'a OpenSlice,
    (below, entries): (&'a Below, &[Logged]),
    (head, tip): (&Oid, &Oid),
) -> MoveFacts<'a> {
    let git = &open.git;
    let splits = splits(&open.roadmap);
    let whole = std::slice::from_ref(&below.slice);
    let parts: Vec<(Option<Oid>, bool)> = waiting_on(&open.slice, whole, (&[], &splits))
        .into_iter()
        .map(|part| {
            let merge = merge_of(entries, part);
            let on_base = merge
                .as_ref()
                .is_some_and(|merge| git.is_ancestor(merge, tip));
            (merge, on_base)
        })
        .collect();
    let holds_merge = !parts.is_empty()
        && parts.iter().all(|(merge, _)| {
            merge
                .as_ref()
                .is_some_and(|merge| git.is_ancestor(merge, head))
        });
    let pushed = format!(
        "refs/remotes/origin/{}",
        slice_branch(&open.goal, &open.slice)
    );
    MoveFacts {
        of: (&open.goal, &open.slice),
        below,
        base: &open.base_ref,
        merge: merge_below(&parts),
        sits: sits(
            git.is_ancestor(&below.commit, head),
            git.is_ancestor(&below.commit, tip),
            holds_merge,
        ),
        pushed: git.commit_of(OsStr::new(&pushed)).is_some(),
    }
}

fn rebase(open: &OpenSlice, (below, tip): (&Below, &Oid), stop: AtConflict) -> Result<(), Failure> {
    let OpenSlice {
        goal, slice, git, ..
    } = open;
    let path = slice_worktree(&git.main_top()?, goal, slice);
    let command = onto_base_command(goal, slice);
    let left = || {
        Failure::no(format!(
            "git rebase stopped at a conflict and is left in {}: settle it there with git add and \
             git rebase --continue (git rebase --abort takes it back), then {command} again",
            path.display()
        ))
    };
    // While it is stopped the worktree is on no branch, and git refuses to switch it back.
    if Git::at(&path).is_ok_and(|found| found.top() == path && rebase_left(&found)) {
        return Err(left());
    }
    let worktree = Git::at(&ensure_slice_worktree(
        git,
        &path,
        &slice_branch(goal, slice),
    )?)?;
    refuse_unclean_work(&worktree)?;
    match (rebase_onto(&worktree, (tip, &below.commit), stop)?, stop) {
        (Rebased::Moved, _) => Ok(()),
        (Rebased::Stopped, _) => Err(left()),
        (Rebased::TakenBack, AtConflict::TakeBack) => Err(Failure::no(format!(
            "git rebase stopped and was taken back: the branch is as before. To settle it: \
             {command} {LEAVE}"
        ))),
        (Rebased::TakenBack, AtConflict::Leave) => Err(Failure::no(
            "git rebase failed and left nothing to settle: the branch is as before",
        )),
    }
}

pub(crate) fn run(
    args: &[OsString],
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), Failure> {
    let stand = stand(args)?;
    stand.gate()?;
    let (leave, rest): (Vec<OsString>, Vec<OsString>) =
        args.iter().cloned().partition(|arg| arg == LEAVE);
    let stop = if leave.is_empty() {
        AtConflict::TakeBack
    } else {
        AtConflict::Leave
    };
    let (typed, flag) = slice_and_goal(&rest, USAGE)?;
    let open = open_slice(
        stand,
        (&typed, flag.as_ref()),
        "it has no branch to move",
        err,
    )?;
    let OpenSlice {
        found,
        goal,
        slice,
        git,
        base_ref,
        ..
    } = &open;
    let Some(below) = read_below(git, goal, slice)? else {
        writeln!(out, "{slice} stands on no other slice: nothing to move").ok();
        return Ok(());
    };
    let branch = format!("refs/heads/{}", slice_branch(goal, slice));
    let head = || {
        git.commit_of(OsStr::new(&branch)).ok_or_else(|| {
            Failure::usage(format!(
                "no branch {} here: nothing to move",
                slice_branch(goal, slice)
            ))
        })
    };
    let tip = git
        .commit_of(OsStr::new(&base_ref.full()))
        .ok_or_else(|| Failure::usage(format!("cannot resolve {base_ref} to a commit")))?;
    let entries = read_logbook(found.goals(), goal)?;
    let next =
        next_move(&facts(&open, (&below, &entries), (&head()?, &tip))).map_err(Failure::no)?;
    match next {
        Move::Rebase => rebase(&open, (&below, &tip), stop)?,
        Move::Forget => {}
    }
    // The receipt is found by the tree alone: where the move changed no file it would still count
    // from the commit of the slice below, as long as the record is there. The record goes last, so
    // that a run that stopped is finished by the next one.
    let tree = git.tree_of(OsStr::new(head()?.as_str()))?;
    drop_check_receipt(&Repo::of(&git.common_dir()?), &tree)?;
    forget_below(git, goal, slice)?;
    match next {
        Move::Rebase => writeln!(
            out,
            "moved {slice} from {} onto {base_ref}: run shipit check on it again",
            below.branch
        ),
        Move::Forget => writeln!(
            out,
            "{slice} is on {base_ref}: only its record of {} was removed; run shipit check on it \
             again",
            below.branch
        ),
    }
    .ok();
    Ok(())
}
