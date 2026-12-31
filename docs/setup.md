# The setup file

ShipIt reads one file per project: `.config/shipit.toml` at the top of the repository, written in
[TOML](https://toml.io). Comments are allowed in it. No
environment variable changes any value in it. The schema is checked in full
whenever a command reads the file. `shipit init` writes the starting setup, `agents.parallel` included.

## Example

```toml
version = 1

[gate]
base = "main"
max_files = 60
check = ["nix flake check --print-build-logs"]
setup_files = ["deny.toml", ".gitleaks.toml", ".gitleaksignore", "flake.nix", "flake.lock"]
recheck = true

[gate.environment]
prefix = []

[agents]
max_fix_rounds = 2
order = ["haiku", "sonnet", "opus", "fable"]
other_vendors = []

[agents.roles.lead]
models = ["opus"]
default = "opus:medium"

[agents.roles.slice_lead]
models = ["sonnet"]
default = "sonnet:medium"

[agents.roles.planner]
models = ["opus"]
default = "opus:high"

[agents.roles.build_plan_reviewer]
models = ["opus", "fable"]
default = "fable:medium"
risky = "fable:high"

[agents.roles.maker]
models = ["sonnet", "opus"]
default = "sonnet:medium"

[agents.roles.informed_review]
models = ["opus", "fable"]
default = "opus:high"
risky = "fable:high"

[agents.roles.second_opinion]
models = ["opus"]
default = "opus:high"

[agents.roles.reader]
models = ["haiku", "sonnet"]
default = "haiku:high"
risky = "sonnet:medium"

[agents.roles.tester]
models = ["opus"]
default = "opus:high"

[agents.roles.scout]
models = ["haiku", "sonnet"]
default = "haiku:high"
retries = 1
escalate_to = "sonnet:medium"

[agents.roles.model_scout]
models = ["sonnet"]
default = "sonnet:high"

[agents.parallel]
slices = 5
agents = 10

[packs]
domain = "coding"
addons = ["functional", "property-tests"]

[owner]
max_lines = 30
status_update_max_lines = 10
example_max_lines = 15
decisions = "docs/decisions.md"

[review]
full_paths = ["src/auth/", "src/commands/claude_*.rs"]
light_max_files = 10
lock_files = ["deps.lock"]

[metrics]
keep = true
```

`agents.order` lists the models, lowest first. A model's rank is its place in that list; effort
belongs to a choice (`model:effort`) and is not part of rank. Each role lists the models it may run
on, lowest first like the order, and a default choice; preference lives only in the default and in
the risky choice. The four reviewer roles may also name a risky choice, for a change that needs
more than the default; it is one of the role's models.

## Rules

The file is one TOML document, which is a table of keys (the messages say "object" for a table). Every table in it refuses keys that this page does
not list. Every problem is reported at once, each with its path (for example
`.agents.roles.maker.default`). A value of the wrong type is a reported problem. TOML tells integers from
floats: a float, even `60.0`, is the wrong type where an integer is needed. A TOML integer is at most
9223372036854775807 (2^63 - 1); a larger one, or a key written twice, makes the file not valid TOML.

| Path | Rule |
|---|---|
| top level | A table with exactly the keys `version`, `gate`, `agents`, `packs`, `owner`; all are required, and optionally `review` and `metrics`. |
| `version` | The integer `1`. |
| `gate` | Exactly `base`, `max_files`, `check`, `environment`, and optionally `setup_files` and `recheck`: what `shipit check` reads. |
| `gate.base` | A branch name, as `git check-ref-format --branch` accepts it: the base branch. Not a revision (`HEAD~1`), not a tag. |
| `gate.max_files` | An integer, 1 or more: the size cap for one change, in changed files. |
| `gate.check` | An array of non-empty strings: the check commands. It may be empty (a new project's first day). Each command runs with `SHIPIT_MERGE_BASE` (the commit where the slice left the base), `SHIPIT_BASE_TIP` (the commit the base branch is at, whose `gate.setup_files` judges the slice) and `SHIPIT_CHECK` (the command's own text, as written here) in its environment, and `SHIPIT_RECHECK`: `1` under `shipit recheck` (both modes), `0` under `shipit check`. Under `1` no command reads the user folder: `shipit coverage` does not read the slice's goal there, and no `shipit` command prints the notice that the hooks are not loaded; `shipit recheck` itself never prints it either. A check command that calls `shipit` needs it on PATH: the Claude Code plugin's `bin/` puts it there in Claude sessions, the action does in CI, and in a terminal you install it or use the plugin's `bin/shipit`. |
| `gate.environment` | Exactly `prefix`: an array of non-empty strings, the command prefix that enters the project's tool environment (for example `["nix", "develop", "--command"]`, `["mise", "exec", "--"]`, `["devbox", "run", "--"]`); an empty array means none. Each check runs as `<prefix…> bash -c "<command>"`. |
| `gate.setup_files` | Optional; default an empty array. An array of paths inside the repository, written like `deny.toml` or `conf/` (relative, normal, no glob; a path holds itself and everything below it, so `conf/` and `conf` are one path). A path is matched by name, never by what it resolves to: list the real file, not a symlink to it, and for a path inside a submodule list the submodule's path (`vendor`, not `vendor/deny.toml`), because git shows the submodule as one name. A change to a folder above a listed path (a symlink or a submodule taking its place) counts as a change to the listed path. They are the files the checks' own tools read: a change to one counts as a change to the setup file, because a slice could otherwise weaken its own checks through them (an advisory added to the ignore list of `deny.toml`, a fingerprint in `.gitleaksignore`, a fake tool in the dev shell of `flake.nix`). The list that applies to a slice is the base branch's, never the slice's own, so a slice cannot drop a file from the list to escape it; adding or changing `gate.setup_files` is itself a setup change. |
| `gate.recheck` | Optional; default `true`. `true` or `false`: whether CI rechecks the pull requests. When it is `false`, every pull request summary says "checked locally, not rechecked"; `shipit init --no-recheck` writes it and offers no CI job. `shipit status --summary` reads it from the base branch's setup, so a slice cannot change its own summary line. If you turn CI on later, merge the CI job first and this key after it, so that the summary never claims a recheck that does not run. Message: `.gate.recheck: must be true or false`. |
| `agents` | Exactly `max_fix_rounds`, `order`, `roles`, and optionally `other_vendors` and `parallel`. A table with `tiers` or `effort_cap` and no `order` is the 0.1.0 shape (see The 0.1.0 shape, below). |
| `agents.max_fix_rounds` | An integer, 0 or more. |
| `agents.order` | A non-empty array of model names, lowest first, none twice. A model name is a non-empty string with no space, no control character, no `:` and no `@`. Messages: `.agents.order: must be a non-empty array of model names`, `.agents.order[<i>]: must be a model name, written like sonnet`, `.agents.order[<i>]: must not repeat an earlier model`. |
| `agents.other_vendors` | Optional; default an empty array. The models of other vendors: an array of model names, none twice, none also in `agents.order` (a name in both lists is refused). A review by one of them counts as independent. Messages: `.agents.other_vendors: must be an array of model names`, `.agents.other_vendors[<i>]: must be a model name, written like sonnet`, `.agents.other_vendors[<i>]: must not repeat an earlier model`, `.agents.other_vendors[<i>]: must not also be in agents.order`. |
| `agents.roles` | Exactly these eleven roles: `lead`, `slice_lead`, `planner`, `build_plan_reviewer`, `maker`, `informed_review`, `second_opinion`, `reader`, `tester`, `scout`, `model_scout`. Sessions that ShipIt drives take the default of the role they play, so they have no table. The main lead starts each slice lead (`shipit:slice`) on `slice_lead`, and the agent gate checks its model like any other role's. Each role is a table with exactly the keys below. |
| `agents.roles.<role>.models` | A non-empty array of models of `agents.order`, lowest first like the order, none twice. Messages: `.agents.roles.<role>.models: must be a non-empty array of model names`, `.agents.roles.<role>.models[<i>]: must be a model in agents.order`, `.agents.roles.<role>.models[<i>]: must not repeat an earlier model`, `.agents.roles.<role>.models[<i>]: must come later in agents.order than the model before it` (reorder the list; one line for each model placed below the one before it). |
| `agents.roles.<role>.default` | A choice, written `model:effort` with the effort on the scale `low`, `medium`, `high`, `xhigh`, `max`; its model is one of the role's `models`. There is no cap on effort. Messages: `.agents.roles.<role>.default: must be written model:effort, like sonnet:medium`, `.agents.roles.<role>.default: must name a model in agents.roles.<role>.models`. |
| `[agents.roles.<role>]` `risky` | Optional, and only for `build_plan_reviewer`, `informed_review`, `second_opinion` and `reader`: the choice for a change that needs more than the default. Its model is one of the role's `models`. Messages: `.agents.roles.<role>.risky: must be written model:effort, like fable:high`, `.agents.roles.<role>.risky: must name a model in agents.roles.<role>.models` (add the risky model to the list); on any other role it is an `unknown key`. |
| `agents.roles.scout.retries` | An integer, 0 or more: `.agents.roles.scout.retries: must be an integer of at least 0`. The scout also requires `escalate_to`. |
| `agents.roles.scout.escalate_to` | A choice: its model is one of the scout's `models` and comes later in `agents.order` than the model of its default. Messages: `.agents.roles.scout.escalate_to: must be written model:effort, like sonnet:medium`, `.agents.roles.scout.escalate_to: must name a model in agents.roles.scout.models`, `.agents.roles.scout.escalate_to: must name a model above the default's in agents.order`. |
| `agents.parallel` | Optional; when it is missing the defaults below hold. A table with only `slices` and `agents`, both optional. An empty `[agents.parallel]` and a missing one mean the same caps, but `check` counts adding or removing the table as a change of `agents.parallel`. |
| `agents.parallel.slices` | An integer, 1 or more; default 5: the cap on slices running in parallel, and on the slice leads (`shipit:slice`) running at once in a session, whatever repositories they work in. For a goal over several repositories each start is held against the limit of its slice's repository, so the lowest limit can delay the slices of the others ([claude-code.md](claude-code.md#the-gates)). |
| `agents.parallel.agents` | An integer, 1 or more; default 10: the cap on all other agents running in parallel, counted for the whole session, as for `agents.parallel.slices`, so here too the lowest limit can delay the other repositories; slice leads do not count here. |
| `packs` | Exactly `domain`, a non-empty string, and optionally `addons`. Any other key, the `skill` and `model` of 0.2.0 included, is an `unknown key`. |
| `packs.addons` | Optional; default an empty array (no add-on). An array of the add-on names this binary holds, `functional` and `property-tests`, none twice; each adds rules for the code to the domain pack, and `shipit pack` prints them after it. Adding or removing the key counts as a change of `packs.addons` for `shipit check`, as for `owner.example_max_lines`, although an empty array means no add-on. A binary that does not hold a named add-on refuses the setup, so a project names an add-on only once the binary of its base branch and of its CI holds it. Messages: `.packs.addons: must be an array of add-on names`, `.packs.addons[<i>]: must be an add-on of this binary: functional, property-tests` (also for an item that is not a string), `.packs.addons[<i>]: must not repeat an earlier add-on`. |
| `owner` | Exactly `max_lines` and `status_update_max_lines`, and optionally `example_max_lines` and `decisions`; the three limits are each an integer, 1 or more. `status_update_max_lines` is not above `max_lines`. `max_lines` is the most lines any message to the owner may have, not counting example blocks. `status_update_max_lines` is the most lines a progress update to the owner may have. |
| `owner.example_max_lines` | An integer, 1 or more; default 15: the most lines all the example blocks of one message to the owner may have together. An example block is a fenced block whose info string is exactly `example` (a fence of three or more backticks or tildes, indented by at most 3 spaces). Its lines count here and not toward `max_lines`; its two fence lines count here too, so an empty block is not free. It may be above `max_lines`. Adding or removing the key counts as a change of `owner.example_max_lines` for `shipit check`, as for `agents.parallel`, although a missing key means the default. A setup without the key means 15, so a setup written before the key existed stays valid. |
| `owner.decisions` | Optional; no default. The path of the project's decisions file, inside the repository, written like `docs/decisions.md` (relative, normal, no glob). When it is set, `shipit complete` lists the owner decisions of the goal and asks the owner whether each is in that file; without the key ShipIt never mentions decisions. Nothing checks that the file exists or what it holds. `shipit setup` prints `null` for it when it is not set. Over several repositories it is read from each repository, for the decisions of its own slices. Message: `.owner.decisions: must be a path inside the repository, written like docs/decisions.md` (also for a value that is not a string). |
| `review` | Optional; when it is missing the defaults below hold. A table with only `full_paths`, `light_max_files` and `lock_files`, each optional. `shipit status` reads it from the base branch's setup, never the slice's, to set each slice's review level (light or full; see [design.md](design.md), Review levels). Messages: `.review: must be an object`, `.review.<key>: unknown key`. |
| `review.full_paths` | An array of paths, written like `gate.setup_files`, except that a `*` inside one part matches any run of characters but `/` (`src/commands/claude_*.rs`); a `**` is refused, since no pattern crosses a `/`; default an empty array. A change that touches one makes the slice full. They are added to the setup file and `gate.setup_files`, which are always risky. Messages: `.review.full_paths: must be an array of paths`, `.review.full_paths[<i>]: must be a path inside the repository, written like src/ or src/commands/claude_*.rs (no **)`. |
| `review.light_max_files` | An integer, 0 or more; default 10. A change of more files than this is full. Message: `.review.light_max_files: must be an integer of at least 0`. |
| `review.lock_files` | An array of file names, no `/`; default an empty array. A changed file whose last part is one of them is full. They are added to the built-in list: `Cargo.lock`, `flake.lock`, `package-lock.json`, `yarn.lock`, `pnpm-lock.yaml`, `poetry.lock`, `uv.lock`, `go.sum`, `Gemfile.lock`. Messages: `.review.lock_files: must be an array of file names`, `.review.lock_files[<i>]: must be a file name, written like deps.lock`. |
| `metrics` | Optional; when it is missing the default below holds. A table with only `keep`, which is optional. An empty `[metrics]` and a missing one mean the same, but `check` counts adding or removing the table as a change of `metrics`. Messages: `.metrics: must be an object`, `.metrics.<key>: unknown key`. |
| `metrics.keep` | `true` or `false`; default `true`. With `false`, `shipit complete --confirm` deletes `metrics/<goal>.toml` of the user folder too, last, after the issues are made. Before that delete it writes the mark `used/<goal>` in the user folder, which holds the path of the goal's repository, so the name stays taken: `shipit start` and `shipit store put goal` refuse it ([store.md](store.md), Completion record). Over several repositories the record goes, with the mark `used/<goal>` in its place, only when every repository says `false`. Message: `.metrics.keep: must be true or false`. |

## Who reads what

`shipit check` reads `gate.base`, `gate.max_files`, `gate.check`, `gate.environment` and `gate.setup_files` to judge and run the checks, and compares the whole setup with the base branch's, field by field. `shipit verify` reads no setup at all: a receipt is
valid for a tree and nothing else.

`shipit receipt` and `shipit status` rank a review by `agents.order`, from the base branch's setup. A reviewer above its author is fine. The same model is allowed too, and the pull request summary says so (a same-rank second opinion is called blind, since that reviewer sees neither the goal nor the build plan). A reviewer below its author is refused with `shipit: <by> ranks below its author <author> in the setup's order: use <author model> or a model above it`. A model of `agents.other_vendors` counts as independent. Any other name, and a worker written with an `@<tier>` tag, are usage errors. Effort never counts. `shipit receipt` takes both models from the agent record. The author is the run of the author's role on the slice (or on `roadmap` for a roadmap review) whose model has the highest place in `agents.order`: a run of another vendor's model only when no run has a place, the newest at a tie. Every run of the author's role on the slice counts, used or not; for `roadmap` that is every planner run of the goal. The reviewer is the newest run of the review's role (`build_plan_reviewer`, `informed_review`, `second_opinion` or `tester`) on the same slice, at the same time the lower place. A run counts only when the record holds its run line, so a start whose call failed does not. The receipt writes `author_agent` and `by_agent`. A side with no run in the record (outside Claude Code, a session, a deleted record) takes its typed `--author` or `--by`; the receipt lists it in `claimed` (`author`, `by`), and its line, `shipit status` and the pull request summary say claimed. A typed model that differs from a run is no refusal: `shipit: <flag> <worker> is not the recorded <role> run <agent> (<model>:<effort>): the record is used`. A run that names no effort takes the typed flag's; with no typed flag the receipt is a usage error, `shipit: <flag> needs an effort: the recorded run <agent> names none; <usage>`. `--author-agent <agent id>` names the author's run, the id that the author's Agent call returned. Its refusals, all exit 1: `shipit: no admitted run of agent <agent> in the agent record: name the agent id that the author's Agent call returned`; `shipit: agent <agent> is not a <role> run of <goal>/<slice> in the agent record: name the author's run`; `shipit: --author <author> is not the model the gate admitted for agent <agent> (<model>:<effort>)`, only when `--author` is typed; `shipit: --author <author> ranks below agent <agent> (<model>:<effort>), a <role> run of <goal>/<slice>: name that run`. An agent id with a space or a symbol outside letters, digits, `_` and `-` is a usage error. A review whose author is not a model of the role's `models` is recorded with a notice (see [claude-code.md](claude-code.md)). A version 2 receipt holds each worker's `model`, `effort` and `place` (none for a model of another vendor), and the rank word `above`, `same` or `other-vendor`. A version 1 receipt, with its `tier` and `stand_in` fields and the rank words `tier` and `fresh`, is read by its models alone. The old flag for a pass on the top model is gone. The agent gate starts `shipit:maker` only on a model of `agents.roles.maker.models`, at any effort ([claude-code.md](claude-code.md)).

`shipit pack` reads `packs.domain` and `packs.addons` from the setup at `HEAD` and prints the domain pack, then each add-on in the setup's order; a domain pack this binary does not hold is refused with `shipit: this binary has no domain pack <name> (packs.domain); it has: <names>` (exit 2). `shipit pack --goal <goal> --slice <slice>` reads the setup of the repository that holds the slice, and `shipit pack --goal <goal>` that of the goal's first repository; both run from any folder. Plain `shipit pack` needs a repository, and `--slice` needs `--goal`.

The other roles of `agents.roles` and `owner` are validated now and read by later parts of ShipIt (the roles that make and review work, the
limits on messages to the owner). `agents.parallel.slices` is read by the commands that start slices and report on them, and by the plugin (its cap on slice leads); `agents.parallel.agents` is read by the plugin (its cap on all other agents). Both are read from the base branch's setup. The readers of the role defaults, the two caps and the message length (the agent gate, `shipit start`, `shipit status` and `shipit setup`) take your personal settings over it (Personal settings). `shipit status` reads `review` and `gate.setup_files` from the base branch's setup to set each slice's review level. Three optional keys have one reader each: `shipit status --summary` reads `gate.recheck` from the base branch's setup, and `shipit complete` reads `owner.decisions` and `metrics.keep` from the setup at `HEAD`; over several repositories from each repository's, `owner.decisions` for the decisions of its own slices, and `metrics.keep` to delete the record only when every one is `false`.

## The 0.1.0 shape

An `agents` table with `tiers` or `effort_cap` and no `order` is the 0.1.0 shape. This ShipIt does not read it. Every command that loads the setup at a ref stops with exit 2 and this one line, whatever else the file holds:

`shipit: <label> has the 0.1.0 [agents] tables (tiers or effort_cap), which this ShipIt does not read: rewrite them with ShipIt 0.2.0, as docs/upgrade.md says`

- `<label>` is `.config/shipit.toml` at HEAD and `<ref>:.config/shipit.toml` at another ref. `shipit doctor` shows the message, without the `shipit: ` start, in its setup health and exits 0.
- `shipit status`, `shipit start`, `shipit receipt`, `shipit store`, `shipit log` and the agent gate read the base branch's setup the same way and give the same line, with the base's label.
- `shipit check` validates only `gate.base` of the base's setup (see Loading), so a 0.1.0 base does not stop it. `shipit recheck` also validates `gate.check` and `gate.environment` of the base's setup, and still reads the setup of the pull request whole. Against a 0.1.0 base and a model-order setup in the slice, `shipit check` lists `agents.effort_cap` and `agents.tiers` among the changed fields, after the schema's keys (for example `agents.order, agents.roles, agents.effort_cap, agents.tiers`, with `agents.other_vendors` after `agents.roles` when the slice's setup writes it, as the setup-ranges fixture of the tests does).
- `shipit setup` prints no notice. A version 1 receipt still reads (see Who reads what).

## Loading

Every command that reads the setup reads it as committed at a ref (default `HEAD`), never from the working tree; in a project with no committed setup it reads the private setup instead (Private setup). A missing file, a file that is not TOML and a file
that breaks a rule above each stop the command with exit 2 and a message that says what to fix. The message for
a file that is not TOML is `shipit: .config/shipit.toml is not valid TOML: <the parser's message>` (the path takes a `<ref>:` prefix for a ref other than HEAD; for the base branch's file, there is no
parser message). A setup file named `.config/shipit.json` is not read: there is no fallback.

When `HEAD` holds no setup and one is committed elsewhere, a command that loads the setup at `HEAD` (`shipit status` and `shipit check` among them) says what to do: `shipit: no setup file at .config/shipit.toml (see docs/setup.md); <hint>`, exit 2. The base is the one the private setup names, else the current branch. When the local base holds a setup, `<hint>` is `a setup is committed on <base> and not on this branch: run shipit status on <base>`; else, when `origin/<base>` holds one, it is `a setup is committed on origin/<base> and not yet on the local <base>: run git switch <base> and git merge --ff-only origin/<base>, then shipit status`. With the private setup's base, outside the main working copy, each first command list ends `in the main working copy <path>`: `run shipit status on <base> in the main working copy <path>`, `run git switch <base> and git merge --ff-only origin/<base> in the main working copy <path>, then shipit status`. `shipit status --all` lists the open goals as with no setup and prints the same message on stderr, exit 0 ([store.md](store.md#which-goals-a-command-means)). With a ref other than `HEAD`, under `SHIPIT_RECHECK=1` and in `shipit recheck` the message stays as above.

`check` also reads the base branch's setup, which must only be TOML with a `gate.base` string (nothing else in it is validated, so the schema can grow). The whole setup, field by field, is compared with the setup of the slice's merge base with that branch (a field is a key inside a top-level table, such as `gate.max_files` or `agents.roles`; `version` is one field): the base branch's tip must
not differ from it (else: merge or rebase; a slice whose fields equal the tip's own is never refused for that), and the slice's fields must be identical to it, with one
exception: when the slice's diff against the base touches only `.config/shipit.toml` and files that the base's `gate.setup_files` lists, a change is allowed. `check` then
runs the slice's new checks with its new cap (`gate.max_files`) and environment, prints `shipit: this slice changes the checks (<fields>);
setup change: the owner approves it by merging` on stderr, and marks the receipt (`"setup_change": true`,
`"setup_fields"`); `shipit verify` prints `valid receipt for <tree> (setup change)`, with `; --base <ref>` before the closing parenthesis when `--base` named the base. The owner's merge is the approval.
With any other file in the diff, any difference is refused, because a branch must not choose its own checks along with
its own code; the owner merges setup changes on the base first.
A file that the base lists in `gate.setup_files` counts as the setup file here: a diff that changes a listed file
is a setup change even when no field of the setup changed. `<fields>` then names the changed listed files by path, after any changed fields (a file path and a field name share the one list, and so do `"setup_fields"` in the receipt, where a path is written as it is; on stderr a control character in a name is shown escaped). As with fields, a listed file that is the same in the slice as at the base tip is not the slice's change (a stacked slice with no record whose parent was squash-merged is not refused for the parent's file; one with a record: docs/check.md, A slice that stands on another).
A diff that changes a listed file together with any other file is refused with the refusal for any setup change, `shipit: this slice changes the checks (<fields>); the owner merges setup changes on <base> first (or merge/rebase <base> if it moved on)`, with the file's path in `<fields>`. `shipit coverage` asks no done-when map of a diff of setup files alone, judged by the same list (it reads it at `SHIPIT_BASE_TIP`), nor of a diff of those three files that adds the setup file since the merge base. A base without a setup file prints a notice and nothing is compared, but the slice's diff must then be only the setup file, `.github/workflows/shipit.yml` and `.claude/settings.json`; with any other file in it the check is refused as for any setup change. `shipit check --base <name>` names the
base instead of the setup's `gate.base` (a branch name too).

An old file gets one `unknown key` line for each old top-level key (`base`, `cap`, `check`, `fix_rounds`, `effort_cap`, `environment`, `tiers`, `roles`, `messages_to_owner`) and `missing` for `gate`, `agents` and `owner`. There is no migration.

## Private setup

One person can try ShipIt in a project with no committed setup. `shipit init --private [--base <branch>] [--test <command>]` writes the setup to `<git common dir>/shipit/setup.toml`, named `.git/shipit/setup.toml` in messages, and changes no tracked file. Every working copy of the repository (`git worktree` copies too) shares it; git never commits it.

**The choice.** A setup committed at `HEAD`, or at the base branch the private setup names (`origin/<base>`, then `<base>`), always wins: the private file is then never read, for any ref. Otherwise the private setup is used for every ref. Every reader makes this choice in one place: the commands, the hooks, the launcher (`bin/shipit`) and the skills, which ask `shipit setup`. `shipit setup` prints the setup in use with a last key, `"source":"committed"` or `"source":"private"`. `shipit doctor` prints `setup: .git/shipit/setup.toml ok (private)` or `setup: .git/shipit/setup.toml invalid: <problem>`. In the messages of Loading the private label `.git/shipit/setup.toml` takes the place of `.config/shipit.toml`: `no setup file at`, `is not valid TOML` and `is invalid:`.

**Recheck.** `shipit recheck` (CI), and every command run with `SHIPIT_RECHECK=1`, never reads a private setup: with none committed it stops with `shipit: no setup file at .config/shipit.toml (see docs/setup.md)`. A private setup is never rechecked in CI.

**What `init --private` writes.** Every fact is read before the first write. Then, in this order:
1. the record `<git common dir>/shipit/private-init.json` (docs/store.md): the rules, hook files and exclude lines it adds, so that stopping takes away only those;
2. the setup, with `gate.recheck = false`: `wrote .git/shipit/setup.toml (private, base <base>)`;
3. the permission rules, into `.claude/settings.local.json`: `wrote .claude/settings.local.json` for a new file; `added <n> rules to .claude/settings.local.json` for an untracked file, whose keys may come back sorted and whose every key and value is kept; for a tracked file, a `.claude` that leads outside the project, a file or a `.claude` that is a link, or a file that is not a JSON object or whose `permissions.allow` is not a list, `not added to .claude/settings.local.json (<reason>); add these rules to permissions.allow yourself:`. Then `a session started in a parent folder reads only that folder's settings: add these rules to its permissions.allow (docs/claude-code.md):`, and under both lines every rule, one indented rule per line. The list is the one plain init writes, with its `adopt/*` rules: the move to the team setup makes its adoption branch with them (Moving to the team setup). It serves a session that goes to the project with `cd`; for work with no `cd` see The rules of a session in another folder;
4. the pre-push and pre-commit hooks, only in places git status does not show: `.git/hooks`, or an untracked `lefthook-local.yml` that gets an exclude line. A hook that would change a tracked or shown file is printed with `it is tracked, and a private setup changes no tracked file` or `a private setup writes no file that git status shows`;
5. the lines `.shipit/`, `.claude/worktrees/`, `.claude/settings.local.json` (when it is not tracked) and the lefthook-local name, appended to `.git/info/exclude`: `added to .git/info/exclude: <line>`.

After it `git status` shows nothing new, also after drafts, reviewers' worktrees and a check. With a private setup the pre-commit hook refuses a commit on the base branch, as in a committed project; `git commit -n` passes.

**Refusals** (exit 1, nothing written):
- `a setup is committed at <label>, and a committed setup always wins: init --private writes nothing`
- `the setup file .config/shipit.toml is in the working tree but not committed: commit it or remove it; init --private writes nothing`
- `a private setup already exists at .git/shipit/setup.toml; init never overwrites it`
- with a private setup in use, `--base`, `--test` and `--hook-only` without `--private`: `this project's setup is private: shipit init moves it to the team setup with its own base and check, and takes no --base, --test or --hook-only; init writes nothing`; `--ci-job` before the move: `this project's setup is private, and a private setup is never rechecked in CI: run shipit init to move it to the team setup first; init --ci-job writes nothing`. Plain `shipit init` is the move (Moving to the team setup).

`--private` with another flag is a usage error (exit 2): `--private takes only --base and --test; <usage>`. When the base cannot be told, exit 2 with `cannot tell the base branch; run shipit init --private --base <branch>` (with `--fresh`: `cannot tell the base branch; run shipit init --private --fresh --base <branch>`).

### Changing a private setup

`shipit store put setup <draft>` checks a draft and writes it as `.git/shipit/setup.toml`, from any working copy. A draft starts from `shipit store show setup --copy`, which copies the private setup to `.shipit/td/setup/store/setup.toml` (docs/store.md, Store show). Every fact is read and every refusal decided before the first write. The draft is loaded as a setup, with its path in the messages of Loading, and must keep `gate.recheck = false`, since CI never rechecks a private setup. A draft with the same bytes as the file writes nothing: `.git/shipit/setup.toml already holds this setup: nothing written`. A file that is not valid TOML (a bad edit by hand) is repaired by the put, and every field of the draft counts as changed. It prints `wrote .git/shipit/setup.toml (private): <fields>`: the changed fields, as a committed setup change names them (`gate.max_files, agents.roles`), or `its text only` when no field changed.

The private setup has no git history, and ShipIt never removes what it did not make. So when the file holds bytes that ShipIt did not write (the newest line of the record does not name their hash, or there is no record), the put first keeps them, before any other write, in `<git common dir>/shipit/setup-by-hand-<hash>.toml`, with the file's mode. `<hash>` is the git hash of those bytes, and a copy already there is left as it is, so a copy never replaces an earlier one. The put then also prints `kept the text ShipIt did not write at .git/shipit/setup-by-hand-<hash>.toml`. A copy that cannot be written stops the put with exit 2 (`shipit: cannot write in <folder>`), and nothing else is written. The copies move with `.git/shipit` on a stop. No status or summary line names a copy.

**The record.** Each change appends one line to `<git common dir>/shipit/setup-changes.jsonl` (docs/store.md): `init --private` (also with `--fresh`) writes the first, and each put one more, with the changed fields, the slices running then, the git hash of the file after the change, and the time. A slice is running when it is started and not shipped, the rule of Stopping. A put that finds the file changed by hand since the newest line first writes a line `by hand`, with no fields: what changed by hand is not known. The file is written before its line, so an append that fails (exit 2) leaves the change shown as changed by hand. The record moves with `.git/shipit` on a stop and comes back with `--restore`.

`shipit setup --changes` lists the record, oldest first: `<date> init --private`, `<date> store put setup: <fields>` or `<date> changed by hand, seen by store put setup`, each followed by ` (during <goal>/<slice>, ...)` when slices were running; then `changed by hand after <date>, not recorded` when the file is not the one the newest line names. With no line it prints `no change of .git/shipit/setup.toml is recorded`. `shipit status` and the pull-request summary show the changes made while a slice ran (docs/store.md, What status and the summary show about versions).

**Check receipts.** A check receipt records the setup it ran with: its source, and the hash of a private setup's bytes (docs/store.md, Check receipt). Once the private setup is not the one a check ran with, or the source switched (a committed setup now wins, or the reverse), its receipt no longer counts: `shipit verify` exits 1 with `shipit: the private setup changed after this check: run shipit check`, `shipit receipt` writes no review receipt (`shipit: the private setup changed after this check: run shipit check on <branch>`), `shipit log` finds no review of that version, and `shipit status` shows the slice made, with `Next: the private setup changed after this check: run shipit check on <branch>`. A check with a private setup on a slice branch also records the slice's map (`map_slice` and `map_hash`, docs/store.md), and its receipt also stops counting, with the same messages, once the private coverage map is not the one the check ran with; a new check then asks for new reviews. A setup changed and changed back counts again. A receipt of 0.3.1 has no source and reads as committed. A shipped slice's check is not judged against a later setup.

**Refusals** of `store put setup` (exit 1, nothing written):
- `shipit: no private setup is in use here: store put setup changes only .git/shipit/setup.toml, and a committed setup changes in a setup-only pull request`
- `shipit: <draft> is not valid TOML: <the parser's message>`, or `<draft> is invalid:` and its problems
- `shipit: <draft> lacks gate.recheck = false: CI never rechecks a private setup; store put setup writes nothing`
- `shipit: a setup is committed at <label>, and a committed setup always wins: store put setup writes nothing`, for the base the draft names

Exit 2: `shipit: setup takes no --goal, --slice or --round; <usage>`; `shipit: .git/shipit/setup-changes.jsonl <why>; fix that line by hand`, where `<why>` is `line <n> is not a setup change` (also for `setup --changes`; a last line cut short is skipped); `shipit: cannot write in <folder>`, for the kept copy; `shipit: cannot append to <path>`.

`shipit setup --changes` with a committed setup exits 1: `shipit: the setup is committed: its changes are in git log -- .config/shipit.toml`; with no setup at all, it fails as plain `shipit setup` does. With another argument it is a usage error (exit 2): `shipit: usage: shipit setup [ref] | shipit setup --changes`.

### A private slice

With a private setup no ShipIt file goes into a commit. A slice's done-when map is kept in the git folder, at `<git common dir>/shipit/coverage/<goal>/<slice>.toml`, named `.git/shipit/coverage/<goal>/<slice>.toml` (`<map>` below) in messages. No line of the pull-request summary names a path in the git folder: it says `private coverage map`.

**Start.** `shipit start` makes the branch at the base's tip, or at the head of the slice it is made on (docs/check.md, A slice that stands on another), with no commit of its own, writes the map skeleton at `<map>`, and makes the worktree: `started <slice> on <branch>; its worktree: <path>`. A map already there is kept, since the skeleton would drop its tests, and the start first prints `kept the coverage map already at <map>`.

**The map.** `shipit store show coverage-map --goal <goal> --slice <slice>` prints it, and with `--copy` copies it to the drafts folder. `shipit store put coverage-map <draft> --goal <goal> --slice <slice>` checks a draft as a map and replaces the file whole: `wrote the coverage map of <goal>/<slice> (private)`. With `--goal` alone both read and write the private fold of a completed goal, `.git/shipit/coverage/<goal>.toml` (Complete, below): `wrote the coverage map of <goal> (private)`. The put never makes a fold, and a fold draft keeps the form of a fold: its `goal` line is `<goal>` or starts with `<goal>: `, and each item has a text and at least one test, so deleting the only test of an item deletes the item. `shipit store put coverage-map --skip <test> --goal <goal> [--slice <slice>]` writes no map: it records the owner's skip of a warning on a guarded test (Guarded tests, below), `recorded the owner's skip of <test> in the coverage map of <label>`, where `<label>` is `<goal>/<slice>` or `<goal>`.

A put on the map of a shipped slice or on a fold, and a skip, are the owner's choices, and each is recorded: one line in `<git common dir>/shipit/coverage-changes.jsonl` (docs/store.md) with each test removed, added or skipped, by item, and the slices running then. The file is written before its line. A put on a running slice's own map is not recorded: its check receipt holds the map's hash. ShipIt writes only valid maps, so an old map that does not parse (not UTF-8, not TOML, or invalid) holds text ShipIt did not write: the put first keeps its bytes in `<git common dir>/shipit/coverage-by-hand-<hash>.toml`, where `<hash>` is their git hash and a copy already there is left as it is, prints `kept the text ShipIt did not write at .git/shipit/coverage-by-hand-<hash>.toml` after its line, and counts the old map as empty. A put over a map that parses keeps no copy: the record names each test it took out. Their refusals are in docs/store.md.

**Check and coverage.** `shipit coverage` and `shipit check` read the slice's own map at `<map>` instead of the committed maps, and name `<map>` in their lines. Refusals (exit 1):
- `shipit: this slice has no coverage map at <map>: shipit start writes it; put one with shipit store put coverage-map`
- `shipit: with a private setup no ShipIt file goes into a commit, and this change has <paths>: take them out of the branch`, with the first five paths under `.shipit/` that a commit of the change adds, changes or deletes, also when a later commit takes the file back out; a merge of the base counts only for what the merge itself changes. Rebuild the branch without those commits
- `shipit: the private coverage map changed while the check ran: run shipit check again`

Exit 2: `shipit: <map> is a symbolic link: ShipIt reads no coverage map through a link`, also for the store and complete; a map that is not valid TOML or is invalid, with the messages of Loading.

**Guarded tests.** After a slice ships, or a goal completes, the tests its map listed stay guarded. On a slice branch `shipit coverage` also asks for the tests of every private fold, and of the map of each shipped slice whose merge commit the merge base holds; never of a slice that runs beside it. The base is the merge base, where the slice left the base branch. A guarded test that did not run is looked for by its last name, as red, then green counts a test: a whole word, outside `.shipit/coverage/`:
- when this change edits or removes the lines that name it at the merge base, read as the risky rule reads a mapped test (its span: the line that names it, the attributes and comments above it, and its body; docs/design.md), or when the tree of this change still names it, other than inside the longer last name of a test that ran (`shipped one again` holds `shipped one`), this change removed, renamed or switched it off, and the check fails with the line `<goal>:DW<n> "<text>": test not found: <name> (<map>); the base still has it, so this change removed or renamed it: restore it, or ask the owner for its new name or to delete the line, and put the map with shipit store put coverage-map` under `test coverage is incomplete:` (with no text, the quoted text is left out);
- else, while the base's tip or the branch of a slice running beside added it since it left the base, the test is newer than this slice's base, and nothing is asked. A tip added it when more lines name it there than where it left the base (the merge base, for the base's tip). A slice beside that forked before a teammate removed the test still has it, but did not add it;
- else it was removed or renamed since it was listed, or its name in the map is wrong: the check goes on and prints the warning `shipit: coverage: <goal>:DW<n> "<text>": test not found: <name> (<map>), and neither the base nor a slice beside has it, so it was removed or renamed since it was listed, or its name in the map is wrong: ask the owner for its new name or to delete the line (shipit store put coverage-map), or to skip this warning (shipit store put coverage-map --skip), which comes again at each check`. The coverage record of the checked version keeps the test (docs/store.md).

Where the check cannot tell this change's work from a teammate's, it fails, the cautious side: a test switched off from outside its span (docs/design.md lists how) before the merge base fails as one this change switched off, and so does a teammate's removal while the tree still names the test in another line (a doc, a comment, a short last name such as `one` used elsewhere) or while this change edits another span that names it. A tip that adds a longer name holding it (`shipped one more`) reads as adding the test, so a teammate's removal asks nothing until that line is in the merge base.

The owner decides; an agent reports the test and asks. A new name or a deleted line is a put of that map (`--goal` alone for a completed goal's fold); a skip is `--skip <test>`, which writes no map, so the warning comes again at each check, and status and the summary mark it `skipped by the owner`. The risky rule counts a guarded test the slice edits, and one the owner's choices took out of a map while the slice ran, as a mapped test edited or removed. A guarded map, a fold or a goal's logbook that cannot be read stops the check (exit 2).

**Complete.** `shipit complete <goal>` folds the goal's private maps, and an earlier private fold of the goal first, into `.git/shipit/coverage/<goal>.toml` (its header in docs/formats.md). It reads no map at HEAD, so it runs on any branch. With `--confirm` it opens no issue and no pull request: it first prints each known issue, before anything of the goal is deleted, as `known issue: <title>`, then each line of its body with two spaces before it. Then it writes the fold and removes the regular map files of the goal's slices and then their folder when empty (`kept <map>: it cannot be removed` for a file that stays). The dry run says `Known issues to print (<count>): <titles>` and `After printing the issues it also removes what the lines below that start with a dash name.`, and prints the issues whole after the lines that start with a dash. The done line is `goal <goal> completed: metrics/<goal>.toml kept, <n> known issues printed above, goals/<goal>/ deleted`, with `; <maps> folded into .git/shipit/coverage/<goal>.toml` after a fold. A fold with a gap is refused as in docs/store.md (Completion record), with its gaps `<id> names no test in <map>: name its tests there, or take it out, <way out>` and `<id> of <first> has no line in goal v<version>: ask the owner to restore the item, or take it out of <first> <way out>`. `<way out>` is `with shipit store put coverage-map`, for a slice's map and for the private fold.

### Moving to the team setup

Plain `shipit init`, with a private setup in use, makes it the team's setup. Run `git fetch origin` first: a setup a teammate already merged then counts, and the move does not run; until the local base holds it, `shipit status` and `shipit check` say to bring the base up (Loading). The base and the check come from the private setup, so the move takes no `--base`, `--test` or `--hook-only`. Every fact is read before the first write. Then:
1. the setup: the private text, every byte kept but the `recheck` line of its `[gate]` table, which becomes the line plain init writes for `recheck = true` (with `--no-recheck` the text is copied whole): `wrote .config/shipit.toml from the private setup (base <base>)`. A `gate.recheck` written another way (a dotted key, an inline table) is refused: `cannot take gate.recheck = false out of .git/shipit/setup.toml: write it as the line recheck = false in its [gate] table with shipit store put setup; init writes nothing`;
2. the permission list `.claude/settings.json`, as plain init writes it, with the rule of the test command of the private check (its `shipit coverage -- ` line); a file already there is kept;
3. the hooks, which are already in place: `already installed`;
4. the line `.shipit/` out of `.git/info/exclude`, only when the record `.git/shipit/private-init.json` lists it: `removed lines of .git/info/exclude: .shipit/`;
5. the tools line and the next steps of an adoption (docs/adopt.md), from `Next: one adoption pull request on adopt/shipit`; with no `shipit coverage -- ` line in the private check they say `Then fill in check ...`.

`shipit init --ci-job --base <base>` then writes the CI job; a second `shipit init` says `a setup file already exists`. A move that stops halfway leaves `.config/shipit.toml` in the tree, and a rerun says the same: commit the files and go on with the adoption, or delete them and run the move again; the take-over below takes out an exclude line left behind.

The move is refused (exit 1, nothing written) while a private slice is started and not shipped (Stopping): `a private slice is started and not shipped (<slices>): ship it first, or delete its branch (local and on origin) if it was given up; init writes nothing`.

With private maps or folds in the git folder, the move ends with `once the adoption pull request is merged, bring <base> up (git fetch origin, git switch <base>, git merge --ff-only origin/<base>) and run shipit init again: it writes the coverage maps of the private slices and goals as committed files`. Make the adoption on the branch the move names, `adopt/shipit`: while `adopt/shipit` (local or on origin) holds `.config/shipit.toml` and the local base does not, the move is refused with `a team setup is committed on adopt/shipit, and not yet on <base>: once its pull request is merged, run git fetch origin, git switch <base> and git merge --ff-only origin/<base>, then shipit init; if that branch is yours and you want to move again, delete it (local and on origin); init writes nothing`. That branch may be a teammate's open adoption too: then wait for its merge. A branch of another name is not seen, so do not run `shipit init` on the base again before the adoption is merged.

**The take-over.** Once a committed setup counts (the adoption is merged, or a teammate committed a setup first, which then counts as it is), plain `shipit init` with no flag takes over what the private setup left. It decides from the local repository, with no fetch, and reads every fact before the first write:
- the line `.shipit/` out of `.git/info/exclude`, as in step 4 above;
- each private fold, as the committed fold `.shipit/coverage/<goal>.toml` with the committed second line (docs/formats.md), and the private map of each shipped slice, byte for byte, as `.shipit/coverage/<goal>/<slice>.toml`: `wrote <path> from the private coverage map`. These files are staged in the main working copy: `staged <n> coverage files in this working copy; run each of these alone:`, then the commands of one plain pull request on `plain/private-coverage-maps`; init pushes nothing. When that branch already exists, `git switch -c` fails and names it: delete or rename it first. Before the commit, give each test of a staged map that the private check warned about (Guarded tests) its new name, or delete its line: once committed, a test not found fails the check of every later slice;
- the private map of each running slice whose branch does not hold `.shipit/coverage/<goal>/<slice>.toml` yet, into its worktree: `wrote .shipit/wt/<goal>/<slice>/.shipit/coverage/<goal>/<slice>.toml: commit it on slice/<goal>/<slice>`. The slice's maker rebases it on the base and commits that file; a slice whose branch is pushed is rebased by the owner (the push guard). With no worktree: `no worktree of <goal>/<slice> at .shipit/wt/<goal>/<slice>: its map stays in the git folder; add the worktree with git worktree add .shipit/wt/<goal>/<slice> slice/<goal>/<slice>, then shipit init, or delete its branch (local and on origin) if it was given up`.

Init writes new files only: a file that is there and differs is kept, `kept <path>: it differs from the private coverage map, and init never overwrites it`. A symbolic link at a file to write or at a folder on its way, in the main working copy or in a slice's worktree, stops init before any write (exit 2): `shipit: <path> is a symbolic link: ShipIt writes no coverage map through a link`. A base file the tree lacks while `plain/private-coverage-maps` (local or on origin) or `origin/<base>` holds it is carried by that pull request and is not written again. With nothing left to take over, plain init says `a setup file already exists`, as today. A `.gitignore` that matches `.shipit/coverage/` stops the staging (exit 2), the files written: `cannot stage the coverage files: git add failed; take out the ignore rule that matches <path> (git check-ignore -v <path> names it), or wait for the git command that holds the index, then run it again`. Run again, init stages them and writes the rest: a base file that the tree holds as init writes it, and that the index lacks, is still to stage, also after a run that stopped part way.

The take-over runs only in the main working copy and on the base branch. Else it is refused, nothing written (exit 1), also while the working copy does not hold the team setup yet:
- `the team setup counts here, and shipit init takes over what the private setup left only in the main working copy <path>; init writes nothing`
- `the team setup counts here, and shipit init takes over what the private setup left only on the base branch <base>: git switch <base>, then shipit init; init writes nothing`: on another branch, such as `adopt/shipit` after its commit
- `the team setup is merged on origin/<base> and not yet on the local <base>: run git switch <base> and git merge --ff-only origin/<base>, then shipit init; init writes nothing`

**Status.** With a committed setup and private maps in the git folder, `shipit status` names, under each running slice that has a private map and whose branch does not hold its committed map: `started with the private setup, and a setup is committed now: rebase it on <base>, run shipit init, which writes its map into its worktree as .shipit/coverage/<goal>/<slice>.toml, and commit that file on slice/<goal>/<slice>`. While the take-over is pending, its first line is followed by `the private setup left files that the team setup takes over: run shipit init on <base> (docs/setup.md, Moving to the team setup)`. Under `SHIPIT_RECHECK=1` neither is read. While a symbolic link stops the take-over, status shows no pending line: `shipit init` names the link.

**What stays.** Once the committed setup counts, `deinit` changes nothing (`no private setup is in use here`), so no command takes out what `init --private` added: its rules in `.claude/settings.local.json`, its exclude lines `.claude/worktrees/` and `.claude/settings.local.json`, the private setup, its record and the private maps in the git folder. They change nothing while the committed setup counts, but for one thing: a coverage file that the take-over wrote and that is deleted later is asked for again, by `shipit status` and `shipit init`, until its private map in `.git/shipit/coverage` is deleted by hand. Take them out by hand if you want.

**Going back by hand.** No command undoes the move, and `init --private` then refuses while `.config/shipit.toml` is in the tree. Delete the files the move wrote, which its output names (a `.claude/settings.json` that was there before is not one of them), and add the line `.shipit/` to `.git/info/exclude` again.

### Stopping

Once a committed setup counts, after the move or a teammate's setup, `deinit` has nothing to stop (refusal 2). `shipit deinit` lists what stopping a private setup takes away and changes nothing (exit 0). `--confirm` takes it away and keeps the notes: it moves `.git/shipit` to `<git common dir>/shipit-stopped`, named `.git/shipit-stopped` in messages (docs/store.md). `--delete` takes it away and deletes `.git/shipit` and `.git/shipit-stopped`. Every fact is read and every refusal decided before the first change, and a run that stops halfway can be run again. Each change prints one line: `removed <part>`, `kept <path>: <reason>` (also `kept <path>: it cannot be removed`), `moved <notes> to .git/shipit-stopped` or `deleted <notes>`, where `<notes>` is `.git/shipit`, and `deleted .git/shipit-stopped`. After a change to `lefthook-local.yml` the run ends with `run lefthook install`.

**What goes.** The rules, hook lines, hook files and exclude lines that the record `.git/shipit/private-init.json` lists, each only while the file still holds what init added; the drafts `.shipit/td`, the test drive folder `.shipit/drive`, the work folder `.shipit/wt`, every worktree under `.shipit` (in `.shipit/wt` or not), and the worktrees of ShipIt's own agents (`git worktree remove`, forced), only when none of these worktrees has uncommitted work (untracked files and work inside a submodule count) or a lock (refusal 6); the folder of the red runs of `shipit check`; an empty `.shipit`, `.claude/worktrees` or `.claude`. ShipIt's own agents are those that the records of this repository's goals name, as for `shipit complete` (docs/store.md, Leftovers), and their worktrees are `.claude/worktrees/agent-<id>`. A worktree with no uncommitted work and no lock is removed even if an agent is still working in it; its branch stays. A worktree whose folder is gone and that deinit does not remove keeps its entry in git's list, which blocks deleting its branch: `git worktree prune` clears every such entry. Files git ignores (for example `.env`) do not count as work and go with the worktree, as with `shipit complete`. **What stays:** code, commits, tracked files, branches (`slice/*` and `worktree-*` too), the remote, pull requests, the goals in the user folder, and every other worktree, folder and file in `.claude/worktrees`, which never refuses a stop: while that folder holds anything else it is named `kept <path>: it holds what ShipIt does not own`, and the exclude line `.claude/worktrees/` stays, so `git status` stays clean. A recorded file that is a link, is outside the project and its git folder, or is tracked, and a folder that is a link, are kept and named: `kept <path>: <reason>`. A hook file that still holds a ShipIt line, but not the text init added, is kept with the reason `it no longer holds what init --private added: take ShipIt's lines out by hand`. A link is never followed. A `.claude/settings.local.json` that holds more than ShipIt's rules stays, with those rules taken out, and its exclude line goes with the others: `git status` may then show it as untracked, unless a global git ignore hides it (Claude Code may add one for that file). Delete the file, or add the line `.claude/settings.local.json` back to `.git/info/exclude`.

**Started and not shipped.** A slice counts when its goal's logbook has a `started` line for it and no `shipped` line, and its branch `slice/<goal>/<slice>` is in this repository, local or on origin. The goals read are those of this repository and those whose repository is gone or not recorded. A slice with a `started` line and no branch in either place does not count: none of its work is left here, and the logbook has no line that ends a slice given up, so counting it would block stopping for good.

**The dry run** names each part, each kept file or folder, the goals that stay in the user folder, and the names that goals completed here before 0.3.1 hold, which can be used again after a stop. A worktree that refusal 6 names is marked `(uncommitted)`, `(locked)` or `(uncommitted, locked)`. With no record it says `no record of what init --private added (.git/shipit/private-init.json): rules, hook lines and exclude lines stay`. Its last line says what comes next: `nothing changed: run it again with --confirm, or with --delete to delete the notes too`; with earlier stopped notes, `nothing changed: run it again with --delete to delete the notes too`, or with only those, `nothing changed: run it again with --delete to delete them`; while a slice is started and not shipped, `--confirm and --delete are refused while a slice is started and not shipped: <goal>/<slice>, ...`; else while refusal 6 applies, `--confirm and --delete are refused while a worktree that deinit would remove has uncommitted work or a lock: <worktree>, ...`.

**Refusals** (exit 1, nothing changed), the first that applies:
1. `shipit: deinit runs only in the main working copy <path>`
2. `shipit: no private setup is in use here: deinit changes nothing`: no `.git/shipit/setup.toml`, or a committed setup wins over it. With earlier stopped notes, `deinit` lists them and `--delete` deletes `.git/shipit-stopped` and nothing else, also beside a committed setup; `--confirm` is refused.
3. `shipit: .git/shipit/private-init.json cannot be read (<why>): nothing was removed; move that file away to stop without it, and take its rules, hook lines and exclude lines out by hand`
4. with `--confirm`: `shipit: .git/shipit-stopped already holds the notes of an earlier stop, and --confirm never overwrites it: move that folder away, or delete both with --delete`
5. with `--confirm` or `--delete`: `shipit: a private slice is started and not shipped (<slices>): ship it first, or delete its branch (local and on origin) if it was given up; nothing was removed`
6. with `--confirm` or `--delete`: `shipit: a worktree that deinit would remove has uncommitted work or a lock (<worktrees>): an agent may be working there; commit or remove its work and unlock it first; nothing was removed`, where `<worktrees>` are those under `.shipit` and of ShipIt's own agents, each named with `(uncommitted)`, `(locked)` or `(uncommitted, locked)`; uncommitted work includes untracked files and work inside a submodule
7. with `--confirm` or `--delete`: `shipit: a folder that deinit would remove holds a worktree that deinit does not remove (<folders>): move that worktree out first; nothing was removed`, where `<folders>` name `<folder> holds <worktree>` for each listed worktree inside a folder or worktree that goes, also in a folder git ignores; the dry run marks that folder `(holds <worktree>, ...)` and, unless an earlier refusal applies, ends with `--confirm and --delete are refused while a folder that deinit would remove holds a worktree that deinit does not remove: <worktree>, ...`

**Starting again.** While `.git/shipit-stopped` is there, `shipit init --private` refuses: `shipit: ShipIt was stopped here and its notes are in .git/shipit-stopped: shipit init --private --restore brings them back, shipit init --private --fresh deletes them; init --private writes nothing`. `--restore` moves the notes back (`brought back .git/shipit-stopped as .git/shipit (private, base <base>)`) and adds the rules the stopped record lists, the hooks and the exclude lines as a first `init --private` does; it writes no setup. A hook file the stop kept stays in the new record, so the next stop names it again. `--fresh` deletes the stopped notes (`deleted .git/shipit-stopped`) and is then a first `init --private`. `--restore` refuses, nothing moved, with the refusals of a first `init --private` and:
- `shipit: nothing to bring back: .git/shipit-stopped is missing`
- `shipit: .git/shipit-stopped holds no setup.toml: use shipit init --private --fresh`
- `shipit: <path> is already there, and --restore never overwrites it: move it away first`, where `<path>` is a `.git/shipit` with no `setup.toml`
- `shipit: .git/shipit-stopped/private-init.json cannot be read (<why>): nothing was moved; move that file away to bring the notes back without it`

Usage errors (exit 2): `shipit: --confirm and --delete cannot be given together; <usage>` and `shipit: unknown argument '<arg>'; <usage>` for `deinit`; `shipit: --restore and --fresh need --private; <usage>`, `shipit: --restore takes no other flag; <usage>` and `shipit: --restore and --fresh cannot be given together; <usage>` for `init`.

## Personal settings

**The file.** `~/.config/shipit/user.toml` holds one person's settings for all projects; with `XDG_CONFIG_HOME` set to an absolute path it is `$XDG_CONFIG_HOME/shipit/user.toml`. It is optional and works with a committed and with a private setup. It changes no file of the project, no check and no receipt: the check and CI (`shipit recheck`, `SHIPIT_RECHECK=1`) never read it. It is outside the project, so the rule that a slice cannot widen its own role lists and caps (they are read from the base branch) does not cover it: whoever can write the file can widen them. A file that is not TOML stops the readers below with `shipit: <path> is not valid TOML: <why>`, exit 2.

**What it can set.** `[models]`, one `<role> = "<model>:<effort>"` for each role of `agents.roles` you want, sets that role's default; `[agents.parallel]` sets `slices` and `agents` (`agents.parallel.slices`, `agents.parallel.agents`); `[owner]` sets `max_lines` (`owner.max_lines`), which also lowers `owner.status_update_max_lines` to it when that is higher. Any other key is refused by name, exit 2: `shipit: <path> is invalid:`, then one line per problem, such as `.gate: unknown key`; a wrong value gets the setup's message. So the file never changes a check, the size cap, the review levels or a role's list of its own.
A model outside a role's list is used, and the list gains it. A model this project does not know, one not in `agents.order` (a model of `agents.other_vendors` is never a role's model, as in a setup), is the one exception to the order of For one project: from the general part it is skipped and the project's setting is used, and `shipit setup` says `shipit: <path>: models.<role> is <model>, which this project does not know (not in agents.order): skipped, the project's setting is used`; from a project part it is refused, exit 2: `shipit: <path>: project."<project>".models.<role> is <model>, which this project does not know (not in agents.order): set a model it knows`.
A reviewer is never weaker than its writer: when the file sets the planner, the maker or one of their reviewers (`build_plan_reviewer`; `informed_review`, `second_opinion` and `tester`), a reviewer's default or risky choice whose model ranks below the writer's takes the writer's model with its own effort. In the same way a role's risky choice and the scout's `escalate_to` never rank below the default the file sets: then they take its model with their own effort, so `escalate_to` may name the default's model, which a setup file refuses. A personal `reader` model joins the reader's list, which the agent gate cuts below the maker at start as it does any reader's list ([claude-code.md](claude-code.md#the-gates), Role start).
The agent gate, `shipit start` and `shipit status` read your values. Receipts, `shipit status` and the pull request summary judge a run by the team's setup: a run on your model outside the team's list is recorded as not the setup's role, with the notice. `shipit setup` with no ref prints the setup with your values (with a ref, the setup at that ref as it is), and names on stderr the keys the file changed and where the team's values are: `shipit: <path> sets <keys>; the team's values are in <label>`, `<label>` being `.config/shipit.toml` or `.git/shipit/setup.toml`. A setup-only change is written from the team's file, never from that output.

**For one project.** `[project."<path>".models]`, `[project."<path>".agents.parallel]` and `[project."<path>".owner]` set the same keys for one project, `<path>` being the absolute path of its main working copy (a symbolic link counts as its target). The order is the project part, then the general part, then the team's setup, key by key. The part is picked by the repository the work belongs to: a linked worktree and a subfolder pick its part, and the folder Claude started in does not count, so a session started in a folder that is no git repository works the same. A path that is not absolute is refused with `.project."<path>": must be an absolute path`, and two parts that name one project with `shipit: <path>: project."<a>" and project."<b>" both name this project: keep one`.

```example
[agents.parallel]
agents = 6

[owner]
max_lines = 20

[models]
maker = "opus:high"

[project."/home/me/work/shop".agents.parallel]
agents = 2
```

## The rules of a session in another folder

A session reads only the settings of the folder it started in, and from there each command names the repository. `shipit init --rules-for <folder>`, run in a repository, prints the rules that a session started in `<folder>` needs for this repository, one per line, and writes nothing: add them to `permissions.allow` of that folder's settings ([claude-code.md](claude-code.md#a-parent-folder)). The base and the test command come from the setup in use. It is the list init writes, seen from that folder: `git -C <repository>` in every `git` rule, and the repository before each `.shipit/` path, relative to `<folder>` when it is below it and else absolute. The rule for the drafts folder `.shipit/td/` comes twice: also unchanged, for the session's own. The rules for a reviewer's worktree in `.claude/worktrees/review` come with it. They do not make that worktree read-only: a `*` in them stands for any text, as in the rules for `.shipit/wt/`. For the repository's own folder it is the list unchanged.

Refusals (exit 2, nothing on stdout):
- `shipit: --rules-for needs a folder; <usage>`
- `shipit: --rules-for takes no other flag; <usage>`
- `shipit: --rules-for needs a folder that is there: <path>`
- `shipit: the path <path> cannot stand in a permission rule`: the repository's path holds a sign that is not a letter of the English alphabet, a digit, `/`, `.`, `_` or `-`; a rule for it could be wider than it reads
- with no setup in use, the message of Loading.

## What a local check cannot stop

The setup is the branch's own word, so `--base` is trusted: CI passes the pull request's real base there. A local check
cannot stop `--base <your own branch>`, which compares the slice with itself. The recheck in CI is the gate, and local
receipts can be gamed by design: they say that this machine ran the checks. A slice can also name a base branch whose own setup names itself (it holds its own code): it is then judged by that branch, and `base_ref` in the receipt shows it. Stacked slices are counted against the root base their base branch's setup names. With `gate.recheck = false` nothing rechecks, and the pull request summary says so.
