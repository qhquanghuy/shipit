---
name: shipit
description: Use when the owner starts or resumes work with ShipIt, asks what to do next, or asks for model advice. Shows where the project stands and names the skill to run next.
---
# shipit
Shows the owner where the project stands and routes to the skill to run next. The owner or the lead runs it. It explains by pointing to the [guide](../../docs/guide.md) and the [vocabulary](../../docs/vocab.md), and restates neither.
## Inputs
- Where each goal and slice stands: `shipit status --all`.
- The setup: `.config/shipit.toml` at HEAD.
- The guide and the vocabulary, read only as far as the owner's question needs.
## Output
One `decision-point`: `shipit template decision-point`. What: what can happen next. Context: the status lines. Recommendation: the skill to run and its input.
## Effects
Reads only: `shipit status`, `shipit help`, `shipit doctor`, `git show` and `git grep`. Starts `shipit:model-scout` for model advice. Drafts its own decision point, or the model advice, in a drafts folder that it makes itself with `mkdir -p .shipit/td/lead` and the one line `*` in its `.gitignore`, so that git ignores it (it never asks the owner for one), to validate it there.
Questions to the owner use the words of the [guide](../../docs/guide.md) and its glossary, and ask only what changes what is built.
Never: change a project file.
## Outcomes
- **waiting-for-the-owner**: the decision point is written and valid. Next: the owner picks; the skill it names runs.
- **not a ShipIt project**: HEAD has no `.config/shipit.toml`. Next: the lead asks for adoption as a decision point, as the README says, then offers model advice.
- **model advice ready**: the model advice is written and valid. Next: the owner picks; the lead writes the values into the setup as a setup-only pull request.
- **tool missing**: `shipit` is not on the PATH. Next: the lead follows the install lines of `../../docs/claude-code.md`.
- **a slice was merged**: the owner says a slice is merged, or its branch is in the base. Next: the lead runs `shipit log <slice> shipped --merge <commit>`.
- **goal done**: `shipit status` shows every slice and proof step of the goal shipped. Next: the owner runs `shipit complete <goal>` (it lists what it keeps and deletes; `--confirm` is the owner's yes).
## Steps
1. Run `shipit status --all` alone in its Bash call. If missing: stop as **tool missing**.
2. Check the setup is there: run `git show HEAD:.config/shipit.toml`. If it is not, stop as **not a ShipIt project**: write a `decision-point` for adoption (the README, "Adopt ShipIt in a project"), offering both ways and recommending the first: with the CI job, three pull requests in order (the permission list, the setup, the CI job); with `shipit init --no-recheck`, two (the permission list, the setup), and every pull request summary then says checked locally, not rechecked. Add a ```` ```example ```` block of the first command, then offer model advice (step 5).
3. Read `gate.recheck` in the setup shown in step 2. If it is `false`, there is no CI job by choice: this step ends (adoption is whole; do not recommend `shipit init --ci-job`). Otherwise check that adoption is whole: run `git grep -l shipit HEAD -- .github/workflows`. This check knows only GitHub's `.github/workflows`: on another host, look for the job in that host's CI files yourself. No output means there is no CI job, so adoption is half done (pull request 3 of the README: the CI job alone). Say so, and recommend `shipit init --ci-job` as the next step in your answer (step 6).
4. Route by the status lines. Each names the next step. No goal, or a roadmap not approved: `shipit-roadmap`. A slice to make, from its build plan to its pull request: `shipit-slice`. A change to review, a pull request or a branch: `shipit-review`. The test drive runs inside `shipit-slice`; `shipit-test-drive` is the tester's skill. A merged slice or a done goal: the outcomes above.
5. Model advice, when the owner asks and at adoption: start `shipit:model-scout` on the default of `agents.roles.model_scout`, labelled `<goal>·roadmap·model_scout·<model>:<effort>`, with `agents.order` and `agents.roles` and what the owner cares about. It fills `model-advice` (`shipit template model-advice`) with a source link for each choice and ends its report with Verified, Inferred and Unverifiable. Check it with `shipit validate model-advice <file>`. If missing: check it by hand against the form that `shipit template model-advice` prints. The owner picks; the lead writes the values into the setup as a setup-only pull request, where `shipit receipt` then checks the ranks. The tool never goes online.
6. Write the answer as a `decision-point` with the label `[project · slice · phase]` and a ```` ```example ```` block where it helps the owner decide (a command, a sample status line); check it with `shipit validate decision-point <file>`. Keep it within `owner.max_lines`, the example within `owner.example_max_lines`. For a status message to the owner, stay within `owner.status_update_max_lines`.
7. Use what the machine has. If a tool is missing, tell the owner the recipe of the machine notes (`shipit doctor` shows it); never install globally.
