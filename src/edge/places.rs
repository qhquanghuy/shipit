// Std only: the probe of the test compiles this file alone. So `Goals::of` cannot return
// `Failure`: a place that can fail is settled by its caller.
use std::path::{Path, PathBuf};

// `<git common dir>/shipit`: what belongs to one repository.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Repo(PathBuf);

// A folder of goal data: the repository's holds `goals/`, `metrics/` and `used/`, the user folder
// the session and agent records.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Goals(PathBuf);

impl Repo {
    pub(crate) fn of(common: &Path) -> Self {
        Self(common.join("shipit"))
    }

    pub(in crate::edge) fn dir(&self) -> &Path {
        &self.0
    }
}

impl Goals {
    // The one place that decides where goal data lives; the user folder's place is
    // `user_folder_path`.
    pub(crate) fn of(repo: &Repo) -> Self {
        Self(repo.0.clone())
    }

    pub(in crate::edge) fn user(folder: PathBuf) -> Self {
        Self(folder)
    }

    pub(in crate::edge) fn dir(&self) -> &Path {
        &self.0
    }
}

#[cfg(test)]
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "the test runs rustc on a probe file"
)]
mod tests {
    use std::fs;
    use std::process::Command;

    use crate::edge::testing::scratch;

    // This file alone, as the module it is in the crate, and calls that take the two types.
    #[test]
    fn one_type_in_place_of_the_other_does_not_compile() {
        let dir = scratch("places-probe");
        let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
        let source = concat!(env!("CARGO_MANIFEST_DIR"), "/src/edge/places.rs");
        let probe = dir.join("probe.rs");
        let [control, wrong @ ..] = [
            "wants_goals(goals); wants_repo(repo);",
            "wants_goals(repo);",
            "wants_repo(goals);",
        ]
        .map(|body| {
            let text = format!(
                "mod edge {{\n    #[path = \"{source}\"]\n    pub(crate) mod places;\n}}\nuse edge::places::{{Goals, Repo}};\nfn wants_goals(_: &Goals) {{}}\nfn wants_repo(_: &Repo) {{}}\nfn probe(goals: &Goals, repo: &Repo) {{\n    {body}\n}}\n"
            );
            fs::write(&probe, text).expect("writes");
            let output = Command::new(&rustc)
                .args(["--edition", "2024", "--crate-type", "lib"])
                .args(["--emit", "metadata", "--out-dir"])
                .arg(&dir)
                .arg(&probe)
                .output()
                .expect("runs rustc");
            (
                output.status.success(),
                String::from_utf8_lossy(&output.stderr).into_owned(),
            )
        });
        fs::remove_dir_all(&dir).ok();
        assert!(control.0, "{}", control.1);
        for (compiled, stderr) in wrong {
            assert!(!compiled && stderr.contains("E0308"), "{stderr}");
        }
    }
}
