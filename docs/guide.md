# ShipIt guide for the owner

You are the owner. You set the goal. After that ShipIt asks you only at your moments: a decision point, verifying (the Inferred list of a pull request), an optional code review, and the merge or the release. An agent does the rest. At adoption, the first merge is one pull request: `shipit init` writes the setup and `.claude/settings.json`, the lead pushes it, you read it and merge it (README.md, Adopt ShipIt in a project).
See [vocab.md](vocab.md) for words, [README.md](../README.md) to install and adopt, [claude-code.md](claude-code.md) for Claude Code, [setup.md](setup.md) for the setup file.

## Write a goal

Before `/shipit:shipit-roadmap`, write the goal in your own words: a short name, what it is for, and numbered done-when items, each one something a person can check:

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

A goal that one slice meets gets no roadmap. In Claude Code you type `/shipit:shipit`. Start there; it reads `shipit status` and names the next skill.
Each slice gets the review of its level: light (one informed review) or full (a reader, an informed review and a blind second opinion), see `docs/design.md`, Review levels.

## Who does the work

Each agent has a role, and the screen shows it (`shipit:maker`, `shipit:work-reviewer`, `shipit:tester` and the others in [claude-code.md](claude-code.md)).
A reviewer is not below the one who made the work: rank is the model's place in the setup's order (`agents.order`), the same model is allowed, and effort does not count. The tool checks this when a receipt is recorded.

## Decision points

Every question to you is a decision point: a label, then What, Context, Recommendation and Next.

```
[shop · pay · review]

**What:** ship the pay slice now, or fix one finding first?
**Context:** the review found one small bug in the refund path. Tests pass.
**Recommendation:** fix it first: one more round, about an hour.
**Next:** if you say fix, I start a fix round; if you say ship, you merge the pull request.
```

## What you ship

Each slice ends as a pull request: changed types and interfaces first, then a reading path, then three lists:

- **Verified**: checked by running something. Each item names the command.
- **Inferred**: reasoned, not run. This is your list to check. If it is long, look hard.
- **Unverifiable**: could not be checked here, and why.

You read the pull request and merge it; the lead has `shipit wait <slice>` running, which finds the merge, logs the slice as shipped, brings the local base up to it, and removes the slice's worktree and branch. When every slice has shipped, the lead shows the dry run of `shipit complete <goal>` in a decision point; then you run `shipit complete <goal> --confirm`, the release of the goal. It also opens the pull request of the coverage fold.

A change that meets no done-when item of a goal goes as a plain pull request on a branch `plain/<name>`: no goal, roadmap or build plan. You merge it.

## Slices and sessions

Start the lead with `claude -n "$(shipit session-name <goal>)"`. The lead runs the slices of a wave together, each maker as a subagent in its slice's worktree; a single slice is a wave of one (docs/claude-code.md, Parallel makers). You answer decision points and nothing else.

At adoption, at the start of each goal, and whenever you ask, a `shipit:model-scout` reads current models and prices on the web and gives advice with sources. You pick; the lead writes your pick into the setup as a setup-only pull request.

## Words you may meet

- **Setup files** (`gate.setup_files`): the files the checks read. A change to one never comes with code; you approve it by merging.
- **Coverage**: proof that each test a slice names ran, not what it asserts.
