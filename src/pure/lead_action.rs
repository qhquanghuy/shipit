use std::fmt;

use crate::pure::goal::{GoalName, QualifiedDoneWhen};
use crate::pure::roadmap::SliceName;
use crate::pure::state::{GoalView, Kind};

// What only the main lead's line needs to know of a slice.
#[derive(Debug)]
#[expect(dead_code, reason = "a stub: the next commit reads them")]
pub(crate) struct LeadFacts {
    pub(crate) kind: Kind,
    // Its line says `wait for … to ship`, which a slice with a branch never does.
    pub(crate) waits: bool,
    pub(crate) planned: bool,
    pub(crate) pushed: bool,
    pub(crate) unnamed: Vec<QualifiedDoneWhen>,
}

// What the main lead does next. No slice lead may run these, so they stay out of the slice's lines.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(dead_code, reason = "a stub: the next commit makes them")]
pub(crate) enum LeadAct {
    ReviewRoadmap(GoalName),
    NewRoadmap,
    NewRoadmapText,
    Decide,
    LogShipped(String),
    Ask(SliceName),
    Wait(String),
    Prove(SliceName, String),
    NameItems(SliceName, Vec<QualifiedDoneWhen>),
    SliceLeads(Vec<SliceName>),
}

// Where a slice lead leaves the question for the owner, from the top of the main working copy.
pub(crate) fn question_path(slice: &SliceName) -> String {
    format!(".shipit/td/{slice}/question.md")
}

impl fmt::Display for LeadAct {
    fn fmt(&self, _f: &mut fmt::Formatter<'_>) -> fmt::Result {
        Ok(())
    }
}

pub(crate) fn lead_acts(goals: &[GoalView], _asked: &[SliceName], _free: u64) -> Vec<Vec<LeadAct>> {
    goals.iter().map(|_goal| Vec::new()).collect()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::pure::finding::Outcome;
    use crate::pure::review::Claimed;
    use crate::pure::state::{Facts, Open, Policy, started_count, view};
    use crate::pure::state::{RoadmapReview, State, View};
    use crate::pure::testing::setup_with;

    const DECIDE: &str = "decide: one slice or a roadmap (shipit-roadmap, step 3); for one slice, start or continue its slice lead (shipit:slice), if none runs";

    #[derive(Debug, Clone, Copy)]
    #[expect(
        clippy::struct_excessive_bools,
        reason = "a table of independent switches"
    )]
    struct Given {
        state: State,
        proof: bool,
        waits: bool,
        started: bool,
        planned: bool,
        merged: bool,
        asked: bool,
        pushed: bool,
        unnamed: bool,
    }

    // Only what a slice can be: a proof step has no branch and no build plan, a split slice does
    // not count as started, and a slice that waits has no branch.
    fn given() -> impl Strategy<Value = Given> {
        let states = vec![
            State::Planned,
            State::BuildPlanReady,
            State::Made,
            State::Checked,
            State::ReadyToShip,
            State::Shipped,
            State::Split,
        ];
        (proptest::sample::select(states), any::<[bool; 8]>()).prop_map(|(state, flags)| {
            let [
                proof,
                waits,
                branch,
                planned,
                merged,
                asked,
                pushed,
                unnamed,
            ] = flags;
            let state = match state {
                State::Shipped => State::Shipped,
                State::Planned
                | State::BuildPlanReady
                | State::Made
                | State::Checked
                | State::ReadyToShip
                | State::Split
                    if proof =>
                {
                    State::Planned
                }
                State::Planned
                | State::BuildPlanReady
                | State::Made
                | State::Checked
                | State::ReadyToShip
                | State::Split => state,
            };
            let started = !proof
                && match state {
                    State::Made | State::Checked | State::ReadyToShip => true,
                    State::Planned | State::BuildPlanReady => branch,
                    State::Shipped | State::Split => false,
                };
            let may_wait =
                (proof && state != State::Shipped) || (state == State::BuildPlanReady && !started);
            Given {
                state,
                proof,
                waits: waits && may_wait,
                started,
                planned: !proof && (planned || state == State::BuildPlanReady),
                merged: merged && started,
                asked,
                pushed: pushed && started,
                unnamed: unnamed && state == State::Split,
            }
        })
    }

    fn goal() -> GoalName {
        GoalName::parse("demo").expect("a goal name")
    }

    fn slice(index: usize) -> SliceName {
        SliceName::parse(&format!("s{index}")).expect("a slice name")
    }

    fn command(index: usize) -> String {
        format!("the command of s{index}")
    }

    fn view_of(index: usize, given: &Given) -> View {
        let kind = if given.proof {
            Kind::Proof
        } else {
            Kind::Slice { test_drive: false }
        };
        let facts = Facts {
            goal: goal(),
            name: slice(index),
            kind,
            after: Vec::new(),
            meets: Vec::new(),
            branch: String::new(),
            plan_path: String::new(),
            plan: None,
            work: None,
            entries: Vec::new(),
            changes: Vec::new(),
            owns: Vec::new(),
            parts: Vec::new(),
            unnamed: Vec::new(),
        };
        let policy = Policy {
            setup: &setup_with(&[]),
            shipped: &[],
            splits: &[],
            proven: &[],
        };
        View {
            state: given.state,
            started: given.started,
            merged: given.merged.then(|| "1a2b".to_owned()),
            command: (!given.waits).then(|| command(index)),
            lead: LeadFacts {
                kind,
                waits: given.waits,
                planned: given.planned,
                pushed: given.pushed,
                unnamed: given
                    .unnamed
                    .then(|| QualifiedDoneWhen::parse("demo:DW1").expect("an id"))
                    .into_iter()
                    .collect(),
            },
            ..view(&facts, &policy)
        }
    }

    fn goal_of(roadmap: RoadmapReview, slices: &[Given]) -> GoalView {
        GoalView {
            goal: goal(),
            roadmap,
            flags: Vec::new(),
            views: slices
                .iter()
                .enumerate()
                .map(|(index, given)| view_of(index, given))
                .collect(),
            unfinished: vec![Open::NotShipped(slice(0))],
            acts: Vec::new(),
        }
    }

    fn asked(slices: &[Given]) -> Vec<SliceName> {
        slices
            .iter()
            .enumerate()
            .filter(|(_, given)| given.asked)
            .map(|(index, _)| slice(index))
            .collect()
    }

    fn reviewed() -> RoadmapReview {
        RoadmapReview::Reviewed(Claimed::default())
    }

    fn texts(acts: &[LeadAct]) -> Vec<String> {
        acts.iter().map(ToString::to_string).collect()
    }

    // Each row of the table by itself: when it fits, and what it says.
    fn first_row(no_roadmap: bool, index: usize, given: &Given) -> Option<(usize, String)> {
        let split = given.state == State::Split;
        let (name, command) = (slice(index), command(index));
        [
            (
                given.state == State::Shipped || (split && !given.unnamed) || given.waits,
                String::new(),
            ),
            (
                no_roadmap && !given.planned && !given.started,
                DECIDE.to_owned(),
            ),
            (given.merged, command.clone()),
            (
                given.asked,
                format!("ask the owner: .shipit/td/{name}/question.md"),
            ),
            (
                given.state == State::ReadyToShip && given.pushed,
                format!("in the background, if none runs: {command}"),
            ),
            (
                given.proof && !given.waits,
                format!("show {name} as the roadmap says, then {command}"),
            ),
            (
                split && given.unnamed,
                format!("new roadmap version: no part of {name} takes over demo:DW1"),
            ),
            (true, name.to_string()),
        ]
        .into_iter()
        .enumerate()
        .find(|(_, (fits, _))| *fits)
        .map(|(row, (_, text))| (row, text))
        .filter(|(row, _)| *row > 0)
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn each_open_slice_gives_the_lead_at_most_one_act_and_the_first_that_fits(
            drawn in proptest::collection::vec(given(), 1..5),
            no_roadmap in any::<bool>(),
            finished in any::<bool>(),
        ) {
            // A goal with no roadmap is one slice.
            let slices = if no_roadmap { drawn.get(..1).unwrap_or_default() } else { &drawn };
            let roadmap = if no_roadmap { RoadmapReview::NoRoadmap } else { reviewed() };
            let mut shown = goal_of(roadmap, slices);
            if finished {
                shown.unfinished = Vec::new();
            }
            let rows: Vec<(usize, String, &Given)> = slices
                .iter()
                .enumerate()
                .filter_map(|(index, given)| {
                    first_row(no_roadmap, index, given).map(|(row, text)| (row, text, given))
                })
                .collect();
            let mut wanted: Vec<String> = (1..7)
                .flat_map(|row| rows.iter().filter(move |found| found.0 == row))
                .map(|found| found.1.clone())
                .collect();
            let leads = |of: fn(&Given) -> bool| {
                rows.iter()
                    .filter(move |found| found.0 == 7 && of(found.2))
                    .map(|found| found.1.clone())
            };
            let names: Vec<String> = leads(|given| given.started)
                .chain(leads(|given| !given.started && given.planned))
                .chain(leads(|given| !given.started && !given.planned))
                .collect();
            if !names.is_empty() {
                wanted.push(format!(
                    "start or continue the slice lead (shipit:slice), if none runs: {}",
                    names.join(", ")
                ));
            }
            if finished {
                wanted.clear();
            }
            let acts = lead_acts(&[shown], &asked(slices), 9);
            prop_assert_eq!(acts.iter().map(|acts| texts(acts)).collect::<Vec<_>>(), [wanted]);
        }

        #[test]
        fn over_all_goals_the_unstarted_slices_named_fit_the_free_places_and_started_ones_are_always_named(
            drawn in proptest::collection::vec(
                proptest::collection::vec((any::<bool>(), any::<bool>()), 0..4), 1..4,
            ),
            unknown in 0..3_usize,
            cap in 1..8_u64,
        ) {
            let goals: Vec<GoalView> = drawn
                .iter()
                .map(|slices| {
                    let slices: Vec<Given> = slices
                        .iter()
                        .map(|(started, planned)| Given {
                            state: State::Planned,
                            proof: false,
                            waits: false,
                            started: *started,
                            planned: *planned,
                            merged: false,
                            asked: false,
                            pushed: false,
                            unnamed: false,
                        })
                        .collect();
                    goal_of(reviewed(), &slices)
                })
                .collect();
            let views: Vec<&View> = goals.iter().flat_map(|goal| goal.views.iter()).collect();
            let free = cap.saturating_sub(started_count(&views, unknown));
            let given = lead_acts(&goals, &[], free);
            prop_assert_eq!(given.len(), goals.len());
            let mut left = usize::try_from(free).expect("a small number");
            for (goal, acts) in goals.iter().zip(&given) {
                let named = |view: &&View| {
                    acts.iter().any(|act| {
                        matches!(act, LeadAct::SliceLeads(names) if names.contains(&view.name))
                    })
                };
                let (started, new): (Vec<&View>, Vec<&View>) =
                    goal.views.iter().partition(|view| view.started);
                prop_assert!(started.iter().all(named));
                let (taken, passed): (Vec<&View>, Vec<&View>) = new.iter().partition(|view| named(view));
                prop_assert_eq!(taken.len(), new.len().min(left));
                left -= taken.len();
                prop_assert!(
                    taken.iter().all(|view| view.lead.planned)
                        || passed.iter().all(|view| !view.lead.planned)
                );
            }
        }

        #[test]
        fn without_an_approved_roadmap_no_unstarted_slice_is_named(
            slices in proptest::collection::vec(given(), 1..5),
            next in proptest::collection::vec(given(), 1..5),
            (roadmap, said) in proptest::sample::select(vec![
                (
                    RoadmapReview::Missing,
                    "shipit receipt plan-review roadmap --from <file> --goal demo",
                ),
                (
                    RoadmapReview::NotApproved(Outcome::Rework),
                    "store a new roadmap version, then review it",
                ),
                (
                    RoadmapReview::Below("a rank".to_owned()),
                    "store a new roadmap version with a changed text (a second receipt for the same text is refused), then review it with a reviewer whose rank counts",
                ),
            ]),
            free in 0..5_u64,
        ) {
            let asked = asked(&slices);
            let full = lead_acts(&[goal_of(reviewed(), &slices)], &asked, 0);
            let alone = lead_acts(&[goal_of(reviewed(), &next)], &asked, free);
            let goals = [goal_of(roadmap, &slices), goal_of(reviewed(), &next)];
            let wanted: Vec<Vec<String>> = full
                .iter()
                .map(|acts| std::iter::once(said.to_owned()).chain(texts(acts)).collect())
                .chain(alone.iter().map(|acts| texts(acts)))
                .collect();
            let given = lead_acts(&goals, &asked, free);
            prop_assert_eq!(given.iter().map(|acts| texts(acts)).collect::<Vec<_>>(), wanted);
        }
    }
}
