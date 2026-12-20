use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::pure::receipt::Oid;
use crate::pure::red_green::Named;

// Everything that decides a red run: the test, the commit it ran at (the one that added the
// test: a later commit never changes the run) and the command with its environment prefix.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) struct Passed {
    item: String,
    test: String,
    commit: String,
    prefix: Vec<String>,
    commands: Vec<String>,
}

pub(crate) type Group<'a> = (Oid, Vec<&'a Named>);

pub(crate) type Command<'a> = (&'a [String], &'a [&'a str]);

fn key(test: &Named, commit: &Oid, (prefix, commands): Command<'_>) -> Passed {
    Passed {
        item: test.item.to_string(),
        test: test.test.clone(),
        commit: commit.as_str().to_owned(),
        prefix: prefix.to_vec(),
        commands: commands
            .iter()
            .map(|command| (*command).to_owned())
            .collect(),
    }
}

pub(crate) fn keys(groups: &[Group<'_>], command: Command<'_>) -> Vec<Passed> {
    groups
        .iter()
        .flat_map(|(commit, tests)| tests.iter().map(|test| key(test, commit, command)))
        .collect()
}

// A run is skipped only when every test it would check passed before.
pub(crate) fn split<'a>(
    groups: Vec<Group<'a>>,
    command: Command<'_>,
    memo: &BTreeSet<Passed>,
) -> (Vec<Group<'a>>, Vec<Group<'a>>) {
    groups.into_iter().partition(|group| {
        !keys(std::slice::from_ref(group), command)
            .iter()
            .all(|key| memo.contains(key))
    })
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::pure::goal::QualifiedDoneWhen;
    use crate::pure::red_green::{Origin, runs};

    fn commit(index: usize) -> Oid {
        Oid::parse(&format!("{index:040x}")).expect("40 hex digits")
    }

    fn tests(commits: &[usize]) -> Vec<Named> {
        commits
            .iter()
            .enumerate()
            .map(|(index, at)| Named {
                item: QualifiedDoneWhen::parse("demo:DW1").expect("a qualified id"),
                text: None,
                test: format!("t{index}"),
                origin: Origin::AddedAt(commit(*at)),
            })
            .collect()
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_run_is_skipped_iff_every_key_of_its_tests_passed_before(
            commits in proptest::collection::vec(0usize..3, 1..6),
            prefix in proptest::collection::vec("[a-z]{1,3}", 0..2),
            command in "[a-z ]{1,8}",
            lost in 0usize..6,
        ) {
            let named = tests(&commits);
            let groups = runs(&named);
            let words = [command.as_str()];
            let env = (prefix.as_slice(), words.as_slice());
            let all: BTreeSet<Passed> = keys(&groups, env).into_iter().collect();

            let (fresh, reused) = split(groups.clone(), env, &all);
            prop_assert!(fresh.is_empty());
            prop_assert_eq!(&reused, &groups);

            let (fresh, reused) = split(groups.clone(), env, &BTreeSet::new());
            prop_assert!(reused.is_empty());
            prop_assert_eq!(&fresh, &groups);

            let forgotten = lost % named.len();
            let mut partial = all.clone();
            let gone = key(&named[forgotten], &commit(commits[forgotten]), env);
            partial.remove(&gone);
            let (fresh, reused) = split(groups.clone(), env, &partial);
            let rerun: Vec<Oid> = fresh.iter().map(|(at, _)| at.clone()).collect();
            prop_assert_eq!(rerun, vec![commit(commits[forgotten])]);
            prop_assert_eq!(fresh.len() + reused.len(), groups.len());
        }

        #[test]
        fn another_command_or_prefix_reuses_nothing(
            commits in proptest::collection::vec(0usize..3, 1..6),
            command in "[a-z ]{1,8}",
            other in "[a-z ]{1,8}",
        ) {
            let named = tests(&commits);
            let groups = runs(&named);
            let words = [command.as_str()];
            let memo: BTreeSet<Passed> = keys(&groups, (&[], &words)).into_iter().collect();
            let more = [command.as_str(), other.as_str()];
            let prefix = ["env".to_owned()];
            for changed in [(&[][..], &more[..]), (&prefix[..], &words[..])] {
                let (fresh, reused) = split(groups.clone(), changed, &memo);
                prop_assert!(reused.is_empty());
                prop_assert_eq!(fresh.len(), groups.len());
            }
        }

        #[test]
        fn a_key_survives_the_store(
            commits in proptest::collection::vec(0usize..3, 1..4),
            command in "[a-z '\"]{1,8}",
        ) {
            let named = tests(&commits);
            let groups = runs(&named);
            let words = [command.as_str()];
            let written = keys(&groups, (&[], &words));
            let text = serde_json::to_string(&written).expect("serializes");
            let read: Vec<Passed> = serde_json::from_str(&text).expect("reads back");
            prop_assert_eq!(read, written);
        }
    }
}
