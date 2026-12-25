use serde_json::{Map, Value, json};

use crate::pure::hooks::{GitHook, already_installed};
use crate::pure::private_init::{
    HookAdded, LEADS_OUTSIDE, LINKED, NOT_A_LIST, SettingsState, TRACKED,
};

const NO_LONGER: &str =
    "it no longer holds what init --private added: take ShipIt's lines out by hand";

// What happens to one file; `Kept` carries the reason that is printed.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "init --private --remove calls it from step 3")
)]
pub(crate) enum Undo {
    Nothing,
    Delete,
    Write(String),
    Kept(String),
}

fn kept(reason: &str) -> Undo {
    Undo::Kept(reason.to_owned())
}

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "init --private --remove calls it from step 3")
)]
pub(crate) fn settings_undo(state: &SettingsState, rules: &[String], created: bool) -> Undo {
    match state {
        SettingsState::Missing => Undo::Nothing,
        SettingsState::Untracked(text) => {
            untracked_undo(text, rules, created).unwrap_or_else(|| kept(NOT_A_LIST))
        }
        SettingsState::Tracked => kept(TRACKED),
        SettingsState::LeadsOutside => kept(LEADS_OUTSIDE),
        SettingsState::Linked => kept(LINKED),
    }
}

// The last copy of each rule goes, so a copy the person had before stays.
fn untracked_undo(text: &str, rules: &[String], created: bool) -> Option<Undo> {
    let mut object: Map<String, Value> = serde_json::from_str(text).ok()?;
    let allow = match object.get_mut("permissions") {
        Some(permissions) => permissions.as_object_mut()?.get_mut("allow"),
        None => None,
    };
    let removed = match allow {
        Some(allow) => take_out(allow.as_array_mut()?, rules),
        None => false,
    };
    let value = Value::Object(object);
    let undo = if created && value == json!({ "permissions": { "allow": [] } }) {
        Undo::Delete
    } else if removed {
        Undo::Write(format!("{value:#}\n"))
    } else {
        Undo::Nothing
    };
    Some(undo)
}

fn take_out(allow: &mut Vec<Value>, rules: &[String]) -> bool {
    let mut removed = false;
    for rule in rules {
        if let Some(at) = allow
            .iter()
            .rposition(|have| have.as_str() == Some(rule.as_str()))
        {
            allow.remove(at);
            removed = true;
        }
    }
    removed
}

// A file init made and the person added to keeps what they added.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "init --private --remove calls it from step 3")
)]
pub(crate) fn hook_undo(text: Option<&str>, added: &HookAdded) -> Undo {
    let Some(text) = text else {
        return Undo::Nothing;
    };
    let rest = added
        .text
        .as_deref()
        .and_then(|recorded| without_last(text, recorded));
    let shipit_line = [GitHook::Push, GitHook::Commit]
        .into_iter()
        .any(|hook| already_installed(hook, text));
    match rest {
        Some(rest) if added.created && rest.trim().is_empty() => Undo::Delete,
        Some(rest) => Undo::Write(rest),
        None if (added.created && added.text.is_none()) || shipit_line => kept(NO_LONGER),
        None => Undo::Nothing,
    }
}

// Whole lines only: the last place where the recorded text starts a line and ends one.
fn without_last(text: &str, recorded: &str) -> Option<String> {
    if recorded.is_empty() {
        return None;
    }
    text.rmatch_indices(recorded).find_map(|(at, _)| {
        let (before, rest) = text.split_at_checked(at)?;
        let after = rest.strip_prefix(recorded)?;
        let after = if recorded.ends_with('\n') || after.is_empty() {
            after
        } else {
            after.strip_prefix('\n')?
        };
        (before.is_empty() || before.ends_with('\n')).then(|| format!("{before}{after}"))
    })
}

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "init --private --remove calls it from step 3")
)]
pub(crate) fn exclude_undo(text: &str, lines: &[String]) -> Undo {
    let mut kept_lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut removed = false;
    for line in lines.iter().map(|line| line.trim()) {
        let found = kept_lines.iter().rposition(|have| have.trim() == line);
        if let Some(at) = found.filter(|_| !line.is_empty()) {
            kept_lines.remove(at);
            removed = true;
        }
    }
    if removed {
        Undo::Write(kept_lines.concat())
    } else {
        Undo::Nothing
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::{Map, Value, json};

    use super::*;
    use crate::pure::hooks::tests::{any_hook, manager_strategy, texts};
    use crate::pure::hooks::{GUARDED_LINE, HookFile, HookStep, Manager, hook_plan};
    use crate::pure::private_init::tests::{
        appended, existing_line, needed_line, rules, settings, settings_text,
    };
    use crate::pure::private_init::{
        LEADS_OUTSIDE, LINKED, NOT_A_LIST, SettingsStep, TRACKED, exclude_lines, private_hook,
        private_record, settings_step,
    };

    fn json_of(text: &str) -> Value {
        serde_json::from_str(text).expect("JSON")
    }

    // The text of the hook file the manager found, when init appends to it.
    fn found_text(manager: &Manager) -> String {
        let file = match manager {
            Manager::HooksPath { hook, .. } | Manager::Plain { hook, .. } => Some(hook),
            Manager::Lefthook { local, .. } => local.as_ref().map(|(_name, hook)| hook),
            Manager::PreCommit => None,
        };
        match file {
            Some(HookFile::Present(text) | HookFile::NotExecutable(text)) => text.clone(),
            Some(HookFile::Missing | HookFile::Unreadable) | None => String::new(),
        }
    }

    // As `append_line` and `append_block` write: the last line is ended first.
    fn with_appended(text: &str, added: &str) -> String {
        appended(
            text,
            &[added.strip_suffix('\n').unwrap_or(added).to_owned()],
        )
    }

    proptest! {
        #[test]
        fn undoing_the_rules_gives_back_the_settings_file_init_found(
            parts in settings(),
            keys in proptest::collection::btree_map("[a-z]{1,4}", "[a-z]{0,4}", 0..3),
            not_a_list in prop_oneof![Just(json!(1)), Just(json!("x")), Just(json!(null))],
        ) {
            let example = r#"{"model":"x","permissions":{"allow":["Bash(ls)"]}}"#;
            let shipit = vec!["Bash(shipit *)".to_owned()];
            let SettingsStep::Merge { text: merged, added } =
                settings_step(&SettingsState::Untracked(example.to_owned()), &shipit)
            else {
                return Err(TestCaseError::fail("an object with a list is merged"));
            };
            let Undo::Write(back) = settings_undo(&SettingsState::Untracked(merged), &added, false)
            else {
                return Err(TestCaseError::fail("the rule is taken out"));
            };
            prop_assert_eq!(json_of(&back), json_of(example));

            let rules = rules();
            let text = settings_text(&parts);
            let SettingsStep::Merge { text: merged, added } =
                settings_step(&SettingsState::Untracked(text.clone()), &rules)
            else {
                return Err(TestCaseError::fail("an object with a list is merged"));
            };
            let SettingsStep::Merge { text: found, .. } =
                settings_step(&SettingsState::Untracked(text), &[])
            else {
                return Err(TestCaseError::fail("an object with a list is merged"));
            };
            let undo = settings_undo(&SettingsState::Untracked(merged), &added, false);
            if added.is_empty() {
                prop_assert_eq!(undo, Undo::Nothing);
            } else {
                let Undo::Write(back) = undo else {
                    return Err(TestCaseError::fail("the rules are taken out"));
                };
                prop_assert_eq!(json_of(&back), json_of(&found));
                prop_assert_eq!(
                    settings_undo(&SettingsState::Untracked(back), &added, false),
                    Undo::Nothing
                );
            }

            let SettingsStep::Write { text: written, added } =
                settings_step(&SettingsState::Missing, &rules)
            else {
                return Err(TestCaseError::fail("a missing file is written"));
            };
            let made = SettingsState::Untracked(written.clone());
            prop_assert_eq!(settings_undo(&made, &added, true), Undo::Delete);
            prop_assert_eq!(settings_undo(&SettingsState::Missing, &added, true), Undo::Nothing);
            let mut object: Map<String, Value> = serde_json::from_str(&written).expect("JSON");
            let keys: Map<String, Value> = keys
                .into_iter()
                .filter(|(key, _)| key != "permissions")
                .map(|(key, value)| (key, Value::String(value)))
                .collect();
            object.extend(keys.clone());
            let later = SettingsState::Untracked(Value::Object(object).to_string());
            let undo = settings_undo(&later, &added, true);
            if keys.is_empty() {
                prop_assert_eq!(undo, Undo::Delete);
            } else {
                let Undo::Write(back) = undo else {
                    return Err(TestCaseError::fail("the person's keys are kept"));
                };
                let mut expected = keys;
                expected.insert("permissions".to_owned(), json!({ "allow": [] }));
                prop_assert_eq!(json_of(&back), Value::Object(expected));
                prop_assert_eq!(
                    settings_undo(&SettingsState::Untracked(back), &added, true),
                    Undo::Nothing
                );
            }

            prop_assert_eq!(settings_undo(&SettingsState::Tracked, &rules, false), kept(TRACKED));
            prop_assert_eq!(
                settings_undo(&SettingsState::LeadsOutside, &rules, false),
                kept(LEADS_OUTSIDE)
            );
            prop_assert_eq!(settings_undo(&SettingsState::Linked, &rules, true), kept(LINKED));
            let wrong_list = json!({ "permissions": { "allow": not_a_list } }).to_string();
            for text in [not_a_list.to_string(), wrong_list, "[".to_owned()] {
                prop_assert_eq!(
                    settings_undo(&SettingsState::Untracked(text), &rules, false),
                    kept(NOT_A_LIST)
                );
            }
        }

        #[test]
        fn undoing_a_hook_entry_takes_out_only_what_init_added(
            manager in manager_strategy(),
            hook in any_hook(),
            local_tracked in any::<bool>(),
            extra in "[a-z]{1,8}\n",
        ) {
            let person = "#!/bin/sh\nmake lint\n";
            let line = HookAdded {
                file: "pre-push".to_owned(),
                created: false,
                text: Some(GUARDED_LINE.to_owned()),
            };
            let with_line = format!("{person}{GUARDED_LINE}\n");
            prop_assert_eq!(hook_undo(Some(&with_line), &line), Undo::Write(person.to_owned()));

            let step = hook_plan(hook, &manager, &texts(hook));
            let (_used, private, _exclude) = private_hook(manager.clone(), step, local_tracked);
            let settings = settings_step(&SettingsState::Tracked, &[]);
            let record = private_record(&settings, std::slice::from_ref(&private), &[]);
            for entry in &record.hooks {
                prop_assert_eq!(hook_undo(None, entry), Undo::Nothing);
                let (file, back, edited) = match &private {
                    HookStep::Write { text, .. } => {
                        prop_assert_eq!(hook_undo(Some(text), entry), Undo::Delete);
                        (format!("{text}{extra}"), extra.clone(), format!("  {text}"))
                    }
                    HookStep::Append { line, .. } => {
                        let before = found_text(&manager);
                        let back = if before.is_empty() || before.ends_with('\n') {
                            before.clone()
                        } else {
                            format!("{before}\n")
                        };
                        (with_appended(&before, line), back, with_appended(&before, &format!("  {line}")))
                    }
                    HookStep::Print { .. } | HookStep::Nothing(_) => {
                        return Err(TestCaseError::fail("only a write or an append is recorded"));
                    }
                };
                prop_assert_eq!(hook_undo(Some(&file), entry), Undo::Write(back.clone()));
                prop_assert_eq!(hook_undo(Some(&back), entry), Undo::Nothing);
                prop_assert_eq!(hook_undo(Some(&edited), entry), kept(NO_LONGER));
                let unknown = HookAdded { file: entry.file.clone(), created: true, text: None };
                prop_assert_eq!(hook_undo(Some(&file), &unknown), kept(NO_LONGER));
            }
        }

        #[test]
        fn undoing_the_exclude_lines_gives_back_the_exclude_file(
            existing in proptest::collection::vec(existing_line(), 0..6),
            needed in proptest::collection::vec(needed_line(), 0..6),
        ) {
            let example = "# git ls-files --others\n";
            let lines = vec![".shipit/".to_owned(), ".claude/worktrees/".to_owned()];
            prop_assert_eq!(
                exclude_undo(&appended(example, &lines), &lines),
                Undo::Write(example.to_owned())
            );

            let mut text = existing.join("\n");
            if !text.is_empty() {
                text.push('\n');
            }
            let added = exclude_lines(&text, &needed);
            let undo = exclude_undo(&appended(&text, &added), &added);
            if added.is_empty() {
                prop_assert_eq!(undo, Undo::Nothing);
            } else {
                prop_assert_eq!(undo, Undo::Write(text.clone()));
                prop_assert_eq!(exclude_undo(&text, &added), Undo::Nothing);
            }
        }
    }
}
