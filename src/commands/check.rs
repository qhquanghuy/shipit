use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::io::Write;

use toml::Table;

use crate::commands::coverage::committed_maps;
use crate::edge::base::{read_flow, settle_base};
use crate::edge::check_env::branch_name;
use crate::edge::clock::now_utc;
use crate::edge::git::Git;
use crate::edge::places::Repo;
use crate::edge::private_map::{map_hash, read_map};
use crate::edge::red_green::{run_at, slice_commits, word_count};
use crate::edge::red_memo::{recall, remember};
use crate::edge::run::run_check;
use crate::edge::setup_file::{load_committed, load_used};
use crate::edge::stands_on::{Stacked, below_here};
use crate::edge::store::{check_receipt_path, write_json_atomic};
use crate::pure::base::{BaseRef, BranchName, SelfBase, base_verdict, origin_notice};
use crate::pure::baseline::{
    Diffs, Flow, Judgement, Touched, adoption_only, judge_diff, parse_baseline, setup_changes,
};
use crate::pure::branch::parse_slice_branch;
use crate::pure::failure::Failure;
use crate::pure::goal::{GoalName, QualifiedDoneWhen};
use crate::pure::receipt::{BaseFrom, BaseUsed, CheckReceipt, MapUsed, Oid, SetupUsed};
use crate::pure::red_green::{
    CommitKind, Named, RedRun, RedRuns, origin, runs, searched, test_command, verdict,
};
use crate::pure::red_memo::{Passed, keys, split};
use crate::pure::roadmap::SliceName;
use crate::pure::rules::invalid;
use crate::pure::setup::{CheckCommand, HEAD, Setup};
use crate::pure::size::size_verdict;
use crate::pure::tests_ran::{MapPlace, is_coverage_line, map_path};
use crate::pure::text::{comma_list, plain};
use crate::pure::work::{
    UNCOMMITTED, WorkChange, WorkFacts, change_verdict, dirty_paths, first_five, hidden_paths,
    hidden_refusal, shipit_files,
};

pub(crate) const HIDDEN: bool = false;
pub(crate) const NEEDS_SETUP: bool = true;
pub(crate) const USAGE: &str = "usage: shipit check [--base <name>]";
pub(crate) const SUMMARY: &str = "Refuses a dirty tree, measures the size against the cap (of a slice that stands on another one, only its own changes), runs the setup's check commands in order, then on a slice branch runs each test that the slice's done-when map names at the commit that added it, in a copy of that commit, and refuses one that passes there or does not fail, and on a full pass writes a check receipt for this exact version of the work.";
pub(crate) const EXITS: [&str; 4] = [
    "receipt written (marked setup_change when the slice only changes the setup file or the files it lists)",
    "a check failed, a check changed the work, the change is over the cap, or the slice changes the checks together with other files, or a test the slice's map names passed, or did not fail, at the commit that added it, or with a private setup the change commits a ShipIt file or the private coverage map changed while the check ran",
    "usage or setup error (bad arguments, a base that is not a branch name, missing or invalid setup file, a record of the slice it stands on that does not read or is out of date, base branch not found, no shared history with it, a base that is the branch itself, sparse checkout, git failed, the receipt could not be written)",
    "uncommitted changes, or a tracked file hidden from git",
];

// The value after --base is taken whatever it starts with, then it must be a branch name.
pub(crate) fn base_argument(value: Option<&OsString>, usage: &str) -> Result<BranchName, Failure> {
    let value = value
        .filter(|value| !value.is_empty())
        .ok_or_else(|| Failure::usage(format!("--base needs a branch name; {usage}")))?;
    value.to_str().and_then(BranchName::parse).ok_or_else(|| {
        Failure::usage(format!(
            "--base '{}' is not a branch name (see git check-ref-format --branch); {usage}",
            value.to_string_lossy()
        ))
    })
}

fn parse_args(args: &[OsString]) -> Result<Option<BranchName>, Failure> {
    let mut base: Option<BranchName> = None;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        if arg == "--base" {
            if base.replace(base_argument(rest.next(), USAGE)?).is_some() {
                return Err(Failure::usage(format!("--base given twice; {USAGE}")));
            }
        } else {
            return Err(Failure::usage(format!(
                "unknown argument '{}'; {USAGE}",
                arg.to_string_lossy()
            )));
        }
    }
    Ok(base)
}

fn head_commit(git: &Git) -> Result<Oid, Failure> {
    git.commit_of(OsStr::new(HEAD))
        .ok_or_else(|| Failure::usage("cannot resolve HEAD to a commit"))
}

fn notice_if_origin_differs(git: &Git, base_ref: &BaseRef, origin: &Oid, err: &mut dyn Write) {
    let BaseRef::Origin(name) = base_ref else {
        return;
    };
    let local = git.commit_of(OsStr::new(&BaseRef::Local(name.clone()).full()));
    let has_extra = local.is_some_and(|local| !git.is_ancestor(&local, origin));
    if let Some(text) = origin_notice(base_ref, has_extra) {
        writeln!(err, "shipit: {text}").ok();
    }
}

fn refuse_self_base(
    git: &Git,
    base: &BranchName,
    trusted: bool,
    ref_commit: &Oid,
) -> Result<(), Failure> {
    let current = git.current_branch();
    let head = head_commit(git)?;
    base_verdict(trusted, base, current.as_deref(), ref_commit, &head).map_err(
        |reason: SelfBase| {
            Failure::usage(format!(
                "base \"{base}\" {reason}, and the setup is the branch's own word; pass --base \
                 <name> naming the real base branch (CI passes the pull request's base)"
            ))
        },
    )
}

fn changed_setup(fields: &[String], base: &BranchName) -> Failure {
    Failure::no(format!(
        "this slice changes the checks ({}); the owner merges setup changes on {base} first \
         (or merge/rebase {base} if it moved on)",
        comma_list(fields.iter().map(|field| plain(field)))
    ))
}

// A branch that could change the checks along with its code could vouch for itself, so the
// owner merges those first. A slice that edits the setup file and the files the base lists
// alone only asks the owner: it is marked in the receipt and approved by merging.
fn approve_setup_change(
    touched: Touched,
    base: &BranchName,
    err: &mut dyn Write,
) -> Result<Vec<String>, Failure> {
    if !touched.alone {
        return Err(changed_setup(&touched.fields, base));
    }
    writeln!(
        err,
        "shipit: this slice changes the checks ({}); setup change: the owner approves it by \
         merging",
        comma_list(touched.fields.iter().map(|field| plain(field)))
    )
    .ok();
    Ok(touched.fields)
}

// The slice's own done-when map belongs to its plan, not to the checks: `shipit start` commits it
// on every slice, a setup-only one too.
fn without_own_map(names: Vec<Vec<u8>>, own: Option<&str>) -> Vec<Vec<u8>> {
    names
        .into_iter()
        .filter(|name| own.is_none_or(|own| name.as_slice() != own.as_bytes()))
        .collect()
}

fn judge_setup(
    git: &Git,
    (slice, own_map): (&Flow, Option<&str>),
    (tip, base): (Option<&Flow>, &BranchName),
    (base_ref, merge_base, base_commit): (&BaseRef, &Oid, &Oid),
    err: &mut dyn Write,
) -> Result<Option<Vec<String>>, Failure> {
    let Some(tip) = tip else {
        // A base with no setup file is the adoption: it vouches for nothing, so only the setup
        // file, the CI job and .claude/settings.json may come with it, or a slice could name an
        // old branch to skip every check.
        if adoption_only(&without_own_map(git.changed_names(merge_base)?, own_map)) {
            return Ok(None);
        }
        return Err(changed_setup(
            &setup_changes(&Table::new(), slice.table()),
            base,
        ));
    };
    // A broken setup at the merge base reads as none: every difference from the tip is then
    // refused, which is the safe side.
    let forked = read_flow(git, OsStr::new(merge_base.as_str()), &base_ref.to_string())
        .ok()
        .flatten();
    let diffs = || {
        Ok(Diffs {
            since_fork: without_own_map(git.changed_names(merge_base)?, own_map),
            since_tip: without_own_map(git.changed_names(base_commit)?, own_map),
        })
    };
    match judge_diff(tip, forked.as_ref(), slice, diffs)? {
        Judgement::Clear => Ok(None),
        Judgement::Moved(fields) => Err(changed_setup(&fields, base)),
        Judgement::Touched(touched) => approve_setup_change(touched, base, err).map(Some),
    }
}

fn refuse_changed_work(git: &Git, command: &str, commit: &Oid, tree: &Oid) -> Result<(), Failure> {
    let commit_after = head_commit(git)?;
    let tree_after = git.tree_of(OsStr::new(HEAD))?;
    let status = git.status_porcelain()?;
    let hidden = hidden_paths(&git.ls_files_v_z()?);
    let verdict = change_verdict(&WorkFacts {
        dirty: !status.is_empty(),
        hidden: !hidden.is_empty(),
        tree_before: tree,
        tree_after: &tree_after,
        commit_before: commit,
        commit_after: &commit_after,
    });
    match verdict {
        WorkChange::None => Ok(()),
        WorkChange::Dirty => Err(Failure::no(format!(
            "a check changed the work: {} (check: {command})",
            dirty_paths(&status)
        ))),
        WorkChange::Hidden => Err(Failure::no(format!(
            "a check changed the work: it marked tracked files skip-worktree or assume-unchanged \
             (check: {command})"
        ))),
        WorkChange::Committed => {
            let paths = git.changed_paths(tree, &tree_after)?;
            let listed = first_five(paths.lines());
            let shown = if listed.is_empty() {
                "the commit content"
            } else {
                &listed
            };
            Err(Failure::no(format!(
                "a check changed the work: {shown} (it committed; check: {command})"
            )))
        }
        WorkChange::MovedHead => Err(Failure::no(format!(
            "a check changed the work: it moved HEAD to a new commit (check: {command})"
        ))),
    }
}

const NO_COVERAGE: &str = "notice: no check runs under shipit coverage, so no test of a done-when map is confirmed to have run; wrap the test run as \"shipit coverage -- <test command>\"";

// An empty list gets the notice too: nothing there confirms a test ran.
fn coverage_notice<'a>(check: impl IntoIterator<Item = &'a str>) -> Option<&'static str> {
    let mut lines = check.into_iter();
    if lines.any(is_coverage_line) {
        None
    } else {
        Some(NO_COVERAGE)
    }
}

fn prefix_of(setup: &Setup) -> Vec<String> {
    setup
        .gate
        .environment
        .prefix
        .iter()
        .map(|word| word.as_str().to_owned())
        .collect()
}

// After every command the work must be as it was.
fn run_commands(
    git: &Git,
    (setup, red): (&Setup, RedRuns),
    (commit, tree, merge_base, base_tip): (&Oid, &Oid, &Oid, &Oid),
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), Failure> {
    let prefix = prefix_of(setup);
    // Set both ways, so a value set by hand or inherited never decides it.
    let recheck = match red {
        RedRuns::Run => "0",
        RedRuns::Skip => "1",
    };
    for command in setup.gate.check.iter().map(CheckCommand::as_str) {
        writeln!(out, "check: {command}").ok();
        out.flush().ok();
        let vars = [
            ("SHIPIT_MERGE_BASE", OsStr::new(merge_base.as_str())),
            ("SHIPIT_CHECK", OsStr::new(command)),
            ("SHIPIT_BASE_TIP", OsStr::new(base_tip.as_str())),
            ("SHIPIT_RECHECK", OsStr::new(recheck)),
        ];
        let code = run_check(git.top(), &prefix, command, &vars).unwrap_or_else(|not_started| {
            writeln!(err, "shipit: {}", not_started.message).ok();
            not_started.code
        });
        if code != 0 {
            return Err(Failure::no(format!(
                "check failed (exit {code}): {command}; fix it and run shipit check again"
            )));
        }
        refuse_changed_work(git, command, commit, tree)?;
    }
    Ok(())
}

const SKIPPED: &str = "red-green: not run by shipit recheck, so no check receipt is written; shipit check runs it before it writes one";

// Each test of the slice's own map, run at the commit that added it; nothing on a branch that is
// no slice branch, with no own map, or with no coverage line.
fn red_green(
    git: &Git,
    (setup, private): (&Setup, bool),
    merge_base: &Oid,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), Failure> {
    let Some((goal, slice)) = branch_name(git).and_then(|branch| parse_slice_branch(&branch))
    else {
        return Ok(());
    };
    let commands: Vec<&str> = setup
        .gate
        .check
        .iter()
        .filter_map(|command| test_command(command.as_str()))
        .collect();
    if commands.is_empty() {
        return Ok(());
    }
    let found = if private {
        read_map(git, &goal, &slice)?.map(|map| (MapPlace::Private(goal, slice), map))
    } else {
        let place = MapPlace::Slice(goal, slice);
        committed_maps(git)?
            .into_iter()
            .find(|(at, _)| *at == place)
    };
    let Some((place, map)) = found else {
        return Ok(());
    };
    let (fork, commits) = slice_commits(git, merge_base)?;
    let mut named = Vec::new();
    for (id, item) in &map.items {
        for test in &item.tests {
            let word = searched(test);
            let counts: Vec<(Oid, u64, CommitKind)> = commits
                .iter()
                .map(|(commit, kind)| (commit.clone(), word_count(git, commit, word), *kind))
                .collect();
            named.push(Named {
                item: QualifiedDoneWhen::of(place.goal(), *id),
                text: item.text.clone(),
                test: test.clone(),
                origin: origin(word_count(git, &fork, word), &counts),
            });
        }
    }
    let prefix = prefix_of(setup);
    let repo = Repo::of(&git.common_dir()?);
    let command = (prefix.as_slice(), commands.as_slice());
    let groups = runs(&named);
    let memo: BTreeSet<Passed> = groups
        .iter()
        .flat_map(|(commit, _)| recall(&repo, commit))
        .collect();
    let (to_run, reused) = split(groups, command, &memo);
    let mut reused_count = 0;
    for (commit, tests) in &reused {
        reused_count += tests.len();
        writeln!(
            out,
            "red-green: reused the run at {}, the commit that added: {}; it passed before with the same test command",
            git.short(commit)?,
            comma_list(tests.iter().map(|test| plain(&test.test)))
        )
        .ok();
    }
    let fresh: Vec<Named> = named
        .iter()
        .filter(|test| !reused.iter().any(|(_, tests)| tests.contains(test)))
        .cloned()
        .collect();
    let mut red_runs = Vec::new();
    for (commit, tests) in &to_run {
        let short = git.short(commit)?;
        writeln!(
            out,
            "red-green: running the tests at {short}, the commit that added: {}",
            comma_list(tests.iter().map(|test| plain(&test.test)))
        )
        .ok();
        out.flush().ok();
        let output = run_at(git, commit, (&prefix, &commands), out, err)?;
        red_runs.push(RedRun {
            commit: commit.clone(),
            short,
            output,
        });
    }
    let tally = verdict(&fresh, &red_runs)
        .map_err(|problems| Failure::no(problems.join("\n")))?
        .with_reused(reused_count);
    // Only after a whole pass: a run that failed, or sat beside one that did, is made again.
    for (commit, tests) in &to_run {
        remember(
            &repo,
            commit,
            keys(&[(commit.clone(), tests.clone())], command),
        )
        .ok();
    }
    for line in tally.lines(&place.label()) {
        writeln!(out, "{line}").ok();
    }
    Ok(())
}

// With a private setup no ShipIt file goes into a commit. The slice whose private map the check
// reads: none with a committed setup or off a slice branch.
fn private_slice(
    git: &Git,
    used: &SetupUsed,
    merge_base: &Oid,
) -> Result<Option<(GoalName, SliceName)>, Failure> {
    match used {
        SetupUsed::Committed => Ok(None),
        SetupUsed::Private { .. } => {
            let files = shipit_files(&git.commit_names(merge_base)?);
            if !files.is_empty() {
                return Err(Failure::no(format!(
                    "with a private setup no ShipIt file goes into a commit, and this change has {}: take them out of the branch",
                    first_five(&files)
                )));
            }
            Ok(branch_name(git).and_then(|branch| parse_slice_branch(&branch)))
        }
    }
}

fn map_now(git: &Git, private: Option<&(GoalName, SliceName)>) -> Option<Oid> {
    let (goal, slice) = private?;
    map_hash(git, goal, slice)
}

fn write_receipt(
    git: &Git,
    (setup, used, map): (&Setup, SetupUsed, Option<MapUsed>),
    (tree, commit): (Oid, Oid),
    base: BaseUsed,
    (files, setup_fields): (u64, Option<Vec<String>>),
    out: &mut dyn Write,
) -> Result<(), Failure> {
    let time = now_utc();
    let path = check_receipt_path(&Repo::of(&git.common_dir()?), &tree);
    let commands = setup
        .gate
        .check
        .iter()
        .map(|command| command.as_str().to_owned())
        .collect();
    let short = git.short(&tree)?;
    let receipt = CheckReceipt::new(
        (tree, commit),
        base,
        (files, setup.gate.max_files),
        (commands, used, map),
        setup_fields,
        time,
    );
    write_json_atomic(&path, &receipt)?;
    writeln!(out, "receipt written for {short}").ok();
    Ok(())
}

pub(crate) fn run(
    args: &[OsString],
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), Failure> {
    checked(args, RedRuns::Run, out, err)
}

pub(crate) fn rerun(
    args: &[OsString],
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), Failure> {
    checked(args, RedRuns::Skip, out, err)
}

// Where the slice's own changes begin, and the branch and commit they are held against.
struct Since {
    merge_base: Oid,
    against: BaseRef,
    base_used: BaseUsed,
}

// A slice that stands on another counts from the commit it was made on, while the setup that
// judges it stays the base's. A base given by hand wins over the record, as it does over the setup.
fn counted_since(
    git: &Git,
    trusted: bool,
    (base_ref, base_commit): (&BaseRef, &Oid),
) -> Result<Since, Failure> {
    let below = if trusted { None } else { below_here(git)? };
    match below {
        Some(Stacked { goal, slice, below }) => Ok(Since {
            against: below.base_ref(),
            base_used: BaseUsed {
                name: below.base_ref().full(),
                commit: below.commit.clone(),
                from: BaseFrom::Record(goal, slice),
            },
            merge_base: below.commit,
        }),
        None => Ok(Since {
            merge_base: git
                .merge_base_with_head(OsStr::new(&base_ref.full()))
                .ok_or_else(|| Failure::usage(format!("no shared history with {base_ref}")))?,
            against: base_ref.clone(),
            base_used: BaseUsed {
                name: base_ref.full(),
                commit: base_commit.clone(),
                from: if trusted {
                    BaseFrom::Flag
                } else {
                    BaseFrom::Setup
                },
            },
        }),
    }
}

fn checked(
    args: &[OsString],
    red: RedRuns,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), Failure> {
    let override_base = parse_args(args)?;
    let git = Git::find()?;
    // Only recheck skips the red runs, and CI never sees a private setup.
    let (loaded, used) = match red {
        RedRuns::Run => load_used(&git, OsStr::new(HEAD))?,
        RedRuns::Skip => (
            load_committed(&git, OsStr::new(HEAD))?,
            SetupUsed::Committed,
        ),
    };
    let slice = parse_baseline(&loaded.table)
        .map_err(|problems| Failure::usage(invalid(&loaded.label, &problems)))?;
    let setup = loaded.setup;

    if git.sparse_checkout() {
        return Err(Failure::usage(
            "sparse checkout is not supported: checks would not see every file",
        ));
    }
    let hidden = hidden_paths(&git.ls_files_v_z()?);
    if !hidden.is_empty() {
        return Err(Failure::unclean(hidden_refusal(&hidden)));
    }
    if !git.status_porcelain()?.is_empty() {
        return Err(Failure::unclean(UNCOMMITTED));
    }

    let trusted = override_base.is_some();
    let start = override_base.unwrap_or_else(|| setup.gate.base.clone());
    let (base, base_ref, tip) = settle_base(&git, start, trusted, err)?;
    let base_commit = git
        .commit_of(OsStr::new(&base_ref.full()))
        .ok_or_else(|| Failure::usage(format!("cannot resolve {base_ref} to a commit")))?;
    refuse_self_base(&git, &base, trusted, &base_commit)?;
    notice_if_origin_differs(&git, &base_ref, &base_commit, err);
    let Since {
        merge_base,
        against,
        base_used,
    } = counted_since(&git, trusted, (&base_ref, &base_commit))?;
    let private = private_slice(&git, &used, &merge_base)?;
    let own_map = branch_name(&git)
        .and_then(|branch| parse_slice_branch(&branch))
        .map(|(goal, slice)| map_path(&goal, &slice));
    let setup_fields = judge_setup(
        &git,
        (&slice, own_map.as_deref()),
        (tip.as_ref(), &base),
        (&base_ref, &merge_base, &base_commit),
        err,
    )?;
    let files = git.changed_files_count(&merge_base)?;
    let (fits, message) = size_verdict(files, setup.gate.max_files);
    writeln!(out, "{message}").ok();
    if !fits {
        return Err(Failure::no(format!(
            "too big: {files} files (cap {}) against {against}; split the work into smaller \
             changes",
            setup.gate.max_files.get()
        )));
    }

    // On stdout: it reports on the receipt, not a problem; the exit code stays.
    if let Some(notice) = coverage_notice(setup.gate.check.iter().map(CheckCommand::as_str)) {
        writeln!(out, "{notice}").ok();
    }

    let commit = head_commit(&git)?;
    let tree = git.tree_of(OsStr::new(HEAD))?;
    let map_before = map_now(&git, private.as_ref());
    run_commands(
        &git,
        (&setup, red),
        (&commit, &tree, &merge_base, &base_commit),
        out,
        err,
    )?;

    match red {
        RedRuns::Run => {
            red_green(&git, (&setup, private.is_some()), &merge_base, out, err)?;
            refuse_changed_work(&git, "red-green", &commit, &tree)?;
            if map_now(&git, private.as_ref()) != map_before {
                return Err(Failure::no(
                    "the private coverage map changed while the check ran: run shipit check again",
                ));
            }
            let map_used = private.map(|(goal, slice)| MapUsed {
                goal,
                slice,
                hash: map_before,
            });
            write_receipt(
                &git,
                (&setup, used, map_used),
                (tree, commit),
                base_used,
                (files, setup_fields),
                out,
            )
        }
        RedRuns::Skip => {
            writeln!(out, "{SKIPPED}").ok();
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::pure::testing::{name, os};

    #[test]
    fn no_argument_means_the_setup_names_the_base() {
        assert_eq!(parse_args(&[]), Ok(None));
    }

    #[test]
    fn a_base_that_is_not_a_branch_name_is_refused_whatever_git_would_make_of_it() {
        for text in ["-x", "--base", "HEAD~1", "HEAD", "v1^", "a..b", "a b"] {
            assert_eq!(
                parse_args(&os(&["--base", text])),
                Err(Failure::usage(format!(
                    "--base '{text}' is not a branch name (see git check-ref-format --branch); \
                     usage: shipit check [--base <name>]"
                ))),
                "{text}"
            );
        }
    }

    #[test]
    fn the_refusals_say_the_usage() {
        let usage = "usage: shipit check [--base <name>]";
        assert_eq!(
            parse_args(&os(&["--nope"])),
            Err(Failure::usage(format!(
                "unknown argument '--nope'; {usage}"
            )))
        );
        assert_eq!(
            parse_args(&os(&["--cap-from", "main"])),
            Err(Failure::usage(format!(
                "unknown argument '--cap-from'; {usage}"
            )))
        );
        for args in [&["--base"][..], &["--base", ""]] {
            assert_eq!(
                parse_args(&os(args)),
                Err(Failure::usage(format!(
                    "--base needs a branch name; {usage}"
                )))
            );
        }
        assert_eq!(
            parse_args(&os(&["--base", "main", "--base", "main"])),
            Err(Failure::usage(format!("--base given twice; {usage}")))
        );
    }

    #[test]
    fn the_arguments_are_read_in_order() {
        let usage = "usage: shipit check [--base <name>]";
        assert_eq!(
            parse_args(&os(&["--base", "a", "--nope"])),
            Err(Failure::usage(format!(
                "unknown argument '--nope'; {usage}"
            )))
        );
        assert_eq!(
            parse_args(&os(&["--base", "a", "--base", ""])),
            Err(Failure::usage(format!(
                "--base needs a branch name; {usage}"
            )))
        );
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn base_x_parses_to_x_for_any_branch_name_x(x in "[a-z][a-z0-9]{0,9}(/[a-z0-9]{1,5}){0,2}") {
            prop_assert_eq!(parse_args(&os(&["--base", &x])), Ok(Some(name(&x))));
        }

        // A file name is the slice author's text; a terminal or a CI log must only see it escaped.
        #[test]
        fn a_file_name_with_a_control_character_never_reaches_a_message_raw(
            file in "[a-z]{0,3}[\u{0}-\u{1f}\u{7f}\u{9b}][a-z]{0,3}",
            alone in any::<bool>(),
        ) {
            let touched = Touched { fields: vec![file], alone };
            let mut err = Vec::new();
            let shown = match approve_setup_change(touched, &name("main"), &mut err) {
                Ok(_fields) => String::from_utf8_lossy(&err).trim_end().to_owned(),
                Err(failure) => failure.message,
            };
            prop_assert!(!shown.chars().any(char::is_control), "{}", shown.escape_default());
        }

        #[test]
        fn the_coverage_notice_shows_iff_no_check_runs_under_coverage(
            lines in prop::collection::vec(
                prop_oneof![
                    ("(/[a-z]{1,5}/)?", "[a-z ]{0,10}")
                        .prop_map(|(dir, rest)| (format!("{dir}shipit coverage -- {rest}"), true)),
                    Just(("cargo test".to_owned(), false)),
                    Just(("shipit coverage x".to_owned(), false)),
                ],
                0..=5,
            ),
        ) {
            let covered = lines.iter().any(|(_line, coverage)| *coverage);
            let texts: Vec<&str> = lines.iter().map(|(line, _coverage)| line.as_str()).collect();
            let expected = if covered { None } else { Some(NO_COVERAGE) };
            prop_assert_eq!(coverage_notice(texts), expected);
        }
    }
}
