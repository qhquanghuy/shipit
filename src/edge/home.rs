#![expect(
    clippy::disallowed_methods,
    reason = "this is the only module that reads HOME"
)]

use std::path::PathBuf;

pub(crate) fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
}
