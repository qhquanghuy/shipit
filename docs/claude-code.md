# ShipIt in Claude Code

ShipIt installs as a Claude Code plugin from its own repository. In a ShipIt project (a repository
with a committed or private setup: `.config/shipit.toml` in the working tree, at `HEAD` or at the tip of the
default branch, or ShipIt's folder in the git folder, which holds a private setup) its hooks enforce the gates below. In
any other folder the agent gate refuses only a ShipIt role that cannot work there (The gates, Outside a
project), and the other hooks give no decision: the clean-up of the plugin's agent
ledgers still runs, and the WorktreeCreate hook still makes each agent worktree (its limits are under
The WorktreeCreate hook). The files that only Claude Code needs are listed in `harness/claude-code.txt`.

The hooks are guardrails against forgetting, not security. They do not stop a merge, a push or a tag
(Merging, pushing and tags).

## Install

Before Claude Code 2.1.275, or from a shell:

```
claude plugin marketplace add qhquanghuy/shipit
claude plugin install shipit@shipit
```

The plugin brings its own `shipit`, for Linux on x86_64 and ARM. The machine needs git and bash; there
is no Nix and nothing to build, so the first session works at once. On a Mac the plugin has no `shipit`
for now: it says so, and blocks every agent start in a ShipIt project. A Mac with Apple silicon and Nix
can run a checkout (below). claude.ai and Cowork do not install a plugin that has a `bin/` folder.

Where Claude Code cannot write its settings file (on Nix, for one), put these lines in it yourself:

```json
{
  "extraKnownMarketplaces": {
    "shipit": {
      "source": { "source": "github", "repo": "qhquanghuy/shipit" },
      "autoUpdate": true
    }
  },
  "enabledPlugins": { "shipit@shipit": true }
}
```

**Updates.** Each merge to ShipIt's `main` is a new version of the plugin; its version is a commit id
of the branch `plugin`, which holds the ready plugin. The two install commands leave auto-update off;
`"autoUpdate": true` above, or `/plugin`, Marketplaces, turns it on. Claude Code then fetches the new
version by itself, within about ten minutes after the first message of a session, and uses it from the
next start or after `/reload-plugins`. A headless run (`claude -p`) fetches nothing. Without
auto-update, run `claude plugin marketplace update shipit`, then `claude plugin update shipit@shipit`,
then restart Claude Code. Each version is a folder of its own with about 6 MB of binaries; Claude Code
keeps an old one for at least 14 days.

**One `shipit`.** The plugin's tool is on the `PATH` of Claude's commands as `shipit`, in the last
place. Another `shipit` on the machine comes first, so the commands would run one version and the
hooks another. A session that starts in a ShipIt project names that other one to the owner, as
`SessionStart:startup says: ...`; remove it. Nothing is refused. Measured on 2.1.347: a SessionStart
hook gets the `PATH` that Claude Code was started with, without the plugin's `bin/`, and its
`systemMessage` is shown to the owner, while its plain output goes to the model only.

The price of removing it: the git hooks that `shipit init` installs run `shipit` only when it is on the
`PATH`, and do nothing otherwise. With only the plugin they work when Claude commits or pushes, and not
in your own terminal.

**A system with no binary.** An agent start in a ShipIt project is refused with a message that names the
system, and no agent is counted; in other projects the launcher makes the default worktree of each
isolated agent and nothing else.

**A checkout.** To run the plugin from the sources of ShipIt, build its tool with Nix, then load the folder
with Claude Code's plugin folder option, in each session:

```
<ShipIt folder>/scripts/shipit-build
claude --plugin-dir <ShipIt folder>
```

Without a build the launcher behaves as on a system with no binary, and names the build command. After a
change of the sources it says that the tool is old. Build between sessions: a running session keeps the
hook table it loaded.

## The gates

- **Review gate.** A reviewer of the work (`shipit:work-reviewer`) or a tester (`shipit:tester`)
  starts only when `shipit verify` passes. A line `shipit-branch: <local slice branch>` in the
  prompt makes the receipt be judged for that branch, whatever the folder holds. Without the line,
  the working copy is judged, and a base branch is refused. A reviewer started with no line from a
  folder that is not on a slice branch reviews no slice (a pull request, a branch, a plain change)
  and is not judged by a receipt; from a folder on a slice branch it is refused until the prompt
  names the slice. A `shipit:work-reviewer` whose receipt is judged starts only with
  `isolation: "worktree"`, and takes the change there with `git switch --detach <commit>`. Its
  worktree starts with no build output, so a reviewer that builds or tests pays for a full build:
  twice at the full level, and again in each fix round.
  `shipit:plan-reviewer` and `shipit:reader` are not gated by the review gate; the role start checks them.
- **Which repository judges.** The start of a `shipit:` agent is judged by the setup, the personal
  settings, the receipt and the record of one repository. The slice or the goal is read from the
  `shipit-branch:` line of the prompt first, then from the label:

  | The session stands in | The start names | Judged by |
  |---|---|---|
  | any folder | a slice of a goal over several repositories | the slice's repository |
  | any folder | the roadmap or a proof step of such a goal | the first repository of the goal |
  | a repository | a goal in one repository, whatever a `shipit-repo:` line says | the folder the session stands in |
  | a folder in no repository | a goal in one repository | that repository |
  | any folder | no goal that the store has, and a line `shipit-repo: <path>` | that repository |
  | any folder | no goal and no line | the folder the session stands in |
  | a repository | a goal the store does not have, and no line | the folder the session stands in |
  | a folder in no repository | a goal the store does not have, and no line | refused |

  No other start falls back to the session's folder, and none to the first repository. A refusal reads
  `ShipIt: the agent cannot start: <why>.`, where `<why>` is one of these, or a refusal of
  [store.md](store.md#which-goals-a-command-means) (a repository that is gone, a slice that names none):
  - `<store>/goals/<goal>/repos.toml cannot be read: <why>`, or for a missing one `<goal>: no repository recorded; shipit store repo <path> --goal <goal>`:
    from any folder, for a goal in one repository too, since nothing else says which repository its slices are in
  - `<goal>: its roadmap names the repository of a slice, and <file> lists one repository: ...` (the whole line is in store.md):
    from any folder too, since a slice can belong to a repository that the list lost
  - `no ShipIt setup in <path>`: the repository of a goal, or, from inside a ShipIt project, the one of a `shipit-repo:`
    line: a line never takes a start out of the project's gates
  - `no goal named "<goal>" in the store`
  - `the shipit-repo line names no repository`, or `the prompt names two repositories`
  - `the shipit-repo line names <path>, and slice <goal>/<slice> is in <path>`, or `..., and goal <goal> is in <path>`:
    the line never moves the work of a goal
- **A reviewer outside its repository.** Claude Code isolates an agent only in the repository the session
  stands in. So a `shipit:work-reviewer` of a slice that another repository judges starts without isolation, and its prompt names a
  new worktree, `<repository>/.claude/worktrees/review/<goal>/<slice>/<name>`. The gate makes it, detached
  at the commit whose receipt it judged, as its last step, and removes it when the start is refused after that. The
  refusals, besides those of a reviewer in its repository:
  - `ShipIt: start shipit:work-reviewer without isolation: this session is not in the slice's repository. Name a new worktree in its prompt, <folder>/<name>: ShipIt makes it at the checked commit (docs/claude-code.md, The gates).`
  - `ShipIt: <role> cannot start in <folder>: with no slice there is no checked commit to make its worktree at. Run "cd <repository>" alone in its own Bash call, then start it again.`
  - `the prompt names two review worktrees`, `<path> is there already: give the reviewer a new name` and
    `cannot make the worktree <path> (git worktree add --detach <path> <commit> failed)` (also when git made it and a git hook then failed; nothing of it stays) or `cannot make the worktree <path> (its folder cannot be made: <why>)`, each after `ShipIt: the agent cannot start: `
- **Outside a project.** In a folder that is in no git repository every `shipit:` agent is refused. In
  a repository with no ShipIt setup `shipit:slice`, `shipit:planner`, `shipit:maker` and
  `shipit:tester` are refused, because they work on a slice; the others start, with no other check. The
  refusal says to run `cd <project folder>` alone in its own Bash call, or to name the slice
  (`shipit-branch: <branch>`) or the repository (`shipit-repo: <path>`) in the prompt, then start the
  agent again; for a goal in one repository, started from inside a repository, it names the `cd` alone, since
  only that helps. A start that names one of them is judged by that repository (Which repository judges). An
  ordinary agent starts everywhere.
- **Messages.** A message wakes an agent in the folder the session is in at that moment, which can be
  another project. So a `SendMessage` to a `shipit:` agent is refused while the session is in another
  project than the one the session stood in when the agent started, or in none; a worktree and a subfolder count as their
  project. An agent started from a parent folder is continued from that folder, whatever repository it works in. The refusal names the project's main working copy and the `cd` to run. The hook
  `shipit claude-message-gate` reads the note that `shipit claude-agent-count` writes at the agent's first
  start, as `p-<agent id>` in the session's ledger folder; it stays when the agent stops and when the
  session is resumed. A message that cannot be judged, or whose project folder is gone, is sent (A parent folder).
- **Agent cap.** A session has two limits, read from the base branch's setup or from your personal
  settings ([setup.md](setup.md#personal-settings)), so the number of a refusal (`the setup allows <n>`,
  and `[agents.parallel] slices = <n>` of `shipit start` and `shipit status`) can be yours: `shipit setup`
  names on stderr the keys your file changed. At most
  `agents.parallel.slices` slice leads (`shipit:slice`) run at once, and at most
  `agents.parallel.agents` agents of any other type, nested ones included. A slice lead waits for the
  agents it starts, so the two never take each other's places. A start in flight counts for 120
  seconds, also when the main session's turn ends; a `Stop` of the session drops the agents that
  started longer ago than that and whose id the session does not list; while it lists a slice lead, it
  drops only slice leads (Limits). An agent continued with
  `SendMessage`, a slice lead too, is counted but never refused, so the number can be passed.
  The count is of the whole session, whatever repositories its agents work in, and each start is held against the
  limit of the repository that judges it. So the lowest limit can delay the others: with `slices = 1` in
  `frontend`, a slice lead of `backend` that runs keeps every slice lead of `frontend` waiting. For a goal over several
  repositories, and for a start that another repository than the session's judges, the refusal names the
  repository of the limit: `the setup allows 1 ([agents.parallel] slices of the repository <path>)`.
- **One slice lead for each slice.** A second `shipit:slice` of a slice is refused while the first is
  starting or running in this session. The goal and the slice come from the call's label, or from a
  `shipit-branch:` line, which may name a branch that does not exist yet. A slice lead with no known
  slice is refused until its prompt has that line. One that has ended does not hold its slice.
- **Role start.** Every `shipit:` agent starts only on a model of its role's list in the setup
  (`agents.roles.<role>.models`), on the role's risky choice (`risky`), or on the owner's model for
  one run. The lists are read from the base branch's setup, so a slice cannot widen its own; your
  personal settings add your default model to a role's list, so the list of the refusal can be yours
  ([setup.md](setup.md#personal-settings)). The
  model is the `model` of the Agent call; a call with no `model` is off the list. The effort is not
  checked: the label and the record carry it. The refusal names the role, its list and its default.

  | `subagent_type` | Role in `agents.roles` |
  |---|---|
  | `shipit:slice` | `slice_lead` |
  | `shipit:planner` | `planner` |
  | `shipit:maker` | `maker` |
  | `shipit:plan-reviewer` | `build_plan_reviewer` |
  | `shipit:work-reviewer` | `second_opinion` when the role part of the call's label is `second_opinion`, else `informed_review` |
  | `shipit:reader` | `reader` |
  | `shipit:tester` | `tester` |
  | `shipit:scout` | `scout` |
  | `shipit:model-scout` | `model_scout` |

  A work-reviewer's role is the lead's claim, written in the label. Any other type (`general-purpose`,
  `Explore`) is no role: no check, no label, no record line; the agent cap counts it.

  A reader stays below the maker. For a reader of a slice the list above is cut to the models that
  rank below the highest-ranked maker run of that slice in `agents.order`, from the base branch's
  setup; effort never counts. The default and the risky choice count only when they are left. When no
  model of the list ranks below that maker, only the maker's own model is left; when the maker's
  model is not on the list either (the whole list ranks above it), the list is judged as above; the same holds
  when the maker's model has no place in `agents.order` (another vendor's, by owner note). A maker run is an
  `admitted` line of the role `maker` for the slice whose `run` line is in the record (The record,
  below). With no maker run, or for a reader with no slice, the list is judged as above. The refusal
  names the maker's model and the models left (with only the maker's own model left it says "that does
  not rank above the maker" for "that ranks below the maker"): `ShipIt: start shipit:reader on a model of the setup's
  reader list that ranks below the maker of this slice, <maker model> (agents.roles.reader.models:
  <models left>[; risky: <choice>])[, or on the default (<choice>)], or ask the owner once; ...`, then the
  text of any refusal. The owner's model for one run admits a start the
  same way.

  A refused start leaves no ledger entry and writes no record line, except that the `admitted` line
  stays when the maker's `start` line after it cannot be written.

  A maker works in its slice's worktree (`.shipit/wt/<goal>/<slice>`, which `shipit start` made). It
  starts without isolation, in the folder the main session is in then, and its prompt names the worktree and has a
  line `shipit-branch: <local slice branch>` (Parallel makers). Makers of different slices may start
  in one message. A maker start is refused when:
  - it has isolation (the worktree hook is given only the name `agent-<id>`, never the slice);
  - its prompt has no `shipit-branch:` line, or does not name the slice's worktree path: from another folder the
    path from there (`frontend/.shipit/wt/<goal>/<slice>`) or the absolute one;
  - the line names a base branch or another revision, or a branch that is not `slice/<goal>/<slice>`;
  - the slice's worktree is missing, gone or on another branch, or another working copy holds the slice branch (#74);
  - an earlier maker of the same slice branch is still starting (a start counts for 120 seconds) or
    has not ended (until its SubagentStop). A maker of another slice is not held, nor is a maker of
    the same slice in another session (Limits).

  `shipit receipt` takes the author's and the reviewer's model from the agent record; a side with no
  run takes its typed `--author` or `--by`, and the receipt, `shipit status` and the pull request
  summary say claimed (docs/setup.md). An author that is not a model of the setup's maker is recorded
  as a claim (`author_is_maker: false`), with a notice.

**The owner's model for one run.** When the owner names a model that is not on a role's list for
one run, the lead logs a note first, in this fixed text, before it starts the agent:
`shipit log <slice> note --text "owner model: <role> <model>:<effort>"`. `<role>` is a key of the
table above (`owner model: maker opus:high`). Any other note is only a note. The note admits one
start of that role on that model for that slice (the effort is not compared), and only in the
repository whose goal it is (its `repos.toml`; docs/store.md): the gate counts the
notes of the slice's logbook and the `admitted` lines of the record that used one, and a note is left
when the uses are fewer than the notes. When no note is left the start is refused, before the agent
cap is read. The gate counts again, and writes the `admitted` line, while it holds the lock of the
record file, which every session of the machine shares: starts at the same instant never share a
note. The record shows `"owner_model":true` for that start. A roadmap-level run has no slice to log
to, so it cannot use a note. Known limit: a start that the gate admits and whose call then fails
still used its note; the lead logs the note again.

**The label.** `<goal>·<slice>·<role>·<model>:<effort>` is the description of the Agent call; with
no place it is `<role>·<model>:<effort>`. The place `(goal, slice)` is a slice branch. A start takes the prompt's
`shipit-branch:` line first, then the branch of the session's folder, then the written label; a prompt that names two branches counts as no
line. A written label counts when it has four `·` parts whose first is a goal name and whose second is a slice
name or `roadmap`. `<model>` and `<effort>` are those of the call; a call with no effort, or one off the
scale, has a label that ends in `<model>`. The gate never changes the call and never refuses
for the label alone (a slice lead whose slice is unknown is refused, The gates): when the description is not the true label it answers with context for the lead,
no decision. The record holds the true label whatever the description said.

## Merging, pushing and tags

ShipIt stops none of these. Open to an agent: `gh pr merge`, a push to the base branch, a tag and
its push, `gh release create`, `shipit complete <goal> --confirm`, and the merge and push tools of
MCP servers. Branch protection with the required check proves that the check ran; it does not
prove that the owner decided.

What stops an agent, and only what is named here:

- a required approving review on the base branch stops a merge into it (the agent cannot approve its
  own pull request), and only while admin bypass is off: an agent on the owner's admin gh login can
  still run `gh pr merge --admin`. It does not stop a tag, `gh release create` or
  `shipit complete <goal> --confirm`;
- a token for agents without merge, release or tag rights stops the actions that token lacks, and
  only for commands that run on that token;
- deny rules in the project's `.claude/settings.json` stop the commands they name, in the Claude
  Code session that reads them, the owner's own session too (the owner then uses a plain terminal).

The optional deny rules (replace `main` with the base branch):

```json
{ "permissions": { "deny": ["Bash(gh pr merge *)", "Bash(git push origin main)", "Bash(git push origin main *)", "Bash(git tag *)", "Bash(gh release create *)", "Bash(shipit complete *)"] } }
```

`Bash(git tag *)` also blocks `git tag -l`, and `Bash(shipit complete *)` also blocks the lead's dry
run, so a project with that rule has the owner run the dry run. A prefix rule misses other forms
(`git push origin HEAD:main`, an MCP tool): it is a guardrail, not a guard.

## Sessions

Start the lead in the project folder with `claude -n "$(shipit session-name <goal>)"` (A parent folder says how from there). The lead confirms the state of the work with `shipit status`, which is the source of truth. Names with a middle dot must be quoted in a typed `@` mention.

## A parent folder

The owner may start Claude Code in a folder that is in no git repository, with the projects below it. ShipIt then works in the project the session has gone to: the lead runs `cd <project folder>` alone in its own Bash call, and after it the gates judge everything as in a session started there. To work in another project, the lead runs the same command for that one.

Work on a goal needs no `cd` there, for a goal in one repository too: each command gets `--goal <goal>`, and each agent names its slice or its goal (The gates, Which repository judges). From inside another repository a goal in one repository still needs the `cd`. So do, from outside their repository, a plain pull request and a reviewer of no slice.

For a goal over several repositories the session stays in the parent folder. Every `shipit` command that takes `--goal` runs there with it and works in the right repository (`shipit pack` too), and `shipit validate` of a form needs none. Only the commands about one folder still need that folder: `shipit check` and the others of the list in [store.md](store.md#which-goals-a-command-means); `shipit status` prints the `cd <worktree> && shipit check` of a slice, and its `worktree:` line names the folder.

An agent whose prompt names no goal gets a line `shipit-repo: <path>`, the repository it works in, relative to the session's folder or absolute. The agent gate judges its start by that repository.

Name the skill and the project in the first message, for example `/shipit:shipit Continue the goal in <project folder>`. Without the skill named, the lead explored the folders first (measured). `shipit session-name <goal>` works only inside a project: run it there first and give its output to `claude -n` in the parent folder, or give any name.

1. Add the permission rules to `permissions.allow` in the `.claude/settings.json` of the parent folder. There are two lists, and a parent folder can need both:
   - for work with no `cd`: run `shipit init --rules-for <parent folder>` once in each repository, and add the rules it prints ([setup.md](setup.md#the-rules-of-a-session-in-another-folder));
   - for work after a `cd` (a plain pull request, a reviewer of no slice): the project's own list, unchanged.

   Copy the deny rules by hand, a `git` one also in its form with `git -C <repository>`. For the second list copy the `permissions.allow` rules of each project's `.claude/settings.json`, and its `permissions.deny` rules too: Claude Code does not read a project's own file in such a session, so a deny rule that is not copied is lost, and nothing says so. In auto mode, in one headless session on Claude Code 2.1.358, a maker and a reviewer of a repository below the parent folder were refused nothing with no allow rule read; neither pushed nor ran `gh pr create`. `shipit init` writes only the project's file. With a private setup the project's rules are in `.claude/settings.local.json`, and `shipit init --private` prints every rule for the parent's own settings.

   For the second list of two projects, one with the check `./test.sh` and one with `npm test` and a deny rule (the other rules of the list are left out here):

   ```json
   {
     "permissions": {
       "allow": ["Bash(shipit *)", "Bash(git status *)", "Bash(./test.sh *)", "Bash(npm test *)"],
       "deny": ["Bash(gh pr merge *)"]
     }
   }
   ```

   The joined list holds for the whole session, so each project also gets the other's check commands and deny rules.
2. Trust the parent folder once: start `claude` there and accept. In an untrusted folder the allow rules are not read; a deny rule there still holds.
3. Trust each project once: start `claude` in it and accept. Claude Code refuses an isolated agent (the work reviewers) in a project that was never trusted.

**What was measured.** Headless on Claude Code 2.1.347; the logs of the owner's interactive sessions agree with the first two.
- A `cd <project folder>` of the main session, alone in its call, holds for the calls after it, and so does one with a command after `&&`. The `cwd` of a hook event follows it; `CLAUDE_PROJECT_DIR` stays the folder the session started in.
- A subagent, a nested one too, starts in the folder the main session is in at that moment. Its own `cd` does not hold.
- An agent continued with `SendMessage` wakes in the folder the main session is in now. The PreToolUse hook sees the call, with the agent's id in `tool_input.to`.
- The project's `.claude/settings.json` is not read, not after the `cd` and not with `--add-dir`. The same list in the parent's file works unchanged when the parent folder is trusted.
- A deny rule that is only in the project's file did not stop the command in a session started in the parent folder; copied into the parent's file it did. In an untrusted folder a deny rule held, while the allow rules were not read.
- An isolated agent is refused by Claude Code in a project that was never trusted.

**Known gaps of a parent folder.**
- Where the plugin has no `shipit` that runs (Install), the launcher judges the folder the session started in, so a `shipit:` agent started from a parent folder passes with no gate, also after the `cd`.
- A message is judged only by an agent id that this session's ledger holds. One to an agent's name passes, and so does one in a session with a new id (a fork), or after another session has started and removed a ledger older than a week.
- A message that a subagent sends was not measured: the gate judges the folder its hook event names.
- A session that was already running when the plugin gained this hook does not have it.
- A session that was never in a project leaves no run records there.

The next three were seen in live headless sessions with the hooks on (Claude Code 2.1.358), in manual permission mode (`default`), with the rules of `shipit init --rules-for` given by `--settings`.

- In a repository that is not below the parent folder, Claude Code refused `cd <its worktree> && ...`, in the main session and in a reviewer: it `may only change directories to the allowed working directories`. A permission rule did not lift this. A maker runs its tests and `shipit check` in that form (Parallel makers); a maker was not run there. So start the session in a folder above all the repositories.
- A reviewer in such a repository was also refused a file read in its worktree: `Path is outside allowed working directories`.
- All three reviewers seen of a repository below the parent folder wrote their worktree path in full. In manual mode two were refused `git -C <path> log`: the printed `git` rules of that repository hold the path from the parent folder. The third, in auto mode, was not refused.

## Parallel makers

The makers of the slices of a wave run at the same time: the main lead starts one slice lead for each slice, and each slice lead starts the makers of its own slice, one after the other. A slice has one worktree, at `.shipit/wt/<goal>/<slice>` under the top of the main working copy: `shipit start` makes it. A maker is started without isolation and its prompt names that worktree, because the worktree hook is given only the name `agent-<id>`: it cannot tell which slice a new worktree is for when starts overlap. A git hook checks the commits made in the worktree against the slice branch.

1. The slice lead runs `shipit start` for its slice. Nobody makes another worktree for a slice: git refuses a branch that two worktrees hold, so no other working copy may hold the slice branch (the gate refuses a maker while one does).
2. The slice lead starts each maker without isolation, with `run_in_background: false` (Nested agents says what comes of it), with the worktree's path `.shipit/wt/<goal>/<slice>` in the prompt (relative to the top of the main working copy, where the slice lead runs; from a folder outside the repository the path from there, as the `worktree:` line of `shipit status` gives it) and a prompt line `shipit-branch: slice/<goal>/<slice>`.
3. The Bash tool starts each call of a subagent in the folder the main session was in when it started the agent, which is not always the folder the session was started in, and a `cd` of the agent does not hold for its next call (measured headless on Claude Code 2.1.332 and 2.1.347; logs of interactive sessions agree with both). So a path in a prompt is read from the folder the session is in when the agent starts: the top of the main working copy, or a folder outside the repository, where the path is the longer one of point 2 (A parent folder). The maker runs git as `git -C .shipit/wt/<goal>/<slice> <command>` and any other command as `cd .shipit/wt/<goal>/<slice> && <command>`, both with the path its prompt gives, which the permission list allows (from another folder the list of `shipit init --rules-for`). In manual mode Claude Code refused this `cd` form in a repository that is not below that folder (A parent folder, Known gaps of a parent folder). It never runs `cd <worktree> && git ...`: Claude Code refuses that itself (issues 96 and 110). Its first command is `cd .shipit/wt/<goal>/<slice> && shipit pre-commit`, which exits 1 off the slice branch and warns on a detached HEAD. The worktree is already on the branch, so there is no `git switch`. On a refusal or a warning the maker reports and stops.
4. One maker makes all steps of the build plan and commits step by step. When it ends before the last step, a new maker goes on from the first step that is not done. Its last step runs `shipit check` in its worktree.
5. No worktree is freed between makers: the next maker of the slice, started when the one before has ended, works in the same worktree. The worktree of a reviewer outside its repository (The gates) is freed by the slice lead once the reviewer's form is stored, also after a start that failed: `git -C <repository> worktree remove <whole path> --force`; it has no branch. `shipit status` names the worktree of each ended agent and of each shipped slice, with its size and the command that removes it.

A slice lead never continues a maker or a reviewer with `SendMessage`: it starts a new one with what it needs.

**The record.** The agent hooks write one append-only file, `<user folder>/shipit-makers.jsonl` (docs/store.md, The user folder), shared by every repository on the machine. Every line is one JSON object that starts with `"repo"`, the git common directory of its repository, and a command reads only its repository's lines. The repository is the one that judged the start: for a slice its own, from whatever folder the agent was started and wherever the session is when it stops. The notice that the hooks are not loaded reads every line of `sessions.jsonl` and, for a session not there, of this file, since a session id is unique on the machine: an `admitted` line of the session, written before its agent starts, stops the notice. A line is written whole, under the record's lock, so parallel writers never mix:

| Line | Written by | When |
|---|---|---|
| `{"event":"start","session":…,"call":…,"branch":…}` | `shipit claude-agent-gate` | under the session's lock, when the gate admits a `shipit:maker` whose prompt names a local slice branch; the running-maker rule reads it |
| `{"event":"failed","session":…,"call":…}` | `shipit claude-agent-count` | when the Agent call of a `shipit:maker` fails, so its `start` line claims nothing |
| `{"event":"admitted","session":…,"call":…,"role":…,"model":…,"effort":…,"label":…,"goal":…,"slice":…,"owner_model":false,"time":…}` | `shipit claude-agent-gate` | once the gate admits the start of a role, under the session's lock; `effort`, `goal` and `slice` are left out when unknown; `owner_model` is true when an owner note admitted it |
| `{"event":"run","session":…,"call":…,"agent":…}` | `shipit claude-agent-count` | after the Agent call of any role, with the new agent's id |

The call id pairs a `run` line with its `start` and `admitted` lines, in any order. The `admitted` line is proof that later checks read, so it fails closed: when it cannot be appended, the gate removes the reservation it just wrote (the slot frees at once) and refuses the start. The maker's `start` line is written under the same lock, right after the reservation, and fails closed the same way.

**The commit hook.** `shipit init` adds a pre-commit hook next to the pre-push hook, with the same guards: `shipit pre-commit` runs only where ShipIt is installed. A commit in a slice's worktree (`<project>/.shipit/wt/<goal>/<slice>`) on any branch but `slice/<goal>/<slice>` is refused, and every other commit passes. A detached HEAD (a rebase stop, an amend) is a warning, not a refusal.

In a ShipIt project (a committed or private setup, as `shipit setup` reads it), a commit on the base branch `gate.base` is refused too, in any folder. The lead only fast-forwards the base (a fast-forward runs no pre-commit hook), so this is how the rule that a lead never commits is checked. The hook cannot tell the owner from the lead: the owner's own commit there passes with `git commit -n` (skip hooks).

**Limits.**
- A guardrail, not security: an agent can skip the hook with git's no-verify option, or edit the record file. The reviews and the receipt still judge the commits. Only `shipit complete` removes lines from the record (the goal's own).
- The hooks that `shipit init` adds are off in a slice's worktree when they are not there. A `lefthook-local.yml` lives only in the main working copy. A new hooks file that is not committed is missing from the worktree, which git makes from the commits (`shipit init` says so). husky's `.husky/_` is generated by `husky install`, so a worktree has none.
- The hook sees only a commit made in the worktree itself. `git -C <main working copy>`, a `cd` to the main working copy, `git worktree move` and `-c core.hooksPath=…` all go round it.
- A hook that `shipit init` cannot add safely (a lefthook setup it does not write, a hook with `exit` or `exec`, a hooks folder outside the project) is printed with its reason, not written; until the owner adds it, the commit check is off there.

## The WorktreeCreate hook

`shipit claude-worktree-create` runs on Claude Code's WorktreeCreate event and replaces Claude Code's own worktree making for every isolated agent (the work reviewers), for a session Claude Code starts in a worktree of its own, and for the EnterWorktree tool, with the same path and branch as Claude Code gives. It reads one event from stdin and prints the path of the worktree as the only line of stdout. It decides no tool and refuses nothing: when it prints no path, Claude Code fails that one start. It never hands out a slice's worktree: the event carries a name and no slice, so a maker works in the slice's worktree by its prompt (Parallel makers). Nor does it make the worktree of a reviewer outside its repository: that one starts without isolation, and the agent gate makes it (The gates).

The path (Claude Code's own, measured on 2.1.327, not a contract) is `<top>/.claude/worktrees/<name>` on a new branch `worktree-<name>` from `HEAD`, always under the main working copy, so `shipit status` finds it. A name is plain when it is 1 to 200 bytes of segments of letters, digits, `.`, `_` and `-` separated by `/`, no segment empty, `.` or `..`, and none starting with `.`. The same holds outside a ShipIt project and with `CLAUDE_PLUGIN_DATA` unset. A failure goes to stderr with exit 1 and fails that one start; an event with no `name`, or an argument, is a usage failure (exit 2), and so is a `cwd` outside git.

Where the plugin has no `shipit` that runs, the launcher `bin/shipit` makes the default worktree with git alone and prints its path. With no `name` it exits 0 and prints nothing, as every other hook then.

**Limits.**
- `.worktreeinclude` is not processed while the hook is on.
- Claude Code removes no subagent or workflow worktree the hook made, and deletes no `worktree-<name>` branch, also in projects that are not ShipIt projects (the plugin's hook table acts in every project that loads the plugin). A worktree session's exit and ExitWorktree still remove theirs. `shipit status` names only the worktrees of agents that left a run line.
- `shipit complete` removes the clean worktrees and the local branches of the goal's shipped slices; one with changes is kept, so its branch stays, and the goal has left the store, so `shipit status` no longer names it.
- The printed `git branch -d worktree-agent-<id>` is refused when that branch is not merged into the current one.
- `shipit status` names the worktree of a shipped slice only: that of a split or abandoned slice is never named, and `git branch -d slice/<goal>/<slice>` is refused while it holds the branch; the owner removes it with `git worktree remove`.
- The default worktree is made from `HEAD` of the session's folder; which commit Claude Code bases its own worktrees on is not measured.
- The running-maker rule reads the session's ledger and the record: two sessions that start makers of one slice are not told apart, and git does not stop the second. It does not see a foreground maker once it has started: its `run` line comes when the call ends. A headless run starts every maker so, and there the rule holds only until the maker's `SubagentStart` (an interactive session launches it in the background, where the `run` line comes at once). After that two things guard the slice: its slice lead waits for the maker's result, so it starts no second maker, and the gate refuses a second slice lead of the slice in the session (not one that waits with its turn ended: Limits). A slice lead started in the foreground is not seen by that rule.
- A worktree that Claude Code left locked is named with `git worktree remove <path> -f -f` (git needs force twice for a locked one; the force after the path fits the permission rule `Bash(git worktree remove .claude/worktrees/*)`).
- A resumed agent's worktree is locked and has a run line, so `shipit status` may name it while it runs again: check that no agent runs there before removing a locked worktree.
- The permission list has no rule that removes a worktree under `.shipit/wt`: the command that removes a shipped slice's worktree is for the owner.

## Skills

The plugin has five skills. The owner types them as `/shipit:shipit`, `/shipit:shipit-roadmap`, `/shipit:shipit-slice`, `/shipit:shipit-test-drive` and `/shipit:shipit-review` (the bare name works unless another command has it). An agent with the `Skill` tool (the main lead) loads them by itself; the slice lead gets `shipit-slice` and `shipit-review`, and the tester `shipit-test-drive`, through the `skills` line of its role file. No skill sets `disable-model-invocation`, because an agent starts each of them at some point. The owner's view is `docs/guide.md`.

**Roles.** Every agent a skill starts is a named role of the plugin, so the screen shows `shipit:maker` and not a general agent; the one exception is the plain maker of a plain pull request (Known gaps). The `tools` line of each role file is checked by `tests/claude-plugin.bats`:

| Role | `tools` |
|---|---|
| `shipit:planner`, `shipit:maker`, `shipit:tester`, `shipit:work-reviewer` | `Read, Grep, Glob, Bash, Write, Edit` |
| `shipit:reader` | `Read, Grep, Glob, Bash` |
| `shipit:scout` | `Read, Grep, Glob, Bash, Write` (one file, the facts file its prompt names: the role's text holds that limit, no check does) |
| `shipit:plan-reviewer` | `Read, Grep, Glob, Bash, Write` (one file, its form in the drafts folder: the role's text holds that limit, no check does) |
| `shipit:model-scout` | `Read, Grep, Glob, Bash, WebSearch, WebFetch` |
| `shipit:slice` | all tools |

Only `shipit:slice` may start agents: leaving `Agent` out of `tools` is what stops the others. Every start passes the `model` and `effort` of its role's default (or a choice the role allows) and the label; role files hold neither (The gates, Role start).

**Known gaps.**
- The plain pull request of the `shipit` skill starts one plain agent given the text of `agents/maker.md`, isolated, which makes `plain/<name>`, because the agent gate admits `shipit:maker` only on a slice branch. The agent gate does not see an agent started as a plain agent: that maker is not role-checked against `agents.roles.maker.models`, not recorded, and not held to its branch by the commit hook.
- Nothing checks what a maker or a work reviewer runs or writes after it has started. The agent gate decides only where it starts. So a started agent can still write outside its worktree, the main working copy included. The lead (the owner's session, with no agent type) is not judged. The permission list is the only check on a call. ShipIt guards the proof, not the working copy, and has no sandbox of its own: confining a started agent is the harness's job, such as Claude Code's own sandbox.
- The rule `Bash(git checkout slice/*)` holds for every agent of the session: run in the main working copy, `git checkout slice/<goal>/<slice> -- <path>` overwrites the owner's file there. No skill or role file names that plain form: a maker uses `git -C .shipit/wt/<goal>/<slice> checkout slice/...`.
- With `--permission-mode acceptEdits` the harness also accepts `mkdir`, `touch`, `mv` and `cp` inside the project with no rule, so an agent with no file tool, such as the reader, can still overwrite a file of the main working copy; its text forbids it, and nothing checks it.
- The form scan reads only the text of the role files, the skills and the forms. A form an agent makes up where no text names one is still refused by the harness's own check in a headless run, and asks in an interactive one.
- Outside a ShipIt session (no plugin loaded) the lead's own agents show as general ones.

**How slices run.** One way: the main lead (the owner's session) starts one slice lead, `shipit:slice`, in the background for each slice of a wave, and a single slice is a wave of one. For a goal of two or more slices a slice lead for each one, also for a slice that waits, first writes its build plan only and ends as build plan ready; one scout writes the facts file before them, and one plan reviewer checks after them that the build plans agree. The goal's `main lead:` line of `shipit status` names a slice to make once each slice it follows has shipped, or once the only one left is ready to ship (it is then made on that one's branch: check.md, A slice that stands on another), and before the first start says `once the build plans agree`. A slice with no build plan that waits, or whose goal has no started slice, it names `for the build plan only`, whatever places are free. The slice lead runs its slice from the build plan to the open pull request and starts every agent of it. It ends with one short message: build plan ready, ready, next phase, blocked or stopped. Before that it may say `waiting on <agents>` (Nested agents). Next phase comes after its `shipit start` and before each fix round's maker: the main lead then starts a new slice lead for the same slice at once, so that no slice lead reads a long history again. The main lead waits for the merge, asks the owner, or settles the cause, and may continue the slice lead with `SendMessage`. The gate refuses a second slice lead of a slice while the first still runs. Each maker is started without isolation and works in its slice's worktree (Parallel makers). The Agent tool of Claude Code 2.1.327 has no `cwd`: an agent it starts works in the folder the main session was in at that moment (measured), unless it is started with isolation. The maker of a plain pull request is a plain agent in an isolated worktree on `plain/<name>`.

**Nested agents.** Measured with the plugin loaded:
- A slice lead starts every agent with `run_in_background: false` and never continues an ended one. Whether that is honoured depends on the mode (measured on 2.1.358 with general-purpose agents, a main session, one agent and its own agents).
  - Interactive: the Agent tool has no `run_in_background` parameter. A call with `false` is accepted and ignored, and returns at once with `Async agent launched successfully`. The starting agent ended its turn, and each result then woke it, with one nested agent and with two side by side. The main session got no notice until the starting agent had finished.
  - Headless (`claude -p`): `false` works, two side by side too: the reports are the Agent calls' results. With `true` the results went to the main session and the starting agent never resumed (also measured on 2.1.347).
  - Interactive, real `shipit:slice` leads with a `Poll` tool (goal several-repos, 2.1.358): their calls with `false` only said launched, they waited with `Poll` inside their turn, and each result came back to them.
  - So a slice lead whose call only says the agent was launched waits with `Poll` inside its turn where it has that tool, and else ends its turn with `waiting on <agents>` and goes on when the result wakes it (`agents/slice.md`). The main lead does not start it again in this session, and passes on, with `SendMessage`, a result of the slice lead's agent that comes to the main session instead. Only the main lead asks for background agents and continues them.
  - Seen by a reviewer in the logs: a slice lead of another project ended its turn to wait, and each result woke it. Not measured: a real `shipit:slice` run headless; other versions.
- Nested agents carry the `session_id` of the main session, and `SubagentStart` carries the `agent_type`, `shipit:slice` for a slice lead (headless, 2.1.347). So one ledger counts them all, and it knows which are slice leads. A `Stop` of the main session lists its background agents, each with its id, but not an agent that a slice lead started in the foreground (headless, 2.1.347). Whether it lists an agent that a slice lead started in an interactive session, where it runs in the background, is not measured.
- The agent cap counts nested agents: an agent started by an agent holds a place. `agents.parallel.agents` is to be sized for the widest moment of a session: at the full level a slice lead runs two reviewers at once. A slice lead whose agent finds no free place ends as stopped.
- The review gate fires for an agent started by an agent, so the slice lead passes the `shipit-branch:` line.
- By default Claude Code allows three layers of agents. Only `shipit:slice` has the `Agent` tool; setting `CLAUDE_CODE_MAX_SUBAGENT_SPAWN_DEPTH` to 2 closes the third layer for every other agent too.
- A slice lead cannot ask the owner. A decision point ends it as blocked. Its final message carries the decision point, which it also writes to `.shipit/td/<slice>/question.md`, so a closed session does not lose it. The main lead asks the owner and sends the answer to the same slice lead, or to a new one in a new session. While the file of an open slice holds text, the goal's `main lead:` line of `shipit status` says `ask the owner: <path>`. Before the first start of a goal of two or more slices it says so only once every slice has a build plan that counts or a question of its own, so that all questions come together. It never says so for a slice that is merged and not logged as shipped, or for a goal that still needs the choice between one slice and a roadmap; after the first start, also not for a slice with a ready build plan that waits for another one and has no branch. Status cannot know that the owner has answered: the line stays until the slice lead empties the file. Status also cannot see that a slice lead ended as stopped: the line still says to start or continue it, so the slice lead's final message comes first. The path names no goal, so when two open goals have a slice of the same name, the line of each shows the question.
- Seen in goal v0-2: about 25 slice leads ran planners and reviewers as nested agents. Seen on 2.1.347 (headless): a `shipit:planner` that wrote the build plan and returned to its slice lead (twice), and a maker that was started nested, whose end was not seen. Not yet seen nested to its end: a maker in its slice's worktree, a work reviewer with `isolation: "worktree"` and the freeing of its worktree, the reader and the tester.

**Pushes, pull requests and the store.** A skill pushes only `git push -u origin slice/<goal>/<slice>`, and the `shipit` skill's plain pull request `git push -u origin plain/<name>`, each alone in its Bash call, and opens the pull request with `gh pr create --title <title> --body-file <file>` (a plain pull request adds `--head plain/<name>`). No hook stops a gh write: the skills' rule, to post to a pull request only when the owner says yes, is prose. Store files go in with `shipit store put`, because the store is in the user folder, outside the project: a file-tool write there asks, and Claude's sandbox may refuse it, while `Bash(shipit *)` allows the command.

### Permissions the skills need

The skills run commands and write files. In a headless run (`claude -p`) every question becomes a refusal, so give the permissions first. `shipit init` writes this list to `.claude/settings.json` at the root of the project, never over an existing one, with your base branch for `main`, a rule for the `--test` command for `./test.sh`, and no program rule; the file goes in the adoption pull request ([adopt.md](adopt.md)). Or give the same rules with `--allowedTools`. Claude Code's file tools cannot write `.claude/settings.json` (it protects it, also with `--permission-mode acceptEdits`); a command run in Bash can, which is how `shipit init` writes it. Replace `./test.sh` with your project's own test command, `./greet.sh` with its program, and `main` with your base branch. The skills read and search with the Read, Grep and Glob tools. Where a session has no Grep or Glob tool they use `git grep`, `grep` or `find`; the last two need no rule (measured headless on Claude Code 2.1.347), so the list has none for them. An installed plugin is read from its cache folder, as the last rule shows; a plugin loaded from a folder of your own needs `Read(//<plugin folder>/**)` instead (`//` starts an absolute path).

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
      "Bash(git -C .shipit/wt/* status)",
      "Bash(git -C .shipit/wt/* status *)",
      "Bash(git -C .shipit/wt/* diff)",
      "Bash(git -C .shipit/wt/* diff *)",
      "Bash(git -C .shipit/wt/* log)",
      "Bash(git -C .shipit/wt/* log *)",
      "Bash(git -C .shipit/wt/* show)",
      "Bash(git -C .shipit/wt/* show *)",
      "Bash(git -C .shipit/wt/* grep *)",
      "Bash(git -C .shipit/wt/* add *)",
      "Bash(git -C .shipit/wt/* commit *)",
      "Bash(git -C .shipit/wt/* rm *)",
      "Bash(git -C .shipit/wt/* mv *)",
      "Bash(git -C .shipit/wt/* checkout slice/*)",
      "Bash(git switch --detach *)",
      "Bash(git switch main)",
      "Bash(git merge --ff-only origin/main)",
      "Bash(git -C .shipit/wt/* rebase origin/main)",
      "Bash(git -C .shipit/wt/* rebase --continue)",
      "Bash(git -C .shipit/wt/* rebase --abort)",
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

**Editing files and branches.** The list has no `Edit` rule. Add `--permission-mode acceptEdits` to each headless run (`claude -p --permission-mode acceptEdits ...`), which lets the session edit the files of the project, its worktree, `.shipit/td/` and `.shipit/drive/`, and nothing outside them; in an interactive session the owner accepts the edits. The list holds `git switch -c adopt/*` and `git switch -c plain/*`, so that an agent can make an adoption branch (`adopt/shipit`, `adopt/hooks`) or the branch of a plain pull request (`plain/<name>`), and no other; `git push -u origin adopt/*` pushes an adoption branch, like every rule of this list only in a trusted folder (Trust and headless runs below); `shipit start` makes the slice branches itself. The Bash tool starts each call of a maker in the main folder, so a maker runs git as `git -C .shipit/wt/<goal>/<slice> <command>` and any other command as `cd .shipit/wt/<goal>/<slice> && <command>`; Claude Code refuses `cd <path> && git ...` (issues 96 and 110). The `git -C .shipit/wt/*` rules and `cd .shipit/wt/*` are for these two forms; the rules with no `*` at the end are there because `status *` does not match a plain `status`. With `checkout slice/*` a maker carries the files of a slice that was over the cap onto a new part, and puts back a file it changed. Plain `push`, `reset` and `config` in a worktree have no rule. But `*` also matches spaces and `..`, so an odd command can still pass, for example a push that hides behind an allowed word (`git -C .shipit/wt/v1/demo push origin HEAD:main --repo status`): the list is a guardrail, and branch protection of the base is the real guard. No skill or role file names the plain `git switch slice/*` and `git checkout slice/*` any more. `git switch --detach` is for a work reviewer: it takes the change into its own worktree. `git worktree list`, `git worktree remove .claude/worktrees/*` and `git branch -d worktree-agent-*` let the lead find and free the worktree of an ended agent (`shipit status` names those it knows), with `--force` after the path (`git worktree remove .claude/worktrees/agent-<id> --force`): a reviewer may leave files, and the work of an ended agent is in its commits. `git switch main` and `git merge --ff-only origin/main` let the lead bring the local base up to the owner's merge, which `shipit complete` reads; the merge only moves the local base forward to what the owner merged. `git -C .shipit/wt/* rebase origin/main` lets the maker of a slice that merges last rebase it on what the others merged; the three rebase rules end in exact words, never in a `*`, so nothing can follow them; the guardrail sentence above covers the rest. `rebase --continue` and `rebase --abort` let the maker finish or give up a rebase that stops at a conflict. `./greet.sh *` lets the planner, the reviewer and the maker run the project's program from their folder.

**Running the result.** The tester runs the built program from its own folder as `.shipit/drive/<slice>/<program>`, which the rule `Bash(.shipit/drive/*)` allows for any agent of the session, so the folder holds only the built result that the lead put there; a maker runs the project's own check with a rule like the one for `./test.sh`, for example `Bash(./greet.sh *)` for a program `greet.sh`. A maker runs from the worktree, inside the project.

**The worktree.** `shipit start` makes the slice's worktree and names it, at the absolute path `.shipit/wt/<goal>/<slice>` under the top of the main working copy, whatever folder or worktree it ran in: the worktree sits inside the project, where the session may read, write and run commands, so no `--add-dir` is needed (it needs a folder that exists when the session starts, and the worktree is made after). `shipit start` adds `/.shipit/wt/` to `<git common dir>/info/exclude`, so git, and the search tools that read git's ignore rules, skip it in every working copy; nothing is committed. A tool of the project that walks the folder without git's rules (a test runner, a linter) may still see it: add `.shipit/wt` to its own ignore list. Each maker of the slice works there, named by its prompt, and no other working copy may hold its slice branch (Parallel makers).

**The store.** The store is in the user folder, outside the project: a file-tool write there asks, and Claude's sandbox may refuse it; `shipit store put` writes build plans, plan reviews and reviews instead, and `Bash(shipit *)` allows it. A goal or roadmap version is the owner's decision: once the owner approves it, the owner or the lead stores it with `shipit store put goal` or `shipit store put roadmap`, and every put is recorded (docs/store.md).

**Trust and headless runs.** Claude Code reads the project's `.claude/settings.json` only in a folder that was trusted, and a headless run never shows the trust question, so there the list above is not read. Trust the folder once in an interactive session (`claude` in the project folder) before the first headless run. The `adopt/*` push rule is read only in a trusted folder too: in an untrusted one the push asks.

**Starting in a parent folder.** Claude Code does not read the project's `.claude/settings.json` there: see A parent folder.

**Link anchors.** The review's link to a line of a file needs the SHA-256 of the file's path. `shipit diff-anchor <path>` prints it, so the review pipes nothing and needs no hash program: no command in the skills or role files asks.

## Claude's sandbox

ShipIt keeps state of its own in the user folder: `$XDG_DATA_HOME/shipit` when `XDG_DATA_HOME` is an absolute path, else `$HOME/.local/share/shipit`. With Claude's sandbox on, a Bash command can write there only when `sandbox.filesystem.allowWrite` names the folder and the folder exists. Hooks can always write, so a session start in a ShipIt project makes the folder. When a write there fails, the message gives the line to add:

```text
shipit: agent count: cannot make <folder>: <why>. If Claude's sandbox refused it, add this to ~/.claude/settings.json: "sandbox": {"filesystem": {"allowWrite": ["<folder>"]}}
```

In `~/.claude/settings.json`, with the folder written in full:

```json
{ "sandbox": { "filesystem": { "allowWrite": ["/home/<you>/.local/share/shipit"] } } }
```

A file that already has a `sandbox` key gets `allowWrite` merged into it. Without the sandbox (the default), nothing is needed. Measured on Claude Code 2.1.347.

## Limits

Known, and not caught:

- agents started outside the `Agent` tool, and a reviewer continued after the work changed;
- resumed agents and teammate messages count towards the cap but are never refused, and Claude
  Code's own internal agents may count too; without a list of background tasks at a `Stop`, or with
  one that misses an id, a lost `SubagentStop` stays counted until the session starts again or is
  resumed;
- a `Stop` of the main session does not list the agents that a slice lead started in the foreground,
  so while it lists a slice lead that is counted, no other agent is dropped: a place held by a lost `SubagentStop`
  stays taken until a `Stop` that lists no slice lead, and fewer than `agents.parallel.agents` can
  start until then;
- a slice lead that waits on its agents with no `Poll` tool has ended its turn. What the hooks see then was not measured. If `SubagentStop` fires, its place is freed while it waits: a second slice lead of its slice is admitted, or another slice's, and the number can be passed when it wakes (it is counted again only if `SubagentStart` fires, and is never refused). A maker launched in the background still holds its slice in the same session, unless a `Stop` of the main session does not list it: with no slice lead counted, a `Stop` drops it after 120 seconds, and a second maker of the slice is then admitted. A `SendMessage` to the waiting slice lead is judged as to any agent: it passes from its project;
- if a slice lead's own `SubagentStart` is lost, the slice lead stops counting after 120 seconds: a
  second slice lead of its slice can start, and a `Stop` can drop the agents of the first one;
- a second slice lead of a slice also passes in the short time between the first one's
  `SubagentStart` and its `run` line;
- a session that runs for more than a week loses its count when another session starts;
- a session started outside a ShipIt project that later works inside one: the gates judge the
  folder of each event, a launcher with no `shipit` to run judges the folder the session started in (A
  parent folder);
- a plain pull request, and a reviewer of no slice, still need the `cd` to their repository;
- `shipit status` counts the slices of each repository by itself, so for a goal over several repositories it can name a
  slice lead that the agent cap then refuses, because the count of the gate is of the whole session (The gates, Agent cap);
- in a parent folder an agent that is no ShipIt role is not judged, though it is counted once the session
  has a count;
- in a parent folder the rules of `shipit init --rules-for` do not cover every command in manual mode
  (A parent folder, Known gaps of a parent folder). Not measured in a live session: a maker with
  these rules in manual mode, in any repository; a slice lead started from a parent folder; one session
  that runs a whole goal; auto mode in a repository that is not below the parent folder; and, from a
  parent folder, the slice push, `gh pr create` and the worktree removal;
- an agent gate that hangs blocks the start until Claude Code stops the hook after 120 seconds;
- a reviewer's worktree whose start failed after the gate made it stays until the lead frees it, and
  `shipit status` names it only once the slice has shipped;
- a session run with the bare option skips the plugin's hooks.

For merges, pushes and tags, see Merging, pushing and tags.
