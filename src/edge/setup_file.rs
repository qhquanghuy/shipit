use std::ffi::OsStr;

use toml::Table;

use crate::edge::git::Git;
use crate::pure::failure::Failure;
use crate::pure::setup::{SETUP_PATH, Setup, read_setup, setup_label, toml_table};
use crate::pure::setup_source::{SetupFacts, SetupSource, pick};

#[derive(Debug)]
pub(crate) struct Loaded {
    pub(crate) setup: Setup,
    pub(crate) table: Table,
    pub(crate) source: SetupSource,
}

// The table is returned with the setup so that a caller needing both reads the file once.
pub(crate) fn load_setup_table(git: &Git, rev: &OsStr) -> Result<(Setup, Table), Failure> {
    let loaded = load_chosen(git, rev)?;
    Ok((loaded.setup, loaded.table))
}

pub(crate) fn load_chosen(git: &Git, rev: &OsStr) -> Result<Loaded, Failure> {
    let facts = SetupFacts {
        head: false,
        base: false,
        private: false,
        recheck: false,
    };
    match pick(facts) {
        SetupSource::Committed | SetupSource::Private => load_committed(git, rev),
    }
}

pub(crate) fn load_committed(git: &Git, rev: &OsStr) -> Result<Loaded, Failure> {
    let label = setup_label(&rev.to_string_lossy());
    let bytes = git
        .show_file(rev, SETUP_PATH)
        .ok_or_else(|| Failure::usage(format!("no setup file at {label} (see docs/setup.md)")))?;
    let table = toml_table(&bytes)
        .map_err(|why| Failure::usage(format!("{label} is not valid TOML: {why}")))?;
    let setup = read_setup(&label, &table).map_err(Failure::usage)?;
    Ok(Loaded {
        setup,
        table,
        source: SetupSource::Committed,
    })
}
