use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::path::Path;

use crate::commands::check::base_argument;
use crate::commands::setup::load_setup_table;
use crate::edge::files::read_text;
use crate::edge::git::Git;
use crate::edge::machine::probe;
use crate::edge::projectfiles::{
    config_names, inside_project, is_executable, is_link, path_exists,
};
use crate::edge::records::write_text_atomic;
use crate::edge::setup_file::{chosen, committed_label, private_file, private_record_file};
use crate::edge::store::write_json_atomic;
use crate::edge::write::{append_block, append_line, write_new};
use crate::pure::base::BranchName;
use crate::pure::failure::Failure;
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
    PrivateFacts, SETTINGS_LOCAL, SettingsState, SettingsStep, exclude_lines, needed_excludes,
    private_exists, private_hook, private_plan, private_record, settings_step,
};
use crate::pure::private_stop::Stop;
use crate::pure::rules::invalid;
use crate::pure::setup::{HEAD, SETUP_PATH, parse_setup, toml_table};
use crate::pure::setup_source::{PRIVATE_LABEL, SetupSource};

pub(crate) const HIDDEN: bool = false;
pub(crate) const NEEDS_SETUP: bool = false;
pub(crate) const USAGE: &str = "usage: shipit init [--base <branch>] [--no-hook | --hook-only] [--no-recheck] [--test <command>] | shipit init --private [--base <branch>] [--test <command>] | shipit init --private --restore | shipit init --private --fresh [--base <branch>] [--test <command>] | shipit init --private --remove [--confirm | --delete] | shipit init --ci-job [--base <branch>]";
pub(crate) const SUMMARY: &str = "Writes the starting setup and the permission list (.claude/settings.json) and adds the pre-push and pre-commit hooks without ever overwriting a file; --ci-job writes the CI job and reads the setup's base when --base is not given; --no-recheck writes gate.recheck = false and offers no CI job; --test <command> writes the check as shipit coverage -- <command>; --private writes the setup to .git/shipit/setup.toml and changes no tracked file.";
pub(crate) const EXITS: [&str; 4] = [
    "written, or printed what to add",
    "a file exists that init never overwrites, a committed setup refuses --private, or a private setup refuses the other modes",
    "usage error, or the base cannot be told",
    "",
];

const SETUP_EXISTS: &str = "a setup file already exists; init never overwrites it (in a new clone, run shipit init --hook-only)";
const TOOLS: [&str; 6] = ["git", "bash", "gh", "jq", "rg", "nix"];
// Slice private-to-team gives plain init its move to the team setup.
const PRIVATE_PLAIN: &str =
    "this project's setup is private, and shipit init without --private cannot change it yet";
const PRIVATE_CI: &str = "this project's setup is private, and a private setup is never rechecked in CI: init --ci-job writes nothing";
const PARENT_LINE: &str = "a session started in a parent folder reads only that folder's settings: add these rules to its permissions.allow (docs/claude-code.md):";
const EXCLUDE_LABEL: &str = ".git/info/exclude";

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
    let refuse = |message: &str| Err(Failure::usage(format!("{message}; {USAGE}")));
    if (remove || restore || fresh) && !private {
        return refuse("--remove, --restore and --fresh need --private");
    }
    if (confirm || delete) && !remove {
        return refuse("--confirm and --delete need --remove");
    }
    if confirm && delete {
        return refuse("--confirm and --delete cannot be given together");
    }
    if remove && (given || restore || fresh) {
        return refuse("--remove takes only --confirm or --delete");
    }
    if restore && fresh {
        return refuse("--restore and --fresh cannot be given together");
    }
    if restore && given {
        return refuse("--restore takes no other flag");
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

// Every fact is read and the record written before anything in the project changes.
fn run_private(git: &Git, init: &Init, out: &mut dyn Write) -> Result<(), Failure> {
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
    let settings_tracked = tracked(git, SETTINGS_LOCAL);
    let settings = settings_step(&settings_state(git, settings_tracked), &rules);
    let (push_manager, push_step, push_exclude) = private_hook_of(git, GitHook::Push)?;
    let (commit_manager, commit_step, commit_exclude) = private_hook_of(git, GitHook::Commit)?;
    let exclude_path = git_text(
        git,
        &[
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "info/exclude",
        ],
    )
    .ok_or_else(|| Failure::usage("cannot find the exclude file of this repository"))?;
    let exclude_path = Path::new(&exclude_path);
    let needed = needed_excludes(settings_tracked, &[push_exclude, commit_exclude]);
    let excludes = exclude_lines(&read_text(exclude_path).unwrap_or_default(), &needed);
    let hooks = merge_steps(push_step.clone(), commit_step.clone());
    write_json_atomic(
        &private_record_file(git)?,
        &private_record(&settings, &hooks, &excludes),
    )?;

    write_new(&setup_path, &text, false, &private_exists())?;
    writeln!(out, "wrote {PRIVATE_LABEL} (private, base {base})").ok();
    apply_settings(git, &settings, &rules, out)?;
    apply_hooks(
        git,
        (push_manager, push_step),
        (commit_manager, commit_step),
        out,
    )?;
    for line in &excludes {
        if append_line(exclude_path, line)? {
            writeln!(out, "added to {EXCLUDE_LABEL}: {line}").ok();
        }
    }
    Ok(())
}

fn run_stop(_git: &Git, _stop: Stop, _out: &mut dyn Write) -> Result<(), Failure> {
    Ok(())
}

pub(crate) fn run(
    args: &[OsString],
    out: &mut dyn Write,
    _err: &mut dyn Write,
) -> Result<(), Failure> {
    let init = parse_args(args)?;
    let git = Git::find()?;
    match init.private {
        Some(Private::Init | Private::Restore | Private::Fresh) => {
            return run_private(&git, &init, out);
        }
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
