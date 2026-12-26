use crate::pure::goal::GoalName;
use crate::pure::roadmap::SliceName;

#[cfg_attr(not(test), expect(dead_code, reason = "the move calls it in a later commit"))]
#[expect(clippy::unnecessary_wraps, reason = "a stub until the next commit")]
pub(crate) fn team_setup(private: &str, _recheck: bool) -> Result<String, String> {
    Ok(private.to_owned())
}

// `Waiting`: the tree lacks a base file that a pull request still carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(test), expect(dead_code, reason = "the take-over reads it in a later commit"))]
pub(crate) enum Target {
    Missing,
    Same,
    Differs,
    Waiting,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(test), expect(dead_code, reason = "the take-over reads it in a later commit"))]
pub(crate) enum CarryTo {
    Base,
    Worktree(GoalName, SliceName),
}

// `label` is the path from the top of the main working copy.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(test), expect(dead_code, reason = "the take-over reads it in a later commit"))]
pub(crate) struct Carry {
    pub(crate) label: String,
    pub(crate) to: CarryTo,
    pub(crate) target: Target,
}

// `no_worktree`: running slices whose map has no worktree to go to.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(test), expect(dead_code, reason = "the take-over reads it in a later commit"))]
pub(crate) struct TakeOver {
    pub(crate) exclude: bool,
    pub(crate) carries: Vec<Carry>,
    pub(crate) no_worktree: Vec<(GoalName, SliceName)>,
}

#[cfg_attr(not(test), expect(dead_code, reason = "the take-over calls them in a later commit"))]
impl TakeOver {
    #[expect(clippy::unused_self, reason = "a stub until the next commit")]
    pub(crate) const fn pending(&self) -> bool {
        false
    }

    #[expect(clippy::unused_self, reason = "a stub until the next commit")]
    pub(crate) const fn lines(&self) -> Vec<String> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use toml::Value;

    use super::*;
    use crate::pure::setup::toml_table;
    use crate::pure::init::{PACK_KEY, embedded, starting_setup};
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
            _ => Target::Waiting,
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
            Some(slice) => (format!(".shipit/coverage/{goal}/{slice}.toml"), CarryTo::Base),
        };
        Carry {
            label,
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
                0_u8..4,
                0..8,
            ),
            no_worktree in proptest::collection::btree_set((0_u8..3, 0_u8..3), 0..3),
            exclude in any::<bool>(),
        ) {
            let carries: Vec<Carry> = carries
                .into_iter()
                .rev()
                .map(|((goal_n, slice_n, worktree), target_n)| carry(goal_n, slice_n, worktree, target_n))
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
                    (Target::Same | Target::Waiting, CarryTo::Base | CarryTo::Worktree(..)) => None,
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
            let missing = carries.iter().any(|carry| carry.target == Target::Missing);
            prop_assert_eq!(plan.pending(), exclude || missing || !no_worktree.is_empty());
            let after = TakeOver {
                exclude: false,
                carries: carries
                    .into_iter()
                    .map(|carry| Carry {
                        target: if carry.target == Target::Missing { Target::Same } else { carry.target },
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
