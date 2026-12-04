// Commands that install something on the machine itself, which a project's tools must never do:
// the machine notes list them, and the agent gets the notes' recipe instead.

use crate::pure::claude_hook::Answer;
use crate::pure::machine_notes::Notes;
use crate::pure::shell_words::{Parse, parse, program, raw_words_unquoted};

const INTERPRETERS: [&str; 12] = [
    "sh", "bash", "zsh", "dash", "ksh", "fish", "python", "python3", "perl", "ruby", "node",
    "script",
];

// A short flag cluster such as `-ix` holds the letter.
fn cluster_has(word: &str, letters: &[char]) -> bool {
    word.strip_prefix('-')
        .is_some_and(|rest| !rest.starts_with('-') && rest.chars().any(|c| letters.contains(&c)))
}

// A word runs a program by its name or by a path to it; a branch such as `slice/v1/watch` is neither.
fn runs_as(word: &str, names: &[&str]) -> bool {
    let base = if word.starts_with('/') || word.starts_with("./") || word.starts_with("../") {
        program(word)
    } else {
        word
    };
    names.contains(&base)
}

// A flag that hands the interpreter its program as a string: `-c`, `-e`, `-lc`, `-euc`.
fn is_string_flag(word: &str) -> bool {
    cluster_has(word, &['c', 'e'])
}

// For each interpreter in a segment that is given a string to run, the string (None when the
// flag is the last word).
fn interpreter_strings(words: &[String]) -> Vec<Option<&str>> {
    let mut found = Vec::new();
    for (at, word) in words.iter().enumerate() {
        if !runs_as(word, &INTERPRETERS) {
            continue;
        }
        let later = words.get(at + 1..).unwrap_or_default();
        for (offset, flag) in later.iter().enumerate() {
            if is_string_flag(flag) {
                found.push(later.get(offset + 1).map(String::as_str));
            }
        }
    }
    found
}

// `-S` is also in `-Syu`, but never in `--S…`.
fn matches_word(pattern: &str, word: &str) -> bool {
    if pattern == word {
        return true;
    }
    let mut letters = pattern.strip_prefix('-').unwrap_or_default().chars();
    match (letters.next(), letters.next(), pattern.starts_with('-')) {
        (Some(letter), None, true) if letter.is_ascii_alphanumeric() => word
            .strip_prefix('-')
            .is_some_and(|rest| !rest.starts_with('-') && rest.contains(letter)),
        _ => false,
    }
}

// Some word is the pattern's program, and every other word of the pattern comes after it.
fn in_segment(pattern: &[String], words: &[String]) -> bool {
    let Some((first, others)) = pattern.split_first() else {
        return false;
    };
    words.iter().enumerate().any(|(at, word)| {
        program(word) == first
            && others.iter().all(|other| {
                words
                    .iter()
                    .skip(at + 1)
                    .any(|later| matches_word(other, later))
            })
    })
}

// What cannot be read may only name the pattern, so it warns and never refuses.
fn in_raw_words(pattern: &[String], words: &[String]) -> bool {
    let mut remaining = pattern.iter();
    let mut wanted = remaining.next();
    for word in words {
        if wanted.is_some_and(|want| matches_word(want, word)) {
            wanted = remaining.next();
        }
    }
    !pattern.is_empty() && wanted.is_none()
}

#[derive(Clone, Copy)]
enum Found<'a> {
    Runs(&'a [String]),
    Named(&'a [String]),
}

// A run found in any plain reading beats a name found in an unreadable one, whatever the order.
fn matched<'a>(command: &str, notes: &'a Notes) -> Option<Found<'a>> {
    let found = |holds: &dyn Fn(&[String]) -> bool| {
        notes.never.0.iter().find(|p| holds(p)).map(Vec::as_slice)
    };
    match parse(command) {
        Parse::Complex(_) => {
            let words = raw_words_unquoted(command);
            found(&|pattern| in_raw_words(pattern, &words)).map(Found::Named)
        }
        Parse::Plain { segments, heredocs } => {
            let direct = found(&|pattern| {
                segments
                    .iter()
                    .any(|segment| in_segment(pattern, &segment.words))
            })
            .map(Found::Runs);
            // A heredoc is text for a file unless a shell or interpreter reads it.
            let read_as_commands = segments.iter().any(|segment| {
                segment
                    .words
                    .iter()
                    .any(|word| runs_as(word, &INTERPRETERS))
            });
            // The string given to `sh -c` is read as a command, too.
            let strings = segments
                .iter()
                .flat_map(|segment| interpreter_strings(&segment.words))
                .flatten();
            let from_heredocs = heredocs
                .iter()
                .filter(|_body| read_as_commands)
                .filter_map(|body| matched(body, notes));
            let from_strings = strings.filter_map(|text| matched(text, notes));
            let hits: Vec<Found<'a>> = direct
                .into_iter()
                .chain(from_heredocs)
                .chain(from_strings)
                .collect();
            hits.iter()
                .find(|hit| matches!(hit, Found::Runs(_)))
                .or_else(|| hits.first())
                .copied()
        }
    }
}

pub(crate) fn install_answer(command: &str, notes: &Notes) -> Answer {
    match matched(command, notes) {
        None => Answer::Pass,
        Some(Found::Runs(pattern)) => Answer::Deny(format!(
            "ShipIt: never install globally on this machine (\"{}\"). {}",
            pattern.join(" "),
            notes.recipe
        )),
        Some(Found::Named(pattern)) => Answer::Warn(format!(
            "ShipIt: this command may install globally (\"{}\"); ShipIt cannot read it as plain commands, so it does not refuse it. Never install globally on this machine. {}",
            pattern.join(" "),
            notes.recipe
        )),
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::pure::machine_notes::{BUILT_IN_RECIPE, Never, parse_notes};

    fn notes_with(patterns: &[Vec<String>]) -> Notes {
        Notes {
            never: Never(patterns.to_vec()),
            recipe: "Use the dev shell.".to_owned(),
        }
    }

    fn denied(answer: &Answer) -> bool {
        matches!(answer, Answer::Deny(_))
    }

    // The `x` keeps a generated name from being a keyword, `cd` or a wrapper.
    fn name() -> impl Strategy<Value = String> {
        "x[a-z]{1,5}"
    }

    fn pattern() -> impl Strategy<Value = Vec<String>> {
        (name(), proptest::collection::vec(name(), 0..3)).prop_map(|(program, rest)| {
            let mut words = vec![program];
            words.extend(rest);
            words
        })
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn pattern_anywhere_is_refused(
            pattern in pattern(),
            extra in proptest::collection::vec(name(), 0..3),
            wrapper in proptest::sample::select(&["", "sudo -H ", "env X=1 ", "nix develop -c ", "python -m "][..]),
            before in proptest::sample::select(&["", "ls; ", "cd d && "][..]),
        ) {
            let notes = notes_with(std::slice::from_ref(&pattern));
            let mut words = pattern.clone();
            words.extend(extra);
            let command = format!("{before}{wrapper}{}", words.join(" "));
            prop_assert_eq!(
                install_answer(&command, &notes),
                Answer::Deny(format!("ShipIt: never install globally on this machine (\"{}\"). Use the dev shell.", pattern.join(" ")))
            );
        }

        #[test]
        fn text_that_cannot_be_read_only_warns(
            pattern in pattern(),
            between in name(),
            mark in proptest::sample::select(&["$x", "$(id)", "`id`", "{a,b}", "~/x"][..]),
        ) {
            let notes = notes_with(std::slice::from_ref(&pattern));
            let spread = pattern.join(&format!(" {between} "));
            let command = format!("echo {mark} && {spread}");
            prop_assert_eq!(
                install_answer(&command, &notes),
                Answer::Warn(format!(
                    "ShipIt: this command may install globally (\"{}\"); ShipIt cannot read it as plain commands, so it does not refuse it. Never install globally on this machine. Use the dev shell.",
                    pattern.join(" ")
                ))
            );
            let reversed: Vec<String> = pattern.iter().rev().cloned().collect();
            let backwards = format!("echo {mark} && {}", reversed.join(" "));
            let wanted = in_raw_words(&pattern, &raw_words_unquoted(&backwards));
            prop_assert_eq!(
                matches!(install_answer(&backwards, &notes), Answer::Warn(_)),
                wanted
            );
            prop_assert!(!matches!(install_answer(&backwards, &notes), Answer::Deny(_)));
        }

        #[test]
        fn a_plain_run_wins_over_an_unreadable_name(
            pattern in pattern(),
            readings in proptest::collection::vec(
                (0..3_usize, any::<bool>(), proptest::sample::select(&["sh", "bash", "python3"][..])),
                1..5,
            ),
        ) {
            let notes = notes_with(std::slice::from_ref(&pattern));
            let words = pattern.join(" ");
            let mut line = Vec::new();
            let mut bodies = String::new();
            let mut any_run = false;
            for (at, (kind, plain, interpreter)) in readings.iter().enumerate() {
                let text = if *plain || *kind == 0 { words.clone() } else { format!("echo $x {words}") };
                match kind {
                    0 => {
                        any_run = true;
                        line.push(text);
                    }
                    1 => {
                        any_run |= *plain;
                        line.push(format!("bash <<'H{at}'"));
                        bodies = format!("{bodies}\n{text}\nH{at}");
                    }
                    _ => {
                        any_run |= *plain;
                        line.push(format!("{interpreter} -c '{text}'"));
                    }
                }
            }
            let command = format!("{}{bodies}", line.join(" && "));
            let expected = if any_run {
                denied(&install_answer(&command, &notes))
            } else {
                matches!(install_answer(&command, &notes), Answer::Warn(_))
            };
            prop_assert!(expected, "{}", command);
        }

        #[test]
        fn flag_clusters_match(rest in "[a-z]{0,3}", target in name()) {
            let notes = notes_with(&[vec!["pacman".to_owned(), "-S".to_owned()]]);
            let cluster = format!("pacman -S{rest} {target}");
            prop_assert!(denied(&install_answer(&cluster, &notes)));
            let before = format!("pacman -x{rest}S {target}");
            prop_assert!(denied(&install_answer(&before, &notes)));
            let long = format!("pacman --S{rest} {target}");
            prop_assert_eq!(install_answer(&long, &notes), Answer::Pass);
            let query = format!("pacman -Q{rest} {target}");
            prop_assert_eq!(install_answer(&query, &notes), Answer::Pass);
        }

        #[test]
        fn a_string_given_to_an_interpreter_is_judged_as_a_command(
            pattern in pattern(),
            interpreter in proptest::sample::select(&["sh", "bash", "/bin/sh", "zsh", "python3", "perl"][..]),
            flag in proptest::sample::select(&["-c", "-lc", "-euc", "-e"][..]),
            quote in proptest::sample::select(&["'", "\""][..]),
        ) {
            let notes = notes_with(std::slice::from_ref(&pattern));
            let text = pattern.join(" ");
            let run = format!("{interpreter} {flag} {quote}{text}{quote}");
            prop_assert!(denied(&install_answer(&run, &notes)), "{}", run);
            let nested = format!("{interpreter} {flag} {quote}ls; sudo {text}{quote}");
            prop_assert!(denied(&install_answer(&nested, &notes)), "{}", nested);
        }

        #[test]
        fn heredoc_bodies_are_data(
            pattern in pattern(),
            // The `x` makes the first word of a line no keyword and no `cd`. An unreadable body that a shell
            // reads is proven by `a_plain_run_wins_over_an_unreadable_name`; one written to a file, below.
            lines in proptest::collection::vec("x[a-z ]{0,9}", 0..3),
            program in proptest::sample::select(&["bash", "sh", "/bin/bash", "python3"][..]),
        ) {
            let notes = notes_with(std::slice::from_ref(&pattern));
            let body = format!("{}\n{}", lines.join("\n"), pattern.join(" "));
            prop_assume!(lines.iter().all(|line| line != "EOF"));
            let as_file = format!("cat > notes.md <<'EOF'\n{body}\nEOF");
            prop_assert_eq!(install_answer(&as_file, &notes), Answer::Pass);
            let unreadable_file = format!("cat > notes.md <<'EOF'\necho $x {}\nEOF", pattern.join(" "));
            prop_assert_eq!(install_answer(&unreadable_file, &notes), Answer::Pass);
            let read_by_shell = format!("{program} <<'EOF'\n{body}\nEOF");
            prop_assert!(denied(&install_answer(&read_by_shell, &notes)));
            let piped = format!("cat <<'EOF' | sh\n{body}\nEOF");
            prop_assert!(denied(&install_answer(&piped, &notes)));
        }

        #[test]
        fn quoted_text_never_installs(
            pattern in pattern().prop_filter("a pattern of a program and an argument", |p| p.len() > 1),
            quote in proptest::sample::select(&["'", "\""][..])) {
            let notes = notes_with(std::slice::from_ref(&pattern));
            let text = pattern.join(" ");
            for command in [
                format!("git commit -m {quote}{text}{quote}"),
                format!("echo {quote}{text}{quote}"),
                format!("git commit -m \"$(cat <<'EOF'\nuse {text} here\nEOF\n)\""),
            ] {
                prop_assert_eq!(install_answer(&command, &notes), Answer::Pass, "{}", command);
            }
        }

        #[test]
        fn other_programs_pass(words in proptest::collection::vec(name(), 0..4)) {
            let notes = parse_notes(None);
            for command in [
                "cargo build".to_owned(),
                "cargo test --all-targets".to_owned(),
                "nix develop -c cargo test".to_owned(),
                "npm install".to_owned(),
                "npm install left-pad".to_owned(),
                "pip --version".to_owned(),
                format!("echo {}", words.join(" ")),
            ] {
                prop_assert_eq!(install_answer(&command, &notes), Answer::Pass, "{}", command);
            }
            for command in ["pip install x", "npm install -g x", "npm i -gD x", "cargo install ripgrep", "brew install jq", "nix profile install nixpkgs#jq"] {
                prop_assert!(denied(&install_answer(command, &notes)), "{}", command);
            }
        }
    }

    #[test]
    fn the_message_is_exact() {
        assert_eq!(
            install_answer("sudo pip install requests", &parse_notes(None)),
            Answer::Deny(format!(
                "ShipIt: never install globally on this machine (\"pip install\"). {BUILT_IN_RECIPE}"
            ))
        );
        assert_eq!(
            install_answer("echo \"$x: do not pip install\"", &parse_notes(None)),
            Answer::Warn(format!(
                "ShipIt: this command may install globally (\"pip install\"); ShipIt cannot read it as plain commands, so it does not refuse it. Never install globally on this machine. {BUILT_IN_RECIPE}"
            ))
        );
    }
}
