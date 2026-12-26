use std::ffi::{OsStr, OsString};
use std::io::Write;

use crate::edge::git::Git;
use crate::edge::places::Repo;
use crate::edge::private_map::map_hash;
use crate::edge::setup_file::setup_used;
use crate::edge::store::{check_receipt_path, read_json};
use crate::pure::failure::Failure;
use crate::pure::receipt::{Counted, judged_receipt, valid_line};
use crate::pure::setup::HEAD;
use crate::pure::work::{UNCOMMITTED, hidden_paths, hidden_refusal};

pub(crate) const HIDDEN: bool = false;
pub(crate) const NEEDS_SETUP: bool = false;
pub(crate) const USAGE: &str = "usage: shipit verify [commit]";
pub(crate) const SUMMARY: &str = "Says whether a valid check receipt exists for the current version, or for the given commit; it only reads files and asks git.";
pub(crate) const EXITS: [&str; 4] = [
    "valid receipt",
    "no valid receipt, or (no argument only) uncommitted changes or a tracked file hidden from git",
    "usage error (bad arguments, not a commit)",
    "",
];

// None means HEAD, and then the work must be clean too. Two or more arguments are counted before
// the emptiness of one.
fn parse_args(args: &[OsString]) -> Result<Option<&OsStr>, Failure> {
    match args {
        [] => Ok(None),
        [commit] if commit.is_empty() => Err(Failure::usage(format!("empty commit; {USAGE}"))),
        [commit] => Ok(Some(commit)),
        [_, _, ..] => Err(Failure::usage(format!("too many arguments; {USAGE}"))),
    }
}

fn refuse_unclean_work(git: &Git) -> Result<(), Failure> {
    let hidden = hidden_paths(&git.ls_files_v_z()?);
    if !hidden.is_empty() {
        return Err(Failure::no(hidden_refusal(&hidden)));
    }
    if !git.status_porcelain()?.is_empty() {
        return Err(Failure::no(UNCOMMITTED));
    }
    Ok(())
}

pub(crate) fn verify_at(git: &Git, commit: Option<&OsStr>) -> Result<String, Failure> {
    let target = commit.unwrap_or(OsStr::new(HEAD));
    if git.commit_of(target).is_none() {
        return Err(Failure::usage(format!(
            "'{}' is not a commit; give a branch, tag or commit",
            target.to_string_lossy()
        )));
    }
    if commit.is_none() {
        refuse_unclean_work(git)?;
    }

    let tree = git.tree_of(target)?;
    let path = check_receipt_path(&Repo::of(&git.common_dir()?), &tree);
    let docs = read_json(&path);
    let now = setup_used(git)?;
    match judged_receipt(docs.as_deref(), &tree, Some(&now), |goal, slice| {
        map_hash(git, goal, slice)
    }) {
        Counted::Missing => Err(Failure::no("no receipt for this content: run shipit check")),
        Counted::Stale(stale) => Err(Failure::no(format!("{}: run shipit check", stale.reason()))),
        Counted::Valid(valid) => Ok(valid_line(&git.short(&tree)?, &valid)),
    }
}

pub(crate) fn run(
    args: &[OsString],
    out: &mut dyn Write,
    _err: &mut dyn Write,
) -> Result<(), Failure> {
    let explicit = parse_args(args)?;
    let git = Git::find()?;
    writeln!(out, "{}", verify_at(&git, explicit)?).ok();
    Ok(())
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::pure::testing::os;

    #[test]
    fn no_argument_means_head() {
        assert_eq!(parse_args(&[]), Ok(None));
    }

    #[test]
    fn an_empty_commit_is_refused() {
        assert_eq!(
            parse_args(&os(&[""])),
            Err(Failure::usage(
                "empty commit; usage: shipit verify [commit]"
            ))
        );
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn two_or_more_arguments_are_too_many(
            words in proptest::collection::vec(".{0,10}", 2..6),
        ) {
            let args: Vec<OsString> = words.iter().map(OsString::from).collect();
            prop_assert_eq!(
                parse_args(&args),
                Err(Failure::usage("too many arguments; usage: shipit verify [commit]"))
            );
        }

        #[test]
        fn one_non_empty_argument_is_always_the_commit(word in ".{1,20}") {
            let args = [OsString::from(&word)];
            prop_assert_eq!(parse_args(&args), Ok(Some(OsStr::new(&word))));
        }
    }
}
