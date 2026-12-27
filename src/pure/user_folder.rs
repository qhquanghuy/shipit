use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::{Map, Value};

pub(crate) const NO_USER_FOLDER: &str = "no user folder: HOME is not set";

pub(crate) fn user_folder_path(
    xdg_data_home: Option<&OsStr>,
    home: Option<&OsStr>,
) -> Option<PathBuf> {
    xdg_or_home(xdg_data_home, home, ".local/share").map(|data| data.join("shipit"))
}

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the personal settings are read from the next step on"
    )
)]
pub(crate) fn settings_file_path(
    xdg_config_home: Option<&OsStr>,
    home: Option<&OsStr>,
) -> Option<PathBuf> {
    xdg_or_home(xdg_config_home, home, ".config").map(|config| config.join("shipit/user.toml"))
}

// XDG folders count only as absolute paths (the XDG rule); an empty value is unset.
fn xdg_or_home(xdg: Option<&OsStr>, home: Option<&OsStr>, under_home: &str) -> Option<PathBuf> {
    xdg.map(PathBuf::from)
        .filter(|folder| folder.is_absolute())
        .or_else(|| {
            home.filter(|home| !home.is_empty())
                .map(|home| Path::new(home).join(under_home))
        })
}

// The sandbox line, for a write in the user folder that failed.
pub(crate) fn sandbox_hint(folder: &Path) -> String {
    let folder = Value::from(folder.to_string_lossy());
    format!(
        "If Claude's sandbox refused it, add this to ~/.claude/settings.json: \"sandbox\": {{\"filesystem\": {{\"allowWrite\": [{folder}]}}}}"
    )
}

// A record line (one JSON object) with "repo" as its first key; None when the path is not UTF-8
// or the line is not an object.
pub(crate) fn tagged(repo: &Path, line: &str) -> Option<String> {
    let repo = Value::from(repo.to_str()?);
    let fields: Map<String, Value> = serde_json::from_str(line).ok()?;
    let rest = line.strip_prefix('{')?;
    let comma = if fields.is_empty() { "" } else { "," };
    Some(format!("{{\"repo\":{repo}{comma}{rest}"))
}

// The line to write in a record for `repo`.
pub(crate) fn repo_record(repo: &Path, line: &str) -> Result<String, String> {
    tagged(repo, line).ok_or_else(|| format!("the git folder {} is not UTF-8", repo.display()))
}

// A line with no tag is no repository's.
pub(crate) fn of_repo(line: &str, repo: &Path) -> bool {
    #[derive(Deserialize)]
    struct Tag {
        repo: PathBuf,
    }
    serde_json::from_str::<Tag>(line).is_ok_and(|tag| tag.repo == repo)
}

// The lines of `text` whose "repo" is `repo`, byte for byte and in order.
pub(crate) fn repo_lines(text: &str, repo: &Path) -> String {
    text.split_inclusive('\n')
        .filter(|line| of_repo(line, repo))
        .collect()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::json;

    use super::*;

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn the_user_folder_is_xdg_data_home_when_absolute_else_under_home(
            (xdg, absolute) in prop_oneof![
                Just((None, false)),
                Just((Some(String::new()), false)),
                "[a-z]{1,5}(/[a-z]{1,5})?".prop_map(|path| (Some(path), false)),
                "(/[a-z]{1,5}){1,3}".prop_map(|path| (Some(path), true)),
            ],
            home in prop_oneof![
                Just(None),
                Just(Some(String::new())),
                "/?[a-z]{1,5}(/[a-z]{1,5})?".prop_map(Some),
            ],
        ) {
            let under_home = home
                .as_deref()
                .filter(|home| !home.is_empty())
                .map(|home| PathBuf::from(format!("{home}/.local/share/shipit")));
            let wanted = match &xdg {
                Some(xdg) if absolute => Some(PathBuf::from(format!("{xdg}/shipit"))),
                Some(_) | None => under_home,
            };
            let found = user_folder_path(
                xdg.as_deref().map(OsStr::new),
                home.as_deref().map(OsStr::new),
            );
            prop_assert_eq!(found, wanted);
        }

        #[test]
        fn the_settings_file_is_under_xdg_config_home_when_absolute_else_under_home(
            (xdg, absolute) in prop_oneof![
                Just((None, false)),
                Just((Some(String::new()), false)),
                "[a-z]{1,5}(/[a-z]{1,5})?".prop_map(|path| (Some(path), false)),
                "(/[a-z]{1,5}){1,3}".prop_map(|path| (Some(path), true)),
            ],
            home in prop_oneof![
                Just(None),
                Just(Some(String::new())),
                "/?[a-z]{1,5}(/[a-z]{1,5})?".prop_map(Some),
            ],
        ) {
            let file = |xdg: Option<&str>, home: Option<&str>| {
                settings_file_path(xdg.map(OsStr::new), home.map(OsStr::new))
            };
            prop_assert_eq!(file(Some("/x"), Some("/h")), Some(PathBuf::from("/x/shipit/user.toml")));
            prop_assert_eq!(file(Some("rel"), Some("/h")), Some(PathBuf::from("/h/.config/shipit/user.toml")));
            prop_assert_eq!(file(Some(""), Some("/h")), Some(PathBuf::from("/h/.config/shipit/user.toml")));
            prop_assert_eq!(file(None, None), None);
            let under_home = home
                .as_deref()
                .filter(|home| !home.is_empty())
                .map(|home| PathBuf::from(format!("{home}/.config/shipit/user.toml")));
            let wanted = match &xdg {
                Some(xdg) if absolute => Some(PathBuf::from(format!("{xdg}/shipit/user.toml"))),
                Some(_) | None => under_home,
            };
            prop_assert_eq!(file(xdg.as_deref(), home.as_deref()), wanted);
        }

        #[test]
        fn a_repository_reads_back_exactly_its_own_lines(
            place in "(/[a-z\"\\\\é ]{1,5}){1,3}",
            drawn in proptest::collection::vec(
                (0..4_u8, proptest::collection::btree_map("f[a-z]{0,3}", "[a-z\"\\\\é {}]{0,6}", 0..3)),
                0..8,
            ),
        ) {
            let own = PathBuf::from(format!("{place}/a/.git"));
            let other = PathBuf::from(format!("{place}/b/.git"));
            let mut all = String::new();
            let mut wanted = String::new();
            for (kind, fields) in drawn {
                let line = format!("{}\n", json!(fields));
                match kind {
                    0 | 1 => {
                        let repo = if kind == 0 { &own } else { &other };
                        let found = tagged(repo, &line);
                        prop_assert!(found.is_some(), "{line}");
                        let found = found.unwrap_or_default();
                        let mut read: Value = serde_json::from_str(&found).expect("JSON");
                        if let Some(object) = read.as_object_mut() {
                            object.remove("repo");
                        }
                        prop_assert_eq!(read, json!(fields));
                        all.push_str(&found);
                        if kind == 0 {
                            wanted.push_str(&found);
                        }
                    }
                    2 => all.push_str(&line),
                    _ => {
                        prop_assert_eq!(tagged(&own, "not a record\n"), None);
                        all.push_str("not a record\n");
                    }
                }
            }
            prop_assert_eq!(repo_lines(&all, &own), wanted);
        }

        #[test]
        fn the_sandbox_hint_is_json_that_allows_writes_to_the_folder(
            chars in proptest::collection::vec(
                prop_oneof![Just('"'), Just('\\'), Just('é'), any::<char>()],
                0..12,
            ),
        ) {
            let folder: String = chars.into_iter().collect();
            let hint = sandbox_hint(Path::new(&folder));
            let settings = hint.strip_prefix(
                "If Claude's sandbox refused it, add this to ~/.claude/settings.json: ",
            );
            prop_assert!(settings.is_some(), "{hint}");
            let json: Option<Value> =
                settings.and_then(|settings| serde_json::from_str(&format!("{{{settings}}}")).ok());
            prop_assert_eq!(
                json,
                Some(json!({"sandbox": {"filesystem": {"allowWrite": [folder]}}}))
            );
        }
    }
}
