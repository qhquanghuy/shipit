---
name: shipit-review
description: "Use when any change needs a review: a pull request, a branch or a slice. In a slice the review level decides (light or full); outside a slice it runs the full review. The result is one merged review."
argument-hint: "[pr number, PR address or branch] [base] [focus: what to look at]"
---
# shipit-review
Reviews one change in full and merges the result into one `review`. The owner, the lead or `shipit-slice` starts it; it works in a ShipIt project or not. Terms: [vocabulary](../../docs/vocab.md).

In a slice the slice lead runs this skill: "the lead" here is the slice lead, and a step that asks the owner ends it as **blocked**.
## Inputs
- The change (a pull request number or address, or a branch and its base, the setup's base when none is given) and its claim (the pull request's title and body, or the commit messages).
- The owner's focus note: an argument that begins with `focus:`. Only the informed reviewer gets it.
- The goal, the done-when and the build plan, from the store, when there are any (Store files).
- The ranks: the setup (`agents.roles`, `agents.order`), or the starting setup (Ranks).
## Output
One merged `review`: `shipit template review`, checked with `shipit validate review <file>`. Its agents fill `informed-review` at light; `explanation` (plain text), `informed-review` and `second-opinion` at full.
## Effects
Reads git and gh. Every reviewer is `shipit:work-reviewer` in a worktree of its own, which the lead frees after (step 5). Writes every output in `.shipit/td/<slice>` (made with mkdir -p, with a `.gitignore` of the one line `*`; never ask the owner for a folder); in a slice only, puts them into the store and records the receipts (the explanation stays in the drafts folder).
Run each command alone in its own Bash call, from the folder you started in, in the form this text names: no `;`, `&&`, `|`, `echo` or `$`, and no `cd`, git `-C`, `>`, loop, function or heredoc. Read and search files, also outside the project, with the Read, Grep and Glob tools, never with `cat` or `ls`; where Grep or Glob is missing, use `git grep`, `grep` or `find`.
A background agent's result comes back by itself, but only to the main lead: it waits, never with `sleep`, `tail` or the Monitor tool. A slice lead starts every agent with `run_in_background: false`.
Questions to the owner use the words of the [guide](../../docs/guide.md) and its glossary, and ask only what changes what is built.
A `decision-point` is plain text: the label `[project · slice · phase]`, What, Context, Recommendation and Next (last), within `owner.max_lines` lines, with a ```` ```example ```` block where it helps. It stands on its own, for an owner who has not read the build plan: what is being built, what happens today, what each choice changes; a step, a done-when id or a slice is named only with what it is.
Never: edit code, push, merge, or review the work itself as the lead. Post to the pull request only when the owner says yes.
## Outcomes
- **approve**: every review of the level approves. Next: the owner decides whether to ship; in a slice `shipit-slice` goes on to the test drive if the roadmap marks one, then the pull request.
- **approve-after-fixes**: a must-fix finding is left. Next: a fix round, then review again (in a slice at most `agents.max_fix_rounds`; then `shipit-slice`, fix rounds used up).
- **rework**: the change cannot ship as it is. Next: the owner decides between a new build plan and a new slice. In a slice the slice lead ends as **blocked**, and the main lead starts what the owner picks.
- **cannot review**: there is no diff, or the review gate denies a reviewer in a slice. Next: the lead runs `shipit check` on the slice branch, then asks for the review again.
## Steps
1. Find the change and its claim: `gh pr view <n>` and `gh pr diff <n>` for a pull request (if gh is missing: `git fetch origin pull/<n>/head` and git alone); `git diff <base>...<branch>` and `git log <base>..<branch>` for a branch. With no goal or build plan (cases 2 to 4) the informed reviewer gathers its own context (step 5), so the two reviews do not get the same input.
2. Pick the case (Cases) and the ranks (Ranks). In a slice, read `review.level` (light or full) from `shipit status --json --goal <goal>`. If missing: full.
3. Changed tests: list every test file the change edits or removes (`git diff --name-status <base>...<branch>`, filtered by where the domain pack says tests live) and every test or assertion line the diff removes or loosens (a removed test, an assert line, an expected value widened, a check turned into a skip). The list goes to the informed reviewer, whose Look here opens with it.
4. Full level only (cases 2 and 3 are always full): start `shipit:reader` on the diff only, on the model and effort of its rank, for an `explanation` in plain text (`../../agents/reader.md`). Tell it to name lines of the changed files (`path:line`), not lines of the diff, and to return the whole explanation.
5. Start the `shipit:work-reviewer` agents in one message, each with `isolation: "worktree"` and the model and effort of its rank: the informed reviewer and, at full, the second opinion. After a reviewer ends, the lead frees its worktree: `git worktree list`, then `git worktree remove .claude/worktrees/agent-<id> --force` (the path before `--force`: the reviewer may leave files) and `git branch -d worktree-agent-<id>`, each alone in its call. Each returns its whole form as text, the `## Form` part included, and ends with Verified, Inferred and Unverifiable (Claims); write each into the drafts folder. From round 2 every reviewer is a short review of the fix (Fix rounds).
   - Informed reviewer: gets the diff, the claim, the goal and build plan when any, the reader's explanation at full (at light the review lists the reader under Skipped), the changed-tests list and the focus note. It fills `informed-review` (`shipit template informed-review`; if missing, the form is in `../../data/templates/informed-review.md`). It lists the key claims of the build plan (or, without one, of the pull request's claim) and tests each by running something, not only by comparing.
   - Outside a slice it first gathers context: `gh pr view <n> --comments`, `gh pr view <n> --json closingIssuesReferences`, the repository's guides (`README`, `docs/`), `git log -5 -- <path>` for each changed file, and the callers of each changed function (the Grep tool).
   - For a bug fix it runs the test the build plan names first at that test's commit (`git switch --detach <commit>` from `git log <base>..slice/<goal>/<slice>`), where it must fail, then at the slice's last commit (`git switch --detach slice/<goal>/<slice>`), where it must pass, each with the project's test command alone in its call, under Verified. A missing test, or one that passes before the fix, is a must-fix finding.
   - Second opinion, full level only: gets the diff and the spec only (the done-when, or the pull request's claim); never the explanation, the goal, the build plan, the pack, the focus note or any gathered context. It fills `second-opinion` (`shipit template second-opinion`; if missing, `../../data/templates/second-opinion.md`).
6. Check each review. In a slice, `shipit submit <kind> <file> --goal <goal> --slice <slice> --round <k>` as each review ends (it validates, stores and records the receipt; add `--author` or `--by` as `<model>:<effort>` only when the agent record holds no run of that role, and the receipt then says claimed). Outside a slice, `shipit validate <kind> <file>` (the explanation has no check; in case 3 there is no setup, so go straight to the hand check). If missing: check by hand against the form (`../../data/templates/`) and list "validation" as skipped; a slice has no review without the tool, so stop as **cannot review**.
7. Merge into one `review` (`shipit template review`), then `shipit validate review <file>` (If missing: by hand, as step 6).
   - Reading path, diagrams, Other files and Look here come from the informed review, checked: each link's path is a changed file and its line is in a hunk of `git diff -U0 <base>...<branch> -- <path>`.
   - Duplicate findings become one line that says both found it. The Verified, Inferred and Unverifiable lists are joined (a claim one reviewer verified and the other only inferred counts as verified, naming the command). The outcome is the worse result.
   - At light the merged review is the informed review, and its Teach-back says "none: light level".
   - The review lead never edits a reviewer's claims and never resumes a reviewer: it starts a new `shipit:work-reviewer` and sends the report back to it, or records its own disagreement beside it.
8. Hand over. In a slice the file stays in the drafts folder and the slice lead goes on with `shipit-slice`. Outside a slice the owner gets the file and one `decision-point`.

Anyone who finds that a light slice needs the full review (the lead, the informed reviewer, the maker) raises it with `shipit log <slice> raise --reason <why>`, and the review goes on at full. Nothing lowers it but a setup-only change to `[review]` that the owner merges.

Fix rounds: from round 2 every reviewer of the level is a short review of the fix. It gets only its own report of the round before (`shipit store show` with `--round <k>`) and the fix diff (`git diff <the commit reviewed in that round>..slice/<goal>/<slice>`). One with an open must-fix checks each fix against its finding; one without checks only that the fix adds no must-fix. No reviewer judges the other's finding, and the second opinion stays blind.

Proof levels: a must-fix finding is `shown` or `traced`, as the forms say; the reviewer's rules for a test of its own are in `../../agents/work-reviewer.md`. A finding about a broken convention says whether a check can enforce it; when one can, the fix adds the check. Any other finding is an opinion and never blocks.
## Cases
| Case | How it is told | Agents | Skipped, listed in the review with why |
|---|---|---|---|
| 1. in a slice (called by `shipit-slice`) | a slice branch with a check receipt | one `shipit:work-reviewer` at light; at full `shipit:reader` and `shipit:work-reviewer` twice. Each prompt has the line `shipit-branch: slice/<goal>/<slice>`; each reviewer takes the branch with `git switch --detach slice/<goal>/<slice>` | at light: the reader and the second opinion |
| 2. a ShipIt project, not a slice | `.config/shipit.toml` at HEAD, and no slice branch under review | `shipit:reader`; `shipit:work-reviewer` twice, no `shipit-branch:` line. Each takes a pull request with `git fetch origin pull/<n>/head`, then `git switch --detach FETCH_HEAD` (it fetches itself: `FETCH_HEAD` belongs to one worktree), and a branch with `git switch --detach <branch>` | receipt, rank, coverage |
| 3. outside a ShipIt project | no `.config/shipit.toml` at HEAD | as case 2 | receipt, rank, coverage, validation (check by hand) |
| 4. a plain pull request (called by `shipit`) | a branch `plain/<name>` that touches a risky path (`[review] full_paths`) or a setup file | one `shipit:work-reviewer`, no reader, no `shipit-branch:` line; it takes the branch with `git switch --detach plain/<name>` | no reader, no second opinion, no receipt, no rank, no coverage |

A reviewer starts with `isolation: "worktree"` (the agent gate refuses it otherwise in a ShipIt project: `../../docs/claude-code.md`), at the lead's commit, so the prompt names what it takes: the slice branch (case 1), the pull request number (cases 2 and 3), `plain/<name>` (case 4), else the branch under review.
## Ranks
Every agent start passes the model and effort of its role; role files hold neither. The reader uses `agents.roles.reader`, the informed reviewer (and the reviewer of case 4) `agents.roles.informed_review`, the second opinion `agents.roles.second_opinion`: the default, or the `risky` choice when the slice is risky. Outside a ShipIt project the starting setup (`../../data/packs/model/`) gives each default. `shipit receipt` refuses a reviewer that ranks below its author by model in `agents.order` and allows the same model.
## Reading path
A diff link's `<anchor>` is the first word of the line that `shipit diff-anchor <path>` prints, run alone for each path (If missing: `<path>:<line>`). Off GitHub use `<path>:<line>`.
## Store files
- Draft in `.shipit/td/<name>`, validate there, then `shipit store put <kind> <draft> --goal <goal> [--slice <slice>] [--round <k>]` (`shipit submit` also records the receipt). A store file is never edited: a change is a new version.
- Read with `shipit store show <kind> --goal <goal> [--slice <slice>] [--round <k>] --copy` and the Read tool on the path it prints.
- If `shipit store put` refuses, report its message and stop.
## Claims
Every agent report and every review ends with three lists, each of which may be the single item `none`. **Verified:** checked by running something; each item names the command or test that ran. **Inferred:** reasoned from the code or the docs, not run; the owner must check this list. **Unverifiable:** could not be checked here, and why.
