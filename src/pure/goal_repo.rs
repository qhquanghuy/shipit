use std::path::PathBuf;

// A goal's repository: its name and its main working copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GoalRepo {
    pub(crate) name: String,
    pub(crate) path: PathBuf,
}

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "a stub until the claim writes it")
)]
pub(crate) fn repos_toml(_repo: &GoalRepo) -> Option<String> {
    None
}

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "a stub until the readers of a goal use it")
)]
pub(crate) fn parse_repos(_text: &str) -> Result<GoalRepo, String> {
    Err(String::new())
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
            let text = repos_toml(&repo).expect("a UTF-8 path");
            prop_assert_eq!(parse_repos(&text), Ok(repo.clone()));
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
    }
}
