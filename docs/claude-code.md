# ShipIt in Claude Code

ShipIt installs as a Claude Code plugin from its own repository. In a ShipIt project (a repository
whose `.config/shipit.toml` is in the working tree or at `HEAD`) its hooks enforce three gates. In
any other project every hook but one gives no decision: the plugin's own build and the clean-up of
its agent ledgers still run, and the WorktreeCreate hook still makes each agent worktree, with the
two limits of The WorktreeCreate hook. The files that only Claude Code needs are listed in
`harness/claude-code.txt`.

The hooks are guardrails against forgetting, not security. They do not stop a merge, a push or a tag:
see Merging, pushing and tags.

## Install

```
claude plugin marketplace add qhquanghuy/shipit
claude plugin install shipit@shipit
```

A local folder is loaded with Claude Code's plugin folder option. The plugin needs Nix: at the start
of a session it builds ShipIt into its own folder (`target/plugin/shipit`). This breaks the advice
not to write state in a plugin folder on purpose: the tool must match the plugin's version, and an
update brings a new folder. The first session waits for the build. Until a build exists, an
agent start in a ShipIt project is refused with the command to run, and no agent is counted; in other projects the launcher makes the default worktree of each isolated agent and nothing else. The tool is on the agents' `PATH`
as `shipit`. claude.ai and Cowork do not install a plugin that has a `bin/` folder.

## The gates

- **Review gate.** A reviewer of the work (`shipit:work-reviewer`) or a tester (`shipit:tester`)
  starts only when `shipit verify` passes. Put a line `shipit-branch: <local slice branch>` in the
  prompt: the receipt is then judged for that branch, whatever the folder holds. Without the line,
  the working copy is judged, and a base branch is refused. A denial says to run `shipit check`.
  An isolated `shipit:work-reviewer` with no line, started from a folder that is not on a slice
  branch, reviews no slice (a pull request, a branch, a plain change) and is not judged by a receipt;
  from a folder on a slice branch it is refused until the prompt names the slice. After
  its receipt is judged, a `shipit:work-reviewer` starts only with `isolation: "worktree"`, else:
  `ShipIt: start shipit:work-reviewer with isolation "worktree": it reviews in a worktree of its own and takes the change there with git switch --detach <commit> (docs/claude-code.md, The gates).`
  A reviewer's worktree starts with no build output, so a reviewer that builds or tests pays for a full
  build: twice at the full level, and again in each fix round.
  `shipit:plan-reviewer` and `shipit:reader` are not gated by the review gate; the role start checks them too.
- **Agent cap.** At most `agents.parallel.agents` agents run at once in a session, read from the
  base branch's setup. A start in flight counts for 120 seconds; a `Stop` of the session drops what
  the session no longer lists as running.
- **Role start.** Every `shipit:` agent starts only on a model of its role's list in the setup
  (`agents.roles.<role>.models`), on the role's risky choice (`risky`), or on the owner's model for
  one run (The owner's model for one run). The lists are read from the base branch's setup, as the
  agent cap is, so a slice cannot widen its own. The model is the `model` of the Agent call; a call
  with no `model` is off the list. The effort is not checked: the label and the record carry it.
  The role of each agent type:

  | `subagent_type` | Role in `agents.roles` |
  |---|---|
  | `shipit:maker` | `maker` |
  | `shipit:plan-reviewer` | `build_plan_reviewer` |
  | `shipit:work-reviewer` | `second_opinion` when the role part of the call's label is `second_opinion`, else `informed_review` |
  | `shipit:reader` | `reader` |
  | `shipit:tester` | `tester` |
  | `shipit:scout` | `scout` |
  | `shipit:model-scout` | `model_scout` |
  | `shipit:slice` | `planner` |

  A work-reviewer's role is the lead's claim, written in the label.
  Any other type (`general-purpose`, `Explore`) is no role: no check, no label, no record line; the
  agent cap counts it. The refusal names the role, its list and its default, with the values of the setup in `docs/setup.md` for `shipit:maker` (models `sonnet, opus`, default `sonnet:medium`):
  `ShipIt: start shipit:maker on a model of the setup's maker list (agents.roles.maker.models: sonnet, opus), or on the default (sonnet:medium), or ask the owner once; when the owner names a model for this one run, log it first: shipit log <slice> note --text "owner model: maker <model>:<effort>".`
  A role with a risky choice writes it in the parenthesis: `(agents.roles.<role>.models: <models>; risky: <model>:<effort>)`. A work-reviewer whose label names neither
  `informed_review` nor `second_opinion` gets one more sentence: `For the blind review, write second_opinion as the role in the label.`

  A refused start leaves no ledger entry and writes no record line, except that the `admitted` line stays when the maker's `start` line after it cannot be written (both go to the same file, so the file must fail between the two appends).

  A maker works in its slice's worktree (`.shipit/wt/<goal>/<slice>`, which `shipit start` made). It starts without isolation, in the folder of the session, and its prompt names the worktree and has a line `shipit-branch: <local slice branch>` (Parallel makers). Makers of different slices may start in one message. The refusals of the place:
  - A start with isolation (the worktree hook is given only the name `agent-<id>`, never the slice): `ShipIt: start shipit:maker without isolation: it works in the slice's worktree, which its prompt names, and a line "shipit-branch: <slice branch>" names the slice (docs/claude-code.md, Parallel makers).`
  - A start whose prompt has no `shipit-branch:` line: `ShipIt: name the slice: add a line "shipit-branch: <branch>" to the prompt of shipit:maker.`
  - A start whose prompt does not name the slice's worktree path `.shipit/wt/<goal>/<slice>`: `ShipIt: name the slice's worktree: add its path .shipit/wt/<goal>/<slice> to the prompt of shipit:maker.`
  - A start whose line names a base branch or another revision, not a local slice branch, or a branch that is not `slice/<goal>/<slice>` (it has no slice worktree): `ShipIt: "shipit-branch: <branch>" must name a local slice branch, not a base branch or another revision.`
  - A start whose slice worktree is missing, gone or on another branch, or whose slice branch another working copy holds (#74): `ShipIt: the agent cannot start: <text>.`, where `<text>` is one of:
    - `the slice's worktree <slice path> is missing; shipit start makes it, or git worktree add it on <branch>`
    - `<branch> is checked out in <path>; a maker works only in the slice's worktree <slice path>: switch that working copy to another branch first`
    - `the slice's worktree <slice path> is not on <branch>; switch it back to <branch> there`
    - `the slice's worktree <slice path> is listed but its folder is gone; run git worktree prune, then start again`
  - A running maker. Every maker of a slice works in the slice's one worktree, so a maker is refused while an earlier maker of the same slice branch is still starting (its start counts for 120 seconds) or has been launched and has not ended (until its SubagentStop). A maker of another slice is not held, and neither is a maker of the same slice in another session (Limits):
    `ShipIt: a maker of <branch> is still running in the slice's worktree; start the next maker of this slice when it has ended (docs/claude-code.md, Parallel makers).`

  `shipit receipt` takes the author's and the reviewer's model from the agent record; a side with no run takes its typed
  `--author` or `--by`, and the receipt, `shipit status` and the pull request summary say claimed (docs/setup.md).
  An author that is not a model of the setup's maker is recorded; `shipit receipt` says so in the
  receipt (`author_is_maker: false`, shown in `shipit status` as a claim) and prints this notice, where the role is the maker:
  `shipit: --author <author> is not the setup's <role> (models <models>)`

**The owner's model for one run.** When the owner names a model that is not on a role's list for
one run, the lead logs a note first, in this fixed text, before it starts the agent:
`shipit log <slice> note --text "owner model: <role> <model>:<effort>"`. `<role>` is a key of the
table above (`owner model: maker opus:high`). Any other note is only a note. The note admits one
start of that role on that model for that slice (the effort is not compared): the gate counts the
notes of the slice's logbook and the `admitted` lines of the record that used one, and a note is left
when the uses are fewer than the notes. When no note is left the start is refused, before the agent
cap is read. The gate counts again, and writes the `admitted` line, while it holds the lock of the
record file, which every session of the repository shares: starts at the same instant, from any
sessions, never share a note. The record shows `"owner_model":true` for that start. A roadmap-level
run has no slice to log to, so it cannot use a note. Known limit: a start that the gate admits and
whose call then fails still used its note; the lead logs the note again.

**The label.** `<goal>·<slice>·<role>·<model>:<effort>` is the description of the Agent call; with
no place it is `<role>·<model>:<effort>`. The place `(goal, slice)` is a slice branch. A start takes the prompt's
`shipit-branch:` line first, then the branch of the session's folder, then the written label; a prompt that names two branches counts as no
line. A written label counts when it has four `·` parts whose first is a goal name and whose second is a slice
name or `roadmap`. `<model>` and `<effort>` are those of the call; a call with no effort, or one off the
scale, has a label that ends in `<model>`. The gate never changes the call and never refuses
for the label. When the description is not the true label it answers with context for the lead,
no decision:
`ShipIt: this agent's label is <label>; give it as the description of the Agent call next time.`
(with the blind-review sentence for a work-reviewer that names neither review role). A call whose
description is the true label gets no output. The record holds the true label whatever the
description said.

## Merging, pushing and tags

ShipIt stops none of these any more. Open to an agent now: `gh pr merge`, a push to the base
branch, a tag and its push, `gh release create`, `shipit complete <goal> --confirm`, and the merge
and push tools of MCP servers.

Branch protection with the required check proves that the check ran; it does not prove that the
owner decided. An agent that runs on the owner's gh login can still run `gh pr merge`.

What stops an agent, and only what is named here:

- a required approving review on the base branch stops a merge into the base branch (the agent
  cannot approve its own pull request), and only while admin bypass is off: an agent on the owner's
  admin gh login can still run `gh pr merge --admin`. It does not stop a tag, `gh release create`
  or `shipit complete <goal> --confirm`;
- a token for agents without merge, release or tag rights stops the actions that token lacks, and
  only for commands that run on that token;
- deny rules in the project's `.claude/settings.json` stop the commands they name, in the Claude
  Code session that reads them. The deny rule `Bash(shipit complete *)` below also blocks the lead's dry run, so a project with that rule has the owner run the dry run too.

The optional deny rules (replace `main` with the base branch):

```json
{ "permissions": { "deny": ["Bash(gh pr merge *)", "Bash(git push origin main)", "Bash(git push origin main *)", "Bash(git tag *)", "Bash(gh release create *)", "Bash(shipit complete *)"] } }
```

A deny rule in the project settings also stops the owner's own session; the owner then runs these
commands in a plain terminal. `Bash(git tag *)` also blocks `git tag -l`. `Bash(shipit complete *)`
also blocks the owner's own dry run, so the owner may prefer to rely on their word for that one.
A prefix rule misses other forms (`git push origin HEAD:main`, an MCP tool), so it is a guardrail,
not a guard.

## Sessions

Start the lead with `claude -n "$(shipit session-name <goal>)"`. The lead confirms the state of the work with `shipit status`, which is the source of truth. Names with a middle dot must be quoted in a typed `@` mention.

## Parallel makers

The lead runs the makers of the slices of a wave together, as subagents. A slice has one worktree, at `.shipit/wt/<goal>/<slice>` under the top of the main working copy: `shipit start` makes it. A maker is started without isolation and its prompt names that worktree, because the worktree hook is given only the name `agent-<id>`: it cannot tell which slice a new worktree is for when starts overlap. A git hook checks the commits made in the worktree against the slice branch.

1. The lead runs `shipit start` for each slice; it makes the slice's worktree and names it. The lead makes no other worktree for a slice: git refuses a branch that two worktrees hold, so no other working copy may hold the slice branch (the gate refuses a maker while one does).
2. The lead starts each maker without isolation, with `run_in_background: true`, the worktree's path `.shipit/wt/<goal>/<slice>` in the prompt (relative to the top of the main working copy, where the lead runs) and a prompt line `shipit-branch: slice/<goal>/<slice>`. Makers of different slices may start in one message; the gate refuses a maker of a slice whose earlier maker still starts or runs (The gates, a running maker).
3. The maker's first command is `cd .shipit/wt/<goal>/<slice>`, alone in its call: the Bash tool keeps that folder for its later calls. It then runs `git switch slice/<goal>/<slice>`, which fails when another worktree holds the branch, and `shipit pre-commit`, which exits 1 off the slice branch. If one refuses, the maker reports and stops. A headless run refuses `cd <worktree> && git ...` and `git -C <worktree> ...` (issues 96 and 110), so the maker never joins them; the permission list holds `Bash(cd .shipit/wt/*)` for the first command, beside `Bash(git switch slice/*)`.
4. The maker's last step runs `shipit check` in its worktree.
5. No worktree is freed between makers: the next maker of the slice, started when the one before has ended, works in the same worktree. `shipit status` names the worktree of each ended agent and of each shipped slice, with its size and the command that removes it, in lines right under its first line, before the goal lines.

Never resume a work reviewer, nor a maker that `shipit status` names new: start a new one. A maker it names same is continued with `SendMessage`: a maker continued once stayed in the slice's worktree on Claude Code 2.1.332 (measured for a foreground maker only); one that reports another folder is stopped, and a new one starts.

**The record.** The agent hooks write one append-only file, `<git common dir>/shipit-makers.jsonl`, outside the store folder. Every line is one JSON object, written whole, so parallel writers never mix:

| Line | Written by | When |
|---|---|---|
| `{"event":"start","session":…,"call":…,"branch":…}` | `shipit claude-agent-gate` | under the session's lock, when the gate admits a `shipit:maker` whose prompt names a local slice branch; the running-maker rule reads it |
| `{"event":"failed","session":…,"call":…}` | `shipit claude-agent-count` | when the Agent call of a `shipit:maker` fails, so its `start` line claims nothing |
| `{"event":"admitted","session":…,"call":…,"role":…,"model":…,"effort":…,"label":…,"goal":…,"slice":…,"owner_model":false,"time":…}` | `shipit claude-agent-gate` | once the gate admits the start of a role, under the session's lock; `effort`, `goal` and `slice` are left out when unknown; `owner_model` is true when an owner note admitted it |
| `{"event":"run","session":…,"call":…,"agent":…}` | `shipit claude-agent-count` | after the Agent call of any role, with the new agent's id |

The call id pairs a `run` line with its `start` line and with its `admitted` line, in any order of the lines. The `admitted` line is proof that later checks read, so it fails closed: when it cannot be appended, the gate removes the reservation it just wrote (the slot frees at once) and refuses the start with `ShipIt: the agent cannot start: cannot append to <path>.` The maker's `start` line is written under the same lock, right after the reservation, and fails closed the same way: when it cannot be written the gate removes the reservation and refuses the start with `ShipIt: the agent cannot start: <why>.`

**The commit hook.** `shipit init` adds a pre-commit hook next to the pre-push hook, with the same guards: `shipit pre-commit` runs only where ShipIt is installed. A commit in a slice's worktree (`<project>/.shipit/wt/<goal>/<slice>`) on any branch but `slice/<goal>/<slice>` is refused, and every other commit passes. A detached HEAD (a rebase stop, an amend) is a warning, not a refusal. The refusal, after `shipit: `:

- `this worktree is shipit:maker's for <branch>; commit there: git switch <branch> (docs/claude-code.md, Parallel makers)`

In a ShipIt project (a setup file at `HEAD`), a commit on the base branch `gate.base` is refused too, in any folder: `this is the base branch <base>, which only moves by fast-forward; make the change on a branch of its own: git switch -c plain/<name> (or a slice/* branch), then commit there`. The lead only fast-forwards the base (a fast-forward runs no pre-commit hook), so this is how the rule that a lead never commits is checked. The hook cannot tell the owner from the lead: the owner's own commit there passes with `git commit -n` (skip hooks).

When `shipit pre-commit` runs in an agent worktree whose pre-commit hook file (the one git resolves, `core.hooksPath` included) is missing or has no `shipit pre-commit` line, it warns too, so a check run there does not pass in silence where the hook is off:

- `shipit: not checked: the pre-commit hook of this worktree has no shipit pre-commit line, so a commit here may not be checked (docs/claude-code.md, Parallel makers)`

The pre-commit framework and lefthook generate their hook files, which never hold the line. For those two stubs the check looks for the ShipIt entry in the config the worktree holds (`.pre-commit-config.yaml`, `lefthook.yml` and the other lefthook names), which is what is committed.

**Limits.**
- A guardrail, not security: an agent can skip the hook with git's no-verify option, or edit the record file. The reviews and the receipt still judge the commits.
- The record is never pruned.
- The hooks that `shipit init` adds are off in an agent worktree when they are not there. A `lefthook-local.yml` lives only in the main working copy (it is per person and untracked). A new hooks file that is not committed is missing from the worktree, which Claude Code makes from the commits; `shipit init` says so. husky's `.husky/_` is generated by `husky install`, so a worktree has none. `shipit pre-commit` warns in these cases.
- The hook sees only a commit made in the worktree itself. `git -C <main working copy>`, a `cd` to the main working copy, `git worktree move` and `-c core.hooksPath=…` all go round it.
- A hook that `shipit init` cannot add safely (a lefthook setup it does not write, a hook with `exit` or `exec`, a hooks folder outside the project) is printed with its reason, not written; until the owner adds it, the commit check is off there.
- The worktree path `.claude/worktrees/agent-<id>` is Claude Code's behaviour, measured on 2.1.327, not a contract; with the hook on, the hook makes that path itself (The WorktreeCreate hook), under the main working copy.
- The self-check of the pre-commit hook (the warning above) runs only in an agent worktree, not in the slice's.


## The WorktreeCreate hook

`shipit claude-worktree-create` runs on Claude Code's WorktreeCreate event and replaces Claude Code's own worktree making for every isolated agent (the work reviewers), for a session Claude Code starts in a worktree of its own, and for the EnterWorktree tool, with the same path and branch as Claude Code gives. It reads one event from stdin and prints the path of the worktree as the only line of stdout. It decides no tool and refuses nothing: when it prints no path, Claude Code fails that one start (the hook table has `onFailure` `continue`, as every hook but the gate). It never hands out a slice's worktree: the event carries a name and no slice, so a maker works in the slice's worktree by its prompt (Parallel makers).

The path is `<top>/.claude/worktrees/<name>` on a new branch `worktree-<name>` from `HEAD` (`git worktree add -b worktree-<name> <path> HEAD`), always under the main working copy, so `shipit status` finds it. A name is plain when it is 1 to 200 bytes of segments of letters, digits, `.`, `_` and `-` separated by `/`, no segment empty, `.` or `..`, and none starting with `.`; else `the worktree name "<name>" is not a plain name`. The same holds outside a ShipIt project and with `CLAUDE_PLUGIN_DATA` unset.

Failures go to stderr with exit 1, and that one start fails: `cannot make the worktree <path> (git worktree add -b worktree-<name> <path> HEAD failed)`.

An event with no `name`, or an argument, is a usage failure (exit 2): `usage: shipit claude-worktree-create (the hook input is read from stdin)`. A `cwd` outside git is exit 2 too, with the line `shipit: not inside a git repository` and what to do about it.

Until the build exists, the launcher `bin/shipit` makes the default worktree with git alone (it reads `name` and `cwd` from the event, takes no jq) and prints its path. With no `name` it exits 0 and prints nothing, as every hook without a build.

**Limits.**
- `.worktreeinclude` is not processed while the hook is on.
- Claude Code removes no subagent or workflow worktree the hook made, and deletes no `worktree-<name>` branch, also in projects that are not ShipIt projects (the plugin's hook table acts in every project that loads the plugin). A worktree session's exit and ExitWorktree still remove theirs. `shipit status` names only the worktrees of agents that left a run line.
- `shipit complete` removes the clean worktrees and the local branches of the goal's shipped slices; one with changes is kept, so its branch stays, and the goal has left the store, so `shipit status` no longer names it.
- The printed `git branch -d worktree-agent-<id>` is refused when that branch is not merged into the current one.
- `shipit status` names the worktree of a shipped slice only: that of a split or abandoned slice is never named, and `git branch -d slice/<goal>/<slice>` is refused while it holds the branch; the owner removes it with `git worktree remove`.
- The default worktree is made from `HEAD` of the session's folder; which commit Claude Code bases its own worktrees on is not measured.
- The running-maker rule reads the session's ledger and the record: two sessions that start makers of one slice are not told apart, and git does not stop the second.
- The running-maker rule does not see a foreground maker once it has started: its `run` line comes when the call ends. The skills start every maker in the background.
- A worktree that Claude Code left locked is named with `git worktree remove <path> -f -f` (git needs force twice for a locked one; the force after the path fits the permission rule `Bash(git worktree remove .claude/worktrees/*)`), in place of `--force`.
- A resumed agent's worktree is locked and has a run line, so `shipit status` may name it while it runs again: check that no agent runs there before removing a locked worktree.
- The permission list has no rule for `.shipit/wt`: the command that removes a shipped slice's worktree is for the owner.

## Skills

The plugin has five skills. The owner types them as `/shipit:shipit`, `/shipit:shipit-roadmap`, `/shipit:shipit-slice`, `/shipit:shipit-test-drive` and `/shipit:shipit-review` (the bare name works unless another command has it). An agent with the `Skill` tool (the lead, `shipit:slice`) loads them by itself; the tester gets `shipit-test-drive` through the `skills` line of its role file. No skill sets `disable-model-invocation`, because an agent starts each of them at some point. The owner's view is `docs/guide.md`.

**Roles.** Every agent a skill starts is a named role of the plugin, so the screen shows `shipit:maker` and not a general agent; the one exception is the plain maker of a plain pull request (Known gaps). The `tools` line of each role file is checked by `tests/claude-plugin.bats`:

| Role | `tools` |
|---|---|
| `shipit:maker`, `shipit:tester` | `Read, Grep, Glob, Bash, Write, Edit` |
| `shipit:scout`, `shipit:reader`, `shipit:plan-reviewer` | `Read, Grep, Glob, Bash` |
| `shipit:work-reviewer` | `Read, Grep, Glob, Bash, Write, Edit` |
| `shipit:model-scout` | `Read, Grep, Glob, Bash, WebSearch, WebFetch` |
| `shipit:slice` | all tools |

Only `shipit:slice` may start agents: leaving `Agent` out of `tools` is what stops the others. Every start passes the `model` and `effort` of its role's default (or a choice the role allows) and the label; role files hold neither (The gates, Role start).

**Known gaps.**
- The plain pull request of the `shipit` skill starts one plain agent given the text of `agents/maker.md`, isolated, which makes `plain/<name>`, because the agent gate admits `shipit:maker` only on a slice branch. The agent gate does not see an agent started as a plain agent: that maker is not role-checked against `agents.roles.maker.models`, not recorded, and not held to its branch by the commit hook. The gate change is left to a later slice.
- Nothing checks what a maker or a work reviewer runs or writes after it has started. The agent gate decides only where it starts: a reviewer in a worktree of its own, a maker for a slice whose worktree is ready. So a started agent can still write outside its worktree, the main working copy included. The lead (the owner's session, with no agent type) is not judged. The permission list is the only check on a call. ShipIt guards the proof, not the working copy, and has no sandbox of its own: confining a started agent is the harness's job, such as Claude Code's own sandbox.
- The rule `Bash(git checkout slice/*)` holds for every agent of the session: run in the main working copy, `git checkout slice/<goal>/<slice> -- <path>` overwrites the owner's file there. The text names it only for a maker in its slice's worktree; as for every call, only the permission list checks where it runs (the gap above).
- With `--permission-mode acceptEdits` the harness also accepts `mkdir`, `touch`, `mv` and `cp` inside the project with no rule, so an agent with no file tool, such as the reader or the scout, can still overwrite a file of the main working copy; its text forbids it, and nothing checks it.
- The form scan reads only the text of the role files, the skills and the forms. A form an agent makes up where no text names one is still refused by the harness's own check in a headless run, and asks in an interactive one.
- Outside a ShipIt session (no plugin loaded) the lead's own agents show as general ones.

**How slices run.** One way: the lead runs the slices of a wave together as subagents, and a single slice is a wave of one. Each maker is started without isolation and works in its slice's worktree (Parallel makers).

The Agent tool of Claude Code 2.1.327 has no `cwd`: an agent it starts works in the folder of the session (measured), unless it is started with isolation. A maker is therefore started in the lead's folder and its prompt names the slice's worktree, where its first command takes it. The maker of a plain pull request is a plain agent in an isolated worktree on `plain/<name>`. `shipit:slice` writes and reviews a build plan, and ends.

**Nested agents.** Measured with the plugin loaded:
- The agent cap counts nested agents: an agent started by an agent holds a place, and `agents.parallel.agents` is to be sized for the widest moment of a session.
- The review gate fires for an agent started by an agent, so an agent that starts a gated role passes the `shipit-branch:` line as the lead does.
- By default Claude Code allows three layers of agents. Only `shipit:slice` has the `Agent` tool; setting `CLAUDE_CODE_MAX_SUBAGENT_SPAWN_DEPTH` to 2 closes the third layer for every other agent too.
- A slice agent cannot ask the owner. A decision point ends it as blocked, its final message carries the decision point, and the lead asks the owner and starts a new slice agent.

**Pushes, pull requests and the store.** A skill pushes only `git push -u origin slice/<goal>/<slice>`, and the `shipit` skill's plain pull request `git push -u origin plain/<name>`, each alone in its Bash call. It opens the pull request with `gh pr create --title <title> --body-file <file>` (a plain pull request adds `--head plain/<name>`). No hook stops a gh write: the skills' rule, to post to a pull request only when the owner says yes, is prose. Store files are put in with `shipit store put`, because the harness protects the git folder: a file-tool write there, or a Bash command that names a path under it, asks in default mode, goes to the classifier in auto mode, and is refused in a headless run, and an allow rule does not change that; `shipit store put` names no such path, and ShipIt writes the file. A goal or roadmap version is stored the same way, with `shipit store put goal|roadmap`, once the owner approves it.

### Permissions the skills need

The skills run commands and write files. In a headless run (`claude -p`) every question becomes a refusal, so give the permissions first. `shipit init` writes this list to `.claude/settings.json` at the root of the project, never over an existing one, with your base branch for `main`, a rule for the `--test` command for `./test.sh`, and no program rule; the file goes in the adoption pull request (Adopt ShipIt in a project). Or give the same rules with `--allowedTools`. Claude Code's file tools cannot write `.claude/settings.json` (it protects it, also with `--permission-mode acceptEdits`); a command run in Bash can, which is how `shipit init` writes it. Replace `./test.sh` with your project's own test command, `./greet.sh` with its program, and `main` with your base branch. The skills read and search with the Read and Grep tools, so the list has no `cat`, `grep` or `ls` rule. An installed plugin is read from its cache folder, as the last rule shows; a plugin loaded from a folder of your own needs `Read(//<plugin folder>/**)` instead (`//` starts an absolute path).

```json
{
  "permissions": {
    "allow": [
      "Bash(shipit *)",
      "Bash(git status *)",
      "Bash(git log *)",
      "Bash(git diff *)",
      "Bash(git show *)",
      "Bash(git rev-parse *)",
      "Bash(git fetch *)",
      "Bash(git grep *)",
      "Bash(git worktree add *)",
      "Bash(git worktree list *)",
      "Bash(git worktree remove .claude/worktrees/*)",
      "Bash(git branch -d worktree-agent-*)",
      "Bash(git switch -c adopt/*)",
      "Bash(git switch -c plain/*)",
      "Bash(git switch slice/*)",
      "Bash(git checkout slice/*)",
      "Bash(cd .shipit/wt/*)",
      "Bash(git switch --detach *)",
      "Bash(git switch main)",
      "Bash(git merge --ff-only origin/main)",
      "Bash(git add *)",
      "Bash(git commit *)",
      "Bash(git push -u origin slice/*)",
      "Bash(git push -u origin plain/*)",
      "Bash(git push -u origin adopt/*)",
      "Bash(gh pr create *)",
      "Bash(gh pr view *)",
      "Bash(gh pr diff *)",
      "Bash(mkdir -p .shipit/td/*)",
      "Bash(mkdir -p .shipit/drive/*)",
      "Bash(.shipit/drive/*)",
      "Bash(./test.sh *)",
      "Bash(./greet.sh *)",
      "Read(~/.claude/plugins/cache/shipit/**)"
    ]
  }
}
```

A skill makes its drafts folder inside the project, `.shipit/td/<name>` (`<name>` is the slice, or the goal for the roadmap), with `mkdir -p .shipit/td/<name>`, and writes the one line `*` to the `.gitignore` in it, so that git ignores the folder. The test drive has its own folder, `.shipit/drive/<slice>`, made the same way with `mkdir -p .shipit/drive/<slice>`, so that the tester sees only the built result, its docs and sample data, not the drafts. A folder inside the project is one the session may read, write and run commands in, so it needs no `--add-dir`.

**Editing files and branches.** The list has no `Edit` rule. Add `--permission-mode acceptEdits` to each headless run (`claude -p --permission-mode acceptEdits ...`), which lets the session edit the files of the project, its worktree, `.shipit/td/` and `.shipit/drive/`, and nothing outside them; in an interactive session the owner accepts the edits. The list holds `git switch -c adopt/*` and `git switch -c plain/*`, so that an agent can make an adoption branch (`adopt/shipit`, `adopt/hooks`) or the branch of a plain pull request (`plain/<name>`), and no other; `git push -u origin adopt/*` pushes an adoption branch, like every rule of this list only in a trusted folder (Trust and headless runs below); `shipit start` makes the slice branches itself. `cd .shipit/wt/*` takes a maker into its slice's worktree, alone in its call (the form `cd <path> && git ...` is refused headless: issues 96 and 110). `git switch slice/*` and `git checkout slice/*` are for a maker: it switches to its slice branch there, as a check that it landed, carries the files of a slice that was over the cap onto a new part, and puts back a file it changed. `git switch --detach` is for a work reviewer: it takes the change into its own worktree. `git worktree list`, `git worktree remove .claude/worktrees/*` and `git branch -d worktree-agent-*` let the lead find and free the worktree of an ended agent (`shipit status` names those it knows), with `--force` after the path (`git worktree remove .claude/worktrees/agent-<id> --force`): a reviewer may leave files, and the work of an ended agent is in its commits. `git switch main` and `git merge --ff-only origin/main` let the lead bring the local base up to the owner's merge, which `shipit complete` reads; the merge only moves the local base forward to what the owner merged. `./greet.sh *` lets the planner, the reviewer and the maker run the project's program from their folder.

**Running the result.** The tester runs the built program from its own folder as `.shipit/drive/<slice>/<program>`, which the rule `Bash(.shipit/drive/*)` allows for any agent of the session, so the folder holds only the built result that the lead put there; a maker runs the project's own check with a rule like the one for `./test.sh`, for example `Bash(./greet.sh *)` for a program `greet.sh`. A maker runs from the worktree, inside the project.

**The worktree.** `shipit start` makes the slice's worktree and names it, at the absolute path `.shipit/wt/<goal>/<slice>` under the top of the main working copy, whatever folder or worktree it ran in: the worktree sits inside the project, where the session may read, write and run commands, so no `--add-dir` is needed (it needs a folder that exists when the session starts, and the worktree is made after). `shipit start` adds `/.shipit/wt/` to `<git common dir>/info/exclude`, so git, and the search tools that read git's ignore rules, skip it in every working copy; nothing is committed. A tool of the project that walks the folder without git's rules (a test runner, a linter) may still see it: add `.shipit/wt` to its own ignore list. Each maker of the slice works there, named by its prompt, and no other working copy may hold its slice branch (Parallel makers in docs/claude-code.md).

**The store.** The harness asks for a write under the git folder and a headless run refuses it, whatever the allow rules say; `shipit store put` writes build plans, plan reviews and reviews instead, and `Bash(shipit *)` allows it. A goal or roadmap version is the owner's decision: once the owner approves it, the owner or the lead stores it with `shipit store put goal` or `shipit store put roadmap`, and every put is recorded (docs/store.md).

**Trust and headless runs.** Claude Code reads the project's `.claude/settings.json` only in a folder that was trusted, and a headless run never shows the trust question, so there the list above is not read. Trust the folder once in an interactive session (`claude` in the project folder) before the first headless run. The `adopt/*` push rule is read only in a trusted folder too: in an untrusted one the push asks.

**Link anchors.** The review's link to a line of a file needs the SHA-256 of the file's path. `shipit diff-anchor <path>` prints it, so the review pipes nothing and needs no hash program: no command in the skills or role files asks.

## Limits

Known, and not caught:

- agents started outside the `Agent` tool, and a reviewer continued after the work changed;
- resumed agents and teammate messages count towards the cap but are never refused, and Claude
  Code's own internal agents may count too; whether a `Stop` always lists the background tasks is
  settled by the live test, and without the list a lost `SubagentStop` stays counted until the
  session starts again or is resumed;
- a session that runs for more than a week loses its count when another session starts;
- a session started outside a ShipIt project that later works inside one: the gates judge the
  folder of each event, the build and the launcher judge the folder the session started in;
- a session run with the bare option skips the plugin's hooks.

For merges, pushes and tags, see Merging, pushing and tags.
