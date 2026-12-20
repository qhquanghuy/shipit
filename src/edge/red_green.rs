#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "this module makes, locks and removes the copy a red run works in"
)]

use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::edge::git::Git;
use crate::edge::run::run_words;
use crate::pure::failure::Failure;
use crate::pure::receipt::Oid;
use crate::pure::red_green::CommitKind;

// The fork is the first parent of the slice's first commit: after the base is merged in, the merge
// base is the base's tip, which the slice's older commits never saw. A merge reads as the base's
// only when every parent it brings is in the base; a merge of another branch is the slice's work.
pub(crate) fn slice_commits(
    git: &Git,
    merge_base: &Oid,
) -> Result<(Oid, Vec<(Oid, CommitKind)>), Failure> {
    let cannot = || Failure::usage("cannot list the commits of the slice");
    let range = format!("{merge_base}..HEAD");
    let args = [
        "rev-list",
        "--reverse",
        "--first-parent",
        "--parents",
        "--end-of-options",
        &range,
    ]
    .map(OsStr::new);
    let bytes = git.output(&args).map_err(|_why| cannot())?;
    let mut fork = None;
    let mut commits = Vec::new();
    for line in String::from_utf8_lossy(&bytes).lines() {
        let mut words = line.split(' ');
        let commit = words.next().and_then(Oid::parse).ok_or_else(cannot)?;
        let parents = words
            .map(|word| Oid::parse(word).ok_or_else(cannot))
            .collect::<Result<Vec<Oid>, Failure>>()?;
        if commits.is_empty() {
            fork = parents.first().cloned();
        }
        let brought = parents.get(1..).unwrap_or_default();
        let kind = if !brought.is_empty()
            && brought
                .iter()
                .all(|parent| git.is_ancestor(parent, merge_base))
        {
            CommitKind::Merge
        } else {
            CommitKind::Plain
        };
        commits.push((commit, kind));
    }
    Ok((fork.unwrap_or_else(|| merge_base.clone()), commits))
}

// git grep exits 1 when nothing matches, which reads as no occurrence; a path may hold ':'.
pub(crate) fn word_count(git: &Git, rev: &Oid, searched: &str) -> u64 {
    let args = [
        "grep",
        "-w",
        "-c",
        "-F",
        "-e",
        searched,
        rev.as_str(),
        "--",
        ".",
        ":(exclude).shipit/coverage/",
    ]
    .map(OsStr::new);
    git.output(&args).map_or(0, |bytes| {
        String::from_utf8_lossy(&bytes)
            .lines()
            .filter_map(|line| line.rsplit_once(':'))
            .filter_map(|(_, count)| count.parse::<u64>().ok())
            .sum()
    })
}

fn lock_of(folder: &Path) -> PathBuf {
    let mut name = folder.as_os_str().to_owned();
    name.push(".lock");
    PathBuf::from(name)
}

fn is_real_folder(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir())
}

fn is_real_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file())
}

// A copy whose lock no process holds was left by a stopped check; a held lock is a running one's.
fn sweep(red: &Path, own: &Path) {
    let Ok(entries) = fs::read_dir(red) else {
        return;
    };
    for path in entries.flatten().map(|entry| entry.path()) {
        if path == own || !is_real_folder(&path) {
            continue;
        }
        let lock_path = lock_of(&path);
        if fs::symlink_metadata(&lock_path).is_ok() && !is_real_file(&lock_path) {
            continue;
        }
        let Ok(lock) = File::options().create(true).append(true).open(&lock_path) else {
            continue;
        };
        if lock.try_lock().is_ok() {
            fs::remove_dir_all(&path).ok();
            fs::remove_file(&lock_path).ok();
        }
    }
}

fn copy(git: &Git, commit: &Oid, common: &Path, folder: &Path) -> Option<Git> {
    git.output(&[
        OsStr::new("clone"),
        OsStr::new("--quiet"),
        OsStr::new("--shared"),
        OsStr::new("--no-checkout"),
        OsStr::new("--"),
        common.as_os_str(),
        folder.as_os_str(),
    ])
    .ok()?;
    let copied = Git::at(folder).ok()?;
    copied
        .output(
            &[
                "-c",
                "core.hooksPath=/dev/null",
                "checkout",
                "--quiet",
                "--detach",
                commit.as_str(),
            ]
            .map(OsStr::new),
        )
        .ok()?;
    Some(copied)
}

fn run_commands(
    folder: &Path,
    (prefix, commands): (&[String], &[&str]),
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Vec<u8> {
    let mut kept = Vec::new();
    for command in commands {
        let mut words = prefix
            .iter()
            .map(String::as_str)
            .chain(["bash", "-c", command])
            .map(OsStr::new);
        let program = words.next().unwrap_or(OsStr::new("bash"));
        let args: Vec<&OsStr> = words.collect();
        match run_words(folder, program, &args, &[], Some(&mut *out)) {
            Ok((_code, output)) => kept.extend_from_slice(&output),
            Err(not_started) => {
                writeln!(err, "shipit: {}", not_started.message).ok();
            }
        }
    }
    kept
}

fn remove(path: &Path, err: &mut dyn Write, removal: std::io::Result<()>) {
    if let Err(why) = removal {
        writeln!(err, "shipit: cannot remove {}: {why}", path.display()).ok();
    }
}

pub(crate) fn run_at(
    git: &Git,
    commit: &Oid,
    commands: (&[String], &[&str]),
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<String, Failure> {
    let short = git.short(commit)?;
    let cannot_copy = || Failure::usage(format!("cannot make a copy of {short} for its red run"));
    let common = git.common_dir()?;
    let red = common.join("shipit-red");
    let folder = red.join(format!("{commit}-{}", std::process::id()));
    let lock_path = lock_of(&folder);
    fs::create_dir_all(&red).map_err(|_why| cannot_copy())?;
    // A symlink here would lead the sweep to remove folders outside the git folder.
    if !is_real_folder(&red) {
        return Err(Failure::usage(format!(
            "cannot make a copy of {short} for its red run: {} is not a real folder",
            red.display()
        )));
    }
    let lock = File::create(&lock_path).map_err(|_why| cannot_copy())?;
    lock.lock().map_err(|_why| cannot_copy())?;
    sweep(&red, &folder);
    let kept = copy(git, commit, &common, &folder)
        .map(|_copied| run_commands(&folder, commands, out, err));
    if is_real_folder(&folder) {
        remove(&folder, err, fs::remove_dir_all(&folder));
    }
    remove(&lock_path, err, fs::remove_file(&lock_path));
    drop(lock);
    fs::remove_dir(&red).ok();
    kept.map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .ok_or_else(cannot_copy)
}
