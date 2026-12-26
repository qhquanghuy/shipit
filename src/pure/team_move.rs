use std::path::Path;

use toml::Value;

use crate::pure::base::BranchName;
use crate::pure::branch::slice_branch;
use crate::pure::goal::GoalName;
use crate::pure::init::RECHECK_ON;
use crate::pure::roadmap::SliceName;
use crate::pure::setup::toml_table;
use crate::pure::text::comma_list;

// The exclude line of init --private that keeps the drafts and slice worktrees out of git status.
pub(crate) const SHIPIT_EXCLUDE: &str = ".shipit/";

const RECHECK_REFUSED: &str = "cannot take gate.recheck = false out of .git/shipit/setup.toml: write it as the line recheck = false in its [gate] table with shipit store put setup; init writes nothing";

// The name of the table a header line opens; an array of tables reads as a name that starts with `[`.
fn header(line: &str) -> Option<&str> {
    let rest = line.trim_start().strip_prefix('[')?;
    rest.split_once(']').map(|(name, _)| name.trim())
}

fn is_recheck(line: &str) -> bool {
    line.trim_start()
        .split_once('=')
        .is_some_and(|(key, _)| key.trim() == "recheck")
}

fn line_end(line: &str) -> &'static str {
    if line.ends_with("\r\n") {
        "\r\n"
    } else if line.ends_with('\n') {
        "\n"
    } else {
        ""
    }
}

// Only the one `recheck` line of the `[gate]` table is replaced, and the result must read as the
// private table with `gate.recheck` true: any other form is refused, never guessed.
pub(crate) fn team_setup(private: &str, recheck: bool) -> Result<String, String> {
    if !recheck {
        return Ok(private.to_owned());
    }
    let refused = || RECHECK_REFUSED.to_owned();
    let lines: Vec<&str> = private.split_inclusive('\n').collect();
    let mut table = None;
    let mut found = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        if let Some(name) = header(line) {
            table = Some(name);
        } else if table == Some("gate") && is_recheck(line) {
            found.push(index);
        }
    }
    let [at] = found.as_slice() else {
        return Err(refused());
    };
    let mut text = String::with_capacity(private.len());
    for (index, line) in lines.iter().enumerate() {
        if index == *at {
            text.push_str(RECHECK_ON);
            text.push_str(line_end(line));
        } else {
            text.push_str(line);
        }
    }
    let mut want = toml_table(private.as_bytes()).map_err(|_why| refused())?;
    let Some(Value::Table(gate)) = want.get_mut("gate") else {
        return Err(refused());
    };
    gate.insert("recheck".to_owned(), Value::Boolean(true));
    let got = toml_table(text.as_bytes()).map_err(|_why| refused())?;
    (got == want).then_some(text).ok_or_else(refused)
}

// `Waiting`: the tree lacks a base file that a pull request still carries. `Unstaged`: the tree
// holds a base file as the private map gives it and the index lacks it, so a take-over that stopped
// before its staging is done again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Target {
    Missing,
    Same,
    Differs,
    Waiting,
    Unstaged,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CarryTo {
    Base,
    Worktree(GoalName, SliceName),
}

// `label` is the path from the top of the main working copy; `text` is what is written there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Carry {
    pub(crate) label: String,
    pub(crate) text: String,
    pub(crate) to: CarryTo,
    pub(crate) target: Target,
}

// `no_worktree`: running slices whose map has no worktree to go to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TakeOver {
    pub(crate) exclude: bool,
    pub(crate) carries: Vec<Carry>,
    pub(crate) no_worktree: Vec<(GoalName, SliceName)>,
}

// No goal's `coverage_branch` gives this name, so `shipit complete` never reads or cleans it.
pub(crate) const TAKE_OVER_BRANCH: &str = "plain/private-coverage-maps";

pub(crate) const TAKE_OVER_BODY: &str = "shipit init wrote the coverage maps that a private setup kept in the git folder as committed files, so that CI guards their tests.";

pub(crate) fn take_over_title(goals: &[GoalName]) -> String {
    format!(
        "Coverage: the private coverage maps of {} as committed files (shipit init)",
        comma_list(goals)
    )
}

// The refusals of `shipit init` while the team setup is not where the take-over runs.
pub(crate) fn base_only(base: &BranchName) -> String {
    format!(
        "the team setup counts here, and shipit init takes over what the private setup left only on the base branch {base}: git switch {base}, then shipit init; init writes nothing"
    )
}

pub(crate) fn not_brought_up(base: &BranchName) -> String {
    format!(
        "the team setup is merged on origin/{base} and not yet on the local {base}: run git switch {base} and git merge --ff-only origin/{base}, then shipit init; init writes nothing"
    )
}

pub(crate) fn main_only(main: &Path) -> String {
    format!(
        "the team setup counts here, and shipit init takes over what the private setup left only in the main working copy {}; init writes nothing",
        main.display()
    )
}

// The branch may be a teammate's: only its owner deletes it.
pub(crate) fn adoption_open(base: &BranchName) -> String {
    format!(
        "a team setup is committed on adopt/shipit, and not yet on {base}: once its pull request is merged, run git fetch origin, git switch {base} and git merge --ff-only origin/{base}, then shipit init; if that branch is yours and you want to move again, delete it (local and on origin); init writes nothing"
    )
}

pub(crate) fn run_again_line(base: &BranchName) -> String {
    format!(
        "once the adoption pull request is merged, bring {base} up (git fetch origin, git switch {base}, git merge --ff-only origin/{base}) and run shipit init again: it writes the coverage maps of the private slices and goals as committed files"
    )
}

// Under a running slice's status line, with a committed setup: how its private map becomes a
// committed file.
pub(crate) fn running_line(goal: &GoalName, slice: &SliceName, base: &str) -> String {
    format!(
        "started with the private setup, and a setup is committed now: rebase it on {base}, run shipit init, which writes its map into its worktree as .shipit/coverage/{goal}/{slice}.toml, and commit that file on {}",
        slice_branch(goal, slice)
    )
}

// The status line while the take-over is pending, so that the lead runs init.
pub(crate) fn pending_line(base: &str) -> String {
    format!(
        "the private setup left files that the team setup takes over: run shipit init on {base} (docs/setup.md, Moving to the team setup)"
    )
}

fn carry_line(carry: &Carry) -> Option<String> {
    let label = &carry.label;
    match (carry.target, &carry.to) {
        (Target::Missing, CarryTo::Base) => {
            Some(format!("wrote {label} from the private coverage map"))
        }
        (Target::Missing, CarryTo::Worktree(goal, slice)) => Some(format!(
            "wrote {label}: commit it on {}",
            slice_branch(goal, slice)
        )),
        (Target::Differs, CarryTo::Base | CarryTo::Worktree(..)) => Some(format!(
            "kept {label}: it differs from the private coverage map, and init never overwrites it"
        )),
        (
            Target::Same | Target::Waiting | Target::Unstaged,
            CarryTo::Base | CarryTo::Worktree(..),
        ) => None,
    }
}

fn no_worktree_line(goal: &GoalName, slice: &SliceName) -> String {
    format!(
        "no worktree of {goal}/{slice} at .shipit/wt/{goal}/{slice}: its map stays in the git folder; add the worktree with git worktree add .shipit/wt/{goal}/{slice} {}, then shipit init, or delete its branch (local and on origin) if it was given up",
        slice_branch(goal, slice)
    )
}

impl TakeOver {
    // A target that differs is kept, and asks nothing more of init.
    pub(crate) fn pending(&self) -> bool {
        self.exclude
            || !self.no_worktree.is_empty()
            || self
                .carries
                .iter()
                .any(|carry| matches!(carry.target, Target::Missing | Target::Unstaged))
    }

    pub(crate) fn lines(&self) -> Vec<String> {
        let mut carries: Vec<&Carry> = self.carries.iter().collect();
        carries.sort_by_key(|carry| (carry.to != CarryTo::Base, carry.label.as_str()));
        let mut left = self.no_worktree.clone();
        left.sort();
        carries
            .into_iter()
            .filter_map(carry_line)
            .chain(
                left.iter()
                    .map(|(goal, slice)| no_worktree_line(goal, slice)),
            )
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use toml::Value;

    use super::*;
    use crate::pure::init::{PACK_KEY, embedded, starting_setup};
    use crate::pure::setup::toml_table;
    use crate::pure::testing::name;

    const REFUSED: &str = "cannot take gate.recheck = false out of .git/shipit/setup.toml: write it as the line recheck = false in its [gate] table with shipit store put setup; init writes nothing";
    const ON: &str = "recheck = true  # CI rechecks every pull request (shipit init --ci-job writes the job); false: no CI job";

    fn pack() -> &'static str {
        embedded(PACK_KEY).expect("the pack is embedded")
    }

    fn goal(n: u8) -> GoalName {
        let text = match n {
            0 => "demo",
            1 => "old",
            _ => "new",
        };
        GoalName::parse(text).expect("a goal name")
    }

    fn slice(n: u8) -> SliceName {
        let text = match n {
            0 => "alpha",
            1 => "beta",
            _ => "gamma",
        };
        SliceName::parse(text).expect("a slice name")
    }

    fn target(n: u8) -> Target {
        match n {
            0 => Target::Missing,
            1 => Target::Same,
            2 => Target::Differs,
            3 => Target::Waiting,
            _ => Target::Unstaged,
        }
    }

    // A fold when `slice` is None; a worktree target only for a slice.
    fn carry(goal_n: u8, slice_n: Option<u8>, worktree: bool, target_n: u8) -> Carry {
        let goal = goal(goal_n);
        let (label, to) = match slice_n.map(slice) {
            None => (format!(".shipit/coverage/{goal}.toml"), CarryTo::Base),
            Some(slice) if worktree => (
                format!(".shipit/wt/{goal}/{slice}/.shipit/coverage/{goal}/{slice}.toml"),
                CarryTo::Worktree(goal, slice),
            ),
            Some(slice) => (
                format!(".shipit/coverage/{goal}/{slice}.toml"),
                CarryTo::Base,
            ),
        };
        Carry {
            label,
            text: String::new(),
            to,
            target: target(target_n),
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        // `form`: the recheck line as init writes it, with no spaces, indented, or with no comment.
        // `broken`: 2 moves it to a dotted key at the top, 3 takes it out; both are refused.
        #[test]
        fn the_team_setup_is_the_private_one_with_recheck_on(
            base in "[a-z][a-z0-9-]{0,10}",
            check in proptest::option::of("[a-z][a-z ./-]{0,15}"),
            form in 0_u8..4,
            crlf in any::<bool>(),
            gate_comment in any::<bool>(),
            env_recheck in any::<bool>(),
            extra in proptest::collection::vec(
                prop_oneof![Just(""), Just("# a note"), Just("  # an indented note")],
                0..3,
            ),
            broken in 0_u8..4,
        ) {
            let start = starting_setup(&name(&base), pack(), check.as_deref(), false);
            // Each line, and whether it is the recheck line of [gate].
            let mut lines: Vec<(String, bool)> = Vec::new();
            for line in start.lines() {
                if line.starts_with('[') {
                    lines.extend(extra.iter().map(|note| ((*note).to_owned(), false)));
                }
                if line == "[gate]" && gate_comment {
                    lines.push(("[gate]  # the checks".to_owned(), false));
                } else if line.starts_with("recheck = false") {
                    let written = match form {
                        0 => line,
                        1 => "recheck=false",
                        2 => "    recheck = false  # indented",
                        _ => "recheck = false",
                    };
                    match broken {
                        2 => lines.insert(1, ("gate.recheck = false".to_owned(), false)),
                        3 => {}
                        _ => lines.push((written.to_owned(), true)),
                    }
                } else {
                    lines.push((line.to_owned(), false));
                    if line == "[gate.environment]" && env_recheck {
                        lines.push(("recheck = false".to_owned(), false));
                    }
                }
            }
            let end = if crlf { "\r\n" } else { "\n" };
            let joined = |team: bool| {
                let mut text = String::new();
                for (line, is_recheck) in &lines {
                    text.push_str(if team && *is_recheck { ON } else { line });
                    text.push_str(end);
                }
                text
            };
            let private = joined(false);
            prop_assert_eq!(team_setup(&private, false), Ok(private.clone()));
            let got = team_setup(&private, true);
            if broken >= 2 {
                prop_assert_eq!(got, Err(REFUSED.to_owned()));
            } else {
                let team = joined(true);
                prop_assert_eq!(&got, &Ok(team.clone()));
                let table = toml_table(team.as_bytes()).expect("the team text is TOML");
                prop_assert_eq!(
                    table.get("gate").and_then(|gate| gate.get("recheck")),
                    Some(&Value::Boolean(true))
                );
            }
        }

        #[test]
        fn a_take_over_writes_each_missing_file_once_and_never_over_one_that_differs(
            carries in proptest::collection::btree_map(
                (0_u8..3, proptest::option::of(0_u8..3), any::<bool>()),
                0_u8..5,
                0..8,
            ),
            no_worktree in proptest::collection::btree_set((0_u8..3, 0_u8..3), 0..3),
            exclude in any::<bool>(),
        ) {
            // A fold has no worktree target, so two keys can give one label: the last one counts.
            let carries: Vec<Carry> = carries
                .into_iter()
                .map(|((goal_n, slice_n, worktree), target_n)| {
                    let carry = carry(goal_n, slice_n, worktree, target_n);
                    (carry.label.clone(), carry)
                })
                .collect::<std::collections::BTreeMap<_, _>>()
                .into_values()
                .rev()
                .collect();
            let no_worktree: Vec<(GoalName, SliceName)> = no_worktree
                .into_iter()
                .rev()
                .map(|(goal_n, slice_n)| (goal(goal_n), slice(slice_n)))
                .collect();
            let plan = TakeOver {
                exclude,
                carries: carries.clone(),
                no_worktree: no_worktree.clone(),
            };
            let mut said: Vec<(bool, String, String)> = Vec::new();
            for carry in &carries {
                let label = &carry.label;
                let line = match (carry.target, &carry.to) {
                    (Target::Missing, CarryTo::Base) => Some(format!("wrote {label} from the private coverage map")),
                    (Target::Missing, CarryTo::Worktree(goal, slice)) => {
                        Some(format!("wrote {label}: commit it on slice/{goal}/{slice}"))
                    }
                    (Target::Differs, CarryTo::Base | CarryTo::Worktree(..)) => Some(format!(
                        "kept {label}: it differs from the private coverage map, and init never overwrites it"
                    )),
                    (
                        Target::Same | Target::Waiting | Target::Unstaged,
                        CarryTo::Base | CarryTo::Worktree(..),
                    ) => None,
                };
                if let Some(line) = line {
                    said.push((carry.to != CarryTo::Base, label.clone(), line));
                }
            }
            said.sort();
            let mut left = no_worktree.clone();
            left.sort();
            let wanted: Vec<String> = said
                .into_iter()
                .map(|(_, _, line)| line)
                .chain(left.iter().map(|(goal, slice)| format!(
                    "no worktree of {goal}/{slice} at .shipit/wt/{goal}/{slice}: its map stays in the git folder; add the worktree with git worktree add .shipit/wt/{goal}/{slice} slice/{goal}/{slice}, then shipit init, or delete its branch (local and on origin) if it was given up"
                )))
                .collect();
            prop_assert_eq!(plan.lines(), wanted);
            let missing = carries
                .iter()
                .any(|carry| matches!(carry.target, Target::Missing | Target::Unstaged));
            prop_assert_eq!(plan.pending(), exclude || missing || !no_worktree.is_empty());
            let after = TakeOver {
                exclude: false,
                carries: carries
                    .into_iter()
                    .map(|carry| Carry {
                        target: if matches!(carry.target, Target::Missing | Target::Unstaged) {
                            Target::Same
                        } else {
                            carry.target
                        },
                        ..carry
                    })
                    .collect(),
                no_worktree: no_worktree.clone(),
            };
            prop_assert_eq!(after.pending(), !no_worktree.is_empty());
        }
    }

    #[test]
    fn a_take_over_says_what_it_wrote_kept_and_left() {
        let plan = TakeOver {
            exclude: true,
            carries: vec![
                carry(2, None, false, 3),
                carry(1, None, false, 2),
                carry(0, Some(0), false, 0),
            ],
            no_worktree: vec![(goal(0), slice(1))],
        };
        assert_eq!(
            plan.lines(),
            [
                "wrote .shipit/coverage/demo/alpha.toml from the private coverage map",
                "kept .shipit/coverage/old.toml: it differs from the private coverage map, and init never overwrites it",
                "no worktree of demo/beta at .shipit/wt/demo/beta: its map stays in the git folder; add the worktree with git worktree add .shipit/wt/demo/beta slice/demo/beta, then shipit init, or delete its branch (local and on origin) if it was given up",
            ]
        );
    }
}
