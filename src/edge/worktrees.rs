use std::path::{Path, PathBuf};

use crate::edge::git::Git;
use crate::pure::failure::Failure;

pub(crate) fn ensure_slice_worktree(
    _git: &Git,
    path: &Path,
    _branch: &str,
) -> Result<PathBuf, Failure> {
    Ok(path.to_path_buf())
}
