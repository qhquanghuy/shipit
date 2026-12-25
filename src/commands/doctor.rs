use std::ffi::{OsStr, OsString};
use std::io::Write;

use crate::edge::git::Git;
use crate::edge::home::home;
use crate::edge::machine::{probe, signals};
use crate::edge::setup_file::{chosen, has_setup, load_chosen};
use crate::edge::write::writability;
use crate::pure::failure::Failure;
use crate::pure::machine::{
    Doctor, SetupHealth, TOOLS, Writability, first_problem, headless, report,
};
use crate::pure::setup::HEAD;
use crate::pure::setup_source::SetupSource;

pub(crate) const HIDDEN: bool = false;
pub(crate) const NEEDS_SETUP: bool = false;
pub(crate) const USAGE: &str = "usage: shipit doctor";
pub(crate) const SUMMARY: &str = "Shows the machine facts (system, headless or not, common agent tools with versions, whether agent config is writable), the setup file's health and one line about installs. To tell whether a file can be created it briefly creates and removes .shipit-write-probe-<pid> in the nearest folder that exists.";
pub(crate) const EXITS: [&str; 4] = ["facts printed", "", "usage error", ""];

// A missing or invalid setup is reported, never a reason to stop: the machine facts are what
// a person needs most when the project is not set up yet.
fn setup_health() -> SetupHealth {
    let Ok(git) = Git::find() else {
        return SetupHealth::NotARepository;
    };
    if !has_setup(&git, OsStr::new(HEAD)) {
        return SetupHealth::Missing;
    }
    match load_chosen(&git, OsStr::new(HEAD)) {
        Ok(loaded) => SetupHealth::Ok(loaded.source),
        Err(failure) => SetupHealth::Invalid(
            chosen(&git).unwrap_or(SetupSource::Committed),
            first_problem(&failure.message),
        ),
    }
}

pub(crate) fn run(
    args: &[OsString],
    out: &mut dyn Write,
    _err: &mut dyn Write,
) -> Result<(), Failure> {
    if !args.is_empty() {
        return Err(Failure::usage(USAGE));
    }
    let agent_config = home().map_or(Writability::CannotCreate, |home| {
        writability(&home.join(".claude").join("CLAUDE.md"))
    });
    let os = std::env::consts::OS;
    let doctor = Doctor {
        os: os.to_owned(),
        arch: std::env::consts::ARCH.to_owned(),
        headless: headless(os, &signals()),
        agent_config,
        tools: probe(&TOOLS),
        setup: setup_health(),
    };
    for line in report(&doctor) {
        writeln!(out, "{line}").ok();
    }
    Ok(())
}
