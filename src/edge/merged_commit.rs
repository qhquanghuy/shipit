use std::collections::BTreeMap;
use std::ffi::OsStr;

use crate::edge::git::Git;
use crate::edge::slice_git::{merge_base, on_first_parent_line, patch_args, patch_id};
use crate::pure::base::BaseRef;
use crate::pure::failure::Failure;
use crate::pure::merged::{Candidate, merged_by};
use crate::pure::receipt::Oid;

// Patch ids are read for the newest commits of the base's line only: a squash older than that
// would have been seen long before.
const WINDOW: &str = "300";

fn listed(git: &Git, args: &[&str]) -> Result<Vec<Oid>, Failure> {
    let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
    let bytes = git
        .output(&args)
        .map_err(|_why| Failure::usage("cannot read the history of the base"))?;
    Ok(String::from_utf8_lossy(&bytes)
        .lines()
        .filter_map(Oid::parse)
        .collect())
}

// The id of each commit's change, in one pass over `git log -p`.
fn patch_ids(git: &Git, range: &str) -> Result<BTreeMap<String, Oid>, Failure> {
    let cannot = || Failure::usage("cannot read the changes of the base");
    let log = git
        .output(&patch_args(
            "log",
            ["--first-parent", "-p", "-n", WINDOW, range],
        ))
        .map_err(|_why| cannot())?;
    let ids = git
        .output_fed(
            &[OsStr::new("patch-id"), OsStr::new("--stable")],
            Some(&log),
        )
        .map_err(|_why| cannot())?;
    Ok(String::from_utf8_lossy(&ids)
        .lines()
        .filter_map(|line| {
            let (patch, commit) = line.split_once(' ')?;
            Some((commit.trim().to_owned(), Oid::parse(patch)?))
        })
        .collect())
}

// The base's commit that merged the slice whose head is `head`: a merge commit or a
// fast-forward holds it in its history, and a squash is the commit whose change is the slice's
// whole change. Git alone, no network.
pub(crate) fn merged_commit(git: &Git, base: &BaseRef, head: &Oid) -> Result<Option<Oid>, Failure> {
    let Some(tip) = git.commit_of(OsStr::new(&base.full())) else {
        return Ok(None);
    };
    let Some(fork) = merge_base(git, &tip, head) else {
        return Ok(None);
    };
    let whole = patch_id(git, &fork, head)?;
    let range = format!("{fork}..{tip}");
    let line = listed(git, &["rev-list", "--first-parent", "--reverse", &range])?;
    let after_head = format!("{head}..{tip}");
    let holding = if git.is_ancestor(head, &tip) {
        listed(git, &["rev-list", "--ancestry-path", &after_head])?
    } else {
        Vec::new()
    };
    let patches = patch_ids(git, &range)?;
    // The range leaves the fork out, which is the slice's own head when it was fast-forwarded.
    let at_fork = (*head == fork && on_first_parent_line(git, head, &tip)).then(|| Candidate {
        commit: head.clone(),
        holds_slice: true,
        patch: None,
    });
    let candidates: Vec<Candidate> = at_fork
        .into_iter()
        .chain(line.into_iter().map(|commit| Candidate {
            holds_slice: holding.contains(&commit),
            patch: patches.get(commit.as_str()).cloned(),
            commit,
        }))
        .collect();
    Ok(merged_by(whole.as_ref(), &candidates))
}
