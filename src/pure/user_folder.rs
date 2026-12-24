use std::ffi::OsStr;
use std::path::{Path, PathBuf};

#[cfg_attr(not(test), expect(dead_code, reason = "the session start calls it"))]
pub(crate) fn user_folder_path(
    _xdg_data_home: Option<&OsStr>,
    _home: Option<&OsStr>,
) -> Option<PathBuf> {
    None
}

#[cfg_attr(not(test), expect(dead_code, reason = "the session start calls it"))]
pub(crate) fn sandbox_hint(_folder: &Path) -> String {
    String::new()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::{Value, json};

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
