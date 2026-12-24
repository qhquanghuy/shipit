# Coding pack

The domain pack for software projects: what a slice, its size, the checks, the review perspectives, the test drive and ship mean when the work is code in a git repository.

## Code

The human reviewer reads the change, so the code is written to be simple to read; these rules hold in every project.

- Reuse before adding: look for an existing function, type or module before writing a new one.
- No dead code and no duplicate code: add a type, a variant or a function only in the change that first uses it.
- The simplest change that meets the done-when: no feature, option or abstraction that nobody asked for.
- The pull request leads with the changed types and interfaces, so the reader sees the shape of the change before its lines.
- Code is the source of truth: a name or a type says what a comment would say.
- A comment only for a decision the code cannot show, never for what the code does or a state that will change.
- A rule a lint can state belongs in the project's lint, not in prose.

## Slice

A slice is one pull request that leaves the base branch working. It is made on its own branch in its own worktree, and it changes only the files the roadmap says it owns.

## Size

The size of a slice is the number of files it changes against the base branch, counted from the point where the branch left the base; a rename counts once. The limit is `gate.max_files` in the setup.

## Bug fix

A bug fix starts with a test that reproduces the bug, committed failing before the fix; the build plan names that test.

## Red, then green

A test the build plan names is committed failing before its code, and `shipit check` runs it at that commit: red means the test compiles, runs and fails, and a build error is not red. In that commit the code under test is a stub, a body that returns a neutral value or a not-implemented body, so that the test compiles. Where every warning is an error, a stub's unused parameters start with `_`, and an item nothing calls yet carries an expectation of the dead-code lint for builds without tests until the commit that calls it (in Rust, `#[cfg_attr(not(test), expect(dead_code, reason = "..."))]`). The recheck does not run it and writes no check receipt: it is a guardrail of the local `shipit check`, which CI does not repeat.

## Check commands

The check is the list `gate.check` of the setup, run by `shipit check`. For code it holds:

- the formatter, in check mode, so that it reports and never rewrites;
- the linter, with every warning an error;
- the tests, wrapped as `shipit coverage -- <command>` so that the tests the build plan names are known to have run.

The measures and scans of this pack are these check commands, added after the tests:

- `shipit measure clones`, which fails when a clone touches the slice;
- `cargo deny check`, for a Rust project: advisories, licences, bans and sources of the dependencies, per `deny.toml`; the advisories need the network, so this command runs outside the Nix build;
- `base="$(shipit measure merge-base)" && gitleaks git --redact --no-banner --log-opts="--text $base..HEAD" .`, which scans the commits of the slice for secrets and prints no secret; `--text` is there because a `binary` line in a `.gitattributes` file would otherwise hide a secret from the scan.

The limits of the clone measure are in `shipit help measure`.

## Setup files

A slice must not weaken the checks it is judged by. List in `gate.setup_files` every file the check commands read, so that a change to one is a setup change that the owner approves by merging and never comes with code:

- `deny.toml`, for `cargo deny`;
- `.gitleaks.toml` and `.gitleaksignore`, for the secret scan, and `.gitattributes`, which changes what the scan sees (list the root file; a nested one is not covered by the list, which `--text` above makes harmless);
- the lint configuration: `clippy.toml`, `rustfmt.toml` and `.cargo/config.toml` for a Rust project;
- the tool environment: `flake.nix` and `flake.lock` for a Nix project, or the lock and tool-version files of another environment manager;
- any script that a check command runs.

`Cargo.toml` holds the lint levels (`[lints]`), and they can be protected only by listing `Cargo.toml`. That makes every dependency change a setup change, so it is the owner's call for each project.

List real files, not symlinks to them, and for a path inside a submodule list the submodule's path. The base branch's list is the one that applies to a slice, so add or change the list in a slice of its own.

## Recheck

The recheck is the continuous integration run on the pull request. It runs the same commands where the maker has no control and trusts no receipt.

## Review perspectives

Every review answers three perspectives, each with a reason. Each is a question, and its examples are a start, not the limit: the reviewer also looks for what this change in particular can break.

- Correctness: does the change do what it must? For example edge cases, error paths, running twice or at the same time, and old data.
- Security: what can someone reach, read, change or break through this change that they should not? For example input that crosses a boundary, secrets, permissions, what a hostile input can reach, input that ends up in a command, a query or a path, private data in logs or error messages, a new dependency or download, and a default that is open.
- Performance: does the work or the waiting grow with the input, the data or the number of users more than it need? Structural problems only; for example the antipatterns Microsoft lists: chatty input and output, extraneous fetching, N+1 queries, no batching, repeated work that is not cached, hidden quadratic work, unbounded growth, synchronous input and output inside loops, and missing timeouts.

Do not suggest micro-tuning unless the owner asks for it or the goal sets a budget.

## Test drive

The test drive runs in an empty folder, with the built result, its documents and its sample data, and never the source. The tester knows only the goal and the done-when items it was given.

## Ship

Ship is the owner merging the pull request, or the owner saying yes to a named tag. No agent merges, tags or pushes to the base branch.
