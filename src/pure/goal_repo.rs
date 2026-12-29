use std::fmt;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::pure::goal::GoalName;
use crate::pure::hooks::{Gap, GitHook, Installed};
use crate::pure::logbook::{Entry, Logged, is_shipped_by};
use crate::pure::quote::{json_string, shell_word_if_needed};
use crate::pure::roadmap::SliceName;
use crate::pure::setup::toml_table;
use crate::pure::setup_source::SetupSource;
use crate::pure::text::{comma_list, plain};

pub(crate) const REPOS_FILE: &str = "repos.toml";

// A goal's repository: its name and its main working copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GoalRepo {
    pub(crate) name: String,
    pub(crate) path: PathBuf,
}

// A name given with --repo or in a roadmap.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub(crate) struct RepoName(String);

impl RepoName {
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let other = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
        (text.starts_with(|c: char| c.is_ascii_alphanumeric()) && text.chars().all(other))
            .then(|| Self(text.to_owned()))
    }
}

impl fmt::Display for RepoName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

pub(crate) fn repo_flag(text: &str) -> Option<(RepoName, PathBuf)> {
    let (name, path) = text.split_once('=')?;
    let path = Some(path).filter(|path| !path.is_empty())?;
    Some((RepoName::parse(name)?, PathBuf::from(path)))
}

// Over canonical paths: the first repository that is named a second time.
pub(crate) fn same_repository(repos: &[(&str, &Path)]) -> Option<String> {
    repos.iter().enumerate().find_map(|(at, (name, path))| {
        let (other, _) = repos.iter().skip(at + 1).find(|(_, other)| other == path)?;
        Some(format!(
            "{name} and {other} are one repository ({}): a goal names a repository once",
            path.display()
        ))
    })
}

// The list to record, None when refused: once a slice has started, the list only grows at its end.
pub(crate) fn next_repos(old: &GoalRepos, given: &GoalRepos, started: bool) -> Option<GoalRepos> {
    let kept = given.all().take(old.all().count()).eq(old.all());
    (!started || kept).then(|| given.clone())
}

pub(crate) fn kept_refusal(goal: &GoalName, old: &GoalRepos) -> String {
    format!(
        "goal \"{goal}\" has started slices: its repositories stay as they are and new ones go at the end; give --repo <name>=<path> for each of these first, in this order: {}; shipit store repo sets the path of one that moved",
        comma_list(
            old.all()
                .map(|repo| format!("{}={}", repo.name, repo.path.display()))
        )
    )
}

// The repositories of a goal: one or more, each name once. The first is the one of the goal's own
// work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GoalRepos {
    first: GoalRepo,
    rest: Vec<GoalRepo>,
}

impl GoalRepos {
    pub(crate) fn one(repo: GoalRepo) -> Self {
        Self {
            first: repo,
            rest: Vec::new(),
        }
    }

    pub(crate) fn of(entries: Vec<GoalRepo>) -> Result<Self, String> {
        let mut entries = entries.into_iter();
        let mut repos = Self::one(entries.next().ok_or("no [[repo]] entry")?);
        for entry in entries {
            if repos.all().any(|repo| repo.name == entry.name) {
                return Err(format!("[[repo]] name {} is there twice", entry.name));
            }
            repos.rest.push(entry);
        }
        Ok(repos)
    }

    pub(crate) fn first(&self) -> &GoalRepo {
        &self.first
    }

    pub(crate) fn all(&self) -> impl Iterator<Item = &GoalRepo> {
        std::iter::once(&self.first).chain(&self.rest)
    }

    // The same names in the same order, each with the path that `path_of` gives it.
    pub(crate) fn map_paths(&self, path_of: impl Fn(&GoalRepo) -> PathBuf) -> Self {
        let entry = |repo: &GoalRepo| GoalRepo {
            name: repo.name.clone(),
            path: path_of(repo),
        };
        Self {
            first: entry(&self.first),
            rest: self.rest.iter().map(entry).collect(),
        }
    }

    // One repository at another path; None for a name the list does not have.
    pub(crate) fn with_path(&self, name: &str, path: &Path) -> Option<Self> {
        self.all().any(|repo| repo.name == name).then(|| {
            self.map_paths(|repo| {
                if repo.name == name {
                    path.to_path_buf()
                } else {
                    repo.path.clone()
                }
            })
        })
    }

    pub(crate) fn is_several(&self) -> bool {
        !self.rest.is_empty()
    }

    pub(crate) fn names(&self) -> String {
        comma_list(self.all().map(|repo| &repo.name))
    }
}

// The repository of a slice. `started`: the goal's logbook holds a start of it, shipped or not; a
// slice started before its goal grew names none and is in the first.
pub(crate) fn slice_repo<'a>(
    goal: &GoalName,
    repos: &'a GoalRepos,
    (slice, named): (&SliceName, Option<&RepoName>),
    started: bool,
) -> Result<&'a GoalRepo, String> {
    match named {
        Some(name) => repos
            .all()
            .find(|repo| repo.name == name.to_string())
            .ok_or_else(|| {
                format!(
                    "slice \"{slice}\" is in repository \"{name}\", which goal \"{goal}\" does not have ({}): store a roadmap version that names one of them",
                    repos.names()
                )
            }),
        None if repos.is_several() && !started => Err(format!(
            "slice \"{slice}\" names no repository of goal \"{goal}\" ({}): store a roadmap version that names one",
            repos.names()
        )),
        None => Ok(repos.first()),
    }
}

// Where a goal's repository is, seen from one folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Whereabouts {
    Here,
    Elsewhere(GoalRepo),
    Missing(GoalRepo),
    Unrecorded,
    // `here` when one of them is this repository.
    Several { repos: GoalRepos, here: bool },
    // No slice runs: it may belong to a repository that this one repos.toml, at the path, lost.
    Unlisted(PathBuf),
}

// What a roadmap over several repositories needs of one of them, read from its working copy.
#[derive(Debug)]
pub(crate) struct RepoFacts {
    pub(crate) name: String,
    pub(crate) path: PathBuf,
    pub(crate) found: Found,
}

#[derive(Debug)]
pub(crate) enum Found {
    Gone,
    // No hook is read without a setup; the error is the message of loading it.
    There {
        canonical: PathBuf,
        setup: Result<Ready, String>,
    },
}

#[derive(Debug)]
pub(crate) struct Ready {
    pub(crate) source: SetupSource,
    pub(crate) hooks: Vec<(GitHook, Installed)>,
}

// The refusals and the warnings of the repositories of a goal.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Report {
    pub(crate) problems: Vec<String>,
    pub(crate) warnings: Vec<String>,
}

pub(crate) fn no_copy_line(goal: &GoalName, name: &str, path: &Path) -> String {
    format!(
        "repository {name}: no git working copy at {}; if it moved: shipit store repo {name}=<new path> --goal {goal}",
        path.display()
    )
}

pub(crate) fn repos_report(goal: &GoalName, repos: &[RepoFacts]) -> Report {
    let there: Vec<(&str, &Path)> = repos
        .iter()
        .filter_map(|repo| match &repo.found {
            Found::Gone => None,
            Found::There { canonical, .. } => Some((repo.name.as_str(), canonical.as_path())),
        })
        .collect();
    let mut report = Report {
        problems: same_repository(&there).into_iter().collect(),
        warnings: Vec::new(),
    };
    for RepoFacts { name, path, found } in repos {
        let repo = format!("repository {name} ({})", path.display());
        match found {
            Found::Gone => report.problems.push(no_copy_line(goal, name, path)),
            Found::There {
                setup: Err(why), ..
            } => report.problems.push(format!("{repo}: {why}")),
            Found::There {
                setup: Ok(ready), ..
            } => {
                for (hook, installed) in &ready.hooks {
                    let hook = hook.name();
                    match installed {
                        Installed::Yes => {}
                        Installed::Unsynced(file) => report.problems.push(format!(
                            "{repo}: no ShipIt {hook} hook in {file}: run lefthook install there"
                        )),
                        Installed::Missing(gap) => report.problems.push(format!(
                            "{repo}: no ShipIt {hook} hook in {}{}",
                            gap.file,
                            how_to_add(ready.source, gap)
                        )),
                        Installed::ByProject(file) => report.warnings.push(format!(
                            "{repo}: the ShipIt {hook} hook is not seen in {file}, which ShipIt leaves to the project: see that it runs shipit {hook}"
                        )),
                    }
                }
            }
        }
    }
    report
}

// `init --hook-only` refuses a private setup, so there a person adds the line.
fn how_to_add(source: SetupSource, gap: &Gap) -> String {
    let by_init = match source {
        SetupSource::Committed => gap.shipit_adds,
        SetupSource::Private => false,
    };
    if by_init {
        return ": run shipit init --hook-only there".to_owned();
    }
    let why = gap
        .reason
        .as_ref()
        .map(|why| format!(" ({why})"))
        .unwrap_or_default();
    let lines: Vec<&str> = gap.add.lines().collect();
    if let [line] = lines.as_slice() {
        return format!(
            "{why}: add this line yourself, before any line that ends the hook or reads its input (a new file starts with #!/bin/sh and is executable): {line}"
        );
    }
    let mut said = format!("{why}: add this entry yourself, then run lefthook install there:");
    for line in lines {
        said.push_str("\n    ");
        said.push_str(line);
    }
    said
}

// A JSON string is a TOML basic string once U+007F, which JSON leaves raw, is escaped.
pub(crate) fn toml_string(text: &str) -> String {
    json_string(text).replace('\u{7f}', "\\u007f")
}

// An array of tables, so that a goal of several repositories adds entries in the same format.
pub(crate) fn repos_toml(repos: &GoalRepos) -> Option<String> {
    let tables = repos
        .all()
        .map(|repo| {
            let path = repo.path.to_str()?;
            Some(format!(
                "[[repo]]\nname = {}\npath = {}\n",
                toml_string(&repo.name),
                toml_string(path)
            ))
        })
        .collect::<Option<Vec<_>>>()?;
    Some(tables.join("\n"))
}

pub(crate) fn parse_repos(text: &str) -> Result<GoalRepos, String> {
    let table = toml_table(text.as_bytes())?;
    let entries = table
        .get("repo")
        .and_then(toml::Value::as_array)
        .ok_or("no [[repo]] entry")?;
    GoalRepos::of(entries.iter().map(parse_entry).collect::<Result<_, _>>()?)
}

fn parse_entry(entry: &toml::Value) -> Result<GoalRepo, String> {
    let field = |key: &str| {
        entry
            .get(key)
            .and_then(toml::Value::as_str)
            .ok_or(format!("[[repo]] has no {key}"))
    };
    let path = PathBuf::from(field("path")?);
    if !path.is_absolute() {
        return Err(format!("[[repo]] path {} is not absolute", path.display()));
    }
    Ok(GoalRepo {
        name: field("name")?.to_owned(),
        path,
    })
}

fn cd(path: &Path) -> String {
    format!("cd {}", shell_word_if_needed(&path.to_string_lossy()))
}

// One line of status for a setup that does not load, whatever the lines of its message.
pub(crate) fn broken_line(repo: &GoalRepo, why: &str) -> String {
    format!(
        "repository {} ({}): {}",
        repo.name,
        repo.path.display(),
        plain(why)
    )
}

// A path as a shell word, relative to the folder it is read in when it lies below that.
pub(crate) fn shown_path(path: &Path, from: Option<&Path>) -> String {
    let below = from
        .and_then(|from| path.strip_prefix(from).ok())
        .filter(|below| !below.as_os_str().is_empty());
    shell_word_if_needed(&below.unwrap_or(path).to_string_lossy())
}

// The line of a goal that is not shown in full here.
pub(crate) fn goal_line(goal: &GoalName, place: &Whereabouts) -> Option<String> {
    match place {
        Whereabouts::Here => None,
        Whereabouts::Elsewhere(repo) => {
            Some(format!("{goal} in {}: {}", repo.name, cd(&repo.path)))
        }
        Whereabouts::Missing(repo) => Some(format!(
            "{goal} in {}: missing, {} is gone; if it moved: shipit store repo <new path> --goal {goal}",
            repo.name,
            repo.path.display()
        )),
        Whereabouts::Unrecorded => Some(unrecorded_line(goal)),
        Whereabouts::Several { repos, here: _ } => Some(format!(
            "{goal} in {}: shipit status --goal {goal}",
            repos.names()
        )),
        Whereabouts::Unlisted(file) => Some(format!(
            "{goal}: its roadmap names the repository of a slice, and {} lists one repository: put the list of several back there, or store a roadmap without the key repo (docs/store.md, Store repo)",
            file.display()
        )),
    }
}

pub(crate) fn unrecorded_line(goal: &GoalName) -> String {
    format!("{goal}: no repository recorded; shipit store repo <path> --goal {goal}")
}

pub(crate) fn runs_no_slice(goal: &GoalName, repos: &GoalRepos) -> String {
    format!(
        "goal \"{goal}\" is over several repositories ({}): this version of ShipIt stores and checks its roadmap, and runs none of its slices",
        repos.names()
    )
}

// Why a command in this repository may not take the goal; None when it may: a goal over several is
// taken anywhere, and the command goes to the repository it needs.
pub(crate) fn own_refusal(goal: &GoalName, place: &Whereabouts) -> Option<String> {
    match place {
        Whereabouts::Several { .. } => None,
        Whereabouts::Elsewhere(repo) => Some(format!(
            "goal \"{goal}\" is a goal of {}: run ShipIt there ({})",
            repo.path.display(),
            cd(&repo.path)
        )),
        Whereabouts::Here
        | Whereabouts::Missing(_)
        | Whereabouts::Unrecorded
        | Whereabouts::Unlisted(_) => goal_line(goal, place),
    }
}

pub(crate) fn old_goals_refusal(dir: &Path, names: &[GoalName]) -> String {
    format!(
        "{} still holds goals that ShipIt no longer reads there ({}): move them to the user folder by the steps of docs/upgrade.md, \"The goals move to the user folder\"",
        dir.display(),
        comma_list(names)
    )
}

pub(crate) fn used_refusal(goal: &GoalName, by: &Path) -> String {
    format!(
        "goal \"{goal}\" is already used ({}): pick another goal name",
        by.display()
    )
}

// Only a merge ships code, so the commit of a shipped merge is the one fact read: a proof step has
// no map, and a slice started and not shipped runs beside, so neither is guarded.
pub(crate) fn guarded_slices(
    goals: &[(GoalName, Vec<Logged>)],
    (own_goal, own_slice): (&GoalName, &SliceName),
    holds: impl Fn(&str) -> bool,
) -> Vec<(GoalName, SliceName)> {
    let mut sorted: Vec<&(GoalName, Vec<Logged>)> = goals.iter().collect();
    sorted.sort_by(|left, right| left.0.cmp(&right.0));
    let mut found: Vec<(GoalName, SliceName)> = Vec::new();
    for (goal, entries) in sorted {
        for logged in entries {
            let held = matches!(&logged.entry, Entry::ShippedMerge { commit, .. } if holds(commit));
            let own = goal == own_goal && logged.slice == *own_slice;
            let pair = (goal.clone(), logged.slice.clone());
            if held && !own && !found.contains(&pair) {
                found.push(pair);
            }
        }
    }
    found
}

// The slices whose branch a repository must hold to be the goal's: a shipped slice's branch is
// deleted after the merge.
pub(crate) fn unshipped_started(entries: &[Logged]) -> Vec<SliceName> {
    entries
        .iter()
        .filter(|logged| matches!(logged.entry, Entry::Started { .. }))
        .filter(|logged| !is_shipped_by(entries, &logged.slice))
        .fold(Vec::new(), |mut found, logged| {
            if !found.contains(&logged.slice) {
                found.push(logged.slice.clone());
            }
            found
        })
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::pure::hooks::tests::texts;
    use crate::pure::hooks::{HookFile, Manager, hook_plan, installed};

    const CHARS: &str = "[a-z\"\\\\é \u{1}-\u{1f}\u{7f}]";

    fn repo_strategy() -> impl Strategy<Value = GoalRepo> {
        let regex = |text: String| proptest::string::string_regex(&text).expect("a regex");
        let name = regex(format!("{CHARS}{{1,8}}"));
        let path = regex(format!("(/{CHARS}{{1,5}}){{1,3}}"));
        (name, path).prop_map(|(name, path)| GoalRepo {
            name,
            path: PathBuf::from(path),
        })
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_repos_file_reads_back_the_repository_it_was_written_with(repo in repo_strategy()) {
            let repos = GoalRepos::one(repo);
            let text = repos_toml(&repos).expect("a UTF-8 path");
            prop_assert_eq!(parse_repos(&text), Ok(repos));
            let entry = "[[repo]]\nname = \"a\"\npath = \"/a\"\n";
            for bad in [
                String::new(),
                "name = \"a\"\npath = \"/a\"\n".to_owned(),
                format!("{entry}{entry}"),
                "[[repo]]\nname = \"a\"\npath = \"a\"\n".to_owned(),
                "[[repo]]\npath = \"/a\"\n".to_owned(),
            ] {
                prop_assert!(parse_repos(&bad).is_err(), "{}", bad);
            }
        }

        #[test]
        fn several_repositories_read_back_in_their_order_and_a_name_twice_is_refused(
            drawn in proptest::collection::vec(repo_strategy(), 2..=4),
        ) {
            // The drawn names have no digit, so the index keeps each one once.
            let entries: Vec<GoalRepo> = drawn
                .into_iter()
                .enumerate()
                .map(|(at, repo)| GoalRepo { name: format!("{}{at}", repo.name), ..repo })
                .collect();
            let written = |entries: &[GoalRepo]| {
                entries
                    .iter()
                    .filter_map(|repo| repos_toml(&GoalRepos::one(repo.clone())))
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            let repos = GoalRepos::of(entries.clone()).expect("each name once");
            prop_assert_eq!(repos_toml(&repos), Some(written(&entries)));
            let read = parse_repos(&written(&entries)).map(|read| read.all().cloned().collect::<Vec<_>>());
            prop_assert_eq!(read, Ok(entries.clone()));
            let mut twice = entries;
            if let [first, second, ..] = twice.as_mut_slice() {
                second.name = first.name.clone();
            }
            prop_assert!(parse_repos(&written(&twice)).is_err());
        }

        // `own`: the one slice of a goal with no roadmap, named after the goal.
        #[test]
        fn a_slice_is_in_the_repository_it_names_and_a_started_one_that_names_none_in_the_first(
            names in proptest::sample::subsequence(vec!["backend", "docs", "frontend", "web"], 1..=4)
                .prop_shuffle(),
            named in proptest::option::of(
                proptest::sample::select(vec!["backend", "docs", "frontend", "web", "other"]),
            ),
            own in any::<bool>(),
            started in any::<bool>(),
        ) {
            let entries = names
                .iter()
                .map(|name| GoalRepo { name: (*name).to_owned(), path: PathBuf::from(format!("/{name}")) })
                .collect();
            let repos = GoalRepos::of(entries).expect("each name once");
            let goal = GoalName::parse("demo").expect("a goal name");
            let slice = if own { "demo" } else { "beta" };
            let listed = names.join(", ");
            let wanted = match named {
                Some(name) if names.contains(&name) => Ok(name),
                Some(name) => Err(format!(
                    "slice \"{slice}\" is in repository \"{name}\", which goal \"demo\" does not have ({listed}): store a roadmap version that names one of them"
                )),
                None if names.len() > 1 && !started => Err(format!(
                    "slice \"{slice}\" names no repository of goal \"demo\" ({listed}): store a roadmap version that names one"
                )),
                None => Ok(*names.first().expect("one repository or more")),
            };
            let slice = SliceName::parse(slice).expect("a slice name");
            let named = named.map(|name| RepoName::parse(name).expect("a repository name"));
            let found = slice_repo(&goal, &repos, (&slice, named.as_ref()), started);
            prop_assert_eq!(found.map(|repo| repo.name.as_str()), wanted.as_deref().map_err(Clone::clone));
        }

        #[test]
        fn a_repo_flag_is_a_repository_name_and_the_path_after_the_first_equals_sign(
            name in "[a-zA-Z0-9][a-zA-Z0-9._-]{0,6}",
            path in "/[a-z =/]{0,8}",
        ) {
            let got = repo_flag(&format!("{name}={path}")).map(|(name, path)| (name.to_string(), path));
            prop_assert_eq!(got, Some((name, PathBuf::from(path))));
            for bad in ["=/r", "backend", "backend=", "-x=/r", "my repo=/r"] {
                prop_assert_eq!(repo_flag(bad), None, "{}", bad);
            }
        }

        #[test]
        fn two_names_for_one_repository_are_found_wherever_they_stand(
            drawn in proptest::collection::vec(0..4_usize, 1..5),
        ) {
            let named: Vec<(String, PathBuf)> = drawn
                .iter()
                .enumerate()
                .map(|(at, path)| (format!("r{at}"), PathBuf::from(format!("/p{path}"))))
                .collect();
            let entries: Vec<(&str, &Path)> = named
                .iter()
                .map(|(name, path)| (name.as_str(), path.as_path()))
                .collect();
            let expected = drawn.iter().enumerate().find_map(|(at, path)| {
                let other = drawn.iter().skip(at + 1).position(|other| other == path)? + at + 1;
                Some(format!(
                    "r{at} and r{other} are one repository (/p{path}): a goal names a repository once"
                ))
            });
            prop_assert_eq!(same_repository(&entries), expected);
        }

        #[test]
        fn changing_one_repository_keeps_every_other_entry(
            drawn in proptest::collection::vec(repo_strategy(), 2..5),
        ) {
            // The drawn names have no digit, so the index keeps each one once.
            let entries: Vec<GoalRepo> = drawn
                .into_iter()
                .enumerate()
                .map(|(at, repo)| GoalRepo { name: format!("{}{at}", repo.name), ..repo })
                .collect();
            let repos = GoalRepos::of(entries.clone()).expect("each name once");
            let moved = PathBuf::from("/moved/1");
            for changed in &entries {
                let next = repos
                    .with_path(&changed.name, &moved)
                    .map(|next| next.all().cloned().collect::<Vec<_>>());
                let expected: Vec<GoalRepo> = entries
                    .iter()
                    .map(|repo| {
                        let path = if repo.name == changed.name { &moved } else { &repo.path };
                        GoalRepo { name: repo.name.clone(), path: path.clone() }
                    })
                    .collect();
                prop_assert_eq!(next, Some(expected));
            }
            prop_assert_eq!(repos.with_path("nobody", &moved), None);
        }

        #[test]
        fn after_a_start_a_list_only_grows_at_its_end(
            count in 2..5_usize,
            change in 0..8_u8,
            at in 0..5_usize,
            started in any::<bool>(),
        ) {
            let repo = |name: &str| GoalRepo {
                name: name.to_owned(),
                path: PathBuf::from(format!("/{name}")),
            };
            let old: Vec<GoalRepo> = (0..count).map(|at| repo(&format!("r{at}"))).collect();
            let at = at % count;
            let mut given = old.clone();
            match change {
                0 => {}
                1 => given.push(repo("new")),
                2 => given.extend([repo("new"), repo("more")]),
                3 => given.insert(at, repo("new")),
                4 => {
                    given.remove(at);
                }
                5 => given.iter_mut().skip(at).take(1).for_each(|entry| entry.name = "other".to_owned()),
                6 => given.iter_mut().skip(at).take(1).for_each(|entry| entry.path = PathBuf::from("/moved")),
                _ => given.swap(0, count - 1),
            }
            let listed = |entries: &[GoalRepo]| GoalRepos::of(entries.to_vec()).expect("each name once");
            let expected = (!started || change <= 2).then(|| listed(&given));
            prop_assert_eq!(next_repos(&listed(&old), &listed(&given), started), expected);
            let one = listed(&[repo("backend")]);
            let added = listed(&[repo("backend"), repo("frontend")]);
            let before = listed(&[repo("frontend"), repo("backend")]);
            prop_assert_eq!(next_repos(&one, &added, true), Some(added.clone()));
            prop_assert_eq!(next_repos(&one, &before, true), None);
        }

        // Each entry: 0 gone, 1 no setup, else there; its two hooks as `hook_drawn` names them.
        #[test]
        fn each_fault_of_a_repository_is_one_line_and_a_hook_of_the_project_only_warns(
            drawn in proptest::collection::vec((0..4_u8, any::<bool>(), 0..5_u8, 0..5_u8), 1..4),
            twice in any::<bool>(),
        ) {
            let goal = GoalName::parse("demo").expect("a goal name");
            let line = GitHook::Push.guarded_line();
            let gap = |shipit_adds: bool, reason: Option<&str>, file: &str, add: &str| {
                Installed::Missing(Gap {
                    file: file.to_owned(),
                    reason: reason.map(str::to_owned),
                    shipit_adds,
                    add: add.to_owned(),
                })
            };
            let hook_drawn = |kind: u8| match kind {
                0 => Installed::Yes,
                1 => gap(true, None, "f", line),
                2 => gap(false, Some("why"), "f", line),
                3 => Installed::ByProject("f".to_owned()),
                _ => Installed::Unsynced("f".to_owned()),
            };
            let add_line = "add this line yourself, before any line that ends the hook or reads its input (a new file starts with #!/bin/sh and is executable):";
            let both = twice && drawn.iter().take(2).filter(|entry| entry.0 != 0).count() == 2;
            let mut expected = Report::default();
            if both {
                expected.problems.push("r0 and r1 are one repository (/r0): a goal names a repository once".to_owned());
            }
            let facts: Vec<RepoFacts> = drawn
                .iter()
                .enumerate()
                .map(|(at, (state, private, push, commit))| {
                    let (state, private) = (*state, *private);
                    let there = format!("repository r{at} (/r{at})");
                    let canonical = PathBuf::from(format!("/r{}", if at == 1 && both { 0 } else { at }));
                    let found = match state {
                        0 => {
                            expected.problems.push(format!(
                                "repository r{at}: no git working copy at /r{at}; if it moved: shipit store repo r{at}=<new path> --goal demo"
                            ));
                            Found::Gone
                        }
                        1 => {
                            expected.problems.push(format!("{there}: no setup"));
                            Found::There { canonical, setup: Err("no setup".to_owned()) }
                        }
                        _ => {
                            let source = if private { SetupSource::Private } else { SetupSource::Committed };
                            let hooks = vec![(GitHook::Push, *push), (GitHook::Commit, *commit)];
                            for (hook, kind) in &hooks {
                                let start = format!("{there}: no ShipIt {} hook in f", hook.name());
                                match kind {
                                    0 => {}
                                    1 if !private => expected.problems.push(format!("{start}: run shipit init --hook-only there")),
                                    1 => expected.problems.push(format!("{start}: {add_line} {line}")),
                                    2 => expected.problems.push(format!("{start} (why): {add_line} {line}")),
                                    3 => expected.warnings.push(format!(
                                        "{there}: the ShipIt {0} hook is not seen in f, which ShipIt leaves to the project: see that it runs shipit {0}",
                                        hook.name()
                                    )),
                                    _ => expected.problems.push(format!("{start}: run lefthook install there")),
                                }
                            }
                            let hooks = hooks.into_iter().map(|(hook, kind)| (hook, hook_drawn(kind))).collect();
                            Found::There { canonical, setup: Ok(Ready { source, hooks }) }
                        }
                    };
                    RepoFacts { name: format!("r{at}"), path: PathBuf::from(format!("/r{at}")), found }
                })
                .collect();
            prop_assert_eq!(repos_report(&goal, &facts), expected);

            let said = |source: SetupSource, installed: Installed| {
                let ready = Ready { source, hooks: vec![(GitHook::Push, installed)] };
                let facts = RepoFacts {
                    name: "b".to_owned(),
                    path: PathBuf::from("/b"),
                    found: Found::There { canonical: PathBuf::from("/b"), setup: Ok(ready) },
                };
                repos_report(&goal, &[facts]).problems
            };
            let here = "repository b (/b): no ShipIt pre-push hook in";
            let write = gap(true, None, "/b/.git/hooks/pre-push", line);
            prop_assert_eq!(
                said(SetupSource::Committed, write),
                vec![format!("{here} /b/.git/hooks/pre-push: run shipit init --hook-only there")]
            );
            let write = gap(true, None, "/b/.git/hooks/pre-push", line);
            prop_assert_eq!(
                said(SetupSource::Private, write),
                vec![format!("{here} /b/.git/hooks/pre-push: {add_line} {line}")]
            );
            let outside = gap(false, Some("it is outside this project"), "/home/u/hooks/pre-push", line);
            prop_assert_eq!(
                said(SetupSource::Committed, outside),
                vec![format!("{here} /home/u/hooks/pre-push (it is outside this project): {add_line} {line}")]
            );
            let lefthook = Manager::Lefthook {
                main: "lefthook.yml".to_owned(),
                local: Some(("lefthook-local.yml".to_owned(), HookFile::Present("pre-push:\n".to_owned()))),
                other_local: false,
                ignored: true,
            };
            let step = hook_plan(GitHook::Push, &lefthook, &texts(GitHook::Push));
            let entry = "    pre-push:\n      commands:\n        shipit:\n          use_stdin: true\n          run: if command -v shipit >/dev/null 2>&1; then exec shipit pre-push {1} {2}; fi\n    # only one command receives git's input when several use use_stdin";
            let runs = (String::new(), HookFile::Present("lefthook".to_owned()));
            prop_assert_eq!(
                said(SetupSource::Private, installed(GitHook::Push, &lefthook, &step, &runs)),
                vec![format!(
                    "{here} lefthook-local.yml (lefthook-local.yml already has a pre-push entry): add this entry yourself, then run lefthook install there:\n{entry}"
                )]
            );
        }

        #[test]
        fn only_slices_started_and_not_shipped_need_their_branch(
            drawn in proptest::collection::vec((0..4_usize, 0..3_u8), 0..12),
        ) {
            let names = ["a", "b", "c", "d"].map(|text| SliceName::parse(text).expect("a slice name"));
            let entries: Vec<Logged> = drawn
                .iter()
                .filter_map(|(at, kind)| {
                    let slice = names.get(*at)?.clone();
                    let entry = match kind {
                        0 => Entry::Started { branch: format!("slice/g/{slice}") },
                        1 => Entry::ShippedMerge { commit: "c".repeat(40), matched: true, note: None },
                        _ => Entry::ShippedProof { note: "n".to_owned() },
                    };
                    Some(Logged { slice, entry })
                })
                .collect();
            let mut expected: Vec<SliceName> = Vec::new();
            for (at, kind) in &drawn {
                let Some(slice) = names.get(*at) else { continue };
                let shipped = drawn.iter().any(|(other, kind)| other == at && *kind != 0);
                if *kind == 0 && !shipped && !expected.contains(slice) {
                    expected.push(slice.clone());
                }
            }
            prop_assert_eq!(unshipped_started(&entries), expected);
        }

        #[test]
        fn the_guarded_slices_are_the_shipped_ones_whose_merge_the_base_holds_and_never_the_own_one(
            drawn in proptest::collection::btree_map(
                prop::sample::select(vec!["demo", "old", "other"]),
                proptest::collection::vec((0..3_usize, 0..4_u8, 0..4_usize), 0..8),
                1..=3,
            ),
            held in proptest::collection::btree_set(0..4_usize, 0..4),
            own in (prop::sample::select(vec!["demo", "old", "other"]), 0..3_usize),
        ) {
            let names = ["a", "b", "c"].map(|text| SliceName::parse(text).expect("a slice name"));
            let goal = |text: &str| GoalName::parse(text).expect("a goal name");
            // Reversed, so the result's name order is the function's work.
            let goals: Vec<(GoalName, Vec<Logged>)> = drawn
                .iter()
                .rev()
                .map(|(name, entries)| {
                    let entries = entries
                        .iter()
                        .filter_map(|(at, kind, commit)| {
                            let slice = names.get(*at)?.clone();
                            let entry = match kind {
                                0 => Entry::Started { branch: format!("slice/{name}/{slice}") },
                                1 => Entry::ShippedMerge { commit: format!("c{commit}"), matched: true, note: None },
                                2 => Entry::ShippedProof { note: "n".to_owned() },
                                _ => Entry::Note { text: format!("c{commit}") },
                            };
                            Some(Logged { slice, entry })
                        })
                        .collect();
                    (goal(name), entries)
                })
                .collect();
            let own_goal = goal(own.0);
            let own_slice = names.get(own.1).expect("a slice").clone();
            let holds = |commit: &str| held.iter().any(|at| format!("c{at}") == commit);
            let mut expected: Vec<(GoalName, SliceName)> = Vec::new();
            for (name, entries) in &drawn {
                for (at, kind, commit) in entries {
                    let Some(slice) = names.get(*at) else { continue };
                    let pair = (goal(name), slice.clone());
                    if *kind == 1
                        && held.contains(commit)
                        && pair != (own_goal.clone(), own_slice.clone())
                        && !expected.contains(&pair)
                    {
                        expected.push(pair);
                    }
                }
            }
            prop_assert_eq!(guarded_slices(&goals, (&own_goal, &own_slice), holds), expected);
            let shipped = |slice: &str, commit: &str| Logged {
                slice: SliceName::parse(slice).expect("a slice name"),
                entry: Entry::ShippedMerge { commit: commit.to_owned(), matched: true, note: None },
            };
            let example = vec![(
                goal("demo"),
                vec![
                    shipped("a", "c1"),
                    shipped("b", "c2"),
                    Logged {
                        slice: SliceName::parse("c").expect("a slice name"),
                        entry: Entry::Started { branch: "slice/demo/c".to_owned() },
                    },
                ],
            )];
            let c = SliceName::parse("c").expect("a slice name");
            prop_assert_eq!(
                guarded_slices(&example, (&goal("demo"), &c), |commit| commit == "c1"),
                vec![(goal("demo"), SliceName::parse("a").expect("a slice name"))]
            );
        }
    }
}
