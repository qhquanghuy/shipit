use std::ffi::OsString;
use std::io::Write;

use serde::Serialize;

use crate::edge::git::Git;
use crate::edge::setup_file::load_chosen;
// Commands import it from here; it lives in the edge because the edge reads it too.
pub(crate) use crate::edge::setup_file::load_setup_table;
use crate::pure::failure::Failure;
use crate::pure::setup::{HEAD, Setup};
use crate::pure::setup_source::SetupSource;

pub(crate) const HIDDEN: bool = true;
pub(crate) const NEEDS_SETUP: bool = true;
pub(crate) const USAGE: &str = "usage: shipit setup [ref]";
pub(crate) const SUMMARY: &str =
    "Reads the setup file at a ref (default HEAD) and prints it as compact JSON.";
pub(crate) const EXITS: [&str; 4] = [
    "the setup, printed",
    "",
    "usage error, or a missing or invalid setup file",
    "",
];

// The setup's own JSON with its source as the last key.
#[derive(Debug, Serialize)]
struct Printed<'a> {
    #[serde(flatten)]
    setup: &'a Setup,
    source: SetupSource,
}

pub(crate) fn run(
    args: &[OsString],
    out: &mut dyn Write,
    _err: &mut dyn Write,
) -> Result<(), Failure> {
    let rev = match args {
        [] => OsString::from(HEAD),
        [rev] if rev.is_empty() => return Err(Failure::usage(format!("empty ref; {USAGE}"))),
        [rev] => rev.clone(),
        [_, _, ..] => return Err(Failure::usage(USAGE)),
    };
    let git = Git::find()?;
    let loaded = load_chosen(&git, &rev)?;
    let printed = Printed {
        setup: &loaded.setup,
        source: loaded.source,
    };
    let text = serde_json::to_string(&printed)
        .map_err(|why| Failure::usage(format!("cannot print the setup: {why}")))?;
    writeln!(out, "{text}").ok();
    Ok(())
}
