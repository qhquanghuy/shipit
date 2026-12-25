use serde_json::{Map, Value, json};

use crate::pure::hooks::{HookStep, Manager, changes_a_project_file};

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "run_private calls it from the commit that writes the private setup"
    )
)]
const TRACKED: &str = "it is tracked, and a private setup changes no tracked file";
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "run_private calls it from the commit that writes the private setup"
    )
)]
const SHOWN: &str = "a private setup writes no file that git status shows";
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "run_private calls it from the commit that writes the private setup"
    )
)]
const LEADS_OUTSIDE: &str = "its folder .claude leads outside this project";
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "run_private calls it from the commit that writes the private setup"
    )
)]
const NOT_A_LIST: &str = "it is not a JSON object with a permissions.allow list";

// Where the private setup's permission rules would go: `.claude/settings.local.json`.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "run_private calls it from the commit that writes the private setup"
    )
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SettingsState {
    Missing,
    Untracked(String),
    Tracked,
    LeadsOutside,
}

// `added` is what the record lists, so that stopping takes away only these rules.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "run_private calls it from the commit that writes the private setup"
    )
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SettingsStep {
    Write { text: String, added: Vec<String> },
    Merge { text: String, added: Vec<String> },
    Print { reason: String, rules: Vec<String> },
}

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "run_private calls it from the commit that writes the private setup"
    )
)]
pub(crate) fn settings_step(state: &SettingsState, rules: &[String]) -> SettingsStep {
    let print = |reason: &str| SettingsStep::Print {
        reason: reason.to_owned(),
        rules: rules.to_vec(),
    };
    match state {
        SettingsState::Missing => SettingsStep::Write {
            text: format!("{:#}\n", json!({ "permissions": { "allow": rules } })),
            added: rules.to_vec(),
        },
        SettingsState::Untracked(text) => merged(text, rules).unwrap_or_else(|| print(NOT_A_LIST)),
        SettingsState::Tracked => print(TRACKED),
        SettingsState::LeadsOutside => print(LEADS_OUTSIDE),
    }
}

// The file is the person's own and untracked, so its keys may come back sorted; every key and
// value is kept.
fn merged(text: &str, rules: &[String]) -> Option<SettingsStep> {
    let mut object: Map<String, Value> = serde_json::from_str(text).ok()?;
    let allow = object
        .entry("permissions")
        .or_insert_with(|| Value::Object(Map::new()))
        .as_object_mut()?
        .entry("allow")
        .or_insert_with(|| Value::Array(Vec::new()))
        .as_array_mut()?;
    let added: Vec<String> = rules
        .iter()
        .filter(|rule| {
            !allow
                .iter()
                .any(|have| have.as_str() == Some(rule.as_str()))
        })
        .cloned()
        .collect();
    allow.extend(added.iter().cloned().map(Value::String));
    Some(SettingsStep::Merge {
        text: format!("{:#}\n", Value::Object(object)),
        added,
    })
}

// A step that would change a tracked or shown file is printed instead. The one write kept is to
// an untracked lefthook-local file, which an exclude line hides in place of a .gitignore line.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "run_private calls it from the commit that writes the private setup"
    )
)]
pub(crate) fn private_hook(
    manager: Manager,
    step: HookStep,
    local_tracked: bool,
) -> (Manager, HookStep, Option<String>) {
    if !changes_a_project_file(&manager, &step) {
        return (manager, step, None);
    }
    let (path, text) = match &step {
        HookStep::Write { path, text } => (path.clone(), text.clone()),
        HookStep::Append { path, line } => (path.clone(), line.clone()),
        HookStep::Print { .. } | HookStep::Nothing(_) => return (manager, step, None),
    };
    let (local, tracked) = match &manager {
        Manager::Lefthook { local, .. } => (
            local.as_ref().map(|(name, _hook)| name.clone()),
            local_tracked,
        ),
        Manager::HooksPath { tracked, .. } => (None, *tracked),
        Manager::PreCommit | Manager::Plain { .. } => (None, false),
    };
    if let Some(name) = local.filter(|name| *name == path && !tracked) {
        return (excluded(manager), step, Some(name));
    }
    let reason = if tracked { TRACKED } else { SHOWN };
    let print = HookStep::Print {
        path,
        reason: reason.to_owned(),
        text,
    };
    (manager, print, None)
}

fn excluded(manager: Manager) -> Manager {
    match manager {
        Manager::Lefthook {
            main,
            local,
            other_local,
            ignored: _,
        } => Manager::Lefthook {
            main,
            local,
            other_local,
            ignored: true,
        },
        Manager::HooksPath { .. } | Manager::PreCommit | Manager::Plain { .. } => manager,
    }
}

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "run_private calls it from the commit that writes the private setup"
    )
)]
pub(crate) fn exclude_lines(existing: &str, needed: &[String]) -> Vec<String> {
    let have: Vec<&str> = existing.lines().map(str::trim).collect();
    let mut lines: Vec<String> = Vec::new();
    for line in needed {
        let line = line.trim();
        if !have.contains(&line) && !lines.iter().any(|added| added == line) {
            lines.push(line.to_owned());
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::{Map, Value, json};

    use super::*;
    use crate::pure::hooks::tests::{any_hook, manager_strategy, texts};
    use crate::pure::hooks::{changes_a_project_file, follow_up, hook_plan};

    const NEEDED: [&str; 3] = [".shipit/", ".claude/worktrees/", "lefthook-local.yml"];

    fn needed_line() -> impl Strategy<Value = String> {
        prop_oneof![
            (0..NEEDED.len()).prop_map(|at| NEEDED[at].to_owned()),
            "[a-z./]{1,8}",
        ]
    }

    fn existing_line() -> impl Strategy<Value = String> {
        prop_oneof![
            needed_line(),
            needed_line().prop_map(|line| format!("  {line} ")),
            "[ a-z./#]{0,8}",
        ]
    }

    fn appended(text: &str, lines: &[String]) -> String {
        let mut after = text.to_owned();
        for line in lines {
            if !after.is_empty() && !after.ends_with('\n') {
                after.push('\n');
            }
            after.push_str(line);
            after.push('\n');
        }
        after
    }

    proptest! {
        #[test]
        fn exclude_lines_add_each_needed_line_once(
            existing in proptest::collection::vec(existing_line(), 0..6),
            needed in proptest::collection::vec(needed_line(), 0..6),
            ended in any::<bool>(),
        ) {
            let mut text = existing.join("\n");
            if ended && !text.is_empty() {
                text.push('\n');
            }
            let have: Vec<&str> = text.lines().map(str::trim).collect();
            let mut expected: Vec<String> = Vec::new();
            for line in &needed {
                if !have.contains(&line.as_str()) && !expected.contains(line) {
                    expected.push(line.clone());
                }
            }
            let added = exclude_lines(&text, &needed);
            prop_assert_eq!(&added, &expected);
            prop_assert!(exclude_lines(&appended(&text, &added), &needed).is_empty());
        }
    }

    const RULES: [&str; 4] = [
        "Bash(shipit *)",
        "Bash(git status *)",
        "Bash(git log *)",
        "Read(~/x/**)",
    ];

    fn rules() -> Vec<String> {
        RULES.iter().map(|rule| (*rule).to_owned()).collect()
    }

    fn scalar() -> impl Strategy<Value = Value> {
        prop_oneof![
            any::<bool>().prop_map(Value::Bool),
            any::<i32>().prop_map(|n| json!(n)),
            "[a-z ]{0,6}".prop_map(Value::String),
        ]
    }

    fn allow_item() -> impl Strategy<Value = Value> {
        prop_oneof![
            (0..RULES.len()).prop_map(|at| Value::String(RULES[at].to_owned())),
            "[a-z]{1,4}".prop_map(Value::String),
            scalar(),
        ]
    }

    // Other keys, the other keys of a permissions table, and its allow list.
    type Parts = (
        Map<String, Value>,
        Option<Map<String, Value>>,
        Option<Vec<Value>>,
    );

    // A settings object: other keys, and a permissions table with or without an allow list.
    fn settings() -> impl Strategy<Value = Parts> {
        let others = proptest::collection::btree_map("[a-z]{1,4}", scalar(), 0..4);
        let permission_others = proptest::option::of(proptest::collection::btree_map(
            "[a-z]{1,4}".prop_filter("not allow", |key| key != "allow"),
            scalar(),
            0..3,
        ));
        let allow = proptest::option::of(proptest::collection::vec(allow_item(), 0..6));
        (others, permission_others, allow).prop_map(|(others, permission_others, allow)| {
            let others: Map<String, Value> = others
                .into_iter()
                .filter(|(key, _)| key != "permissions")
                .collect();
            let permission_others =
                permission_others.map(|map| map.into_iter().collect::<Map<String, Value>>());
            (others, permission_others, allow)
        })
    }

    proptest! {
        #[test]
        fn merged_rules_keep_the_file_and_record_only_the_rules_added(
            (others, permission_others, allow) in settings(),
            not_an_object in scalar(),
            not_a_list in scalar(),
        ) {
            let rules = rules();
            let mut object = others.clone();
            if permission_others.is_some() || allow.is_some() {
                let mut permissions = permission_others.clone().unwrap_or_default();
                if let Some(allow) = &allow {
                    permissions.insert("allow".to_owned(), Value::Array(allow.clone()));
                }
                object.insert("permissions".to_owned(), Value::Object(permissions));
            }
            let text = Value::Object(object).to_string();
            let old = allow.clone().unwrap_or_default();
            let missing: Vec<String> = rules
                .iter()
                .filter(|rule| !old.contains(&Value::String((*rule).clone())))
                .cloned()
                .collect();
            let SettingsStep::Merge { text: merged, added } =
                settings_step(&SettingsState::Untracked(text), &rules)
            else {
                return Err(TestCaseError::fail("an object with a list is merged"));
            };
            prop_assert_eq!(&added, &missing);
            let merged: Value = serde_json::from_str(&merged).expect("JSON");
            let merged = merged.as_object().expect("an object");
            for (key, value) in &others {
                prop_assert_eq!(merged.get(key), Some(value));
            }
            let permissions = merged
                .get("permissions")
                .and_then(Value::as_object)
                .expect("a permissions table");
            for (key, value) in permission_others.iter().flatten() {
                prop_assert_eq!(permissions.get(key), Some(value));
            }
            let mut expected = old.clone();
            expected.extend(missing.iter().cloned().map(Value::String));
            prop_assert_eq!(permissions.get("allow"), Some(&Value::Array(expected)));
            prop_assert_eq!(merged.len(), others.len() + 1);

            let print = |state: &SettingsState| match settings_step(state, &rules) {
                SettingsStep::Print { rules: printed, .. } => printed == rules,
                SettingsStep::Write { .. } | SettingsStep::Merge { .. } => false,
            };
            prop_assert!(print(&SettingsState::Untracked(not_an_object.to_string())));
            let wrong_list = json!({ "permissions": { "allow": not_a_list } }).to_string();
            prop_assert!(print(&SettingsState::Untracked(wrong_list)));
            let broken = SettingsState::Untracked("[".to_owned());
            prop_assert!(print(&broken));
            prop_assert!(print(&SettingsState::Tracked));
            prop_assert!(print(&SettingsState::LeadsOutside));
            let SettingsStep::Write { text: written, added } =
                settings_step(&SettingsState::Missing, &rules)
            else {
                return Err(TestCaseError::fail("a missing file is written"));
            };
            prop_assert_eq!(&added, &rules);
            prop_assert_eq!(
                serde_json::from_str::<Value>(&written).expect("JSON"),
                json!({ "permissions": { "allow": rules } })
            );
        }

        #[test]
        fn a_private_hook_step_changes_no_tracked_or_shown_file(
            manager in manager_strategy(),
            hook in any_hook(),
            local_tracked in any::<bool>(),
        ) {
            let step = hook_plan(hook, &manager, &texts(hook));
            let (used, private, exclude) = private_hook(manager.clone(), step.clone(), local_tracked);
            let local = match (&manager, &step) {
                (
                    Manager::Lefthook { local: Some((name, _)), .. },
                    HookStep::Write { path, .. } | HookStep::Append { path, .. },
                ) if path == name && !local_tracked => Some(name.clone()),
                _ => None,
            };
            if !changes_a_project_file(&manager, &step) {
                prop_assert_eq!(&private, &step);
                prop_assert_eq!(exclude, None);
            } else if let Some(name) = local {
                prop_assert_eq!(&private, &step);
                prop_assert_eq!(exclude, Some(name));
            } else {
                let printed = matches!(private, HookStep::Print { .. } | HookStep::Nothing(_));
                prop_assert!(printed);
                prop_assert_eq!(exclude, None);
            }
            for line in follow_up(&used, &private) {
                prop_assert_eq!(line, "run lefthook install");
            }
        }
    }
}
