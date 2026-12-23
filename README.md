# ShipIt

Checks and receipts for agent work on code in git: roadmap, slices, receipts, review,
test drive, ship. It runs on Claude Code.

ShipIt is not a how-to: it fixes the flow, the roles and the rules, and its own skills carry each phase. Superpowers is optional; where its skills and ShipIt's differ, ShipIt's flow wins.

```
goal → roadmap → build plan → make → check → review (light: informed review; full: + second opinion) + test drive → fix rounds → recheck → ship
```

Status: early. Plain `shipit` lists the commands, one short line each, and `shipit help <command>` gives a command's whole text: its usage, what it needs and its exit codes.

## Start here

1. Install the ShipIt plugin: the commands are in `docs/claude-code.md`. The plugin brings its own `shipit` for Linux: the machine needs only git and bash. It has none for macOS for now. Where Claude Code cannot write its settings file (on Nix, for one), `docs/claude-code.md` has the lines to put in it.
2. Adopt ShipIt in your project with `shipit init` (see "Adopt ShipIt in a project" below).
3. Run the `shipit` skill. It shows where the project stands and names the skill to run next.

Coming from an earlier ShipIt: follow `docs/upgrade.md`.

The owner's guide is `docs/guide.md`: the owner's moments, the skills, the roles and the decision points.

### Permissions the skills need

The skills run commands and write files. In a headless run (`claude -p`) every question becomes a refusal, so give the permissions first. `shipit init` writes this list to `.claude/settings.json` at the root of the project, never over an existing one, with your base branch for `main`, a rule for the `--test` command for `./test.sh`, and no program rule; the file goes in the adoption pull request (Adopt ShipIt in a project). Or give the same rules with `--allowedTools`. Claude Code's file tools cannot write `.claude/settings.json` (it protects it, also with `--permission-mode acceptEdits`); a command run in Bash can, which is how `shipit init` writes it. Replace `./test.sh` with your project's own test command, `./greet.sh` with its program, and `main` with your base branch. The skills read and search with the Read, Grep and Glob tools. Where a session has no Grep or Glob tool they use `git grep`, `grep` or `find`; the last two need no rule (measured headless on Claude Code 2.1.347), so the list has none for them. An installed plugin is read from its cache folder, as the last rule shows; a plugin loaded from a folder of your own needs `Read(//<plugin folder>/**)` instead (`//` starts an absolute path).

```json
{
  "permissions": {
    "allow": [
      "Bash(shipit *)",
      "Bash(git status *)",
      "Bash(git log *)",
      "Bash(git diff *)",
      "Bash(git show *)",
      "Bash(git rev-parse *)",
      "Bash(git fetch *)",
      "Bash(git grep *)",
      "Bash(git worktree add *)",
      "Bash(git worktree list *)",
      "Bash(git worktree remove .claude/worktrees/*)",
      "Bash(git branch -d worktree-agent-*)",
      "Bash(git switch -c adopt/*)",
      "Bash(git switch -c plain/*)",
      "Bash(git switch slice/*)",
      "Bash(git checkout slice/*)",
      "Bash(cd .shipit/wt/*)",
      "Bash(git -C .shipit/wt/* status)",
      "Bash(git -C .shipit/wt/* status *)",
      "Bash(git -C .shipit/wt/* diff)",
      "Bash(git -C .shipit/wt/* diff *)",
      "Bash(git -C .shipit/wt/* log)",
      "Bash(git -C .shipit/wt/* log *)",
      "Bash(git -C .shipit/wt/* show)",
      "Bash(git -C .shipit/wt/* show *)",
      "Bash(git -C .shipit/wt/* grep *)",
      "Bash(git -C .shipit/wt/* add *)",
      "Bash(git -C .shipit/wt/* commit *)",
      "Bash(git -C .shipit/wt/* rm *)",
      "Bash(git -C .shipit/wt/* mv *)",
      "Bash(git -C .shipit/wt/* checkout slice/*)",
      "Bash(git switch --detach *)",
      "Bash(git switch main)",
      "Bash(git merge --ff-only origin/main)",
      "Bash(git add *)",
      "Bash(git commit *)",
      "Bash(git push -u origin slice/*)",
      "Bash(git push -u origin plain/*)",
      "Bash(git push -u origin adopt/*)",
      "Bash(gh pr create *)",
      "Bash(gh pr view *)",
      "Bash(gh pr diff *)",
      "Bash(mkdir -p .shipit/td/*)",
      "Bash(mkdir -p .shipit/drive/*)",
      "Bash(.shipit/drive/*)",
      "Bash(./test.sh *)",
      "Bash(./greet.sh *)",
      "Read(~/.claude/plugins/cache/shipit/**)"
    ]
  }
}
```

A skill makes its drafts folder inside the project, `.shipit/td/<name>` (`<name>` is the slice, or the goal for the roadmap), with `mkdir -p .shipit/td/<name>`, and writes the one line `*` to the `.gitignore` in it, so that git ignores the folder. The test drive has its own folder, `.shipit/drive/<slice>`, made the same way with `mkdir -p .shipit/drive/<slice>`, so that the tester sees only the built result, its docs and sample data, not the drafts. A folder inside the project is one the session may read, write and run commands in, so it needs no `--add-dir`.

**Editing files and branches.** The list has no `Edit` rule. Add `--permission-mode acceptEdits` to each headless run (`claude -p --permission-mode acceptEdits ...`), which lets the session edit the files of the project, its worktree, `.shipit/td/` and `.shipit/drive/`, and nothing outside them; in an interactive session the owner accepts the edits. The list holds `git switch -c adopt/*` and `git switch -c plain/*`, so that an agent can make an adoption branch (`adopt/shipit`, `adopt/hooks`) or the branch of a plain pull request (`plain/<name>`), and no other; `git push -u origin adopt/*` pushes an adoption branch, like every rule of this list only in a trusted folder (Trust and headless runs below); `shipit start` makes the slice branches itself. The Bash tool starts each call of a maker in the main folder, so a maker runs git as `git -C .shipit/wt/<goal>/<slice> <command>` and any other command as `cd .shipit/wt/<goal>/<slice> && <command>`; Claude Code refuses `cd <path> && git ...` (issues 96 and 110). The `git -C .shipit/wt/*` rules and `cd .shipit/wt/*` are for these two forms; the rules with no `*` at the end are there because `status *` does not match a plain `status`. With `checkout slice/*` a maker carries the files of a slice that was over the cap onto a new part, and puts back a file it changed. Plain `push`, `reset` and `config` in a worktree have no rule. But `*` also matches spaces and `..`, so an odd command can still pass, for example a push that hides behind an allowed word (`git -C .shipit/wt/v1/demo push origin HEAD:main --repo status`): the list is a guardrail, and branch protection of the base is the real guard. No skill or role file names the plain `git switch slice/*` and `git checkout slice/*` any more. `git switch --detach` is for a work reviewer: it takes the change into its own worktree. `git worktree list`, `git worktree remove .claude/worktrees/*` and `git branch -d worktree-agent-*` let the lead find and free the worktree of an ended agent (`shipit status` names those it knows), with `--force` after the path (`git worktree remove .claude/worktrees/agent-<id> --force`): a reviewer may leave files, and the work of an ended agent is in its commits. `git switch main` and `git merge --ff-only origin/main` let the lead bring the local base up to the owner's merge, which `shipit complete` reads; the merge only moves the local base forward to what the owner merged. `./greet.sh *` lets the planner, the reviewer and the maker run the project's program from their folder.

**Running the result.** The tester runs the built program from its own folder as `.shipit/drive/<slice>/<program>`, which the rule `Bash(.shipit/drive/*)` allows for any agent of the session, so the folder holds only the built result that the lead put there; a maker runs the project's own check with a rule like the one for `./test.sh`, for example `Bash(./greet.sh *)` for a program `greet.sh`. A maker runs from the worktree, inside the project.

**The worktree.** `shipit start` makes the slice's worktree and names it, at the absolute path `.shipit/wt/<goal>/<slice>` under the top of the main working copy, whatever folder or worktree it ran in: the worktree sits inside the project, where the session may read, write and run commands, so no `--add-dir` is needed (it needs a folder that exists when the session starts, and the worktree is made after). `shipit start` adds `/.shipit/wt/` to `<git common dir>/info/exclude`, so git, and the search tools that read git's ignore rules, skip it in every working copy; nothing is committed. A tool of the project that walks the folder without git's rules (a test runner, a linter) may still see it: add `.shipit/wt` to its own ignore list. Each maker of the slice works there, named by its prompt, and no other working copy may hold its slice branch (Parallel makers in docs/claude-code.md).

**The store.** The harness asks for a write under the git folder and a headless run refuses it, whatever the allow rules say; `shipit store put` writes build plans, plan reviews and reviews instead, and `Bash(shipit *)` allows it. A goal or roadmap version is the owner's decision: once the owner approves it, the owner or the lead stores it with `shipit store put goal` or `shipit store put roadmap`, and every put is recorded (docs/store.md).

**Trust and headless runs.** Claude Code reads the project's `.claude/settings.json` only in a folder that was trusted, and a headless run never shows the trust question, so there the list above is not read. Trust the folder once in an interactive session (`claude` in the project folder) before the first headless run. The `adopt/*` push rule is read only in a trusted folder too: in an untrusted one the push asks.

**Starting in a parent folder.** You can start Claude Code in a folder that is in no git repository, with your projects below it, and the lead goes to a project with `cd <project folder>`. Claude Code does not read the project's `.claude/settings.json` there. So copy the `permissions.allow` rules and the `permissions.deny` rules of each project into the parent folder's `.claude/settings.json` (a deny rule that is not copied is lost, and nothing says so), trust the parent folder once, and trust each project once by starting `claude` in it (the isolated reviewers need it). The steps, what was measured and the known gaps are in docs/claude-code.md, A parent folder.

**Link anchors.** The review's link to a line of a file needs the SHA-256 of the file's path. `shipit diff-anchor <path>` prints it, so the review pipes nothing and needs no hash program: no command in the skills or role files asks.

## Run it

With Nix, without cloning:

```
nix run github:qhquanghuy/shipit -- check
```

From a clone, `cargo build --release` and run `target/release/shipit` (for example `shipit check` from
inside your project). On x86_64 Linux, `nix build .#static` builds a static binary that runs anywhere.

Needs git 2.39 or newer, and bash (only to run the check commands) on the `PATH`.

## Check and verify

`shipit check` runs the commands in `.config/shipit.toml` on a clean commit, counts the changed files against the size cap, and writes a receipt.
The receipt is a JSON file in the git common directory, keyed by the commit's tree, so every working copy sees it.
After each command the work must be as it was (commit, tree, `git status`, no hidden-edit flags); a command that changes it fails the check, naming the command, and no receipt is written.
A change over the cap also fails and writes no receipt.
On a slice branch whose done-when map names tests, and with a `shipit coverage --` line among the checks, `shipit check` then runs each of them at the commit of the slice that added it, in a copy of that commit, and refuses one that passes there or does not fail (a build error is not red); no receipt is written. A test older than the slice is not run again. A run that passed is remembered in the git folder (`shipit/red-green/`), keyed by the test, the commit that added it and the test command; the next `shipit check` says it reused it and does not run it again. A run that failed is never remembered.

`shipit verify` exits 0 if the current commit (or the one given) has a valid receipt, 1 if not. It needs no setup file:
a receipt is valid for a tree and nothing else. With no argument it also needs a clean working tree and no hidden-edit flags.

The setup is read from the commit at `HEAD`, never from the working tree. `check` refuses a tracked file marked
skip-worktree or assume-unchanged (git then hides edits to it), and a sparse checkout (checks would not see every
file: `core.sparseCheckout` must be off).

### The base

The base is the branch the size cap is counted against (the files the current commit changes since it left the base)
and the one whose setup the slice is compared with. It comes from `gate.base` in the setup, or from `shipit check --base <name>`,
which wins; CI passes the pull request's base branch there, because the setup is the branch's own word. A base is a branch
name, as `git check-ref-format --branch` accepts it: never a revision such as `HEAD~1`, and never a tag. ShipIt asks git for
the full refs `refs/heads/<base>` and `refs/remotes/origin/<base>` only, so a tag with the same name cannot stand in for the
branch. The ref used for `<base>`: `origin/<base>` when it exists, else the local branch; if neither exists, exit 2. A
setup change is approved by merging it, so it is on `origin` before it judges anything. When `origin/<base>` is used while the local `<base>` is at another commit, `check` says so on stderr: `shipit: comparing with origin/<base>; the local <base> is at another commit (fetch or push if that is not wanted)`. The receipt records the full ref
(`base_ref`) and the commit it was at (`base_commit`).

The slice's own `gate.base` never judges the slice: if the branch it names has a setup whose `gate.base` is another branch,
ShipIt follows that (at most 5 steps) until a branch names itself. A slice stacked on a feature branch is therefore
counted, and its setup judged, against the root base that branch's setup names, so its size includes the files of the
branch under it. `--base` is taken as given.

A slice can still name a branch whose own setup names itself (a branch that holds its own code): that branch ends the
steps, and the slice is judged by it. `base_ref` in the receipt shows which branch it was. A local check cannot stop
this; CI's `--base` is the real gate.

A base named by the setup may not be the branch being checked, nor point at the commit being checked: it could not vouch
for the checks. Exit 2, and pass `--base <name>`. With `--base`, the base may be HEAD itself (CI on the base branch):
size is 0 and the checks run.

**What a local check cannot do.** `--base <your own branch>` is trusted, because CI must be able to name the real base: a
local check cannot stop you from passing it, and then the slice is compared with itself (size 0, no setup difference). The
recheck in CI, which passes the pull request's real base and trusts no receipt, is the gate. A receipt written on a
developer's machine can be gamed by design: it says that this machine ran the checks, nothing more. The same holds
for a slice that names a base branch whose setup names itself: it is compared with that branch, and `base_ref` in the
receipt shows it. CI's `--base` is the real gate.

### Changing the checks

The whole setup, field by field (`gate.max_files`, `agents.order`, `packs.domain`, …), is compared with the base branch's setup as it was where the slice
forked from it. If the base branch's setup has changed since the fork, the check is refused with "merge or rebase" (a
stale base is never mistaken for the slice's own change; a slice whose fields already equal the base tip's, as after a squash merge of its parent, is not refused). The slice's own change is refused, with one exception. If the
slice's diff against the base touches only `.config/shipit.toml` and the files the base's `gate.setup_files` lists (the configs the check tools read, such as `deny.toml`), `check` runs the slice's new checks with its new `gate.max_files` and
environment, prints `shipit: this slice changes the checks (<fields>); setup change: the owner approves it by merging` on
stderr, and writes the receipt with `"setup_change": true` and `"setup_fields"` (the changed fields, then the changed listed files by path). `shipit verify` then
prints `valid receipt for <tree> (setup change)`, with `; --base <ref>` before the closing parenthesis when `--base` named the base. The owner's merge is the approval, and CI rechecks unless the base's setup says `gate.recheck = false`.

A change to a listed file (or to a folder above it, as a symlink or a submodule does) counts as a setup change, with the changed path among the `<fields>`; a listed file that equals the base tip's is not a change, as for the fields. Any other file in the diff together with a setup change is refused (a check added, removed or reordered, a new cap, any
change to `gate.environment`, another `gate.base`): the owner merges setup changes on the base first, or sends them as a slice of
their own (or merge or rebase the base if it moved on). If the base has no setup file yet (adopting ShipIt), a notice is
printed and nothing is compared, but the slice's diff must be only the setup file, `.github/workflows/shipit.yml` and `.claude/settings.json`: with any other file in it the check
is refused as for any setup change, because a base with no setup vouches for nothing.

A receipt covers the content git tracks, as `git status` reports it with submodules never ignored (`--ignore-submodules=none`)
and no file system monitor (`core.fsmonitor=false`); the counts and lists of changed files use `--ignore-submodules=none` too
(a `.gitmodules` entry with `ignore = all` hides nothing). What git itself does not see is outside the check: ignored files,
`.git/info/exclude`, clean filters and `core.autocrlf` (git compares the converted content, not the bytes on disk).

`shipit help <command>` lists the exit codes of a command.

## Adopt ShipIt in a project

Needs git 2.39 or newer. Adoption is one command and one pull request (one more when init changed a hook file or asks for a `.gitignore` line): the setup, `.claude/settings.json` and the CI job. `shipit init --no-recheck` makes the same pull request without the CI job, and every pull request summary then says checked locally, not rechecked.

1. Run `shipit init` in the project, on the base branch. It writes the starting setup, `.claude/settings.json` with the permission list (Permissions the skills need; never over an existing file) and adds the pre-push and pre-commit hooks; it never overwrites a file, and its Next lines are steps 2 to 4 below.
   `--test "<command>"` writes the check as `shipit coverage -- <command>` and the list's rule for that command; a command list runs only its first command under coverage, so wrap it as `--test "bash -c '...'"`. Without it, a test run is added to `check` by hand, wrapped in `shipit coverage`: `shipit check` prints `notice: no check runs under shipit coverage, so no test of a done-when map is confirmed to have run; wrap the test run as "shipit coverage -- <test command>"` until one is.
   A new repository needs a first commit on the base branch and a push of it.
   A branch with no commits beyond the base exits 2 in `shipit check`: commit first, or pass `--base <base>`.
2. Write the CI job with `shipit init --ci-job --base <base>` and set SHIPIT_COMMIT in the file it wrote to a ShipIt commit hash. With `--no-recheck` there is no job: this step and step 5 do not apply.
3. A changed hook file, or a `.gitignore` line that init asks for, goes first, in a pull request of its own on `adopt/hooks` (a changed file makes `shipit check` exit 3). After it merges, make `adopt/shipit` from the updated base.
4. Fill in `gate.check` in `.config/shipit.toml` with your check commands. The agent commits the three files, `.config/shipit.toml`, `.claude/settings.json` and `.github/workflows/shipit.yml`, alone on `adopt/shipit`, runs `shipit check`, pushes with `git push -u origin adopt/shipit` (the folder must be trusted once in an interactive session: Claude Code ignores the project's rules in an untrusted folder) and opens the pull request. The owner reads the three files and merges it. `.claude/settings.json` can hold any rule, and the rule for the test command is as broad as the command: `--test bash` would allow any command. Adoption branches are not named `slice/...`: a `slice/...` branch counts toward the cap of started slices.
5. Make the job a required check in the host's branch rules; otherwise a pull request that deletes the job is rechecked by nothing. With `shipit init --no-recheck` there is no job, and the summary says checked locally, not rechecked.
   In a new clone, `shipit init --hook-only` adds the hook again.

**The hook.** `shipit pre-push` asks for a check receipt only on a `slice/*` branch that is `slice/<goal>/<slice>` (any name
starting `slice/` counts). Every other branch passes with a notice such as
`shipit: <branch> is not a slice/* branch; not checked`, and a commit with no setup file passes with a notice too.
A tag or a delete passes silently: it prints nothing.
On a `slice/*` branch that was pushed before, a push that rewrites it (not a fast-forward) or adds a merge commit is blocked too: the owner brings a pushed branch up to date, and a receipt is keyed by the change.

**Mixed teams.** ShipIt's rules apply only to `slice/*` branches: the pre-push hook asks for a receipt there, and CI holds the size cap, the setup comparison and the coverage map there. Every other branch runs only the base's checks. The hook line `if command -v shipit >/dev/null 2>&1; then exec shipit pre-push "$@"; fi` does nothing
where ShipIt is not installed, so a teammate without it pushes as before. `shipit init` adds it to a plain `.git/hooks/pre-push`,
to a husky or `core.hooksPath` hook inside the project, or to lefthook (`lefthook-local.yml` or `.lefthook-local.yml`, then
`lefthook install`), and only when that is safe. Otherwise it prints the line with the reason, and for pre-commit it always prints.
The limit, plainly: coverage proves that a mapped test exists and ran, not what it asserts. A teammate's pull request on a branch that is not `slice/*` is not checked against the coverage maps, so renaming, removing or weakening a mapped test there is caught only later, by the next slice whose map names it.

`.shipit/coverage/` holds, for each done-when item, the tests that prove it: one file per slice while a goal runs and one `<goal>.toml` once the plain pull request that `shipit complete` opens with the fold is merged. When CI fails on a test named there, write its new name there if it was renamed, or name the test that now proves the item if it was removed.

**CI.** `shipit recheck --base <base> --branch <branch>` is what the action runs, and it trusts no receipt. On a `slice/*` branch it
runs `shipit check` from the start: the size cap, the comparison of the setup with the base's, and the checks, but not the runs of each named test at the commit that added it, and it writes no check receipt; those runs are a guardrail of the local `shipit check` that CI does not repeat. On any other branch it runs only
the base branch's check commands, never the pull request's own. The job summary reports changes to the setup and to the CI job.

**Machine facts.** `shipit doctor` shows the system, the common tools, the setup's health and one line about installs: use
what the project provides, never install globally. Hooks and CI are guardrails, not security.

**Claude Code.** ShipIt installs as a Claude Code plugin whose hooks gate reviews, the maker's start and parallel agents: see `docs/claude-code.md`. In a Claude Code session that the session record does not know, a `shipit` command prints one notice: the plugin's hooks are not loaded or did not see the session begin, what is off, and how to load the plugin; `shipit doctor` prints it too. In a session started in another folder with the plugin loaded it is a false alarm, and it ends after the first ShipIt agent started in the project: when a background one was launched, or a foreground one has returned. Nothing is refused.

Known gaps:

- A slice that sets `gate.base` to its own name passes the hook; CI's `--base` is the gate.
- A hook that reads git's input before ShipIt's line (such as `git lfs pre-push`) leaves it no input, so `init` prints the line
  instead of adding it, and the line must go before that reader.
- A branch not named `slice/*` skips the size cap and the setup comparison in CI. That is intended, for teams where not everyone
  uses ShipIt; the summary says `mode: plain` and a warning shows it, and the owner's review is the guard.
- A pull request can edit `.github/workflows/*` or `action.yml` itself (drop the recheck, change the pin). Recheck prints
  `CI job: CHANGED` and a warning, but it cannot judge the change: the owner reads workflow changes in the diff.

## Develop

```
nix develop                          # rust, bats, jq, git, shellcheck, actionlint
cargo build && bats tests            # build, then run the tests against target/debug/shipit
cargo clippy --all-targets           # lint
cargo test                           # unit tests
rustfmt $(git ls-files '*.rs')       # format
nix flake check                      # what CI runs
```

`SHIPIT_BIN=<path> bats tests` runs the tests against another binary.
`nix flake check` sees only files git tracks: `git add` new files first.
