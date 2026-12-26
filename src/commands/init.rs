use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::commands::check::base_argument;
use crate::commands::setup::load_setup_table;
use crate::edge::files::read_text;
use crate::edge::git::Git;
use crate::edge::machine::probe;
use crate::edge::private_stop::{
    GoalLogs, apply_undo, bring_back, delete_stopped, goal_logs, old_names, put_notes_away,
    read_record, recorded_file, remove_empty, remove_work_folders, stopped_base, stopped_dir,
    work_folders,
};
use crate::edge::projectfiles::{
    config_names, inside_project, is_executable, is_link, path_exists,
};
use crate::edge::records::write_text_atomic;
use crate::edge::setup_file::{chosen, committed_label, private_file, private_record_file};
use crate::edge::slice_git::branch_tip;
use crate::edge::store::write_json_atomic;
use crate::edge::write::{append_block, append_line, write_new};
use crate::pure::base::BranchName;
use crate::pure::branch::slice_branch;
use crate::pure::failure::Failure;
use crate::pure::goal::GoalName;
use crate::pure::hooks::{
    GitHook, HookFacts, HookFile, HookStep, Manager, ManagerFacts, Texts, changes_a_project_file,
    follow_up, hook_plan, hooks_file, is_lefthook_local, manager, merge_steps,
};
use crate::pure::init::{
    Adoption, CI_FILE, CI_KEY, HookMode, InitFacts, PACK_KEY, SETTINGS_FILE, Settings,
    SettingsFile, Start, TestCommand, choose_base, ci_job, embedded, hook_keys, init_plan,
    next_lines, permission_list, permission_rules, starting_setup, test_check, test_command,
    test_rule, tools_line,
};
use crate::pure::private_init::{
    AGENT_WORKTREES, HookAdded, PrivateFacts, PrivateRecord, SETTINGS_LOCAL, SettingsState,
    SettingsStep, exclude_lines, needed_excludes, private_exists, private_hook, private_plan,
    private_record, settings_step,
};
use crate::pure::private_stop::{
    EXCLUDE_LABEL, FileUndo, NOT_IN_USE, STOPPED_THERE, Stop, StopPlan, Undo, exclude_part,
    exclude_undo, held_refusal, hook_file_undo, hook_part, not_main, running, settings_part,
    settings_undo, stop_lines, stop_refusal, unreadable_record, unreadable_stopped_record,
};
use crate::pure::roadmap::SliceName;
use crate::pure::rules::invalid;
use crate::pure::setup::{HEAD, SETUP_PATH, parse_setup, toml_table};
use crate::pure::setup_source::{PRIVATE_LABEL, SetupSource};

pub(crate) const HIDDEN: bool = false;
pub(crate) const NEEDS_SETUP: bool = false;
pub(crate) const USAGE: &str = "usage: shipit init [--base <branch>] [--no-hook | --hook-only] [--no-recheck] [--test <command>] | shipit init --private [--base <branch>] [--test <command>] | shipit init --private --restore | shipit init --private --fresh [--base <branch>] [--test <command>] | shipit init --private --remove [--confirm | --delete] | shipit init --ci-job [--base <branch>]";
pub(crate) const SUMMARY: &str = "Writes the starting setup and the permission list (.claude/settings.json) and adds the pre-push and pre-commit hooks without ever overwriting a file; --ci-job writes the CI job and reads the setup's base when --base is not given; --no-recheck writes gate.recheck = false and offers no CI job; --test <command> writes the check as shipit coverage -- <command>; --private writes the setup to .git/shipit/setup.toml and changes no tracked file.";
pub(crate) const EXITS: [&str; 4] = [
    "written, or printed what to add",
    "a file exists that init never overwrites, a committed setup refuses --private, a private setup refuses the other modes, or stopping is refused",
    "usage error, or the base cannot be told",
    "",
];

const SETUP_EXISTS: &str = "a setup file already exists; init never overwrites it (in a new clone, run shipit init --hook-only)";
const TOOLS: [&str; 6] = ["git", "bash", "gh", "jq", "rg", "nix"];
// Slice private-to-team gives plain init its move to the team setup.
const PRIVATE_PLAIN: &str =
    "this project's setup is private, and shipit init without --private cannot change it yet";
const PRIVATE_CI: &str = "this project's setup is private, and a private setup is never rechecked in CI: init --ci-job writes nothing";
const STOPPED_HERE: &str = "ShipIt was stopped here and its notes are in .git/shipit-stopped: shipit init --private --restore brings them back, shipit init --private --fresh deletes them; init --private writes nothing";
const NOTHING_TO_BRING_BACK: &str = "nothing to bring back: .git/shipit-stopped is missing";
const NO_STOPPED_SETUP: &str =
    ".git/shipit-stopped holds no setup.toml: use shipit init --private --fresh";
const NOTES_THERE: &str =
    ".git/shipit is already there, and --restore never overwrites it: move it away first";
const PARENT_LINE: &str = "a session started in a parent folder reads only that folder's settings: add these rules to its permissions.allow (docs/claude-code.md):";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Private {
    Init,
    Restore,
    Fresh,
    Remove(Stop),
}

#[derive(Debug, PartialEq, Eq)]
struct Init {
    base: Option<BranchName>,
    mode: HookMode,
    ci_job: bool,
    recheck: bool,
    test: Option<TestCommand>,
    private: Option<Private>,
}

fn parse_args(args: &[OsString]) -> Result<Init, Failure> {
    let mut base: Option<BranchName> = None;
    let (mut no_hook, mut hook_only, mut ci_job, mut no_recheck) = (false, false, false, false);
    let mut private = false;
    let (mut remove, mut confirm, mut delete, mut restore, mut fresh) =
        (false, false, false, false, false);
    let mut test: Option<TestCommand> = None;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        if arg == "--base" {
            if base.replace(base_argument(rest.next(), USAGE)?).is_some() {
                return Err(Failure::usage(format!("--base given twice; {USAGE}")));
            }
        } else if arg == "--test" {
            let command = rest
                .next()
                .and_then(|text| text.to_str())
                .and_then(TestCommand::parse)
                .ok_or_else(|| {
                    Failure::usage(format!(
                        "--test needs a command: one line of text with no control character; {USAGE}"
                    ))
                })?;
            if test.replace(command).is_some() {
                return Err(Failure::usage(format!("--test given twice; {USAGE}")));
            }
        } else if arg == "--no-hook" {
            no_hook = true;
        } else if arg == "--hook-only" {
            hook_only = true;
        } else if arg == "--ci-job" {
            ci_job = true;
        } else if arg == "--no-recheck" {
            no_recheck = true;
        } else if arg == "--private" {
            private = true;
        } else if arg == "--remove" {
            remove = true;
        } else if arg == "--confirm" {
            confirm = true;
        } else if arg == "--delete" {
            delete = true;
        } else if arg == "--restore" {
            restore = true;
        } else if arg == "--fresh" {
            fresh = true;
        } else {
            return Err(Failure::usage(format!(
                "unknown argument '{}'; {USAGE}",
                arg.to_string_lossy()
            )));
        }
    }
    if private && (no_hook || hook_only || ci_job || no_recheck) {
        return Err(Failure::usage(format!(
            "--private takes only --base and --test; {USAGE}"
        )));
    }
    let private = private_mode(private, (remove, confirm, delete), (restore, fresh), {
        base.is_some() || test.is_some()
    })?;
    if no_hook && hook_only {
        return Err(Failure::usage(format!(
            "--no-hook and --hook-only cannot be given together; {USAGE}"
        )));
    }
    if ci_job && (no_hook || hook_only) {
        return Err(Failure::usage(format!(
            "--ci-job cannot be given with --no-hook or --hook-only; {USAGE}"
        )));
    }
    if no_recheck && (hook_only || ci_job) {
        return Err(Failure::usage(format!(
            "--no-recheck cannot be given with --hook-only or --ci-job; {USAGE}"
        )));
    }
    if test.is_some() && (hook_only || ci_job) {
        return Err(Failure::usage(format!(
            "--test cannot be given with --hook-only or --ci-job; {USAGE}"
        )));
    }
    let mode = if no_hook {
        HookMode::NoHook
    } else if hook_only {
        HookMode::HookOnly
    } else {
        HookMode::Full
    };
    Ok(Init {
        base,
        mode,
        ci_job,
        recheck: !no_recheck,
        test,
        private,
    })
}

// The flags of a stop and a later start; `--base` and `--test` are `given`.
fn private_mode(
    private: bool,
    (remove, confirm, delete): (bool, bool, bool),
    (restore, fresh): (bool, bool),
    given: bool,
) -> Result<Option<Private>, Failure> {
    let refuse = |message: String| Err(Failure::usage(message));
    if (remove || restore || fresh) && !private {
        return refuse(format!(
            "--remove, --restore and --fresh need --private; {USAGE}"
        ));
    }
    if (confirm || delete) && !remove {
        return refuse(format!("--confirm and --delete need --remove; {USAGE}"));
    }
    if confirm && delete {
        return refuse(format!(
            "--confirm and --delete cannot be given together; {USAGE}"
        ));
    }
    if remove && (given || restore || fresh) {
        return refuse(format!(
            "--remove takes only --confirm or --delete; {USAGE}"
        ));
    }
    if restore && fresh {
        return refuse(format!(
            "--restore and --fresh cannot be given together; {USAGE}"
        ));
    }
    if restore && given {
        return refuse(format!("--restore takes no other flag; {USAGE}"));
    }
    let stop = if confirm {
        Stop::Confirm
    } else if delete {
        Stop::Delete
    } else {
        Stop::Show
    };
    Ok(private.then_some(if remove {
        Private::Remove(stop)
    } else if restore {
        Private::Restore
    } else if fresh {
        Private::Fresh
    } else {
        Private::Init
    }))
}

fn git_text(git: &Git, args: &[&str]) -> Option<String> {
    let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
    let bytes = git.output(&args).ok()?;
    Some(
        String::from_utf8_lossy(&bytes)
            .trim_end_matches('\n')
            .to_owned(),
    )
}

fn embedded_file(key: &str) -> Result<&'static str, Failure> {
    embedded(key).ok_or_else(|| Failure::usage(format!("the embedded file {key} is missing")))
}

fn write_ci_job(git: &Git, base: Option<BranchName>, out: &mut dyn Write) -> Result<(), Failure> {
    let base = match base {
        Some(base) => base,
        None => load_setup_table(git, OsStr::new(HEAD))?.0.gate.base,
    };
    let text = ci_job(embedded_file(CI_KEY)?, &base);
    let exists = format!("{CI_FILE} already exists; init never overwrites it");
    write_new(&git.top().join(CI_FILE), &text, false, &exists)?;
    writeln!(out, "wrote {CI_FILE}").ok();
    Ok(())
}

fn base_of(git: &Git, given: Option<BranchName>, born: bool) -> Result<BranchName, Failure> {
    let origin_head = git_text(
        git,
        &[
            "symbolic-ref",
            "--short",
            "--quiet",
            "refs/remotes/origin/HEAD",
        ],
    );
    let locals: Vec<String> = git_text(
        git,
        &["for-each-ref", "--format=%(refname:short)", "refs/heads"],
    )
    .map(|text| text.lines().map(str::to_owned).collect())
    .unwrap_or_default();
    let unborn = if born {
        None
    } else {
        git_text(git, &["symbolic-ref", "--short", "--quiet", HEAD])
    };
    choose_base(given, origin_head.as_deref(), &locals, unborn.as_deref()).ok_or_else(|| {
        Failure::usage("cannot tell the base branch; run shipit init --base <branch>")
    })
}

fn start_of(git: &Git, base: &BranchName, born: bool) -> Start {
    if !born {
        return Start::NoCommits;
    }
    let origin = format!("refs/remotes/origin/{base}");
    if git.commit_of(OsStr::new(&origin)).is_some() {
        Start::Pushed
    } else {
        Start::NoOrigin
    }
}

fn checked_setup(base: &BranchName, check: Option<&str>, recheck: bool) -> Result<String, Failure> {
    let text = starting_setup(base, embedded_file(PACK_KEY)?, check, recheck);
    let table = toml_table(text.as_bytes())
        .map_err(|why| Failure::usage(format!("the starting setup is not TOML: {why}")))?;
    parse_setup(&table)
        .map_err(|problems| Failure::usage(invalid("the starting setup", &problems)))?;
    Ok(text)
}

// An existing file is kept, a link counts. A `.claude` whose real place is outside the project gets
// nothing: the write would land elsewhere.
fn settings_file(git: &Git) -> SettingsFile {
    let claude = git.top().join(".claude");
    if path_exists(&git.top().join(SETTINGS_FILE)) {
        SettingsFile::Exists
    } else if path_exists(&claude) && !inside_project(&claude, &[git.top()]) {
        SettingsFile::LeadsOutside
    } else {
        SettingsFile::Missing
    }
}

fn git_succeeds(git: &Git, args: &[&str]) -> bool {
    let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
    git.output(&args).is_ok()
}

// A file that is there and cannot be read is not a missing one: nothing is planned to replace it.
// A hook git runs directly needs its executable bit (`must_run`).
fn read_hook(path: &Path, must_run: bool) -> HookFile {
    match read_text(path) {
        Ok(text) if must_run && !is_executable(path) => HookFile::NotExecutable(text),
        Ok(text) => HookFile::Present(text),
        Err(_why) if path_exists(path) => HookFile::Unreadable,
        Err(_why) => HookFile::Missing,
    }
}

fn hook_facts<'a>(git: &Git, roots: &[&Path], file: &'a str) -> HookFacts<'a> {
    let path = Path::new(file);
    HookFacts {
        file,
        inside_project: inside_project(path, roots),
        tracked: git_succeeds(git, &["ls-files", "--error-unmatch", "--", file]),
        hook: read_hook(path, true),
    }
}

// Every fact is read here, before the first file is written.
fn plan_hook(git: &Git, hook: GitHook) -> Result<(Manager, HookStep), Failure> {
    let common = git.common_dir()?;
    let roots = [git.top(), common.as_path()];
    let name = hook.name();
    let plain_file = git_text(
        git,
        &[
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            &format!("hooks/{name}"),
        ],
    )
    .ok_or_else(|| Failure::usage(format!("cannot find the {name} hook of this repository")))?;
    let hooks_file_path = git_text(git, &["config", "--type=path", "--get", "core.hooksPath"])
        .filter(|value| !value.is_empty())
        .map(|value| {
            git.top()
                .join(hooks_file(&value, hook))
                .to_string_lossy()
                .into_owned()
        });
    let top_files = config_names(git.top());
    let locals: Vec<(String, HookFile)> = top_files
        .iter()
        .filter(|name| is_lefthook_local(name))
        .map(|name| {
            let hook = read_hook(&git.top().join(name), false);
            (name.clone(), hook)
        })
        .collect();
    let ignored: Vec<String> = ["lefthook-local.yml", ".lefthook-local.yml"]
        .iter()
        .filter(|name| git_succeeds(git, &["check-ignore", "--quiet", "--", name]))
        .map(|name| (*name).to_owned())
        .collect();
    let found = manager(&ManagerFacts {
        hooks_path: hooks_file_path
            .as_deref()
            .map(|file| hook_facts(git, &roots, file)),
        plain: hook_facts(git, &roots, &plain_file),
        top_files: &top_files,
        lefthook_locals: &locals,
        ignored: &ignored,
    });
    let [hook_key, lefthook_key, pre_commit_key] = hook_keys(hook);
    let texts = Texts {
        hook: embedded_file(hook_key)?,
        lefthook: embedded_file(lefthook_key)?,
        pre_commit: embedded_file(pre_commit_key)?,
    };
    let step = hook_plan(hook, &found, &texts);
    Ok((found, step))
}

fn print_text(hook: GitHook, path: &str, reason: &str, text: &str, out: &mut dyn Write) {
    if text.contains('\n') {
        writeln!(out, "not added to {path} ({reason}); add it yourself:").ok();
        for line in text.lines() {
            writeln!(out, "  {line}").ok();
        }
    } else if hook == GitHook::Push {
        writeln!(
            out,
            "not added to {path} ({reason}); add this line yourself, before anything reads git's input: {text}"
        )
        .ok();
    } else {
        writeln!(
            out,
            "not added to {path} ({reason}); add this line yourself: {text}"
        )
        .ok();
    }
}

fn apply_hook(
    git: &Git,
    hook: GitHook,
    found: &Manager,
    step: &HookStep,
    out: &mut dyn Write,
) -> Result<(), Failure> {
    let executable = matches!(found, Manager::HooksPath { .. } | Manager::Plain { .. });
    let name = hook.name();
    match step {
        HookStep::Write { path, text } => {
            let exists = format!(
                "a {name} hook already exists at {path} and could not be read; init never overwrites it"
            );
            write_new(&git.top().join(path), text, executable, &exists)?;
            writeln!(out, "wrote {path}").ok();
        }
        HookStep::Append { path, line } if line.contains('\n') => {
            append_block(&git.top().join(path), line)?;
            writeln!(out, "added the {name} entry to {path}").ok();
        }
        HookStep::Append { path, line } => {
            if append_line(&git.top().join(path), line)? {
                writeln!(out, "added to {path}: {line}").ok();
            } else {
                writeln!(out, "{}", hook.already_installed_text()).ok();
            }
        }
        HookStep::Print { path, reason, text } => print_text(hook, path, reason, text, out),
        HookStep::Nothing(text) => {
            writeln!(out, "{text}").ok();
        }
    }
    Ok(())
}

// Both hooks are planned before the first write. A lefthook-local file is one write for both, so
// the steps are paired with the hooks in order: a merged write is told as the push hook's.
fn apply_hooks(
    git: &Git,
    (push_manager, push_step): (Manager, HookStep),
    (commit_manager, commit_step): (Manager, HookStep),
    out: &mut dyn Write,
) -> Result<(), Failure> {
    let mut told: Vec<String> = Vec::new();
    let hooks = [
        (GitHook::Push, push_manager),
        (GitHook::Commit, commit_manager),
    ];
    for (step, (hook, found)) in merge_steps(push_step, commit_step).iter().zip(&hooks) {
        apply_hook(git, *hook, found, step, out)?;
        for line in follow_up(found, step) {
            if !told.contains(&line) {
                writeln!(out, "{line}").ok();
                told.push(line);
            }
        }
    }
    Ok(())
}

fn tracked(git: &Git, file: &str) -> bool {
    git_succeeds(git, &["ls-files", "--error-unmatch", "--", file])
}

fn settings_state(git: &Git, tracked: bool) -> SettingsState {
    let path = git.top().join(SETTINGS_LOCAL);
    let claude = git.top().join(".claude");
    if tracked {
        SettingsState::Tracked
    } else if path_exists(&claude) && !inside_project(&claude, &[git.top()]) {
        SettingsState::LeadsOutside
    } else if is_link(&claude) || is_link(&path) {
        // Git does not look through a link: the file behind it may be tracked, or shown under
        // another name, and a rename over the file's own link would drop the link.
        SettingsState::Linked
    } else if path_exists(&path) {
        // Text that cannot be read is no JSON object, so it is printed, never replaced.
        SettingsState::Untracked(read_text(&path).unwrap_or_default())
    } else {
        SettingsState::Missing
    }
}

fn private_hook_of(
    git: &Git,
    hook: GitHook,
) -> Result<(Manager, HookStep, Option<String>), Failure> {
    let (found, step) = plan_hook(git, hook)?;
    let local_tracked = if let Manager::Lefthook {
        local: Some((name, _hook)),
        ..
    } = &found
    {
        tracked(git, name)
    } else {
        false
    };
    Ok(private_hook(found, step, local_tracked))
}

fn apply_settings(
    git: &Git,
    step: &SettingsStep,
    rules: &[String],
    out: &mut dyn Write,
) -> Result<(), Failure> {
    let path = git.top().join(SETTINGS_LOCAL);
    match step {
        SettingsStep::Write { text, .. } => {
            let exists = format!("{SETTINGS_LOCAL} already exists; init never overwrites it");
            write_new(&path, text, false, &exists)?;
            writeln!(out, "wrote {SETTINGS_LOCAL}").ok();
        }
        SettingsStep::Merge { text, added } if !added.is_empty() => {
            write_text_atomic(&path, text)?;
            writeln!(out, "added {} rules to {SETTINGS_LOCAL}", added.len()).ok();
        }
        SettingsStep::Merge { .. } => {}
        SettingsStep::Print { reason, .. } => {
            writeln!(
                out,
                "not added to {SETTINGS_LOCAL} ({reason}); add these rules to permissions.allow yourself:"
            )
            .ok();
        }
    }
    // The rules are listed once, under both lines when the file got none of them.
    writeln!(out, "{PARENT_LINE}").ok();
    for rule in rules {
        writeln!(out, "  {rule}").ok();
    }
    Ok(())
}

fn exclude_path(git: &Git) -> Result<PathBuf, Failure> {
    git_text(
        git,
        &[
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "info/exclude",
        ],
    )
    .map(PathBuf::from)
    .ok_or_else(|| Failure::usage("cannot find the exclude file of this repository"))
}

// What a first `init --private` adds beside the setup, planned before the first write.
struct PrivateSteps {
    settings: SettingsStep,
    push: (Manager, HookStep),
    commit: (Manager, HookStep),
    exclude_path: PathBuf,
    excludes: Vec<String>,
}

fn private_steps(git: &Git, rules: &[String]) -> Result<PrivateSteps, Failure> {
    let settings_tracked = tracked(git, SETTINGS_LOCAL);
    let settings = settings_step(&settings_state(git, settings_tracked), rules);
    let (push_manager, push_step, push_exclude) = private_hook_of(git, GitHook::Push)?;
    let (commit_manager, commit_step, commit_exclude) = private_hook_of(git, GitHook::Commit)?;
    let exclude_path = exclude_path(git)?;
    let needed = needed_excludes(settings_tracked, &[push_exclude, commit_exclude]);
    let excludes = exclude_lines(&read_text(&exclude_path).unwrap_or_default(), &needed);
    Ok(PrivateSteps {
        settings,
        push: (push_manager, push_step),
        commit: (commit_manager, commit_step),
        exclude_path,
        excludes,
    })
}

// `kept`: entries of an earlier record, named before what this run adds.
fn write_record(git: &Git, steps: &PrivateSteps, kept: Vec<HookAdded>) -> Result<(), Failure> {
    let hooks = merge_steps(steps.push.1.clone(), steps.commit.1.clone());
    let record = private_record(&steps.settings, &hooks, &steps.excludes);
    write_json_atomic(
        &private_record_file(git)?,
        &PrivateRecord {
            hooks: kept.into_iter().chain(record.hooks).collect(),
            ..record
        },
    )
}

fn apply_private_steps(
    git: &Git,
    steps: PrivateSteps,
    rules: &[String],
    out: &mut dyn Write,
) -> Result<(), Failure> {
    apply_settings(git, &steps.settings, rules, out)?;
    apply_hooks(git, steps.push, steps.commit, out)?;
    for line in &steps.excludes {
        if append_line(&steps.exclude_path, line)? {
            writeln!(out, "added to {EXCLUDE_LABEL}: {line}").ok();
        }
    }
    Ok(())
}

// Every fact is read and the record written before anything in the project changes; --fresh
// deletes the notes of an earlier stop only then.
fn run_private(git: &Git, init: &Init, fresh: bool, out: &mut dyn Write) -> Result<(), Failure> {
    let stopped = path_exists(&stopped_dir(git)?);
    if stopped && !fresh {
        return Err(Failure::no(STOPPED_HERE));
    }
    let born = git.commit_of(OsStr::new(HEAD)).is_some();
    let base = base_of(git, init.base.clone(), born)?;
    let setup_path = private_file(git)?;
    private_plan(&PrivateFacts {
        committed: committed_label(git, &base),
        private_exists: path_exists(&setup_path),
        setup_in_tree: path_exists(&git.top().join(SETUP_PATH)),
    })?;
    let top_files = config_names(git.top());
    let check = test_check(init.test.as_ref(), &top_files);
    let text = checked_setup(&base, check.as_deref(), false)?;
    let rules = permission_rules(&base, test_command(init.test.as_ref(), &top_files));
    let steps = private_steps(git, &rules)?;
    if stopped {
        delete_stopped(git, out)?;
    }
    write_record(git, &steps, Vec::new())?;

    write_new(&setup_path, &text, false, &private_exists())?;
    writeln!(out, "wrote {PRIVATE_LABEL} (private, base {base})").ok();
    apply_private_steps(git, steps, &rules, out)
}

// The setup comes back as it was; the rules are those the stopped record lists, so a rule of
// --test comes back too.
fn run_restore(git: &Git, out: &mut dyn Write) -> Result<(), Failure> {
    let stopped = stopped_dir(git)?;
    if !path_exists(&stopped) {
        return Err(Failure::no(NOTHING_TO_BRING_BACK));
    }
    let setup_path = private_file(git)?;
    if path_exists(&setup_path) {
        return Err(Failure::no(private_exists()));
    }
    if setup_path.parent().is_some_and(path_exists) {
        return Err(Failure::no(NOTES_THERE));
    }
    let base = stopped_base(git)?.ok_or_else(|| Failure::no(NO_STOPPED_SETUP))?;
    private_plan(&PrivateFacts {
        committed: committed_label(git, &base),
        private_exists: false,
        setup_in_tree: path_exists(&git.top().join(SETUP_PATH)),
    })?;
    let record = read_record(&stopped.join("private-init.json"))
        .map_err(|why| Failure::no(unreadable_stopped_record(&why)))?;
    let listed: Vec<String> = record
        .as_ref()
        .and_then(|record| record.settings.as_ref())
        .map(|settings| settings.rules.clone())
        .unwrap_or_default();
    let kept = kept_hooks(git, record)?;
    let rules = if listed.is_empty() {
        permission_rules(&base, test_command(None, &config_names(git.top())))
    } else {
        listed
    };
    let steps = private_steps(git, &rules)?;
    bring_back(git)?;
    writeln!(
        out,
        "brought back .git/shipit-stopped as .git/shipit (private, base {base})"
    )
    .ok();
    write_record(git, &steps, kept)?;
    apply_private_steps(git, steps, &rules, out)
}

fn print_lines(lines: &[String], out: &mut dyn Write) {
    for line in lines {
        writeln!(out, "{line}").ok();
    }
}

// The entries of each recorded hook file, files in the order the record first names them.
fn hook_files(record: Option<&PrivateRecord>) -> Vec<(&str, Vec<&HookAdded>)> {
    let mut files: Vec<(&str, Vec<&HookAdded>)> = Vec::new();
    for added in record
        .map(|record| record.hooks.as_slice())
        .unwrap_or_default()
    {
        match files.iter_mut().find(|(file, _)| *file == added.file) {
            Some((_, entries)) => entries.push(added),
            None => files.push((added.file.as_str(), vec![added])),
        }
    }
    files
}

fn hook_file_undo_at(git: &Git, roots: &[&Path], file: &str, entries: &[&HookAdded]) -> Undo {
    match recorded_file(roots, &git.top().join(file), tracked(git, file)) {
        Ok(text) => hook_file_undo(text.as_deref(), entries),
        Err(reason) => Undo::Kept(reason.to_owned()),
    }
}

// The entries of each hook file a stop would keep, so that the next stop names it again.
fn kept_hooks(git: &Git, record: Option<PrivateRecord>) -> Result<Vec<HookAdded>, Failure> {
    let common = git.common_dir()?;
    let roots = [git.top(), common.as_path()];
    let kept_files: Vec<String> = hook_files(record.as_ref())
        .into_iter()
        .filter(|(file, entries)| {
            matches!(hook_file_undo_at(git, &roots, file, entries), Undo::Kept(_))
        })
        .map(|(file, _)| file.to_owned())
        .collect();
    Ok(record
        .map(|record| record.hooks)
        .unwrap_or_default()
        .into_iter()
        .filter(|added| kept_files.contains(&added.file))
        .collect())
}

// Every fact of a stop, read before the first change.
fn stop_plan(
    git: &Git,
    record: Option<&PrivateRecord>,
    stopped: bool,
    (goals, running): (GoalLogs, Vec<(GoalName, SliceName)>),
) -> Result<StopPlan, Failure> {
    let top = git.top();
    let common = git.common_dir()?;
    let roots = [top, common.as_path()];
    let settings_added = record.and_then(|record| record.settings.as_ref());
    let settings = FileUndo {
        path: SETTINGS_LOCAL.to_owned(),
        undo: settings_added.map_or(Undo::Nothing, |added| {
            let state = settings_state(git, tracked(git, SETTINGS_LOCAL));
            settings_undo(&state, &added.rules, added.created)
        }),
    };
    let hooks = hook_files(record)
        .into_iter()
        .map(|(file, entries)| FileUndo {
            path: top.join(file).display().to_string(),
            undo: hook_file_undo_at(git, &roots, file, &entries),
        })
        .collect();
    let (folders, agents_stay) = work_folders(git, &goals.agents)?;
    // While Claude Code's folder holds anything after the stop, git status must not show it.
    let excludes: Vec<String> = record
        .map(|record| record.excludes.clone())
        .unwrap_or_default()
        .into_iter()
        .filter(|line| !agents_stay || line.trim() != AGENT_WORKTREES)
        .collect();
    let exclude_file = exclude_path(git)?;
    let exclude = FileUndo {
        path: exclude_file.display().to_string(),
        undo: if excludes.is_empty() {
            Undo::Nothing
        } else {
            match recorded_file(&roots, &exclude_file, false) {
                Ok(Some(text)) => exclude_undo(&text, &excludes),
                Ok(None) => Undo::Nothing,
                Err(reason) => Undo::Kept(reason.to_owned()),
            }
        },
    };
    Ok(StopPlan {
        settings,
        rules: settings_added.map_or(0, |added| added.rules.len()),
        hooks,
        exclude,
        excludes,
        record: record.is_some(),
        folders,
        notes: true,
        stopped,
        user_folder: goals.user_folder,
        goals: goals.here,
        old_names: old_names(git)?,
        running,
    })
}

// In the order that lets a run stopped halfway run again: each undo is idempotent and the record
// goes last, with the notes.
fn apply_stop(git: &Git, plan: &StopPlan, stop: Stop, out: &mut dyn Write) -> Result<(), Failure> {
    remove_work_folders(git, &plan.folders, out);
    let top = git.top();
    apply_undo(
        &top.join(SETTINGS_LOCAL),
        &plan.settings.path,
        &plan.settings.undo,
        settings_part(&plan.settings, plan.rules),
        out,
    )?;
    let mut lefthook = false;
    for hook in &plan.hooks {
        let path = PathBuf::from(&hook.path);
        apply_undo(&path, &hook.path, &hook.undo, hook_part(hook), out)?;
        let changed = matches!(hook.undo, Undo::Delete | Undo::Write(_));
        lefthook |= changed
            && path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(is_lefthook_local);
    }
    apply_undo(
        Path::new(&plan.exclude.path),
        &plan.exclude.path,
        &plan.exclude.undo,
        exclude_part(&plan.exclude, &plan.excludes),
        out,
    )?;
    if lefthook {
        writeln!(out, "run lefthook install").ok();
    }
    put_notes_away(git, stop, out)?;
    remove_empty(&top.join(".claude"));
    Ok(())
}

// Refusals in this order: not the main working copy, no private setup in use, a record that
// cannot be read, --confirm over earlier stopped notes, a slice started and not shipped, a
// worktree in .claude/worktrees with uncommitted work or a lock.
fn run_stop(git: &Git, stop: Stop, out: &mut dyn Write) -> Result<(), Failure> {
    let main = git.main_top()?;
    if main != git.top() {
        return Err(Failure::no(not_main(&main)));
    }
    let stopped = path_exists(&stopped_dir(git)?);
    if chosen(git)? != SetupSource::Private {
        return match (stop, stopped) {
            (Stop::Show, true) => {
                print_lines(&stop_lines(&StopPlan::only_stopped()), out);
                Ok(())
            }
            (Stop::Delete, true) => delete_stopped(git, out),
            (Stop::Confirm, _) | (Stop::Show | Stop::Delete, false) => Err(Failure::no(NOT_IN_USE)),
        };
    }
    let record = read_record(&private_record_file(git)?)
        .map_err(|why| Failure::no(unreadable_record(&why)))?;
    if stop == Stop::Confirm && stopped {
        return Err(Failure::no(STOPPED_THERE));
    }
    let goals = goal_logs(git)?;
    let running = running(&goals.logs, |goal, slice| {
        branch_tip(git, &slice_branch(goal, slice)).is_some()
    });
    match (stop, stop_refusal(&running)) {
        (Stop::Confirm | Stop::Delete, Some(refusal)) => return Err(Failure::no(refusal)),
        (Stop::Show, _) | (Stop::Confirm | Stop::Delete, None) => {}
    }
    let plan = stop_plan(git, record.as_ref(), stopped, (goals, running))?;
    match (stop, held_refusal(&plan.folders)) {
        (Stop::Confirm | Stop::Delete, Some(refusal)) => return Err(Failure::no(refusal)),
        (Stop::Show, _) | (Stop::Confirm | Stop::Delete, None) => {}
    }
    match stop {
        Stop::Show => {
            print_lines(&stop_lines(&plan), out);
            Ok(())
        }
        Stop::Confirm | Stop::Delete => apply_stop(git, &plan, stop, out),
    }
}

pub(crate) fn run(
    args: &[OsString],
    out: &mut dyn Write,
    _err: &mut dyn Write,
) -> Result<(), Failure> {
    let init = parse_args(args)?;
    let git = Git::find()?;
    match init.private {
        Some(Private::Init) => return run_private(&git, &init, false, out),
        Some(Private::Fresh) => return run_private(&git, &init, true, out),
        Some(Private::Restore) => return run_restore(&git, out),
        Some(Private::Remove(stop)) => return run_stop(&git, stop, out),
        None => {}
    }
    match chosen(&git)? {
        SetupSource::Committed => {}
        SetupSource::Private if init.ci_job => return Err(Failure::no(PRIVATE_CI)),
        SetupSource::Private => return Err(Failure::no(PRIVATE_PLAIN)),
    }
    if init.ci_job {
        return write_ci_job(&git, init.base, out);
    }
    let setup_path = git.top().join(SETUP_PATH);
    let settings = settings_file(&git);
    let facts = InitFacts {
        setup_exists: path_exists(&setup_path),
        settings,
    };
    let steps = init_plan(&facts, init.mode)?;
    let born = git.commit_of(OsStr::new(HEAD)).is_some();
    let top_files = config_names(git.top());
    let check = test_check(init.test.as_ref(), &top_files);
    let test = test_command(init.test.as_ref(), &top_files);
    let setup = if steps.write_setup {
        let base = base_of(&git, init.base, born)?;
        Some((checked_setup(&base, check.as_deref(), init.recheck)?, base))
    } else {
        None
    };
    let hooks = if steps.hook {
        Some((
            plan_hook(&git, GitHook::Push)?,
            plan_hook(&git, GitHook::Commit)?,
        ))
    } else {
        None
    };

    if let Some((text, base)) = &setup {
        write_new(&setup_path, text, false, SETUP_EXISTS)?;
        writeln!(out, "wrote {SETUP_PATH} (base {base})").ok();
        if steps.write_settings {
            let exists = format!("{SETTINGS_FILE} already exists; init never overwrites it");
            let list = permission_list(base, test);
            write_new(&git.top().join(SETTINGS_FILE), &list, false, &exists)?;
            writeln!(out, "wrote {SETTINGS_FILE}").ok();
        }
    }
    let other_files = hooks.as_ref().is_some_and(|(push, commit)| {
        changes_a_project_file(&push.0, &push.1) || changes_a_project_file(&commit.0, &commit.1)
    });
    if let Some((push, commit)) = hooks {
        apply_hooks(&git, push, commit, out)?;
    }
    // The setup is the start of an adoption; the tools and the next steps belong to it.
    if let Some((_text, base)) = &setup {
        let tools = probe(&TOOLS);
        if let Some(line) = tools_line(&tools) {
            writeln!(out, "{line}").ok();
        }
        let adoption = Adoption {
            start: start_of(&git, base, born),
            wrote_check: check.is_some(),
            recheck: init.recheck,
            settings: Settings::of(settings, test.and_then(test_rule).is_some()),
            other_files,
        };
        for line in next_lines(base, &adoption) {
            writeln!(out, "{line}").ok();
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pure::testing::{name, os};

    #[test]
    fn init_args() {
        assert_eq!(
            parse_args(&os(&["--no-hook", "--test", "cargo nextest run"])),
            Ok(Init {
                base: None,
                mode: HookMode::NoHook,
                ci_job: false,
                recheck: true,
                test: TestCommand::parse("cargo nextest run"),
                private: None,
            })
        );
        assert_eq!(
            parse_args(&[]),
            Ok(Init {
                base: None,
                mode: HookMode::Full,
                ci_job: false,
                recheck: true,
                test: None,
                private: None,
            })
        );
        assert_eq!(
            parse_args(&os(&["--no-recheck"])),
            Ok(Init {
                base: None,
                mode: HookMode::Full,
                ci_job: false,
                recheck: false,
                test: None,
                private: None,
            })
        );
        assert_eq!(
            parse_args(&os(&["--no-hook", "--no-recheck"])),
            Ok(Init {
                base: None,
                mode: HookMode::NoHook,
                ci_job: false,
                recheck: false,
                test: None,
                private: None,
            })
        );
        assert_eq!(
            parse_args(&os(&["--hook-only", "--base", "main"])),
            Ok(Init {
                base: Some(name("main")),
                mode: HookMode::HookOnly,
                ci_job: false,
                recheck: true,
                test: None,
                private: None,
            })
        );
        assert_eq!(
            parse_args(&os(&["--ci-job", "--base", "dev"])),
            Ok(Init {
                base: Some(name("dev")),
                mode: HookMode::Full,
                ci_job: true,
                recheck: true,
                test: None,
                private: None,
            })
        );
    }

    #[test]
    fn init_args_refusals() {
        let needs = "--test needs a command: one line of text with no control character";
        for (words, message) in [
            (vec!["--test"], needs),
            (vec!["--test", " "], needs),
            (vec!["--test", "a", "--test", "b"], "--test given twice"),
            (
                vec!["--hook-only", "--test", "x"],
                "--test cannot be given with --hook-only or --ci-job",
            ),
            (
                vec!["--test", "x", "--ci-job"],
                "--test cannot be given with --hook-only or --ci-job",
            ),
            (vec!["--nope"], "unknown argument '--nope'"),
            (vec!["--base"], "--base needs a branch name"),
            (vec!["--base", "a", "--base", "b"], "--base given twice"),
            (
                vec!["--no-hook", "--hook-only"],
                "--no-hook and --hook-only cannot be given together",
            ),
            (
                vec!["--ci-job", "--no-hook"],
                "--ci-job cannot be given with --no-hook or --hook-only",
            ),
            (
                vec!["--hook-only", "--ci-job"],
                "--ci-job cannot be given with --no-hook or --hook-only",
            ),
            (
                vec!["--no-recheck", "--hook-only"],
                "--no-recheck cannot be given with --hook-only or --ci-job",
            ),
            (
                vec!["--ci-job", "--no-recheck"],
                "--no-recheck cannot be given with --hook-only or --ci-job",
            ),
            (
                vec!["--private", "--hook-only"],
                "--private takes only --base and --test",
            ),
            (
                vec!["--hook-only", "--ci-job", "--no-recheck"],
                "--ci-job cannot be given with --no-hook or --hook-only",
            ),
        ] {
            assert_eq!(
                parse_args(&os(&words)),
                Err(Failure::usage(format!("{message}; {USAGE}"))),
                "{words:?}"
            );
        }
    }

    #[test]
    fn stop_and_restore_flags() {
        for (words, private) in [
            (vec!["--private", "--remove"], Private::Remove(Stop::Show)),
            (
                vec!["--private", "--remove", "--confirm"],
                Private::Remove(Stop::Confirm),
            ),
            (
                vec!["--private", "--remove", "--delete"],
                Private::Remove(Stop::Delete),
            ),
            (vec!["--private", "--restore"], Private::Restore),
            (
                vec!["--private", "--fresh", "--base", "main"],
                Private::Fresh,
            ),
        ] {
            assert_eq!(
                parse_args(&os(&words)).map(|init| init.private),
                Ok(Some(private)),
                "{words:?}"
            );
        }
        for (words, message) in [
            (
                vec!["--remove"],
                "--remove, --restore and --fresh need --private",
            ),
            (vec!["--confirm"], "--confirm and --delete need --remove"),
            (
                vec!["--private", "--remove", "--confirm", "--delete"],
                "--confirm and --delete cannot be given together",
            ),
            (
                vec!["--private", "--remove", "--test", "x"],
                "--remove takes only --confirm or --delete",
            ),
            (
                vec!["--private", "--restore", "--base", "main"],
                "--restore takes no other flag",
            ),
            (
                vec!["--private", "--restore", "--fresh"],
                "--restore and --fresh cannot be given together",
            ),
        ] {
            assert_eq!(
                parse_args(&os(&words)),
                Err(Failure::usage(format!("{message}; {USAGE}"))),
                "{words:?}"
            );
        }
    }
}
