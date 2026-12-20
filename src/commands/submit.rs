use std::ffi::{OsStr, OsString};
use std::io::Write;

use crate::commands::receipt;
use crate::commands::setup::load_setup_table;
use crate::commands::store;
use crate::commands::validate::{Goal, valid_line, valid_text};
use crate::edge::git::Git;
use crate::pure::failure::Failure;
use crate::pure::kinds::kind as form_kind;
use crate::pure::setup::HEAD;
use crate::pure::submit::plan;

pub(crate) const HIDDEN: bool = false;
pub(crate) const NEEDS_SETUP: bool = true;
pub(crate) const USAGE: &str = "usage: shipit submit <kind> <draft> --goal <name> [--slice <name>] [--round <n>] [--author <w>] [--by <w>] [--author-agent <id>] [--commit <c>]";
pub(crate) const SUMMARY: &str = "Runs shipit validate, shipit store put and shipit receipt on one draft, in that order, and stops at the first that refuses with its own message. A goal, roadmap, build plan or review is checked and put; a plan review, informed review or second opinion is also given its receipt (--slice names the slice, the rest are the flags of those commands); a test drive is checked and given its receipt. What a step wrote stays when a later one refuses.";
pub(crate) const EXITS: [&str; 4] = [
    "every step done",
    "a step refused: the draft is not valid, or the refusal of store put or receipt",
    "usage, setup or file error, or an error of a step",
    "",
];

fn text(arg: &OsString) -> Result<String, Failure> {
    arg.to_str()
        .map(str::to_owned)
        .ok_or_else(|| Failure::usage(format!("an argument is not text; {USAGE}")))
}

pub(crate) fn run(
    args: &[OsString],
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), Failure> {
    let git = Git::find()?;
    load_setup_table(&git, OsStr::new(HEAD))?;
    let [kind, draft, flags @ ..] = args else {
        return Err(Failure::usage(USAGE));
    };
    let kind = text(kind)?;
    let flags = flags.iter().map(text).collect::<Result<Vec<_>, _>>()?;
    let plan = plan(&kind, &flags).map_err(|why| Failure::usage(format!("{why}; {USAGE}")))?;
    // A goal is held to its own check by the put, not by a form.
    if form_kind(&kind).is_some() {
        let goal = match &plan.goal {
            Some(name) if kind == "roadmap" => Goal::Stored(OsStr::new(name)),
            Some(_) | None => Goal::Nothing,
        };
        let (_text, verdict) = valid_text(&git, &kind, draft, &goal)?;
        valid_line(out, &kind, &verdict);
    }
    if let Some(flags) = plan.put {
        let put: Vec<OsString> = ["put", kind.as_str()]
            .into_iter()
            .map(OsString::from)
            .chain([draft.clone()])
            .chain(flags.into_iter().map(OsString::from))
            .collect();
        store::run(&put, out, err)?;
    }
    if let Some(given) = plan.receipt {
        let receipt: Vec<OsString> = [kind.as_str(), given.slice.as_str(), "--from"]
            .into_iter()
            .map(OsString::from)
            .chain([draft.clone()])
            .chain(given.flags.into_iter().map(OsString::from))
            .collect();
        receipt::run(&receipt, out, err)?;
    }
    Ok(())
}
