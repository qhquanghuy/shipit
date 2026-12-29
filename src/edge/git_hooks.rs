// The git hooks of one clone: what is there, and what `init` would do about each.

use std::ffi::OsStr;
use std::path::Path;

use crate::edge::files::read_text;
use crate::edge::git::Git;
use crate::edge::projectfiles::{config_names, inside_project, is_executable, path_exists};
use crate::pure::failure::Failure;
use crate::pure::hooks::{
    GitHook, HookFacts, HookFile, HookStep, Manager, ManagerFacts, Texts, hook_plan, hooks_file,
    is_lefthook_local, manager,
};
use crate::pure::init::{embedded, hook_keys};

pub(crate) fn git_text(git: &Git, args: &[&str]) -> Option<String> {
    let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
    let bytes = git.output(&args).ok()?;
    Some(
        String::from_utf8_lossy(&bytes)
            .trim_end_matches('\n')
            .to_owned(),
    )
}

pub(crate) fn embedded_file(key: &str) -> Result<&'static str, Failure> {
    embedded(key).ok_or_else(|| Failure::usage(format!("the embedded file {key} is missing")))
}

pub(crate) fn git_succeeds(git: &Git, args: &[&str]) -> bool {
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

// The hook file git runs for this name: the one under core.hooksPath when that is set.
fn run_file(git: &Git, hook: GitHook) -> Result<String, Failure> {
    let name = hook.name();
    git_text(
        git,
        &[
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            &format!("hooks/{name}"),
        ],
    )
    .ok_or_else(|| Failure::usage(format!("cannot find the {name} hook of this repository")))
}

// Its path and what is there.
pub(crate) fn run_hook(git: &Git, hook: GitHook) -> Result<(String, HookFile), Failure> {
    let file = run_file(git, hook)?;
    let found = read_hook(Path::new(&file), true);
    Ok((file, found))
}

// Every fact is read here, before the first file is written.
pub(crate) fn plan_hook(git: &Git, hook: GitHook) -> Result<(Manager, HookStep), Failure> {
    let common = git.common_dir()?;
    let roots = [git.top(), common.as_path()];
    let plain_file = run_file(git, hook)?;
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
