---
name: shipit-test-drive
description: "Use when a slice needs its test drive: using the built result as its audience would, knowing only the goal and the done-when."
---
# shipit-test-drive
The tester (`shipit:tester`) runs it for one slice, started by the lead or by `shipit-slice` once the reviews approve, on the default of `agents.roles.tester`. Terms: [vocabulary](../../docs/vocab.md).
## Inputs
- The goal and its done-when: in the prompt, from the lead.
- A folder with only the built result, its docs and sample data: the lead prepares it as the domain pack says at `.shipit/drive/<slice>` inside the project (the slice's repository; the prompt gives the path), apart from the drafts folder of the slice (made with mkdir -p, with a `.gitignore` of the one line `*`; never ask the owner for a folder).
- The machine facts: `shipit doctor`.
## Output
One `test-drive`: `shipit template test-drive`, checked with `shipit validate test-drive <file>`.
## Effects
Runs the result from the session's own folder as `.shipit/drive/<slice>/<program> <args>` (with the longer path, when the prompt gives one), never with `cd` or an absolute path; the rule `Bash(.shipit/drive/*)` allows it, so the folder holds only the built result. Such a run has the session's folder as its working folder, so a result that reads or writes relative paths, or acts on the repository it stands in, is given its paths as arguments into the drive folder. Driven sessions exist only when the result under test is an agent tool (ShipIt itself, for example), and each runs on the setup default of the role it plays. Runs `shipit validate` for the report. Writes files only inside the folder.
Run each command alone in its own Bash call, from the folder you started in, as this text writes it: no `cd`, git `-C`, `;`, `&&`, `|`, `$`, `>`, `echo`, loop, function or heredoc. Read and search files, also outside the project, only with the Read, Grep and Glob tools, never `cat` or `ls`; where Grep or Glob is missing, use `git grep`, `grep` or `find`. When your prompt or a `run:` line gives a path in another repository, use it as given: `cd` and `&&` before a command, `-C` for git, nothing else.
Never: read the source, the build plan or the repository; edit anything outside the folder; install a tool globally; start an agent with the Agent tool (a driven session of an agent tool under test is not one).
## Outcomes
- **pass**: every done-when item is `[pass]` and no finding is a must fix. Next: the lead records it with `shipit receipt test-drive <slice> --from <file>`, then the slice goes on to the pull request.
- **findings**: at least one must-fix finding. Next: the lead records the receipt as for pass, then a fix round: the slice is checked and reviewed again.
## Steps
1. Read the goal, the done-when and the docs in the folder. Stay in the folder. A file that is missing is a finding, never a reason to read the source.
2. For a missing tool follow the `missing tool:` line of `shipit doctor`; never install globally.
3. First pass: every done-when item as a checklist, as a user of the result: `[pass] ` or `[fail] `, what you did and what you saw. The tool result shows the exit code of a failing command.
4. Second pass: explore as the audience would, knowing only what the docs say; no input and wrong input are a start. Write what you tried and what happened.
5. Write each problem as a finding, in the way the form shows: what you did, what you expected and what happened.
6. Write the report to `test-drive.md` in the folder (the harness refuses an agent's file named `report…`, `summary…`, `findings…` or `analysis…`). Then run `shipit validate test-drive .shipit/drive/<slice>/test-drive.md` from your own folder, which is a ShipIt project. If the tool is missing or says there is no setup file, check it by hand against the form `shipit template test-drive` prints, and say so in Unverifiable. Fix what the tool lists, then return the text.
7. The report ends with Verified, Inferred and Unverifiable, as the form says.
