use std::ffi::{OsStr, OsString};
use std::io::Write;

use serde::Serialize;

use crate::edge::git::Git;
use crate::edge::personal::with_personal;
use crate::edge::setup_file::{
    Loaded, load_chosen, load_committed, read_record, setup_used, unreadable_record,
};
// Commands import it from here; it lives in the edge because the edge reads it too.
pub(crate) use crate::edge::setup_file::load_setup_table;
use crate::pure::failure::Failure;
use crate::pure::receipt::SetupUsed;
use crate::pure::setup::{HEAD, Setup};
use crate::pure::setup_record::listed;
use crate::pure::setup_source::{PRIVATE_LABEL, SetupSource};

pub(crate) const HIDDEN: bool = true;
pub(crate) const NEEDS_SETUP: bool = true;
pub(crate) const USAGE: &str = "usage: shipit setup [ref] | shipit setup --changes";
pub(crate) const SUMMARY: &str = "Reads the setup file at a ref (default HEAD) and prints it as compact JSON; with no ref your personal settings are applied, and the keys they changed are named on stderr (docs/setup.md, Personal settings). With --changes, lists the recorded changes of a private setup, oldest first.";
pub(crate) const EXITS: [&str; 4] = [
    "the setup, printed",
    "the setup is committed: --changes lists only a private setup's changes",
    "usage error, a missing or invalid setup file, an invalid personal settings file, or a record of changes that cannot be read",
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
    err: &mut dyn Write,
) -> Result<(), Failure> {
    let rev = match args {
        [] => OsString::from(HEAD),
        [rev] if rev.is_empty() => return Err(Failure::usage(format!("empty ref; {USAGE}"))),
        [flag] if flag == "--changes" => return changes(&Git::find()?, out),
        [rev] => rev.clone(),
        [_, _, ..] => return Err(Failure::usage(USAGE)),
    };
    let git = Git::find()?;
    let Loaded {
        setup,
        source,
        label,
        ..
    } = load_chosen(&git, &rev)?;
    // At a ref the setup is printed as it is there: the person's settings are for the work now.
    let (setup, lines) = if args.is_empty() {
        with_personal(&git, setup, &label)?
    } else {
        (setup, Vec::new())
    };
    for line in lines {
        writeln!(err, "shipit: {line}").ok();
    }
    let printed = Printed {
        setup: &setup,
        source,
    };
    let text = serde_json::to_string(&printed)
        .map_err(|why| Failure::usage(format!("cannot print the setup: {why}")))?;
    writeln!(out, "{text}").ok();
    Ok(())
}

// With no setup at all, plain `shipit setup`'s failure, so the committed refusal is never wrong.
fn changes(git: &Git, out: &mut dyn Write) -> Result<(), Failure> {
    let SetupUsed::Private { setup: now } = setup_used(git)? else {
        load_committed(git, OsStr::new(HEAD))?;
        return Err(Failure::no(
            "the setup is committed: its changes are in git log -- .config/shipit.toml",
        ));
    };
    let lines = listed(
        &read_record(git)?.map_err(|why| unreadable_record(&why))?,
        &now,
    );
    if lines.is_empty() {
        writeln!(out, "no change of {PRIVATE_LABEL} is recorded").ok();
    }
    for line in lines {
        writeln!(out, "{line}").ok();
    }
    Ok(())
}
