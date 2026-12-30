#![expect(
    clippy::disallowed_methods,
    reason = "the size walk, the folder of a reviewer's worktree and the folder status runs in are the file system and the environment"
)]

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use crate::edge::git::Git;
use crate::pure::failure::Failure;
use crate::pure::receipt::Oid;
use crate::pure::worktrees::{Listed, MakerPlace, maker_place, parse_list, place_text};

pub(crate) fn list(git: &Git) -> Result<Vec<Listed>, Failure> {
    git.output(&[
        OsStr::new("worktree"),
        OsStr::new("list"),
        OsStr::new("--porcelain"),
        OsStr::new("-z"),
    ])
    .map(|bytes| parse_list(&bytes))
    .map_err(|_why| Failure::no("cannot list the worktrees (git worktree list failed)"))
}

// Links are not followed and an unreadable entry counts for nothing: the size only tells how
// much a removal frees.
pub(crate) fn size(path: &Path) -> u64 {
    let mut total = 0_u64;
    let mut folders = vec![path.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let Ok(entries) = fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                folders.push(entry.path());
            } else if kind.is_file()
                && let Ok(meta) = entry.metadata()
            {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

// `Git::output` always runs git in the top, so the folder status runs in comes from here.
pub(crate) fn here() -> Option<PathBuf> {
    std::env::current_dir().ok()
}

// The branch and the folder are the ones Claude Code makes for an agent of its own.
pub(crate) fn add_agent_worktree(git: &Git, path: &Path, name: &str) -> Result<PathBuf, Failure> {
    let branch = format!("worktree-{name}");
    git.output(&[
        OsStr::new("worktree"),
        OsStr::new("add"),
        OsStr::new("-b"),
        OsStr::new(&branch),
        path.as_os_str(),
        OsStr::new("HEAD"),
    ])
    .map(|_bytes| path.to_path_buf())
    .map_err(|_why| {
        Failure::no(format!(
            "cannot make the worktree {} (git worktree add -b {branch} {} HEAD failed)",
            path.display(),
            path.display()
        ))
    })
}

// Only the start that made the folder may remove it when git then fails: the worktree of another
// start is never touched, and two reviewers never share one.
fn claim(path: &Path) -> Result<(), Failure> {
    let above = path.parent().map_or(Ok(()), fs::create_dir_all);
    above.and_then(|()| fs::create_dir(path)).map_err(|why| {
        Failure::no(format!(
            "cannot make the worktree {} (its folder cannot be made: {why})",
            path.display()
        ))
    })
}

// Git makes the worktree in the empty folder. It can make it and fail all the same, for example
// when a hook of the repository does (post-checkout), so what is there then goes.
pub(crate) fn add_review_worktree(git: &Git, path: &Path, commit: &Oid) -> Result<(), Failure> {
    claim(path)?;
    git.output(&[
        OsStr::new("worktree"),
        OsStr::new("add"),
        OsStr::new("--detach"),
        path.as_os_str(),
        OsStr::new(commit.as_str()),
    ])
    .map(|_bytes| ())
    .map_err(|_why| {
        drop_review_worktree(git, path);
        Failure::no(format!(
            "cannot make the worktree {} (git worktree add --detach {} {commit} failed)",
            path.display(),
            path.display()
        ))
    })
}

// Only for the worktree that the same start has just made: nothing of anyone is in it. One that
// git keeps is told by status once its slice has shipped. Where git made none, the empty folder is
// left to remove.
pub(crate) fn drop_review_worktree(git: &Git, path: &Path) {
    git.output(&[
        OsStr::new("worktree"),
        OsStr::new("remove"),
        OsStr::new("--force"),
        path.as_os_str(),
    ])
    .ok();
    fs::remove_dir(path).ok();
}

// The folder git makes is only ever the slice's own: a branch held elsewhere or a folder on
// another branch is told, never moved.
pub(crate) fn ensure_slice_worktree(
    git: &Git,
    path: &Path,
    branch: &str,
) -> Result<PathBuf, Failure> {
    let place = maker_place(&list(git)?, branch, path);
    match &place {
        MakerPlace::Ready => Ok(path.to_path_buf()),
        MakerPlace::Make => git
            .output(&[
                OsStr::new("worktree"),
                OsStr::new("add"),
                path.as_os_str(),
                OsStr::new(branch),
            ])
            .map(|_bytes| path.to_path_buf())
            .map_err(|_why| {
                Failure::no(format!(
                    "cannot make the worktree {} (git worktree add {} {branch} failed)",
                    path.display(),
                    path.display()
                ))
            }),
        MakerPlace::HeldElsewhere(_) | MakerPlace::SliceOnOther | MakerPlace::Gone => Err(
            Failure::no(place_text(&place, branch, path).unwrap_or_default()),
        ),
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use crate::edge::testing::scratch;

    use super::*;

    #[test]
    fn one_start_claims_the_folder_of_a_reviewers_worktree() {
        let dir = scratch("claim-review");
        let path = dir.join("review/demo/beta/r1");
        assert_eq!(claim(&path), Ok(()));
        let refused = claim(&path).map_err(|failure| failure.message);
        assert!(refused.is_err_and(|why| why.starts_with(&format!(
            "cannot make the worktree {} (its folder cannot be made: ",
            path.display()
        ))));
        assert!(path.is_dir());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_size_counts_every_file_below_the_folder_and_follows_no_link() {
        let outside = scratch("size-outside");
        let big = outside.join("big");
        fs::write(&big, [0_u8; 1000]).expect("a file");
        let dir = scratch("size-inside");
        fs::create_dir_all(dir.join("a/b")).expect("folders");
        fs::write(dir.join("a/ten"), [0_u8; 10]).expect("a file");
        fs::write(dir.join("a/b/twenty"), [0_u8; 20]).expect("a file");
        symlink(&big, dir.join("link")).expect("a link");
        symlink(&outside, dir.join("a/folder-link")).expect("a link");

        assert_eq!(size(&dir), 30);
    }
}
