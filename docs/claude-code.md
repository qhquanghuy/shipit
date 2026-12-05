# ShipIt in Claude Code

ShipIt installs as a Claude Code plugin from its own repository. In a ShipIt project (a repository
whose `.config/shipit.toml` is in the working tree or at `HEAD`) its hooks enforce five gates. In
any other project every hook gives no decision: the plugin's own build and the clean-up of its
agent ledgers still run. The files that only Claude Code needs are listed in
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
update brings a new folder. The first session waits for the build. Until a build exists, Bash and
Monitor calls in a ShipIt project are blocked with the command to run, and the review
gate, the agent cap and the scratch guard are off; other projects are untouched. The tool is on the agents' `PATH`
as `shipit`. claude.ai and Cowork do not install a plugin that has a `bin/` folder.

## The gates

- **Review gate.** A reviewer of the work (`shipit:work-reviewer`) or a tester (`shipit:tester`)
  starts only when `shipit verify` passes. Put a line `shipit-branch: <local slice branch>` in the
  prompt: the receipt is then judged for that branch, whatever the folder holds. Without the line,
  the working copy is judged, and a base branch is refused. A denial says to run `shipit check`.
  An isolated `shipit:work-reviewer` with no line reviews no slice (a pull request, a branch, a plain
  change) and is not judged by a receipt; `shipit receipt` still refuses a slice review without one. After
  its receipt is judged, a `shipit:work-reviewer` starts only with `isolation: "worktree"`, else:
  `ShipIt: start shipit:work-reviewer with isolation "worktree": it reviews in a worktree of its own and takes the change there with git switch --detach <commit> (docs/claude-code.md, Scratch guard).`
  A reviewer's worktree starts with no build output, so a reviewer that builds or tests pays for a full
  build: twice at the full level, and again in each fix round.
  `shipit:plan-reviewer` and `shipit:reader` are not gated by the review gate; the role start checks them too.
- **Install gate.** A command that runs a global install is refused, and the agent gets the recipe of
  the machine notes (`docs/machine-notes.md`). A command that ShipIt cannot read as plain commands
  and that names an installer is not refused. Examples: a `$` expansion other than `$?`, a backquote,
  a `#` comment, a brace expansion such as `{a,b}`, a group, a `~` that starts an argument (but not
  `cd ~/dir`), `<<<`, an unclosed quote, or a command that starts with `if`, `for`, `while` or `case`. Nor is a readable
  command that hands such text to a shell or an interpreter, such as `bash -c 'pip install "$PKG"'`.
  The agent gets the warning `ShipIt: this command may install globally ("<installer>"); ShipIt cannot read it as plain commands, so it does not refuse it. Never install globally on this machine. <recipe>`.
  Claude Code's own permission check decides whether the command runs, as with no hook (the gate
  never allows). The warning cannot stop it: the agent gets it next to the result, after the command
  ran. With the permission list below no installer is allowed, so the owner is asked. In
  `bypassPermissions`, or under a wide `Bash` allow rule, nothing stops it.
- **Scratch guard.** A maker (`shipit:maker`) or a work reviewer (`shipit:work-reviewer`) works in its own
  worktree or outside the project, never in the owner's main working copy or another worktree, and never
  makes a worktree. `shipit claude-scratch-guard` judges each Bash, Monitor, Write and Edit call of those two
  agent types by who runs it, where it runs and what it does, never by the command's form. The project
  judged is the session's (`CLAUDE_PROJECT_DIR`), else the one of the call's folder, so a `cd` to `/tmp`
  does not take an agent out of it. A path is in one of three places: its own worktree (the linked worktree
  that holds the call's folder, such as `.claude/worktrees/agent-<id>` or `.shipit/wt/<slice>`), the rest of
  the project folder (the main working copy, another worktree, the git folder), or outside the project
  (`/tmp`, the home folder). Its own worktree and outside pass; the rest of the project is refused. The
  call's folder, a file tool's path and a redirect's target are judged by their real path, through any
  symbolic link, also one whose target does not exist yet; a `cd` or `git -C` folder and every other word
  of a command are judged by their text (Known gaps). `<type>` is `shipit:maker` or
  `shipit:work-reviewer`; `<path>` is the resolved folder or file:
  - A Bash or Monitor call whose folder is in the rest of the project, or whose plain `cd <dir>` (the first
    word of a readable segment) goes there, or a readable segment whose program is `git` and whose own
    `-C <dir>`, `--work-tree <dir>` or `--git-dir <dir>`, or a `GIT_WORK_TREE=<dir>` or `GIT_DIR=<dir>`
    before it, goes there: `ShipIt: <type> works only in its own worktree or outside the project, and this call runs in <path>. Never cd out of its own worktree; an agent that was resumed stops and tells the lead to start a new one (docs/claude-code.md, Scratch guard).`
  - A Write or Edit whose path is in the rest of the project, and the same for the target of a redirect
    (`>`, `>>`, `&>`, `2>`, `>&` to a file) in a readable Bash or Monitor command, taken from the call's
    folder or from the folder a plain `cd` set before it. A target with a glob (`*`, `?`, `[`), a brace
    (`{a,b}`, `{a..z}`) or a `~user` may land anywhere under the folder its fixed part names (any folder
    for `~user`), less one folder for each `..` after it; it is refused when that folder is in the rest of
    the project, or holds the main working copy, which `<path>` then names (`> /p/shipi?/README.md`): `ShipIt: <type> never writes in the owner's main working copy or another worktree (<path>); write in its own worktree, or outside the project (docs/claude-code.md, Scratch guard).`
  - Any other word of a readable segment that names a path in the rest of the project, whatever the
    program, a read too (`cat`, `cp`, `sed -i`, `rm`, `env git -C <dir>`): the word itself, the value after
    each `=` or `:` (`of=<path>`), and a value glued to a one-letter option. It is taken from the folder
    its segment runs in (for git's subcommand, from the folder git runs in) and made plain as text; a word
    with a glob is judged by the folder before the glob: `ShipIt: <type> never reads or changes the owner's main working copy or another worktree, and this command names <path>; work in its own worktree, or outside the project (docs/claude-code.md, Scratch guard).`
  - A readable command that names `CDPATH` anywhere (`export CDPATH=…`, `unset CDPATH`) and runs `cd` to a
    folder whose first part is a name (not `/`, `.` or `..`), which the shell may look up in `CDPATH`:
    `ShipIt: <type> never runs cd <dir> in a command that names CDPATH: the shell may look the folder up there, so ShipIt cannot tell where it runs; write cd ./<dir> or a full path (docs/claude-code.md, Scratch guard).`
  - A readable command with a segment whose program is `git` and that runs `git worktree add`: `ShipIt: <type> never makes a worktree: it works in its own; take the change there with git switch (docs/claude-code.md, Scratch guard).`
  - A command that ShipIt cannot read as plain commands (as for the install gate) and that names `git`,
    `worktree` and `add` is not refused; the agent gets this warning next to the result, after the command
    ran: `ShipIt: this command may make a worktree; ShipIt cannot read it as plain commands, so it does not refuse it. <type> never makes a worktree (docs/claude-code.md, Scratch guard).`
  - A hook input it cannot read: `ShipIt: the scratch guard cannot read the hook input (<why>).`

  What passes: the lead (the session's own calls carry no agent type), every other agent type, everything
  outside a ShipIt project, everything outside the project folder, and a Monitor call that opens a WebSocket
  (`ws`) and runs no command. What it does not follow is listed under Known gaps (Skills).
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

  A work-reviewer's role is the lead's claim, written in the label, as the receipt's `--author` is.
  Any other type (`general-purpose`, `Explore`) is no role: no check, no label, no record line; the
  agent cap counts it. The refusal names the role, its list and its default, with the values of the setup in `docs/setup.md` for `shipit:maker` (models `sonnet, opus`, default `sonnet:medium`):
  `ShipIt: start shipit:maker on a model of the setup's maker list (agents.roles.maker.models: sonnet, opus), or on the default (sonnet:medium), or ask the owner once; when the owner names a model for this one run, log it first: shipit log <slice> note --text "owner model: maker <model>:<effort>".`
  A role with a risky choice writes it in the parenthesis: `(agents.roles.<role>.models: <models>; risky: <model>:<effort>)`. A work-reviewer whose label names neither
  `informed_review` nor `second_opinion` gets one more sentence: `For the blind review, write second_opinion as the role in the label.`

  A refused start writes nothing: no ledger entry and no record line.

  A maker starts in one of two places. Started with `isolation: "worktree"`, it works in a new worktree of
  its own, and its prompt has a line `shipit-branch: <local slice branch>` (Parallel makers). Started
  without isolation, it works in the folder of the session (a `cwd` in the call is not read, because
  this Claude Code ignores it), which must be a working copy on a slice branch other than the main working copy. The refusals of the place:
  - A start without isolation outside a working copy on a slice branch, or in the main working copy (the Agent tool of this Claude Code has no `cwd` to start it elsewhere): `ShipIt: start shipit:maker with isolation "worktree" and a line "shipit-branch: <slice branch>" in its prompt, or from a session opened in the slice's worktree (docs/claude-code.md, Parallel makers).`
  - An isolated start whose prompt has no `shipit-branch:` line: `ShipIt: name the slice: add a line "shipit-branch: <branch>" to the prompt of shipit:maker.`
  - An isolated start whose line names a base branch or another revision, not a local slice branch: `ShipIt: "shipit-branch: <branch>" must name a local slice branch, not a base branch or another revision.`

  A review of the work may name another `--author` than the setup's maker; `shipit receipt` records it, says so in the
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
no place it is `<role>·<model>:<effort>`. The place `(goal, slice)` is a slice branch. A maker without
isolation works in the session's folder, so the folder's branch wins, then the prompt's
`shipit-branch:` line, then the label written in the description. Every other start takes the prompt's
line first, then the folder's branch, then the written label; a prompt that names two branches counts as no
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

Start the lead with `claude -n "$(shipit session-name <goal>)"`, and a slice in its own working
copy with `claude -n "$(shipit session-name <goal> <slice>)"`. A slice that the owner runs as one session per slice has its own working copy: the lead (or the owner) starts the slice in the main working copy, `shipit start` prints the worktree's path, and the owner opens a new session in it. The other ways keep the slice in the lead's session, and each maker works in a worktree of its own (Parallel makers). A session answers to its name, so a
slice session ends with one message to the lead. A lead that is not in bypass mode holds a message
from a session that is (and the other way round) until the owner approves it, and drops it after
five minutes. So the lead confirms with `shipit status`, which is the source of truth; a message is
only a nudge. Names with a middle dot must be quoted in a typed `@` mention.

## Parallel makers

One lead session runs the makers of several slices at once. Each maker works in a worktree of its own, which Claude Code makes, and a git hook checks the commits made in that worktree against its slice branch.

1. The lead runs `shipit start` for each slice and makes no slice worktree: git refuses a branch that two worktrees hold.
2. The lead starts each maker with `isolation: "worktree"`, `run_in_background: true` and a first prompt line `shipit-branch: slice/<goal>/<slice>`. Several makers may start in one message.
3. The maker runs `git switch slice/<goal>/<slice>`, then `shipit pre-commit`. If git refuses, the maker reports and stops. If `shipit pre-commit` prints a line that starts `shipit: not checked`, the maker waits a few seconds, runs it once more (a launch is recorded a moment after the agent is up), and reports and stops if the line comes again.
4. The maker's last step runs `shipit check` in its worktree.
5. After a maker ends, the lead finds its worktree with `git worktree list`, then runs `git worktree remove .claude/worktrees/agent-<id>` and `git branch -d worktree-agent-<id>` from the main working copy, each alone in its call, before the next maker of that slice starts.

Never resume an isolated maker or a work reviewer: start a new one. Where a resumed agent works is not certain: on Claude Code 2.1.327 a resumed maker worked in the session's folder, outside its worktree, where the commit hook does not hold it to its branch; on 2.1.332 a resumed reviewer whose worktree still existed worked in that worktree.

**The record.** The agent hooks write one append-only file, `<git common dir>/shipit-makers.jsonl`, outside the store folder. Every line is one JSON object, written whole, so parallel writers never mix:

| Line | Written by | When |
|---|---|---|
| `{"event":"start","session":…,"call":…,"branch":…}` | `shipit claude-agent-gate` | before the Agent tool starts an isolated `shipit:maker` whose prompt names a local slice branch |
| `{"event":"launched","session":…,"call":…,"agent":…}` | `shipit claude-agent-count` | after the same call, with the new agent's id |
| `{"event":"maker","session":…,"agent":…}` | `shipit claude-agent-count` | when a `shipit:maker` agent starts in its own worktree |
| `{"event":"failed","session":…,"call":…}` | `shipit claude-agent-count` | when the Agent call of an isolated `shipit:maker` fails, so its `start` line claims nothing |
| `{"event":"admitted","session":…,"call":…,"role":…,"model":…,"effort":…,"label":…,"goal":…,"slice":…,"owner_model":false,"time":…}` | `shipit claude-agent-gate` | once the gate admits the start of a role, under the session's lock; `effort`, `goal` and `slice` are left out when unknown; `owner_model` is true when an owner note admitted it |
| `{"event":"run","session":…,"call":…,"agent":…}` | `shipit claude-agent-count` | after the Agent call of any role, with the new agent's id (an isolated maker also keeps its `launched` line) |

The call id pairs a `launched` line with its `start` line, and a `run` line with its `admitted` line, in any order of the lines. The `admitted` line is proof that later checks read, so it fails closed: when it cannot be appended, the gate removes the reservation it just wrote (the slot frees at once) and refuses the start with `ShipIt: the agent cannot start: cannot append to <path>.` The maker's `start` line stays best effort.

**The commit hook.** `shipit init` adds a pre-commit hook next to the pre-push hook, with the same guards: `shipit pre-commit` runs only where ShipIt is installed. In a worktree Claude Code made for an agent (`<project>/.claude/worktrees/agent-<id>`), it reads the record. It refuses only a commit of a known maker on a branch that is not its slice's, and every other commit passes. A detached HEAD (a rebase stop, an amend) is a warning, not a refusal. The refusal, after `shipit: `:

- `this worktree is shipit:maker's for <branch>; commit there: git switch <branch> (docs/claude-code.md, Parallel makers)`

Where the commit cannot be judged, it passes with a warning on stderr:

- `shipit: not checked: this maker's slice branch is not known; start it again with run_in_background (docs/claude-code.md, Parallel makers)`
  A maker started in the foreground: its launch is recorded only when it ends.
- `shipit: not checked: no maker record names this worktree, but a maker was started for <branch> (docs/claude-code.md, Parallel makers)`
  A worktree that no record names, on a branch that an unclaimed start names: the `maker` line was lost.
- `shipit: not checked: HEAD is detached in this maker's worktree, so its commit cannot be matched to its slice branch <branch> (docs/claude-code.md, Parallel makers)`
  A known maker on a detached HEAD.

When `shipit pre-commit` runs in an agent worktree whose pre-commit hook file (the one git resolves, `core.hooksPath` included) is missing or has no `shipit pre-commit` line, it warns too, so the maker's own check does not pass in silence where the hook is off:

- `shipit: not checked: the pre-commit hook of this worktree has no shipit pre-commit line, so a commit here may not be checked (docs/claude-code.md, Parallel makers)`

The pre-commit framework and lefthook generate their hook files, which never hold the line. For those two stubs the check looks for the ShipIt entry in the config the worktree holds (`.pre-commit-config.yaml`, `lefthook.yml` and the other lefthook names), which is what is committed.

When `shipit claude-agent-count` sees a launched maker start again outside its own worktree, it tells the agent as SubagentStart context: `ShipIt: not checked: agent <id> is an isolated shipit:maker started again outside its worktree; stop and tell the lead to start a new maker (docs/claude-code.md, Parallel makers)`.

**Limits.**
- A guardrail, not security: an agent can skip the hook with git's no-verify option, or edit the record file. The reviews and the receipt still judge the commits.
- A foreground maker's slice is not known until it ends, so its commits pass with the first warning above. The skills start every isolated maker in the background.
- The record is never pruned.
- The hooks that `shipit init` adds are off in an agent worktree when they are not there. A `lefthook-local.yml` lives only in the main working copy (it is per person and untracked). A new hooks file that is not committed is missing from the worktree, which Claude Code makes from the commits; `shipit init` says so. husky's `.husky/_` is generated by `husky install`, so a worktree has none. The maker's own `shipit pre-commit` warns in these cases.
- The hook sees only a commit made in the agent worktree itself. `git -C <main working copy>`, a `cd` to the main working copy, `git worktree move` and `-c core.hooksPath=…` all go round it. The scratch guard now refuses a maker's plain `cd` to the main working copy; the forms it does not follow are under Known gaps (Skills).
- A hook that `shipit init` cannot add safely (a lefthook setup it does not write, a hook with `exit` or `exec`, a hooks folder outside the project) is printed with its reason, not written; until the owner adds it, the commit check is off there.
- The worktree path `.claude/worktrees/agent-<id>` is Claude Code's behaviour, measured on 2.1.327, not a contract.


## Skills

The plugin has five skills. The owner types them as `/shipit:shipit`, `/shipit:shipit-roadmap`, `/shipit:shipit-slice`, `/shipit:shipit-test-drive` and `/shipit:shipit-review` (the bare name works unless another command has it). Agents load them by themselves through the `Skill` tool. No skill sets `disable-model-invocation`, because an agent starts each of them at some point. The owner's view is `docs/guide.md`.

**Roles.** Every agent a skill starts is a named role of the plugin, so the screen shows `shipit:maker` and not a general agent; the one exception is the plain maker of a plain pull request (Known gaps). The `tools` line of each role file is checked by `tests/claude-plugin.bats`:

| Role | `tools` |
|---|---|
| `shipit:maker`, `shipit:tester` | `Read, Grep, Glob, Bash, Write, Edit, Skill` |
| `shipit:scout`, `shipit:reader`, `shipit:plan-reviewer`, `shipit:work-reviewer` | `Read, Grep, Glob, Bash` |
| `shipit:model-scout` | `Read, Grep, Glob, Bash, WebSearch, WebFetch` |
| `shipit:slice` | all tools |

Only `shipit:slice` may start agents: leaving `Agent` out of `tools` is what stops the others. Every start passes the `model` and `effort` of its role's default (or a choice the role allows) and the label; role files hold neither (The gates, Role start).

**Known gaps.**
- The plain pull request of the `shipit` skill starts one plain agent given the text of `agents/maker.md`, isolated, which makes `plain/<name>`, because the agent gate admits `shipit:maker` only on a slice branch. The agent gate does not see an agent started as a plain agent: that maker is not role-checked against `agents.roles.maker.models`, not recorded, and not held to its branch by the commit hook. The gate change is left to a later slice.
- The scratch guard (The gates) does not follow, by kind: (1) a path in a command ShipIt cannot read
  (`printf x > "$R/README.md"`, `cat "$R/README.md"`, `>|`, one inside `$(…)`), a path inside a string
  given to a shell (`bash -c '…'`), a word with a line break (a long message), and a word, not a redirect
  target, whose glob comes after a folder that holds the main working copy (`cat /*/README.md`), so that a
  regular expression such as `/a.*/` passes; (2) a folder change it does not follow: any in a command the
  shell reader cannot read (`cd "$D" && …`, `cd /r || exit; …`, `(cd /r && …)`), a `CDPATH` the command
  does not name (one set before the call), a heredoc given to a shell, and a `cd` through a symbolic link.
  A folder change that is not a plain `cd <dir>` as the first word (`X=1 cd /r`, `builtin cd`, `env -C /r …`)
  is refused when its folder is in the rest of the project, as a word the command names, but the words
  after it are taken from the folder before it; (3) a `git worktree add` that is not the program of a readable segment: an
  unreadable one only warns, after the command ran; one run through another program (`env git`,
  `command git`, `nix develop -c git`, `bash -c '…'`) is not seen, nor one after a git option other than
  `-C`, `-c`, `--git-dir` and `--work-tree` that takes its value as a separate word (git's namespace
  option, for one).
- The scratch guard does not judge the lead (the owner's session has no agent type: its `git worktree add`
  and its writes are not judged), the plain pull request's maker (a plain agent), or a repository with no
  main working copy (bare, or with a separate git dir). Nor does it see a `..` after a link in a file tool's
  path or a redirect's target (the path is made plain before the link is followed), a `git -C` folder
  or another word through a link, or a link made after it judged the call.
- Outside a ShipIt session (no plugin loaded) the lead's own agents show as general ones.

**Sessions and messages.** Name a session with `claude -n "$(shipit session-name <goal> <slice>)"` as under Sessions; a slice session ends with one message to the lead, which confirms with `shipit status`.

**How slices run.** The third decision point of `shipit-roadmap` offers four ways, recommends one, and the owner picks:
- **Same session:** the lead runs `shipit-slice` itself, one slice at a time; each maker is started with isolation "worktree".
- **Subagents:** the lead runs the slices of a wave together; each maker is started with isolation "worktree". The lead recommends it for two or more slices in a wave.
- **One session per slice:** the lead (or the owner) writes the build plan and starts the slice in the main working copy; `shipit start` prints the worktree's path; then the owner opens a new session in the worktree (`cd <path> && claude -n "$(shipit session-name <goal> <slice>)"`), which runs the rest of `shipit-slice`. For a slice the owner wants to watch.
- **Claude Code workflow:** a workflow script the lead writes, each maker started with isolation "worktree". Not yet tried with ShipIt, so never recommended.

The Agent tool of Claude Code 2.1.327 has no `cwd`: an agent it starts works in the folder of the session (measured), unless it is started with isolation. The maker works only in a working copy on a slice branch, or in an isolated worktree on its slice branch, so the owner-run session in the main working copy is never where a maker works. The maker of a plain pull request is a plain agent in an isolated worktree on `plain/<name>`. `shipit:slice` writes and reviews a build plan, and ends.

**Nested agents.** Measured with the plugin loaded:
- The agent cap counts nested agents: an agent started by an agent holds a place, and `agents.parallel.agents` is to be sized for the widest moment of a session.
- The review gate fires for an agent started by an agent, so an agent that starts a gated role passes the `shipit-branch:` line as the lead does.
- By default Claude Code allows three layers of agents. Only `shipit:slice` has the `Agent` tool; setting `CLAUDE_CODE_MAX_SUBAGENT_SPAWN_DEPTH` to 2 closes the third layer for every other agent too.
- A slice agent cannot ask the owner. A decision point ends it as blocked, its final message carries the decision point, and the lead asks the owner and starts a new slice agent.

**Pushes, pull requests and the store.** A skill pushes only `git push -u origin slice/<goal>/<slice>`, and the `shipit` skill's plain pull request `git push -u origin plain/<name>`, each alone in its Bash call. It opens the pull request with `gh pr create --title <title> --body-file <file>` (a plain pull request adds `--head plain/<name>`). No hook stops a gh write: the skills' rule, to post to a pull request only when the owner says yes, is prose. Store files are put in with `shipit store put`, because the harness protects the git folder: a file-tool write there, or a Bash command that names a path under it, asks in default mode, goes to the classifier in auto mode, and is refused in a headless run, and an allow rule does not change that; `shipit store put` names no such path, and ShipIt writes the file. A goal or roadmap version is stored the same way, with `shipit store put goal|roadmap`, once the owner approves it.

### Permissions the skills need

The skills run commands and write files. In a headless run (`claude -p`) every question becomes a refusal, so give the permissions first. Put this in `.claude/settings.json` at the root of the project and commit it alone as the first adoption pull request (Adopt ShipIt in a project); or give the same rules with `--allowedTools`. An agent cannot write that file (Claude Code protects it, also with `--permission-mode acceptEdits`): the agent prints this content, the owner creates `.claude/settings.json` with it, and then the agent commits it. Replace `./test.sh` with your project's own test command. The skills read and search with the Read and Grep tools, so the list has no `cat`, `grep` or `ls` rule. An installed plugin is read from its cache folder, as the last rule shows; a plugin loaded from a folder of your own needs `Read(//<plugin folder>/**)` instead (`//` starts an absolute path).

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
      "Bash(git switch -c *)",
      "Bash(git checkout -b *)",
      "Bash(git switch slice/*)",
      "Bash(git checkout slice/*)",
      "Bash(git switch --detach *)",
      "Bash(git add *)",
      "Bash(git commit *)",
      "Bash(git push -u origin slice/*)",
      "Bash(git push -u origin plain/*)",
      "Bash(gh pr create *)",
      "Bash(gh pr view *)",
      "Bash(gh pr diff *)",
      "Bash(mkdir -p .shipit/td/*)",
      "Bash(mkdir -p .shipit/drive/*)",
      "Bash(.shipit/drive/*)",
      "Bash(sha256sum *)",
      "Bash(./test.sh *)",
      "Read(~/.claude/plugins/cache/shipit/**)"
    ]
  }
}
```

A skill makes its drafts folder inside the project, `.shipit/td/<name>` (`<name>` is the slice, or the goal for the roadmap), with `mkdir -p .shipit/td/<name>`, and writes the one line `*` to the `.gitignore` in it, so that git ignores the folder. The test drive has its own folder, `.shipit/drive/<slice>`, made the same way with `mkdir -p .shipit/drive/<slice>`, so that the tester sees only the built result, its docs and sample data, not the drafts. A folder inside the project is one the session may read, write and run commands in, so it needs no `--add-dir`.

**Editing files and branches.** The list has no `Edit` rule. Add `--permission-mode acceptEdits` to each headless run (`claude -p --permission-mode acceptEdits ...`), which lets the session edit the files of the project, its worktree and `.shipit/td/`, and nothing outside them; in an interactive session the owner accepts the edits. The list holds `git switch -c` and `git checkout -b`, so that an agent can make an adoption branch (`adopt/setup`, `adopt/ci`, `adopt/settings`); `shipit start` makes the slice branches itself. `git switch slice/*` and `git checkout slice/*` are for an isolated maker: it switches its new worktree to its slice branch, and carries the files of a slice that was over the cap onto a new part. `git switch --detach` is for a work reviewer: it takes the change into its own worktree. `git worktree list`, `git worktree remove .claude/worktrees/*` and `git branch -d worktree-agent-*` let the lead find and free the worktree of a finished maker, and of a finished reviewer the same way, with `--force` after the path (`git worktree remove .claude/worktrees/agent-<id> --force`): a reviewer may leave files.

**Running the result.** The tester runs the built program from its own folder as `.shipit/drive/<slice>/<program>`, which the rule `Bash(.shipit/drive/*)` allows for any agent of the session, so the folder holds only the built result that the lead put there; a maker runs the project's own check with a rule like the one for `./test.sh`, for example `Bash(./greet.sh *)` for a program `greet.sh`. A maker runs from the worktree, inside the project.

**The worktree.** `shipit start` prints `git worktree add <path> <branch>`, with the absolute path `.shipit/wt/<slice>` under the top of the main working copy, whatever folder or worktree it ran in: the worktree sits inside the project, where the session may read, write and run commands, so no `--add-dir` is needed (it needs a folder that exists, and the worktree is made later). `shipit start` adds `/.shipit/wt/` to `<git common dir>/info/exclude`, so git, and the search tools that read git's ignore rules, skip it in every working copy; nothing is committed. A tool of the project that walks the folder without git's rules (a test runner, a linter) may still see it: add `.shipit/wt` to its own ignore list. An isolated maker needs no such worktree, and none may hold its slice branch (Parallel makers in docs/claude-code.md).

**The store.** The harness asks for a write under the git folder and a headless run refuses it, whatever the allow rules say; `shipit store put` writes build plans, plan reviews and reviews instead, and `Bash(shipit *)` allows it. A goal or roadmap version is the owner's decision: once the owner approves it, the owner or the lead stores it with `shipit store put goal` or `shipit store put roadmap`, and every put is recorded (docs/store.md).

**Trust and headless runs.** Claude Code reads the project's `.claude/settings.json` only in a folder that was trusted, and a headless run never shows the trust question, so there the list above is not read. Trust the folder once in an interactive session (`claude` in the project folder) before the first headless run.

These commands are not in the list; they ask:

- Asks: the review's link hash, once per link: its `printf`, piped to the hash.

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

Warned, not refused: an unreadable command that names an installer, for example `echo "$x: do not pip install"`, and also a real one such as `pip install "$PKG"`; the owner's permission list decides.

Still refused by its words: a plain command that holds an installer's words unquoted after another program, for example `echo pip install`; a known limit of DW4.

For merges, pushes and tags, see Merging, pushing and tags.
