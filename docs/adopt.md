# Adopt ShipIt in a project

Install the plugin first: [claude-code.md](claude-code.md#install). Then `/shipit:shipit` walks you through these steps.

Needs git 2.39 or newer. Adoption is one command and one pull request (one more when init changed a hook file or asks for a `.gitignore` line): the setup, `.claude/settings.json` and the CI job. `shipit init --no-recheck` makes the same pull request without the CI job, and every pull request summary then says checked locally, not rechecked.

1. Run `shipit init` in the project, on the base branch. It writes the starting setup, `.claude/settings.json` with the permission list ([Permissions the skills need](claude-code.md#permissions-the-skills-need); never over an existing file) and adds the pre-push and pre-commit hooks; it never overwrites a file, and its Next lines are steps 2 to 4 below.
   `--test "<command>"` writes the check as `shipit coverage -- <command>` and the list's rule for that command; a command list runs only its first command under coverage, so wrap it as `--test "bash -c '...'"`. Without it, a test run is added to `check` by hand, wrapped in `shipit coverage`: `shipit check` prints `notice: no check runs under shipit coverage, so no test of a done-when map is confirmed to have run; wrap the test run as "shipit coverage -- <test command>"` until one is.
   A new repository needs a first commit on the base branch and a push of it.
   A branch with no commits beyond the base exits 2 in `shipit check`: commit first, or pass `--base <base>`.
2. Write the CI job with `shipit init --ci-job --base <base>` and set SHIPIT_COMMIT in the file it wrote to a ShipIt commit hash. With `--no-recheck` there is no job: this step and step 5 do not apply.
3. A changed hook file, or a `.gitignore` line that init asks for, goes first, in a pull request of its own on `adopt/hooks` (a changed file makes `shipit check` exit 3). After it merges, make `adopt/shipit` from the updated base.
4. Fill in `gate.check` in `.config/shipit.toml` with your check commands. The agent commits the three files, `.config/shipit.toml`, `.claude/settings.json` and `.github/workflows/shipit.yml`, alone on `adopt/shipit`, runs `shipit check`, pushes with `git push -u origin adopt/shipit` (the folder must be trusted once in an interactive session: Claude Code ignores the project's rules in an untrusted folder) and opens the pull request. The owner reads the three files and merges it. Then bring the base up (`git fetch origin`, `git switch <base>`, `git merge --ff-only origin/<base>`): once the fetch is done and until the merge, `shipit status` and `shipit check` on the base say so. `.claude/settings.json` can hold any rule, and the rule for the test command is as broad as the command: `--test bash` would allow any command. Adoption branches are not named `slice/...`: a `slice/...` branch counts toward the cap of started slices.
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
what the project provides, never install globally. When a command of `gate.check` runs `shipit measure clones` and `pmd` is not on the PATH of `shipit doctor`, one more line says so; with a `gate.environment.prefix` it does not call `pmd` missing, as the checks may find it there, and gives the command that tells. Hooks and CI are guardrails, not security.

**Claude Code.** ShipIt installs as a Claude Code plugin whose hooks gate reviews, the maker's start and parallel agents: see `docs/claude-code.md`. In a Claude Code session that the session record does not know, and of which the agent gate has admitted no agent, a `shipit` command prints one notice: the plugin's hooks are not loaded or did not see the session begin, what is off, and how to load the plugin; `shipit doctor` prints it too. In a session started in another folder with the plugin loaded it is a false alarm, and it ends when the gate admits the first ShipIt agent of the session, so that agent never sees it. Nothing is refused.

Known gaps:

- A slice that sets `gate.base` to its own name passes the hook; CI's `--base` is the gate.
- A hook that reads git's input before ShipIt's line (such as `git lfs pre-push`) leaves it no input, so `init` prints the line
  instead of adding it, and the line must go before that reader.
- A branch not named `slice/*` skips the size cap and the setup comparison in CI. That is intended, for teams where not everyone
  uses ShipIt; the summary says `mode: plain` and a warning shows it, and the owner's review is the guard.
- A pull request can edit `.github/workflows/*` or `action.yml` itself (drop the recheck, change the pin). Recheck prints
  `CI job: CHANGED` and a warning, but it cannot judge the change: the owner reads workflow changes in the diff.

## Try ShipIt privately

One person can try ShipIt before the team adopts it, with no pull request and no tracked file.

**Try it.** `shipit init --private [--base <branch>] [--test <command>]` writes the setup into the git folder, adds the permission rules to `.claude/settings.local.json`, the hooks, and lines of `.git/info/exclude`, so `git status` stays clean. Slices then run as usual; their coverage maps stay in the git folder, and every pull request summary says checked locally, not rechecked. What it writes, and how to change the private setup: [setup.md](setup.md#private-setup).

**Move to the team setup.** Run `git fetch origin`, then `shipit init` on the base branch: it copies the private setup to `.config/shipit.toml` with CI's recheck on, writes `.claude/settings.json`, takes the `.shipit/` line out of `.git/info/exclude`, and goes on with steps 2 to 5 above. It is refused while a private slice is started and not shipped. Once the adoption is merged, bring the base up (`git fetch origin`, `git switch <base>`, `git merge --ff-only origin/<base>`) and run `shipit init` again: it writes the coverage maps of the private slices and goals as committed files and stages them for one plain pull request, whose commands it prints. Before that commit, give each test that the private check warned about its new name in the staged map, or delete its line: once committed, a missing test fails every later check. When a teammate commits a setup first, theirs counts: `shipit status` says what to do (until the local base holds the setup, `shipit status` and `shipit check` say to run `git switch <base>` and `git merge --ff-only origin/<base>`, then `shipit status`), and `shipit init` on the base branch takes the private files over. See [setup.md](setup.md#moving-to-the-team-setup).

**Stop.** `shipit deinit` lists what stopping takes away and changes nothing; `shipit deinit --confirm` takes it away and keeps the notes in `.git/shipit-stopped`; `--delete` deletes the notes too. Code, branches and goals stay. See [setup.md](setup.md#stopping).
