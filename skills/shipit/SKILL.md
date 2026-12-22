---
name: shipit
description: Use when the owner starts or resumes work with ShipIt, asks what to do next, or asks for model advice. Shows where the project stands and names the skill to run next.
---
# shipit
Shows the owner where the project stands and routes to the skill to run next. The owner or the lead runs it. It points to the [guide](../../docs/guide.md) and the [vocabulary](../../docs/vocab.md) and restates neither.
## Inputs
- Where each goal and slice stands: `shipit status --all`. Its `run:` line for a slice is the next command.
- The setup: `.config/shipit.toml` at HEAD.
- The guide and the vocabulary, as far as the owner's question needs.
## Output
One `decision-point` (Effects), whose Context is the status lines and whose Recommendation is the skill to run and its input.
## Effects
Reads only: `shipit status`, `shipit help`, `shipit doctor`, `git show` and `git grep`. The outcomes **small change** and **a slice was merged** do more. Starts `shipit:model-scout` for model advice. Drafts in `.shipit/td/lead` (made with mkdir -p, with a `.gitignore` of the one line `*`; never ask the owner for a folder).
Run each command alone in its own Bash call, from the folder you started in, in the form this text names: no `;`, `&&`, `|`, `echo` or `$`, and no `cd`, git `-C`, `>`, loop, function or heredoc. Read and search files, also outside the project, with the Read, Grep and Glob tools, never with `cat` or `ls`; where Grep or Glob is missing, use `git grep`, `grep` or `find`.
A background agent's result comes back by itself, but only to the main lead: it waits, never with `sleep`, `tail` or the Monitor tool. A slice lead starts every agent with `run_in_background: false`.
Questions to the owner use the words of the [guide](../../docs/guide.md) and its glossary, and ask only what changes what is built.
A `decision-point` is plain text: the label `[project · slice · phase]`, What, Context, Recommendation and Next (last), within `owner.max_lines` lines, with a ```` ```example ```` block where it helps. It stands on its own, for an owner who has not read the build plan: what is being built, what happens today, what each choice changes; a step, a done-when id or a slice is named only with what it is.
Never: change a project file itself (a plain agent makes a small change), merge a branch (the fast-forward of the local base is not one), or tag.
## Outcomes
- **waiting-for-the-owner**: the decision point is written. Next: the owner picks; the skill it names runs.
- **not a ShipIt project**: HEAD has no `.config/shipit.toml`. Next: the lead asks for adoption as a decision point, as the README says, then offers model advice.
- **model advice ready**: the model advice is written. Next: the owner picks; the lead writes the values into the setup as a setup-only pull request.
- **tool missing**: `shipit` is not on the PATH. Next: the lead follows the install lines of `../../docs/claude-code.md`.
- **a slice was merged**: a slice's pull request was just opened, or `shipit status` shows the slice merged and not logged shipped. Next: the lead runs `shipit wait <slice>` in the background, with no word from the owner; it logs the slice shipped and frees its worktree once the merge lands. A merge found by hand is logged with the `run:` line of `shipit status`. A pull request that is no slice's (adoption, plain) has no `shipit wait`: bring the local base up with `git fetch origin`, `git switch <base>` and `git merge --ff-only origin/<base>`, each alone in its call.
- **small change**: the owner asks for a change that meets no done-when item of any goal (a few lines, a setup value). Next: a plain pull request on `plain/<name>` with no goal, roadmap or build plan (Small change).
- **goal done**: `shipit status` shows every slice and proof step of the goal shipped. Next: the lead runs `shipit complete <goal>` (a dry run) and shows it to the owner in a decision point; the owner runs `shipit complete <goal> --confirm`; with no `gh` it prints the commands, and the lead runs them.
## Steps
1. Run `shipit status --all`. If missing: stop as **tool missing**. If it is not inside a git repository: run `cd <project folder>` alone in its Bash call (the one exception to "no `cd`"), then repeat; ask the owner which project only when the request does not say.
2. Run `git show HEAD:.config/shipit.toml`. No setup: stop as **not a ShipIt project**: write a decision point for adoption (the README, "Adopt ShipIt in a project") that recommends one adoption pull request with the CI job, and offers `shipit init --no-recheck` (no CI job; summaries say checked locally, not rechecked). Add an example block of the first command, then offer model advice (step 5). After each adoption merge, bring the local base up as in **a slice was merged**, then make the next adoption branch from `<base>`.
3. Read `gate.recheck` in that setup. If it is `false`, there is no CI job by choice: never recommend `shipit init --ci-job`. Otherwise run `git grep -l shipit HEAD -- .github/workflows` (GitHub only; on another host look in its CI files). No output means adoption is half done: recommend `shipit init --ci-job` in step 6.
4. Route by the status lines. No goal, or a roadmap not approved: `shipit-roadmap`. A goal shown as `goal <g>: one slice, no roadmap` whose slice has no build plan yet goes there too: its step 3 decides whether one slice meets the goal. A slice to make: `shipit-roadmap`, How slices run. A change to review, a pull request or a branch: `shipit-review`. A change that meets no done-when item of a goal: **small change**. A merged slice or a done goal: the outcomes above.
5. Model advice, when the owner asks and at adoption: start `shipit:model-scout` on the default of `agents.roles.model_scout`, labelled `<goal>·roadmap·model_scout·<model>:<effort>`, with `agents.order`, `agents.roles` and what the owner cares about. It writes plain text with a source link for each choice (`../../agents/model-scout.md`). The outcome is **model advice ready**.
6. Write the answer as a `decision-point`. Keep the example within `owner.example_max_lines`, and a status message within `owner.status_update_max_lines`.
7. For a missing tool tell the owner the `missing tool:` line of `shipit doctor`; never install globally.
## Small change
- The lead starts one `general-purpose` agent with `isolation: "worktree"` on the default of `agents.roles.maker`, with the text of `../../agents/maker.md` at the top of its prompt. Its first command is `git switch -c plain/<name> <base>`; it commits there and runs `shipit check`. Say in the prompt that each call starts in its own worktree, so the two worktree forms of that text do not apply.
- Then the lead frees its worktree (`git worktree list`, `git worktree remove .claude/worktrees/agent-<id>`, `git branch -d worktree-agent-<id>`, each alone in its call).
- One reviewer (`shipit-review`, its plain case) only when the change touches a risky path (`[review] full_paths`) or a setup file (`gate.setup_files` or `.config/shipit.toml`).
- The lead pushes with `git push -u origin plain/<name>`, alone in its call, the branch typed in full, writes the body in `.shipit/td/<name>`, and opens the pull request with `gh pr create --head plain/<name> --title <title> --body-file <file>`. With `gate.recheck` false the body says checked locally, not rechecked. The owner merges.
