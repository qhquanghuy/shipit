use toml::Table;

use crate::pure::block::toml_block;
use crate::pure::messages::FULL_COMMIT;
use crate::pure::receipt::Oid;
use crate::pure::repo_path::RepoPath;
use crate::pure::roadmap::parse_owns;
use crate::pure::rules::{Parsed, Problems, at, present, shape};
use crate::pure::setup::toml_table;

pub(crate) const FILES: &str = "## Files";

// The files a build plan changes or relies on, and the commit its planner read them at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PlanFiles {
    pub(crate) commit: Oid,
    pub(crate) files: Vec<RepoPath>,
}

impl PlanFiles {
    // The changed paths that are a named file, below it or a folder above it, in the order given.
    #[cfg_attr(not(test), expect(dead_code, reason = "used by a later commit"))]
    pub(crate) fn touched(&self, changed: &[String]) -> Vec<String> {
        changed
            .iter()
            .filter(|path| self.files.iter().any(|file| file.touches(path.as_bytes())))
            .cloned()
            .collect()
    }
}

pub(crate) fn parse_plan_files(table: &Table) -> Parsed<PlanFiles> {
    let mut problems = Problems::default();
    problems.add(shape("", table, &["commit", "files"], &[]));
    let commit = problems.take(at(
        table,
        "commit",
        "",
        |value| value.as_str().and_then(Oid::parse),
        FULL_COMMIT,
    ));
    let files = problems.take(present(table, "files", |value| parse_owns(value, ".files")));
    problems.finish(|| {
        Some(PlanFiles {
            commit: commit?,
            files: files?,
        })
    })
}

// None: a build plan from before the part was asked for.
pub(crate) fn files_of(text: &str) -> Result<Option<PlanFiles>, Vec<String>> {
    let Some(block) = toml_block(text, FILES).map_err(|why| vec![why])? else {
        return Ok(None);
    };
    let table = toml_table(block.as_bytes()).map_err(|why| vec![why])?;
    parse_plan_files(&table)
        .map(Some)
        .map_err(|problems| problems.iter().map(ToString::to_string).collect())
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn a_path() -> impl Strategy<Value = String> {
        "[a-z]{1,4}(/[a-z]{1,4}){0,2}(\\.rs)?"
    }

    fn a_commit() -> impl Strategy<Value = String> {
        prop_oneof!["[0-9a-f]{40}", "[0-9a-f]{64}"]
    }

    fn some_paths() -> impl Strategy<Value = Vec<String>> {
        proptest::collection::hash_set(a_path(), 1..5).prop_map(|paths| paths.into_iter().collect())
    }

    fn block(commit: &str, files: &[String]) -> String {
        format!("commit = {commit:?}\nfiles = {files:?}\n")
    }

    fn table(block: &str) -> Table {
        toml_table(block.as_bytes()).expect("TOML")
    }

    fn plan_files(commit: &str, files: &[String]) -> PlanFiles {
        PlanFiles {
            commit: Oid::parse(commit).expect("a full id"),
            files: files
                .iter()
                .map(|path| RepoPath::parse(path).expect("a path"))
                .collect(),
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_files_block_is_read_as_it_is_written(commit in a_commit(), files in some_paths()) {
            prop_assert_eq!(parse_plan_files(&table(&block(&commit, &files))), Ok(plan_files(&commit, &files)));
        }

        // A build plan with no such part was written before the part was asked for.
        #[test]
        fn the_files_of_a_build_plan_are_its_list_none_or_the_problems_of_its_block(
            commit in a_commit(),
            files in some_paths(),
        ) {
            let plan = |part: &str| format!("## Architecture\nwords\n\n{part}## Steps\n1. Make it.\n");
            let short: String = commit.chars().take(7).collect();
            let with = |commit: &str| {
                plan(&format!("{FILES}\n\n```toml\n{}```\n\n", block(commit, &files)))
            };
            prop_assert_eq!(files_of(&with(&commit)), Ok(Some(plan_files(&commit, &files))));
            prop_assert_eq!(files_of(&plan("")), Ok(None));
            prop_assert_eq!(
                files_of(&with(&short)),
                Err(vec![".commit: must be a full commit id".to_owned()])
            );
        }

        #[test]
        fn a_build_plan_is_out_of_date_exactly_when_a_change_touches_a_file_it_names(
            commit in a_commit(),
            files in some_paths(),
            drawn in proptest::collection::vec((a_path(), 0..4_usize, 0..5_usize), 0..6),
        ) {
            // Of any path only a few would touch: the others are a named one, below it or above it.
            let changed: Vec<String> = drawn
                .into_iter()
                .map(|(path, how, which)| {
                    let named = files.get(which % files.len()).expect("one path");
                    match how {
                        0 => named.clone(),
                        1 => format!("{named}/{path}"),
                        2 => named.split('/').next().expect("a first part").to_owned(),
                        _ => path,
                    }
                })
                .collect();
            let inside = |path: &str, folder: &str| {
                path.split('/').take(folder.split('/').count()).eq(folder.split('/'))
            };
            let wanted: Vec<String> = changed
                .iter()
                .filter(|path| files.iter().any(|file| inside(path, file) || inside(file, path)))
                .cloned()
                .collect();
            prop_assert_eq!(plan_files(&commit, &files).touched(&changed), wanted);
        }

        #[test]
        fn each_wrong_key_of_a_files_block_is_named_at_its_place(
            commit in a_commit(),
            files in some_paths(),
            short in "[0-9a-f]{0,39}",
            wrong in 0..5_usize,
        ) {
            let with = |path: &str| {
                let more: Vec<String> =
                    files.iter().cloned().chain([path.to_owned()]).collect();
                block(&commit, &more)
            };
            let last = files.len();
            let first = files.first().expect("one path");
            let (spoiled, problem) = match wrong {
                0 => (
                    block(&short, &files),
                    ".commit: must be a full commit id".to_owned(),
                ),
                1 => (
                    block(&commit, &[]),
                    ".files: must list at least one path".to_owned(),
                ),
                2 => (
                    with("../out.rs"),
                    format!(
                        ".files[{last}]: must be a path inside the repository, written like src/a.rs or docs/"
                    ),
                ),
                3 => (
                    with(first),
                    format!(".files[{last}]: \"{first}\" is listed twice"),
                ),
                _ => (
                    format!("{}other = 1\n", block(&commit, &files)),
                    ".other: unknown key".to_owned(),
                ),
            };
            let problems = parse_plan_files(&table(&spoiled)).expect_err("refused");
            let said: Vec<String> = problems.iter().map(ToString::to_string).collect();
            prop_assert_eq!(said, [problem]);
        }
    }
}
