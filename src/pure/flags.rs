use std::ffi::{OsStr, OsString};

use crate::pure::failure::Failure;
use crate::pure::goal::GoalName;
use crate::pure::rank::{Worker, parse_worker};

// The word after a flag is taken whatever it starts with, but it must be text, not empty, and one
// line without control characters (the check findings use), so that it cannot fake a line of
// status or a terminal escape later.
pub(crate) fn take_value<'a>(
    flag: &str,
    next: Option<&'a OsString>,
    usage: &str,
) -> Result<&'a str, Failure> {
    let value = next
        .and_then(|value| value.to_str())
        .filter(|value| !value.is_empty())
        .ok_or_else(|| Failure::usage(format!("{flag} needs a value; {usage}")))?;
    if value.chars().any(char::is_control) {
        return Err(Failure::usage(format!(
            "{flag} must be one line, without control characters; {usage}"
        )));
    }
    Ok(value)
}

pub(crate) fn once(
    slot: &mut Option<String>,
    flag: &str,
    next: Option<&OsString>,
    usage: &str,
) -> Result<(), Failure> {
    let value = take_value(flag, next, usage)?;
    if slot.replace(value.to_owned()).is_some() {
        return Err(Failure::usage(format!("{flag} given twice; {usage}")));
    }
    Ok(())
}

pub(crate) fn goal_flag(
    slot: &mut Option<GoalName>,
    next: Option<&OsString>,
    usage: &str,
) -> Result<(), Failure> {
    let name = take_value("--goal", next, usage)?;
    let goal = GoalName::parse(name)
        .ok_or_else(|| Failure::usage(format!("--goal '{name}' is not a goal name; {usage}")))?;
    if slot.replace(goal).is_some() {
        return Err(Failure::usage(format!("--goal given twice; {usage}")));
    }
    Ok(())
}

// The goal a command names, read before its arguments are parsed: only where no repository gives
// the order of the errors.
pub(crate) fn goal_in(args: &[OsString]) -> Option<GoalName> {
    let mut rest = args.iter().skip_while(|arg| *arg != OsStr::new("--goal"));
    rest.next()?;
    GoalName::parse(rest.next()?.to_str()?)
}

pub(crate) fn worker_flag(flag: &str, text: Option<&str>, usage: &str) -> Result<Worker, Failure> {
    let text = text.ok_or_else(|| Failure::usage(format!("{flag} is required; {usage}")))?;
    parse_worker(text)
        .ok_or_else(|| Failure::usage(format!("{flag} '{text}' is not <model>:<effort>; {usage}")))
}

// The arguments of a command that takes one slice and `--goal`: the slice as typed.
pub(crate) fn slice_and_goal(
    args: &[OsString],
    usage: &str,
) -> Result<(String, Option<GoalName>), Failure> {
    let mut goal = None;
    let mut slice = Vec::new();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.to_str() {
            Some("--goal") => goal_flag(&mut goal, rest.next(), usage)?,
            Some(flag) if flag.starts_with("--") => return Err(unknown_argument(arg, usage)),
            Some(word) => slice.push(word.to_owned()),
            None => return Err(unknown_argument(arg, usage)),
        }
    }
    match slice.as_slice() {
        [only] => Ok((only.clone(), goal)),
        _ => Err(Failure::usage(usage)),
    }
}

pub(crate) fn unknown_argument(arg: &OsStr, usage: &str) -> Failure {
    Failure::usage(format!(
        "unknown argument '{}'; {usage}",
        arg.to_string_lossy()
    ))
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const USAGE: &str = "usage: shipit x";

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_flag_takes_the_next_word_and_only_once(word in "\\PC{1,10}", other in "\\PC{1,10}") {
            let mut slot = None;
            let first = OsString::from(&word);
            prop_assert_eq!(once(&mut slot, "--by", Some(&first), USAGE), Ok(()));
            prop_assert_eq!(slot.as_deref(), Some(word.as_str()));
            let second = OsString::from(&other);
            prop_assert_eq!(
                once(&mut slot, "--by", Some(&second), USAGE),
                Err(Failure::usage(format!("--by given twice; {USAGE}")))
            );
            prop_assert_eq!(
                take_value("--by", None, USAGE),
                Err(Failure::usage(format!("--by needs a value; {USAGE}")))
            );
            prop_assert!(take_value("--by", Some(&OsString::new()), USAGE).is_err());
        }

        #[test]
        fn a_value_with_a_control_character_is_refused(
            before in "[a-z ]{0,5}",
            control in "[\\x00-\\x1f\\x7f]",
            after in "[a-z ]{0,5}",
        ) {
            let value = OsString::from(format!("{before}{control}{after}"));
            let failure = take_value("--note", Some(&value), USAGE).expect_err("a control character");
            prop_assert_eq!(
                failure,
                Failure::usage(format!(
                    "--note must be one line, without control characters; {USAGE}"
                ))
            );
            let mut slot = None;
            prop_assert!(once(&mut slot, "--note", Some(&value), USAGE).is_err());
            prop_assert_eq!(slot, None);
        }

        #[test]
        fn the_goal_of_the_arguments_is_the_name_right_after_the_first_goal_flag(
            before in proptest::collection::vec("[a-z]{1,4}|--goal-file|--copy", 0..4),
            word in proptest::option::of("[a-zA-Z0-9 -]{1,6}|--goal"),
            after in proptest::collection::vec("[a-z]{1,4}|--goal", 0..4),
        ) {
            let args = |words: &[String]| words.iter().map(OsString::from).collect::<Vec<_>>();
            prop_assert_eq!(goal_in(&args(&before)), None);
            let given: Vec<String> = before
                .into_iter()
                .chain(["--goal".to_owned()])
                .chain(word.clone().into_iter().chain(after).filter(|_| word.is_some()))
                .collect();
            prop_assert_eq!(goal_in(&args(&given)), word.as_deref().and_then(GoalName::parse));
        }

        #[test]
        fn a_goal_flag_takes_exactly_a_goal_name(word in "[a-zA-Z0-9 -]{1,8}") {
            let mut slot = None;
            let next = OsString::from(&word);
            let result = goal_flag(&mut slot, Some(&next), USAGE);
            prop_assert_eq!(result.is_ok(), GoalName::parse(&word).is_some());
            prop_assert_eq!(slot.is_some(), result.is_ok());
        }
    }
}
