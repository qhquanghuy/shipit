# ShipIt guide for the owner

You are the owner. You set the goal. After that ShipIt asks you only at your moments: a decision point, verifying (the Inferred list of a pull request), an optional code review, and the merge or the release. An agent does the rest. At adoption, the first merge is one pull request: `shipit init` writes the setup and `.claude/settings.json`, the lead pushes it, you read it and merge it (docs/adopt.md, Adopt ShipIt in a project).
See [vocab.md](vocab.md) for words, [README.md](../README.md) to install, [adopt.md](adopt.md) to adopt, [check.md](check.md) for the check and its base, [claude-code.md](claude-code.md) for Claude Code, [setup.md](setup.md) for the setup file.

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
| one slice, from build plan to pull request | `shipit-slice` | a slice lead, one at a time for each slice |
| using the result as its audience would | `shipit-test-drive` | the tester |
| review of any pull request or branch | `shipit-review` | you, the lead, or `shipit-slice` |

A goal that one slice meets gets no roadmap. In Claude Code you type `/shipit:shipit`. Start there; it reads `shipit status` and names the next skill.
The lead joins small slices into one, so a roadmap holds few slices; a slice that stays small says why in one line, and the roadmap review checks it.
Each slice gets the review of its level: light (one informed review) or full (a reader that explains the change, an informed review and a blind second opinion), see `docs/design.md`, Review levels.

After you approve a roadmap of two or more slices, no code is written yet. Agents write the build plan of every slice at the same time, and you get their questions together, once all are written. Then one reviewer checks that the build plans fit each other, and the work starts. For example, two slices of a shop have a question each:

```
2 questions from the build plans; nothing starts before both are answered.
[shop · refunds · build plan] does the money go back at once, or after a person checks it? …
[shop · emails · build plan] is the refund email sent in English only, or in the customer's language? …
```

A build plan can wait a while for its slice to start. When a file it names has changed by then, `shipit start` refuses, and an agent updates the build plan first; you do nothing.

The next slice does not wait for you. While the pull request of one slice waits for your merge, the slice after it can be made and reviewed on top of it. Its pull request opens only after you merged the first one, so you still merge in order, and each pull request shows only its own change.

## Who does the work

Each agent has a role, and the screen shows it (`shipit:maker`, `shipit:work-reviewer`, `shipit:tester` and the others in [claude-code.md](claude-code.md)).
A reviewer is not below the one who made the work: rank is the model's place in the setup's order (`agents.order`), the same model is allowed, and effort does not count. The tool checks this when a receipt is recorded.

## Decision points

Every question to you is a decision point: a label, then What, Context, Recommendation and Next. You can answer it without reading a build plan: it says what is being built, what happens today and what each choice changes.

```
[shop · pay · review]

**What:** when a customer cancels an order, does the money go back at once, or after a person checks it?
**Context:** we are building refunds for the shop. Today a customer writes an email and you pay back by hand.
- At once: the customer waits for nobody. A wrong refund cannot be taken back.
- After a check: nothing is paid back by mistake. Someone must look at a list every day.
**Recommendation:** at once for orders under 50 euros, after a check above that. Most orders are small.
**Next:** you pick one; then the slice lead changes the build plan and the work goes on.
```

## What you ship

Each slice ends as a pull request: changed types and interfaces first, then a reading path, then three lists:

- **Verified**: checked by running something. Each item names the command.
- **Inferred**: reasoned, not run. This is your list to check. If it is long, look hard.
- **Unverifiable**: could not be checked here, and why.

You read the pull request and merge it; the lead has `shipit wait <slice>` running, which finds the merge, logs the slice as shipped, brings the local base up to it, and removes the slice's worktree and branch. When every slice has shipped, the lead shows the dry run of `shipit complete <goal>` in a decision point; then you run `shipit complete <goal> --confirm`, the release of the goal. It also opens the pull request of the coverage fold. Over several repositories each slice's pull request is in its slice's repository, and there is one coverage pull request in each repository: all of them are yours to merge.

A change that meets no done-when item of a goal goes as a plain pull request on a branch `plain/<name>`: no goal, roadmap or build plan. You merge it.

## Slices and sessions

Start the lead in the project folder with `claude -n "$(shipit session-name <goal>)"`; to start in a folder above your projects, see docs/claude-code.md, A parent folder. A goal, over several repositories or in one, runs from a folder above them that is in no repository, and the session stays there; `shipit init --rules-for <that folder>`, run once in each repository, prints the permission rules it needs. This session is the main lead. It starts one slice lead for each slice of a wave, and they run at the same time; a single slice is a wave of one (docs/claude-code.md, How slices run). A slice lead starts the planner, the makers and the reviewers of its slice, and tells the main lead only: build plan ready, ready, next phase (a fresh slice lead takes over the slice before the work starts and before each fix round; you do nothing), blocked with a question for you, or stopped (before that it may say that it is waiting on its agents). You talk only to the main lead, and you answer decision points and nothing else.

To ask for a goal over several repositories, name the repositories in your first message. What stays per repository: the setup (its checks, base branch and line limit), the git hooks, the permission rules and the cap on running slices. That cap counts the started slices of each repository, but the slice leads of a session are counted together (docs/claude-code.md, The gates).

At adoption, at the start of each goal, and whenever you ask, a `shipit:model-scout` reads current models and prices on the web and gives advice with sources. You pick; the lead writes your pick into the setup as a setup-only pull request.

## Words you may meet

- **Setup files** (`gate.setup_files`): the files the checks read. A change to one never comes with code; you approve it by merging.
- **Coverage**: proof that each test a slice names ran, not what it asserts.
