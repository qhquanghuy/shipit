use std::path::Path;

use serde_json::json;

use crate::pure::base::BranchName;
use crate::pure::failure::Failure;
use crate::pure::goal_repo::shown_path;
use crate::pure::hooks::GitHook;
use crate::pure::machine::ToolState;
use crate::pure::packs::Addon;
use crate::pure::quote::json_string;
use crate::pure::setup::SETUP_PATH;
use crate::pure::text::comma_list;

pub(crate) const PACK_KEY: &str = "packs/model/claude/starting-setup.toml";
pub(crate) const CI_KEY: &str = "ci/shipit.yml";
pub(crate) const HOOK_KEY: &str = "git-hooks/pre-push";
pub(crate) const LEFTHOOK_KEY: &str = "hooks-snippets/lefthook.yml";
pub(crate) const PRE_COMMIT_KEY: &str = "hooks-snippets/pre-commit.yml";
pub(crate) const COMMIT_HOOK_KEY: &str = "git-hooks/pre-commit";
pub(crate) const LEFTHOOK_COMMIT_KEY: &str = "hooks-snippets/lefthook-commit.yml";
pub(crate) const PRE_COMMIT_COMMIT_KEY: &str = "hooks-snippets/pre-commit-commit.yml";

pub(crate) const CI_FILE: &str = ".github/workflows/shipit.yml";
pub(crate) const SETTINGS_FILE: &str = ".claude/settings.json";

// The embedded texts of a hook: the hook file, the lefthook entry, the pre-commit framework entry.
pub(crate) const fn hook_keys(hook: GitHook) -> [&'static str; 3] {
    match hook {
        GitHook::Push => [HOOK_KEY, LEFTHOOK_KEY, PRE_COMMIT_KEY],
        GitHook::Commit => [COMMIT_HOOK_KEY, LEFTHOOK_COMMIT_KEY, PRE_COMMIT_COMMIT_KEY],
    }
}

// The files in `data/`, as the build embeds them.
pub(crate) fn embedded(key: &str) -> Option<&'static str> {
    crate::DATA
        .iter()
        .find(|(name, _text)| *name == key)
        .map(|(_name, text)| *text)
}

// The base is given; else the branch origin's HEAD names; else the only local branch; else the
// branch an empty repository's HEAD points at.
pub(crate) fn choose_base(
    given: Option<BranchName>,
    origin_head: Option<&str>,
    locals: &[String],
    unborn: Option<&str>,
) -> Option<BranchName> {
    given
        .or_else(|| {
            origin_head
                .and_then(|name| name.strip_prefix("origin/"))
                .and_then(BranchName::parse)
        })
        .or_else(|| match locals {
            [only] => BranchName::parse(only),
            [] | [_, _, ..] => None,
        })
        .or_else(|| unborn.and_then(BranchName::parse))
}

// No control character: U+007F breaks a TOML string, and a line break would end the shell line,
// so the rest would run outside shipit coverage.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct TestCommand(String);

impl TestCommand {
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        (!text.is_empty() && !text.chars().any(char::is_control)).then(|| Self(text.to_owned()))
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

// A given command wins. Else only a runner whose passed lines shipit coverage reads (libtest,
// nextest, TAP) and whose command is certain. The check line and the permission list name the same one.
pub(crate) fn test_command<'a>(
    given: Option<&'a TestCommand>,
    top_files: &[String],
) -> Option<&'a str> {
    match given {
        Some(command) => Some(command.as_str()),
        None if top_files.iter().any(|name| name == "Cargo.toml") => Some("cargo test"),
        None => None,
    }
}

pub(crate) fn test_check(given: Option<&TestCommand>, top_files: &[String]) -> Option<String> {
    test_command(given, top_files).map(|command| format!("shipit coverage -- {command}"))
}

// A `(`, `)` or `*` in the command could end or widen the rule, so no rule is made for it.
fn rule_for(command: &str, tail: &str) -> Option<String> {
    rule_ending_in("", command, tail)
}

// The rule's own `*` stands in `head`; the variable end is the exact text, so no option can follow it.
fn rule_ending_in(head: &str, end: &str, tail: &str) -> Option<String> {
    (!end.contains(['(', ')', '*'])).then(|| format!("Bash({head}{end}{tail})"))
}

pub(crate) fn test_rule(command: &str) -> Option<String> {
    rule_for(command, " *")
}

// The permission list of docs/claude-code.md: the base stands in three rules, the test command's rule
// where the doc has `Bash(./test.sh *)`, and no rule for the project's program.
const ALLOW_TO_BASE: &[&str] = &[
    "Bash(shipit *)",
    "Bash(git status *)",
    "Bash(git log *)",
    "Bash(git diff *)",
    "Bash(git show *)",
    "Bash(git rev-parse *)",
    "Bash(git fetch *)",
    "Bash(git grep *)",
    "Bash(git worktree add *)",
    "Bash(git worktree list *)",
    "Bash(git worktree remove .claude/worktrees/*)",
    "Bash(git branch -d worktree-agent-*)",
    "Bash(git switch -c adopt/*)",
    "Bash(git switch -c plain/*)",
    "Bash(git switch slice/*)",
    "Bash(git checkout slice/*)",
    "Bash(cd .shipit/wt/*)",
    // `status *` does not match a plain `status`, so both forms stand here.
    "Bash(git -C .shipit/wt/* status)",
    "Bash(git -C .shipit/wt/* status *)",
    "Bash(git -C .shipit/wt/* diff)",
    "Bash(git -C .shipit/wt/* diff *)",
    "Bash(git -C .shipit/wt/* log)",
    "Bash(git -C .shipit/wt/* log *)",
    "Bash(git -C .shipit/wt/* show)",
    "Bash(git -C .shipit/wt/* show *)",
    "Bash(git -C .shipit/wt/* grep *)",
    "Bash(git -C .shipit/wt/* add *)",
    "Bash(git -C .shipit/wt/* commit *)",
    "Bash(git -C .shipit/wt/* rm *)",
    "Bash(git -C .shipit/wt/* mv *)",
    "Bash(git -C .shipit/wt/* checkout slice/*)",
    "Bash(git switch --detach *)",
];

const DRAFTS: &str = "Bash(mkdir -p .shipit/td/*)";

const ALLOW_FROM_ADD: &[&str] = &[
    "Bash(git add *)",
    "Bash(git commit *)",
    "Bash(git push -u origin slice/*)",
    "Bash(git push -u origin plain/*)",
    "Bash(git push -u origin adopt/*)",
    "Bash(gh pr create *)",
    "Bash(gh pr view *)",
    "Bash(gh pr diff *)",
    DRAFTS,
    "Bash(mkdir -p .shipit/drive/*)",
    "Bash(.shipit/drive/*)",
];

const PLUGIN_READ: &str = "Read(~/.claude/plugins/cache/shipit/**)";

pub(crate) fn permission_rules(base: &BranchName, test: Option<&str>) -> Vec<String> {
    let own =
        |rules: &[&str]| -> Vec<String> { rules.iter().map(|rule| (*rule).to_owned()).collect() };
    own(ALLOW_TO_BASE)
        .into_iter()
        .chain(rule_for(&format!("git switch {base}"), ""))
        .chain(rule_for(&format!("git merge --ff-only origin/{base}"), ""))
        .chain(rule_ending_in(
            "git -C .shipit/wt/* rebase origin/",
            base.as_str(),
            "",
        ))
        .chain(own(&[
            "Bash(git -C .shipit/wt/* rebase --continue)",
            "Bash(git -C .shipit/wt/* rebase --abort)",
        ]))
        .chain(own(ALLOW_FROM_ADD))
        .chain(test.and_then(test_rule))
        .chain([PLUGIN_READ.to_owned()])
        .collect()
}

pub(crate) fn permission_list(base: &BranchName, test: Option<&str>) -> String {
    let rules = permission_rules(base, test);
    format!("{:#}\n", json!({ "permissions": { "allow": rules } }))
}

// The reviewer of a repository that the session is not in works in the worktree ShipIt made for it;
// the switch is for the two runs of a bug fix.
const REVIEW_COMMANDS: &[&str] = &[
    "status",
    "status *",
    "diff",
    "diff *",
    "log",
    "log *",
    "show",
    "show *",
    "grep *",
    "switch --detach *",
];

// The list as a session in another folder needs it: each rule that names a place of the repository
// or runs git there names the repository too. Of the drafts folders the session has its own, beside
// the one of the repository, which holds the question to the owner. A path that the shell reads otherwise is refused: a
// rule for it could be wider than it reads.
pub(crate) fn rules_from(
    rules: &[String],
    repo: &Path,
    session: &Path,
) -> Result<Vec<String>, String> {
    if repo == session {
        return Ok(rules.to_vec());
    }
    let whole = shown_path(repo, None);
    if Path::new(&whole) != repo {
        return Err(format!(
            "the path {} cannot stand in a permission rule",
            repo.display()
        ));
    }
    let repo = shown_path(repo, Some(session));
    let review = format!("{repo}/.claude/worktrees/review/*");
    let of_review = REVIEW_COMMANDS
        .iter()
        .map(|command| format!("Bash(git -C {review} {command})"));
    Ok(rules
        .iter()
        .map(|rule| rule_from(rule, &repo, &whole))
        .chain([DRAFTS.to_owned(), format!("Bash(cd {review})")])
        .chain(of_review)
        .collect())
}

fn rule_from(rule: &str, repo: &str, whole: &str) -> String {
    const REMOVE: &str = "Bash(git worktree remove ";
    if let Some(path) = rule.strip_prefix(REMOVE) {
        // With `-C` a relative path counts from the repository, so status prints the whole one.
        return format!("Bash(git -C {repo} worktree remove {whole}/{path}");
    }
    for head in ["Bash(cd ", "Bash(git -C ", "Bash(mkdir -p ", "Bash("] {
        if let Some(path) = rule.strip_prefix(head)
            && path.starts_with(".shipit/")
        {
            return format!("{head}{repo}/{path}");
        }
    }
    rule.strip_prefix("Bash(git ").map_or_else(
        || rule.to_owned(),
        |command| format!("Bash(git -C {repo} {command}"),
    )
}

pub(crate) const RECHECK_ON: &str = "recheck = true  # CI rechecks every pull request (shipit init --ci-job writes the job); false: no CI job";
const RECHECK_OFF: &str =
    "recheck = false  # no CI job: every pull request summary says checked locally, not rechecked";

// `pack` is the starting setup's `[agents]` table. The base and the check line are quoted as JSON
// strings, which are TOML strings too.
pub(crate) fn starting_setup(
    base: &BranchName,
    pack: &str,
    check: Option<&str>,
    recheck: bool,
) -> String {
    let base = json_string(base.as_str());
    let check = match check {
        Some(line) => format!(
            "check = [{}]  # your check commands, in order; shipit coverage confirms the tests the done-when maps name",
            json_string(line)
        ),
        None => "check = []  # your check commands, in order; wrap the test run as \"shipit coverage -- <test command>\"".to_owned(),
    };
    let recheck = if recheck { RECHECK_ON } else { RECHECK_OFF };
    let addons = format!(
        "# addons = [{}]  # optional rules for the code; shipit pack prints them",
        comma_list(Addon::all().iter().map(|addon| json_string(addon.name())))
    );
    format!(
        "version = 1\n\
         \n\
         [gate]\n\
         base = {base}\n\
         max_files = 60\n\
         {check}\n\
         {recheck}\n\
         \n\
         [gate.environment]\n\
         prefix = []  # for example [\"nix\", \"develop\", \"--command\"]\n\
         \n\
         {pack}\n\
         [packs]\n\
         domain = \"coding\"\n\
         {addons}\n\
         \n\
         [owner]\n\
         max_lines = 30\n\
         status_update_max_lines = 10\n\
         example_max_lines = 15\n"
    )
}

pub(crate) fn ci_job(template: &str, base: &BranchName) -> String {
    template.replace("BASE_BRANCH", &json_string(base.as_str()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HookMode {
    Full,
    NoHook,
    HookOnly,
}

// `LeadsOutside`: `.claude` is there and its real place is not in the project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SettingsFile {
    Missing,
    Exists,
    LeadsOutside,
}

#[derive(Debug)]
pub(crate) struct InitFacts {
    pub(crate) setup_exists: bool,
    pub(crate) settings: SettingsFile,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct InitSteps {
    pub(crate) write_setup: bool,
    pub(crate) write_settings: bool,
    pub(crate) hook: bool,
}

// Every refusal is decided here, before the first file is written.
pub(crate) fn init_plan(facts: &InitFacts, mode: HookMode) -> Result<InitSteps, Failure> {
    let write_setup = mode != HookMode::HookOnly;
    if write_setup && facts.setup_exists {
        return Err(Failure::no(
            "a setup file already exists; init never overwrites it (in a new clone, run shipit init --hook-only)",
        ));
    }
    Ok(InitSteps {
        write_setup,
        write_settings: write_setup && facts.settings == SettingsFile::Missing,
        hook: mode != HookMode::NoHook,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Start {
    NoCommits,
    NoOrigin,
    Pushed,
}

// What init did about `.claude/settings.json`, as the next lines tell it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Settings {
    Written { test_rule: bool },
    Kept,
    LeadsOutside,
}

impl Settings {
    pub(crate) const fn of(file: SettingsFile, test_rule: bool) -> Self {
        match file {
            SettingsFile::Missing => Self::Written { test_rule },
            SettingsFile::Exists => Self::Kept,
            SettingsFile::LeadsOutside => Self::LeadsOutside,
        }
    }
}

#[derive(Debug)]
pub(crate) struct Adoption {
    pub(crate) start: Start,
    pub(crate) wrote_check: bool,
    pub(crate) recheck: bool,
    pub(crate) settings: Settings,
    pub(crate) other_files: bool,
}

pub(crate) fn next_lines(base: &BranchName, adoption: &Adoption) -> Vec<String> {
    let mut lines = Vec::new();
    match adoption.start {
        Start::NoCommits => lines.push(format!(
            "No commits yet: make a first commit on {base} (for example a README) and push it, then go on."
        )),
        Start::NoOrigin => lines.push(format!(
            "No origin/{base} yet: push {base} first, so check and CI compare with it."
        )),
        Start::Pushed => {}
    }
    lines.push(format!(
        "Next: one adoption pull request on adopt/shipit, made from {base}, with {SETUP_PATH}, {SETTINGS_FILE} and, with the CI job, {CI_FILE} alone."
    ));
    lines.push(if adoption.recheck {
        format!(
            "Write the CI job: shipit init --ci-job --base {base}, then set SHIPIT_COMMIT in {CI_FILE} to a ShipIt commit hash."
        )
    } else {
        "No CI job: gate.recheck is false, so every pull request summary says checked locally, not rechecked (docs/setup.md)."
            .to_owned()
    });
    lines.push(if adoption.wrote_check {
        format!(
            "Then add your other checks to check in {SETUP_PATH} (the test run is there, wrapped in shipit coverage)."
        )
    } else {
        format!(
            "Then fill in check in {SETUP_PATH}, with the test run wrapped as \"shipit coverage -- <test command>\"."
        )
    });
    lines.push(match adoption.settings {
        Settings::Written { test_rule: true } => format!(
            "{SETTINGS_FILE} holds the permission list and a rule for the test command; a rule for the project's program, such as Bash(./greet.sh *), is optional: without it the program's commands ask (docs/claude-code.md, Permissions the skills need)."
        ),
        Settings::Written { test_rule: false } => format!(
            "{SETTINGS_FILE} holds the permission list; the rules for the test command and the program, such as Bash(./test.sh *) and Bash(./greet.sh *), are optional: without them those commands ask (docs/claude-code.md, Permissions the skills need)."
        ),
        Settings::Kept => format!(
            "Kept {SETTINGS_FILE}: init never overwrites it; add the rules of the permission list to it (docs/claude-code.md, Permissions the skills need)."
        ),
        Settings::LeadsOutside => format!(
            "Not written: .claude leads outside the project; {SETTINGS_FILE} needs the permission list (docs/claude-code.md, Permissions the skills need)."
        ),
    });
    if adoption.other_files {
        lines.push(format!(
            "A file named above to commit or to change goes first, in a pull request of its own on adopt/hooks (a changed file makes shipit check exit 3); after it merges, make adopt/shipit from the updated {base}."
        ));
    }
    lines.push(
        "Commit those files on adopt/shipit, run shipit check, push with git push -u origin adopt/shipit (the folder must be trusted once in an interactive session) and open the pull request; the owner reads the three files and merges it."
            .to_owned(),
    );
    lines.push(format!(
        "A branch with no commits beyond {base} exits 2 in shipit check: commit first, or pass --base {base}."
    ));
    lines
}

// None when every tool is there; a tool that gave no answer is not missing.
pub(crate) fn tools_line(tools: &[(String, ToolState)]) -> Option<String> {
    let missing: Vec<&str> = tools
        .iter()
        .filter(|(_tool, state)| *state == ToolState::Missing)
        .map(|(tool, _state)| tool.as_str())
        .collect();
    (!missing.is_empty()).then(|| {
        format!(
            "tools missing: {} (shipit doctor shows all)",
            comma_list(missing)
        )
    })
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::json;

    use super::*;
    use crate::pure::setup::{parse_setup, toml_table};
    use crate::pure::testing::name;
    use crate::pure::tests_ran::is_coverage_line;

    fn base_name() -> impl Strategy<Value = BranchName> {
        "[a-zA-Z0-9\"\\\\/._é()-]{1,12}"
            .prop_filter_map("a branch name", |text| BranchName::parse(&text))
    }

    fn adoption(start: Start, wrote_check: bool, recheck: bool) -> Adoption {
        Adoption {
            start,
            wrote_check,
            recheck,
            settings: Settings::Kept,
            other_files: false,
        }
    }

    fn any_settings() -> impl Strategy<Value = Settings> {
        prop_oneof![
            Just(Settings::Written { test_rule: true }),
            Just(Settings::Written { test_rule: false }),
            Just(Settings::Kept),
            Just(Settings::LeadsOutside),
        ]
    }

    // Only `.permissions.allow`, and it holds strings.
    fn rules_of(text: &str) -> Result<Vec<String>, TestCaseError> {
        let value: serde_json::Value = serde_json::from_str(text)
            .map_err(|why| TestCaseError::fail(format!("not JSON: {why}")))?;
        prop_assert_eq!(value.as_object().map(serde_json::Map::len), Some(1));
        prop_assert_eq!(
            value
                .pointer("/permissions")
                .and_then(serde_json::Value::as_object)
                .map(serde_json::Map::len),
            Some(1)
        );
        value
            .pointer("/permissions/allow")
            .and_then(serde_json::Value::as_array)
            .and_then(|rules| {
                rules
                    .iter()
                    .map(|rule| rule.as_str().map(str::to_owned))
                    .collect::<Option<Vec<String>>>()
            })
            .ok_or_else(|| TestCaseError::fail("allow is not a list of strings"))
    }

    fn pack() -> &'static str {
        embedded(PACK_KEY).expect("the pack is embedded")
    }

    fn parsed(text: &str) -> serde_json::Value {
        let table = toml_table(text.as_bytes()).expect("TOML");
        let setup = parse_setup(&table).expect("a valid setup");
        serde_json::to_value(&setup).expect("JSON")
    }

    // How Claude Code matches: a `*` stands for any text, and a last ` *` also for none, but only
    // when it is the one `*` of the rule.
    fn allows(rule: &str, command: &str) -> bool {
        fn matches(rule: &str, text: &str) -> bool {
            match rule.split_once('*') {
                None => rule == text,
                Some((head, tail)) => text.strip_prefix(head).is_some_and(|rest| {
                    (0..=rest.len())
                        .filter_map(|at| rest.get(at..))
                        .any(|rest| matches(tail, rest))
                }),
            }
        }
        let rule = rule
            .strip_prefix("Bash(")
            .and_then(|rule| rule.strip_suffix(')'));
        rule.is_some_and(|rule| {
            let bare = rule.strip_suffix(" *").filter(|head| !head.contains('*'));
            matches(rule, command) || bare == Some(command)
        })
    }

    const IN_REPOSITORY: [&str; 20] = [
        "status --short",
        "log -1",
        "diff --stat",
        "show HEAD",
        "rev-parse HEAD",
        "fetch origin",
        "grep -n x",
        "worktree add .shipit/wt/demo/beta slice/demo/beta",
        "worktree list --porcelain",
        "branch -d worktree-agent-a1",
        "switch -c adopt/shipit",
        "switch -c plain/x",
        "switch slice/demo/beta",
        "checkout slice/demo/beta",
        "switch --detach abc",
        "add x",
        "commit -m x",
        "push -u origin slice/demo/beta",
        "push -u origin plain/x",
        "push -u origin adopt/shipit",
    ];
    const READS: [&str; 9] = [
        "status",
        "status --short",
        "diff",
        "diff --stat",
        "log",
        "log -1",
        "show",
        "show HEAD",
        "grep -n x",
    ];
    const IN_WORKTREE: [&str; 7] = [
        "add x",
        "commit -m x",
        "rm x",
        "mv x y",
        "checkout slice/demo/old -- x",
        "rebase --continue",
        "rebase --abort",
    ];

    // A command in the repository, at least one for each rule, and its form from another folder,
    // where `r` names the repository and `w` is its whole path. The ones of a reviewer's worktree
    // that ShipIt makes have no form in the repository.
    fn rows(
        base: &BranchName,
        test: Option<&str>,
        r: &str,
        w: &str,
    ) -> Vec<(Option<String>, String)> {
        let same = |command: &str| (Some(command.to_owned()), command.to_owned());
        let git = |rest: &str| (Some(format!("git {rest}")), format!("git -C {r} {rest}"));
        let work = |rest: &str| {
            let there = format!("git -C {r}/.shipit/wt/demo/beta {rest}");
            (Some(format!("git -C .shipit/wt/demo/beta {rest}")), there)
        };
        let review = |rest: &str| {
            let there = format!("git -C {r}/.claude/worktrees/review/demo/beta/r1 {rest}");
            (None, there)
        };
        let mut rows = vec![
            same("shipit status --goal demo"),
            same("gh pr create --title x"),
            same("gh pr view 1"),
            same("gh pr diff 1"),
            (
                Some("git worktree remove .claude/worktrees/agent-a1 --force".to_owned()),
                format!("git -C {r} worktree remove {w}/.claude/worktrees/agent-a1 --force"),
            ),
            (
                Some("cd .shipit/wt/demo/beta".to_owned()),
                format!("cd {r}/.shipit/wt/demo/beta"),
            ),
            (
                Some("mkdir -p .shipit/td/beta".to_owned()),
                format!("mkdir -p {r}/.shipit/td/beta"),
            ),
            (
                Some("mkdir -p .shipit/drive/beta".to_owned()),
                format!("mkdir -p {r}/.shipit/drive/beta"),
            ),
            (
                Some(".shipit/drive/beta/greet.sh x".to_owned()),
                format!("{r}/.shipit/drive/beta/greet.sh x"),
            ),
            (
                None,
                format!("cd {r}/.claude/worktrees/review/demo/beta/r1"),
            ),
            // The session's own drafts folder; the slice's repository has one too.
            same("mkdir -p .shipit/td/beta"),
        ];
        rows.extend(test.map(|test| same(&format!("{test} --one"))));
        let switch = format!("switch {base}");
        let forward = format!("merge --ff-only origin/{base}");
        let rebase = format!("rebase origin/{base}");
        rows.extend(
            IN_REPOSITORY
                .into_iter()
                .chain([&*switch, &*forward])
                .map(git),
        );
        rows.extend(
            READS
                .into_iter()
                .chain(IN_WORKTREE)
                .chain([&*rebase])
                .map(work),
        );
        rows.extend(
            READS
                .into_iter()
                .chain(["switch --detach slice/demo/beta"])
                .map(review),
        );
        rows
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn the_rules_for_another_folder_allow_each_command_moved_there(
            base in "[a-z][a-z0-9/-]{0,8}[a-z]".prop_filter_map("a branch name", |text| BranchName::parse(&text)),
            test in proptest::option::of(prop_oneof![Just("cargo test"), Just("./test.sh")]),
            session in "/[a-z]{1,4}(/[a-z.]{1,4}[a-z]){0,2}",
            (name, other) in ("[a-z]{1,4}(/[a-z]{1,4})?", "[A-Z]{1,4}"),
            below in any::<bool>(),
            odd in prop_oneof![Just(' '), Just('('), Just('*'), Just('\'')],
        ) {
            let session = Path::new(&session);
            // The repository's path as a command of the session names it, and whole.
            let place = |name: &str| {
                let whole = if below { session.join(name) } else { Path::new("/else/where").join(name) };
                let shown = if below { name.to_owned() } else { whole.display().to_string() };
                (whole, shown)
            };
            let rules = permission_rules(&base, test);
            let (repo, shown) = place(&name);
            let moved = rules_from(&rules, &repo, session).map_err(TestCaseError::fail)?;
            let rows = rows(&base, test, &shown, &repo.display().to_string());
            for (here, there) in &rows {
                if let Some(here) = here {
                    prop_assert!(rules.iter().any(|rule| allows(rule, here)), "{}", here);
                }
                prop_assert!(moved.iter().any(|rule| allows(rule, there)), "{}", there);
            }
            let commands = |rule: &&String| rule.starts_with("Bash(");
            for rule in rules.iter().filter(commands) {
                let named = rows.iter().filter_map(|(here, _)| here.as_ref()).any(|here| allows(rule, here));
                prop_assert!(named, "no command of the table for {}", rule);
            }
            for rule in moved.iter().filter(commands) {
                prop_assert!(rows.iter().any(|(_, there)| allows(rule, there)), "{}", rule);
            }
            prop_assert!(moved.contains(&PLUGIN_READ.to_owned()));
            let (elsewhere, other) = place(&other);
            for (_, there) in self::rows(&base, test, &other, &elsewhere.display().to_string()) {
                let by = moved.iter().find(|rule| rule.starts_with("Bash(git ") && allows(rule, &there));
                prop_assert_eq!(by, None, "{}", there);
            }
            prop_assert_eq!(rules_from(&rules, &repo, &repo), Ok(rules.clone()));
            let odd = session.join(format!("a{odd}b"));
            prop_assert_eq!(
                rules_from(&rules, &odd, session),
                Err(format!("the path {} cannot stand in a permission rule", odd.display()))
            );
        }

        #[test]
        fn starting_setup_parses_for_any_base(
            base in base_name(),
            files in proptest::collection::vec("[A-Za-z.]{1,10}", 0..4),
            cargo in any::<bool>(),
            recheck in any::<bool>(),
        ) {
            let mut files = files;
            if cargo {
                files.push("Cargo.toml".to_owned());
            }
            let text = starting_setup(&base, pack(), test_check(None, &files).as_deref(), recheck);
            prop_assert!(text.contains("\nexample_max_lines = 15\n"));
            let setup = parsed(&text);
            prop_assert_eq!(setup.pointer("/gate/base"), Some(&json!(base.as_str())));
            prop_assert_eq!(setup.pointer("/gate/recheck"), Some(&json!(recheck)));
            prop_assert_eq!(
                setup.pointer("/packs"),
                Some(&json!({"domain": "coding", "addons": []}))
            );
            prop_assert_eq!(setup.pointer("/gate/max_files"), Some(&json!(60)));
            prop_assert_eq!(setup.pointer("/agents/parallel/slices"), Some(&json!(5)));
            prop_assert_eq!(setup.pointer("/agents/parallel/agents"), Some(&json!(10)));
            let wanted = if files.iter().any(|name| name == "Cargo.toml") {
                json!(["shipit coverage -- cargo test"])
            } else {
                json!([])
            };
            prop_assert_eq!(setup.pointer("/gate/check"), Some(&wanted));
        }

        #[test]
        fn a_test_command_is_one_line_of_text(
            text in prop_oneof![
                "\\PC{0,8}[\\p{Cc}\\s]{0,2}\\PC{0,8}",
                any::<String>(),
            ],
        ) {
            let trimmed = text.trim();
            let ok = !trimmed.is_empty() && !trimmed.chars().any(char::is_control);
            prop_assert_eq!(
                TestCommand::parse(&text).map(|command| command.as_str().to_owned()),
                ok.then(|| trimmed.to_owned())
            );
        }

        #[test]
        fn a_given_test_command_is_written_wrapped_in_coverage(
            base in base_name(),
            command in "[^\\p{Cc}]{1,40}".prop_filter_map("a test command", |text| TestCommand::parse(&text)),
            cargo in any::<bool>(),
            recheck in any::<bool>(),
        ) {
            let files = if cargo { vec!["Cargo.toml".to_owned()] } else { Vec::new() };
            let line = test_check(Some(&command), &files);
            prop_assert_eq!(line.clone(), Some(format!("shipit coverage -- {}", command.as_str())));
            let line = line.unwrap_or_default();
            prop_assert!(is_coverage_line(&line));
            let setup = parsed(&starting_setup(&base, pack(), Some(&line), recheck));
            prop_assert_eq!(setup.pointer("/gate/check"), Some(&json!([line])));
        }

        #[test]
        fn the_commented_addons_line_names_every_addon_and_parses_uncommented(
            base in base_name(),
            recheck in any::<bool>(),
        ) {
            let text = starting_setup(&base, pack(), None, recheck);
            let lines: Vec<&str> = text.lines().collect();
            let at: Vec<usize> = lines
                .iter()
                .enumerate()
                .filter(|(_, line)| line.starts_with("# addons = "))
                .map(|(at, _)| at)
                .collect();
            let [at] = at.as_slice() else {
                return Err(TestCaseError::fail("not exactly one addons line"));
            };
            let before = at.checked_sub(1).and_then(|before| lines.get(before));
            prop_assert_eq!(before, Some(&"domain = \"coding\""));
            let all = Addon::all();
            let line = lines.get(*at).copied().unwrap_or_default();
            for addon in &all {
                prop_assert!(line.contains(&json_string(addon.name())));
            }
            let uncommented = lines
                .iter()
                .enumerate()
                .map(|(index, line)| if index == *at { line.get(2..).unwrap_or_default() } else { line })
                .collect::<Vec<&str>>()
                .join("\n");
            let setup = parsed(&uncommented);
            let names: Vec<&str> = all.iter().map(|addon| addon.name()).collect();
            prop_assert_eq!(setup.pointer("/packs/addons"), Some(&json!(names)));
        }

        #[test]
        fn choose_base_rule(
            given in proptest::option::of("[a-z]{1,4}"),
            origin in proptest::option::of("[a-z]{1,4}"),
            locals in proptest::collection::vec("[a-z]{1,4}", 0..3),
            unborn in proptest::option::of("[a-z]{1,4}"),
        ) {
            let origin_head = origin.as_ref().map(|name| format!("origin/{name}"));
            let chosen = choose_base(
                given.as_deref().and_then(BranchName::parse),
                origin_head.as_deref(),
                &locals,
                unborn.as_deref(),
            );
            let expected = given
                .or(origin)
                .or(match locals.as_slice() {
                    [only] => Some(only.clone()),
                    _ => None,
                })
                .or(unborn);
            prop_assert_eq!(chosen.map(|base| base.to_string()), expected);
        }

        #[test]
        fn init_plan_refuses_before_any_step(
            exists in any::<bool>(),
            mode in prop_oneof![
                Just(HookMode::Full), Just(HookMode::NoHook), Just(HookMode::HookOnly),
            ],
            settings in prop_oneof![
                Just(SettingsFile::Missing),
                Just(SettingsFile::Exists),
                Just(SettingsFile::LeadsOutside),
            ],
        ) {
            let planned = init_plan(&InitFacts { setup_exists: exists, settings }, mode);
            if exists && mode != HookMode::HookOnly {
                prop_assert_eq!(planned.map_err(|failure| failure.exit.code()), Err(1));
            } else {
                prop_assert_eq!(planned, Ok(InitSteps {
                    write_setup: mode != HookMode::HookOnly,
                    write_settings: mode != HookMode::HookOnly && settings == SettingsFile::Missing,
                    hook: mode != HookMode::NoHook,
                }));
            }
        }

        #[test]
        fn ci_job_quotes_the_base(base in base_name()) {
            let template = embedded(CI_KEY).expect("the CI job is embedded");
            let job = ci_job(template, &base);
            prop_assert!(!job.contains("BASE_BRANCH"));
            let wanted = format!("branches: [{}]", json_string(base.as_str()));
            prop_assert!(job.contains(&wanted));
        }

        #[test]
        fn the_permission_list_is_the_main_list_with_the_base_and_the_test_rule(
            base in base_name(),
            command in proptest::option::of(prop_oneof!["[^\\p{Cc}]{1,20}", "[a-z ]{1,10}"]),
        ) {
            let main = rules_of(&permission_list(&name("main"), None))?;
            let list = rules_of(&permission_list(&base, command.as_deref()))?;
            prop_assert!(main.iter().all(|rule| !rule.contains("./test.sh") && !rule.contains("./greet.sh")));
            prop_assert!(main.iter().any(|rule| rule == "Bash(git push -u origin adopt/*)"));
            prop_assert_eq!(main.last().map(String::as_str), Some("Read(~/.claude/plugins/cache/shipit/**)"));
            let rule = command.as_deref().and_then(test_rule);
            let plain = command.as_deref().is_some_and(|text| !text.contains(['(', ')', '*']));
            prop_assert_eq!(rule.is_some(), plain);
            if let (Some(text), Some(rule)) = (&command, &rule) {
                prop_assert_eq!(rule, &format!("Bash({text} *)"));
            }
            let plain_base = !base.as_str().contains(['(', ')']);
            let mut wanted: Vec<String> = main
                .iter()
                .filter_map(|rule| match rule.as_str() {
                    "Bash(git switch main)" => plain_base.then(|| format!("Bash(git switch {base})")),
                    "Bash(git merge --ff-only origin/main)" => {
                        plain_base.then(|| format!("Bash(git merge --ff-only origin/{base})"))
                    }
                    "Bash(git -C .shipit/wt/* rebase origin/main)" => plain_base
                        .then(|| format!("Bash(git -C .shipit/wt/* rebase origin/{base})")),
                    other => Some(other.to_owned()),
                })
                .collect();
            // where `Bash(./test.sh *)` stands in docs/claude-code.md: before the plugin read
            let at = wanted.len().saturating_sub(1);
            wanted.splice(at..at, rule);
            prop_assert_eq!(list, wanted);
        }

        #[test]
        fn no_bash_rule_holds_a_parenthesis_inside_its_own(
            base in base_name(),
            command in proptest::option::of("[a-z() *]{1,10}"),
        ) {
            let list = rules_of(&permission_list(&base, command.as_deref()))?;
            for rule in list.iter().filter_map(|rule| rule.strip_prefix("Bash(")) {
                let body = rule.strip_suffix(')').unwrap_or_default();
                prop_assert!(!body.is_empty() && !body.contains(['(', ')']));
            }
        }

        #[test]
        fn the_permission_list_makes_only_adopt_and_plain_branches(
            base in base_name(),
            command in proptest::option::of("[a-z ]{1,10}"),
        ) {
            let list = rules_of(&permission_list(&base, command.as_deref()))?;
            let making: Vec<&str> = list
                .iter()
                .map(String::as_str)
                .filter(|rule| rule.contains("git switch -c") || rule.contains("git checkout -b"))
                .collect();
            prop_assert_eq!(making, vec!["Bash(git switch -c adopt/*)", "Bash(git switch -c plain/*)"]);
        }

        #[test]
        fn the_next_lines_name_one_adoption_pull_request(
            base in base_name(),
            wrote in any::<bool>(),
            recheck in any::<bool>(),
            settings in any_settings(),
            other_files in any::<bool>(),
        ) {
            let lines = |start| {
                next_lines(&base, &Adoption { start, wrote_check: wrote, recheck, settings, other_files })
            };
            let common = lines(Start::Pushed);
            let none = lines(Start::NoCommits);
            prop_assert!(none.first().is_some_and(|line| line.starts_with("No commits yet: ")));
            prop_assert_eq!(none.get(1..), Some(common.as_slice()));
            let unpushed = lines(Start::NoOrigin);
            prop_assert!(unpushed.first().is_some_and(|line| line.starts_with("No origin/")));
            prop_assert_eq!(unpushed.get(1..), Some(common.as_slice()));
            let starting = |line: &&String| line.starts_with("Next: one adoption pull request");
            prop_assert_eq!(common.iter().filter(starting).count(), 1);
            prop_assert!(common.first().is_some_and(|line| line.starts_with("Next: one adoption pull request on adopt/shipit, made from ")));
            for banned in ["pull request 1", "pull request 2", "pull request 3", "the owner creates", "the owner pushes"] {
                prop_assert!(common.iter().all(|line| !line.contains(banned)), "{}", banned);
            }
            let commit = common.iter().position(|line| line.starts_with("Commit those files on adopt/shipit"));
            prop_assert!(commit.is_some());
            let commit_line = commit.and_then(|at| common.get(at)).map(String::as_str).unwrap_or_default();
            prop_assert!(commit_line.contains("git push -u origin adopt/shipit"));
            let settings_start = match settings {
                Settings::Written { test_rule: true } => ".claude/settings.json holds the permission list and a rule for the test command",
                Settings::Written { test_rule: false } => ".claude/settings.json holds the permission list; the rules for the test command and the program",
                Settings::Kept => "Kept .claude/settings.json: init never overwrites it",
                Settings::LeadsOutside => "Not written: .claude leads outside the project",
            };
            prop_assert!(common.get(3).is_some_and(|line| line.starts_with(settings_start)));
            prop_assert!(common.get(3).is_some_and(|line| line.contains("(docs/claude-code.md, Permissions the skills need)")));
            let hooks = common
                .iter()
                .position(|line| line.contains("in a pull request of its own on adopt/hooks"));
            prop_assert_eq!(hooks.is_some(), other_files);
            prop_assert!(hooks.is_none_or(|at| Some(at) < commit));
            let check_line = common.get(2).map(String::as_str).unwrap_or_default();
            prop_assert_eq!(check_line.contains("fill in check in"), !wrote);
            prop_assert_eq!(
                check_line.contains("the test run is there, wrapped in shipit coverage"),
                wrote
            );
        }

        #[test]
        fn the_next_lines_offer_the_ci_job_iff_recheck_is_on(
            base in base_name(),
            start in prop_oneof![
                Just(Start::NoCommits),
                Just(Start::NoOrigin),
                Just(Start::Pushed),
            ],
            wrote in any::<bool>(),
            recheck in any::<bool>(),
        ) {
            let lines = next_lines(&base, &adoption(start, wrote, recheck));
            let on = next_lines(&base, &adoption(start, wrote, true));
            prop_assert_eq!(
                lines.iter().any(|line| line.contains("shipit init --ci-job")),
                recheck
            );
            if !recheck {
                let off = "No CI job: gate.recheck is false, so every pull request summary says checked locally, not rechecked (docs/setup.md).";
                prop_assert!(lines.iter().any(|line| line == off));
                prop_assert!(lines.iter().all(|line| !line.contains("pull request 3")));
                let others: Vec<&String> = lines.iter().filter(|line| *line != off).collect();
                let kept: Vec<&String> = on
                    .iter()
                    .filter(|line| !line.contains("shipit init --ci-job"))
                    .collect();
                prop_assert_eq!(others, kept);
            }
        }

        #[test]
        fn only_a_missing_tool_is_listed(
            states in proptest::collection::vec(
                prop_oneof![
                    Just(ToolState::Missing),
                    Just(ToolState::NoAnswer),
                    "[a-z]{1,4}".prop_map(ToolState::Have),
                ],
                0..6,
            ),
        ) {
            let tools: Vec<(String, ToolState)> = states
                .iter()
                .enumerate()
                .map(|(at, state)| (format!("t{at}"), state.clone()))
                .collect();
            let line = tools_line(&tools);
            let missing: Vec<String> = tools
                .iter()
                .filter(|(_tool, state)| *state == ToolState::Missing)
                .map(|(tool, _state)| tool.clone())
                .collect();
            prop_assert_eq!(line.is_some(), !missing.is_empty());
            for tool in &tools {
                let listed = line.as_deref().is_some_and(|text| text.contains(&tool.0));
                prop_assert_eq!(listed, missing.contains(&tool.0));
            }
        }
    }

    #[test]
    fn the_embedded_files_are_there_and_the_hook_is_the_owner_line() {
        for key in [
            PACK_KEY,
            CI_KEY,
            HOOK_KEY,
            LEFTHOOK_KEY,
            PRE_COMMIT_KEY,
            COMMIT_HOOK_KEY,
            LEFTHOOK_COMMIT_KEY,
            PRE_COMMIT_COMMIT_KEY,
        ] {
            assert!(embedded(key).is_some_and(|text| !text.is_empty()), "{key}");
        }
        assert_eq!(embedded("nope"), None);
        let hook = embedded(HOOK_KEY).expect("embedded");
        let lines: Vec<&str> = hook.lines().collect();
        assert_eq!(lines.first(), Some(&"#!/bin/sh"));
        assert_eq!(lines.get(1), Some(&"# installed by shipit init"));
        assert_eq!(lines.get(2), Some(&crate::pure::hooks::GUARDED_LINE));
        assert_eq!(lines.len(), 3);
    }

    #[test]
    fn the_pack_values_reach_the_setup() {
        let setup = parsed(&starting_setup(&name("main"), pack(), None, true));
        assert_eq!(
            setup.pointer("/agents/order"),
            Some(&json!(["haiku", "sonnet", "opus", "fable"]))
        );
        assert_eq!(
            setup.pointer("/agents/roles/maker/models"),
            Some(&json!(["sonnet", "opus"]))
        );
        assert_eq!(
            setup.pointer("/agents/roles/maker/default"),
            Some(&json!("sonnet:medium"))
        );
        assert_eq!(
            setup.pointer("/agents/roles/build_plan_reviewer/models"),
            Some(&json!(["opus", "fable"]))
        );
        assert_eq!(
            setup.pointer("/agents/roles/build_plan_reviewer/risky"),
            Some(&json!("fable:high"))
        );
        assert_eq!(setup.pointer("/agents/other_vendors"), Some(&json!([])));
    }
}
