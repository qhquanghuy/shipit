use std::ffi::{OsStr, OsString};
use std::io::Write;

use crate::edge::git::Git;
use crate::edge::goal_place::stand;
use crate::edge::places::Repo;
use crate::edge::records::read_logbook;
use crate::edge::slice_git::refuse_unclean_work;
use crate::edge::slice_open::{OpenSlice, open_slice};
use crate::edge::stands_on::{Rebased, forget_below, read_below, rebase_onto};
use crate::edge::store::drop_check_receipt;
use crate::edge::worktrees::ensure_slice_worktree;
use crate::pure::branch::slice_branch;
use crate::pure::failure::Failure;
use crate::pure::flags::slice_and_goal;
use crate::pure::logbook::{Entry, Logged};
use crate::pure::receipt::Oid;
use crate::pure::roadmap::SliceName;
use crate::pure::stands_on::{Below, BelowMerge, Move, MoveFacts, next_move, sits};
use crate::pure::worktrees::slice_worktree;

pub(crate) const HIDDEN: bool = false;
pub(crate) const NEEDS_SETUP: bool = true;
pub(crate) const USAGE: &str = "usage: shipit onto-base <slice> [--goal <name>]";
pub(crate) const SUMMARY: &str = "Puts a slice that stands on another one onto the base, once that one is merged and logged shipped: rebases only the slice's own commits onto the base's tip, in the slice's worktree, then removes the check receipt of the version it ends on and the record of what it stood on, so shipit check must run again. A branch that already is on the base only loses the record and the receipt. It never moves the branch below or a pushed branch, and a rebase that stops is taken back. It fetches nothing: shipit wait did when it logged the merge.";
pub(crate) const EXITS: [&str; 4] = [
    "moved, or only its record removed, or it stands on no other slice",
    "refused, the branch and its record are as before: the slice below has not shipped, its merge is not on the base here, the branch holds neither the slice below nor its merge, the branch was pushed or is checked out elsewhere, the slice's worktree is on another branch or cannot be made, or the rebase stopped",
    "usage, setup, goal, roadmap or logbook error, a record that does not read, no such branch here, or a rebase that could not be taken back",
    "uncommitted changes in the slice's worktree, or a tracked file hidden from git",
];

fn merge_of(entries: &[Logged], below: &SliceName) -> Option<Oid> {
    entries
        .iter()
        .filter(|logged| logged.slice == *below)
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

fn facts<'a>(
    open: &'a OpenSlice,
    (below, entries): (&'a Below, &[Logged]),
    (head, tip): (&Oid, &Oid),
) -> MoveFacts<'a> {
    let git = &open.git;
    let merge = merge_of(entries, &below.slice);
    let holds_merge = merge
        .as_ref()
        .is_some_and(|merge| git.is_ancestor(merge, head));
    let pushed = format!(
        "refs/remotes/origin/{}",
        slice_branch(&open.goal, &open.slice)
    );
    MoveFacts {
        of: (&open.goal, &open.slice),
        below,
        base: &open.base_ref,
        merge: match merge {
            None => BelowMerge::NotShipped,
            Some(merge) if git.is_ancestor(&merge, tip) => BelowMerge::OnBase,
            Some(merge) => BelowMerge::NotOnBase(merge),
        },
        sits: sits(
            git.is_ancestor(&below.commit, head),
            git.is_ancestor(&below.commit, tip),
            holds_merge,
        ),
        pushed: git.commit_of(OsStr::new(&pushed)).is_some(),
    }
}

fn rebase(open: &OpenSlice, below: &Below, tip: &Oid) -> Result<(), Failure> {
    let OpenSlice {
        goal,
        slice,
        git,
        base_ref,
        ..
    } = open;
    let path = slice_worktree(&git.main_top()?, goal, slice);
    let worktree = Git::at(&ensure_slice_worktree(
        git,
        &path,
        &slice_branch(goal, slice),
    )?)?;
    refuse_unclean_work(&worktree)?;
    match rebase_onto(&worktree, (tip, &below.commit))? {
        Rebased::Moved => Ok(()),
        Rebased::TakenBack => Err(Failure::no(format!(
            "git rebase stopped and was taken back: the branch is as before. By hand: git -C {} \
             rebase --onto {base_ref} {}, then shipit onto-base {slice} --goal {goal} again",
            path.display(),
            below.commit
        ))),
    }
}

pub(crate) fn run(
    args: &[OsString],
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), Failure> {
    let stand = stand(args)?;
    stand.gate()?;
    let (typed, flag) = slice_and_goal(args, USAGE)?;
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
        Move::Rebase => rebase(&open, &below, &tip)?,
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
