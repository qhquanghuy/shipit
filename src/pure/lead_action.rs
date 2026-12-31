use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;

use crate::pure::goal::{GoalName, QualifiedDoneWhen};
use crate::pure::roadmap::SliceName;
use crate::pure::state::{GoalView, Kind, RoadmapReview, State, View};
use crate::pure::text::comma_list;

// What only the main lead's line needs to know of a slice.
#[derive(Debug)]
pub(crate) struct LeadFacts {
    pub(crate) kind: Kind,
    // What it follows has not shipped, and it has no branch or misses nothing but that merge.
    pub(crate) waits: bool,
    pub(crate) planned: bool,
    pub(crate) pushed: bool,
    pub(crate) unnamed: Vec<QualifiedDoneWhen>,
}

// What the main lead does next; a slice lead runs none of these.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LeadAct {
    ReviewRoadmap(GoalName),
    NewRoadmap,
    NewRoadmapText,
    Decide,
    LogShipped(String),
    // The path of its question file, as it is shown.
    Ask(String),
    Wait(String),
    Prove(SliceName, String),
    NameItems(SliceName, Vec<QualifiedDoneWhen>),
    SliceLeads(Vec<SliceName>),
    // The slices to make first, held until the build plans of the goal agree.
    FirstLeads(Vec<SliceName>),
    PlanLeads(Vec<SliceName>),
}

// A slice whose question file holds text. By goal too: two goals may name a slice alike.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Asked {
    pub(crate) goal: GoalName,
    pub(crate) slice: SliceName,
    pub(crate) path: String,
}

// Where a slice lead leaves the question for the owner, from the top of the main working copy.
pub(crate) fn question_path(slice: &SliceName) -> String {
    format!(".shipit/td/{slice}/question.md")
}

impl fmt::Display for LeadAct {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ReviewRoadmap(goal) => write!(
                f,
                "shipit receipt plan-review roadmap --author <model>:<effort> --from <file> --goal {goal}"
            ),
            Self::NewRoadmap => f.write_str("store a new roadmap version, then review it"),
            Self::NewRoadmapText => f.write_str(
                "store a new roadmap version with a changed text (a second receipt for the same \
                 text is refused), then review it with a reviewer whose rank counts",
            ),
            Self::Decide => f.write_str(
                "decide: one slice or a roadmap (shipit-roadmap, step 3); for one slice, start or \
                 continue its slice lead (shipit:slice), if none runs",
            ),
            Self::LogShipped(command) => f.write_str(command),
            Self::Ask(path) => write!(f, "ask the owner: {path}"),
            Self::Wait(command) => write!(f, "in the background, if none runs: {command}"),
            Self::Prove(slice, command) => {
                write!(f, "show {slice} as the roadmap says, then {command}")
            }
            Self::NameItems(slice, items) => write!(
                f,
                "new roadmap version: no part of {slice} takes over {}",
                comma_list(items)
            ),
            Self::SliceLeads(slices) => write!(
                f,
                "start or continue the slice lead (shipit:slice), if none runs: {}",
                comma_list(slices)
            ),
            Self::FirstLeads(slices) => write!(
                f,
                "once the build plans agree (shipit-roadmap, step 9), start or continue the slice \
                 lead (shipit:slice), if none runs: {}",
                comma_list(slices)
            ),
            Self::PlanLeads(slices) => write!(
                f,
                "start or continue the slice lead (shipit:slice) for the build plan only, if none \
                 runs: {}",
                comma_list(slices)
            ),
        }
    }
}

impl LeadAct {
    // The place in the line: what frees a slice or a person comes before new work.
    const fn place(&self) -> u8 {
        match self {
            Self::ReviewRoadmap(_) | Self::NewRoadmap | Self::NewRoadmapText => 0,
            Self::Decide => 1,
            Self::LogShipped(_) => 2,
            Self::Ask(_) => 3,
            Self::Wait(_) => 4,
            Self::Prove(..) => 5,
            Self::NameItems(..) => 6,
            Self::SliceLeads(_) | Self::FirstLeads(_) => 7,
            Self::PlanLeads(_) => 8,
        }
    }
}

// The slice leads of a goal share one act, so theirs is made after every slice is read.
enum Turn {
    Nothing,
    Act(LeadAct),
    SliceLead,
    PlanLead,
}

fn slices_of(goal: &GoalView) -> impl Iterator<Item = &View> {
    goal.views
        .iter()
        .filter(|view| !matches!(view.lead.kind, Kind::Proof))
}

// No slice has started or shipped, and there are two or more to make: their build plans come
// first, side by side. A proof step never counts, shown or not: it has no build plan.
fn before_first_start(goal: &GoalView) -> bool {
    let whole = slices_of(goal).filter(|view| view.state != State::Split);
    slices_of(goal).all(|view| !view.started && view.state != State::Shipped) && whole.count() > 1
}

fn question_of<'a>(view: &View, asked: &'a [Asked]) -> Option<&'a Asked> {
    asked
        .iter()
        .find(|asked| asked.goal == view.goal && asked.slice == view.name)
}

// The first that fits: the order is the rule. A step with no command has no act.
fn turn_of(goal: &GoalView, first: bool, view: &View, asked: &[Asked]) -> Turn {
    let lead = &view.lead;
    let name = || view.name.clone();
    let command = view.command.clone();
    let turn = |act: Option<LeadAct>| act.map_or(Turn::Nothing, Turn::Act);
    let split = view.state == State::Split;
    let proof = matches!(lead.kind, Kind::Proof);
    let to_plan = goal.roadmap != RoadmapReview::NoRoadmap
        && view.state == State::Planned
        && !view.started
        && (lead.waits || first);
    let question = question_of(view, asked);
    // The cross-check, before the first start, can send a stored build plan back to a question.
    let ready = view.state == State::BuildPlanReady && !(first && question.is_some());
    let shut = lead.waits && (proof || ready);
    if view.state == State::Shipped || (split && lead.unnamed.is_empty()) || shut {
        Turn::Nothing
    } else if goal.roadmap == RoadmapReview::NoRoadmap && !lead.planned && !view.started {
        Turn::Act(LeadAct::Decide)
    } else if view.merged.is_some() {
        turn(command.map(LeadAct::LogShipped))
    } else if let Some(question) = question {
        Turn::Act(LeadAct::Ask(question.path.clone()))
    } else if view.state == State::ReadyToShip && lead.pushed {
        turn(command.map(LeadAct::Wait))
    } else if proof {
        turn(command.map(|command| LeadAct::Prove(name(), command)))
    } else if split {
        Turn::Act(LeadAct::NameItems(name(), lead.unnamed.clone()))
    } else if to_plan {
        Turn::PlanLead
    } else if lead.waits {
        Turn::Nothing
    } else {
        Turn::SliceLead
    }
}

fn roadmap_act(goal: &GoalView) -> Option<LeadAct> {
    match &goal.roadmap {
        RoadmapReview::Missing => Some(LeadAct::ReviewRoadmap(goal.goal.clone())),
        RoadmapReview::NotApproved(_) => Some(LeadAct::NewRoadmap),
        RoadmapReview::Below(_) => Some(LeadAct::NewRoadmapText),
        RoadmapReview::Reviewed(_) | RoadmapReview::NoRoadmap => None,
    }
}

// One place of the slice's repository, while it has one; a repository with no entry has none.
fn take_place(free: &mut BTreeMap<PathBuf, u64>, view: &View) -> bool {
    match free.get_mut(&view.place.top) {
        Some(left) if *left > 0 => {
            *left -= 1;
            true
        }
        Some(_) | None => false,
    }
}

// The acts of one goal, which take their places from `free`. A started slice holds its place
// already; a goal whose roadmap has no counting approval starts no new slice. A build plan takes no
// place, so it never waits for a merge. Before the first start the questions wait until each build
// plan still to write has one of its own, and no slice is made while one is not written.
fn goal_acts(goal: &GoalView, asked: &[Asked], free: &mut BTreeMap<PathBuf, u64>) -> Vec<LeadAct> {
    if goal.unfinished.is_empty() {
        return Vec::new();
    }
    let roadmap = roadmap_act(goal);
    let starts = roadmap.is_none();
    let mut acts: Vec<LeadAct> = roadmap.into_iter().collect();
    let first = before_first_start(goal);
    let to_write: Vec<&View> = slices_of(goal)
        .filter(|view| first && view.state == State::Planned)
        .collect();
    let held = to_write
        .iter()
        .any(|view| question_of(view, asked).is_none());
    let mut leads: Vec<&View> = Vec::new();
    let mut plans: Vec<SliceName> = Vec::new();
    for view in &goal.views {
        match turn_of(goal, first, view, asked) {
            Turn::Act(LeadAct::Ask(_)) if held => {}
            Turn::Nothing => {}
            Turn::Act(act) => acts.push(act),
            Turn::SliceLead => leads.push(view),
            Turn::PlanLead => plans.push(view.name.clone()),
        }
    }
    let (started, new): (Vec<&View>, Vec<&View>) = leads.into_iter().partition(|view| view.started);
    let (planned, bare): (Vec<&View>, Vec<&View>) =
        new.into_iter().partition(|view| view.lead.planned);
    let new = planned
        .into_iter()
        .chain(bare)
        .filter(|view| starts && to_write.is_empty() && take_place(free, view));
    let names: Vec<SliceName> = started
        .into_iter()
        .chain(new)
        .map(|view| view.name.clone())
        .collect();
    if !names.is_empty() {
        acts.push(if first {
            LeadAct::FirstLeads(names)
        } else {
            LeadAct::SliceLeads(names)
        });
    }
    if starts && !plans.is_empty() {
        acts.push(LeadAct::PlanLeads(plans));
    }
    acts.sort_by_key(LeadAct::place);
    acts
}

// The acts of each goal, in the order given: the free places of a repository go to the first goals
// first.
pub(crate) fn lead_acts(
    goals: &[GoalView],
    asked: &[Asked],
    free: &BTreeMap<PathBuf, u64>,
) -> Vec<Vec<LeadAct>> {
    goals
        .iter()
        .scan(free.clone(), |left, goal| {
            Some(goal_acts(goal, asked, left))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::pure::finding::Outcome;
    use crate::pure::review::Claimed;
    use crate::pure::state::{Facts, Open, Policy, SlicePlace, started_count, view};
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
    // not count as started, and what waits is open and has no branch (tests/stacked.bats proves a
    // started one that waits). Weighted so that any two of the rows 2 to 7 often meet in one goal: a
    // swap in their order must fail every run.
    fn given() -> impl Strategy<Value = Given> {
        let states = prop_oneof![
            4 => Just(State::Planned),
            1 => Just(State::BuildPlanReady),
            1 => Just(State::Made),
            1 => Just(State::Checked),
            4 => Just(State::ReadyToShip),
            1 => Just(State::Shipped),
            4 => Just(State::Split),
        ];
        let flags = [0.3, 0.5, 0.5, 0.5, 0.25, 0.4, 0.7, 0.7].map(proptest::bool::weighted);
        (states, flags).prop_map(|(state, flags)| {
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
            let may_wait = !started && !matches!(state, State::Shipped | State::Split);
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
            place: SlicePlace::default(),
            kind,
            after: Vec::new(),
            meets: Vec::new(),
            branch: String::new(),
            plan_path: String::new(),
            plan: None,
            work: None,
            entries: Vec::new(),
            changes: Vec::new(),
            setup: Vec::new(),
            owns: Vec::new(),
            parts: Vec::new(),
            unnamed: Vec::new(),
        };
        let policy = Policy {
            setup: &setup_with(&[]),
            shipped: &[],
            splits: &[],
            proven: &[],
            below: None,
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

    fn asked(slices: &[Given]) -> Vec<Asked> {
        slices
            .iter()
            .enumerate()
            .filter(|(_, given)| given.asked)
            .map(|(index, _)| Asked {
                goal: goal(),
                slice: slice(index),
                path: question_path(&slice(index)),
            })
            .collect()
    }

    // The free places of the one repository of these goals.
    fn places(free: u64) -> BTreeMap<PathBuf, u64> {
        BTreeMap::from([(SlicePlace::default().top, free)])
    }

    fn reviewed() -> RoadmapReview {
        RoadmapReview::Reviewed(Claimed::default())
    }

    fn texts(acts: &[LeadAct]) -> Vec<String> {
        acts.iter().map(ToString::to_string).collect()
    }

    // A goal before its first start: two or more slices, none started, each with a build plan that
    // counts or still planned. Any may have a question. Perhaps a proof step after them.
    fn unstarted() -> impl Strategy<Value = Vec<Given>> {
        (
            proptest::collection::vec(any::<[bool; 4]>(), 2..6),
            any::<bool>(),
        )
            .prop_map(|(drawn, proof)| {
                let slices = drawn
                    .into_iter()
                    .map(|[counts, waits, planned, asked]| Given {
                        state: if counts {
                            State::BuildPlanReady
                        } else {
                            State::Planned
                        },
                        planned: counts || planned,
                        asked,
                        ..bare(waits)
                    });
                let proof = proof.then(|| Given {
                    proof: true,
                    ..bare(true)
                });
                slices.chain(proof).collect()
            })
    }

    // A planned slice with no branch and nothing else.
    fn bare(waits: bool) -> Given {
        Given {
            state: State::Planned,
            proof: false,
            waits,
            started: false,
            planned: false,
            merged: false,
            asked: false,
            pushed: false,
            unnamed: false,
        }
    }

    fn names_of(slices: &[Given], of: impl Fn(&Given) -> bool) -> Vec<SliceName> {
        slices
            .iter()
            .enumerate()
            .filter(|(_, given)| !given.proof && of(given))
            .map(|(index, _)| slice(index))
            .collect()
    }

    fn acts_of(slices: &[Given], free: u64) -> Vec<LeadAct> {
        lead_acts(
            &[goal_of(reviewed(), slices)],
            &asked(slices),
            &places(free),
        )
        .concat()
    }

    // Each row of the table by itself: when it fits, and what it says.
    fn first_row(
        (no_roadmap, first): (bool, bool),
        index: usize,
        given: &Given,
    ) -> Option<(usize, String)> {
        let split = given.state == State::Split;
        let ready = given.state == State::BuildPlanReady && !(first && given.asked);
        let (name, command) = (slice(index), command(index));
        [
            (
                given.state == State::Shipped
                    || (split && !given.unnamed)
                    || (given.waits && (given.proof || ready)),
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
            drawn in proptest::collection::vec(given(), 1..7),
            no_roadmap in proptest::bool::weighted(0.2),
            finished in proptest::bool::weighted(0.1),
        ) {
            // A goal with no roadmap is one slice.
            let slices = if no_roadmap { drawn.get(..1).unwrap_or_default() } else { &drawn };
            let roadmap = if no_roadmap { RoadmapReview::NoRoadmap } else { reviewed() };
            let mut shown = goal_of(roadmap, slices);
            if finished {
                shown.unfinished = Vec::new();
            }
            let whole = |given: &&Given| !given.proof && given.state != State::Split;
            let first = slices.iter().filter(whole).count() > 1
                && !slices.iter().any(|given| {
                    !given.proof && (given.started || given.state == State::Shipped)
                });
            let rows: Vec<(usize, String, &Given)> = slices
                .iter()
                .enumerate()
                .filter_map(|(index, given)| {
                    first_row((no_roadmap, first), index, given)
                        .map(|(row, text)| (row, text, given))
                })
                .collect();
            let to_write = |given: &Given| first && !given.proof && given.state == State::Planned;
            let held = slices.iter().any(|given| to_write(given) && !given.asked);
            let mut wanted: Vec<String> = (1..7)
                .filter(|row| !(held && *row == 3))
                .flat_map(|row| rows.iter().filter(move |found| found.0 == row))
                .map(|found| found.1.clone())
                .collect();
            let (plan, make): (Vec<_>, Vec<_>) =
                rows.iter().filter(|found| found.0 == 7).partition(|(_, _, given)| {
                    !given.started && given.state == State::Planned && (given.waits || first)
                });
            let leads = |of: fn(&Given) -> bool| {
                make.iter().filter(move |found| of(found.2)).map(|found| found.1.clone())
            };
            let names: Vec<String> = leads(|given| given.started)
                .chain(leads(|given| !given.started && given.planned))
                .chain(leads(|given| !given.started && !given.planned))
                .collect();
            let lead = "start or continue the slice lead (shipit:slice)";
            if !names.is_empty() && !slices.iter().any(to_write) {
                let when = if first { "once the build plans agree (shipit-roadmap, step 9), " } else { "" };
                wanted.push(format!("{when}{lead}, if none runs: {}", names.join(", ")));
            }
            if !plan.is_empty() && !no_roadmap {
                let names: Vec<String> = plan.iter().map(|found| found.1.clone()).collect();
                wanted.push(format!(
                    "{lead} for the build plan only, if none runs: {}",
                    names.join(", ")
                ));
            }
            if finished {
                wanted.clear();
            }
            let acts = lead_acts(&[shown], &asked(slices), &places(9));
            prop_assert_eq!(acts.iter().map(|acts| texts(acts)).collect::<Vec<_>>(), [wanted]);
        }

        #[test]
        fn before_the_first_start_every_slice_with_no_counting_build_plan_is_named_for_its_plan_only(
            mut slices in unstarted(),
            free in 0..4_u64,
        ) {
            slices[0].state = State::Planned;
            let wanted = names_of(&slices, |given| given.state == State::Planned && !given.asked);
            let leads: Vec<LeadAct> = acts_of(&slices, free)
                .into_iter()
                .filter(|act| act.place() >= LeadAct::SliceLeads(Vec::new()).place())
                .collect();
            let wanted: Vec<LeadAct> =
                (!wanted.is_empty()).then_some(LeadAct::PlanLeads(wanted)).into_iter().collect();
            prop_assert_eq!(leads, wanted);
        }

        #[test]
        fn before_the_first_start_a_question_is_an_ask_only_once_no_other_build_plan_is_left_to_write(
            slices in unstarted(),
            free in 0..4_u64,
        ) {
            let left = names_of(&slices, |given| given.state == State::Planned && !given.asked);
            let wanted: Vec<LeadAct> = names_of(&slices, |given| given.asked && left.is_empty())
                .iter()
                .map(|name| LeadAct::Ask(question_path(name)))
                .collect();
            let asks: Vec<LeadAct> = acts_of(&slices, free)
                .into_iter()
                .filter(|act| matches!(act, LeadAct::Ask(_)))
                .collect();
            prop_assert_eq!(asks, wanted);
        }

        #[test]
        fn when_every_build_plan_counts_the_line_names_the_cross_check_before_the_first_start(
            waits in proptest::collection::vec(any::<bool>(), 2..6),
            free in 0..4_u64,
        ) {
            let ready: Vec<Given> = waits
                .into_iter()
                .map(|waits| Given {
                    state: State::BuildPlanReady,
                    planned: true,
                    ..bare(waits)
                })
                .collect();
            let made = Given {
                state: State::Made,
                started: true,
                planned: true,
                ..bare(false)
            };
            let named: Vec<SliceName> = names_of(&ready, |given| !given.waits)
                .into_iter()
                .take(usize::try_from(free).expect("a small number"))
                .collect();
            let first: Vec<LeadAct> =
                (!named.is_empty()).then(|| LeadAct::FirstLeads(named.clone())).into_iter().collect();
            prop_assert_eq!(acts_of(&ready, free), first);
            let begun: Vec<Given> = ready.iter().copied().chain([made]).collect();
            let later = std::iter::once(slice(ready.len())).chain(named).collect();
            prop_assert_eq!(acts_of(&begun, free), [LeadAct::SliceLeads(later)]);
        }

        #[test]
        fn over_all_goals_the_unstarted_slices_named_fit_the_free_places_and_started_ones_are_always_named(
            drawn in proptest::collection::vec(
                proptest::collection::vec(any::<[bool; 3]>(), 0..4), 1..4,
            ),
            unknown in 0..3_usize,
            cap in 1..8_u64,
        ) {
            let goals: Vec<GoalView> = drawn
                .iter()
                .map(|slices| {
                    let slices: Vec<Given> = slices
                        .iter()
                        .map(|[started, planned, waits]| Given {
                            state: State::Planned,
                            proof: false,
                            waits: *waits && !started,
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
            let given = lead_acts(&goals, &[], &places(free));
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
                let (waiting, new): (Vec<&View>, Vec<&View>) =
                    new.into_iter().partition(|view| view.lead.waits);
                prop_assert!(!waiting.iter().any(named));
                // Before its first start a goal makes none and takes no place: every slice is to plan.
                let first = started.is_empty() && goal.views.len() > 1;
                let (to_plan, new) =
                    if first { (goal.views.iter().collect(), Vec::new()) } else { (waiting, new) };
                prop_assert!(!to_plan.iter().any(named));
                let for_plan = |view: &&&View| {
                    acts.iter().any(|act| {
                        matches!(act, LeadAct::PlanLeads(names) if names.contains(&view.name))
                    })
                };
                prop_assert_eq!(to_plan.iter().filter(for_plan).count(), to_plan.len());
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
        fn free_places_are_counted_in_each_repository_alone(
            drawn in proptest::collection::vec(
                proptest::collection::vec((0..3_usize, any::<bool>()), 0..5), 1..4,
            ),
            free in proptest::array::uniform2(0..4_u64),
            other in 0..4_u64,
        ) {
            // The third repository has no entry.
            let tops = ["/backend", "/frontend", "/gone"].map(PathBuf::from);
            let goals: Vec<GoalView> = drawn
                .iter()
                .map(|slices| {
                    let given: Vec<Given> = slices
                        .iter()
                        .map(|(_, planned)| Given {
                            state: State::Planned,
                            proof: false,
                            waits: false,
                            started: false,
                            planned: *planned,
                            merged: false,
                            asked: false,
                            pushed: false,
                            unnamed: false,
                        })
                        .collect();
                    // One slice more, shipped in none of the three: the goal is past its first start.
                    let shipped = Given {
                        state: State::Shipped,
                        planned: true,
                        ..bare(false)
                    };
                    let all: Vec<Given> = given.into_iter().chain([shipped]).collect();
                    let mut goal = goal_of(reviewed(), &all);
                    for view in &mut goal.views {
                        view.place.top = PathBuf::from("/shipped");
                    }
                    for (view, (repo, _)) in goal.views.iter_mut().zip(slices) {
                        view.place.top = tops[*repo].clone();
                    }
                    goal
                })
                .collect();
            let named = |free: [u64; 2]| -> [Vec<(usize, SliceName)>; 3] {
                let free = tops.iter().cloned().zip(free).collect();
                let acts = lead_acts(&goals, &[], &free);
                tops.each_ref().map(|top| {
                    goals
                        .iter()
                        .zip(&acts)
                        .enumerate()
                        .flat_map(|(index, (goal, acts))| {
                            goal.views
                                .iter()
                                .filter(|view| view.place.top == *top)
                                .filter(|view| acts.iter().any(|act| {
                                    matches!(act, LeadAct::SliceLeads(names) if names.contains(&view.name))
                                }))
                                .map(move |view| (index, view.name.clone()))
                        })
                        .collect()
                })
            };
            let count = |repo: usize| {
                drawn.iter().flatten().filter(|(at, _)| *at == repo).count() as u64
            };
            let [back, front, gone] = named(free);
            prop_assert_eq!(back.len() as u64, count(0).min(free[0]));
            prop_assert_eq!(front.len() as u64, count(1).min(free[1]));
            prop_assert!(gone.is_empty());
            let [same, _, _] = named([free[0], other]);
            prop_assert_eq!(same, back);
        }

        #[test]
        fn without_an_approved_roadmap_no_unstarted_slice_is_named(
            slices in proptest::collection::vec(given(), 1..5),
            next in proptest::collection::vec(given(), 1..5),
            (roadmap, said) in proptest::sample::select(vec![
                (
                    RoadmapReview::Missing,
                    "shipit receipt plan-review roadmap --author <model>:<effort> --from <file> --goal demo",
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
            let full = lead_acts(&[goal_of(reviewed(), &slices)], &asked, &places(0));
            let alone = lead_acts(&[goal_of(reviewed(), &next)], &asked, &places(free));
            let goals = [goal_of(roadmap, &slices), goal_of(reviewed(), &next)];
            let wanted: Vec<Vec<String>> = full
                .iter()
                .map(|acts| {
                    // The one act that names slices with no branch when no place is free.
                    let kept = acts.iter().filter(|act| !matches!(act, LeadAct::PlanLeads(_)));
                    std::iter::once(said.to_owned()).chain(kept.map(ToString::to_string)).collect()
                })
                .chain(alone.iter().map(|acts| texts(acts)))
                .collect();
            let given = lead_acts(&goals, &asked, &places(free));
            prop_assert_eq!(given.iter().map(|acts| texts(acts)).collect::<Vec<_>>(), wanted);
        }
    }
}
