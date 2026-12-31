use toml::Table;

use crate::pure::base::{BaseRef, BranchName};
use crate::pure::branch::parse_slice_branch;
use crate::pure::goal::GoalName;
use crate::pure::messages::{BRANCH_BELOW, FULL_COMMIT};
use crate::pure::receipt::Oid;
use crate::pure::roadmap::SliceName;
use crate::pure::rules::{Parsed, Problems, at, shape};

// The slice that another one was made on before its merge, and the commit it had then.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Below {
    pub(crate) slice: SliceName,
    pub(crate) branch: BranchName,
    pub(crate) commit: Oid,
}

impl Below {
    // Never origin's: a slice that stands on another is made and checked in this clone.
    pub(crate) fn base_ref(&self) -> BaseRef {
        BaseRef::Local(self.branch.clone())
    }
}

pub(crate) fn record_label(goal: &GoalName, slice: &SliceName) -> String {
    format!(".git/shipit/stands-on/{goal}/{slice}.toml")
}

pub(crate) fn parse_below(table: &Table, (goal, own): (&GoalName, &SliceName)) -> Parsed<Below> {
    let mut problems = Problems::default();
    problems.add(shape("", table, &["branch", "commit"], &[]));
    let below = problems.take(at(
        table,
        "branch",
        "",
        |value| {
            let branch = value.as_str()?;
            let (of, slice) = parse_slice_branch(branch)?;
            (of == *goal && slice != *own).then_some((slice, BranchName::parse(branch)?))
        },
        BRANCH_BELOW,
    ));
    let commit = problems.take(at(
        table,
        "commit",
        "",
        |value| value.as_str().and_then(Oid::parse),
        FULL_COMMIT,
    ));
    problems.finish(|| {
        let (slice, branch) = below?;
        Some(Below {
            slice,
            branch,
            commit: commit?,
        })
    })
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::pure::branch::slice_branch;
    use crate::pure::setup::toml_table;

    fn a_goal() -> impl Strategy<Value = GoalName> {
        "[a-z][a-z0-9-]{0,8}".prop_map(|name| GoalName::parse(&name).expect("a goal name"))
    }

    fn two_slices() -> impl Strategy<Value = (SliceName, SliceName)> {
        ("[a-z][a-z0-9-]{0,8}", "[a-z][a-z0-9-]{0,8}")
            .prop_filter("two slice names", |(one, other)| {
                one != other && one != "roadmap" && other != "roadmap"
            })
            .prop_map(|(one, other)| {
                let name = |text: &str| SliceName::parse(text).expect("a slice name");
                (name(&one), name(&other))
            })
    }

    fn a_commit() -> impl Strategy<Value = String> {
        prop_oneof!["[0-9a-f]{40}", "[0-9a-f]{64}"]
    }

    fn record(branch: &str, commit: &str) -> Table {
        toml_table(format!("branch = {branch:?}\ncommit = {commit:?}\n").as_bytes()).expect("TOML")
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_record_gives_back_the_slice_below_and_its_commit(
            goal in a_goal(),
            (own, below) in two_slices(),
            commit in a_commit(),
        ) {
            let branch = slice_branch(&goal, &below);
            prop_assert_eq!(
                parse_below(&record(&branch, &commit), (&goal, &own)),
                Ok(Below {
                    slice: below,
                    branch: BranchName::parse(&branch).expect("a branch name"),
                    commit: Oid::parse(&commit).expect("a full id"),
                })
            );
        }

        #[test]
        fn each_wrong_key_of_a_record_is_named_at_its_place(
            goal in a_goal(),
            other in a_goal(),
            (own, below) in two_slices(),
            commit in a_commit(),
            short in "[0-9a-f]{0,39}",
            wrong in 0..6_usize,
        ) {
            prop_assume!(goal != other);
            let branch = slice_branch(&goal, &below);
            let not_below =
                ".branch: must be the branch of another slice of this goal".to_owned();
            let mut more = record(&branch, &commit);
            more.insert("other".to_owned(), toml::Value::Integer(1));
            let mut less = record(&branch, &commit);
            less.remove("commit");
            let (spoiled, problem) = match wrong {
                0 => (record(&slice_branch(&goal, &own), &commit), not_below),
                1 => (record(&slice_branch(&other, &below), &commit), not_below),
                2 => (record("main", &commit), not_below),
                3 => (record(&branch, &short), ".commit: must be a full commit id".to_owned()),
                4 => (more, ".other: unknown key".to_owned()),
                _ => (less, ".commit: missing".to_owned()),
            };
            let problems = parse_below(&spoiled, (&goal, &own)).expect_err("refused");
            let said: Vec<String> = problems.iter().map(ToString::to_string).collect();
            prop_assert_eq!(said, [problem]);
        }
    }
}
