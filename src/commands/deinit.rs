use std::ffi::OsString;
use std::io::Write;

use crate::pure::failure::Failure;
use crate::pure::private_stop::Stop;

pub(crate) const HIDDEN: bool = false;
pub(crate) const NEEDS_SETUP: bool = false;
pub(crate) const USAGE: &str = "usage: shipit deinit [--confirm | --delete]";
pub(crate) const SUMMARY: &str = "Stops a private setup: prints what it would take away and changes nothing; --confirm takes away the rules, hook lines and exclude lines that init --private added, the drafts, the work folders and the worktrees of ShipIt's own agents, and keeps the notes in .git/shipit-stopped; --delete deletes the notes too. Code, branches and goals stay; with a committed setup it removes nothing.";
pub(crate) const EXITS: [&str; 4] = [
    "printed what it would take away, or taken away",
    "stopping is refused",
    "usage error",
    "",
];

#[expect(
    clippy::unnecessary_wraps,
    reason = "a stub until deinit reads its flags"
)]
fn parse_args(_args: &[OsString]) -> Result<Stop, Failure> {
    Ok(Stop::Show)
}

pub(crate) fn run(
    args: &[OsString],
    _out: &mut dyn Write,
    _err: &mut dyn Write,
) -> Result<(), Failure> {
    parse_args(args).map(|_stop| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pure::testing::os;

    #[test]
    fn deinit_flags() {
        for (words, stop) in [
            (vec![], Stop::Show),
            (vec!["--confirm"], Stop::Confirm),
            (vec!["--delete"], Stop::Delete),
        ] {
            assert_eq!(parse_args(&os(&words)), Ok(stop), "{words:?}");
        }
        assert_eq!(
            parse_args(&os(&["--confirm", "--delete"])),
            Err(Failure::usage(format!(
                "--confirm and --delete cannot be given together; {USAGE}"
            )))
        );
        assert_eq!(
            parse_args(&os(&["--private"])),
            Err(Failure::usage(format!(
                "unknown argument '--private'; {USAGE}"
            )))
        );
    }
}
