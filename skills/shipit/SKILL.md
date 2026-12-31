---
name: shipit
description: Use when the owner starts or resumes work with ShipIt, asks what to do next, or asks for model advice. Shows where the project stands and names the skill to run next.
---
# shipit
The owner or the lead runs it. Terms: [guide](../../docs/guide.md), [vocabulary](../../docs/vocab.md).
## Inputs
- Where goals and slices stand: `shipit status --all`.
- The setup (`shipit setup`, committed or private), guide and vocabulary as needed.
## Output
One `decision-point` (Effects): its Context is the status lines, its Recommendation the `main lead:` acts, or a skill and its input.
## Effects
Reads only: `shipit status`, `shipit setup`, `shipit help`, `shipit doctor`, `git show` and `git grep`. The outcomes **small change** and **a slice was merged** do more. Starts `shipit:model-scout` and `shipit:scout`. It reads no source file: for a fact it searches the exact lines or reads a scout's report. Drafts in `.shipit/td/lead` (mkdir -p, with a `.gitignore` of the line `*`; never ask the owner for a folder).
Run each command alone in its own Bash call, from the folder you started in, as this text writes it: no `cd`, git `-C`, `;`, `&&`, `|`, `$`, `>`, `echo`, loop, function or heredoc. Read and search files, also outside the project, only with the Read, Grep and Glob tools, never `cat` or `ls`; where Grep or Glob is missing, use `git grep`, `grep` or `find`. When your prompt or a `run:` line gives a path in another repository, use it as given: `cd` and `&&` before a command, `-C` for git, nothing else.
A background agent's result comes back by itself: wait for it, never with `sleep`, `tail` or the Monitor tool. A slice lead starts every agent with `run_in_background: false`.
Questions to the owner use the words of the [guide](../../docs/guide.md) and its glossary, and ask only what changes what is built.
A `decision-point` is plain text, at most `owner.max_lines` lines: the label `[project · slice · phase]`, What, Context, Recommendation and Next (last), with a ```` ```example ```` block where it helps. It stands on its own, for an owner who has not read the build plan: what is being built, what happens today, what each choice changes; a step, a done-when id or a slice is named only with what it is.
When `shipit init --private` says ShipIt was stopped here, the owner picks in a decision point: restore the notes, or delete them. Run `shipit deinit --confirm` or `--delete` only after the owner saw its dry run and said yes.
With a private setup, a setup-only change is a draft of `shipit store show setup --copy`, put with `shipit store put setup <draft>` once the owner approves it in chat; it is recorded, not merged.
Never: change a project file itself (a plain agent makes a small change), merge a branch (the fast-forward of the local base is not one), or tag.
## Outcomes
- **waiting-for-the-owner**: the decision point is written. Next: the owner picks; the act or skill it names runs.
- **not a ShipIt project**: `shipit setup` exits 2 with `no setup file` and names no setup committed elsewhere; when it names one, do what it says, not the adoption. Next: the adoption decision point of step 2.
- **model advice ready**: the advice is written. Next: the owner picks; the lead writes the values in a setup-only change.
- **tool missing**: `shipit` is not on the PATH. Next: the install lines of `../../docs/claude-code.md`.
- **a slice was merged**: a pull request was opened or merged. Next: for a slice, its `main lead:` act, with no word from the owner. Any other pull request (adoption, plain) has no `shipit wait`: bring the local base up with `git fetch origin`, `git switch <base>` and `git merge --ff-only origin/<base>`.
- **small change**: the owner asks for a change that meets no done-when item of any goal. Next: a plain pull request (Small change).
- **goal done**: `shipit status` says the goal is shipped. Next: the lead shows the dry run of `shipit complete <goal>` to the owner in a decision point; the owner runs it with `--confirm`; with no `gh` it prints the commands for the lead to run. With a private setup it prints the known issues, whole in its dry run, instead of opening them.
   - Over several repositories both runs of `shipit complete` are from the parent folder: the dry run has a part for each repository, `--confirm` opens one pull request in each, the owner merges them all, and a run that stopped is run again and goes on. Use a command it prints for a repository as printed, each from the parent folder: a printed `cd` leaves the shell in that repository.
## Steps
1. Run `shipit status --all`. If missing: stop as **tool missing**. It lists each open goal of another repository with its `cd` line. Outside a ShipIt repository with no listed goal fitting, run `cd <project folder>` alone and repeat; ask which project only when the request does not say.
   - No `cd` for a goal over several repositories, nor for a goal in one when your folder is in no repository: stay, give each command `--goal <goal>`, and name the slice in each agent's label or `shipit-branch:` line. There the prompt of an agent that has no goal holds the line `shipit-repo: <path>`, its repository.
   - From inside another repository, a goal in one repository needs its `cd` line, run alone (with `cd <project folder>` the one exception to "no `cd`"); then repeat. A plain pull request from outside its repository needs the `cd` too.
2. Run `shipit setup`. No setup: stop as **not a ShipIt project**, with a decision point for adoption (`../../docs/adopt.md`) that recommends one adoption pull request with the CI job, and offers `shipit init --no-recheck` (no CI job; checked locally, not rechecked) or `shipit init --private`. Add an example block of the first command, then offer model advice (step 5). After each adoption merge, bring the local base up as in **a slice was merged**, then make the next adoption branch from `<base>`. Move a private setup as [Try ShipIt privately](../../docs/adopt.md#try-shipit-privately) says, each step after the owner's yes.
3. If `gate.recheck` in that setup is `false` (no CI job by choice), never recommend `shipit init --ci-job`. Otherwise run `git grep -l shipit HEAD -- .github/workflows` (GitHub only; elsewhere look in its CI files). No output means adoption is half done: recommend `shipit init --ci-job`.
4. Recommend the `main lead:` acts, after the final message of any slice lead, and do them once the owner says yes; those of **a slice was merged**, a slice lead's **next phase** and questions, at once, but a question of a build plan before the first start waits for `shipit-roadmap` step 9. The acts for a roadmap, a slice lead or its question are in `shipit-roadmap`. A change to review, a pull request or a branch: `shipit-review`.
5. Model advice, when the owner asks and at adoption: start `shipit:model-scout` on the default of `agents.roles.model_scout`, labelled `<goal>·roadmap·model_scout·<model>:<effort>`, with `agents.order`, `agents.roles` and what the owner cares about.
6. Keep the example of a decision point within `owner.example_max_lines`, and a status message within `owner.status_update_max_lines`.
7. For a missing tool tell the owner the `missing tool:` line of `shipit doctor`; never install globally.
## Small change
- The lead starts one `general-purpose` agent with `isolation: "worktree"` on the default of `agents.roles.maker`, with `../../agents/maker.md` pasted at the top of its prompt. Its first command is `git switch -c plain/<name> <base>`; it commits there and runs `shipit check`. Tell it each call starts in its own worktree, so the two worktree forms do not apply.
- The lead frees its worktree (`git worktree list`, `git worktree remove .claude/worktrees/agent-<id>`, `git branch -d worktree-agent-<id>`).
- One reviewer (`shipit-review`, its plain case) only when the change touches a risky path (`[review] full_paths`) or a setup file (`gate.setup_files` or `.config/shipit.toml`).
- The lead pushes with `git push -u origin plain/<name>`, the branch typed in full, writes the body in `.shipit/td/<name>`, and opens it with `gh pr create --head plain/<name> --title <title> --body-file <file>`. With `gate.recheck` false the body says checked locally, not rechecked. The owner merges.
