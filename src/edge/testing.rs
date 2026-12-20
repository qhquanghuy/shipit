#![cfg(test)]
#![expect(
    clippy::disallowed_methods,
    reason = "the unit tests of the edge make their own folders"
)]

use std::fs;
use std::path::PathBuf;

// A new empty folder for one test, named by the test.
pub(crate) fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("shipit-test-{}-{name}", std::process::id()));
    fs::remove_dir_all(&dir).ok();
    fs::create_dir_all(&dir).expect("a temp folder");
    dir
}

#[test]
fn a_scratch_folder_is_a_new_empty_folder_under_the_system_temp_dir() {
    let dir = scratch("where");
    assert!(dir.starts_with(std::env::temp_dir()));
    assert_eq!(fs::read_dir(&dir).expect("a folder").count(), 0);
    fs::remove_dir_all(&dir).ok();
}
