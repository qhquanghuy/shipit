use std::ffi::OsStr;
use std::io::Write;

use crate::edge::git::Git;
use crate::edge::setup_file::{has_setup, setup_bytes};
use crate::pure::base::{BaseRef, BranchName, choose_base_ref};
use crate::pure::baseline::{Flow, parse_baseline};
use crate::pure::failure::Failure;
use crate::pure::rules::invalid;
use crate::pure::setup::{setup_label, toml_table};
use crate::pure::setup_source::{PRIVATE_LABEL, SetupSource};

pub(crate) fn base_ref(git: &Git, base: &BranchName) -> Result<BaseRef, Failure> {
    let origin = git
        .commit_of(OsStr::new(&BaseRef::Origin(base.clone()).full()))
        .is_some();
    let local = git
        .commit_of(OsStr::new(&BaseRef::Local(base.clone()).full()))
        .is_some();
    choose_base_ref(base, origin, local).ok_or_else(|| {
        let hint = match base.as_str().strip_prefix("origin/") {
            Some(branch) => format!("; name the branch, not the remote: \"{branch}\""),
            None => String::new(),
        };
        Failure::usage(format!(
            "base branch \"{base}\" not found (looked for origin/{base} and {base}){hint}"
        ))
    })
}

const MAX_HOPS: usize = 5;

// None when the file is missing.
pub(crate) fn read_flow(git: &Git, rev: &OsStr, label: &str) -> Result<Option<Flow>, Failure> {
    if !has_setup(git, rev) {
        return Ok(None);
    }
    let (bytes, source) = setup_bytes(git, rev)
        .ok_or_else(|| Failure::usage(format!("no setup file at {label} (see docs/setup.md)")))?;
    let label = match source {
        SetupSource::Committed => label,
        SetupSource::Private => PRIVATE_LABEL,
    };
    let table =
        toml_table(&bytes).map_err(|_why| Failure::usage(format!("{label} is not valid TOML")))?;
    parse_baseline(&table)
        .map(Some)
        .map_err(|problems| Failure::usage(invalid(label, &problems)))
}

fn load_baseline(
    git: &Git,
    base_ref: &BaseRef,
    err: &mut dyn Write,
) -> Result<Option<Flow>, Failure> {
    let name = base_ref.to_string();
    let flow = read_flow(git, OsStr::new(&base_ref.full()), &setup_label(&name))?;
    if flow.is_none() {
        writeln!(err, "shipit: no setup file on {name}; nothing to compare").ok();
    }
    Ok(flow)
}

// The base branch's own setup says which branch is the base. A slice that names another branch
// (one that holds its own code) is followed to the base that branch's setup names, until a
// branch names itself: the slice's new value never judges the slice. --base is taken as given.
pub(crate) fn settle_base(
    git: &Git,
    start: BranchName,
    trusted: bool,
    err: &mut dyn Write,
) -> Result<(BranchName, BaseRef, Option<Flow>), Failure> {
    let mut base = start;
    for _hop in 0..MAX_HOPS {
        let base_ref = base_ref(git, &base)?;
        let tip = load_baseline(git, &base_ref, err)?;
        let named = match &tip {
            Some(flow) if !trusted && flow.base() != base.as_str() => flow.base().to_owned(),
            Some(_) | None => return Ok((base, base_ref, tip)),
        };
        base = BranchName::parse(&named).ok_or_else(|| {
            Failure::usage(format!(
                "{} names the base \"{named}\", which is not a branch name",
                setup_label(&base_ref.to_string())
            ))
        })?;
    }
    Err(Failure::usage(format!(
        "the base setups lead from branch to branch and no branch names itself as the base \
         (stopped at \"{base}\")"
    )))
}
