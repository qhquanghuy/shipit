use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::commands::status::judge_goals;
use crate::commands::validate::{Goal, checked_text, valid_text, warn};
use crate::edge::clock::now_utc;
use crate::edge::files::read_text;
use crate::edge::git::Git;
use crate::edge::goal_file::newest_goal;
use crate::edge::goal_place::{
    RepoGoals, Stand, claim, claim_repos, each_once, given_repos, goal_git, recorded, repo_goals,
    repository_at, set_repo, set_repos, slice_git, stand, user_goals,
};
use crate::edge::places::{Goals, Repo};
use crate::edge::private_map::{
    PrivateMap, append_map_change, keep_by_hand, parse, read_bytes, running_now, write,
};
use crate::edge::private_stop::goal_logs;
use crate::edge::records::{
    Put, Written, append_logbook, copy_text, exists, goal_names, load_goal, newest_roadmap,
    put_text, read_logbook, read_store_text, store_file,
};
use crate::edge::setup_file::{
    append_change, chosen, committed_label, keep_unwritten, private_hash, private_in_use,
    read_record, replace_private, unreadable_record,
};
use crate::edge::site::{Sites, site_of};
use crate::edge::slice_git::file_hash;
use crate::edge::store::versions;
use crate::pure::baseline::setup_changes;
use crate::pure::branch::slice_branch;
use crate::pure::coverage_map::CoverageMap;
use crate::pure::failure::Failure;
use crate::pure::flags::{goal_flag, goal_in, once, take_value, unknown_argument};
use crate::pure::goal::{GoalName, goal_items};
use crate::pure::goal_pick::element_named;
use crate::pure::goal_repo::{
    GoalRepo, GoalRepos, RepoName, repo_flag, slice_repo, unshipped_started,
};
use crate::pure::logbook::{Entry, StoredVersion, is_shipped_by, stored_line};
use crate::pure::map_record::{MapChange, map_changes, skip_changes};
use crate::pure::messages::{NOT_TOML, NOT_UTF8, say};
use crate::pure::plan_files::{PlanFiles, files_of};
use crate::pure::review::tool;
use crate::pure::roadmap::{Element, SliceName};
use crate::pure::rules::invalid;
use crate::pure::setup::{read_setup, toml_table};
use crate::pure::setup_record::{ChangedBy, RecordedChange, fields_text};
use crate::pure::setup_source::{PRIVATE_LABEL, SetupSource};
use crate::pure::state::State;
use crate::pure::store_path::{OwnerFile, Place, PutKind, Shown, put_kind, roadmap_goal, shown};
use crate::pure::text::comma_list;

pub(crate) const HIDDEN: bool = false;
pub(crate) const NEEDS_SETUP: bool = true;
pub(crate) const USAGE: &str = "usage: shipit store put setup <draft> | shipit store put goal <draft> --goal <name> [--repo <name>=<path> --repo <name>=<path> ...] | shipit store put roadmap|coverage-map <draft> --goal <name> | shipit store put <kind> <draft> --goal <name> --slice <name> [--round <n>] | shipit store put coverage-map --skip <test> --goal <name> [--slice <name>] | shipit store show setup [--copy] | shipit store show <kind> --goal <name> [--slice <name>] [--round <n>] [--copy] | shipit store repo [<name>=]<path> --goal <name>";
pub(crate) const SUMMARY: &str = "Puts a checked build plan, plan review or review into the store at the place docs/store.md names. A build plan and its plan review are replaced only while the slice is not started; a review is never replaced; a link on the way is refused. A goal or roadmap version is put as the next version and recorded in the goal's logbook; shipit store show prints a goal, roadmap, build plan, plan review or review from the store, or with --copy puts a copy in the drafts folder, from any working copy; shipit store put goal with --repo, given once for each of two or more repositories, stores a goal over several; once a slice has started, a repository is only added after the others. shipit store repo sets the repository of a goal, or with <name>=<path> the path of that one in a goal over several, from any folder, once it holds the branches of its started slices. shipit store put setup checks a draft and writes it as the private setup, and records the change, which shipit setup --changes lists; shipit store show setup prints the private setup, or with --copy puts it in the drafts folder as a draft. With a private setup, shipit store show coverage-map and shipit store put coverage-map read and write the slice's done-when map in the git folder. With --goal alone they read and write the private fold of a completed goal, .git/shipit/coverage/<goal>.toml; a put on the map of a shipped slice or on a fold is recorded in .git/shipit/coverage-changes.jsonl, and so is the owner's skip of a warning on one of their tests (--skip), which writes no map.";
pub(crate) const EXITS: [&str; 4] = [
    "stored, shown or copied",
    "refused: the draft is not valid, a build plan read at a commit the repository does not have, a roadmap of another goal, its place in the store is taken, the file to show is not in the store, a slice that has not started, no fold of the goal, a skip on a slice that has not shipped or of a test its map does not list, a list that changes the repositories of a started goal other than by adding one at the end, or the setup in use is not private",
    "usage, setup, goal, roadmap or slice error, a link on the way into the store, a write that failed, or a record of setup changes that cannot be read",
    "",
];

struct Flags {
    goal: GoalName,
    slice: Option<String>,
    round: Option<String>,
    copy: bool,
}

fn parse_flags(flags: &[OsString], with_copy: bool) -> Result<Flags, Failure> {
    let (mut goal, mut slice, mut round, mut copy) = (None, None, None, false);
    let mut rest = flags.iter();
    while let Some(flag) = rest.next() {
        match flag.to_str() {
            Some("--goal") => goal_flag(&mut goal, rest.next(), USAGE)?,
            Some("--slice") => once(&mut slice, "--slice", rest.next(), USAGE)?,
            Some("--round") => once(&mut round, "--round", rest.next(), USAGE)?,
            Some("--copy") if with_copy => {
                if std::mem::replace(&mut copy, true) {
                    return Err(Failure::usage(format!("--copy given twice; {USAGE}")));
                }
            }
            Some(_) | None => return Err(unknown_argument(flag, USAGE)),
        }
    }
    let goal = goal.ok_or_else(|| Failure::usage(USAGE))?;
    Ok(Flags {
        goal,
        slice,
        round,
        copy,
    })
}

fn parse_put(args: &[OsString]) -> Result<(&OsString, &OsString, Flags), Failure> {
    let [verb, kind, draft, flags @ ..] = args else {
        return Err(Failure::usage(USAGE));
    };
    if verb != OsStr::new("put") {
        return Err(Failure::usage(USAGE));
    }
    Ok((kind, draft, parse_flags(flags, false)?))
}

pub(crate) fn run(
    args: &[OsString],
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), Failure> {
    match (
        args.first().and_then(|verb| verb.to_str()),
        args.get(1).and_then(|kind| kind.to_str()),
    ) {
        (Some("put"), Some("setup")) => {
            put_setup(&Git::find()?, args.get(2..).unwrap_or_default(), out)
        }
        (Some("put"), Some("coverage-map")) => {
            put_map(stand(args)?, args.get(2..).unwrap_or_default(), out)
        }
        (Some("show"), Some("setup")) => {
            show_setup(&Git::find()?, args.get(2..).unwrap_or_default(), out)
        }
        (Some("show"), Some("coverage-map")) => {
            show_map(stand(args)?, args.get(2..).unwrap_or_default(), out)
        }
        (Some("repo"), _) => run_repo(args, out),
        (Some("show"), _) => run_show(stand(args)?, args, out),
        (Some(_) | None, _) => run_put(stand_to_put(args)?, args, out, err),
    }
}

// A new goal has no list in the store yet, so outside a repository its --repo list stands in.
fn stand_to_put(args: &[OsString]) -> Result<Stand, Failure> {
    let outside = match Git::find() {
        Ok(git) => return Ok(Stand::Inside(git)),
        Err(failure) => failure,
    };
    let stored = || {
        goal_in(args)
            .is_some_and(|goal| user_goals().is_ok_and(|goals| goal_names(&goals).contains(&goal)))
    };
    if args.get(1).is_none_or(|kind| kind != OsStr::new("goal")) || stored() {
        return stand(args);
    }
    let (_rest, values) = take_repos(args)?;
    let repos = repo_list(&values)?;
    let (_name, path) = repos.first().ok_or(outside)?;
    repository_at(path).map(Stand::Outside)
}

// Every fact is read and every refusal decided before the first write. The file is written
// before its line: a failed append then shows as a change by hand, which is the truth. The file
// has no history, so what ShipIt did not write in it is kept first.
fn put_setup(git: &Git, args: &[OsString], out: &mut dyn Write) -> Result<(), Failure> {
    let draft = match args {
        [draft] => draft,
        [] => return Err(Failure::usage(USAGE)),
        [_, _, ..] => {
            return Err(Failure::usage(format!(
                "setup takes no --goal, --slice or --round; {USAGE}"
            )));
        }
    };
    let Some(file) = private_in_use(git)? else {
        return Err(Failure::no(
            "no private setup is in use here: store put setup changes only .git/shipit/setup.toml, and a committed setup changes in a setup-only pull request",
        ));
    };
    let label = draft.to_string_lossy();
    let text = read_text(Path::new(draft))?;
    let table = toml_table(text.as_bytes())
        .map_err(|why| Failure::no(format!("{label} is not valid TOML: {why}")))?;
    let setup = read_setup(&label, &table).map_err(Failure::no)?;
    if setup.gate.recheck {
        return Err(Failure::no(format!(
            "{label} lacks gate.recheck = false: CI never rechecks a private setup; store put setup writes nothing"
        )));
    }
    if let Some(committed) = committed_label(git, &setup.gate.base) {
        return Err(Failure::no(format!(
            "a setup is committed at {committed}, and a committed setup always wins: store put setup writes nothing"
        )));
    }
    if file == text.as_bytes() {
        writeln!(
            out,
            "{PRIVATE_LABEL} already holds this setup: nothing written"
        )
        .ok();
        return Ok(());
    }
    // A file that is not TOML (a bad edit by hand) is repaired by the put, so every field counts.
    let fields = setup_changes(&toml_table(&file).unwrap_or_default(), &table);
    let during = running_now(git, &goal_logs(git)?.logs);
    let changes = read_record(git)?.map_err(|why| unreadable_record(&why))?;
    let (before, after) = (
        private_hash(git, &file)?,
        private_hash(git, text.as_bytes())?,
    );
    let time = now_utc();
    let by_hand = changes
        .last()
        .filter(|newest| newest.hash != before)
        .map(|_| RecordedChange {
            by: ChangedBy::Hand,
            fields: Vec::new(),
            during: during.clone(),
            hash: before.clone(),
            time: time.clone(),
        });
    let put = RecordedChange {
        by: ChangedBy::Put,
        fields,
        during,
        hash: after,
        time,
    };
    let kept = keep_unwritten(git, &changes, (&file, &before))?;
    if let Some(by_hand) = &by_hand {
        append_change(git, by_hand)?;
    }
    replace_private(git, &kept, &text)?;
    append_change(git, &put)?;
    writeln!(
        out,
        "wrote {PRIVATE_LABEL} (private): {}",
        fields_text(&put.fields)
    )
    .ok();
    if let Some(copy) = kept.copy() {
        writeln!(out, "kept the text ShipIt did not write at {copy}").ok();
    }
    Ok(())
}

// The map of a slice with --slice, the goal's fold without, whether to copy, and the repository
// that keeps the map; a committed setup is refused: its maps are committed files.
fn map_target(
    stand: Stand,
    flags: &[OsString],
    with_copy: bool,
) -> Result<(Git, PrivateMap, bool), Failure> {
    let given = parse_flags(flags, with_copy)?;
    if given.round.is_some() {
        return Err(Failure::usage(format!(
            "coverage-map takes no --round; {USAGE}"
        )));
    }
    let goal = given.goal;
    let map = match &given.slice {
        Some(slice) => PrivateMap::Slice(
            goal.clone(),
            SliceName::parse(slice).ok_or_else(|| {
                Failure::usage(format!(
                    r#"no slice named "{slice}" in the roadmap of goal "{goal}""#
                ))
            })?,
        ),
        None => PrivateMap::Fold(goal),
    };
    // The refusals of a goal in one repository come after that of a committed setup.
    let git = match (&map, repo_goals(stand.git()).ok()) {
        (PrivateMap::Slice(goal, slice), Some(found)) if found.several(goal).is_some() => {
            let roadmap = load_goal(found.goals(), goal)?;
            slice_git(stand, &found, (goal, &roadmap), slice)?
        }
        (PrivateMap::Slice(..) | PrivateMap::Fold(_), _) => stand.into_git(),
    };
    match (chosen(&git)?, &map) {
        (SetupSource::Private, _) => Ok((git, map, given.copy)),
        (SetupSource::Committed, PrivateMap::Slice(goal, slice)) => Err(Failure::no(format!(
            "the setup is committed: the coverage map of {goal}/{slice} is .shipit/coverage/{goal}/{slice}.toml in the slice's commits"
        ))),
        (SetupSource::Committed, PrivateMap::Fold(goal)) => Err(Failure::no(format!(
            "the setup is committed: the coverage map of {goal} is .shipit/coverage/{goal}.toml on the base branch"
        ))),
    }
}

#[derive(Debug)]
enum MapInput<'a> {
    Draft(&'a OsString),
    Skip(&'a str),
}

// A shipped slice's map is still put until the goal is completed: that names the tests a fold
// asks for. A put on a guarded map (a shipped slice's or a fold) and a skip are the owner's
// choices, so they are recorded; a running slice's own map is not, its receipt holds the map's
// hash. The fold needs no goal in the user folder, and a put never makes one. Every refusal is
// decided before the write.
fn put_map(stand: Stand, args: &[OsString], out: &mut dyn Write) -> Result<(), Failure> {
    let (input, flags) = match args {
        [first, rest @ ..] if first.to_str() == Some("--skip") => (
            MapInput::Skip(take_value("--skip", rest.first(), USAGE)?),
            rest.get(1..).unwrap_or_default(),
        ),
        [draft, flags @ ..] => (MapInput::Draft(draft), flags),
        [] => return Err(Failure::usage(USAGE)),
    };
    let (git, map, _copy) = map_target(stand, flags, false)?;
    let git = &git;
    let guarded = match &map {
        PrivateMap::Slice(goal, slice) => {
            let found = repo_goals(git)?;
            found.own(goal)?;
            let goals = found.goals();
            let roadmap = load_goal(goals, goal)?;
            let entries = read_logbook(goals, goal)?;
            let started = matches!(element_named(&roadmap, slice), Some(Element::Slice(_)))
                && entries.iter().any(|logged| {
                    logged.slice == *slice && matches!(logged.entry, Entry::Started { .. })
                });
            if !started {
                return Err(Failure::no(format!(
                    "{goal}/{slice} is not a started slice: store put coverage-map writes nothing"
                )));
            }
            is_shipped_by(&entries, slice)
        }
        PrivateMap::Fold(goal) => {
            if read_bytes(git, &map)?.is_none() {
                let path = map.place().path();
                return Err(Failure::no(format!(
                    "no coverage map of {goal} at {path} (for a slice's map give --slice): store put coverage-map writes nothing"
                )));
            }
            true
        }
    };
    match input {
        MapInput::Skip(test) => skip_test(git, (&map, guarded), test, out),
        MapInput::Draft(draft) => put_draft(git, (&map, guarded), draft, out),
    }
}

// The skip writes no map: the line stays, and the warning comes again at each check.
fn skip_test(
    git: &Git,
    (map, guarded): (&PrivateMap, bool),
    test: &str,
    out: &mut dyn Write,
) -> Result<(), Failure> {
    let place = map.place();
    let label = place.label();
    if !guarded {
        return Err(Failure::no(format!(
            "{label} has not shipped: its map is not guarded, so no warning names it: nothing recorded"
        )));
    }
    let listed = read_bytes(git, map)?
        .as_deref()
        .and_then(|bytes| toml_table(bytes).ok())
        .and_then(|table| parse(map, &table).ok())
        .unwrap_or_else(|| CoverageMap {
            items: BTreeMap::new(),
        });
    let changes = skip_changes(place.goal(), &listed, test);
    if changes.is_empty() {
        return Err(Failure::no(format!(
            "the coverage map of {label} lists no test {test}: nothing recorded"
        )));
    }
    let change = MapChange {
        map: label.clone(),
        changes,
        during: running_now(git, &goal_logs(git)?.logs),
        time: now_utc(),
    };
    append_map_change(git, &change)?;
    writeln!(
        out,
        "recorded the owner's skip of {test} in the coverage map of {label}"
    )
    .ok();
    Ok(())
}

// The file is written before its line, as put_setup does. An old map that does not parse counts
// as empty once its text is kept, so every test of the draft counts as added.
fn put_draft(
    git: &Git,
    (map, guarded): (&PrivateMap, bool),
    draft: &OsString,
    out: &mut dyn Write,
) -> Result<(), Failure> {
    let place = map.place();
    let label = place.label();
    let shown = draft.to_string_lossy();
    let text = read_text(Path::new(draft))?;
    let table = toml_table(text.as_bytes())
        .map_err(|why| Failure::no(say(NOT_TOML, &[("file", &shown), ("why", &why)])))?;
    let after = parse(map, &table).map_err(|problems| Failure::no(invalid(&shown, &problems)))?;
    let old = read_bytes(git, map)?;
    if old.as_deref() == Some(text.as_bytes()) {
        writeln!(
            out,
            "the coverage map of {label} already holds this map: nothing written"
        )
        .ok();
        return Ok(());
    }
    let before = old
        .as_deref()
        .and_then(|bytes| toml_table(bytes).ok())
        .and_then(|table| parse(map, &table).ok());
    let kept = match (&old, &before) {
        (Some(bytes), None) => Some(keep_by_hand(git, map, bytes)?),
        (Some(_), Some(_)) | (None, _) => None,
    };
    let during = if guarded {
        Some(running_now(git, &goal_logs(git)?.logs))
    } else {
        None
    };
    write(git, map, &text)?;
    if let Some(during) = during {
        let empty = CoverageMap {
            items: BTreeMap::new(),
        };
        let change = MapChange {
            map: label.clone(),
            changes: map_changes(place.goal(), before.as_ref().unwrap_or(&empty), &after),
            during,
            time: now_utc(),
        };
        append_map_change(git, &change)?;
    }
    writeln!(out, "wrote the coverage map of {label} (private)").ok();
    if let Some(copy) = kept {
        writeln!(out, "kept the text ShipIt did not write at {copy}").ok();
    }
    Ok(())
}

fn show_setup(git: &Git, args: &[OsString], out: &mut dyn Write) -> Result<(), Failure> {
    let copy = match args {
        [] => false,
        [flag] if flag == OsStr::new("--copy") => true,
        [_, ..] => {
            return Err(Failure::usage(format!(
                "setup takes no --goal, --slice or --round; {USAGE}"
            )));
        }
    };
    let Some(bytes) = private_in_use(git)? else {
        return Err(Failure::no(
            "no private setup is in use here: store show setup reads only .git/shipit/setup.toml, and a committed setup is .config/shipit.toml",
        ));
    };
    let text = String::from_utf8(bytes)
        .map_err(|_why| Failure::usage(say(NOT_UTF8, &[("path", &PRIVATE_LABEL)])))?;
    if copy {
        let at: Vec<String> = [".shipit", "td", "setup", "store", "setup.toml"]
            .map(str::to_owned)
            .into();
        let path = copy_text(git.top(), &at, &text)?;
        writeln!(out, "copied {}", path.display()).ok();
    } else {
        write!(out, "{text}").ok();
    }
    Ok(())
}

fn show_map(stand: Stand, flags: &[OsString], out: &mut dyn Write) -> Result<(), Failure> {
    let (git, map, copy) = map_target(stand, flags, true)?;
    let git = &git;
    let place = map.place();
    let label = place.path();
    let folder = match &map {
        PrivateMap::Slice(goal, slice) => {
            repo_goals(git)?.own(goal)?;
            slice.to_string()
        }
        PrivateMap::Fold(goal) => goal.to_string(),
    };
    let bytes = read_bytes(git, &map)?.ok_or_else(|| {
        Failure::no(match &map {
            PrivateMap::Slice(..) => format!("no coverage map of {} at {label}", place.label()),
            PrivateMap::Fold(goal) => {
                format!("no coverage map of {goal} at {label} (for a slice's map give --slice)")
            }
        })
    })?;
    let text = String::from_utf8(bytes)
        .map_err(|_why| Failure::usage(say(NOT_UTF8, &[("path", &label)])))?;
    if copy {
        let at: Vec<String> = [
            ".shipit".to_owned(),
            "td".to_owned(),
            folder,
            "store".to_owned(),
            "coverage-map.toml".to_owned(),
        ]
        .into();
        let path = copy_text(git.top(), &at, &text)?;
        writeln!(out, "copied {}", path.display()).ok();
    } else {
        write!(out, "{text}").ok();
    }
    Ok(())
}

// From any folder and with no setup read: the repository it names may have none yet.
fn run_repo(args: &[OsString], out: &mut dyn Write) -> Result<(), Failure> {
    let [_verb, given_path, flags @ ..] = args else {
        return Err(Failure::usage(USAGE));
    };
    let given = parse_flags(flags, false)?;
    if given.slice.is_some() || given.round.is_some() {
        return Err(Failure::usage(USAGE));
    }
    let goal = given.goal;
    let goals = user_goals()?;
    if !goal_names(&goals).contains(&goal) {
        return Err(Failure::usage(format!(
            "no goal named \"{goal}\" in the store"
        )));
    }
    // A file that cannot be read is no list: the path replaces it, as 0.3.2 did.
    let listed = recorded(&goals, &goal).ok().filter(GoalRepos::is_several);
    let (repo, kept) = match &listed {
        None => {
            let path = Path::new(given_path);
            let git = repository_at(path)?;
            holds_branches(&git, path, &goal, &started_slices(&goals, &goal)?)?;
            set_repo(&goals, &goal, &git)?
        }
        Some(repos) => (set_one(&goals, &goal, repos, given_path)?, None),
    };
    writeln!(
        out,
        "goal {goal}: repository {} at {}",
        repo.name,
        repo.path.display()
    )
    .ok();
    if let Some(kept) = kept {
        writeln!(out, "kept the old file at {}", kept.display()).ok();
    }
    Ok(())
}

fn started_slices(goals: &Goals, goal: &GoalName) -> Result<Vec<SliceName>, Failure> {
    Ok(unshipped_started(&read_logbook(goals, goal)?))
}

// The repository must hold the branch of each of these slices.
fn holds_branches(
    git: &Git,
    path: &Path,
    goal: &GoalName,
    slices: &[SliceName],
) -> Result<(), Failure> {
    let has = |branch: &str| {
        ["refs/heads", "refs/remotes/origin"].iter().any(|refs| {
            git.commit_of(OsStr::new(&format!("{refs}/{branch}")))
                .is_some()
        })
    };
    let lacking: Vec<String> = slices
        .iter()
        .map(|slice| slice_branch(goal, slice))
        .filter(|branch| !has(branch))
        .collect();
    if lacking.is_empty() {
        return Ok(());
    }
    Err(Failure::no(format!(
        "{} has no branch of the started slices of goal {goal} ({}): name the repository that holds them",
        path.display(),
        comma_list(&lacking)
    )))
}

// One entry of a goal over several, as <name>=<path>; every other one stays.
fn set_one(
    goals: &Goals,
    goal: &GoalName,
    repos: &GoalRepos,
    given: &OsStr,
) -> Result<GoalRepo, Failure> {
    let form = || {
        Failure::usage(format!(
            "goal \"{goal}\" is over several repositories ({}): shipit store repo <name>=<path> --goal {goal}",
            repos.names()
        ))
    };
    let (name, path) = given.to_str().and_then(repo_flag).ok_or_else(form)?;
    let name = name.to_string();
    repos
        .all()
        .find(|repo| repo.name == name)
        .ok_or_else(form)?;
    let git = repository_at(&path)?;
    let repo = GoalRepo {
        path: git.main_top()?,
        name,
    };
    let next = repos.with_path(&repo.name, &repo.path).ok_or_else(form)?;
    each_once(&next)?;
    let mut held = started_slices(goals, goal)?;
    if !held.is_empty() {
        let roadmap = load_goal(goals, goal)?;
        held.retain(|slice| {
            let named = match element_named(&roadmap, slice) {
                Some(Element::Slice(found)) => found.repo.as_ref(),
                Some(Element::Proof(_)) | None => None,
            };
            slice_repo(goal, repos, (slice, named), true).is_ok_and(|held| held.name == repo.name)
        });
    }
    holds_branches(&git, &path, goal, &held)?;
    set_repos(goals, goal, &next)?;
    Ok(repo)
}

// A copy goes to the repository of what it copies.
fn copy_git(
    stand: Stand,
    found: &RepoGoals,
    goal: &GoalName,
    shown: &Shown,
) -> Result<Git, Failure> {
    match (shown, found.several(goal)) {
        (Shown::Placed(place), Some(_)) => {
            let roadmap = load_goal(found.goals(), goal)?;
            slice_git(stand, found, (goal, &roadmap), place.slice())
        }
        (Shown::Goal | Shown::Roadmap | Shown::Placed(_), _) => goal_git(stand, found, goal),
    }
}

fn run_show(stand: Stand, args: &[OsString], out: &mut dyn Write) -> Result<(), Failure> {
    let [_verb, kind, flags @ ..] = args else {
        return Err(Failure::usage(USAGE));
    };
    let given = parse_flags(flags, true)?;
    let kind = kind.to_string_lossy();
    let shown =
        shown(&kind, given.slice.as_deref(), given.round.as_deref()).map_err(Failure::usage)?;
    let found = repo_goals(stand.git())?;
    let goal = given.goal;
    found.own_or_shared(&goal)?;
    let goals = found.goals();
    let named = |path: PathBuf| {
        path.file_name()
            .and_then(OsStr::to_str)
            .map(str::to_owned)
            .ok_or_else(|| Failure::usage(format!("{} has no file name", path.display())))
    };
    let (below_goal, copy_name) = match &shown {
        Shown::Goal => {
            let name = named(newest_goal(goals, &goal)?)?;
            (vec![name.clone()], name)
        }
        Shown::Roadmap => {
            let name = named(newest_roadmap(goals, &goal)?)?;
            (vec![name.clone()], name)
        }
        Shown::Placed(place) => (place.parts(), place.copy_name()),
    };
    let parts: Vec<String> = ["goals".to_owned(), goal.to_string()]
        .into_iter()
        .chain(below_goal)
        .collect();
    let text = read_store_text(goals, &parts)?;
    if given.copy {
        let at: Vec<String> = [
            ".shipit".to_owned(),
            "td".to_owned(),
            shown.folder_name(&goal),
            "store".to_owned(),
            copy_name,
        ]
        .into();
        let git = copy_git(stand, &found, &goal, &shown)?;
        let path = copy_text(git.top(), &at, &text)?;
        writeln!(out, "copied {}", path.display()).ok();
    } else {
        write!(out, "{text}").ok();
    }
    Ok(())
}

// The --repo values among the flags, and the other arguments.
fn take_repos(args: &[OsString]) -> Result<(Vec<OsString>, Vec<&str>), Failure> {
    let (verb_kind_draft, flags) = args.split_at(args.len().min(3));
    let mut kept = verb_kind_draft.to_vec();
    let mut repos = Vec::new();
    let mut rest = flags.iter();
    while let Some(flag) = rest.next() {
        if flag == OsStr::new("--repo") {
            repos.push(take_value("--repo", rest.next(), USAGE)?);
        } else {
            kept.push(flag.clone());
        }
    }
    Ok((kept, repos))
}

fn repo_list(values: &[&str]) -> Result<Vec<(RepoName, PathBuf)>, Failure> {
    let mut found: Vec<(RepoName, PathBuf)> = Vec::new();
    for text in values {
        let (name, path) = repo_flag(text).ok_or_else(|| {
            Failure::usage(format!(
                "--repo '{text}' is not <name>=<path>, the name in letters, digits, \"-\", \"_\" and \".\"; {USAGE}"
            ))
        })?;
        if found.iter().any(|(other, _)| *other == name) {
            return Err(Failure::usage(format!(
                "--repo {name} given twice; {USAGE}"
            )));
        }
        found.push((name, path));
    }
    if found.len() == 1 {
        return Err(Failure::usage(
            "--repo names each repository of a goal over several: give two or more, or none for a goal in one repository",
        ));
    }
    Ok(found)
}

fn run_put(
    stand: Stand,
    args: &[OsString],
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), Failure> {
    stand.gate()?;
    let (args, repos) = take_repos(args)?;
    let (kind, draft, given) = parse_put(&args)?;
    let kind = kind.to_string_lossy();
    let put =
        put_kind(&kind, given.slice.as_deref(), given.round.as_deref()).map_err(Failure::usage)?;
    if !repos.is_empty() && !matches!(put, PutKind::Owner(OwnerFile::Goal)) {
        return Err(Failure::usage(format!(
            "--repo is only for store put goal; {USAGE}"
        )));
    }
    let repos = repo_list(&repos)?;
    match put {
        PutKind::Owner(owned) => put_owned(stand, (owned, &repos), draft, &given.goal, (out, err)),
        PutKind::Placed(place) => put_placed(
            stand,
            (&*kind, draft.as_os_str()),
            (given.goal, place),
            (out, err),
        ),
    }
}

// The file is written first: a failed hash or append leaves a version that status then shows
// as not recorded, which is the truth.
fn put_owned(
    stand: Stand,
    (owned, repos): (OwnerFile, &[(RepoName, PathBuf)]),
    draft: &OsStr,
    goal: &GoalName,
    (out, err): (&mut dyn Write, &mut dyn Write),
) -> Result<(), Failure> {
    let found = repo_goals(stand.git())?;
    let goals = found.goals();
    let label = draft.to_string_lossy();
    let git = match owned {
        OwnerFile::Goal => stand.into_git(),
        OwnerFile::Roadmap => goal_git(stand, &found, goal)?,
    };
    let git = &git;
    let text = match owned {
        OwnerFile::Goal => {
            let text = read_text(Path::new(draft))?;
            goal_items(&text)
                .map_err(|why| Failure::no(format!("{label} is not a valid goal:\n  {why}")))?;
            let repo = Repo::of(&git.common_dir()?);
            if repos.is_empty() {
                claim(&found, &repo, goal)?;
            } else {
                claim_repos(&found, &repo, goal, &given_repos(&found, repos)?)?;
            }
            text
        }
        OwnerFile::Roadmap => {
            found.own_or_shared(goal)?;
            let name = goal.to_string();
            let (text, _verdict, warnings) = checked_text(
                Some(git),
                "roadmap",
                draft,
                &Goal::Stored(OsStr::new(&name)),
            )?;
            if roadmap_goal(&text).as_ref() != Some(goal) {
                return Err(Failure::no(format!(
                    "{label} names another goal than \"{goal}\": a roadmap is put under the goal it names"
                )));
            }
            warn(err, &warnings);
            text
        }
    };
    let newest = versions(goals, goal, owned).last().copied();
    let version = OwnerFile::next(newest);
    let parts = ["goals".to_owned(), goal.to_string(), owned.name(version)];
    let (Written::Stored(path) | Written::Replaced(path)) =
        put_text(goals, &parts, &text, Put::New)?;
    let hash = file_hash(git, &path)?;
    let stored = StoredVersion {
        kind: owned,
        version,
        hash,
    };
    let line = stored_line(&stored, &now_utc(), &tool())
        .map_err(|why| Failure::usage(format!("cannot write the logbook line: {why}")))?;
    append_logbook(goals, goal, &line)?;
    writeln!(out, "stored {}", path.display()).ok();
    Ok(())
}

// `shipit start` compares the files with that commit, so one that is not here could never be read.
fn refuse_unknown_commit(git: &Git, draft: &OsStr, text: &str) -> Result<(), Failure> {
    let label = draft.to_string_lossy();
    let plan = files_of(text)
        .map_err(|problems| Failure::no(format!("{label}: {}", problems.join("; "))))?;
    match plan {
        Some(PlanFiles { commit, .. }) if git.commit_of(OsStr::new(commit.as_str())).is_none() => {
            Err(Failure::no(format!(
                "{label}: the build plan was read at {commit}, which this repository does not have"
            )))
        }
        Some(_) | None => Ok(()),
    }
}

fn put_placed(
    stand: Stand,
    (kind, draft): (&str, &OsStr),
    (goal, place): (GoalName, Place),
    (out, err): (&mut dyn Write, &mut dyn Write),
) -> Result<(), Failure> {
    let found = repo_goals(stand.git())?;
    found.own(&goal)?;
    let goals = found.goals();
    let roadmap = load_goal(goals, &goal)?;
    let slice = place.slice();
    match element_named(&roadmap, slice) {
        Some(Element::Slice(_)) => {}
        Some(Element::Proof(_)) => {
            return Err(Failure::usage(format!(
                "{slice} is a proof step: it has no build plan or reviews"
            )));
        }
        None => {
            return Err(Failure::usage(format!(
                r#"no slice named "{slice}" in the roadmap of goal "{goal}""#
            )));
        }
    }
    let git = slice_git(stand, &found, (&goal, &roadmap), slice)?;
    let (text, _verdict) = valid_text(Some(&git), kind, draft, &Goal::Nothing)?;
    match &place {
        Place::BuildPlan(_) => refuse_unknown_commit(&git, draft, &text)?,
        Place::PlanReview(_) | Place::Review { .. } => {}
    }
    let parts: Vec<String> = ["goals".to_owned(), goal.to_string()]
        .into_iter()
        .chain(place.parts())
        .collect();
    let path = store_file(goals, &parts);
    let how = if place.replaceable() && exists(&path) {
        let site = site_of(git, err)?;
        let loaded = found.with_repos(vec![(goal.clone(), roadmap)]);
        let judged = judge_goals(&Sites::one(&site), goals, &loaded)?;
        let started = judged
            .iter()
            .flat_map(|view| view.views.iter())
            .any(|view| view.name == *slice && (view.started || view.state == State::Shipped));
        if started {
            return Err(Failure::no(format!(
                "{} exists and the slice {slice} is started: a changed build plan or plan review is then the lead's copy by hand (docs/store.md)",
                path.display()
            )));
        }
        Put::Replace
    } else {
        Put::New
    };
    match put_text(goals, &parts, &text, how)? {
        Written::Stored(path) => writeln!(out, "stored {}", path.display()).ok(),
        Written::Replaced(path) => writeln!(out, "replaced {}", path.display()).ok(),
    };
    Ok(())
}
