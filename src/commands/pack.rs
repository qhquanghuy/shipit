use std::ffi::{OsStr, OsString};
use std::io::Write;

use crate::commands::setup::load_setup_table;
use crate::edge::git::Git;
use crate::pure::failure::Failure;
use crate::pure::packs::pack_text;
use crate::pure::setup::HEAD;

pub(crate) const HIDDEN: bool = false;
pub(crate) const NEEDS_SETUP: bool = true;
pub(crate) const USAGE: &str = "usage: shipit pack";
pub(crate) const SUMMARY: &str = "Prints the setup's domain pack, then each add-on of packs.addons, in that order: the rules the maker, the planner and the informed reviewer read at their start.";
pub(crate) const EXITS: [&str; 4] = [
    "printed",
    "",
    "usage error, a missing or invalid setup file, or a domain pack this binary does not hold",
    "",
];

pub(crate) fn run(
    args: &[OsString],
    out: &mut dyn Write,
    _err: &mut dyn Write,
) -> Result<(), Failure> {
    if !args.is_empty() {
        return Err(Failure::usage(USAGE));
    }
    let git = Git::find()?;
    let (setup, _table) = load_setup_table(&git, OsStr::new(HEAD))?;
    let text = pack_text(setup.packs.domain.as_str(), &setup.packs.addons)?;
    write!(out, "{text}").ok();
    Ok(())
}
