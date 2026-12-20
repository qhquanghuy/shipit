use std::ffi::OsString;
use std::io::Write;

use crate::pure::diff_anchor::diff_anchor;
use crate::pure::failure::Failure;
use crate::pure::repo_path::RepoPath;

pub(crate) const HIDDEN: bool = false;
pub(crate) const NEEDS_SETUP: bool = false;
pub(crate) const USAGE: &str = "usage: shipit diff-anchor <path>...";
pub(crate) const SUMMARY: &str = "Prints, for each path, the anchor GitHub gives the file in a pull request's diff, diff- and the SHA-256 of the path, then the path: a link to a line is https://github.com/<owner>/<repo>/pull/<n>/files#<anchor>R<line>. A path is relative to the top of the repository, with no . or .. part.";
pub(crate) const EXITS: [&str; 4] = [
    "printed",
    "",
    "usage error, or a path that is not a repository path",
    "",
];

pub(crate) fn run(
    args: &[OsString],
    out: &mut dyn Write,
    _err: &mut dyn Write,
) -> Result<(), Failure> {
    if args.is_empty() {
        return Err(Failure::usage(USAGE));
    }
    let paths = args
        .iter()
        .map(|arg| {
            arg.to_str().and_then(RepoPath::parse).ok_or_else(|| {
                Failure::usage(format!(
                    "{} is not a repository path; {USAGE}",
                    arg.to_string_lossy()
                ))
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    for path in &paths {
        writeln!(out, "{} {path}", diff_anchor(path)).ok();
    }
    Ok(())
}
