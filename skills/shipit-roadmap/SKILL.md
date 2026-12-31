---
name: shipit-roadmap
description: Use when a goal needs a roadmap, or its roadmap changes. Turns a goal into reviewed, owner-approved slices.
argument-hint: "[goal]"
---
# shipit-roadmap
The main lead (the owner's session, "the lead" below) runs it. Terms: [vocabulary](../../docs/vocab.md).
## Inputs
- The goal (the argument): the newest `goal.vN.md` in the store.
- The setup (`shipit setup`): `gate.max_files` (the cap), `agents.order`, `agents.roles`, `agents.max_fix_rounds` and `agents.parallel`.
- The domain pack ([coding pack](../../data/packs/domain/coding.md)): what a slice is and how its size is measured.
## Output
One `roadmap`: `shipit template roadmap`, checked with `shipit validate roadmap <file> --goal <goal>`.
## Effects
Drafts the goal and roadmap versions in `.shipit/td/<goal>` (made with mkdir -p, with a `.gitignore` of the one line `*`; never ask the owner for a folder); stores them with `shipit store put` once the owner approves (Store files). Also `shipit template`, `shipit validate`, `shipit status` and `git log`. Starts `shipit:scout`, `shipit:plan-reviewer` and `shipit:slice`. Runs `shipit receipt plan-review roadmap`.
Run each command alone in its own Bash call, from the folder you started in, as this text writes it: no `cd`, git `-C`, `;`, `&&`, `|`, `$`, `>`, `echo`, loop, function or heredoc. Read and search files, also outside the project, only with the Read, Grep and Glob tools, never `cat` or `ls`; where Grep or Glob is missing, use `git grep`, `grep` or `find`. When your prompt or a `run:` line gives a path in another repository, use it as given: `cd` and `&&` before a command, `-C` for git, nothing else.
A background agent's result comes back by itself: wait for it, never with `sleep`, `tail` or the Monitor tool. A slice lead starts every agent with `run_in_background: false`.
Questions to the owner use the words of the [guide](../../docs/guide.md) and its glossary, and ask only what changes what is built.
A `decision-point` is plain text, at most `owner.max_lines` lines: the label `[project · slice · phase]`, What, Context, Recommendation and Next (last), with a ```` ```example ```` block where it helps. It stands on its own, for an owner who has not read the build plan: what is being built, what happens today, what each choice changes; a step, a done-when id or a slice is named only with what it is.
Never: write code, commit, push, or begin a slice (its slice lead does).
## Outcomes
- **ready-for-review**: the roadmap is drafted and validates. Next: its review (step 6).
- **one slice**: one slice meets every done-when item (each shown by a test, under the cap, one session, no test drive). Next: no roadmap is written; the slice is named after the goal, and the lead starts its slice lead (How slices run).
- **no goal**: the store has no goal of that name. Next: the lead writes the goal with the owner (a short name, what it is for, numbered done-when items), asks for approval as a decision point, stores it with `shipit store put goal <draft> --goal <goal>` once the owner approves it, then runs this skill again.
- **no reviewer above the planner**: the rank rule of `shipit receipt` accepts no model of the reviewer's list for the planner's model. Next: one decision point: the owner adds a model to the list in a setup-only change, or rules.
- **rework past the cap**: the reviewer still says rework after `agents.max_fix_rounds` rounds. Next: the reviewer says for each open finding whether it may wait, and why; the roadmap goes to the owner with them, and what may not wait is a decision point. The ruling goes in the Owner decisions part of a new version; the owner decides whether the goal must change.
## Steps
1. Read the newest goal (Store files). Its done-when ids (DW1, DW2) are never renumbered: a new item takes a new number, a removed one stays retired. Without a goal, stop as **no goal**.
   - A goal over several repositories is stored with one `--repo <name>=<path>` for each on `shipit store put goal`; the first is for the goal's own work. In a parent folder give each command `--goal <goal>`. Each slice names its `repo`.
   - Where a repository has no setup, offer to make one: private (`shipit init --private`) when its team does not use ShipIt. The owner confirms the test command.
2. First decision point, once for the goal: offer model advice, with the date the models last changed (`git log -1 --format=%cs -G 'order|models' -- .config/shipit.toml`; if `shipit setup` prints `"source":"private"`, the newest `shipit setup --changes` line naming `agents.order` or `agents.roles`, else its first). If wanted, run the model advice step of the `shipit` skill.
3. If one slice meets the whole goal, stop as **one slice**. Otherwise draft the roadmap from `shipit template roadmap`. The goal name is short and unused. Every slice is complete end to end, under the cap, and fills one session. Small setup-only changes that wait together go in one setup-batch slice. Mark `test_drive` as the domain pack says.
   - Join small slices: a slice of about `review.light_max_files` files or fewer goes into a neighbour when both change the same area or one only waits for the other, if the result stays under the cap and in one session. Never join a setup change with code, nor across a proof step or an owner decision. A slice that stays small says why in one line under the toml block: `<slice> stays small: <why>`.
4. Check the draft with `shipit validate roadmap` (Output), and fix what it lists.
5. Background facts: start `shipit:scout` on the default of `agents.roles.scout`, saying whether the question is narrow (one fact, one place) or wide. On `partial` or `not-found` ask once more, narrower, and say where it looked (`agents.roles.scout.retries`); then start `shipit:scout` on `agents.roles.scout.escalate_to`, with no turn limit; then read the source yourself. Before that step the lead reads no source file: it searches exact lines or reads a scout's report.
6. Start `shipit:plan-reviewer` on the default of `agents.roles.build_plan_reviewer`, labelled `<goal>·roadmap·build_plan_reviewer·<model>:<effort>`. It fills `plan-review` (`shipit template plan-review`) and ends its report with Verified, Inferred and Unverifiable.
7. Fix rounds, at most `agents.max_fix_rounds`.
   - A new version starts as a copy of the newest stored one: `shipit store show roadmap --goal <goal> --copy` makes it, and the planner writes the draft from that copy's text with the file tools. A first roadmap starts from the template (step 3).
   - The planner changes only what was decided (a ruling, an owner answer, a review finding) and leaves every other line as is.
   - `shipit:plan-reviewer` gets the diff, `git diff --no-index <copy> <draft>` (exit 1 means the files differ), with the draft, and checks the changed slices, their `after` and their owns.
   - A roadmap for a goal whose one slice has started keeps that slice, named after the goal. A started slice over the cap is split in a new version in which it gains `split_into` (`shipit-slice`, step 3): its parts are new slices, each `after` the one before it, and together they name every item it meets.
8. Second decision point, after an approving review and its fixes: approve the roadmap. Its What names the version (`roadmap.vN.md`) and what changed for the owner: the slices, their order and the waves. An example block shows the waves, one line per slice: what the owner gets. Of the review it lists only the open questions (must answer). Its Recommendation names the slices of wave 1. Once the owner approves it in chat, store it with `shipit store put roadmap <draft> --goal <goal>`, then record `shipit receipt plan-review roadmap --goal <goal> --from <file> --author <model>:<effort>`, the file being the approving `plan-review`. A change the owner asks is a new version by step 7, and its diff is reviewed again before the store.
9. Build plans before code, when the roadmap has two or more slices:
   - Facts: start one `shipit:scout`, wide, once. It writes `.shipit/td/<goal>/facts.md`: what several build plans need, such as the places the slices change, their tests and the contracts between them. When it ends as partial, go on with what is there.
   - Build plans: start one `shipit:slice` for each slice, also for one that waits for another, with "build plan only" and the path of the facts file in the prompt. Up to `agents.parallel.slices` run at once; start the next when one ends. A build plan takes no started place.
   - Questions: Ask nothing while a build plan is being written; `shipit status` names no question of the goal until then either. When every slice lead has ended, give the owner the questions of all build plans together, before any code, one that two share only once. Each stays its own decision point: when they do not fit `owner.max_lines`, say how many there are and send them one after another, with nothing started between them.
   - Cross-check: when every build plan is in the store, start one `shipit:plan-reviewer`, labelled as in step 6. It reads them all and fills `plan-review` into `.shipit/td/<goal>/cross-check.md`: what one slice needs another gives, under the same name, signature, message and file; no two build plans contradict each other; the order fits. Each finding names the slice whose build plan changes. Make no receipt of it.
   - A must-fix goes to a new `shipit:slice` for that slice, "build plan only", with the path of the report; then a new cross-check, at most `agents.max_fix_rounds` times, then a decision point. Its questions are asked before any code too.
   - No slice is made before the cross-check approves. After a resume `cross-check.md` says whether it did; if not, send its must-fixes again. When a build plan changes after an approving report (an answer, a new finding), first empty the report with the Write tool; a new cross-check follows. A short update (`shipit-slice`, step 2) needs none.
   - Later roadmap versions: a slice that is new or changed after the first start gets its build plan the same way, also when the `main lead:` line already names it to be made, and a cross-check with the build plans it touches.
10. Run `shipit status`, then start `shipit:slice` for each slice the `main lead:` line names (How slices run).
## How slices run
The main lead starts one `shipit:slice` for each slice of the wave; a single slice is a wave of one. Before it, a slice lead wrote the build plan only (step 9). It reads no build plan, diff or review of a slice.
Start it with `run_in_background: true`, on the default of `agents.roles.slice_lead`, labelled `<goal>·<slice>·slice_lead·<model>:<effort>`, with the goal, slice and line `shipit-branch: slice/<goal>/<slice>` in the prompt. For a goal over several repositories, or any goal when your folder is in no repository, start it from the parent folder: the label or that line names its slice, and so its repository.

Its last message, read before the `main lead:` line (status does not see a stop), says how it ended:
- **waiting on <agents>**: not ended. In this session start no other; when a result of its agents reaches you, send it that, whole, with `SendMessage`. In a new or resumed session, start a new `shipit:slice`, before the first start "build plan only".
- **next phase**: at once, start a new `shipit:slice` for the same slice, with the same label and prompt. No word from the owner, no `SendMessage` to the old one, no status line. If the gate says the old one still runs, wait for its end and start again.
- **build plan ready**: nothing more for that slice until every slice lead has ended (step 9); start the next that the cap held back.
- **ready**: run `shipit wait <slice>` in the background and give the owner one status line. Then read `shipit status` again: its `main lead:` line may name slices to make on that one; start a `shipit:slice` for each.
- **blocked**: a question of a build plan before the first start waits for step 9; give any other to the owner unchanged. Send the answer to the same slice lead with `SendMessage`; in a new session, start a new `shipit:slice` with it, before the first start "build plan only". When the owner asks back, the slice lead rewrites the question: never guess.
- **stopped**: settle the cause (get the missing tool, wait for a free place; for `waits for <slices> to merge`, wait until those slices have shipped), then continue it with `SendMessage`. Over the cap: split the slice in a new roadmap version and start a new slice lead for each part.
## Store files
- Draft in `.shipit/td/<name>`, validate there, then `shipit store put <kind> <draft> --goal <goal> [--slice <slice>] [--round <k>]` (`shipit submit` also records the receipt). A store file is never edited: a change is a new version.
- Read with `shipit store show <kind> --goal <goal> [--slice <slice>] [--round <k>] --copy` and the Read tool on the path it prints.
- If `shipit store put` refuses, report its message and stop.