// What the start of an agent names, and which repository judges it: the session can stand in a
// parent folder, or in another repository of the same goal.

use std::fmt;
use std::path::Path;

use serde_json::Value;

use crate::pure::agent_ledger::{Admitted, branch_line, one_named};
use crate::pure::claude_hook::{HookInput, place_of};
use crate::pure::goal::GoalName;
use crate::pure::roadmap::SliceName;

const REPO_LINE: &str = "shipit-repo:";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Work {
    Slice(GoalName, SliceName),
    Goal(GoalName),
}

impl Work {
    pub(crate) const fn goal(&self) -> &GoalName {
        match self {
            Self::Slice(goal, _) | Self::Goal(goal) => goal,
        }
    }
}

impl fmt::Display for Work {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Slice(goal, slice) => write!(f, "slice {goal}/{slice}"),
            Self::Goal(goal) => write!(f, "goal {goal}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Named<'a> {
    pub(crate) work: Option<Work>,
    pub(crate) line: Result<Option<&'a str>, &'static str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GoalIs {
    Unknown,
    One,
    Several,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum By<'a> {
    Folder,
    Slice,
    // Of the goal's repositories, which can be one.
    First,
    Line(&'a str),
    NoGoal,
}

// The rest of the line, so that a path can hold spaces.
fn repo_line(prompt: &str) -> Result<Option<&str>, &'static str> {
    one_named(
        prompt,
        REPO_LINE,
        str::trim,
        (
            "the shipit-repo line names no repository",
            "the prompt names two repositories",
        ),
    )
}

// Two different branch lines count as none here: the gates of the roles that need one refuse them.
fn named<'a>(prompt: &'a str, label: &str) -> Named<'a> {
    let place = place_of(branch_line(prompt).ok().flatten(), None, label);
    Named {
        work: place.and_then(|place| work_of(&place.goal, &place.slice)),
        line: repo_line(prompt),
    }
}

// A slice part that is no slice name is the goal's roadmap.
fn work_of(goal: &str, slice: &str) -> Option<Work> {
    let goal = GoalName::parse(goal)?;
    Some(match SliceName::parse(slice) {
        Some(slice) => Work::Slice(goal, slice),
        None => Work::Goal(goal),
    })
}

// What the start of an agent named, as its admitted line tells it: its stop has no prompt.
pub(crate) fn named_then(admitted: &Admitted) -> Named<'static> {
    let place = admitted.goal.as_deref().zip(admitted.slice.as_deref());
    Named {
        work: place.and_then(|(goal, slice)| work_of(goal, slice)),
        line: Ok(None),
    }
}

pub(crate) fn named_by(input: &HookInput) -> Named<'_> {
    let text = |key: &str| {
        let value = input.tool_input.as_ref().and_then(|value| value.get(key));
        value.and_then(Value::as_str).unwrap_or_default()
    };
    named(text("prompt"), text("description"))
}

// A goal in one repository is judged by the folder as long as that is a repository, whatever the
// line says: there nothing changed when goals over several repositories came.
pub(crate) fn judged_by<'a>(
    named: &Named<'a>,
    inside: bool,
    goal: GoalIs,
) -> Result<By<'a>, &'static str> {
    match (named.work.as_ref(), goal) {
        (Some(_), GoalIs::One) if inside => Ok(By::Folder),
        (Some(_), GoalIs::One) => named.line.map(|_| By::First),
        (Some(Work::Slice(..)), GoalIs::Several) => named.line.map(|_| By::Slice),
        (Some(Work::Goal(_)), GoalIs::Several) => named.line.map(|_| By::First),
        (work, GoalIs::Unknown) | (work @ None, GoalIs::One | GoalIs::Several) => {
            Ok(match named.line? {
                Some(path) => By::Line(path),
                None if inside || work.is_none() => By::Folder,
                None => By::NoGoal,
            })
        }
    }
}

fn in_name(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '-' | '_' | '.')
}

// What follows the folder's path at each place where the prompt names it, from the session's
// folder or absolute; a longer path that only ends in it is another folder.
fn after_path<'a>(prompt: &'a str, folder: &Path, session: &Path) -> Vec<&'a str> {
    let below = folder.strip_prefix(session).ok();
    let below = below.filter(|below| !below.as_os_str().is_empty());
    [(below, "./"), (Some(folder), "")]
        .into_iter()
        .filter_map(|(path, same)| Some((path?.to_str()?, same)))
        .flat_map(|(path, same)| {
            prompt.match_indices(path).filter_map(move |(at, _)| {
                let (before, rest) = prompt.split_at_checked(at)?;
                let before = before.strip_suffix(same).unwrap_or(before);
                let longer = before.ends_with(|c| in_name(c) || c == '/');
                rest.strip_prefix(path).filter(|_| !longer)
            })
        })
        .collect()
}

// A full stop can end the sentence, so it goes on the name only with more of a name after it.
pub(crate) fn path_in_prompt(prompt: &str, folder: &Path, session: &Path) -> bool {
    after_path(prompt, folder, session)
        .iter()
        .any(|rest| !rest.trim_start_matches('.').starts_with(in_name))
}

// The name of the worktree that the prompt gives below `parent`; a path inside it names it too.
// Only the signs of a sentence are dropped at its end: a name is never cut short.
pub(crate) fn review_name<'a>(
    prompt: &'a str,
    parent: &Path,
    session: &Path,
) -> Result<Option<&'a str>, &'static str> {
    let ends = |c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '`' | '/');
    let mut names: Vec<&str> = after_path(prompt, parent, session)
        .into_iter()
        .filter_map(|rest| rest.strip_prefix('/')?.split(ends).next())
        .map(|name| name.trim_end_matches(|c| !in_name(c) || c == '.'))
        .filter(|name| !name.is_empty())
        .collect();
    names.sort_unstable();
    names.dedup();
    match names.as_slice() {
        [] => Ok(None),
        [name] => Ok(Some(name)),
        [_, _, ..] => Err("the prompt names two review worktrees"),
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::pure::branch::parse_slice_branch;

    fn work(goal: &str, slice: &str) -> Work {
        let goal = GoalName::parse(goal).expect("a goal name");
        if slice == "roadmap" {
            Work::Goal(goal)
        } else {
            Work::Slice(goal, SliceName::parse(slice).expect("a slice name"))
        }
    }

    fn some_work() -> impl Strategy<Value = Work> {
        (
            "[ab]{1,2}",
            prop_oneof![Just("x"), Just("y"), Just("roadmap")],
        )
            .prop_map(|(goal, slice)| work(&goal, slice))
    }

    fn some_line() -> impl Strategy<Value = Result<Option<&'static str>, &'static str>> {
        prop_oneof![
            Just(Ok(None)),
            Just(Ok(Some("../front end"))),
            Just(Err("the prompt names two repositories")),
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_prompt_names_one_repository_or_is_refused(
            before in "[a-zA-Z ]{0,10}",
            path in "[a-z./]([a-z ./-]{0,8}[a-z.])?",
            other in "[a-z./]([a-z ./-]{0,8}[a-z.])?",
            again in 0_usize..3,
        ) {
            prop_assert_eq!(repo_line(&before), Ok(None));
            let more = format!("shipit-repo:{path}\n{before}\n").repeat(again);
            let prompt = format!("{before}\n  shipit-repo: {path}  \n{more}");
            prop_assert_eq!(repo_line(&prompt), Ok(Some(path.as_str())));
            let prompt = format!("{prompt}shipit-repo: {other}");
            let both = if path == other {
                Ok(Some(path.as_str()))
            } else {
                Err("the prompt names two repositories")
            };
            prop_assert_eq!(repo_line(&prompt), both);
            let empty = format!("{before}\nshipit-repo: \nshipit-repo: {path}");
            prop_assert_eq!(repo_line(&empty), Err("the shipit-repo line names no repository"));
        }

        #[test]
        fn a_start_is_judged_by_the_first_thing_it_names(
            branches in proptest::collection::vec(prop_oneof![
                ("[ab]", "[xy]").prop_map(|(goal, slice)| format!("slice/{goal}/{slice}")),
                Just("plain/x".to_owned()),
            ], 0..3),
            label in proptest::option::of(("[cd]", prop_oneof![Just("x"), Just("roadmap")])),
            repo in proptest::option::of("[a-z]{1,4}"),
        ) {
            let prompt = std::iter::once("Do it.".to_owned())
                .chain(branches.iter().map(|branch| format!("shipit-branch: {branch}")))
                .chain(repo.iter().map(|repo| format!("shipit-repo: {repo}")))
                .collect::<Vec<_>>()
                .join("\n");
            let written = label.as_ref().map_or_else(
                || "d".to_owned(),
                |(goal, slice)| format!("{goal}·{slice}·planner·opus"),
            );
            let first = branches.first().filter(|first| branches.iter().all(|other| other == *first));
            let by_branch = first.and_then(|branch| parse_slice_branch(branch));
            let wanted = by_branch
                .map(|(goal, slice)| Work::Slice(goal, slice))
                .or_else(|| label.as_ref().map(|(goal, slice)| work(goal, slice)));
            prop_assert_eq!(
                named(&prompt, &written),
                Named { work: wanted, line: Ok(repo.as_deref()) }
            );
        }

        #[test]
        fn the_goal_and_the_folder_say_which_repository_judges(
            work in some_work(),
            line in some_line(),
            inside in any::<bool>(),
        ) {
            let by = |work: Option<&Work>, inside: bool, goal: GoalIs| {
                judged_by(&Named { work: work.cloned(), line }, inside, goal)
            };
            let of_work = match &work {
                Work::Slice(..) => By::Slice,
                Work::Goal(_) => By::First,
            };
            prop_assert_eq!(by(Some(&work), inside, GoalIs::Several), line.map(|_| of_work));
            prop_assert_eq!(by(Some(&work), true, GoalIs::One), Ok(By::Folder));
            prop_assert_eq!(by(Some(&work), false, GoalIs::One), line.map(|_| By::First));
            let no_goal = by(None, inside, GoalIs::Unknown);
            prop_assert_eq!(&no_goal, &line.map(|path| path.map_or(By::Folder, By::Line)));
            let unknown = by(Some(&work), inside, GoalIs::Unknown);
            if line == Ok(None) && !inside {
                prop_assert_eq!(unknown, Ok(By::NoGoal));
            } else {
                prop_assert_eq!(unknown, no_goal);
            }
        }

        #[test]
        fn a_folder_is_found_in_a_prompt_by_its_path_from_the_session(
            session in "/[a-z]{1,3}( [a-z]{1,3})?",
            repo in "[a-z]{1,3}( [a-z]{1,3})?",
            before in prop_oneof![Just(""), Just("./"), Just("cd "), Just("\""), Just("Work in\n")],
            after in prop_oneof![Just(""), Just("."), Just(". Go on."), Just("/src"), Just("\""), Just(" && x")],
            longer in prop_oneof![Just("-2"), Just("2"), Just("_b"), Just(".old"), Just("é")],
            above in prop_oneof![Just("old/"), Just("../"), Just("x"), Just("-"), Just("/")],
        ) {
            let session = Path::new(&session);
            let relative = format!("{repo}/.shipit/wt/demo/beta");
            let folder = session.join(&relative);
            let absolute = folder.display().to_string();
            let found = |prompt: &str| path_in_prompt(prompt, &folder, session);
            for path in [&relative, &absolute] {
                let before = if *path == absolute { before.trim_end_matches("./") } else { before };
                let named = format!("{before}{path}{after}");
                prop_assert!(found(&named), "{named}");
                let other = format!("{before}{path}{longer}{after}");
                prop_assert!(!found(&other), "{other}");
                let both = format!("{other} {named}");
                prop_assert!(found(&both), "{both}");
            }
            let other = format!("{above}{relative}{after}");
            prop_assert!(!found(&other), "{other}");
            let elsewhere = Path::new("/elsewhere");
            let named = format!("{before}{relative}{after}");
            prop_assert!(!path_in_prompt(&named, &folder, elsewhere), "{named}");
            // `./` before an absolute path leads to another folder.
            let named = format!("{before}{absolute}{after}");
            prop_assert_eq!(path_in_prompt(&named, &folder, elsewhere), before != "./");
        }

        #[test]
        fn the_name_of_a_review_worktree_is_read_whole_from_the_prompt(
            name in "[a-z0-9]([a-z0-9_.-]{0,6}[a-z0-9])?",
            other in "[a-z0-9]([a-z0-9_.-]{0,6}[a-z0-9])?",
            absolute in any::<bool>(),
            end in prop_oneof![
                Just(""), Just("."), Just(". Go on."), Just(", then"), Just("\""), Just("'"),
                Just("`"), Just("\nMore."), Just("/"), Just("/reviewer-review.md"),
            ],
            none in prop_oneof![Just(""), Just("/"), Just("/.."), Just("."), Just("-2/r1"), Just("/ r1")],
        ) {
            let session = Path::new("/w/two words");
            let parent = session.join("frontend/.claude/worktrees/review/demo/beta");
            let shown = if absolute {
                parent.display().to_string()
            } else {
                "frontend/.claude/worktrees/review/demo/beta".to_owned()
            };
            let read = |prompt: &str| review_name(prompt, &parent, session).map(|name| name.map(str::to_owned));
            let once = format!("Work in {shown}/{name}{end}");
            prop_assert_eq!(read(&once), Ok(Some(name.clone())));
            let inside = format!("{once} Write {}/{name}/reviewer-review.md.", parent.display());
            prop_assert_eq!(read(&inside), Ok(Some(name.clone())));
            let two = format!("{once} Not in {shown}/{other}.");
            let one = if other == name {
                Ok(Some(name.clone()))
            } else {
                Err("the prompt names two review worktrees")
            };
            prop_assert_eq!(read(&two), one);
            prop_assert_eq!(read(&format!("Work in {shown}{none}")), Ok(None));
            // A name is never cut short: the rule for a plain name refuses it.
            let odd = format!("{name}+x");
            prop_assert_eq!(read(&format!("Work in {shown}/{odd}{end}")), Ok(Some(odd)));
        }
    }
}
