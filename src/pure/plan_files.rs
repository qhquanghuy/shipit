use toml::Table;

use crate::pure::receipt::Oid;
use crate::pure::repo_path::RepoPath;
use crate::pure::rules::Parsed;

// The files a build plan changes or relies on, and the commit its planner read them at.
#[cfg_attr(not(test), expect(dead_code, reason = "used by a later commit"))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PlanFiles {
    pub(crate) commit: Oid,
    pub(crate) files: Vec<RepoPath>,
}

#[cfg_attr(not(test), expect(dead_code, reason = "used by a later commit"))]
pub(crate) fn parse_plan_files(_table: &Table) -> Parsed<PlanFiles> {
    Err(Vec::new())
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::pure::setup::toml_table;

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
