# Coding pack

The domain pack for software: what a slice, its size, the checks, the review, the test drive and ship mean when the work is code in a git repository.

## Code

The code is written so that the human reviewer reads it easily. In every project:

- Reuse before adding: search for an existing function, type or module first.
- No dead code and no duplicate code: a type, a variant or a function comes in the change that first uses it.
- The simplest change that meets the done-when: nothing that nobody asked for.
- The pull request leads with the changed types and interfaces.
- Code is the source of truth: a good name or type before a comment.
- A comment only for a decision the code cannot show, never for what the code does or a state that will change.
- A rule a lint can state belongs in the project's lint, not in prose.

## Slice

A slice is one pull request that leaves the base branch working, made on its own branch in its own worktree. It changes only the files the roadmap says it owns.

## Size

The size of a slice is the number of files it changed since its branch left the base; a rename counts once. The limit is `gate.max_files` in the setup.

## Bug fix

A bug fix starts with a test that reproduces the bug, committed failing before the fix; the build plan names that test.

## Red, then green

A test the build plan names is committed failing before its code, and `shipit check` runs it at that commit: it must compile, run and fail; a build error is not red. So in that commit the code under test is a stub that returns a neutral value. Where every warning is an error, a stub's unused parameters start with `_`, and an item nothing calls yet expects the dead-code lint in builds without tests, until the commit that calls it (in Rust, `#[cfg_attr(not(test), expect(dead_code, reason = "..."))]`). The recheck does not repeat this and writes no check receipt.

## Check commands

The check is the list `gate.check` of the setup, run by `shipit check`. For code it holds:

- the formatter, in check mode;
- the linter, with every warning an error;
- the tests, wrapped as `shipit coverage -- <command>`, which confirms that the tests the build plan names ran;
- `shipit measure clones`, which fails when a clone touches the slice (its limits: `shipit help measure`);
- `cargo deny check`, for a Rust project; it needs the network, so it runs outside the Nix build;
- `base="$(shipit measure merge-base)" && gitleaks git --redact --no-banner --log-opts="--text $base..HEAD" .`, which scans the commits of the slice for secrets; without `--text` a `binary` line in a `.gitattributes` file would hide a secret.

## Setup files

A slice must not weaken the checks it is judged by. List in `gate.setup_files` every file the check commands read: a change to one is then a setup change, which never comes with code and which the owner approves by merging. For example:

- `deny.toml`;
- `.gitleaks.toml`, `.gitleaksignore` and the root `.gitattributes` (the list does not cover a nested one, which `--text` makes harmless);
- the lint configuration: `clippy.toml`, `rustfmt.toml` and `.cargo/config.toml` for a Rust project;
- the tool environment: `flake.nix` and `flake.lock` for a Nix project, or the lock and tool-version files of another manager;
- any script that a check command runs.

`Cargo.toml` holds the lint levels (`[lints]`), but listing it makes every dependency change a setup change, so that is the owner's call.

List real files, not symlinks to them, and for a path inside a submodule the submodule's path. The base branch's list applies to a slice, so change the list in a slice of its own.

## Recheck

The recheck is the continuous integration run on the pull request: the same commands, where the maker has no control. It trusts no receipt.

## Review perspectives

Every review answers three questions, each with a reason. They are a start, not the limit: look for what this change in particular can break.

- Correctness: does the change do what it must, also with old data, on errors, and when it runs twice?
- Security: what can someone reach or break that they should not?
- Performance: does the work grow more than it must? Structural problems only, no micro-tuning unless the owner asks or the goal sets a budget.

## Test drive

The test drive runs in an empty folder with the built result, its documents and sample data, never the source. The tester knows only the goal and the done-when items it was given.

Set `test_drive = true` on a slice that completes something its audience can do from start to end, when tests cannot fully show it; when unsure, leave it false. If parallel slices only complete it together, set it on one, and say so in one line under the toml block: `<slice> merges last: <why>`, the why naming the other slices.

## Ship

Ship is the owner merging the pull request, or saying yes to a named tag. No agent merges, tags or pushes to the base branch.
