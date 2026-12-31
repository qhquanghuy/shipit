use serde::Serialize;
use toml::Table;

use crate::pure::base::{BaseRef, BranchName};
use crate::pure::branch::{parse_slice_branch, slice_branch};
use crate::pure::goal::GoalName;
use crate::pure::messages::{BRANCH_BELOW, FULL_COMMIT};
use crate::pure::receipt::Oid;
use crate::pure::roadmap::SliceName;
use crate::pure::rules::{Parsed, Problems, at, shape};

// The slice that another one was made on before its merge, and the commit it had then.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Below {
    pub(crate) slice: SliceName,
    pub(crate) branch: BranchName,
    pub(crate) commit: Oid,
}

impl Below {
    pub(crate) fn of(goal: &GoalName, slice: &SliceName, commit: Oid) -> Option<Self> {
        Some(Self {
            slice: slice.clone(),
            branch: BranchName::parse(&slice_branch(goal, slice))?,
            commit,
        })
    }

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

pub(crate) fn to_toml(below: &Below) -> String {
    format!(
        "branch = \"{}\"\ncommit = \"{}\"\n",
        below.branch, below.commit
    )
}

// A slice that another one follows, as far as that one may stand on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Followed {
    // It only waits for the owner's merge, and its branch is in the same repository: the commit
    // that was judged.
    Ready(Oid),
    // Not shipped, or its merge cannot be read.
    Open,
    Merged(Oid),
    // It shipped in another repository or is a proof step: no branch has to hold it.
    Elsewhere,
}

pub(crate) type MadeOn<'a> = (&'a SliceName, &'a Oid, Vec<&'a Oid>);

// With the slice go its judged commit and the merges that commit must hold.
pub(crate) fn made_on<'a>(followed: &'a [(&'a SliceName, Followed)]) -> Option<MadeOn<'a>> {
    let mut ready = None;
    let mut merges = Vec::new();
    for (name, how) in followed {
        match how {
            Followed::Ready(commit) if ready.is_none() => ready = Some((*name, commit)),
            Followed::Ready(_) | Followed::Open => return None,
            Followed::Merged(commit) => merges.push(commit),
            Followed::Elsewhere => {}
        }
    }
    ready.map(|(name, commit)| (name, commit, merges))
}

// The merge of the slice below, as the goal's logbook and the base in this clone tell it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum BelowMerge {
    NotShipped,
    NotOnBase(Oid),
    OnBase,
}

// Each part of the slice below, or that one alone: its merge, and whether the base holds it.
pub(crate) fn merge_below(parts: &[(Option<Oid>, bool)]) -> BelowMerge {
    if parts.is_empty() || parts.iter().any(|(merge, _)| merge.is_none()) {
        return BelowMerge::NotShipped;
    }
    parts
        .iter()
        .find(|(_, on_base)| !on_base)
        .and_then(|(merge, _)| merge.clone())
        .map_or(BelowMerge::OnBase, BelowMerge::NotOnBase)
}

// Where the slice's branch is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Sits {
    OnBase,
    OnBelow,
    Elsewhere,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Move {
    Rebase,
    Forget,
}

#[derive(Debug)]
pub(crate) struct MoveFacts<'a> {
    pub(crate) of: (&'a GoalName, &'a SliceName),
    pub(crate) below: &'a Below,
    pub(crate) base: &'a BaseRef,
    pub(crate) merge: BelowMerge,
    pub(crate) sits: Sits,
    pub(crate) pushed: bool,
}

// A slice below that went in by a merge commit or a fast-forward is on the base with its own
// commits; after a squash only its merge is.
pub(crate) const fn sits(holds_below: bool, below_on_base: bool, holds_merge: bool) -> Sits {
    match (holds_below, below_on_base, holds_merge) {
        (true, true, _) | (false, _, true) => Sits::OnBase,
        (true, false, _) => Sits::OnBelow,
        (false, _, false) => Sits::Elsewhere,
    }
}

pub(crate) fn next_move(facts: &MoveFacts<'_>) -> Result<Move, String> {
    let (goal, slice) = facts.of;
    let (below, base) = (&facts.below.slice, facts.base);
    match &facts.merge {
        BelowMerge::NotShipped => {
            return Err(format!(
                "{slice} stands on {below}, which has not shipped: the owner merges it first"
            ));
        }
        BelowMerge::NotOnBase(merge) => {
            return Err(format!(
                "the merge of {below} ({merge}) is not on {base}: run git fetch origin first"
            ));
        }
        BelowMerge::OnBase => {}
    }
    let record = record_label(goal, slice);
    match (facts.sits, facts.pushed) {
        (Sits::OnBase, _) => Ok(Move::Forget),
        (Sits::Elsewhere, _) => Err(format!(
            "{slice} holds neither {} nor the merge of {below}: its record is out of date; delete \
             {record} if {slice} stands on {base}",
            facts.below.commit
        )),
        (Sits::OnBelow, true) => Err(format!(
            "{} was pushed, and a pushed branch is never rewritten; once the owner has brought it \
             up to date with {base}, delete {record}",
            slice_branch(goal, slice)
        )),
        (Sits::OnBelow, false) => Ok(Move::Rebase),
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::pure::setup::toml_table;
    use crate::pure::testing::{name, oid};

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

    fn followed() -> impl Strategy<Value = Followed> {
        prop_oneof![
            3 => prop_oneof![Just(oid('a')), Just(oid('b'))].prop_map(Followed::Ready),
            1 => Just(Followed::Open),
            2 => prop_oneof![Just(oid('c')), Just(oid('d'))].prop_map(Followed::Merged),
            2 => Just(Followed::Elsewhere),
        ]
    }

    fn record(branch: &str, commit: &str) -> Table {
        toml_table(format!("branch = {branch:?}\ncommit = {commit:?}\n").as_bytes()).expect("TOML")
    }

    // What beta of demo, made on alpha, does next.
    fn next(merge: &BelowMerge, sits: Sits, pushed: bool) -> Result<Move, String> {
        let goal = GoalName::parse("demo").expect("a goal name");
        let slice = SliceName::parse("beta").expect("a slice name");
        let below = Below {
            slice: SliceName::parse("alpha").expect("a slice name"),
            branch: name("slice/demo/alpha"),
            commit: oid('c'),
        };
        next_move(&MoveFacts {
            of: (&goal, &slice),
            below: &below,
            base: &BaseRef::Origin(name("main")),
            merge: merge.clone(),
            sits,
            pushed,
        })
    }

    const EVERY_SITS: [Sits; 3] = [Sits::OnBase, Sits::OnBelow, Sits::Elsewhere];

    #[test]
    fn a_slice_leaves_the_one_below_only_once_that_one_is_on_the_base_and_never_once_pushed() {
        for merge in [
            BelowMerge::NotShipped,
            BelowMerge::NotOnBase(oid('d')),
            BelowMerge::OnBase,
        ] {
            for sits in EVERY_SITS {
                for pushed in [false, true] {
                    let moves = next(&merge, sits, pushed) == Ok(Move::Rebase);
                    let may = merge == BelowMerge::OnBase && sits == Sits::OnBelow && !pushed;
                    assert_eq!(moves, may, "{merge:?} {sits:?} pushed {pushed}");
                }
            }
        }
        let record = ".git/shipit/stands-on/demo/beta.toml";
        let (c, d) = (oid('c'), oid('d'));
        for (merge, sits, pushed, refusal) in [
            (
                BelowMerge::NotShipped,
                Sits::OnBelow,
                false,
                "beta stands on alpha, which has not shipped: the owner merges it first".to_owned(),
            ),
            (
                BelowMerge::NotOnBase(d.clone()),
                Sits::OnBelow,
                false,
                format!(
                    "the merge of alpha ({d}) is not on origin/main: run git fetch origin first"
                ),
            ),
            (
                BelowMerge::OnBase,
                Sits::Elsewhere,
                false,
                format!(
                    "beta holds neither {c} nor the merge of alpha: its record is out of date; delete {record} if beta stands on origin/main"
                ),
            ),
            (
                BelowMerge::OnBase,
                Sits::OnBelow,
                true,
                format!(
                    "slice/demo/beta was pushed, and a pushed branch is never rewritten; once the owner has brought it up to date with origin/main, delete {record}"
                ),
            ),
        ] {
            assert_eq!(next(&merge, sits, pushed), Err(refusal));
        }
    }

    // On the base with the slice below under it, after a merge commit or a fast-forward, or without
    // it, after a move by hand or a run that stopped halfway.
    #[test]
    fn a_slice_that_is_on_the_base_only_loses_its_record() {
        for (holds_below, below_on_base, holds_merge, wanted) in [
            (true, true, true, Sits::OnBase),
            (true, true, false, Sits::OnBase),
            (true, false, true, Sits::OnBelow),
            (true, false, false, Sits::OnBelow),
            (false, true, true, Sits::OnBase),
            (false, false, true, Sits::OnBase),
            (false, true, false, Sits::Elsewhere),
            (false, false, false, Sits::Elsewhere),
        ] {
            assert_eq!(
                sits(holds_below, below_on_base, holds_merge),
                wanted,
                "holds below {holds_below}, below on base {below_on_base}, holds merge {holds_merge}"
            );
        }
        for pushed in [false, true] {
            assert_eq!(
                next(&BelowMerge::OnBase, Sits::OnBase, pushed),
                Ok(Move::Forget)
            );
        }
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
        fn a_record_that_is_written_reads_back_the_same(
            goal in a_goal(),
            (own, slice) in two_slices(),
            commit in a_commit(),
        ) {
            let below = Below {
                branch: name(&slice_branch(&goal, &slice)),
                slice,
                commit: Oid::parse(&commit).expect("a full id"),
            };
            let table = toml_table(to_toml(&below).as_bytes()).expect("TOML");
            prop_assert_eq!(parse_below(&table, (&goal, &own)), Ok(below));
        }

        #[test]
        fn a_slice_is_made_on_another_only_when_that_is_all_it_waits_for(
            drawn in proptest::collection::vec(followed(), 0..=5),
        ) {
            let names: Vec<SliceName> = (0..drawn.len())
                .map(|n| SliceName::parse(&format!("s{n}")).expect("a slice name"))
                .collect();
            let all: Vec<(&SliceName, Followed)> = names.iter().zip(drawn).collect();
            let ready: Vec<(&SliceName, &Oid)> = all
                .iter()
                .filter_map(|(name, how)| match how {
                    Followed::Ready(commit) => Some((*name, commit)),
                    Followed::Open | Followed::Merged(_) | Followed::Elsewhere => None,
                })
                .collect();
            let open = all.iter().any(|(_, how)| *how == Followed::Open);
            let merges: Vec<&Oid> = all
                .iter()
                .filter_map(|(_, how)| match how {
                    Followed::Merged(commit) => Some(commit),
                    Followed::Ready(_) | Followed::Open | Followed::Elsewhere => None,
                })
                .collect();
            let wanted = match ready.as_slice() {
                [(name, commit)] if !open => Some((*name, *commit, merges)),
                _ => None,
            };
            prop_assert_eq!(made_on(&all), wanted);
        }

        #[test]
        fn a_split_slice_below_is_merged_only_with_all_its_parts(
            drawn in proptest::collection::vec(proptest::option::weighted(0.8, any::<bool>()), 0..=4),
        ) {
            let merge = |index: usize| oid(char::from(b'a' + u8::try_from(index).expect("few parts")));
            let parts: Vec<(Option<Oid>, bool)> = drawn
                .iter()
                .enumerate()
                .map(|(index, on_base)| (on_base.map(|_| merge(index)), *on_base == Some(true)))
                .collect();
            let wanted = if drawn.is_empty() || drawn.contains(&None) {
                BelowMerge::NotShipped
            } else {
                drawn
                    .iter()
                    .position(|on_base| *on_base == Some(false))
                    .map_or(BelowMerge::OnBase, |index| BelowMerge::NotOnBase(merge(index)))
            };
            prop_assert_eq!(merge_below(&parts), wanted);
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
