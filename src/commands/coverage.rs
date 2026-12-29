use std::cell::OnceCell;
use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::io::Write;

use crate::commands::setup::load_setup_table;
use crate::commands::status::newest_goal_items;
use crate::edge::check_env::{CheckEnv, branch_name, check_env};
use crate::edge::clock::now_utc;
use crate::edge::files::read_text;
use crate::edge::git::Git;
use crate::edge::goal_place::repo_goals;
use crate::edge::places::Repo;
use crate::edge::private_map::{guarded_maps, map_label, read_map, running_now};
use crate::edge::private_stop::goal_logs;
use crate::edge::records::{
    build_plan_path, coverage_record_path, exists, load_goal, mark_started, started_mark,
};
use crate::edge::red_green::word_count;
use crate::edge::run::run_words;
use crate::edge::setup_file::{chosen, setup_bytes};
use crate::edge::slice_git::{
    branch_tip, changed_with_status, map_paths_at, merge_base, refuse_unclean_work,
};
use crate::edge::store::write_json_atomic;
use crate::pure::baseline::parse_baseline;
use crate::pure::block::toml_block;
use crate::pure::branch::{is_slice_branch, parse_slice_branch, slice_branch};
use crate::pure::coverage_map::{CoverageMap, parse_folded, parse_map, parse_map_file};
use crate::pure::failure::Failure;
use crate::pure::goal::GoalName;
use crate::pure::goal_pick::element_named;
use crate::pure::messages::{NOT_TOML, say};
use crate::pure::receipt::Oid;
use crate::pure::red_green::searched;
use crate::pure::repo_path::RepoPath;
use crate::pure::review::tool;
use crate::pure::risk::touched_tests;
use crate::pure::roadmap::{Element, SliceName};
use crate::pure::rules::invalid;
use crate::pure::setup::{HEAD, toml_table};
use crate::pure::setup_source::SetupSource;
use crate::pure::tests_ran::{
    CoverageRecord, Guarded, MapPlace, MapRule, Seen, guard, local_problems, map_path, map_rule,
    passed_tests, still_named, text_problems, verdict,
};

pub(crate) const HIDDEN: bool = false;
pub(crate) const NEEDS_SETUP: bool = true;
pub(crate) const USAGE: &str = "usage: shipit coverage -- <program> [args…]";
pub(crate) const SUMMARY: &str = "Runs the test command and confirms that every test the committed done-when map names ran; a test ran when the output has its libtest (test <name> ... ok), nextest (PASS [<time>] <name>) or TAP (ok <n> <name>) line, as docs/formats.md, Test lines, shows; it runs only as a check command of shipit check, one coverage line must wrap every test run, renaming a test means editing the older map or the folded file, a test that prints a fake ok line is not caught, and SHIPIT_BRANCH set by hand forges only a local receipt. With a private setup it reads the slice's own map in the git folder, .git/shipit/coverage/<goal>/<slice>.toml, instead of the committed maps. With a private setup it also asks for the tests of the private maps of shipped slices whose merge the base holds and of completed goals: a test that did not run fails while the merge base has it, is asked nothing while only the base's tip or a slice beside has it, and is a warning once none has it.";
pub(crate) const EXITS: [&str; 4] = [
    "tests passed and coverage confirmed (or the branch is not slice/*)",
    "the test command failed or coverage is incomplete",
    "usage or setup error, or not run by shipit check",
    "uncommitted changes",
];

// The files the base tip lists, the list `shipit check` judges by; none when that setup cannot be
// read.
fn setup_files_at(git: &Git, rev: &OsStr) -> Vec<RepoPath> {
    setup_bytes(git, rev)
        .and_then(|(bytes, _source)| toml_table(&bytes).ok())
        .and_then(|table| parse_baseline(&table).ok())
        .map(|flow| flow.setup_files())
        .unwrap_or_default()
}

const COVERAGE_HEADING: &str = "## Done-when coverage";

fn words(args: &[OsString]) -> Result<(&OsString, &[OsString]), Failure> {
    match args {
        [dashes, program, rest @ ..] if dashes == "--" => Ok((program, rest)),
        _ => Err(Failure::usage(USAGE)),
    }
}

// Every committed map and folded file at HEAD, from git and never from the working tree or the store.
pub(crate) fn committed_maps(git: &Git) -> Result<Vec<(MapPlace, CoverageMap)>, Failure> {
    let mut maps = Vec::new();
    for path in map_paths_at(git, OsStr::new(HEAD))? {
        let place = MapPlace::parse(&path).ok_or_else(|| {
            Failure::usage(format!(
                "{path} is invalid: a coverage map is .shipit/coverage/<goal>/<slice>.toml or .shipit/coverage/<goal>.toml"
            ))
        })?;
        let bytes = git
            .show_file(OsStr::new(HEAD), &path)
            .ok_or_else(|| Failure::usage(format!("cannot read {path} at HEAD")))?;
        let table = toml_table(&bytes)
            .map_err(|why| Failure::usage(say(NOT_TOML, &[("file", &path), ("why", &why)])))?;
        let map = match place {
            MapPlace::Folded(_) | MapPlace::PrivateFolded(_) => {
                parse_folded(&table).map(|folded| folded.map)
            }
            MapPlace::Slice(..) | MapPlace::Private(..) => parse_map_file(&table),
        }
        .map_err(|problems| Failure::usage(invalid(&path, &problems)))?;
        maps.push((place, map));
    }
    Ok(maps)
}

// The goal of a slice branch, read from the user folder and compared with the committed map. A
// slice this repository started fails when its goal cannot be read; any other slice branch (a
// teammate's, a second clone) is checked by its committed map alone.
fn local_check(
    git: &Git,
    own_place: &MapPlace,
    (maps, env): (&[(MapPlace, CoverageMap)], &CheckEnv),
    err: &mut dyn Write,
) -> Result<(), Failure> {
    let (MapPlace::Slice(goal, slice) | MapPlace::Private(goal, slice)) = own_place else {
        return Ok(());
    };
    // A recheck reads no user folder: CI has none, and its verdict must not hang on one.
    if env.recheck {
        return Ok(());
    }
    let found = repo_goals(git)?;
    let repo = Repo::of(&git.common_dir()?);
    let goals = found.goals();
    let read = found
        .own(goal)
        .and_then(|()| load_goal(goals, goal))
        .and_then(|roadmap| {
            found.slice_here((goal, &roadmap), slice)?;
            Ok(roadmap)
        });
    let roadmap = match read {
        Ok(roadmap) => roadmap,
        Err(failure) if exists(&started_mark(&repo, goal, slice)) => {
            return Err(Failure::usage(format!(
                "slice {goal}/{slice} was started in this repository, but its goal cannot be read: {}",
                failure.message
            )));
        }
        Err(_why) => {
            writeln!(
                err,
                "shipit: coverage: this repository did not start slice {goal}/{slice} and its goal cannot be read here: only the committed map is checked"
            )
            .ok();
            return Ok(());
        }
    };
    if !exists(&started_mark(&repo, goal, slice)) {
        mark_started(&repo, goal, slice)?;
    }
    let Some(Element::Slice(found)) = element_named(&roadmap, slice) else {
        return Ok(());
    };
    let own = maps
        .iter()
        .find(|(place, _)| place == own_place)
        .map(|(_, map)| map);
    let empty = CoverageMap {
        items: std::collections::BTreeMap::new(),
    };
    let plan_block = read_text(&build_plan_path(goals, goal, slice))
        .ok()
        .and_then(|text| {
            let block = toml_block(&text, COVERAGE_HEADING).ok().flatten()?;
            parse_map(&toml_table(block.as_bytes()).ok()?).ok()
        });
    let own = own.unwrap_or(&empty);
    let mut problems = local_problems(own, &found.meets, plan_block.as_ref());
    if let Some((version, items)) = newest_goal_items(goals, goal).map_err(Failure::usage)? {
        problems.extend(text_problems(own, version, &items));
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(Failure::no(problems.join("\n")))
    }
}

pub(crate) fn run(
    args: &[OsString],
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), Failure> {
    let git = Git::find()?;
    let (_head, _table) = load_setup_table(&git, OsStr::new(HEAD))?;
    let env = check_env().ok_or_else(|| {
        Failure::usage(
            "shipit coverage runs as a check command of shipit check (SHIPIT_MERGE_BASE is not set)",
        )
    })?;
    let (program, rest) = words(args)?;
    refuse_unclean_work(&git)?;
    let rest: Vec<&OsStr> = rest.iter().map(OsString::as_os_str).collect();
    let (code, kept) = match run_words(git.top(), program, &rest, &[], Some(&mut *out)) {
        Ok(done) => done,
        Err(not_started) => {
            writeln!(err, "shipit: {}", not_started.message).ok();
            (not_started.code, Vec::new())
        }
    };
    if code != 0 {
        return Err(Failure::no(format!(
            "the test command failed (exit {code})"
        )));
    }

    let branch = branch_name(&git);
    let shown = branch.as_deref().unwrap_or(HEAD);
    if !branch.as_deref().is_some_and(is_slice_branch) {
        writeln!(
            err,
            "shipit: {shown} is not a slice/* branch; done-when coverage is not checked"
        )
        .ok();
        return Ok(());
    }

    let own = parse_slice_branch(shown);
    let private = chosen(&git)? == SetupSource::Private;
    let maps = match &own {
        Some((goal, slice)) if private => private_maps(&git, goal, slice)?,
        Some(_) | None => slice_maps(&git, &env, own.as_ref(), err)?,
    };
    let passed = passed_tests(&String::from_utf8_lossy(&kept));
    let guarded = match &own {
        Some((goal, slice)) if private => guarded(&git, &env, (goal, slice), &passed)?,
        Some(_) | None => Guarded::default(),
    };
    for warning in &guarded.warnings {
        writeln!(err, "shipit: coverage: {warning}").ok();
    }
    let incomplete = |problems: &[String]| {
        Failure::no(format!(
            "test coverage is incomplete:\n{}\n(one coverage line must wrap every test run)",
            problems.join("\n")
        ))
    };
    let covered = match verdict(&maps, &passed) {
        Ok(covered) if guarded.problems.is_empty() => covered,
        Ok(_) => return Err(incomplete(&guarded.problems)),
        Err(mut problems) => {
            problems.extend(guarded.problems);
            return Err(incomplete(&problems));
        }
    };
    if let Some((goal, slice)) = &own {
        let own_place = if private {
            MapPlace::Private(goal.clone(), slice.clone())
        } else {
            MapPlace::Slice(goal.clone(), slice.clone())
        };
        local_check(&git, &own_place, (&maps, &env), err)?;
    }

    let tree = git.tree_of(OsStr::new(HEAD))?;
    let repo = Repo::of(&git.common_dir()?);
    let record = CoverageRecord::new(tree.to_string(), &env.command, &maps, (now_utc(), tool()))
        .with_kept(guarded.kept);
    write_json_atomic(&coverage_record_path(&repo, &tree), &record)?;
    for line in covered.iter().map(crate::pure::tests_ran::Covered::line) {
        writeln!(out, "{line}").ok();
    }
    Ok(())
}

// A private slice's own map in the git folder; the maps of shipped slices are guarded apart.
fn private_maps(
    git: &Git,
    goal: &GoalName,
    slice: &SliceName,
) -> Result<Vec<(MapPlace, CoverageMap)>, Failure> {
    let map = read_map(git, goal, slice)?.ok_or_else(|| {
        Failure::no(format!(
            "this slice has no coverage map at {}: shipit start writes it; put one with shipit store put coverage-map",
            map_label(goal, slice)
        ))
    })?;
    Ok(vec![(MapPlace::Private(goal.clone(), slice.clone()), map)])
}

// The tests of the maps of shipped slices and completed goals. A test that did not run fails when
// this change edits or removes the lines that name it at the merge base, read as the risky rule
// reads a mapped test, or while its tree still names it outside the longer name of a test that ran:
// a test switched off from outside its lines, or a name used elsewhere, by this change or before its
// base, which the check cannot tell apart, so it takes the cautious side. The base's tip, or the
// branch of a slice beside, makes it newer than this slice's base, so not its to keep, only where
// it added the name since it left the base: a slice beside that forked before a teammate removed
// the test still holds the old name, which must not hide the warning. With no base tip only the
// branches beside are read: a newer test then warns, the cautious side.
fn guarded(
    git: &Git,
    env: &CheckEnv,
    own: (&GoalName, &SliceName),
    passed: &BTreeSet<String>,
) -> Result<Guarded, Failure> {
    let logs = goal_logs(git)?.logs;
    let maps = guarded_maps(git, &logs, &env.merge_base, own)?;
    let changed = changed_with_status(git, &env.merge_base, OsStr::new(HEAD))?;
    let names: BTreeSet<String> = maps
        .iter()
        .flat_map(|(_, map)| map.items.values().flat_map(|item| &item.tests))
        .map(|test| searched(test).to_owned())
        .collect();
    let base = env.base_tip.as_ref().unwrap_or(&env.merge_base);
    let beside = running_now(git, &logs)
        .into_iter()
        .filter(|(goal, slice)| (goal, slice) != own)
        .filter_map(|(goal, slice)| branch_tip(git, &slice_branch(&goal, &slice)))
        .filter_map(|tip| Some((merge_base(git, &tip, base)?, tip)));
    let newer: Vec<(Oid, Oid)> = env
        .base_tip
        .iter()
        .map(|tip| (env.merge_base.clone(), tip.clone()))
        .chain(beside)
        .collect();
    // It shows every file the change edits at both ends, so only once a guarded test did not run.
    let touched = OnceCell::new();
    Ok(guard(&maps, passed, |test| {
        let name = searched(test);
        if touched
            .get_or_init(|| touched_here(git, &env.merge_base, &changed, &names))
            .contains(name)
            || still_named(&lines_naming(git, name), name, passed)
        {
            Seen::MergeBase
        } else if newer
            .iter()
            .any(|(left, tip)| word_count(git, tip, name) > word_count(git, left, name))
        {
            Seen::Newer
        } else {
            Seen::Nowhere
        }
    }))
}

fn touched_here(
    git: &Git,
    from: &Oid,
    changed: &[(char, String)],
    names: &BTreeSet<String>,
) -> BTreeSet<String> {
    let at = OsStr::new(from.as_str());
    changed
        .iter()
        .filter(|(status, _)| *status != 'A')
        .filter_map(|(_, path)| {
            let old = git.show_file(at, path)?;
            let new = git.show_file(OsStr::new(HEAD), path).unwrap_or_default();
            Some(touched_tests(
                &String::from_utf8_lossy(&old),
                &String::from_utf8_lossy(&new),
                names,
            ))
        })
        .flatten()
        .collect()
}

// As red, then green counts a test: binary files read as text, and no line of .shipit/coverage/;
// git grep exits 1 when nothing matches, which reads as no line.
fn lines_naming(git: &Git, name: &str) -> String {
    let args = [
        "grep",
        "-h",
        "--text",
        "-w",
        "-F",
        "-e",
        name,
        HEAD,
        "--",
        ".",
        ":(exclude).shipit/coverage/",
    ]
    .map(OsStr::new);
    git.output(&args)
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .unwrap_or_default()
}

// The committed maps at HEAD, once the change adds its own; a map the slice removed is named.
fn slice_maps(
    git: &Git,
    env: &CheckEnv,
    own: Option<&(GoalName, SliceName)>,
    err: &mut dyn Write,
) -> Result<Vec<(MapPlace, CoverageMap)>, Failure> {
    let changes = changed_with_status(git, &env.merge_base, OsStr::new(HEAD))?;
    let listed = env
        .base_tip
        .as_ref()
        .map(|tip| setup_files_at(git, OsStr::new(tip.as_str())))
        .unwrap_or_default();
    match map_rule(&changes, own.map(|(goal, slice)| (goal, slice)), &listed) {
        MapRule::NotNeeded | MapRule::Added => {}
        MapRule::Missing => {
            let path = own.map_or_else(
                || ".shipit/coverage/<goal>/<slice>.toml".to_owned(),
                |(goal, slice)| map_path(goal, slice),
            );
            return Err(Failure::no(format!(
                "this change adds no done-when map: commit {path} (see shipit help coverage)"
            )));
        }
    }
    let maps = committed_maps(git)?;
    let now: BTreeSet<String> = maps.iter().map(|(place, _)| place.path()).collect();
    for gone in map_paths_at(git, OsStr::new(env.merge_base.as_str()))? {
        if !now.contains(&gone) {
            writeln!(err, "shipit: coverage: map removed: {gone}").ok();
        }
    }
    Ok(maps)
}
