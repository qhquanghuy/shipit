---
name: shipit-roadmap
description: Use when a goal needs a roadmap, or its roadmap changes. Turns a goal into reviewed, owner-approved slices.
argument-hint: [goal]
---
# shipit-roadmap
Turns one goal into a reviewed roadmap that the owner approves. The lead runs it. Terms: [vocabulary](../../docs/vocab.md).
## Inputs
- The goal (the argument): the newest `goal.vN.md` in the store, with numbered done-when items. With no goal, write it with the owner first.
- The setup (`.config/shipit.toml`): `gate.max_files` (the cap), `agents.order`, `agents.roles`, `agents.max_fix_rounds` and `agents.parallel`.
- The domain pack ([coding pack](../../data/packs/domain/coding.md)): what a slice is and how its size is measured.
## Output
One `roadmap`: `shipit template roadmap`, checked with `shipit validate roadmap <file> --goal <goal>`.
## Effects
Drafts the goal and roadmap versions in `.shipit/td/<goal>` (made with mkdir -p, with a `.gitignore` of the one line `*`; never ask the owner for a folder); once the owner approves in chat, stores them with `shipit store put` (Store files). Also `shipit template`, `shipit validate` and `git log`. Starts `shipit:scout` and `shipit:plan-reviewer`. Runs `shipit receipt plan-review roadmap`. Asks the owner with decision points.
Run each command alone in its own Bash call, from the folder you started in, in the form this text names: no `;`, `&&`, `|`, `echo` or `$`, and no `cd`, git `-C`, `>`, loop, function or heredoc. Read and search files, also outside the project, with the Read, Grep and Glob tools, never with `cat` or `ls`; where Grep or Glob is missing, use `git grep`, `grep` or `find`.
A background agent's result comes back by itself: wait for it, never with `sleep`, `tail` or the Monitor tool.
Questions to the owner use the words of the [guide](../../docs/guide.md) and its glossary, and ask only what changes what is built.
A `decision-point` is plain text: the label `[project · slice · phase]`, What, Context, Recommendation and Next (last), within `owner.max_lines` lines, with a ```` ```example ```` block where it helps.
Never: write code, commit, push, or begin a slice (`shipit-slice` does that, after the build plan is in the store).
## Outcomes
- **ready-for-review**: the roadmap is drafted and validates against its goal; it is not in the store yet (step 8). Next: `shipit:plan-reviewer` on the default of `agents.roles.build_plan_reviewer` reviews it.
- **one slice**: one slice meets every done-when item (each shown by a test, under the cap, one session, no test drive). Next: no roadmap is written; the slice is named after the goal, and the lead hands it to `shipit-slice`.
- **no goal**: the store has no goal of that name. Next: the lead writes the goal with the owner, as the guide shows (a short name, what it is for, numbered done-when items), asks for approval as a decision point, stores it with `shipit store put goal <draft> --goal <goal>` once the owner approves it, then runs this skill again.
- **reviewed**: the reviewer approved, or approved after fixes that are made. Next: the lead asks the owner to approve the roadmap, as a decision point.
- **approved**: the owner approved the roadmap. Next: the lead hands each slice of wave 1 to `shipit-slice`.
- **changes asked**: the owner or the reviewer wants a change. Next: the lead writes a new roadmap version as a delta of the newest (step 7), and its diff is reviewed again.
- **no reviewer above the planner**: the rank rule of `shipit receipt` accepts no model of the reviewer's list for the planner's model. Next: the lead asks the owner once, as a decision point: add a model to the list in a setup-only change, or a ruling.
- **rework past the cap**: the reviewer still says rework after `agents.max_fix_rounds` rounds. Next: the reviewer says for each open finding whether it may wait, with a reason; the roadmap goes to the owner with them, and what may not wait is a decision point; the ruling goes in the Owner decisions part of a new version, and the owner decides whether the goal must change.
## Steps
1. Read the newest goal with `shipit store show goal --goal <goal> --copy`. Its done-when items are numbered DW1, DW2 and so on; ids are never renumbered (a new item takes a new number, a removed one stays retired). Without a goal, stop as **no goal**.
2. First decision point: it offers model advice for this goal, with the date the models last changed (`git log -1 --format=%cs -G 'order|models' -- .config/shipit.toml`); the owner may skip it. If the owner wants it, the lead runs the model advice route of the `shipit` skill. Offer it once for the goal, never once for each slice.
3. If one slice meets the whole goal, stop as **one slice**. Otherwise draft the roadmap from `shipit template roadmap` in `.shipit/td/<goal>`. The goal name is short and unused. Every slice is complete end to end, under the cap, and fills one session. Order only with `after`. Slices that run in parallel own different paths. Small setup-only changes that wait together go in one setup-batch slice. Mark `test_drive` as the domain pack says. Write a proof step for each done-when item that no test can show.
4. Check the draft with `shipit validate roadmap <draft> --goal <goal>` and fix what it lists.
5. Background facts: start `shipit:scout` on the default of `agents.roles.scout`, saying whether the question is narrow (one fact, one place) or wide. On `partial` or `not-found` ask once more, narrower, and say where it looked (`agents.roles.scout.retries`); then start `shipit:scout` on `agents.roles.scout.escalate_to`, with no turn limit; then read the source yourself. No slice exists yet, so `shipit log` cannot record these steps: a known gap.
6. Start `shipit:plan-reviewer` on the default of `agents.roles.build_plan_reviewer`, labelled `<goal>·roadmap·build_plan_reviewer·<model>:<effort>`. It fills `plan-review` (`shipit template plan-review`) and ends its report with Verified, Inferred and Unverifiable. `shipit receipt` refuses a reviewer that ranks below its author in `agents.order`; when no model of the list qualifies, stop as **no reviewer above the planner**.
7. Fix rounds, at most `agents.max_fix_rounds`. A stored roadmap is never edited: each change is a new version.
   - A new version starts as a copy of the newest stored one: `shipit store show roadmap --goal <goal> --copy` writes it to `.shipit/td/<goal>/store/roadmap.vN.md`, and the planner writes the draft from that copy's text with the file tools. The copy stays as the base of the diff. A first roadmap starts from the template (step 3).
   - The planner changes only what was decided (a ruling, an owner answer, a review finding) and leaves every other line as it is.
   - `shipit:plan-reviewer` gets the diff, `git diff --no-index <copy> <draft>` (exit 1 means the files differ, the normal result), with the draft, and checks the changed slices and what they change in the order (`after`) and the owns.
   - A roadmap for a goal whose one slice has started keeps that slice, named after the goal. A started slice over the cap is split in a new version in which it gains `split_into` (`shipit-slice`, step 3): its parts are new slices, each `after` the one before it, and together they name every item it meets.
8. Second decision point, to approve the roadmap, with an example block of the waves. Its What names the version (`roadmap.vN.md`) and what changed for the owner: the slices, their order and the waves. It lists the reviewer's open questions (must answer), and no other finding. Its Recommendation names the slices of wave 1. Once the owner approves it in chat, store it with `shipit store put roadmap <draft> --goal <goal>`, then record `shipit receipt plan-review roadmap --goal <goal> --from <file> --author <model>:<effort>`, the file being the approving `plan-review`. The lead is the planner and has no run in the agent record, so the receipt says claimed.
9. Hand each slice of wave 1 to `shipit-slice` (How slices run); it writes the build plan first and begins the slice only after it is in the store.
## How slices run
The lead runs the slices of a wave together as subagents, each through `shipit-slice`; a single slice is a wave of one. The owner answers only decision points. The slice's worktree is made when the slice starts (`shipit-slice`, step 2) and the lead makes no other, since git refuses a branch checked out in two worktrees. Makers start without isolation, as `shipit-slice` step 3 says.
## Store files
- Draft in `.shipit/td/<name>`, validate there, then `shipit store put <kind> <draft> --goal <goal> [--slice <slice>] [--round <k>]` (`shipit submit` also records the receipt). A store file is never edited: a change is a new version.
- Read with `shipit store show <kind> --goal <goal> [--slice <slice>] [--round <k>] --copy` and the Read tool on the path it prints.
- If `shipit store put` refuses, report its message and stop.