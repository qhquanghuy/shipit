# ShipIt guide for the owner

You are the owner. You set the goal. After that ShipIt asks you only at your moments: a decision point, verifying (the Inferred list of a pull request), an optional code review, and the merge or the release. An agent does the rest. At adoption, the first merge is one pull request: `shipit init` writes the setup and `.claude/settings.json`, the lead pushes it, you read it and merge it (README.md, Adopt ShipIt in a project).
Words are in [vocab.md](vocab.md). How to install and adopt is in [README.md](../README.md). How it runs in Claude Code is in [claude-code.md](claude-code.md). The setup file is in [setup.md](setup.md).

## Write a goal

Before `/shipit:shipit-roadmap`, write the goal in your own words: a short name, what it is for, and numbered done-when items. Each item is something a person can check. Five lines are enough:

```
Goal (short name: login): users can sign in with email and password.
Done when:
1. A user with the right password gets in.
2. A user with a wrong password sees an error and stays out.
3. Every sign-in is written to the log.
```

## The flow and the skills

goal → roadmap → build plan → make → check → reviews (and a test drive for some slices) → fix rounds → ship.

| Phase | Skill | Who runs it |
|---|---|---|
| where are we, what next, model advice | `shipit` | you or the lead |
| goal into a roadmap you approve | `shipit-roadmap` | the lead |
| one slice, from build plan to pull request | `shipit-slice` | the lead, once for each slice |
| using the result as its audience would | `shipit-test-drive` | the tester |
| review of any pull request or branch | `shipit-review` | you, the lead, or `shipit-slice` |

A goal that one slice meets gets no roadmap, and you get no question on how slices run.
In Claude Code you type `/shipit:shipit`. Start there; it reads `shipit status` and names the next skill.
Each slice gets the review of its level: light (one informed review) or full (a reader, an informed review and a blind second opinion); see `docs/design.md`, Review levels.
A full slice's build plan is reviewed before it starts; a light slice's is not.

## Who does the work

Each agent has a role. On the screen you see the role: `shipit:maker`, `shipit:scout`, `shipit:reader`, `shipit:work-reviewer`, `shipit:plan-reviewer`, `shipit:tester`, `shipit:model-scout` and `shipit:slice` (it writes and reviews a build plan).
The goal text calls the model advice role the "researcher"; it is `shipit:model-scout`.
A reviewer ranks above the one who made the work: rank is the model's place in the setup's order (`agents.order`), and effort is not part of it. The tool checks this when a receipt is recorded.

## Decision points

Every question to you is a decision point. It starts with a label, then What, Context, Recommendation and Next. It stays short. An `example` block shows a real command or output and does not count toward the short limit.

```
[shop · pay · review]

**What:** ship the pay slice now, or fix one finding first?
**Context:** the review found one small bug in the refund path. Tests pass.
**Recommendation:** fix it first: one more round, about an hour.
**Next:** if you say fix, I start a fix round; if you say ship, you merge the pull request.
```

## What you ship

Each slice ends as a pull request. Its body leads with the changed types and interfaces, and a reading path to follow. It ends with three lists:

- **Verified**: checked by running something. Each item names the command.
- **Inferred**: reasoned, not run. This is your list to check. If it is long, look hard.
- **Unverifiable**: could not be checked here, and why.

You read the pull request and merge it; the lead has `shipit wait <slice>` running, which finds the merge (a merge commit, a fast-forward or a squash) and logs `shipit log <slice> shipped --merge <commit>` for you, brings the local base up to it, and removes the slice's worktree and branch. When every slice has shipped, the lead runs the dry run of `shipit complete <goal>` and shows it to you in a decision point; then you run `shipit complete <goal> --confirm`, the release of the goal. It also removes what the goal left behind (the clean worktrees and local branches of its slices, its drafts folders, its lines in the maker and session records) and, with `gh` logged in, opens the pull request of the coverage fold itself; without `gh` it prints the commands.

## Small changes

A change that meets no done-when item of a goal (a few lines, a setup value) goes as a plain pull request, as the `shipit` skill says: no goal, roadmap or build plan. A plain agent makes it on a branch `plain/<name>`, and a reviewer reads it only when it touches a risky path or a setup file. The lead pushes the branch and opens the pull request; you merge it.

## Where things live

The goal, the roadmap, the build plans, the logbook and the receipts live in the store, in the git common directory. Git never tracks them. In git only these are kept: the setup, the CI job and the coverage maps (`.shipit/coverage/`).

## Model advice

At adoption, at the start of each goal, and whenever you ask, a `shipit:model-scout` reads current models and prices on the web and gives advice with sources. You pick. The lead writes your pick into the setup as a setup-only pull request.

## Sessions and how slices run

The lead session is named by `shipit session-name <goal>`; a slice session by `shipit session-name <goal> <slice>`. Slices run in one of three ways. At the start of a goal the lead recommends one and says why; you pick.

- **Same session:** the lead makes one slice at a time, and its makers work one after another in the slice's worktree.
- **Subagents:** the lead makes the slices of a wave together, the makers of each slice in that slice's worktree.
- **One session per slice:** the lead (or you) writes the build plan and starts the slice in the main working copy; that prints the slice's worktree, and the owner opens a new session in the worktree: `cd <path> && claude -n "$(shipit session-name <goal> <slice>)"`.

`shipit start` makes the slice's worktree, and every maker of the slice works there: it switches to its slice branch first, as a check that it landed there, and a git hook refuses a commit made there on any other branch (docs/claude-code.md, Parallel makers).

## Words you may meet

- **Setup files** (`gate.setup_files`): the files that the checks read, such as the lint settings. A change to one of them is a setup change. It never comes together with code, and you approve it by merging it.
- **Coverage**: proof that every test a slice names in its map ran. It shows that the test exists and ran, not what the test asserts.

## Mixed teams

ShipIt's rules apply only to `slice/*` branches; every other branch runs only the base's checks, so a teammate without ShipIt is not blocked.
Coverage shows that a mapped test exists and ran, not what it asserts. See [README.md](../README.md).
