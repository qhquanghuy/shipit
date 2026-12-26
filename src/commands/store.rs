use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::commands::setup::load_setup_table;
use crate::commands::status::judge_goals;
use crate::commands::validate::{Goal, valid_text};
use crate::edge::clock::now_utc;
use crate::edge::files::read_text;
use crate::edge::git::Git;
use crate::edge::goal_file::newest_goal;
use crate::edge::goal_place::{claim, repo_goals, set_repo, user_goals};
use crate::edge::places::Repo;
use crate::edge::private_map::{map_label, read_map_bytes, write_map};
use crate::edge::private_stop::goal_logs;
use crate::edge::records::{
    Put, Written, append_logbook, copy_text, exists, goal_names, load_goal, newest_roadmap,
    put_text, read_logbook, read_store_text, store_file,
};
use crate::edge::setup_file::{
    append_change, chosen, committed_label, keep_unwritten, private_hash, private_in_use,
    read_record, replace_private, unreadable_record,
};
use crate::edge::slice_git::{branch_tip, file_hash, load_policy};
use crate::edge::store::versions;
use crate::pure::baseline::setup_changes;
use crate::pure::branch::slice_branch;
use crate::pure::coverage_map::parse_map_file;
use crate::pure::failure::Failure;
use crate::pure::flags::{goal_flag, once, unknown_argument};
use crate::pure::goal::{GoalName, goal_items};
use crate::pure::goal_pick::element_named;
use crate::pure::goal_repo::unshipped_started;
use crate::pure::logbook::{Entry, StoredVersion, stored_line};
use crate::pure::messages::{NOT_TOML, NOT_UTF8, say};
use crate::pure::private_stop::running;
use crate::pure::review::tool;
use crate::pure::roadmap::{Element, SliceName};
use crate::pure::rules::invalid;
use crate::pure::setup::{HEAD, Setup, read_setup, toml_table};
use crate::pure::setup_record::{ChangedBy, RecordedChange, fields_text};
use crate::pure::setup_source::{PRIVATE_LABEL, SetupSource};
use crate::pure::state::State;
use crate::pure::store_path::{OwnerFile, Place, PutKind, Shown, put_kind, roadmap_goal, shown};
use crate::pure::text::comma_list;

pub(crate) const HIDDEN: bool = false;
pub(crate) const NEEDS_SETUP: bool = true;
pub(crate) const USAGE: &str = "usage: shipit store put setup <draft> | shipit store put goal|roadmap <draft> --goal <name> | shipit store put <kind> <draft> --goal <name> --slice <name> [--round <n>] | shipit store show <kind> --goal <name> [--slice <name>] [--round <n>] [--copy] | shipit store repo <path> --goal <name>";
pub(crate) const SUMMARY: &str = "Puts a checked build plan, plan review or review into the store at the place docs/store.md names. A build plan and its plan review are replaced only while the slice is not started; a review is never replaced; a link on the way is refused. A goal or roadmap version is put as the next version and recorded in the goal's logbook; shipit store show prints a goal, roadmap, build plan, plan review or review from the store, or with --copy puts a copy in the drafts folder, from any working copy; shipit store repo sets the repository of a goal, from any folder, once it holds the branches of the goal's started slices. shipit store put setup checks a draft and writes it as the private setup, and records the change, which shipit setup --changes lists. With a private setup, shipit store show coverage-map and shipit store put coverage-map read and write the slice's done-when map in the git folder.";
pub(crate) const EXITS: [&str; 4] = [
    "stored, shown or copied",
    "refused: the draft is not valid, a roadmap of another goal, its place in the store is taken, the file to show is not in the store, a slice that has not started, or the setup in use is not private",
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
            put_map(&Git::find()?, args.get(2..).unwrap_or_default(), out)
        }
        (Some("show"), Some("coverage-map")) => {
            show_map(&Git::find()?, args.get(2..).unwrap_or_default(), out)
        }
        (Some("repo"), _) => run_repo(args, out),
        (Some("show"), _) => run_show(&Git::find()?, args, out),
        (Some(_) | None, _) => run_put(&Git::find()?, args, out, err),
    }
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
    let during = running(&goal_logs(git)?.logs, |goal, slice| {
        branch_tip(git, &slice_branch(goal, slice)).is_some()
    });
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

// The goal and slice of a coverage map, and whether to copy; a committed setup is refused: its
// maps are committed files.
fn map_target(
    git: &Git,
    flags: &[OsString],
    with_copy: bool,
) -> Result<(GoalName, SliceName, bool), Failure> {
    let given = parse_flags(flags, with_copy)?;
    let (Some(slice), None) = (&given.slice, &given.round) else {
        return Err(Failure::usage(format!(
            "coverage-map needs --goal and --slice, and takes no --round; {USAGE}"
        )));
    };
    let goal = given.goal;
    let slice = SliceName::parse(slice).ok_or_else(|| {
        Failure::usage(format!(
            r#"no slice named "{slice}" in the roadmap of goal "{goal}""#
        ))
    })?;
    match chosen(git)? {
        SetupSource::Private => Ok((goal, slice, given.copy)),
        SetupSource::Committed => Err(Failure::no(format!(
            "the setup is committed: the coverage map of {goal}/{slice} is .shipit/coverage/{goal}/{slice}.toml in the slice's commits"
        ))),
    }
}

// A shipped slice's map is still put until the goal is completed: that names the tests a fold
// asks for. Every refusal is decided before the write.
fn put_map(git: &Git, args: &[OsString], out: &mut dyn Write) -> Result<(), Failure> {
    let [draft, flags @ ..] = args else {
        return Err(Failure::usage(USAGE));
    };
    let (goal, slice, _copy) = map_target(git, flags, false)?;
    let found = repo_goals(git)?;
    found.own(&goal)?;
    let goals = found.goals();
    let roadmap = load_goal(goals, &goal)?;
    let started = matches!(element_named(&roadmap, &slice), Some(Element::Slice(_)))
        && read_logbook(goals, &goal)?
            .iter()
            .any(|logged| logged.slice == slice && matches!(logged.entry, Entry::Started { .. }));
    if !started {
        return Err(Failure::no(format!(
            "{goal}/{slice} is not a started slice: store put coverage-map writes nothing"
        )));
    }
    let label = draft.to_string_lossy();
    let text = read_text(Path::new(draft))?;
    let table = toml_table(text.as_bytes())
        .map_err(|why| Failure::no(say(NOT_TOML, &[("file", &label), ("why", &why)])))?;
    parse_map_file(&table).map_err(|problems| Failure::no(invalid(&label, &problems)))?;
    if read_map_bytes(git, &goal, &slice)?.as_deref() == Some(text.as_bytes()) {
        writeln!(
            out,
            "the coverage map of {goal}/{slice} already holds this map: nothing written"
        )
        .ok();
        return Ok(());
    }
    write_map(git, &goal, &slice, &text)?;
    writeln!(out, "wrote the coverage map of {goal}/{slice} (private)").ok();
    Ok(())
}

fn show_map(git: &Git, flags: &[OsString], out: &mut dyn Write) -> Result<(), Failure> {
    let (goal, slice, copy) = map_target(git, flags, true)?;
    repo_goals(git)?.own(&goal)?;
    let label = map_label(&goal, &slice);
    let bytes = read_map_bytes(git, &goal, &slice)?
        .ok_or_else(|| Failure::no(format!("no coverage map of {goal}/{slice} at {label}")))?;
    let text = String::from_utf8(bytes)
        .map_err(|_why| Failure::usage(say(NOT_UTF8, &[("path", &label)])))?;
    if copy {
        let at: Vec<String> = [
            ".shipit".to_owned(),
            "td".to_owned(),
            slice.to_string(),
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
    let [_verb, path, flags @ ..] = args else {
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
    let path = Path::new(path);
    let git = Git::at(path)
        .map_err(|_why| Failure::usage(format!("{} is not a git repository", path.display())))?;
    let has = |branch: &str| {
        ["refs/heads", "refs/remotes/origin"].iter().any(|refs| {
            git.commit_of(OsStr::new(&format!("{refs}/{branch}")))
                .is_some()
        })
    };
    let lacking: Vec<String> = unshipped_started(&read_logbook(&goals, &goal)?)
        .iter()
        .map(|slice| slice_branch(&goal, slice))
        .filter(|branch| !has(branch))
        .collect();
    if !lacking.is_empty() {
        return Err(Failure::no(format!(
            "{} has no branch of the started slices of goal {goal} ({}): name the repository that holds them",
            path.display(),
            comma_list(&lacking)
        )));
    }
    let repo = set_repo(&goals, &goal, &git)?;
    writeln!(
        out,
        "goal {goal}: repository {} at {}",
        repo.name,
        repo.path.display()
    )
    .ok();
    Ok(())
}

fn run_show(git: &Git, args: &[OsString], out: &mut dyn Write) -> Result<(), Failure> {
    let [_verb, kind, flags @ ..] = args else {
        return Err(Failure::usage(USAGE));
    };
    let given = parse_flags(flags, true)?;
    let kind = kind.to_string_lossy();
    let shown =
        shown(&kind, given.slice.as_deref(), given.round.as_deref()).map_err(Failure::usage)?;
    let found = repo_goals(git)?;
    let goal = given.goal;
    found.own(&goal)?;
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
        let path = copy_text(git.top(), &at, &text)?;
        writeln!(out, "copied {}", path.display()).ok();
    } else {
        write!(out, "{text}").ok();
    }
    Ok(())
}

fn run_put(
    git: &Git,
    args: &[OsString],
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), Failure> {
    let (setup, _table) = load_setup_table(git, OsStr::new(HEAD))?;
    let (kind, draft, given) = parse_put(args)?;
    let kind = kind.to_string_lossy();
    match put_kind(&kind, given.slice.as_deref(), given.round.as_deref()).map_err(Failure::usage)? {
        PutKind::Owner(owned) => put_owned(git, owned, draft, &given.goal, out),
        PutKind::Placed(place) => put_placed(
            git,
            setup,
            (&*kind, draft.as_os_str()),
            (given.goal, place),
            (out, err),
        ),
    }
}

// The file is written first: a failed hash or append leaves a version that status then shows
// as not recorded, which is the truth.
fn put_owned(
    git: &Git,
    owned: OwnerFile,
    draft: &OsStr,
    goal: &GoalName,
    out: &mut dyn Write,
) -> Result<(), Failure> {
    let found = repo_goals(git)?;
    let goals = found.goals();
    let label = draft.to_string_lossy();
    let text = match owned {
        OwnerFile::Goal => {
            let text = read_text(Path::new(draft))?;
            goal_items(&text)
                .map_err(|why| Failure::no(format!("{label} is not a valid goal:\n  {why}")))?;
            claim(&found, &Repo::of(&git.common_dir()?), goal)?;
            text
        }
        OwnerFile::Roadmap => {
            found.own(goal)?;
            let name = goal.to_string();
            let (text, _verdict) =
                valid_text(git, "roadmap", draft, &Goal::Stored(OsStr::new(&name)))?;
            if roadmap_goal(&text).as_ref() != Some(goal) {
                return Err(Failure::no(format!(
                    "{label} names another goal than \"{goal}\": a roadmap is put under the goal it names"
                )));
            }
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

fn put_placed(
    git: &Git,
    setup: Setup,
    (kind, draft): (&str, &OsStr),
    (goal, place): (GoalName, Place),
    (out, err): (&mut dyn Write, &mut dyn Write),
) -> Result<(), Failure> {
    let repo = Repo::of(&git.common_dir()?);
    let found = repo_goals(git)?;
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
    let (text, _verdict) = valid_text(git, kind, draft, &Goal::Nothing)?;
    let parts: Vec<String> = ["goals".to_owned(), goal.to_string()]
        .into_iter()
        .chain(place.parts())
        .collect();
    let path = store_file(goals, &parts);
    let how = if place.replaceable() && exists(&path) {
        let (policy, base_ref) = load_policy(git, setup, err)?;
        let loaded = [(goal.clone(), roadmap)];
        let judged = judge_goals(git, (goals, &repo), (&policy, &base_ref), &loaded)?;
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
