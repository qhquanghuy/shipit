---
name: shipit-review
description: "Use when any change needs a review: a pull request, a branch or a slice. In a slice the review level decides (light or full); outside a slice it runs the full review. The result is one merged review."
argument-hint: "[pr number, PR address or branch] [base] [focus: what to look at]"
---
# shipit-review
Reviews one change and merges the result into one `review`. The owner, the lead or `shipit-slice` starts it, in a ShipIt project or not. Terms: [vocabulary](../../docs/vocab.md).

In a slice the slice lead runs this skill: "the lead" here is the slice lead, and a step that asks the owner ends it as **blocked**.
## Inputs
- The change (a pull request number or address, or a branch and its base, by default the setup's) and its claim (the pull request's title and body, or the commit messages).
- The owner's focus note: an argument that begins with `focus:`. Only the informed reviewer gets it.
- The goal, the done-when and the build plan, from the store, when there are any (Store files).
- In a slice with `stands_on` in `shipit status --json`, `<base>` is its `commit`, in every git command and in the prompt of each reviewer, reader and tester: a reviewer's worktree cannot see it.
## Output
One merged `review`: `shipit template review`, checked with `shipit validate review <file>`.
## Effects
Reads git and gh. Every reviewer is `shipit:work-reviewer` in a worktree of its own (step 6 frees it). Writes every output in `.shipit/td/<slice>` (made with mkdir -p, with a `.gitignore` of the one line `*`; never ask the owner for a folder); in a slice only, puts them into the store and records the receipts (the explanation stays in the drafts folder).
Run each command alone in its own Bash call, from the folder you started in, as this text writes it: no `cd`, git `-C`, `;`, `&&`, `|`, `$`, `>`, `echo`, loop, function or heredoc. Read and search files, also outside the project, only with the Read, Grep and Glob tools, never `cat` or `ls`; where Grep or Glob is missing, use `git grep`, `grep` or `find`. When your prompt or a `run:` line gives a path in another repository, use it as given: `cd` and `&&` before a command, `-C` for git, nothing else.
A background agent's result comes back by itself: wait for it, never with `sleep`, `tail` or the Monitor tool. A slice lead starts every agent with `run_in_background: false`.
Questions to the owner use the words of the [guide](../../docs/guide.md) and its glossary, and ask only what changes what is built.
A `decision-point` is plain text, at most `owner.max_lines` lines: the label `[project · slice · phase]`, What, Context, Recommendation and Next (last), with a ```` ```example ```` block where it helps. It stands on its own, for an owner who has not read the build plan: what is being built, what happens today, what each choice changes; a step, a done-when id or a slice is named only with what it is.
Never: edit code, push, merge, or review the work itself as the lead. Post to the pull request only when the owner says yes.
## Outcomes
- **approve**: every review of the level approves. Next: the owner decides whether to ship; in a slice `shipit-slice` goes on to the test drive if the roadmap marks one, then the pull request.
- **approve-after-fixes**: a must-fix finding is left. Next: a fix round, then review again (in a slice at most `agents.max_fix_rounds`; then `shipit-slice`, fix rounds used up).
- **rework**: the change cannot ship as it is. Next: the owner picks a new build plan or a new slice. In a slice the slice lead ends as **blocked**, and the main lead starts what the owner picks.
- **cannot review**: there is no diff, or the review gate denies a reviewer in a slice. Next: the lead runs `shipit check` on the slice branch, then asks for the review again.
## Steps
1. Find the change and its claim: `gh pr view <n>` and `gh pr diff <n>` for a pull request (no gh: `git fetch origin pull/<n>/head` and git alone); `git diff <base>...<branch>` and `git log <base>..<branch>` for a branch.
2. Pick the case (Cases) and the ranks (Ranks). In a slice, read `review.level` (light or full) from `shipit status --json --goal <goal>`. If missing: full.
3. Changed tests: list every test file the change edits or removes (`git diff --name-status <base>...<branch>`) and every test or assertion the diff removes or loosens. The list goes to the informed reviewer, whose Look here opens with it.
4. Full level only (cases 2 and 3 are always full): start `shipit:reader` on the diff only, for its teach-back explanation in plain text. Tell it to name lines of the changed files (`path:line`), not lines of the diff, and to return the whole explanation.
5. Start the `shipit:work-reviewer` agents in one message, each with `isolation: "worktree"`: the informed reviewer and, at full, the second opinion. Each writes its form to a file in its worktree and answers with that file's absolute path, the outcome, and one line per must-fix finding and question. Read the form there; never retype it. Only when its message is the whole form (it could not write the file), write that into the drafts folder and use that file.
   - Outside the slice's repository start each `shipit:work-reviewer` without isolation. Its prompt gives a new path below that repository, `.claude/worktrees/review/<goal>/<slice>/<name>` (`r1-informed`, for example), and the agent gate makes the worktree there, at the checked commit. Free it (step 6) with git's `-C` and the repository: `worktree remove <whole path> --force`; it has no branch. After a start that failed free it too, or take a new name.
   - Informed reviewer: gets the diff, the claim, the goal and build plan when any, the reader's explanation at full, the changed-tests list and the focus note. It fills `informed-review` (`shipit template informed-review`; if missing, `../../data/templates/informed-review.md`). It tests each key claim of the build plan, or of the pull request, by running something, not only by comparing.
   - Outside a slice it first gathers context: `gh pr view <n> --comments`, `gh pr view <n> --json closingIssuesReferences`, the repository's guides (`README`, `docs/`), `git log -5 -- <path>` for each changed file, and the callers of each changed function (the Grep tool).
   - For a bug fix it runs the test the build plan names first at that test's commit (`git switch --detach <commit>` from `git log <base>..slice/<goal>/<slice>`), where it must fail, then at the slice's last commit (`git switch --detach slice/<goal>/<slice>`), where it must pass, each under Verified. A missing test, or one that passes before the fix, is a must-fix finding. A reviewer outside the slice's repository makes both switches in its own worktree, with git's `-C` and its path.
   - Second opinion, full level only: gets the diff and the spec only (the done-when, or the pull request's claim); never the explanation, the goal, the build plan, the pack, the focus note or any gathered context. It fills `second-opinion` (`shipit template second-opinion`; if missing, `../../data/templates/second-opinion.md`).
6. Check each review, on the reviewer's file. In a slice, `shipit submit <kind> <file> --goal <goal> --slice <slice> --round <k>` as each review ends (add `--author` or `--by` as `<model>:<effort>` only when the agent record holds no run of that role; the receipt then says claimed). Outside a slice, `shipit validate <kind> <file>` (the explanation has no check). If missing: check by hand against the form (`../../data/templates/`) and list "validation" as skipped, as always in case 3, which has no setup; a slice has no review without the tool, so stop as **cannot review**.
   - Free a reviewer's worktree only after its form is stored. Outside a slice, which has no store, free it after the last round (Reading path): the form is kept only there. One that gave no form is freed when it has ended. If a form file is gone, start a new `shipit:work-reviewer`.
   - To free it: `git worktree list`, then `git worktree remove .claude/worktrees/agent-<id> --force` (the path before `--force`: the reviewer may leave files) and `git branch -d worktree-agent-<id>`.
7. Merge into one `review` (`shipit template review`), then `shipit validate review <file>` (If missing: by hand, as step 6).
   - After the last round start the path `shipit:reader` (Reading path, below). Reading path, diagrams and Other files come from it, Look here from the informed review. Check each link: its path is a changed file and its line is in a hunk of `git diff -U0 <base>...<branch> -- <path>`. A wrong link or a missing diagram: start the `shipit:reader` again with the problem.
   - The Verified, Inferred and Unverifiable lists are joined (a claim one reviewer verified and the other only inferred counts as verified, naming the command). The outcome is the worse result.
   - At light the merged review is the informed review plus the path, and its Teach-back is the one item `[unclear] no reader: light level`.
   - The review lead never edits a reviewer's claims and never resumes a reviewer: it starts a new `shipit:work-reviewer` and sends the report back to it, or records its own disagreement beside it.
8. Hand over. In a slice the file stays in the drafts folder and the slice lead goes on with `shipit-slice`. Outside a slice the owner gets the file and one `decision-point`.

Anyone who finds that a light slice needs the full review (the lead, the informed reviewer, the maker) raises it with `shipit log <slice> raise --reason <why>`, and the review goes on at full. Nothing lowers it but a setup-only change to `[review]` that the owner approves.

Fix rounds: from round 2 every reviewer of the level is a short review of the fix. It gets only its own report of the round before (`shipit store show` with `--round <k>`; outside a slice, its form file) and the fix diff (`git diff <the commit reviewed in that round>..slice/<goal>/<slice>`). One with an open must-fix checks each fix against its finding; one without checks only that the fix adds no must-fix. No reviewer judges the other's finding, and the second opinion stays blind.

## Cases
| Case | How it is told | Agents | Skipped, listed in the review with why |
|---|---|---|---|
| 1. in a slice (called by `shipit-slice`) | a slice branch with a check receipt | one `shipit:work-reviewer` at light; at full `shipit:reader` and `shipit:work-reviewer` twice. Each prompt has the line `shipit-branch: slice/<goal>/<slice>` | at light: the teach-back reader and the second opinion |
| 2. a ShipIt project, not a slice | `shipit setup` prints the setup, and no slice branch under review | `shipit:reader`; `shipit:work-reviewer` twice, no `shipit-branch:` line | receipt, rank, coverage |
| 3. outside a ShipIt project | `shipit setup` exits 2 with `no setup file` and names no setup committed elsewhere (when it names one, do what it says first) | as case 2 | receipt, rank, coverage, validation (check by hand) |
| 4. a plain pull request (called by `shipit`) | a branch `plain/<name>` that touches a risky path (`[review] full_paths`) or a setup file | one `shipit:work-reviewer`, no `shipit-branch:` line | the teach-back reader, the second opinion, receipt, rank, coverage |

A reviewer starts at the lead's commit and takes the change itself (one with a path from step 5 has it already), so its prompt names it: the slice branch (case 1), the pull request number (cases 2 and 3), `plain/<name>` (case 4), else the branch under review.
## Ranks
Every agent start passes the model and effort of its role. The reader uses `agents.roles.reader`, the informed reviewer (and the reviewer of case 4) `agents.roles.informed_review`, the second opinion `agents.roles.second_opinion`: the default, or the `risky` choice when the slice is risky; for the reader the lead takes the default when the risky choice would not rank below the slice's maker. Outside a ShipIt project the starting setup (`../../data/packs/model/`) gives each default. A reviewer never ranks below its author by model in `agents.order`; the same model is allowed.
## Reading path
Written after the last round: when every review of the level approves, or no fix round is left (used up, or outside a slice the owner wants none). A fix after it: write it again. In every case one more `shipit:reader` run on the whole diff writes only Reading path (with its flows and Mermaid diagrams) and Other files, by the rules of `shipit template review` (if missing, `../../data/templates/review.md`); give it the diff and the link rule below, and tell it to name lines of the changed files, not of the diff. In a slice with a test drive, start it in one message with the tester. Until then both parts of the merged review are `none`; store the last round's review with the path in.

A diff link's `<anchor>` is the first word of the line that `shipit diff-anchor <path>` prints, run alone for each path (If missing: `<path>:<line>`). Off GitHub use `<path>:<line>`.
## Store files
- Draft in `.shipit/td/<name>`, validate there, then `shipit store put <kind> <draft> --goal <goal> [--slice <slice>] [--round <k>]` (`shipit submit` also records the receipt). A store file is never edited: a change is a new version.
- Read with `shipit store show <kind> --goal <goal> [--slice <slice>] [--round <k>] --copy` and the Read tool on the path it prints.
- If `shipit store put` refuses, report its message and stop.
## Claims
Every agent report and every review ends with three lists, each may be the single item `none` (a reviewer's are in its form, not in its short message): **Verified**, what was run, naming the command or test; **Inferred**, reasoned and not run, for the owner to check; **Unverifiable**, what could not be checked here, and why.
