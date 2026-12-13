// The name of a session: the project, the goal and, for a slice, the slice, joined by `·`. A
// session answers to that name, so a slice session can write to its lead.

use std::path::Path;

use crate::pure::run_record::read_sessions;

const JOINER: char = '·';

// A letter or digit first, then letters, digits, `.`, `_` and `-`: no part can hold the joiner
// or a space, so a name splits back into its parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NamePart(String);

impl NamePart {
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

pub(crate) fn parse_part(text: &str) -> Result<NamePart, String> {
    let mut chars = text.chars();
    let good = chars
        .next()
        .is_some_and(|first| first.is_ascii_alphanumeric())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if good {
        Ok(NamePart(text.to_owned()))
    } else {
        Err(format!(
            "'{text}' is not a name part: use letters, digits, '.', '_' or '-'"
        ))
    }
}

pub(crate) fn session_name(
    project: &NamePart,
    goal: &NamePart,
    slice: Option<&NamePart>,
) -> String {
    let mut parts = vec![project.as_str(), goal.as_str()];
    parts.extend(slice.map(NamePart::as_str));
    parts.join(&JOINER.to_string())
}

// The folder of the repository, from git's common folder: `<project>/.git`, or for a bare
// repository `<project>.git`.
pub(crate) fn project_of(common_dir: &Path) -> Option<String> {
    let name = common_dir.file_name()?.to_str()?;
    if name == ".git" {
        return common_dir
            .parent()?
            .file_name()?
            .to_str()
            .map(str::to_owned);
    }
    Some(name.strip_suffix(".git").unwrap_or(name).to_owned())
}

// One line: the notice is true in every session it shows in, so it names each way the hooks
// can have missed the session and gives the one remedy that holds in all of them.
pub(crate) const HOOKS_NOT_LOADED: &str = "notice: this Claude Code session is not in ShipIt's session record: the plugin's hooks are not loaded, or they did not see this session begin here (in another folder, before the setup file, or after /clear). Without the hooks the model check, the review gate, the agent cap, the agent record and the run records are off. Load the plugin (claude plugin install shipit@shipit, or claude --plugin-dir <ShipIt folder> where the settings file is read-only) and start a new session.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ClaudeSession(String);

// The `claude-*` commands run only from the plugin's hooks, so they are never told the hooks
// are missing; deciding this first keeps every effect out of a hook call.
pub(crate) fn session_to_check(
    command: &str,
    claudecode: Option<&str>,
    id: Option<&str>,
) -> Option<ClaudeSession> {
    if command.starts_with("claude-") || claudecode != Some("1") {
        return None;
    }
    id.filter(|id| !id.is_empty())
        .map(|id| ClaudeSession(id.to_owned()))
}

pub(crate) fn hooks_notice(session: &ClaudeSession, record: &str) -> Option<&'static str> {
    (!read_sessions(record).contains_key(&session.0)).then_some(HOOKS_NOT_LOADED)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use proptest::prelude::*;

    use super::*;
    use crate::pure::run_record::{SessionLine, session_text};

    fn part() -> impl Strategy<Value = String> {
        "[a-zA-Z0-9][a-zA-Z0-9._-]{0,8}"
    }

    fn named(text: &str) -> NamePart {
        parse_part(text).expect("a name part")
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn names_join_and_split_back(project in part(), goal in part(), slice in proptest::option::of(part())) {
            let slice_part = slice.as_deref().map(named);
            let name = session_name(&named(&project), &named(&goal), slice_part.as_ref());
            let parts: Vec<&str> = name.split('·').collect();
            let mut expected = vec![project.as_str(), goal.as_str()];
            expected.extend(slice.as_deref());
            prop_assert_eq!(parts, expected);
        }

        #[test]
        fn bad_parts_refused(
            head in "[a-z0-9]{0,3}",
            bad in prop_oneof![Just('·'), Just(' '), Just('/'), Just('\u{e9}'), Just(':'), Just('\n'), Just('$')],
            tail in "[a-z0-9]{0,3}",
        ) {
            let text = format!("{head}{bad}{tail}");
            prop_assert_eq!(
                parse_part(&text),
                Err(format!("'{text}' is not a name part: use letters, digits, '.', '_' or '-'"))
            );
            for first in ['.', '_', '-'] {
                let text = format!("{first}{head}");
                prop_assert!(parse_part(&text).is_err());
            }
            prop_assert!(parse_part("").is_err());
        }

        #[test]
        fn a_session_is_checked_only_inside_claude_code_with_an_id_and_for_no_hook_command(
            command in prop_oneof![
                Just("claude-agent-count".to_owned()),
                Just("claude-agent-gate".to_owned()),
                "[a-z][a-z-]{0,10}",
            ],
            claudecode in proptest::option::of(prop_oneof!["1", ".{0,4}"]),
            id in proptest::option::of(".{0,12}"),
        ) {
            let due = !command.starts_with("claude-")
                && claudecode.as_deref() == Some("1")
                && id.as_deref().is_some_and(|id| !id.is_empty());
            let got = session_to_check(&command, claudecode.as_deref(), id.as_deref());
            prop_assert_eq!(got.is_some(), due);
            if due {
                prop_assert_eq!(got, id.map(ClaudeSession));
            }
        }

        #[test]
        fn the_notice_is_due_iff_the_record_does_not_name_the_session(
            ids in proptest::collection::vec("[a-z0-9-]{1,8}", 0..6),
            junk in proptest::collection::vec(".{0,20}", 0..4),
            id in "[a-z0-9-]{1,8}",
        ) {
            let mut record = String::new();
            for known in &ids {
                let line = SessionLine {
                    session: known.clone(),
                    transcript: PathBuf::from("/t"),
                    branch: None,
                    time: "2026-12-12T00:00:00Z".to_owned(),
                };
                record.push_str(&session_text(&line).unwrap_or_default());
            }
            for line in &junk {
                record.push_str(&line.replace('\n', " "));
                record.push('\n');
            }
            let expected = (!ids.contains(&id)).then_some(HOOKS_NOT_LOADED);
            prop_assert_eq!(hooks_notice(&ClaudeSession(id), &record), expected);
        }

        #[test]
        fn the_project_is_the_folder_of_the_repository(
            root in "(/[a-z]{1,6}){1,3}",
            name in part(),
        ) {
            prop_assert_eq!(project_of(&PathBuf::from(format!("{root}/{name}/.git"))), Some(name.clone()));
            prop_assert_eq!(project_of(&PathBuf::from(format!("{root}/{name}.git"))), Some(name.clone()));
            prop_assert_eq!(project_of(Path::new("/")), None);
        }
    }

    #[test]
    fn a_repository_called_b_in_a_is_b() {
        assert_eq!(project_of(Path::new("/a/b/.git")), Some("b".to_owned()));
    }
}
