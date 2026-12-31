# How ShipIt is built

The aim, the rules and the design of ShipIt. Terms are defined in [vocab.md](vocab.md); the owner's view is [guide.md](guide.md), and the reasons for each choice are in [decisions.md](decisions.md).

## Aim

Make one way of working reusable across projects and models, so that the owner only sets
the goal, answers decision points and ships, and agents do the rest in a way the owner can trust.

ShipIt is a framework, not a how-to. It fixes the flow, the roles, the rules and the receipts.
ShipIt's own skills carry each phase; the domain pack says what the work is.

```
goal → roadmap → build plan → make → check → review (light: informed review; full: + second opinion) + test drive → fix rounds → recheck → ship
```

### Why

- In agentic coding, agents do most of the work, in parallel. The human keeps three jobs:
  critical decisions, final verification (agents prepare the evidence, the human has the last
  word), and code review (wanted, not mandatory). ShipIt keeps those three jobs small and clear.
- A process that lives in chat and memory must be told again in each new session and project.
- Rules that live only in instructions get skipped. Rules a tool enforces do not.
- The owner reviews every change, so each change must stay small enough to review.

### The four rules

No pack and no setup can switch these off.

1. Someone else confirms your work, on a model that does not rank below yours.
2. Nothing counts without a receipt.
3. Known issues are written down, never hidden.
4. Only the owner ships.

## Design principles: functional thinking

These hold for the tool, the skills and the flow alike. The terms stay plain; the thinking is
functional.

| Principle | In ShipIt |
|---|---|
| Functions with explicit inputs and outputs | Every phase and every role takes named input files and gives one named output. An agent gets its inputs as files, never as inherited chat history. |
| Immutability | An output is never edited in place. A changed roadmap or build plan is a new version. The logbook is append-only. A finding is never deleted; its new status is appended. |
| Derive, don't store | A slice has no status field. Its state is computed from the receipts and logbook that exist, for the exact version of the work. |
| Illegal states can't be written down | The setup file is parsed once into a valid config, or the tool stops. Slice states are a fixed list with fixed allowed moves. |
| Pure core, effects at the edge | Deciding is pure: is this receipt valid, is the slice over the cap, what comes next. Effects are a short named list: run checks, write a receipt, append to the logbook. Ship belongs to the owner alone. |
| Results as values | A failed check, a finding and a decision point are ordinary results that the flow handles. Every phase lists all of its outcomes and what follows each. |
| Composition | A slice's flow is one function applied to each slice. Slices share no changing state, so slices that touch separate work can run in parallel. |
| Memoization | A receipt is a cached result keyed by the content of the work. Recheck computes it again, all but the runs of each named test at the commit that added it, to prove the cache honest. |

## Principles per step

| Step | Principle |
|---|---|
| goal | The owner's words are the source. Done-when is written before any work and is checkable. Ask only what changes the build. |
| roadmap | Slices are complete, never broken pieces; each fits the cap and one session. Plan what runs in parallel; parallel slices only add files. Mark which slices need a test drive. |
| build plan | Say how each part is verified before making. Fix interfaces; leave bodies to the maker. Reviewed first, by a model that does not rank below the planner's. With two or more slices, all are written side by side from one facts file, and one reviewer checks that they agree, before any code. `shipit start` refuses a slice when a file its build plan names has changed since; a short update comes first. |
| make | Cheapest capable model, one task at a time, no review mid-way. Code is written for its reviewer. Use the machine's tools; never install globally. |
| check | Tools enforce, not prose. Runs once per exact version and leaves a receipt. A slice cannot change its own checks; only a setup-only change may, and it touches only the setup file and the files the setup lists as setup files (the configs its check tools read), nothing else. |
| review | Not ranked below the maker. At the light level one ranked review, the informed review; at the full level also the blind second opinion and the teach-back reader, which is a signal. A reader writes the reading path after the last round. One rule sets the level (Review levels, below). Findings are fixed or written down as known issues. |
| test drive | Use it as its audience would, from the goal only, never the code. Checklist first, then exploration. |
| fix rounds | Limited (2 by default); the build plan review has its own rounds under the same limit and takes no no-wait: its "no" goes to the owner directly. From round 2 each reviewer reads only its own earlier report and the fix diff. Past the limit, the reviewer who raised each open must-fix says whether it may wait as a known issue (`shipit log <slice> known-issue`) or not (`shipit log <slice> no-wait`); a no goes to the owner. |
| recheck | Trust no receipt; run everything again where the maker has no control, except the runs of each named test at the commit that added it, which only the local check runs. |
| ship | Only the owner. Always asked. Shows the evidence and known issues, short. |

## Code is written for the person who reviews it

The human reviewer reads the change, so the code must be simple to read. The rules are the Code
part of the domain pack, with the add-ons the setup names in `packs.addons`; `shipit pack` prints them.

A **reader** (a low-rank model) explains the change without seeing the build plan. The informed
reviewer compares that explanation with the goal, or with what the pull request claims when there is no goal. It is a signal, not a gate. In a slice this teach-back runs at the full review level only.

A review also gives the reader of the change a **reading path**: one flow for each entry point the
change adds or alters, with the steps in call order, a risk word where care is needed, a link
to each line, and a Mermaid diagram of the flow; the files on no path, grouped with a risk word; and **look here**, which opens with
every test the change edited, removed or weakened, and then the spots the reviewer is least sure of.
The path and the other files are written after the last round, again after a later fix, by one more
reader run, at both levels; the informed reviewer writes `none` there and spends its time on defects.

Every review, and every report an agent gives, ends with three lists: **Verified** (checked by
running something; each item names the command or test), **Inferred** (reasoned, not run) and
**Unverifiable** (could not be checked here, and why). A list may be the single item `none`.

A bug fix starts with a test that reproduces the bug, committed failing before the fix.

## Keep a file only if a tool reads it or a test checks it against the code

Keep a file only if a tool reads it or a test checks it against the code. Prose that restates code drifts and misleads agents.

## Talking to the owner

Everything the owner reads must be simple and easy to understand: plain words, short sentences,
the glossary's terms only, no jargon. The owner may not be a native English speaker.

Every question to the owner, and every decision point, has the same three parts:

1. **What**: the decision, in one sentence.
2. **Context**: only the facts needed to decide, briefly.
3. **Recommendation**: the options when there are several, each with its trade-off, and which one
   the lead recommends and why.

**Every question stands on its own.** The owner may be working on several things at once. A
question or decision point starts with a short label of where it belongs (project, slice, phase),
for example `[shop · slice A · review]`, and its context gives what the owner needs to decide
without remembering earlier messages and without having read the build plan: what is being built,
what happens today, and what each choice changes. A step, a done-when id or a slice is named only
with what it is.

**Always say what is next.** Every message to the owner ends with a short "Next" part: what
happens next, who does it, and what the owner must do, or "nothing until …". `shipit status` names
the next step for each slice, and in a `main lead:` line under each open goal what the main lead
does next; every skill's outcomes say what follows.

Every decision point has this form: label, What, Context, Recommendation, Next. The skills give it in plain text; no tool checks it.

A concrete example helps the owner, so a fenced block whose info string is `example` is counted
separately: its lines count against `[owner] example_max_lines`, not `max_lines`.

## The `shipit` tool

One command, a Rust program, kept in this repo. It runs git as a process and needs only git, and
bash to run the check commands, at run time. Hooks and CI call the same tool.

The commands, their usage and their exit codes are printed by `shipit help` and `shipit help <command>`.

- **A receipt is keyed by the exact input of what it records.**
  - A check and a test drive judge the whole work, so their key is the git tree hash. An amended
    commit with the same content keeps the receipt; any change to the content loses it.
  - A review of the work judges the change, so its key is the change itself (git's patch id). A
    rebase that leaves the change identical keeps the review; the check must still run again. So
    does the move of a slice from the one it stood on to the base (`shipit onto-base`), which removes
    the check receipt.
  - A review of a roadmap or a build plan judges a file, so its key is the hash of that file.
    Editing the file after its review loses the receipt.
- Receipts and the logbook are JSON. Deciding is a pure core with no input or output; running git,
  the check commands and writing files are the effects at the edge.
- A check receipt is written only by `shipit check`. Review and test-drive receipts are records
  made by the lead: they say who claims what about which input. They are honest notes, not
  proof, which is why recheck and the owner come after them.
- The tool checks rule 1 on every review and test-drive receipt, for plans as well as for the work: the
  reviewer must not rank below the author. Ranks come from the base branch's setup, so a slice cannot change the ranks it is judged by: rank is by model only,
  the model's place in `agents.order`, and effort never counts. The same model is allowed, and the
  pull request summary shows it. A reviewer below its author is refused.
- The roadmap has a machine-readable part: each slice's and proof step's name, `after` (what it follows), `meets` (the done-when items it
  proves), `owns` (what it owns), test-drive mark and branch. `shipit status` reads it, so a slice with no receipts yet still shows.
- All working copies of a project see the same roadmap, logbook and receipts.
- `.shipit/coverage/<goal>/<slice>.toml` is committed evidence of which done-when items a slice covers.

**Slice states.** The list is fixed, and each state is computed, never set:

| State | True when |
|---|---|
| planned | the slice is in the roadmap |
| build plan ready | a build plan exists and, at the full level, has a valid review receipt |
| made | the slice's branch has commits beyond the base, or beyond the commit of the slice it stands on |
| checked | a valid check receipt exists for the current version |
| ready to ship | checked, and valid receipts exist for the informed review, the second opinion when the slice's review level is full, and, if marked, the test drive; every finding is fixed or is a known issue; every done-when item the slice meets is confirmed; never while the slice stands on another one |
| shipped | the logbook holds a "shipped" entry naming the owner's merge |
| split | the roadmap gives the slice `split_into`; it is closed, and its parts carry its work and its done-when items; a slice that stands on it moves once every part has shipped, and one that stands on a slice given up for good is started again |

A slice only moves forward by gaining a receipt or a logbook entry. It moves back by itself when
the work changes: the receipts no longer match, so the computed state drops.

**Review levels.** One rule decides whether a slice is risky: it touches a risky path (the setup
file, `gate.setup_files` and `[review] full_paths`), changes more than `[review] light_max_files`
files (default 10), edits or removes a mapped test (a test that a coverage map committed at the
slice's fork, or at the base's tip, names), or changes a lock file (a built-in list plus `[review]
lock_files`). A slice is also risky when a coverage map or a changed file at the fork cannot be
read, when its check named by hand a base other than the policy's branch (`shipit check --base
side`; `--base origin/main` for `main` is the same branch), or when its check ran against another
base. A risky slice is reviewed at the
**full** level: the informed review, the blind second opinion and the reader. Any other slice is
reviewed at the **light** level: one ranked review, the informed review. A second opinion done at
light still counts against the slice with an open blocking finding or a rework result. The rule
runs twice: on the slice's `owns` before the work (the estimate, which picks the maker) and on the
diff once `shipit check` has passed (which picks the review). Anyone may raise a slice to full with
`shipit log <slice> raise --reason <why>` (a blank reason is refused); no entry lowers it, only the
base branch's setup does.
`shipit status` names the level on a slice's line only when it is full: `Review estimate: full
(<reasons>).` from the owns, `Review: full (<reasons>).` from the diff; `shipit status --json` gives
every unshipped slice `"review": {"level", "from", "reasons"}`, plus `"mapped_tests"` with every
edited mapped test by its full name when there is one, and `"stands_on"` with the slice below, its branch and the commit when the
slice stands on another one, and the pull-request summary has a
`Review level` line. The mapped-test rule takes the span of each line that names a mapped test
(attributes, decorators and comments above it, also a multi-line attribute and blank lines between
them, a braced body, or an indented block; a name on its own argument line belongs to the call
that opens above it), and counts the test as edited when one of its spans at the fork is not
found, line for line, at the tip. So switching a test off with `#[ignore]`, `@pytest.mark.skip` or
`@Disabled` counts. It has known limits: a line added just above a test's first line, other than
an attribute, a decorator or a comment, does not count; another line that names the test (a doc,
a fixture) makes its own span; a `}` at the test's indent inside a string or heredoc ends a braced
span early; a column-0 line inside a string or heredoc cuts a span without braces. It also does
not count a test switched off from outside its span: a mapped test moved unchanged into a scope
that does not run (such as `#[cfg(any())] mod`), a block comment around a test, an attribute on
the enclosing mod or class, a module-level `pytestmark`, or a second `def` with the same name
added later. The coverage check still catches a mapped test that no longer runs, so these are
covered when the project wraps its tests in `shipit coverage`.

One limit of running it: the level follows the setup of the checkout where `shipit status` runs
(its base branch's `[review]`), so the lead reads it from the main checkout.

A done-when item is confirmed by the first of: a test the slice's coverage map names that ran in this version, as the coverage record shows, when a `shipit coverage` line of the setup wrote that record; a shipped proof step that meets the item, once every slice it follows has shipped (a proof step is not tied to a version of the work); a passing test drive of this version, for a slice marked for one; a known issue logged against a review or test drive of this version, when the reviewer's finding names the item (`DW2` of the slice's own goal, or `<goal>:DW2`, as a whole word; the lead's reason does not count). A known issue confirms without proving: the status line says `Not proven: <items>.` A proof step that comes after the slice cannot confirm the slice's item. An unconfirmed item keeps the slice checked, and its next step names it: `missing: proof of <goal>:DW<n>`. When the setup has no `shipit coverage` line, the owner adds one as a setup-only change; until it merges, the slice lead asks the informed reviewer for a non-blocking finding that names the item and logs it as a known issue. `shipit init` writes the test run wrapped in `shipit coverage` when it can tell the command (a Cargo project).

`shipit log <proof step> shipped` is refused (exit 1) while a slice the step follows, or a part of a split slice it follows, has not shipped: `shipit: <step> is not ready: wait for <slices> to ship`. A shipped slice shows no done-when items in `shipit status --json` or in the summary.

## The setup file

One committed file per project, `.config/shipit.toml`. It holds the cap (`gate.max_files`), the check commands, the
fix-round limit (`agents.max_fix_rounds`), the model order (`agents.order`), the roles (each with its models, default and risky choice),
the packs in use and the limits on messages to the owner. `[agents.parallel]` names
`slices` and `agents`: how many slices, with their slice leads, and how many other agents may run at once.

- There is no environment override. Changing a value means changing the committed file, so the
  change shows up in the diff the owner reviews.
- Recheck reads the cap from the base branch, so a slice cannot raise its own cap. The one
  exception is the pull request that adopts ShipIt: the base has no setup file yet, so recheck
  uses the pull request's own and says so.
- The setup file is the authority for the model order and for each role's models, default and
  risky choice. A choice is a model plus its effort level. The starting setup
  (`data/packs/model/`) only supplies the starting values that `shipit init` writes.

## Skills and templates

| Skill | Started by | Input | Output |
|---|---|---|---|
| `shipit` | owner or lead | none | Explains the flow, rules, roles and terms. Routes to the others. |
| `shipit-roadmap` | lead | goal with done-when | A reviewed roadmap: slices under the cap, their order (`after`), which need a test drive. Stops at a decision point for the owner, then has a slice lead for each slice write its build plan, asks the owner their questions together, has one reviewer check that the build plans agree, and starts a slice lead for each slice of a wave. |
| `shipit-slice` | slice lead, one at a time per slice | roadmap, one slice | A slice ready to ship: build plan, its review, the work, receipts, known issues. Stops before ship. |
| `shipit-test-drive` | tester | goal, done-when, the finished result | Findings and a test-drive result. The tester never sees how the work was made. |
| `shipit-review` | owner, lead, or `shipit-slice` | a pull request or branch; the goal, done-when and build plan when there are any | A review: the reader's teach-back (full level) and where it differs from what the change claims, a reading order with the spots to look at first, findings, the correctness, security and performance answers, and the outcome. `shipit-slice` uses it for the informed review and the second opinion. Outside a ShipIt project it still runs and says which checks it skipped (rank, receipt, coverage). |

Each skill is written as a function: its inputs, its one output, the effects it may cause, and
every outcome with what follows it.

**Every output a tool reads has a template**, so each skill and each role is a function from named inputs to
one output of a known shape. A template fixes:

- the **outcomes**: a closed list, for example a test drive returns `pass` or `findings`;
- the **required parts** for each outcome, for example every done-when item of a test drive is answered `[pass]` or `[fail]`;
- a small machine-readable header that names the outcome and the input it answered.

Templates exist for the seven forms a tool reads: the roadmap, the build plan, a review (`review`, the merged review the owner reads; `informed-review` and `second-opinion`, the two
reviews it is made from), a review of a roadmap or a build plan (`plan-review`) and a test drive. The scout's report, model advice, the reader's explanation, a decision point and a known issue are plain text in the skills, with no template. Every review and the test drive (`review`, `informed-review`, `second-opinion`, `plan-review` and `test-drive`) ends with the
Verified, Inferred and Unverifiable lists, as its last three parts, for every outcome. `shipit validate` checks a filled output against its
template and refuses one with an unlisted outcome or a missing part. The lead hands an output to
the next phase only after it validates.

| Role | Output | Outcomes |
|---|---|---|
| scout | report, or the facts file its prompt names | found, partial, not found |
| planner | build plan (the lead plans the roadmap) | ready for review, or a decision point for the owner |
| slice lead | one short message | build plan ready, ready, next phase, blocked, stopped |
| reviewer | review, or a review of a roadmap or a build plan | approve, approve after fixes, rework |
| tester | test drive | pass, findings |
| researcher | model advice | ready for the owner |
| reader | explanation of the change, written without the build plan; after the last round, the reading path | understood, unclear |

A scout that returns `partial` or `not found` is asked once more with a narrower question and
where it already looked. If that is still not enough, the question goes to the scout's `escalate_to`
choice, and after that the requester reads the source itself.

The test drive has two passes: first every done-when item as a checklist, then free exploration.

**Model advice at setup.** When a project adopts ShipIt, and again whenever the owner asks (for
example after new models come out), a researcher looks up current models, prices and published
results on the web and recommends a model and effort for each role, with sources, expected cost
and trade-offs. Its output is model advice in plain text, with a source for each choice. It is a decision point: the owner
picks, and only then are the values written into the setup file, where the rank rule checks them.
The tool itself never goes online; research is done by an agent through the skill.

## Packs

| Kind | First pack | Says |
|---|---|---|
| Domain pack | Coding | The rules for the code (its Code part). A slice is a pull request. Size is the number of changed files against the base branch. Recheck is CI. The test drive runs in an empty directory with only the built result, its documentation and sample data. |

Model names appear only in the starting setup (`data/packs/model/`) and in a project's setup file.

Add-ons, named in `packs.addons` and off unless named, add rules to the Code part (`functional`,
`property-tests`).

A pack is text: the skills read it, and `shipit pack` prints the domain pack and the add-ons
without reading them as rules. The tool is still wired to git and changed files, and measures size
as changed files. A pack interface for the tool waits for a second domain.

## Gates

| Gate | When | Done by |
|---|---|---|
| Review needs a receipt | Before a reviewer of the work or a tester starts. Reviewers of a roadmap or a build plan are not gated, because no work exists yet. | A Claude Code hook that runs `shipit verify` for the slice's working copy. It never runs the checks itself. |
| Push needs a receipt | Before `git push` of a slice branch. Other pushes pass. | A git `pre-push` hook that runs `shipit verify` on the newest commit of each pushed branch. A slice branch is a branch named `slice/<goal>/<slice>`; pushes of other branches pass, with a notice. |
| Recheck | On every pull request | CI runs `shipit check` from the start, without the runs of each named test at the commit that added it, at a pinned ShipIt commit; it trusts no receipt and writes none. |

- The local hooks are guardrails against forgetting, not security against an agent that wants to
  cheat. A review done by the lead itself, without starting a reviewer, is not caught by the
  hook; the skill forbids it and the missing receipt shows in `shipit status`.
- A pull request can edit its own CI job, the ShipIt pin and the check commands. Recheck
  therefore compares the setup file and the CI job with the base branch and says plainly, in the
  pull request, when a slice changes them. The owner sees that before shipping. A project that
  wants more can add branch rules on its host; ShipIt documents how but does not require it.
- Shipping (a merge into the base branch, a tag, a release) is the owner's alone, by rule 4. No hook stops it: `docs/claude-code.md` (Merging, pushing and tags) names what a project can add.
- Local copies of the tool update with the plugin. CI updates when the project moves its pin.
  The two may differ; that is safe, because recheck trusts no local receipt.

## Harness

ShipIt runs on Claude Code and ships as a plugin. The files that only Claude Code needs are
few and listed in `harness/claude-code.txt`. The tool, the skills' content and the packs do not depend on them,
so another harness would not have to change them.

## Non-goals

- Work that does not live in git.
- Security against an agent that deliberately forges receipts.
- Merging or releasing automatically.
- Teaching how to plan, brainstorm or implement. That belongs to other skills; where they differ, ShipIt's flow wins.

## Anti-goals

ShipIt has failed, even if it works, when any of these is true.

- It grows into a long instruction file that agents skim.
- A rule that a tool could enforce lives only in prose.
- A slice's state is a flag someone sets by hand.
- An agent can ship.
- A hook is slow enough that people switch it off.
- A project needs more than a setup file and a CI job to adopt it.
