use crate::pure::setup_source::{PRIVATE_LABEL, SetupSource};

pub(crate) const TOOLS: [&str; 15] = [
    "git",
    "bash",
    "gh",
    "jq",
    "rg",
    "fd",
    "nix",
    "cargo",
    "rustc",
    "node",
    "npm",
    "python3",
    "uv",
    "docker",
    "shellcheck",
];

const GIT_NEEDED: (u64, u64) = (2, 39);

const INSTALLS: &str = "missing tool: Use what the project provides (for example its nix develop shell). If a tool is still missing, ask the owner; never install it globally.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ToolState {
    Have(String),
    Missing,
    NoAnswer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Signal {
    Ci,
    Ssh,
    Display,
    Wayland,
}

// A person at a screen can answer a question; CI and a remote shell cannot, and on a system
// with a display server the absence of one means nobody is looking.
pub(crate) fn headless(os: &str, signals: &[Signal]) -> bool {
    if signals.contains(&Signal::Ci) || signals.contains(&Signal::Ssh) {
        return true;
    }
    let has_screen = signals.contains(&Signal::Display) || signals.contains(&Signal::Wayland);
    matches!(os, "linux" | "freebsd" | "openbsd" | "netbsd" | "dragonfly") && !has_screen
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Writability {
    Writable,
    ReadOnly,
    CanCreate,
    CannotCreate,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SetupHealth {
    Ok(SetupSource),
    Missing,
    Invalid(SetupSource, String),
    NotARepository,
}

#[derive(Debug)]
pub(crate) struct Doctor {
    pub(crate) os: String,
    pub(crate) arch: String,
    pub(crate) headless: bool,
    pub(crate) agent_config: Writability,
    pub(crate) tools: Vec<(String, ToolState)>,
    pub(crate) pmd: Option<String>,
    pub(crate) setup: SetupHealth,
}

// Below 2.39, or not `git version X.Y...` at all.
pub(crate) fn git_too_old(version: &str) -> bool {
    let number = |part: Option<&str>| {
        let digits: String = part?.chars().take_while(char::is_ascii_digit).collect();
        digits.parse::<u64>().ok()
    };
    let mut parts = version
        .strip_prefix("git version ")
        .map(|rest| rest.split('.'));
    let major = number(parts.as_mut().and_then(Iterator::next));
    let minor = number(parts.as_mut().and_then(Iterator::next));
    match (major, minor) {
        (Some(major), Some(minor)) => (major, minor) < GIT_NEEDED,
        (Some(_), None) | (None, _) => true,
    }
}

// The first problem of a setup file's message: the second line of an `is invalid:` list, else
// the message itself.
pub(crate) fn first_problem(message: &str) -> String {
    let mut lines = message.lines();
    let first = lines.next().unwrap_or_default();
    if first.ends_with("is invalid:") {
        lines.next().unwrap_or(first).to_owned()
    } else {
        first.to_owned()
    }
}

// pmd is told only where a check needs it and this PATH lacks it. It is not run through the
// prefix, which may take minutes: the command that answers is given instead.
pub(crate) fn pmd_line(checks: &[&str], prefix: &[&str], on_path: bool) -> Option<String> {
    let needed = checks.iter().any(|check| check.contains("measure clones"));
    (needed && !on_path).then(|| {
        if prefix.is_empty() {
            "  pmd missing (gate.check runs shipit measure clones, which needs it)".to_owned()
        } else {
            format!(
                "  pmd not on this PATH (gate.check runs shipit measure clones through gate.environment.prefix; see: {} pmd --version)",
                prefix.join(" ")
            )
        }
    })
}

fn agent_config_text(writability: Writability) -> &'static str {
    match writability {
        Writability::Writable => "writable",
        Writability::ReadOnly => "read-only",
        Writability::CanCreate => "missing (can be created)",
        Writability::CannotCreate => "missing (cannot be created)",
    }
}

fn tool_line(tool: &str, state: &ToolState) -> String {
    match state {
        ToolState::Have(version) if tool == "git" && git_too_old(version) => format!(
            "  {tool} {version} (too old: ShipIt needs {}.{} or newer)",
            GIT_NEEDED.0, GIT_NEEDED.1
        ),
        ToolState::Have(version) => format!("  {tool} {version}"),
        ToolState::Missing => format!("  {tool} missing"),
        ToolState::NoAnswer => format!("  {tool} no answer"),
    }
}

pub(crate) fn report(doctor: &Doctor) -> Vec<String> {
    let mut lines = vec![
        format!(
            "machine: {} {}, headless: {}",
            doctor.os,
            doctor.arch,
            if doctor.headless { "yes" } else { "no" }
        ),
        format!(
            "agent config: ~/.claude/CLAUDE.md {}",
            agent_config_text(doctor.agent_config)
        ),
        "tools:".to_owned(),
    ];
    lines.extend(
        doctor
            .tools
            .iter()
            .map(|(tool, state)| tool_line(tool, state)),
    );
    lines.extend(doctor.pmd.clone());
    lines.push(match &doctor.setup {
        SetupHealth::Ok(SetupSource::Committed) => "setup: .config/shipit.toml ok".to_owned(),
        SetupHealth::Ok(SetupSource::Private) => format!("setup: {PRIVATE_LABEL} ok (private)"),
        SetupHealth::Missing => "setup: .config/shipit.toml missing".to_owned(),
        SetupHealth::Invalid(SetupSource::Committed, problem) => {
            format!("setup: .config/shipit.toml invalid: {problem}")
        }
        SetupHealth::Invalid(SetupSource::Private, problem) => {
            format!("setup: {PRIVATE_LABEL} invalid: {problem}")
        }
        SetupHealth::NotARepository => "setup: not in a git repository".to_owned(),
    });
    lines.push(INSTALLS.to_owned());
    lines
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn signals() -> impl Strategy<Value = Vec<Signal>> {
        proptest::sample::subsequence(
            vec![Signal::Ci, Signal::Ssh, Signal::Display, Signal::Wayland],
            0..=4,
        )
    }

    fn state() -> impl Strategy<Value = ToolState> {
        prop_oneof![
            "[a-z0-9 .]{1,12}".prop_map(ToolState::Have),
            Just(ToolState::Missing),
            Just(ToolState::NoAnswer),
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn headless_rule(
            os in prop_oneof![
                Just("linux".to_owned()), Just("freebsd".to_owned()), Just("macos".to_owned()),
                Just("windows".to_owned()), "[a-z]{1,8}",
            ],
            signals in signals(),
        ) {
            let remote = signals.contains(&Signal::Ci) || signals.contains(&Signal::Ssh);
            let screen = signals.contains(&Signal::Display) || signals.contains(&Signal::Wayland);
            let unix_with_servers = matches!(
                os.as_str(), "linux" | "freebsd" | "openbsd" | "netbsd" | "dragonfly"
            );
            prop_assert_eq!(headless(&os, &signals), remote || (unix_with_servers && !screen));
        }

        #[test]
        fn report_lists_every_tool_once(states in proptest::collection::vec(state(), 15)) {
            let doctor = Doctor {
                os: "linux".to_owned(),
                arch: "x86_64".to_owned(),
                headless: false,
                agent_config: Writability::Writable,
                tools: TOOLS.iter().map(|tool| (*tool).to_owned()).zip(states).collect(),
                pmd: None,
                setup: SetupHealth::Ok(SetupSource::Committed),
            };
            let lines = report(&doctor);
            for tool in TOOLS {
                let own = lines
                    .iter()
                    .filter(|line| line.strip_prefix("  ").is_some_and(|rest| {
                        rest.split(' ').next() == Some(tool)
                    }))
                    .count();
                prop_assert_eq!(own, 1, "{}", tool);
            }
            prop_assert_eq!(lines.len(), 3 + TOOLS.len() + 2);
        }

        #[test]
        fn pmd_is_told_only_when_a_check_needs_it_and_the_path_lacks_it(
            others in proptest::collection::vec("[a-z]{1,8}( [a-z]{1,8})?", 0..3),
            clones in any::<bool>(),
            prefix in proptest::collection::vec("[a-z-]{1,8}", 0..3),
            on_path in any::<bool>(),
        ) {
            let mut checks: Vec<&str> = others.iter().map(String::as_str).collect();
            if clones {
                checks.push("shipit measure clones");
            }
            let words: Vec<&str> = prefix.iter().map(String::as_str).collect();
            let line = pmd_line(&checks, &words, on_path);
            prop_assert_eq!(line.is_some(), clones && !on_path);
            if let Some(line) = line {
                let want = if words.is_empty() {
                    "  pmd missing (gate.check runs shipit measure clones, which needs it)".to_owned()
                } else {
                    format!(
                        "  pmd not on this PATH (gate.check runs shipit measure clones through gate.environment.prefix; see: {} pmd --version)",
                        words.join(" ")
                    )
                };
                prop_assert_eq!(line, want);
            }
        }

        #[test]
        fn old_git_is_flagged(major in 0_u64..4, minor in 0_u64..60, patch in 0_u64..20) {
            let line = format!("git version {major}.{minor}.{patch}");
            prop_assert_eq!(git_too_old(&line), (major, minor) < (2, 39));
            let apple = format!("git version {major}.{minor}.{patch} (Apple Git-154)");
            prop_assert_eq!(git_too_old(&apple), (major, minor) < (2, 39));
            let flagged = tool_line("git", &ToolState::Have(line));
            prop_assert_eq!(flagged.contains("too old"), (major, minor) < (2, 39));
        }

        #[test]
        fn a_version_that_is_not_git_version_x_y_is_flagged(text in "[a-z0-9 .]{0,16}") {
            prop_assume!(!text.starts_with("git version "));
            prop_assert!(git_too_old(&text));
            prop_assert!(git_too_old("git version 2"));
        }

        #[test]
        fn the_first_problem_is_one_line(
            label in "[a-z.]{1,8}",
            problems in proptest::collection::vec("[a-z.]{1,8}: [a-z ]{1,8}", 1..4),
        ) {
            let message = format!("{label} is invalid:\n{}", problems.join("\n"));
            prop_assert_eq!(first_problem(&message), problems.first().cloned().unwrap_or_default());
            prop_assert_eq!(first_problem(&format!("{label} is not valid TOML: x\ny")), format!("{label} is not valid TOML: x"));
        }
    }
}
