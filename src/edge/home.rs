#![expect(
    clippy::disallowed_methods,
    reason = "this is the only module that reads HOME and XDG_DATA_HOME"
)]

use std::path::{Path, PathBuf};

use crate::edge::places::Goals;
use crate::pure::user_folder::user_folder_path;

pub(crate) fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
}

pub(crate) fn user_folder() -> Option<Goals> {
    // A Rust test never reaches the developer's real user folder.
    if cfg!(test) {
        return None;
    }
    user_folder_path(
        std::env::var_os("XDG_DATA_HOME").as_deref(),
        home().as_deref().map(Path::as_os_str),
    )
    .map(Goals::user)
}
