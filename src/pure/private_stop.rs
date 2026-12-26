use std::path::Path;

use serde_json::{Map, Value, json};

use crate::pure::goal::GoalName;
use crate::pure::goal_repo::unshipped_started;
use crate::pure::hooks::{GitHook, already_installed};
use crate::pure::logbook::Logged;
use crate::pure::private_init::{
    HookAdded, LEADS_OUTSIDE, LINKED, NOT_A_LIST, SETTINGS_LOCAL, SettingsState, TRACKED,
};
use crate::pure::roadmap::SliceName;
use crate::pure::text::comma_list;

pub(crate) const EXCLUDE_LABEL: &str = ".git/info/exclude";
pub(crate) const OUTSIDE: &str = "it is outside this project and its git folder";
pub(crate) const LINKED_FILE: &str = "it is a link";
pub(crate) const NOT_OWNED: &str = "it holds what ShipIt does not own";
pub(crate) const NOT_IN_USE: &str = "no private setup is in use here: deinit changes nothing";
pub(crate) const STOPPED_THERE: &str = ".git/shipit-stopped already holds the notes of an earlier stop, and --confirm never overwrites it: move that folder away, or delete both with --delete";

pub(crate) fn not_main(main: &Path) -> String {
    format!(
        "deinit runs only in the main working copy {}",
        main.display()
    )
}

pub(crate) fn unreadable_record(why: &str) -> String {
    format!(
        ".git/shipit/private-init.json cannot be read ({why}): nothing was removed; move that file away to stop without it, and take its rules, hook lines and exclude lines out by hand"
    )
}

pub(crate) fn unreadable_stopped_record(why: &str) -> String {
    format!(
        ".git/shipit-stopped/private-init.json cannot be read ({why}): nothing was moved; move that file away to bring the notes back without it"
    )
}

const NO_LONGER: &str =
    "it no longer holds what init --private added: take ShipIt's lines out by hand";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stop {
    Show,
    Confirm,
    Delete,
}

// What happens to one file; `Kept` carries the reason that is printed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Undo {
    Nothing,
    Delete,
    Write(String),
    Kept(String),
}

fn kept(reason: &str) -> Undo {
    Undo::Kept(reason.to_owned())
}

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

// The entries of one file, the last first; one that is kept keeps the whole file.
pub(crate) fn hook_file_undo(text: Option<&str>, entries: &[&HookAdded]) -> Undo {
    let mut current: Option<String> = text.map(str::to_owned);
    let mut undo = Undo::Nothing;
    for added in entries.iter().rev() {
        match hook_undo(current.as_deref(), added) {
            Undo::Nothing => {}
            Undo::Delete => {
                current = None;
                undo = Undo::Delete;
            }
            Undo::Write(rest) => {
                current = Some(rest.clone());
                undo = Undo::Write(rest);
            }
            Undo::Kept(reason) => return Undo::Kept(reason),
        }
    }
    undo
}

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

pub(crate) fn running(
    goals: &[(GoalName, Vec<Logged>)],
    has_branch: impl Fn(&GoalName, &SliceName) -> bool,
) -> Vec<(GoalName, SliceName)> {
    let mut sorted: Vec<&(GoalName, Vec<Logged>)> = goals.iter().collect();
    sorted.sort_by(|left, right| left.0.cmp(&right.0));
    sorted
        .into_iter()
        .flat_map(|(goal, entries)| {
            unshipped_started(entries)
                .into_iter()
                .filter(|slice| has_branch(goal, slice))
                .map(|slice| (goal.clone(), slice))
        })
        .collect()
}

fn slice_list(running: &[(GoalName, SliceName)]) -> String {
    comma_list(
        running
            .iter()
            .map(|(goal, slice)| format!("{goal}/{slice}")),
    )
}

// `ending` says what the refused command leaves as it was.
pub(crate) fn stop_refusal(running: &[(GoalName, SliceName)], ending: &str) -> Option<String> {
    (!running.is_empty()).then(|| {
        format!(
            "a private slice is started and not shipped ({}): ship it first, or delete its branch (local and on origin) if it was given up; {ending}",
            slice_list(running)
        )
    })
}

// One file a stop changes, as the dry run names it.
#[derive(Debug)]
pub(crate) struct FileUndo {
    pub(crate) path: String,
    pub(crate) undo: Undo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FolderKind {
    Drafts,
    Drive,
    Work,
}

#[derive(Debug)]
pub(crate) struct WorkFolder {
    pub(crate) kind: FolderKind,
    pub(crate) path: String,
    pub(crate) clean: bool,
    pub(crate) locked: bool,
    pub(crate) kept: Option<String>,
    // The listed worktrees inside it that deinit does not remove.
    pub(crate) holds: Vec<String>,
}

// An agent may still be working in a worktree that deinit would remove.
fn held(folder: &WorkFolder) -> Option<&'static str> {
    match (folder.clean, folder.locked) {
        (false, true) => Some("uncommitted, locked"),
        (false, false) => Some("uncommitted"),
        (true, true) => Some("locked"),
        (true, false) => None,
    }
}

pub(crate) fn held_refusal(folders: &[WorkFolder]) -> Option<String> {
    let held: Vec<String> = folders
        .iter()
        .filter_map(|folder| held(folder).map(|why| format!("{} ({why})", folder.path)))
        .collect();
    (!held.is_empty()).then(|| {
        format!(
            "a worktree that deinit would remove has uncommitted work or a lock ({}): an agent may be working there; commit or remove its work and unlock it first; nothing was removed",
            comma_list(&held)
        )
    })
}

pub(crate) fn holds_refusal(folders: &[WorkFolder]) -> Option<String> {
    let holding: Vec<String> = folders
        .iter()
        .flat_map(|folder| {
            folder
                .holds
                .iter()
                .map(|other| format!("{} holds {other}", folder.path))
        })
        .collect();
    (!holding.is_empty()).then(|| {
        format!(
            "a folder that deinit would remove holds a worktree that deinit does not remove ({}): move that worktree out first; nothing was removed",
            comma_list(&holding)
        )
    })
}

// Every fact a stop reads, before the first change.
#[derive(Debug)]
pub(crate) struct StopPlan {
    pub(crate) settings: FileUndo,
    pub(crate) rules: usize,
    pub(crate) hooks: Vec<FileUndo>,
    pub(crate) exclude: FileUndo,
    pub(crate) excludes: Vec<String>,
    pub(crate) record: bool,
    pub(crate) folders: Vec<WorkFolder>,
    pub(crate) notes: bool,
    pub(crate) stopped: bool,
    pub(crate) user_folder: String,
    pub(crate) goals: Vec<GoalName>,
    pub(crate) old_names: Vec<GoalName>,
    pub(crate) running: Vec<(GoalName, SliceName)>,
}

impl StopPlan {
    // No private setup in use, and the notes of an earlier stop there.
    pub(crate) fn only_stopped() -> Self {
        let nothing = |path: &str| FileUndo {
            path: path.to_owned(),
            undo: Undo::Nothing,
        };
        Self {
            settings: nothing(SETTINGS_LOCAL),
            rules: 0,
            hooks: Vec::new(),
            exclude: nothing(EXCLUDE_LABEL),
            excludes: Vec::new(),
            record: false,
            folders: Vec::new(),
            notes: false,
            stopped: true,
            user_folder: String::new(),
            goals: Vec::new(),
            old_names: Vec::new(),
            running: Vec::new(),
        }
    }
}

// The parts are named the same in the dry run and in the run's `removed` lines.
pub(crate) fn settings_part(settings: &FileUndo, rules: usize) -> Option<String> {
    match &settings.undo {
        Undo::Write(_) => Some(format!(
            "rules that init --private added to {}: {rules}",
            settings.path
        )),
        Undo::Delete => Some(format!("{} (made by init --private)", settings.path)),
        Undo::Nothing | Undo::Kept(_) => None,
    }
}

pub(crate) fn hook_part(hook: &FileUndo) -> Option<String> {
    match &hook.undo {
        Undo::Delete => Some(format!("{} (made by init --private)", hook.path)),
        Undo::Write(_) => Some(format!("ShipIt's lines in {}", hook.path)),
        Undo::Nothing | Undo::Kept(_) => None,
    }
}

pub(crate) fn exclude_part(exclude: &FileUndo, lines: &[String]) -> Option<String> {
    match &exclude.undo {
        Undo::Write(_) | Undo::Delete => {
            Some(format!("lines of {EXCLUDE_LABEL}: {}", comma_list(lines)))
        }
        Undo::Nothing | Undo::Kept(_) => None,
    }
}

pub(crate) fn folder_part(folder: &WorkFolder) -> String {
    match folder.kind {
        FolderKind::Drafts => "drafts .shipit/td".to_owned(),
        FolderKind::Drive => "the test drive folder .shipit/drive".to_owned(),
        FolderKind::Work => format!("work folder {}", folder.path),
    }
}

pub(crate) fn kept_line(path: &str, reason: &str) -> String {
    format!("kept {path}: {reason}")
}

pub(crate) fn stop_lines(plan: &StopPlan) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    parts.extend(settings_part(&plan.settings, plan.rules));
    parts.extend(plan.hooks.iter().filter_map(hook_part));
    parts.extend(exclude_part(&plan.exclude, &plan.excludes));
    for kind in [FolderKind::Drafts, FolderKind::Drive, FolderKind::Work] {
        for folder in plan
            .folders
            .iter()
            .filter(|folder| folder.kind == kind && folder.kept.is_none())
        {
            let mark = held(folder)
                .map(|why| format!(" ({why})"))
                .unwrap_or_default();
            let holds = if folder.holds.is_empty() {
                String::new()
            } else {
                format!(" (holds {})", comma_list(&folder.holds))
            };
            parts.push(format!("{}{mark}{holds}", folder_part(folder)));
        }
    }
    if plan.notes {
        parts.push(
            "notes .git/shipit: kept in .git/shipit-stopped with --confirm, deleted with --delete"
                .to_owned(),
        );
    }
    if plan.stopped {
        parts.push("earlier stopped notes .git/shipit-stopped: deleted with --delete".to_owned());
    }
    let mut lines = vec!["stopping ShipIt here takes away:".to_owned()];
    lines.extend(parts.iter().map(|part| format!("  {part}")));
    let kept_files = std::iter::once(&plan.settings)
        .chain(&plan.hooks)
        .chain(std::iter::once(&plan.exclude))
        .filter_map(|file| match &file.undo {
            Undo::Kept(reason) => Some((&file.path, reason)),
            Undo::Nothing | Undo::Delete | Undo::Write(_) => None,
        });
    let kept_folders = plan
        .folders
        .iter()
        .filter_map(|folder| folder.kept.as_ref().map(|reason| (&folder.path, reason)));
    lines.extend(
        kept_files
            .chain(kept_folders)
            .map(|(path, reason)| kept_line(path, reason)),
    );
    if plan.notes && !plan.record {
        lines.push("no record of what init --private added (.git/shipit/private-init.json): rules, hook lines and exclude lines stay".to_owned());
    }
    if !plan.goals.is_empty() {
        lines.push(format!(
            "goals of this repository stay in {}: {}",
            plan.user_folder,
            comma_list(&plan.goals)
        ));
    }
    if !plan.old_names.is_empty() {
        lines.push(format!(
            "goals completed here before 0.3.1, whose names can be used again after this: {}",
            comma_list(&plan.old_names)
        ));
    }
    lines.push(last_line(plan));
    lines
}

fn last_line(plan: &StopPlan) -> String {
    if !plan.running.is_empty() {
        return format!(
            "--confirm and --delete are refused while a slice is started and not shipped: {}",
            slice_list(&plan.running)
        );
    }
    let held_paths: Vec<&str> = plan
        .folders
        .iter()
        .filter(|folder| held(folder).is_some())
        .map(|folder| folder.path.as_str())
        .collect();
    if !held_paths.is_empty() {
        return format!(
            "--confirm and --delete are refused while a worktree that deinit would remove has uncommitted work or a lock: {}",
            comma_list(&held_paths)
        );
    }
    let others: Vec<&str> = plan
        .folders
        .iter()
        .flat_map(|folder| folder.holds.iter().map(String::as_str))
        .collect();
    if !others.is_empty() {
        return format!(
            "--confirm and --delete are refused while a folder that deinit would remove holds a worktree that deinit does not remove: {}",
            comma_list(&others)
        );
    }
    match (plan.notes, plan.stopped) {
        (true, true) => "nothing changed: run it again with --delete to delete the notes too",
        (true, false) => {
            "nothing changed: run it again with --confirm, or with --delete to delete the notes too"
        }
        (false, _) => "nothing changed: run it again with --delete to delete them",
    }
    .to_owned()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::{Map, Value, json};

    use super::*;
    use crate::pure::hooks::tests::{any_hook, manager_strategy, texts};
    use crate::pure::hooks::{GUARDED_LINE, HookFile, HookStep, Manager, hook_plan};
    use crate::pure::logbook::Entry;
    use crate::pure::private_init::tests::{
        appended, existing_line, needed_line, rules, settings, settings_text,
    };
    use crate::pure::private_init::{
        LEADS_OUTSIDE, LINKED, NOT_A_LIST, PrivateRecord, SettingsStep, TRACKED, exclude_lines,
        private_hook, private_record, settings_step,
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

    fn goal(text: &str) -> GoalName {
        GoalName::parse(text).expect("a goal name")
    }

    fn slice(text: &str) -> SliceName {
        SliceName::parse(text).expect("a slice name")
    }

    fn logbook(drawn: &[(usize, u8)]) -> Vec<Logged> {
        let names = ["a", "b", "c", "d"];
        drawn
            .iter()
            .filter_map(|(at, kind)| {
                let slice = slice(names.get(*at)?);
                let entry = match kind {
                    0 => Entry::Started {
                        branch: format!("slice/g/{slice}"),
                    },
                    1 => Entry::ShippedMerge {
                        commit: "c".repeat(40),
                        matched: true,
                        note: None,
                    },
                    _ => Entry::ShippedProof {
                        note: "n".to_owned(),
                    },
                };
                Some(Logged { slice, entry })
            })
            .collect()
    }

    proptest! {
        #[test]
        fn stopping_is_refused_exactly_while_a_slice_with_a_branch_is_started_and_not_shipped(
            drawn in proptest::collection::vec(
                (0..3_usize, proptest::collection::vec((0..4_usize, 0..3_u8), 0..8)),
                0..4,
            ),
            branches in proptest::collection::btree_set((0..3_usize, 0..4_usize), 0..12),
        ) {
            let example = [(
                goal("g"),
                logbook(&[(0, 0), (1, 0), (1, 1), (2, 0)]),
            )];
            let found = running(&example, |_goal, slice| [self::slice("a"), self::slice("b")].contains(slice));
            prop_assert_eq!(
                stop_refusal(&found, "nothing was removed"),
                Some("a private slice is started and not shipped (g/a): ship it first, or delete its branch (local and on origin) if it was given up; nothing was removed".to_owned())
            );

            let names = ["k", "g", "h"];
            let mut goals: Vec<(GoalName, Vec<Logged>)> = Vec::new();
            for (at, entries) in &drawn {
                let name = goal(names.get(*at).expect("a goal"));
                if goals.iter().all(|(have, _)| *have != name) {
                    goals.push((name, logbook(entries)));
                }
            }
            let has_branch = |goal: &GoalName, slice: &SliceName| {
                let goal_at = names.iter().position(|name| *name == goal.to_string());
                let slice_at = ["a", "b", "c", "d"].iter().position(|name| *name == slice.to_string());
                goal_at.zip(slice_at).is_some_and(|at| branches.contains(&at))
            };
            let mut sorted: Vec<&(GoalName, Vec<Logged>)> = goals.iter().collect();
            sorted.sort_by(|left, right| left.0.cmp(&right.0));
            let expected: Vec<(GoalName, SliceName)> = sorted
                .iter()
                .flat_map(|(goal, entries)| {
                    unshipped_started(entries)
                        .into_iter()
                        .filter(|slice| has_branch(goal, slice))
                        .map(|slice| (goal.clone(), slice))
                })
                .collect();
            let found = running(&goals, has_branch);
            prop_assert_eq!(&found, &expected);
            let refusal = stop_refusal(&found, "nothing was removed");
            prop_assert_eq!(refusal.is_some(), !expected.is_empty());
            for (goal, slice) in &expected {
                let named = format!("{goal}/{slice}");
                prop_assert!(refusal.as_deref().is_some_and(|text| text.contains(&named)));
            }
        }
    }

    // The record of private-read names the appended text `line`.
    #[test]
    fn a_record_that_names_the_appended_text_line_undoes_it() {
        let record: PrivateRecord = serde_json::from_value(json!({
            "version": 1,
            "settings": null,
            "hooks": [{"file": "h", "created": false, "line": "added line"}],
            "excludes": [],
        }))
        .expect("a record");
        let added = record.hooks.first().expect("one entry");
        assert_eq!(
            hook_undo(Some("mine\nadded line\n"), added),
            Undo::Write("mine\n".to_owned())
        );
    }

    fn file_undo(path: &str, undo: Undo) -> FileUndo {
        FileUndo {
            path: path.to_owned(),
            undo,
        }
    }

    fn folder(kind: FolderKind, path: &str, clean: bool, kept: Option<&str>) -> WorkFolder {
        WorkFolder {
            kind,
            path: path.to_owned(),
            clean,
            locked: false,
            kept: kept.map(str::to_owned),
            holds: Vec::new(),
        }
    }

    fn every_part() -> StopPlan {
        StopPlan {
            settings: file_undo(".claude/settings.local.json", Undo::Write("{}".to_owned())),
            rules: 2,
            hooks: vec![
                file_undo("/p/.git/hooks/pre-commit", Undo::Delete),
                file_undo(
                    "/p/.git/hooks/pre-push",
                    Undo::Write("#!/bin/sh\n".to_owned()),
                ),
                file_undo("/p/lefthook-local.yml", kept(TRACKED)),
                file_undo(
                    "/elsewhere/pre-push",
                    kept("it is outside this project and its git folder"),
                ),
                file_undo("/p/.git/hooks/linked", kept("it is a link")),
                file_undo("/p/.husky/pre-push", kept(NO_LONGER)),
                file_undo("/p/.git/hooks/gone", Undo::Nothing),
            ],
            exclude: file_undo("/p/.git/info/exclude", Undo::Write(String::new())),
            excludes: vec![".shipit/".to_owned(), ".claude/worktrees/".to_owned()],
            record: true,
            folders: vec![
                folder(FolderKind::Drafts, "/p/.shipit/td", true, None),
                folder(FolderKind::Drive, "/p/.shipit/drive", true, None),
                folder(FolderKind::Work, "/p/.shipit/wt/g/s", true, None),
                folder(
                    FolderKind::Work,
                    "/p/.claude/worktrees",
                    true,
                    Some(NOT_OWNED),
                ),
            ],
            notes: true,
            stopped: true,
            user_folder: "/home/u/.local/share/shipit".to_owned(),
            goals: vec![goal("g"), goal("h")],
            old_names: vec![goal("old")],
            running: Vec::new(),
        }
    }

    #[test]
    fn the_dry_run_names_each_part_and_what_comes_next() {
        let head = [
            "stopping ShipIt here takes away:",
            "  rules that init --private added to .claude/settings.local.json: 2",
            "  /p/.git/hooks/pre-commit (made by init --private)",
            "  ShipIt's lines in /p/.git/hooks/pre-push",
            "  lines of .git/info/exclude: .shipit/, .claude/worktrees/",
            "  drafts .shipit/td",
            "  the test drive folder .shipit/drive",
            "  work folder /p/.shipit/wt/g/s",
            "  notes .git/shipit: kept in .git/shipit-stopped with --confirm, deleted with --delete",
            "  earlier stopped notes .git/shipit-stopped: deleted with --delete",
            "kept /p/lefthook-local.yml: it is tracked, and a private setup changes no tracked file",
            "kept /elsewhere/pre-push: it is outside this project and its git folder",
            "kept /p/.git/hooks/linked: it is a link",
            "kept /p/.husky/pre-push: it no longer holds what init --private added: take ShipIt's lines out by hand",
            "kept /p/.claude/worktrees: it holds what ShipIt does not own",
            "goals of this repository stay in /home/u/.local/share/shipit: g, h",
            "goals completed here before 0.3.1, whose names can be used again after this: old",
        ];
        let with = |last: &str| {
            let mut lines: Vec<String> = head.iter().map(|line| (*line).to_owned()).collect();
            lines.push(last.to_owned());
            lines
        };
        assert_eq!(
            stop_lines(&every_part()),
            with("nothing changed: run it again with --delete to delete the notes too")
        );
        let mut fresh = with(
            "nothing changed: run it again with --confirm, or with --delete to delete the notes too",
        );
        fresh.retain(|line| !line.contains("earlier stopped notes"));
        assert_eq!(
            stop_lines(&StopPlan {
                stopped: false,
                ..every_part()
            }),
            fresh
        );
        let busy = StopPlan {
            running: vec![(goal("g"), slice("s")), (goal("h"), slice("t"))],
            ..every_part()
        };
        assert_eq!(
            stop_lines(&busy),
            with(
                "--confirm and --delete are refused while a slice is started and not shipped: g/s, h/t"
            )
        );
        let no_record = StopPlan {
            settings: file_undo(".claude/settings.local.json", Undo::Nothing),
            hooks: Vec::new(),
            exclude: file_undo("/p/.git/info/exclude", Undo::Nothing),
            excludes: Vec::new(),
            record: false,
            folders: Vec::new(),
            stopped: false,
            goals: Vec::new(),
            old_names: Vec::new(),
            ..every_part()
        };
        assert_eq!(
            stop_lines(&no_record),
            [
                "stopping ShipIt here takes away:",
                "  notes .git/shipit: kept in .git/shipit-stopped with --confirm, deleted with --delete",
                "no record of what init --private added (.git/shipit/private-init.json): rules, hook lines and exclude lines stay",
                "nothing changed: run it again with --confirm, or with --delete to delete the notes too",
            ]
        );
        let only_stopped = StopPlan {
            notes: false,
            stopped: true,
            ..no_record
        };
        assert_eq!(
            stop_lines(&only_stopped),
            [
                "stopping ShipIt here takes away:",
                "  earlier stopped notes .git/shipit-stopped: deleted with --delete",
                "nothing changed: run it again with --delete to delete them",
            ]
        );
    }

    proptest! {
        #[test]
        fn a_worktree_is_held_exactly_while_it_has_uncommitted_work_or_a_lock_and_its_mark_says_which(
            clean: bool,
            locked: bool,
        ) {
            let one = WorkFolder {
                kind: FolderKind::Work,
                path: "/p/w".to_owned(),
                clean,
                locked,
                kept: None,
                holds: Vec::new(),
            };
            let why = held(&one);
            prop_assert_eq!(why.is_some(), !clean || locked);
            if let Some(why) = why {
                prop_assert_eq!(why.contains("uncommitted"), !clean);
                prop_assert_eq!(why.contains("locked"), locked);
            }
            prop_assert_eq!(held_refusal(&[one]).is_some(), why.is_some());
        }
    }

    #[test]
    fn the_dry_run_ends_with_the_refusal_while_a_worktree_is_held() {
        let worktree = |path: &str, clean: bool, locked: bool| WorkFolder {
            kind: FolderKind::Work,
            path: path.to_owned(),
            clean,
            locked,
            kept: None,
            holds: Vec::new(),
        };
        let plan = StopPlan {
            folders: vec![
                worktree("/p/.shipit/wt/g/a", false, false),
                worktree("/p/.claude/worktrees/agent-b", true, true),
                worktree("/p/.claude/worktrees/agent-c", true, false),
            ],
            ..every_part()
        };
        assert_eq!(
            stop_lines(&plan).last().map(String::as_str),
            Some(
                "--confirm and --delete are refused while a worktree that deinit would remove has uncommitted work or a lock: /p/.shipit/wt/g/a, /p/.claude/worktrees/agent-b"
            )
        );
    }
}
