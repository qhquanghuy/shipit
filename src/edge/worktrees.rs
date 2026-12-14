use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use crate::edge::git::Git;
use crate::pure::failure::Failure;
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
