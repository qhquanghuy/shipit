use crate::pure::goal::GoalName;
use crate::pure::goal_repo::shown_path;
use crate::pure::receipt::Oid;
use crate::pure::review::ReceiptKind;
use crate::pure::risk::Level;
use crate::pure::roadmap::SliceName;
use crate::pure::state::{Facts, Folder, Kind, Policy, State, View, move_due, waits_for};
use crate::pure::worktrees::{Removable, Why, size_text};

// What the command of the next step is decided from: the view's state and the facts it was made
// from, so the line and the view cannot disagree.
#[derive(Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "a table of independent facts of one slice"
)]
pub(crate) struct Step<'a> {
    pub(crate) goal: &'a GoalName,
    pub(crate) slice: &'a SliceName,
    pub(crate) branch: &'a str,
    pub(crate) kind: Kind,
    pub(crate) state: State,
    // The base's commit that merged the slice, when it is not logged shipped yet.
    pub(crate) merged: Option<&'a Oid>,
    // An earlier slice has not shipped.
    pub(crate) waiting: bool,
    // It stands on a slice that has shipped since.
    pub(crate) move_due: bool,
    // A build plan is filed and no review of it is on record: a review that asked for rework is
    // the planner's to answer, so no command names it.
    pub(crate) plan_unreviewed: bool,
    pub(crate) started: bool,
    pub(crate) pushed: bool,
    // The first review of this version that no receipt stands for.
    pub(crate) owed: Option<ReceiptKind>,
    // None where the command runs in the folder status stands in.
    pub(crate) folder: Option<&'a Folder>,
}

// The first review that has no receipt: the second opinion is asked at the full level only, the
// test drive of a slice marked for one. A receipt that is there but not counting is the maker's
// to fix, so no command names it.
pub(crate) fn first_owed(
    held: &[ReceiptKind],
    (full, test_drive): (bool, bool),
) -> Option<ReceiptKind> {
    [
        (ReceiptKind::InformedReview, true),
        (ReceiptKind::SecondOpinion, full),
        (ReceiptKind::TestDrive, test_drive),
    ]
    .into_iter()
    .find(|(kind, asked)| *asked && !held.contains(kind))
    .map(|(kind, _asked)| kind)
}

// None where the step is a person's or an agent's work and no command does it.
pub(crate) fn next_command(step: &Step<'_>) -> Option<String> {
    let (goal, slice) = (step.goal, step.slice);
    match (step.kind, step.state) {
        (Kind::Slice { .. } | Kind::Proof, State::Shipped | State::Split) => None,
        (Kind::Slice { .. }, _) if step.merged.is_some() => step
            .merged
            .map(|commit| format!("shipit log {slice} shipped --merge {commit} --goal {goal}")),
        (Kind::Slice { .. }, State::BuildPlanReady | State::Made | State::Checked)
            if step.move_due =>
        {
            Some(onto_base_command(goal, slice))
        }
        (Kind::Proof, _) => (!step.waiting)
            .then(|| format!("shipit log {slice} shipped --note <evidence> --goal {goal}")),
        (Kind::Slice { .. }, State::Planned) => step
            .plan_unreviewed
            .then(|| format!("shipit receipt plan-review {slice} --from <file> --goal {goal}")),
        (Kind::Slice { .. }, State::BuildPlanReady) => {
            (!step.started && !step.waiting).then(|| format!("shipit start {slice} --goal {goal}"))
        }
        (Kind::Slice { .. }, State::Made) => Some(step.folder.map_or_else(
            || "shipit check".to_owned(),
            |folder| format!("cd {} && shipit check", folder.worktree),
        )),
        (Kind::Slice { .. }, State::Checked) => step.owed.map(|kind| {
            format!(
                "shipit receipt {} {slice} --from <file> --goal {goal}",
                kind.name()
            )
        }),
        (Kind::Slice { .. }, State::ReadyToShip) => Some(if step.pushed {
            format!("shipit wait {slice} --goal {goal}")
        } else {
            push_command(step.branch, step.folder)
        }),
    }
}

// The folder is the repository's main working copy, which is there when the worktree is not.
pub(crate) fn push_command(branch: &str, folder: Option<&Folder>) -> String {
    folder.map_or_else(
        || format!("git push -u origin {branch}"),
        |folder| format!("git -C {} push -u origin {branch}", folder.top),
    )
}

pub(crate) fn onto_base_command(goal: &GoalName, slice: &SliceName) -> String {
    format!("shipit onto-base {slice} --goal {goal}")
}

// `removable_line` for a reader outside the repository: git finds a worktree and its branch only
// from there. With `-C` a relative path would count from there too, so the command has the whole one.
pub(crate) fn removal_elsewhere(found: &Removable, folder: &Folder, size: u64) -> String {
    let Folder { worktree, top } = folder;
    let force = if found.locked { "-f -f" } else { "--force" };
    let remove = format!(
        "git -C {top} worktree remove {} {force}",
        shown_path(&found.path, None)
    );
    let told = format!("worktree {worktree}, {}", size_text(size));
    match &found.why {
        Why::AgentEnded(id) => format!(
            "{told}, its agent ended: {remove}, then git -C {top} branch -d worktree-agent-{id}"
        ),
        Why::SliceShipped(goal, slice) => {
            format!("{told}, slice {goal}/{slice} shipped: {remove}")
        }
    }
}

pub(crate) fn command_of(
    (facts, view): (&Facts, &View),
    policy: &Policy<'_>,
    merged: Option<&Oid>,
) -> Option<String> {
    let work = facts.work.as_ref();
    let held: Vec<ReceiptKind> = [
        (
            ReceiptKind::InformedReview,
            work.and_then(|work| work.informed.as_ref()),
        ),
        (
            ReceiptKind::SecondOpinion,
            work.and_then(|work| work.second.as_ref()),
        ),
        (
            ReceiptKind::TestDrive,
            work.and_then(|work| work.drive.as_ref()),
        ),
    ]
    .into_iter()
    .filter_map(|(kind, receipt)| receipt.map(|_| kind))
    .collect();
    let full = view
        .review
        .as_ref()
        .is_none_or(|risk| risk.level() == Level::Full);
    next_command(&Step {
        goal: &facts.goal,
        slice: &facts.name,
        branch: &facts.branch,
        kind: facts.kind,
        state: view.state,
        merged,
        waiting: !waits_for(facts, policy).is_empty(),
        move_due: move_due(facts, policy),
        plan_unreviewed: facts
            .plan
            .as_ref()
            .is_some_and(|plan| plan.review.is_none()),
        started: work.is_some(),
        pushed: work.is_some_and(|work| work.pushed),
        owed: first_owed(&held, (full, view.test_drive)),
        folder: facts.place.folder.as_ref(),
    })
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::pure::testing::oid;
    use crate::pure::worktrees::removable_line;

    fn config() -> ProptestConfig {
        ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        }
    }

    fn state() -> impl Strategy<Value = State> {
        prop_oneof![
            Just(State::Planned),
            Just(State::BuildPlanReady),
            Just(State::Made),
            Just(State::Checked),
            Just(State::ReadyToShip),
            Just(State::Shipped),
            Just(State::Split),
        ]
    }

    fn kind() -> impl Strategy<Value = Kind> {
        prop_oneof![
            any::<bool>().prop_map(|test_drive| Kind::Slice { test_drive }),
            Just(Kind::Proof),
        ]
    }

    fn owed() -> impl Strategy<Value = Option<ReceiptKind>> {
        prop_oneof![
            Just(None),
            Just(Some(ReceiptKind::InformedReview)),
            Just(Some(ReceiptKind::SecondOpinion)),
            Just(Some(ReceiptKind::TestDrive)),
        ]
    }

    fn goal() -> GoalName {
        GoalName::parse("demo").expect("a goal name")
    }

    fn slice() -> SliceName {
        SliceName::parse("alpha").expect("a slice name")
    }

    fn command(
        step: (Kind, State),
        before: (bool, bool, bool),
        work: (bool, bool, Option<ReceiptKind>),
    ) -> Option<String> {
        command_in(None, step, before, work)
    }

    fn command_in(
        folder: Option<&Folder>,
        step: (Kind, State),
        before: (bool, bool, bool),
        work: (bool, bool, Option<ReceiptKind>),
    ) -> Option<String> {
        command_with(false, folder, (step, before, work))
    }

    type Drawn = (
        (Kind, State),
        (bool, bool, bool),
        (bool, bool, Option<ReceiptKind>),
    );

    fn command_with(
        move_due: bool,
        folder: Option<&Folder>,
        ((kind, state), (merged, waiting, plan_unreviewed), (started, pushed, owed)): Drawn,
    ) -> Option<String> {
        let at = oid('a');
        next_command(&Step {
            goal: &goal(),
            slice: &slice(),
            branch: "slice/demo/alpha",
            kind,
            state,
            merged: merged.then_some(&at),
            waiting,
            move_due,
            plan_unreviewed,
            started,
            pushed,
            owed,
            folder,
        })
    }

    proptest! {
        #![proptest_config(config())]

        #[test]
        fn a_command_for_another_folder_names_it_and_every_other_command_is_unchanged(
            kind in kind(),
            state in state(),
            before in any::<(bool, bool, bool)>(),
            (started, pushed, owed) in (any::<bool>(), any::<bool>(), owed()),
        ) {
            let folder = Folder {
                worktree: "frontend/.shipit/wt/demo/alpha".to_owned(),
                top: "frontend".to_owned(),
            };
            let work = (started, pushed, owed);
            let wanted = command((kind, state), before, work).map(|here| match here.as_str() {
                "shipit check" => "cd frontend/.shipit/wt/demo/alpha && shipit check".to_owned(),
                "git push -u origin slice/demo/alpha" => {
                    "git -C frontend push -u origin slice/demo/alpha".to_owned()
                }
                _ => here,
            });
            prop_assert_eq!(command_in(Some(&folder), (kind, state), before, work), wanted);
        }

        #[test]
        fn a_removal_in_another_repository_names_it_in_each_git_command_and_reads_as_the_one_here(
            agent in proptest::option::of("[a-z0-9]{1,6}"),
            locked in any::<bool>(),
            size in any::<u64>(),
        ) {
            let path = "/o/frontend/.shipit/wt/demo/alpha";
            let folder = Folder {
                worktree: path.to_owned(),
                top: "../frontend".to_owned(),
            };
            let why = agent.map_or_else(|| Why::SliceShipped(goal(), slice()), Why::AgentEnded);
            let found = Removable { path: path.into(), why, locked };
            let said = removal_elsewhere(&found, &folder, size);
            let here = removable_line(&found, None, size);
            prop_assert_eq!(said, here.replace("git ", "git -C ../frontend "));
        }

        #[test]
        fn a_merged_slice_names_the_log_of_its_merge_whatever_its_state(
            test_drive in any::<bool>(),
            state in state(),
            waiting in any::<bool>(),
            owed in owed(),
        ) {
            let said = command(
                (Kind::Slice { test_drive }, state), (true, waiting, true), (true, true, owed),
            );
            let wanted = format!("shipit log alpha shipped --merge {} --goal demo", oid('a'));
            let open = !matches!(state, State::Shipped | State::Split);
            prop_assert_eq!(said, open.then_some(wanted));
        }

        #[test]
        fn a_shipped_or_split_slice_has_no_next_command(
            kind in kind(),
            split in any::<bool>(),
            (merged, waiting, plan) in (any::<bool>(), any::<bool>(), any::<bool>()),
            (started, pushed, owed) in (any::<bool>(), any::<bool>(), owed()),
        ) {
            let state = if split { State::Split } else { State::Shipped };
            prop_assert_eq!(
                command((kind, state), (merged, waiting, plan), (started, pushed, owed)),
                None
            );
        }

        #[test]
        fn an_open_slice_that_is_not_merged_has_at_most_one_command_and_it_names_the_slice(
            kind in kind(),
            state in state(),
            (waiting, plan) in (any::<bool>(), any::<bool>()),
            (started, pushed, owed) in (any::<bool>(), any::<bool>(), owed()),
        ) {
            let said = command((kind, state), (false, waiting, plan), (started, pushed, owed));
            if let Some(said) = said {
                prop_assert!(!said.contains('\n'));
                let mine = said.contains("alpha") || said == "shipit check";
                prop_assert!(mine, "{}", said);
            }
        }

        #[test]
        fn a_ready_slice_pushes_its_branch_then_waits_for_the_merge(
            test_drive in any::<bool>(),
            pushed in any::<bool>(),
        ) {
            let said = command(
                (Kind::Slice { test_drive }, State::ReadyToShip),
                (false, false, true),
                (true, pushed, None),
            );
            let wanted = if pushed {
                "shipit wait alpha --goal demo"
            } else {
                "git push -u origin slice/demo/alpha"
            };
            prop_assert_eq!(said.as_deref(), Some(wanted));
        }

        #[test]
        fn a_slice_to_start_names_its_start_unless_it_waits_for_an_earlier_one(
            started in any::<bool>(),
            waiting in any::<bool>(),
        ) {
            let said = command(
                (Kind::Slice { test_drive: false }, State::BuildPlanReady),
                (false, waiting, true),
                (started, false, None),
            );
            let wanted = (!started && !waiting).then(|| "shipit start alpha --goal demo".to_owned());
            prop_assert_eq!(said, wanted);
        }

        #[test]
        fn the_move_is_the_only_command_once_the_slice_below_has_shipped(
            state in state(),
            test_drive in any::<bool>(),
            (merged, plan) in any::<(bool, bool)>(),
            (pushed, owed, away) in (any::<bool>(), owed(), any::<bool>()),
        ) {
            let folder = Folder {
                worktree: "frontend/.shipit/wt/demo/alpha".to_owned(),
                top: "frontend".to_owned(),
            };
            let folder = away.then_some(&folder);
            let step = ((Kind::Slice { test_drive }, state), (merged, false, plan), (true, pushed, owed));
            let made = matches!(state, State::BuildPlanReady | State::Made | State::Checked);
            let wanted = if made && !merged {
                Some("shipit onto-base alpha --goal demo".to_owned())
            } else {
                command_with(false, folder, step)
            };
            prop_assert_eq!(command_with(true, folder, step), wanted);
        }

        #[test]
        fn a_proof_step_names_its_shipping_once_nothing_is_awaited(waiting in any::<bool>()) {
            let said = command((Kind::Proof, State::Planned), (false, waiting, false), (false, false, None));
            let wanted = (!waiting)
                .then(|| "shipit log alpha shipped --note <evidence> --goal demo".to_owned());
            prop_assert_eq!(said, wanted);
        }

        #[test]
        fn a_checked_slice_asks_for_the_owed_review_and_a_made_one_for_the_check(
            owed in owed(),
        ) {
            let checked = command(
                (Kind::Slice { test_drive: true }, State::Checked),
                (false, false, true),
                (true, false, owed),
            );
            let wanted = owed.map(|kind| format!("shipit receipt {} alpha --from <file> --goal demo", kind.name()));
            prop_assert_eq!(checked, wanted);
            let made = command(
                (Kind::Slice { test_drive: false }, State::Made),
                (false, false, true),
                (true, false, owed),
            );
            prop_assert_eq!(made.as_deref(), Some("shipit check"));
        }

        #[test]
        fn the_owed_review_is_the_first_asked_one_without_a_receipt(
            held in proptest::collection::vec(
                prop_oneof![
                    Just(ReceiptKind::InformedReview),
                    Just(ReceiptKind::SecondOpinion),
                    Just(ReceiptKind::TestDrive),
                ],
                0..4,
            ),
            full in any::<bool>(),
            test_drive in any::<bool>(),
        ) {
            let owed = first_owed(&held, (full, test_drive));
            let asked: Vec<ReceiptKind> = [
                (ReceiptKind::InformedReview, true),
                (ReceiptKind::SecondOpinion, full),
                (ReceiptKind::TestDrive, test_drive),
            ]
            .into_iter()
            .filter(|(_, asked)| *asked)
            .map(|(kind, _)| kind)
            .collect();
            let first_missing = asked.iter().find(|kind| !held.contains(kind)).copied();
            prop_assert_eq!(owed, first_missing);
        }
    }
}
