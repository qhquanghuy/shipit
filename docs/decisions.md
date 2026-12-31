# Decisions

Why ShipIt is the way it is. One entry per decision: what, why, and what it replaced or ruled out.
Newest decisions win; when one is reversed, edit its entry instead of adding a contradiction.
Terms: see [vocab.md](vocab.md).
An entry marked (lead's call) is a decision the owner has not ruled on; an unmarked entry is the owner's. Ask the owner before changing an unmarked entry.

## Enforcement

- **ShipIt enforces only what keeps the proof honest; the rest is advice.**
  Asking the owner too much makes small changes heavy. ShipIt keeps the proof and drops the ceremony.
  - Replaced: the ship gate that read shell commands, and the author-rule hooks. The ship gate guessed from the
    text of a command whether it shipped, and its own docs said it was not security.
- **Only the owner ships: by merging the pull request, or by saying yes to a named tag.**
  An agent that can ship is a failure of ShipIt, and a tag counts as shipping like a merge. Branch protection with
  the required check proves only that the check ran. A required approving review with admin bypass off stops an
  agent's merge, but not a tag or a release; an agent token without merge, release or tag rights stops each of them
  for the commands that run on it. Deny rules in the settings are optional, a guardrail and not a guard. The full
  list is in [claude-code.md](claude-code.md#merging-pushing-and-tags).
  - Replaced: the ship gate's questions on a merge, a push to the base branch and a tag.
  - Ruled out: a separate login for agents, which cannot merge or tag, as a requirement. It stays optional hardening.
- **The repository of the goal judges the start of an agent, except that a goal in one repository, started from inside another repository, is still judged by that folder.**
  A goal over several repositories has no folder of its own, and a session with a goal in one repository must behave as before.
  - Ruled out: the goal's repository from every folder (the first design), because it changes a goal in one repository; the session's folder for a goal over several.
- **A rule a tool can enforce lives in the tool, not in prose.**
  Rules that live only in instructions get skipped. Rules a tool enforces do not.
  - Ruled out: long instruction files that agents skim.
- **ShipIt guards no install: `shipit doctor` prints one line, to use what the project provides and never install globally, and the permission list decides what runs.**
  A hook that guards the machine does not serve the proof, and it could refuse only a command it could read; the permission list stops any install the owner has not allowed.
  - Replaced: a hook on every shell call that refused a global install it could read and warned about one it could not, and a notes file on each machine that set its list and recipe.
- **Every command a role file or a skill names is in the one form the permission list accepts: one command per call, with no chain, pipe, variable, `cd`, redirect, heredoc or loop; the review's link hash is printed by `shipit diff-anchor`, so nothing asks; a test scans the texts for any other form.** (lead's call)
  The one exception is `cd <project folder>`, alone, in the `shipit` skill: a session started in a parent folder goes to the project first.
  A headless run refuses any part of a command the permission list does not hold, and an interactive one asks the owner. An agent writes a command in the form its text shows, so the form is fixed in the text and held by a test.
  - Ruled out: a hook that refuses a command for its form; ShipIt refuses no command only for its form.
  - Ruled out: a broader permission list, such as `Bash(*)`, that accepts any form.
- **Security against an agent that forges receipts on purpose is not a goal; the logbook and the coverage record are guardrails, and the CI recheck is the gate.**
  A receipt is an honest note, not proof, which is why the recheck and the owner come after it.
  - Ruled out: telling the owner's session from an agent's. A `!` command has the same file descriptors and
    environment as an agent's Bash call, so nothing tells them apart.
- **The agent gate decides only where an agent starts: a work reviewer in a worktree of its own, a maker never from the main working copy; ShipIt does not check where a started agent writes.**
  Where an agent starts is one fact the gate sees at the start. Reading every word of a started agent's commands grew with each review round (redirects, `git -C`, links, `CDPATH`) and was never complete. A started agent can still write outside its worktree; the permission list is the only check on where a call writes, and docs/claude-code.md names the gap.
  - Replaced: a command guard hook that read every word of a started agent's commands, and a scratch worktree that a reviewer or the lead made by hand.
  - Ruled out: an OS sandbox in ShipIt. ShipIt guards the proof, not the working copy; confining an agent is the harness's job.

## Checks

- **A slice cannot change its own checks: a file a check reads is a setup file, and a setup change ships alone; the owner approves it by merging.**
  A config file that a check reads, such as a lint or scan setting, could weaken the check from inside a slice. The base
  branch's list of setup files is the one that applies.
  - Ruled out: an environment override. The change would not show in the diff the owner reads.
- **Agents may prepare setup-only changes.**
  The owner still decides, because the owner approves by merging. A change that mixes setup and code stays refused.
  - Replaced: setup changes by the owner only.
- **`Cargo.toml` is not a setup file in ShipIt's own setup.**
  It holds the lint levels, and it also chooses the build script, so leaving it out is a known gap. The owner chose that gap.
  - Ruled out: listing it. Every dependency change would become a setup change.
- **The CI recheck is a setup choice; without it every pull request says "checked locally, not rechecked".**
  The owner sees the strength of the proof before merging.
  - Replaced: adoption that required the CI job.
- **`shipit recheck` never reads the user folder, not even for the "hooks not loaded" notice.**
  The recheck judges the change where the maker has no control. CI has no user folder, so nothing in one may change what a recheck says or decides.
  - Ruled out: the notice on a recheck.

## Proof

- **A done-when item counts only when a named test, a proof step, a test drive or a known issue confirms it.**
  A known issue confirms an item without proving it, and the status line says the item is not proven.
  - Ruled out: "ready to ship" with an unproven item.
- **Coverage is a committed map from each done-when item to named tests, with the goal's line as its text; ids are never renumbered.**
  The ids stay out of the test code, and the map works with any test runner. New items take new numbers, and a removed item stays retired.
  - Ruled out: done-when tags inside test code.
- **A bug fix starts with a test that reproduces the bug, committed failing before the fix.**
  The test fails before the fix and passes after it, so the fix is what cured the bug.
  - Ruled out: a fix with its test added after.
- **A named test must fail before its code: `shipit check` runs each test of the slice's map at the commit that added it, and refuses one that passes there or does not fail.**
  Red means the test compiles, runs and fails; a build error is not red. The commit that added a test is the first commit of the slice that raises how often its name (the part after its last `::`) occurs as a whole word in the files outside `.shipit/coverage/`; a name that the commit the slice started from holds, or that a merge of the base brings, and that no other commit of the slice raises is an older test and is not run again; a merge commit never adds a test; a name no file writes (a generated name) cannot get a receipt, and a renamed test is a new name. The limit: a commit that only mentions a test's name, or adds a longer test name that holds it, is read as the commit that added the test, a test written together with its code inside the merge commit of the base is read as older, and a bats test whose source escapes a quote in its name is never found, so it gets no receipt until it is renamed. The run is the command of each coverage line, in a copy of the commit inside the git folder, removed after the run, and a copy a stopped check left is removed by the next run; its output is read for the failed lines of libtest, nextest and TAP, with no Nix log prefix read away. `shipit recheck` (CI) does not run it and writes no check receipt, so a local recheck cannot give a receipt for a test never seen red: red, then green is a guardrail of the local `shipit check`, like every receipt, and CI does not repeat it. In ShipIt's own setup bats runs only when `cargo test` passes, so a commit that adds a bats test must have passing Rust tests; clippy runs only at the tip, so a stub's unused parameters start with `_` and an item nothing calls yet carries `#[cfg_attr(not(test), expect(dead_code, reason = "..."))]` until the commit that calls it. A test committed with its code is repaired before the push by committing again in order (a soft reset to the merge base, then the tests with their stubs, then the code); after the push, with no forced push, by renaming the test and committing it failing with the code under test stubbed again, then the code.
  - Ruled out: a scratch worktree for the run, which `shipit status` would list and docs/vocab.md says ShipIt does not make. The copy sits inside the main working copy, so a tool that reads parent folders (a cargo config, a toolchain file) can see the working copy's files.
  - Ruled out: the runs in CI, where each pull request of a later slice would pay, in each job, a cold build and a run of the test command for each commit that added a named test.
  - Ruled out for now: a record of the runs in the store, so each `shipit check` runs them again.
- **A test drive has its own folder inside the project, `.shipit/drive/<slice>`, apart from the drafts folder, and the tester runs the result there as `.shipit/drive/<slice>/<program>`.** (lead's call)
  A folder inside the project is one the session may read, write and run commands in with no `--add-dir`, and one rule of the permission list allows the run. Apart from the drafts, the tester sees only the built result, its docs and sample data, never the build plan.
  - Replaced: a folder under /tmp, outside the project, which needs `--add-dir` and rules of its own.
  - Ruled out: a test drive inside the drafts folder, where the tester would see the build plan.

## Reviews

- **Rank is by model only, in the setup's order; effort is not part of rank.**
  A reviewer on the same model as the author is the same rank at any effort, and effort has no cap. The old rank rules judged
  strings that the lead types, and the lead cannot even know its own effort.
  - Replaced: tiers with stand-ins, an effort cap, and effort counting in rank.
- **A review by a model of another vendor that the setup names counts as independent.**
  The setup lists the other vendor's models by name.
  - Ruled out: counting any model outside the order as another vendor's. A misspelt name would pass as independent.
- **A review that ranks below its author is refused; the same rank is allowed as blind and the pull request says so.**
  A same-rank review is weaker than one ranked above it, so the pull request shows it.
  - Replaced: a reviewer one tier above the maker.
  - Ruled out: "blind" on a same-rank informed review. It knows the goal, so it is not blind.
- **A role lists its models lowest first; preference lives only in its default and its risky choice, which names one of the role's models.**
  The setup check refuses another order, and the list is every model the role may run on.
  - Replaced: role lists in preference order, and a risky choice that need not be one of the role's models.
- **Risky decides only the review level and the reviewer's model, never the maker's.**
  A risky opus maker would have needed a fable review by rank. The maker is raised only on evidence.
  - Replaced: a risky opus maker.
- **One rule sets the review level from the diff; anyone may raise it to full with a reason; only the base branch's setup lowers it.**
  The same diff gets the same level, and a slice cannot lower the level it is judged by.
  - Ruled out: a level picked by hand.
- **The second opinion stays on one model, so a full review runs two models.**
  The informed review runs on its risky choice and the second opinion on its default, two different models.
  - Ruled out: a risky choice for the second opinion.
- **A finding carries a proof level: shown and traced block, an opinion never starts a fix round alone; a disputed trace goes to the owner.**
  Shown is a failing test or command. Traced is steps with file and line, and the maker checks the steps. An opinion is neither.
  - Ruled out: every finding blocking by its label alone.
- **Fix rounds are limited (two by default), also those of the build plan, counted apart; past the limit the reviewer who raised each open must-fix says whether it may wait as a known issue, with a reason; a no goes to the owner.**
  Nothing is hidden: each open must-fix becomes a known issue with a reason, or a decision point. The reviewer knows its finding, and the lead runs on a cheaper model. The limit is `agents.max_fix_rounds`. A build plan with only waiting must-fix findings is approved after fixes and they become known issues; the build plan review takes no no-wait, so a finding that may not wait is a decision point, and so is a question or a rework.
  - Ruled out: review rounds without end.
  - Replaced: a ruling by the lead past the limit.
- **From round 2 each reviewer gets only its own earlier report and the fix diff; the second opinion stays blind.**
  A review receipt is keyed by the change, so a fix is a new version and each reviewer owes a receipt for it; a short review of the fix costs less, and `shipit check` still runs every test.
  - Ruled out: a full review every round; a reviewer judging the other's finding; a receipt on a version no reviewer saw.

- **A work reviewer writes its form once, to a file that the lead submits; the reading path is written after the last round, by a reader run.**
  A second copy of the form as the final message cost 40 seconds to 2 minutes each time. The path describes code that a fix round changes, and the owner reads only the merged one. A later fix means a new path.
  - Replaced: the reviewer's whole form as its final message; the reading path in every informed review.

## Models

- **The maker starts on the model and effort the review of the build plan advises, else on its role's default; it is raised after that only on evidence (two failed checks or one shown must-fix): effort first, then the next model.**
  The advice comes with a reason, and the lead follows it or says why not. Without advice the role's default holds.
  - Ruled out: raising the maker one step on the last fix round.
- **The owner may name a model for one run; it is recorded and shown, and a review below its author is still refused.**
  The lead logs the choice before the run starts, the start check allows it for that run, and the pull request shows it.
  - Ruled out: a model outside the role's list that passes unseen.
- **A model in the general part of `user.toml` that the project does not know is skipped with a notice and the team's setting is used; in the project's own part it is refused.**
  This is an exception to the general part winning over the team's setting. `shipit setup` prints the notice.
  - Ruled out: refusing it from the general part too.
  - Ruled out: accepting it as another vendor's model.
- **The setup is the authority for the model order and each role's models; the starting setup only gives the starting values.**
  Model names appear only in the starting setup (`data/packs/model/`) and in a project's setup file.
  - Ruled out: models chosen in a skill or by the session. An agent start that named no model inherited the session's model.

## Owner

- **The owner's moments are a decision point, verifying, an optional code review, and the merge or the release; nothing else asks the owner.**
  The owner keeps three jobs: critical decisions, final verification, and code review, which is wanted and not mandatory.
  - Ruled out: tool questions for anything else. They ask the owner too much.
- **Every question to the owner is a decision point: a label, What, Context, Recommendation and Next; an example block does not count toward the short limit.**
  The owner may be working on several things at once and may not be a native English speaker. A concrete example helps the owner decide.
  - Ruled out: questions that rely on earlier messages.
- **A question stands on its own: it says what is being built, what happens today and what each choice changes, and names a build-plan step or a done-when id only with what it is.**
  The owner does not read build plans, so a question about "step 3" could not be answered without asking back.
  - Ruled out: the main lead explaining a slice lead's question in its own words. It has not read the build plan and would guess.
- **The main lead starts one slice lead for each slice of a wave, after the build plans are written, and a new one takes the slice over before the first maker and before each fix round's maker. Each ends with one short message. A single slice is a wave of one.**
  A slice lead reads its whole history again at each call. Measured on 22 slice leads of this project: about 10.7M tokens each, nearly all re-reads; the context starts near 35-40k and passes 200k in long slices. Simulated on those logs: these two cuts save 32-39% of slice lead tokens, with 2 handovers for each slice. The main lead's own cost of waking at each handover (median context about 160k) is not in that number.
  The reports of planners, makers and reviewers filled the main lead's context: they were 41% of its text in the one goal that was measured. Now they stay with the slice lead. The owner does not pick how slices run.
  - Ruled out: a third cut, between make and review: it adds only about 1% and wakes the main lead once more.
  - Ruled out: one session per slice, which was too manual, and a choice of ways at the start of a goal, which cost a decision point.
  - Replaced: the lead ran every slice itself and started each maker and reviewer.
  - Replaced: the slice lead runs the whole slice.
- **After the owner approves a roadmap of two or more slices, a slice lead for each slice writes its build plan, side by side; the owner gets the questions of all of them together, and one reviewer checks that they agree, before any code.** (lead's call)
  With one build plan after another, a slice waited for the merge of the one before it to be planned, the owner was asked at each one, and a mismatch between two build plans showed only in code. A slice lead that writes a build plan makes no branch, so it takes no started place and never waits for a merge. The `main lead:` line holds the questions; that no slice is made before the check approves is held by the skill alone.
  - Ruled out: the main lead starting the planners. Their reports would fill its context, and step 1 of `shipit-slice` holds the whole round already.
- **The facts file and the report of the cross-check are drafts in `.shipit/td/<goal>/`.** (lead's call)
  Both are read soon after they are written, by agents of the same goal. A lost facts file costs one scout run, a lost report one review.
  - Ruled out: a new kind of store file, and a receipt for the cross-check: a new record bound to several build plans, more than the goal asks.
- **A slice lead asks for foreground agents, waits when one is only launched (with `Poll`, else by ending its turn), and never continues an ended one; only the main lead asks for background agents.**
  An interactive session ignores `run_in_background: false`: the call returns at launch. The result comes back to a `Poll` inside the slice lead's turn, or wakes it after its turn ended (seen, docs/claude-code.md, Nested agents).
  - Ruled out: waiting with sleep or by reading output files, and ending as stopped or blocked while an agent still runs.
  - Replaced: a slice lead starts its agents in the foreground, because a background agent answers the main session and the slice lead never resumes. That holds headless only.
  - Replaced: one maker continued from step to step. Now one maker makes all steps, and each fix round starts a new one.
  - Replaced: the `Maker: same` and `Maker: new` note of `shipit status`, and the `maker_context_limit` key of `[agents]` that sized it. No skill followed the note.
- **Slice leads and all other agents have separate limits.**
  A slice lead waits for the agents it starts. In one shared limit, slice leads could take every place and wait for each other forever.
  - Replaced: one limit for all agents of a session.
- **The agents of a session are counted together, whatever repositories they work in, and each start is held against the limit of its own repository.**
  The owner chose one count; the load is that of one machine and one person. The lowest limit can delay the others.
  - Ruled out: a count for each repository.
- **The owner brings a pull request branch up to date; the lead never merges the base into a pushed slice branch.**
  With several pull requests open, only the owner knows the merge order. The lead fetches before new commits.
  A stacked slice that was never pushed is put on the base by `shipit onto-base`, also after its review: nobody else has the old commits, the review stays only when the change is the same, and the check runs again.
  - Ruled out: rebasing or force-pushing a reviewed branch that was pushed.
- **A slice can stand on one unmerged slice, one level deep. It stays local, and its pull request opens after the slice below is merged.**
  The next slice then does not wait for the owner's merge, and the pull request shows only its own change, judged by the base's setup.
  - Ruled out: a pull request on the branch below at once. After a squash merge someone must rewrite the pushed branch, the owner could merge it into the lower branch by mistake, and CI would judge it by the lower branch's setup.
  - Ruled out: a chain of unmerged slices. One fix round at the bottom would move every slice above it.
- **A slice is made on another only once that one waits for nothing but its merge.** (lead's call)
  Its reviews are done then, so the slice below rarely changes under the upper one.
  - Ruled out: from the first commit of the slice below on. Each of its fix rounds could undo work on the upper slice.
- **The upper slice takes a fix of the slice below only at the move.** (lead's call)
  The move checks it again anyway, and until then its receipts stay valid.
  - Ruled out: moving it at each fix round of the slice below. Every such move would need a new check, and maybe a new review.
- **What a slice stands on is a file in the git folder that names the branch and the commit, not a guess from the branches.** (lead's call)
  The check, the review key and the move all need the exact commit, also after the branch below is gone.
  - Ruled out: the merge base with the branch below. It is gone after that branch's merge, and wrong after its fix round.
  - Ruled out: an entry in the logbook. The check would then need the user folder.
- **The owner decisions that `shipit complete` lists are the goal's answer entries and each `agree` logged after a `dispute` of the same finding (the owner's ruling for the reviewer); owner model notes and other known issues are not owner decisions.**
  An answer entry is where the owner's word is logged; a ruling for the reviewer is the `agree` note, which the lead logs.
  - Ruled out: counting owner model notes and known issues as owner decisions; an answer entry beside the `agree`, which would close a must-fix that must still be fixed.
- **The tool only asks whether each owner decision is in the decisions file; it checks no form and refuses nothing.**
  The file is advice, not proof. Without the key `owner.decisions` ShipIt never mentions decisions.
  - Ruled out: a check by the tool of the file's form.
- **ShipIt keeps this file though no tool reads it: it records what was ruled out, which no code or test can show.**
  Without it an agent proposes the rejected idea again. The guard is that an entry never restates what the code does.
  - Replaced: a dated log of decisions, kept outside git, where later entries overrule earlier ones.

## Paths

- **A change that meets no done-when item goes as a plain pull request on `plain/<name>`: no goal, roadmap or build plan, and one reviewer only when it touches a risky path or a setup file.**
  A change that proves a done-when item is a slice, and anything else is a plain pull request.
  - Ruled out: every change through a slice. A 3-line change went through a planner, a review of the build plan, a maker and three reviewers.

## Private setup

- **`shipit init --private` hides folders named `.shipit` through `.git/info/exclude`, and the move to the team setup takes the line out.**
  This is the approved design. When a teammate commits a setup first, the take-over of `shipit init` takes the line out.
  - Ruled out: `.gitignore`.
- **Stopping removes only the worktrees under `.shipit` and those of ShipIt's own agents, and refuses when one has uncommitted work or a lock.**
  Work that is not committed may be the only copy.
  - Replaced: removing every clean worktree under `.claude/worktrees`.
- **Stopping takes out the exclude line for `.claude/settings.local.json`, although the file can stay with the person's own approvals.**
  The line was ShipIt's own. The file may hold the person's approvals, so the file stays and `git status` may show it.
  - Ruled out: keeping the line.
- **Where the check cannot tell this change's removal of a guarded test from a teammate's, it fails.**
  This is an accepted exception to "warns when a teammate did": failing is the cautious side.
  - Ruled out: only warning, as for a teammate's removal.
- **A skip of a lost-test warning marks it as skipped only for the slices running when it was made; it does not silence it.**
  The warning comes again at each check, and `shipit status` and the pull request summary of those slices mark it `skipped by the owner`.
  - Ruled out: the skip holding for later slices.
- **`shipit status` and the pull request summary show only the private setup changes made while a slice was running; `shipit setup --changes` lists all.**
  A slice's lines are about what changed under that slice.
  - Ruled out: showing the newest change at the goal line or at the top.

## Slices

- **A slice is complete on its own, under the cap; work is never split into broken pieces.**
  The owner reviews every change, so each change must stay small enough to review. Parallel slices run in separate working copies.
  - Ruled out: a slice that leaves the base broken.
- **The planner joins small slices; a slice that stays small says why in one line, and the roadmap reviewer checks it.**
  Each slice costs a build plan, a review and a pull request for the owner to read, so many small slices cost the owner and the main lead more than they give. Two light slices joined above `review.light_max_files` get the full review; that cost is accepted.
  - Ruled out: a tool check that a slice is not too small, and a join of a setup change with code, which ships alone.
- **A slice over the cap is split with `split_into` into new slices, and a started slice can change in no other way.**
  Each part is complete, tested and under the cap. The old slice is closed, and its parts take over its done-when items.
  - Ruled out: removing or editing a started slice.
- **A slice whose `after` names a split slice takes over its done-when items.**
  Once every part has shipped, no roadmap version may change a part, so a new slice after the split slice is the only way to
  carry an item that no part named.
  - Ruled out: changing a shipped part to carry a forgotten item.
- **A roadmap change is a delta on the newest version; a started or shipped slice is refused.**
  A new roadmap version starts as a copy of the newest one, and the planner changes only what was decided.
  The build plan reviewer reads the difference.
  - Ruled out: rewriting the roadmap.
- **Every goal or roadmap version is recorded when stored, and each pull request and `shipit status` show what changed since the slice started.**
  Anyone may store a version, so the owner sees before merging what changed under a slice. A removed or reworded done-when item is called out.
  - Ruled out: refusing an agent's store. Nothing tells an agent's call from the owner's.
- **A build plan names, for each step, the interface, the tests by name with an example, the edge cases, the files to reuse, what must not change and the command that shows the step is done.**
  A maker on medium effort does worse with a thin build plan. At the full level the build plan reviewer checks this detail; its advice on the maker is under Models.
  - Ruled out: a build plan that holds the code itself.
- **`shipit start` compares the files a build plan names since the commit they were read at, and a short update of the build plan comes before the start.** (lead's call)
  A build plan can be written long before its slice starts, and then says what was true then. In a chain each merge that changes a named file costs the next slice one planner run and, on a full slice, one plan review before its start; files such as `docs/formats.md` are named by nearly every slice, so this is the usual case. The update is short, and it replaces planning only after the merge, or making from an old build plan.
  - Ruled out: the paths a slice owns (too wide: they name what it may change, not what it relies on); the commit of the review (too late: a change between the reading and the review is missed).
- **A build plan is reviewed only at the full level, read from the slice's owns before the work exists; a goal with one slice has no roadmap.** (owner's call)
  The plan review helps only before the make, and a full diff already gets the full work review. The one slice of a goal with no roadmap is light before the work exists; the lead raises it when its build plan names a risky path or more files than `review.light_max_files`.
  - Ruled out: a plan review owed again when the diff is judged full; a roadmap for a goal of one slice.
- **Only the maker edits and commits slice work; a lead agent never does, so a receipt names who made it. This binds agents, not the owner's own session.**
  The pre-commit hook refuses a commit on the base branch, where the lead works; it cannot tell the lead from the owner (`git commit -n` skips it).
  - Ruled out: the lead taking over a maker's work.
- **Two makers run in parallel, each in its slice's worktree, and a git hook refuses a commit there off the slice branch.**
  One slice at a time is slow when slices own different paths.
  - Replaced: one slice at a time in the lead's session.

## Records

- **Planning files stay out of git; only the setup, the CI job and the coverage maps are in git.**
  Planning files describe what was intended and mislead later, so they are removed when the goal is completed.
  - Ruled out: planning files in the repository.
- **The planning files and the receipts live in one place that every working copy of the project shares, in the git common directory.** (lead's call)
  Every working copy sees the same roadmap, logbook and receipts.
  - Ruled out: a copy in each working copy.
  - Replaced in part: the planning files and the plan-review receipts moved to the user folder (next entry); the receipts of work stay here.
- **All goals live in the user folder, and the session and agent records with them.**
  The goal, its roadmap, build plans, reviews, plan-review receipts and logbook are in `$XDG_DATA_HOME/shipit` (else `~/.local/share/shipit`), and each goal records its repository in `repos.toml`. One owner works in several repositories and parent folders, and a goal must outlive any one clone. A goal name is used once on the machine, except the name of a goal completed with 0.3.0 or earlier (see "A completed goal's name stays taken"); a moved repository is set with `shipit store repo`. Session and agent records are goal data: a session start in a ShipIt project makes the folder before it writes.
  - Ruled out: the goal in one "home" repository (it makes one repository special, needs links between repositories, and is lost with that clone); the goal in the parent folder (the owner starts in different parents); a copy in each repository (copies drift); only goals over several repositories in the user folder (two kinds of places).
- **Once a slice of a goal has started, the goal's repositories stay as they are, and new ones can be added at the end.**
  A started slice keeps its repository, and a goal that turns out to need one more repository can still get it. `shipit store repo` sets the path of one that moved.
  - Ruled out: removing or renaming a repository of a started goal; a list that cannot change at all after the first start.
- **The goal's own work follows the setup of its first repository, and a slice that of its own; the cap on running slices counts for each repository.**
  The owner gives the order of the repositories. A slice's checks, base, reviews and receipts are those a teammate of that repository would see, and a full backend does not hold back the frontend.
  - Ruled out: one setup for the whole goal; using the first or the current repository when a slice's own is not known or gone (the command refuses).
- **`shipit pack` and `shipit validate` run from the parent folder of a goal's repositories; `pack` takes `--goal` and `--slice` there, and refuses when no goal is named.**
  The session of a goal over several repositories never moves. Repositories can have different packs, so `pack` never picks one by itself.
  - Ruled out: a `cd <repository>` before these two commands.
- **`shipit store repo <path>` replaces a `repos.toml` it cannot read, as 0.3.2 did, and first keeps it as `repos.toml.bak`.**
  A goal in one repository behaves as before: one command repairs the file, and the other commands say what 0.3.2 said. A hand edit can break a file that lists several repositories, and the copy gets the list back.
  - Ruled out: keeping the file and refusing until it is corrected by hand or removed; replacing it with no copy.
- **Plain `shipit status` in a ShipIt repository shows that repository's goals; `shipit status --all` lists all open goals from any folder.**
  The default is the repository the owner is in. In a git repository with no ShipIt setup, plain `shipit status` still stops.
  - Ruled out: plain `shipit status` inside a ShipIt repository listing the open goals of another repository that is still there.
- **A slice's state is computed from receipts and the logbook, never set by hand.**
  A slice moves back by itself when the work changes, because its receipts no longer match.
  - Ruled out: a status field someone sets.
- **"Shipped" is a logbook entry.** (lead's call)
  A squash merge changes the commit hashes, and the planning files are removed when the goal is completed.
  - Ruled out: finding the merge by its commit hashes.
- **The setup is TOML.**
  It takes comments. Receipts and the logbook stay JSON.
  - Ruled out: a JSON setup, which takes no comments.
- **Run records are read from the transcripts by the tool, never typed, and keep the full model id; a lead session's cost is shared by time among the slices open then.**
  They stay local. The full model id lets later runs be compared like with like.
  - Ruled out: typed totals.
- **`shipit complete` opens one issue for each distinct finding, and a later fix closes it.**
  A dry run listed 62 issues: duplicates for each review round, findings on code that a later slice removes, and findings fixed later but never closed.
  - Replaced: one issue for each finding in each round.
- **A completed goal's name stays taken, also with `metrics.keep` false.**
  With `metrics.keep` false, `shipit complete` deletes the sums too, so it leaves a small mark that the name is used.
  A goal completed with 0.3.0 or earlier keeps its name only in its own repository.
  - Ruled out: reusing a goal name.
- **The record of a finished goal over several repositories is deleted only when every repository says so.**
  One repository that wants the record would lose it by the setup of another.
  - Ruled out: the setup of the first repository decides.
- **`shipit complete` cleans up in full and keeps only what is really needed.**
  A completed goal should leave no leftovers. This also deletes the `worktree-agent-<id>` branches of the goal's agents that hold no commit of their own; one with commits of its own is kept and named.
  - Ruled out: deleting an agent branch that has commits of its own.
- **ShipIt removes no file or work it did not make; when unsure, it keeps it.**
  ShipIt should not delete a worktree it does not own. A kept leftover can be removed by hand, and a removed file of the owner's may be lost for good.
  Accepted exceptions: stopping a private setup removes every worktree under `.shipit`, also one added by hand, and files git ignores inside a ShipIt worktree go with it.
  - Ruled out: removing whatever looks like a leftover.

## Code

- **The domain pack holds the rules for the work every project gets; add-ons add more, off unless the setup names them.**
  Every project that adopts ShipIt gets the rules. The add-ons are named in `packs.addons`.
  - Ruled out: these rules only in ShipIt's own guide.
- **A comment only for a decision the code cannot show.**
  Code is the source of truth: a name or a type says what a comment would say.
  - Ruled out: comments on what the code does, or on a state that will change.
- **There is no limit on the size of the production code.**
  The owner does not think a size test is needed.
  - Replaced: `tests/size.bats`, which was removed, not given a higher limit.
- **Keep a file only if a tool reads it or a test checks it against the code.**
  Prose that restates code drifts and misleads agents.
  - Ruled out: prose that restates code.
- **A change to the docs goes into an existing docs file, not a new one.**
  The owner asked for it.
  - Ruled out: a new docs file.

## Tool

- **One tool is kept in ShipIt; a project adds a setup file, and a CI job if it wants the recheck.**
  A fix is made once, and projects get it by updating the plugin and moving their CI pin.
  - Ruled out: copying scripts and hooks into each project, where copies drift and every update is manual.
  - Ruled out: a contract that each project builds, where every project rebuilds the same thing.
- **The plugin comes with its binary: the branch `plugin`, written only by CI after a merge to `main`, holds the plugin's files and one binary for each system: Linux on x86_64 and ARM.**
  The plugin must work on a machine with no Nix and nothing to build. One copy of the tool also means that the rules in the skills and the commands they name are one version. The branch holds one commit, replaced each time, so the repository does not grow by all binaries at each merge, and no version number is written, so each merge is a new version for Claude Code.
  Only the workflow `.github/workflows/plugin.yml` writes to the branch `plugin`, and no GitHub rule protects it while the owner is the only one with write access. Add a rule before a second person gets write access. The workflow then needs a key of its own (a deploy key or a GitHub App), because, by community reports (not measured here), a rule cannot let the built-in token of a workflow through.
  The marketplace names the branch by its https address, not as a `github` source: with that one the install from settings and the automatic update clone over SSH only, and fail with no message for a user with no GitHub SSH key (measured on Claude Code 2.1.347).
  - Replaced: a `nix build` at the first start of a session, which needed Nix and made that session wait.
  - Ruled out for now: binaries for macOS.
  - Ruled out: the tool as an installation of its own. Two copies become two versions; a session start names a second one.
- **The setup's `[packs]` holds the domain pack and its add-ons only; ShipIt's own skills carry the flow, and Superpowers is optional.**
  No command read the skill key, its citation tests pinned another project's line numbers, and the models are setup values; the starting setup stays embedded for `shipit init`.
  - Ruled out: keeping the skill pack as a document, and a pack for models.
- **Claude Code first.**
  Rules are enforced by real hooks. Other harnesses wait.
  - Ruled out: many harnesses from day one. Where hooks are missing, rules would become instructions.
- **A setup key that ShipIt does not know is refused, and the owner deletes the line.**
  A change to the setup is a committed change that the owner reads in the diff; ShipIt never rewrites the setup file.
  - Ruled out: rewriting the owner's setup file.
- **The tool is written in Rust and built with Nix.**
  Types and the compiler enforce more: newtypes, exhaustive matches, no panics, every warning an error. It is one binary, with no jq and no bash version at run time.
  - Replaced: shell with jq. It had no types, so discipline came only from style and tests, and it needed bash 4.4 at run time.
- **The words are those of the vocabulary, with "lead" for the goal level and "slice lead" for one slice.**
  The two roles do different jobs and run on different models.
  - Replaced: one "lead" for the main session.
