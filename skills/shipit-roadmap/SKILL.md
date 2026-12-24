---
name: shipit-roadmap
description: Use when a goal needs a roadmap, or its roadmap changes. Turns a goal into reviewed, owner-approved slices.
argument-hint: "[goal]"
---
# shipit-roadmap
Turns one goal into a reviewed, owner-approved roadmap. The main lead (the owner's session, "the lead" below) runs it. Terms: [vocabulary](../../docs/vocab.md).
## Inputs
- The goal (the argument): the newest `goal.vN.md` in the store.
- The setup (`.config/shipit.toml`): `gate.max_files` (the cap), `agents.order`, `agents.roles`, `agents.max_fix_rounds` and `agents.parallel`.
- The domain pack ([coding pack](../../data/packs/domain/coding.md)): what a slice is and how its size is measured.
## Output
One `roadmap`: `shipit template roadmap`, checked with `shipit validate roadmap <file> --goal <goal>`.
## Effects
Drafts the goal and roadmap versions in `.shipit/td/<goal>` (made with mkdir -p, with a `.gitignore` of the one line `*`; never ask the owner for a folder); stores them with `shipit store put` once the owner approves (Store files). Also `shipit template`, `shipit validate` and `git log`. Starts `shipit:scout`, `shipit:plan-reviewer` and `shipit:slice`. Runs `shipit receipt plan-review roadmap`.
Run each command alone in its own Bash call, from the folder you started in, in the form this text names: no `;`, `&&`, `|`, `echo` or `$`, and no `cd`, git `-C`, `>`, loop, function or heredoc. Read and search files, also outside the project, with the Read, Grep and Glob tools, never with `cat` or `ls`; where Grep or Glob is missing, use `git grep`, `grep` or `find`.
A background agent's result comes back by itself, but only to the main lead: it waits, never with `sleep`, `tail` or the Monitor tool. A slice lead starts every agent with `run_in_background: false`.
Questions to the owner use the words of the [guide](../../docs/guide.md) and its glossary, and ask only what changes what is built.
A `decision-point` is plain text: the label `[project · slice · phase]`, What, Context, Recommendation and Next (last), within `owner.max_lines` lines, with a ```` ```example ```` block where it helps. It stands on its own, for an owner who has not read the build plan: what is being built, what happens today, what each choice changes; a step, a done-when id or a slice is named only with what it is.
Never: write code, commit, push, or begin a slice (its slice lead does).
## Outcomes
- **ready-for-review**: the roadmap is drafted and validates. Next: its review (step 6).
- **one slice**: one slice meets every done-when item (each shown by a test, under the cap, one session, no test drive). Next: no roadmap is written; the slice is named after the goal, and the lead starts its slice lead (How slices run).
- **no goal**: the store has no goal of that name. Next: the lead writes the goal with the owner (a short name, what it is for, numbered done-when items), asks for approval as a decision point, stores it with `shipit store put goal <draft> --goal <goal>` once the owner approves it, then runs this skill again.
- **no reviewer above the planner**: the rank rule of `shipit receipt` accepts no model of the reviewer's list for the planner's model. Next: the lead asks the owner once, as a decision point: add a model to the list in a setup-only change, or a ruling.
- **rework past the cap**: the reviewer still says rework after `agents.max_fix_rounds` rounds. Next: the reviewer says for each open finding whether it may wait, with a reason; the roadmap goes to the owner with them, and what may not wait is a decision point; the ruling goes in the Owner decisions part of a new version, and the owner decides whether the goal must change.
## Steps
1. Read the newest goal (Store files). Its done-when items are numbered DW1, DW2 and so on; ids are never renumbered (a new item takes a new number, a removed one stays retired). Without a goal, stop as **no goal**.
2. First decision point: it offers model advice for this goal, with the date the models last changed (`git log -1 --format=%cs -G 'order|models' -- .config/shipit.toml`); the owner may skip it. If wanted, run the model advice route of the `shipit` skill. Offer it once for the goal.
3. If one slice meets the whole goal, stop as **one slice**. Otherwise draft the roadmap from `shipit template roadmap` in `.shipit/td/<goal>`. The goal name is short and unused. Every slice is complete end to end, under the cap, and fills one session. Small setup-only changes that wait together go in one setup-batch slice. Mark `test_drive` as the domain pack says.
   - Join small slices: a slice of about `review.light_max_files` files or fewer goes into a neighbour when both change the same area or one only waits for the other, if the result stays under the cap. Never join a setup change with code, nor across a proof step or an owner decision. A slice that stays small says why in one line under the toml block: `<slice> stays small: <why>`.
4. Check the draft with `shipit validate roadmap` (Output), and fix what it lists.
5. Background facts: start `shipit:scout` on the default of `agents.roles.scout`, saying whether the question is narrow (one fact, one place) or wide. On `partial` or `not-found` ask once more, narrower, and say where it looked (`agents.roles.scout.retries`); then start `shipit:scout` on `agents.roles.scout.escalate_to`, with no turn limit; then read the source yourself. Before that step the lead reads no source file: it searches exact lines or reads a scout's report.
6. Start `shipit:plan-reviewer` on the default of `agents.roles.build_plan_reviewer`, labelled `<goal>·roadmap·build_plan_reviewer·<model>:<effort>`. It fills `plan-review` (`shipit template plan-review`) and ends its report with Verified, Inferred and Unverifiable.
7. Fix rounds, at most `agents.max_fix_rounds`.
   - A new version starts as a copy of the newest stored one: `shipit store show roadmap --goal <goal> --copy` makes it, and the planner writes the draft from that copy's text with the file tools. A first roadmap starts from the template (step 3).
   - The planner changes only what was decided (a ruling, an owner answer, a review finding) and leaves every other line as is.
   - `shipit:plan-reviewer` gets the diff, `git diff --no-index <copy> <draft>` (exit 1 means the files differ), with the draft, and checks the changed slices and what they change in the order (`after`) and the owns.
   - A roadmap for a goal whose one slice has started keeps that slice, named after the goal. A started slice over the cap is split in a new version in which it gains `split_into` (`shipit-slice`, step 3): its parts are new slices, each `after` the one before it, and together they name every item it meets.
8. Second decision point, after an approving review and its fixes, to approve the roadmap, with an example block of the waves, one line per slice: what the owner gets. Its What names the version (`roadmap.vN.md`) and what changed for the owner: the slices, their order and the waves. It lists the reviewer's open questions (must answer), and no other finding. Its Recommendation names the slices of wave 1. Once the owner approves it in chat, store it with `shipit store put roadmap <draft> --goal <goal>`, then record `shipit receipt plan-review roadmap --goal <goal> --from <file> --author <model>:<effort>`, the file being the approving `plan-review`. A change the owner asks is a new version by step 7, and its diff is reviewed again before the store.
9. Start `shipit:slice` for each slice the `main lead:` line names (How slices run).
## How slices run
The main lead starts one `shipit:slice` for each slice of the wave; a single slice is a wave of one. It reads no build plan, diff or review of a slice.
Start it with `run_in_background: true`, on the default of `agents.roles.slice_lead`, labelled `<goal>·<slice>·slice_lead·<model>:<effort>`, with the goal, slice and line `shipit-branch: slice/<goal>/<slice>` in the prompt.

Its last message, read before the `main lead:` line (status does not see a stop), says how it ended:
- **ready**: run `shipit wait <slice>` in the background and give the owner one status line.
- **blocked**: give the question to the owner unchanged. Send the answer to the same slice lead with `SendMessage`; in a new session, start a new `shipit:slice` with it. When the owner asks back, the slice lead rewrites the question: never guess.
- **stopped**: settle the cause (get the missing tool, wait for a free place), then continue it with `SendMessage`. Over the cap: split the slice in a new roadmap version and start a new slice lead for each part.
## Store files
- Draft in `.shipit/td/<name>`, validate there, then `shipit store put <kind> <draft> --goal <goal> [--slice <slice>] [--round <k>]` (`shipit submit` also records the receipt). A store file is never edited: a change is a new version.
- Read with `shipit store show <kind> --goal <goal> [--slice <slice>] [--round <k>] --copy` and the Read tool on the path it prints.
- If `shipit store put` refuses, report its message and stop.