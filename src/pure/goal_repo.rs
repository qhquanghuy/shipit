use std::path::{Path, PathBuf};

use crate::pure::goal::GoalName;
use crate::pure::logbook::{Entry, Logged, is_shipped_by};
use crate::pure::quote::{json_string, shell_word_if_needed};
use crate::pure::roadmap::SliceName;
use crate::pure::setup::toml_table;
use crate::pure::text::comma_list;

pub(crate) const REPOS_FILE: &str = "repos.toml";

// A goal's repository: its name and its main working copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GoalRepo {
    pub(crate) name: String,
    pub(crate) path: PathBuf,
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

    pub(crate) fn is_several(&self) -> bool {
        !self.rest.is_empty()
    }

    pub(crate) fn names(&self) -> String {
        comma_list(self.all().map(|repo| &repo.name))
    }
}

// Where a goal's repository is, seen from one folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Whereabouts {
    Here,
    Elsewhere(GoalRepo),
    Missing(GoalRepo),
    Unrecorded,
    // A goal over several is run by no command yet; `here` when one of them is this repository.
    Several { repos: GoalRepos, here: bool },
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

// The line of a goal whose repository is not this folder.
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
            "{goal} in {}: waits for a later version of ShipIt, which runs a goal over several repositories",
            repos.names()
        )),
    }
}

pub(crate) fn unrecorded_line(goal: &GoalName) -> String {
    format!("{goal}: no repository recorded; shipit store repo <path> --goal {goal}")
}

// Why a command in this repository may not take the goal; None when it may.
pub(crate) fn own_refusal(goal: &GoalName, place: &Whereabouts) -> Option<String> {
    let elsewhere = |repo: &GoalRepo| {
        format!(
            "goal \"{goal}\" is a goal of {}: run ShipIt there ({})",
            repo.path.display(),
            cd(&repo.path)
        )
    };
    match place {
        Whereabouts::Elsewhere(repo) => Some(elsewhere(repo)),
        Whereabouts::Several { repos, here: false } => Some(elsewhere(repos.first())),
        Whereabouts::Several { repos, here: true } => Some(format!(
            "goal \"{goal}\" is over several repositories ({}): this version of ShipIt stores and checks its roadmap, and runs none of its slices",
            repos.names()
        )),
        Whereabouts::Here | Whereabouts::Missing(_) | Whereabouts::Unrecorded => {
            goal_line(goal, place)
        }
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
