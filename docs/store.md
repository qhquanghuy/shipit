# The store

ShipIt keeps two kinds of files, and git tracks neither. The receipts of work (check, review,
test-drive and coverage receipts, the start mark of each slice, and what a slice stands on) are about one repository: they
are in one folder inside its git common directory, so every working copy of the project (including
`git worktree` copies) sees the same files:

```
<git common dir>/shipit/
  receipts/check/<tree>.json                    shipit check
  receipts/review/<patch id>/<kind>.json        kind: informed-review | second-opinion
  receipts/test-drive/<tree>.json
  receipts/coverage/<tree>.json                 shipit coverage, run by shipit check
  started/<goal>/<slice>                        empty; shipit start began the slice here (docs/formats.md); removed by `shipit complete`
  stands-on/<goal>/<slice>.toml                 the slice it was made on (docs/formats.md, What a slice stands on); written by `shipit start`; removed by `shipit onto-base`, by a new start of the slice on the base, and by `shipit complete`
  setup.toml                                    the private setup: shipit init --private (docs/setup.md, Private setup)
  private-init.json                             the record of what shipit init --private added
  setup-changes.jsonl                           append-only; one line per change of the private setup (docs/setup.md, Changing a private setup)
  setup-by-hand-<hash>.toml                     text of setup.toml that ShipIt did not write, kept by store put setup before it replaced it
  coverage-changes.jsonl                        append-only; one line per put or skip on the private map of a shipped slice or on a private fold (docs/setup.md, A private slice)
  coverage-by-hand-<hash>.toml                  text of a coverage map that ShipIt did not write, kept by store put coverage-map before it replaced it
```

A line of `coverage-changes.jsonl` names the map, each test change by item (`<goal>:DW<n> removed|added|skipped "<test>"`), the slices running then, and the time:

```json
{"map":"demo/alpha","changes":["demo:DW1 removed \"shipped one\"","demo:DW1 added \"shipped two\""],"during":["demo/beta"],"time":"2026-12-26T10:00:00Z","tool":"shipit 0.3.2"}
```

`shipit deinit --confirm` moves this folder to `<git common dir>/shipit-stopped/`, named `.git/shipit-stopped` in messages; `shipit init --private --restore` moves it back, and `shipit deinit --delete` deletes both (docs/setup.md, Stopping).

The goals, their records and the plan-review receipts are about a goal, which can outlive a clone: they are in the user folder (The user folder, below), shared by every repository on the machine:

```
<user folder>/
  goals/<goal>/repos.toml                      the goal's repositories (Which goals a command means)
  goals/<goal>/repos.toml.bak                  a repos.toml that could not be read, as it was before store repo replaced it
  goals/<goal>/goal.vN.md                      one folder per named goal; a changed goal is a new version
  goals/<goal>/roadmap.vN.md                   the goal's roadmap, versioned the same way
  goals/<goal>/logbook.jsonl                   append-only; one per goal, each entry names its slice, but a stored entry, which records a put goal or roadmap version
  goals/<goal>/logbook.lock                    only while a `shipit log` runs: its process id, made with create-new, removed when it ends
  goals/<goal>/slices/<slice>/build-plan.md    one build plan per slice
  goals/<goal>/slices/<slice>/plan-review.md   the plan review that approved the build plan
  goals/<goal>/slices/<slice>/reviews/round-<k>/<kind>.md   one file per review of a fix round
  goals/<goal>/runs.jsonl                      appended by the agent hooks; one line per role agent that ended
  receipts/plan-review/<file hash>.json         review of a roadmap or a build plan
  metrics/<goal>.toml                          the completion record: the issues made for the goal's known issues, and its repository
  used/<goal>                                  the path of the goal's repository: a used goal name that no metrics file keeps (metrics.keep = false; of a goal over several: in every repository)
```

`shipit check` writes `receipts/check/`; `shipit receipt` writes the review, test-drive and
plan-review receipts; `shipit receipt`, `shipit log` and `shipit start` append to the logbook of a
goal; `shipit coverage` writes `receipts/coverage/`; the agent count (the hook `shipit claude-agent-count`) appends to `goals/<goal>/runs.jsonl` and, in the user folder, to `sessions.jsonl` and `shipit-makers.jsonl`; `shipit complete` first writes the folded coverage file in the working copy and stages it (Completion record), then writes `metrics/<goal>.toml` and then
deletes the folder `goals/<goal>/` (with `metrics.keep = false`, of a goal over several in every repository, it then writes `used/<goal>` and deletes `metrics/<goal>.toml`). `shipit store put` puts a goal or roadmap version, recording it in the logbook, and the build plans, plan reviews and reviews (Store put). Later commands add files and never change this layout. Receipts are keyed by the work and not by a goal, so they
stay at the root of their folder. The coverage map of a slice is not here: it is committed in the project, at
`.shipit/coverage/<goal>/<slice>.toml` and, once the goal completes, the folded file `.shipit/coverage/<goal>.toml`.

## Rules

- `<tree>` is the git tree hash (`git rev-parse HEAD^{tree}`): a receipt belongs to the
  content of a commit, not to the commit.
- Every file is written under a temporary name in its own folder, then moved into place with an atomic
  rename: a reader sees the old file or the whole new one. The data is not synced to disk first, so after a crash or power
  loss the receipt may be missing or empty: verify then says there is no receipt, and the check is run again.
- Reading never creates folders.
- Review, test-drive and plan-review receipts are never overwritten: a new one is made under a temporary name and
  hard-linked to its final name, which fails if the name is taken.
- Logbooks are appended, never rewritten.
- A logbook entry is one JSON line with an `event`: `receipt`, `note`, `known-issue`, `answer`, `agree`, `dispute`, `no-wait`, `same`, `fixed`, `shipped`, `started`, `raise` or `stored`. The text of a `note` is only read as an owner model (`owner model: <role> <model>:<effort>`), never as a verdict, a no-wait, a join or a fix; those are entries of their own (formats.md, Verdicts, Joins and fixes, No-wait). A line that is none of these, or a known event with a missing or malformed field, is damage: the command stops with `logbook <path> line <n> is not a logbook entry; fix that line by hand`.
- `shipit log` reads the logbook, decides and appends under one lock, the file `goals/<goal>/logbook.lock`, made with create-new and removed when the command ends. A second `shipit log` on the goal waits about two seconds, then stops: `goal <goal> is locked by another shipit log (process <pid>): <path> exists; try again, and if no shipit log is running, delete that file`; exit 2. A `shipit log` that was killed leaves the file: delete it by hand once none runs. The other writers of the logbook (`shipit receipt`, `shipit start`, `shipit store put`) take no lock: each appends its line in one write.
- A last line with no newline that is no entry (a write that stopped) does not stop a reader: it is left out, and `shipit log` says `shipit: logbook <path> line <n> is cut short (a write that stopped): it is ignored, and the next entry removes it`. Every append drops such a tail before it writes, and a last line that is whole but has no newline gets its newline. A bad line before the last one still stops the command, with its number.
- Check receipts, coverage records and the completion record are replaced atomically (the rename above).
- Every receipt is one JSON object with `kind`, `version`, `key`, `time` (UTC, ISO 8601) and
  `tool` (`shipit <version>`).

## The user folder

The goals and the session and agent records are in one folder of the user, shared by every repository on the machine. It is `$XDG_DATA_HOME/shipit` when `XDG_DATA_HOME` is an absolute path, else `$HOME/.local/share/shipit` (an empty value is unset).

```
<user folder>/
  goals/, receipts/plan-review/, metrics/, used/   as above
  sessions.jsonl               the sessions file
  sessions.jsonl.lock          its lock
  shipit-makers.jsonl          the agent record (docs/claude-code.md, The record)
  shipit-makers.jsonl.lock     its lock
```

Every line starts with `"repo"`, the git common directory of its repository, and a command reads only the lines of its own repository; the notice that the hooks are not loaded reads every line of `sessions.jsonl` and `shipit-makers.jsonl`, since a session id is unique on the machine. A record is written while its lock file is held, so a completion that rewrites a record loses no line that another session appends.

A session start (`startup` and `resume`) or the return of a role agent's call makes the folder, in a repository whose setup file is in the working tree or at HEAD, and an admitted agent start makes it when it is gone. A session is noted only when the user folder and the repository's store folder are both there.

When neither variable gives a folder, the message is `no user folder: HOME is not set`: a hook says it on stderr and the work goes on, the agent gate refuses the start of a role, and every goal command exits 2. Every write there that fails (a goal file, a logbook line, a plan-review receipt, a completion record or mark, a lock or a delete) reads `<what failed>. <hint>`, where `<hint>` is `If Claude's sandbox refused it, add this to ~/.claude/settings.json: "sandbox": {"filesystem": {"allowWrite": ["<folder>"]}}` ([Claude's sandbox](claude-code.md#claudes-sandbox)).

## Which goals a command means

Each goal records its repository in `goals/<goal>/repos.toml`, written by the first `shipit store put goal`:

```toml
[[repo]]
name = "shipit"
path = "/home/u/Projects/shipit"
```

`path` is the repository's main working copy, the same for every worktree, and `name` its folder. A goal over several repositories has one `[[repo]]` table per repository, a blank line between two, in the order they were given; the first is the repository of the goal's own work. A file with no entry, or with one name twice, is not readable. Two paths are the same repository when they are the same after symbolic links are resolved.

A command that names a goal over several repositories with `--goal` runs from any folder: one of them, a parent folder with no git repository, or another repository. It works in the main working copy of the repository it needs, or in the folder's own when that is it. The goal's own work (the goal, the roadmap, the roadmap's plan review, a proof step) is in the first repository; the work of a slice is in the slice's: the one its `repo` names in the newest roadmap. A slice that was started before its goal grew has none, and is in the first. `shipit start` does so too: it makes the slice's branch, map and worktree there, by that repository's setup. The refusals, exit 2:

- `repository <name>: no git working copy at <path>; if it moved: shipit store repo <name>=<new path> --goal <goal>`
- `slice "<slice>" is in repository "<name>", which goal "<goal>" does not have (<a>, <b>): store a roadmap version that names one of them`
- `slice "<slice>" names no repository of goal "<goal>" (<a>, <b>): store a roadmap version that names one`
- `no slice named "<slice>" in the roadmap of goal "<goal>"`

Some commands are about the folder they run in, whatever goal is named, and need a `cd <repository>` or the slice's worktree: `shipit check`, `verify`, `coverage`, `recheck`, `measure`, `lint`, `session-name`, `setup`, `store put setup`, `store show setup`, `init`, `deinit` and the git hooks. `shipit pack` prints the rules of the slice's repository with `--goal` and `--slice`, of the goal's first one with `--goal` alone, and of the folder's with neither. `shipit validate` of a form needs no repository and no `--goal`; `validate roadmap --goal` reads the goal's repositories.

Inside a git repository the setup of that repository is loaded first, for `--goal` of another one too: where it has none, the command stops with that message. Run it from the parent folder then.

On the branch of a slice of another repository the coverage of `shipit check` fails with `slice "<slice>" of goal "<goal>" is in repository <name> (<path>), not in this one`, after the words on the goal that cannot be read; where the slice was not started here, the notice that only the committed map is checked stays.

Outside any git repository a command with `--goal`, or `shipit complete <goal>`, stands in the first repository of the goal whose working copy is there, for a goal in one repository too, and a name that no goal has is refused: `no goal named "<goal>" in the store`. With no `--goal` it keeps the error `not inside a git repository; go to the project folder first: ...`.

Inside a repository a command means the goals whose `repos.toml` names it. `--goal`, or the goal of a `slice/<goal>/<slice>` branch, that is the goal of another repository is refused, exit 2:

- `goal "<goal>" is a goal of <path>: run ShipIt there (cd <path>)`
- `<goal> in <name>: missing, <path> is gone; if it moved: shipit store repo <new path> --goal <goal>`
- `<goal>: no repository recorded; shipit store repo <path> --goal <goal>`

A `repos.toml` that cannot be read records no repository: `shipit status` and a command that needs the goal print the `no repository recorded` line above, as for a missing file. `shipit store put goal` stops on it, and `shipit store repo <path>` replaces it, keeping the old file (Store repo).

A goal whose `repos.toml` lists this repository alone, while its newest stored roadmap has the key `repo`, runs no slice, not even one without the key: `shipit store repo <path>` on a damaged list, or a `[[repo]]` table taken out by hand, can leave that. `--goal`, or the goal of a slice branch, is refused, exit 2: `<goal>: its roadmap names the repository of a slice, and <file> lists one repository: put the list of several back there, or store a roadmap without the key repo (docs/store.md, Store repo)`, `<file>` being the goal's `repos.toml`. `shipit status` prints that as the goal's one line and judges no slice of it; its slice branches are no unknown goal and still count as started. `shipit store put goal` and `roadmap`, `shipit store repo`, `shipit validate roadmap --goal` and `shipit store show` of its goal or roadmap still take it. From another repository, or outside one, commands show the goal's usual line, the one it has without the key, which leads to its repository; the agent gate refuses an agent of it from any folder ([claude-code.md](claude-code.md#the-gates)). A goal with no roadmap, or with one that cannot be read, is not held back.

A goal named by no folder goes on to `no goal named "<goal>" in the store`, as before. `shipit status` without `--goal` also prints the line of each goal whose repository is gone or not recorded, under the other lines, and only that line speaks for such a goal: it is never shown as not started, its slice branches are no unknown goal and still count as started, and status does not say that the store has no goal.

Outside any repository `shipit status` (and `shipit status --all`) shows each goal over several repositories in full (below), then lists every other goal of the user folder by name, one line each, and exits 0: `<goal> in <name>: cd <path>` (a path that needs quoting is one quoted shell word), or one of the two lines above for a goal whose repository is gone or not recorded. With no goal it prints `no open goal in <user folder>`. `--goal` shows that goal in full there, also one in one repository. `--json` and `--summary` there need `--goal`, else they keep the error `not inside a git repository; go to the project folder first: ...`.

**Status of a goal over several repositories.** It is shown in full from outside, from each of its repositories (with that repository's other goals) and, with `--goal`, from any other one, where plain status does not name it and `--all` prints `<goal> in <a>, <b>: shipit status --goal <goal>`. Each slice is judged with the setup, the base and the receipts of its own repository, the review of the roadmap with those of the first.

- A slice's line names its repository: `<goal>/<slice> (<repository>): <state>. Next: ...`, and so do the line of a merged slice and the list of shipped ones; `--json` has it as `"repo"`. A proof step has none.
- A started slice counts only in its own repository, against that repository's own `slices` limit. The first line then names each one, the repository stood in first: `· started: backend 0 of 3, frontend 2 of 1 (over the cap)`. `started` of `--json` stays the count of the repository stood in, or outside of the first one, whose `status_update_max_lines` counts there too.
- For a slice of a repository that status does not stand in, commands name the folder: `cd <worktree> && shipit check` and `git -C <repository> push -u origin <branch>`, the line of a worktree to remove has `git -C <repository>` in each of its commands, with the whole path of the worktree, and a started slice has the line `  worktree: <path>` under its own. A path below the current folder is relative to it, any other is absolute. This holds for a goal in one repository shown from outside too. A command with `--goal` runs from any folder and names none.
- A repository that is not there, or cannot be read (its setup does not load, or your personal settings do not fit it), makes the goal one line for each: `<goal>: repository <name>: no git working copy at <path>; if it moved: shipit store repo <name>=<new path> --goal <goal>`, or `<goal>: repository <name> (<path>): <why>`. No slice of it has a line, and its slice branches still count as started, as `shipit start` counts them: not the branch of a slice that has shipped or was split; all of them when the roadmap or the logbook cannot be read. With `--goal --json` that line is the error, exit 2.
- A slice with no known repository has no line: the refusal above is on the goal's line, and its branch still counts as started where it is.
- An unknown slice branch in a repository that status does not stand in ends with ` (in <path>)`.

`shipit status --all` lists the open goals from any folder. In a git repository with no setup it prints the same as outside one, where plain `shipit status` stops as before (`no setup file at .config/shipit.toml (see docs/setup.md)`); when a setup is committed elsewhere it also prints, on stderr, plain `shipit status`'s message with what to do ([setup.md](setup.md#loading)). In a ShipIt repository it prints the repository's status in full, with no line cut, then one line `<goal> in <name>: cd <path>` (or `shipit status --goal <goal>` for one over several) for each open goal of another repository; the line of a goal whose repository is gone or not recorded is in the status already and is not repeated. With `--goal` or `--json`, `--all` adds no line of another repository; with `--goal` it still lifts the line cut, as before.

**A name is used once on the machine.** `shipit store put goal` claims the name before it writes the version: it makes `goals/<goal>/` and hard-links `repos.toml` to its place, which fails when the name is taken, so of two sessions that store one name at the same moment exactly one has it. A later version from the same repository (of a goal over several, from one of its repositories) is stored. The refusal, exit 2: `goal "<goal>" is already used (<repository>): pick another goal name`, where `<repository>` is the path the goal's `repos.toml`, its completion record or its `used/<goal>` mark names, or the record or mark itself when it names none. A goal completed in a repository before 0.3.1 (its `metrics/<goal>.toml` or `used/<goal>` in `<git common dir>/shipit`) keeps the name for that repository. A `repos.toml` that cannot be read stops the put: `<path> cannot be read: <why>`; a repository path that is not UTF-8: `the path <path> is not UTF-8`; both exit 2. A goal folder with no `repos.toml` that holds no other file (a crash between the folder and the file) is taken by the next put; one that holds files (its `repos.toml` was lost, or moved by docs/upgrade.md before `shipit store repo`) is refused, exit 2: `<goal>: no repository recorded; shipit store repo <path> --goal <goal>`.

The bats tests give each test its own `XDG_DATA_HOME` (tests/helpers.bash), so no test touches the real user folder.

## Store put

`shipit store put goal <draft> --goal <name> [--repo <name>=<path> --repo <name>=<path> ...]`, `shipit store put roadmap <draft> --goal <name>` and `shipit store put <kind> <draft> --goal <name> --slice <name> [--round <n>]` put a checked draft into the
store, because the store is in the user folder, outside the project: a file-tool write there asks, and
Claude's sandbox may refuse it, while `Bash(shipit *)` allows the command, and ShipIt writes the file itself. A goal or roadmap version is placed in `goals/<goal>/`; each other place is below `goals/<goal>/slices/<slice>/`:

| kind | flags | place | a taken place |
|---|---|---|---|
| `goal` | none | `goal.v<N>.md`, N one above the newest, 1 for the first | refused |
| `roadmap` | none | `roadmap.v<N>.md`, the same | refused |
| `build-plan` | `--slice` | `build-plan.md` | replaced while the slice is not started, refused after |
| `plan-review` | `--slice` | `plan-review.md` (the plan review that approved the build plan) | as `build-plan` |
| `informed-review`, `second-opinion`, `review` | `--slice`, `--round` | `reviews/round-<n>/<kind>.md` | refused |

### The repositories of a goal

`shipit store put goal <draft> --goal <goal> --repo <name>=<path> --repo <name>=<path>` stores a goal over several repositories: one `--repo` for each, two or more, one of them the repository the command stands in; in a folder outside any repository the goal's first one is that, for a new goal the first `--repo`. A name holds letters, digits, `-`, `_` and `.`, and starts with a letter or digit; the value is split at the first `=`. A relative path counts from the current folder, and the path stored is the repository's main working copy, also when a linked worktree is given. The goal's name must be free in each repository that the list adds. `shipit submit goal` takes no `--repo`.

- A later version without `--repo` keeps the list. With `--repo`, the same list in the same order changes nothing. Another order is another list, because the first repository is the one of the goal's own work.
- While the logbook has no start entry, another list replaces the old one, so a wrong or forgotten repository can be put right before work starts.
- After the first start entry (also of a slice that has shipped) every repository stays as it is, with its name, path and place, and new ones can be added at the end. `shipit store repo` sets the path of one that moved.
- A goal in one repository grows the same way: its first `--repo` is the recorded name, which is its folder's. A folder name that no `--repo` can give (one with a space) keeps a started goal in one repository.
- A goal over several never becomes a goal in one repository, also before a start; only a `repos.toml` that cannot be read is replaced with one entry (Store repo).

Each of these is decided before the first write, after `shipit: `:

| Exit | Message |
|---|---|
| 2 | `--repo is only for store put goal; <usage>` |
| 2 | `--repo '<text>' is not <name>=<path>, the name in letters, digits, "-", "_" and "."; <usage>` |
| 2 | `--repo <name> given twice; <usage>` |
| 2 | `--repo names each repository of a goal over several: give two or more, or none for a goal in one repository` |
| 2 | `<path> is not a git repository` |
| 2 | `<name> and <other> are one repository (<path>): a goal names a repository once` |
| 2 | `this repository (<path>) is not in the --repo list: store the goal from one of its repositories` |
| 2 | `goal "<goal>" is already used (<path>): pick another goal name`, `<path>` being the listed repository that holds the old record |
| 1 | `goal "<goal>" has started slices: its repositories stay as they are and new ones go at the end; give --repo <name>=<path> for each of these first, in this order: <name>=<path>, <name>=<path>; shipit store repo sets the path of one that moved` |

For a goal over several, `shipit validate roadmap --goal` and `shipit store put roadmap` also read each of its repositories, once the form is valid, and write nothing there. The setup is the one a command in that repository reads at `HEAD` of its main working copy, so a private setup counts. The roadmap is refused while a repository cannot run a slice, with these lines after the other problems:

| Fact | Line |
|---|---|
| no git working copy at the path | `repository <name>: no git working copy at <path>; if it moved: shipit store repo <name>=<new path> --goal <goal>` |
| two names, one repository | `<name> and <other> are one repository (<path>): a goal names a repository once` |
| no setup, or one that does not load | `repository <name> (<path>): <the message of loading it>` |
| a hook is missing that `shipit init` can add, with a committed setup | `repository <name> (<path>): no ShipIt <hook> hook in <file>: run shipit init --hook-only there` |
| any other missing hook, of one line | `repository <name> (<path>): no ShipIt <hook> hook in <file>[ (<reason>)]: add this line yourself, before any line that ends the hook or reads its input (a new file starts with #!/bin/sh and is executable): <line>` |
| any other missing hook, a lefthook entry | `repository <name> (<path>): no ShipIt <hook> hook in <file>[ (<reason>)]: add this entry yourself, then run lefthook install there:`, then each line of the entry after four spaces |
| the lefthook entry is there, and git runs no hook of lefthook's | `repository <name> (<path>): no ShipIt <hook> hook in <file>: run lefthook install there` |

A missing hook is a warning, and no refusal, only where a tracked hook file owns it: a hook file under `core.hooksPath` that git tracks; lefthook's config where a local entry of ShipIt's would not be seen (a second local file, or a main file other than `lefthook.yml` and `.lefthook.yml`); the pre-commit framework's `.pre-commit-config.yaml`, which ShipIt never reads. The two configs are taken as tracked. Every other clone without the hook is refused, also where `core.hooksPath` leads into the project or the git folder and no tracked hook file is there. With lefthook, the hook git runs must also be one that `lefthook install` wrote, or one that runs ShipIt itself; with husky, `.husky/<hook>` is read and husky's own files under `.husky/_` are not. A hook file that holds ShipIt's line counts, committed or not: commit a new one, so that a slice's worktree has it. The warning is on stderr after `shipit: ` when the roadmap is valid: `repository <name> (<path>): the ShipIt <hook> hook is not seen in <file>, which ShipIt leaves to the project: see that it runs shipit <hook>`.

`shipit store put setup <draft>` takes no flag and puts the private setup, which is about the repository: `<git common dir>/shipit/setup.toml`, replaced and recorded in `setup-changes.jsonl`; text in it that ShipIt did not write is kept first in `setup-by-hand-<hash>.toml`, never replacing an earlier copy. Its checks, refusals and output are in docs/setup.md, Changing a private setup; the rules below are for the other kinds.

`shipit store put coverage-map <draft> --goal <goal> --slice <slice>` puts the done-when map of a slice with a private setup, `.git/shipit/coverage/<goal>/<slice>.toml` (docs/setup.md, A private slice), and with `--goal` alone the private fold of a completed goal, `.git/shipit/coverage/<goal>.toml`, which must exist. The draft is checked as a map, or as a fold whose `goal` line is `<goal>` or starts with `<goal>: `, and replaces the file whole. An old file that does not parse is text ShipIt did not write: it is kept first in `coverage-by-hand-<hash>.toml`, never replacing an earlier copy, and the put then also prints `kept the text ShipIt did not write at .git/shipit/coverage-by-hand-<hash>.toml`; a put over a file that parses keeps no copy. It prints `wrote the coverage map of <label> (private)`, or, for the same bytes, `the coverage map of <label> already holds this map: nothing written` (exit 0), where `<label>` is `<goal>/<slice>` or `<goal>`. A shipped slice's map is put until the goal is completed. A put on the map of a shipped slice or on a fold appends one line to `coverage-changes.jsonl`, after the file is written; a put on a running slice's own map appends none.

`shipit store put coverage-map --skip <test> --goal <goal> [--slice <slice>]` writes no map: on a fold, or on the map of a shipped slice, that lists the test, it appends the line of the owner's skip, `<goal>:DW<n> skipped "<test>"` for each item that lists it, and prints `recorded the owner's skip of <test> in the coverage map of <label>`. A draft before `--skip` is an unknown argument.

Refusals, exit 1, nothing written or recorded:
- `shipit: the setup is committed: the coverage map of <goal>/<slice> is .shipit/coverage/<goal>/<slice>.toml in the slice's commits` (show too), or `shipit: the setup is committed: the coverage map of <goal> is .shipit/coverage/<goal>.toml on the base branch`
- `shipit: <goal>/<slice> is not a started slice: store put coverage-map writes nothing`
- `shipit: no coverage map of <goal> at <fold> (for a slice's map give --slice): store put coverage-map writes nothing`, where `<fold>` is `.git/shipit/coverage/<goal>.toml`
- `shipit: <draft> is not valid TOML: <why>`, or `<draft> is invalid:` and its problems; for a fold also `.goal: must be <goal> or start with "<goal>: "`
- `shipit: <goal>/<slice> has not shipped: its map is not guarded, so no warning names it: nothing recorded` (`--skip`)
- `shipit: the coverage map of <label> lists no test <test>: nothing recorded` (`--skip`)

Exit 2: `shipit: coverage-map takes no --round; <usage>` (`--copy` with put is an unknown argument), `--skip` with no test (a usage error, as for any flag with no value), `shipit: <map> is a symbolic link: ShipIt reads no coverage map through a link`, `shipit: cannot write in <folder>` for the kept copy, and `shipit: cannot append to <path>`.

Rules:

- The draft is checked as `shipit validate <kind> <draft>` checks it, and nothing is written when it is not valid.
- The `commit` under `## Files` of a build plan must be a commit of the slice's repository, because `shipit start` compares the files with it (docs/formats.md, Files a build plan names). A build plan already in the store is not looked at again.
- The slice must be a slice of the goal's newest roadmap, not a proof step.
- A goal draft needs numbered done-when items. A roadmap draft is checked as `shipit validate roadmap <draft> --goal <goal>` checks it, and must name that goal in its Slices block.
- Anyone may put a goal or roadmap version, because nothing tells the owner's `!` command from an agent's call (the same file descriptors and environment). An agent puts one only after the owner approves it in chat (the roadmap skill).
- After the file is written, each put appends `{"event":"stored","kind":"goal","version":3,"hash":"<git hash of the file>","time":"…","tool":"shipit …"}` to the goal's logbook. If the hash or the append fails, the version stays and `shipit status` shows it as not recorded.- Names are parsed, so no place leaves `goals/<goal>/`: a round is a number from 1 up.
- Every level from the user folder down to the file's folder is a real folder, never a link; a missing level is made.
- A new file is written under a temporary name and hard-linked to its place, so a taken name is never replaced, a link there included.
- A build plan or a plan review is replaced with an atomic rename only while the slice is not started (shown by `shipit status` as planned or build plan ready). At the full level a replaced build plan needs a new plan review, because the receipt is keyed by the file's hash; a light slice's build plan needs none. A replaced plan review is not tracked: no receipt or status reads the file.
- After the start, a changed build plan is the lead's copy by hand. The old plan-review receipt no longer matches the new version, so a full slice needs a new plan review (`shipit status` shows it); a light one needs none.

It prints `stored <path>` or `replaced <path>`, with the absolute path, on stdout. Exit 0 stored, 1 refused (the draft is not valid, a build plan read at a commit the repository does not have, a roadmap of another goal, or the place is taken), 2 usage, setup, goal, roadmap or slice error, a link on the way, or a write, hash or append that failed.

The refusals, each after `shipit: `:

- `shipit store put takes setup, coverage-map, goal, roadmap, build-plan, plan-review, informed-review, second-opinion or review, not <kind>`
- `<kind> takes no --slice or --round` (`goal` and `roadmap`)
- `<kind> needs --slice <name>`
- `--round is only for informed-review, second-opinion and review`
- `<kind> needs --round <n>`
- `--slice <text>: <rule>`
- `--round <text>: a number from 1 up, with no sign and no leading zero`
- `no slice named "<slice>" in the roadmap of goal "<goal>"`
- `<slice> is a proof step: it has no build plan or reviews`
- `<path> exists and the slice <slice> is started: a changed build plan or plan review is then the lead's copy by hand (docs/store.md)`
- `<level> is a symbolic link; the store holds no links`
- `<path> exists; a store file is never replaced`
- `<draft> is not a valid goal:`, then one problem per line
- `<draft>: the build plan was read at <commit>, which this repository does not have`
- `<draft> names another goal than "<goal>": a roadmap is put under the goal it names`
- `no goal "<goal>" in the store` (a roadmap put, and no goal version is stored); exit 2
- `cannot append to <path>`; exit 2
- `no file at <path>` (the hash of the stored file cannot be read); exit 2
- `cannot write the logbook line: <why>`; exit 2

## What status and the summary show about versions

For a slice with a start entry in the logbook, `shipit status` and the pull-request summary (`shipit status --summary`) show what happened to the goal and the roadmap since it started, one line for each kind that changed: `<kind> v<from> -> v<to> since start`, where `<from>` is the newest version recorded before the start (or, with none, the highest version in the store below the first one recorded after it) and `<to>` is the newest in the store; or `<kind> v<to> since start` when no `<from>` is known. For a goal, the line goes on with `: DW<n> reworded, DW<m> removed` (each id in id order; an item is reworded when its text differs, with every run of whitespace read as one space) or `: done-when items not readable` when a version cannot be read. A line for a slice is on its status line after `Changed:`, and first in the part "Goal and roadmap versions:" of the summary.

For every goal, started slice or not, its goal line in `shipit status` and each summary also name:

- `<kind> v<n>: stored by hand, not recorded`: a version above the lowest recorded one that has no stored entry. When no version of that kind is recorded, its newest version, so an old goal shows it on every status until its next put. On an old goal this flag is constant: it cannot show an edit in place of a version that was never recorded, or of any version below the lowest record.
- `<kind> v<n>: changed by hand after it was stored`: the file's hash is not the one its stored entry holds.
- `<kind> v<n>: recorded but missing from the store`: a stored entry names a version whose file is gone.

With a private setup, a slice's status line after `Changed:` and the part "Private setup:" of its summary, right after "Goal and roadmap versions:", also show what `setup-changes.jsonl` records (docs/setup.md, Changing a private setup):

- `private setup changed during the slice: <fields>`: the fields of every `init --private` or put made while the slice was running, each once, in the order first changed; `its text only` when none of them changed a field;
- `private setup changed by hand, not recorded`: a `by hand` line names the slice, or the slice is running and the file was changed by hand since the newest line;
- `private setup changes not readable: <why>`: the slice is running and the record cannot be read; status goes on.

They also show what `coverage-changes.jsonl` records, and the tests the slice's check kept with a warning (docs/setup.md, A private slice, Guarded tests):

- `guarded coverage map <label>, the owner's choice during the slice: <changes>`: one line per put or skip made while the slice was running, in record order, with its changes comma-joined (`demo:DW1 removed "shipped one", demo:DW1 added "shipped two"`), or `its text only` when the put changed no test;
- `guarded coverage map changes not readable: <why>`: the slice is running and the record cannot be read, `<why>` being `line <n> is not a coverage map change`; status goes on;
- `guarded test not found, and gone from the base too: <name> (<goal>:DW<n>, coverage map <label>)`: each test the coverage record of the slice's current version keeps, ending with `, skipped by the owner` when a skip of that test on that map was recorded while the slice ran.

No line names a private path, since the summary goes into the pull request. A shipped slice keeps the first line, and the second only when a `by hand` line names it.

The limits: a stored line typed into the logbook by hand cannot be told from one the tool wrote, and a slice started without `shipit start` has no start to compare with. A version copied by hand before the start is not recorded, so the span since start can begin at an older version and show that copy's changes as changes since start.

The summary of a slice of a goal over several repositories names, right after its first line, the goal and what the slice comes after:

```
Goal demo, over several repositories (backend, frontend). This pull request is in frontend.
Comes after: alpha in backend, https://example.invalid/pull/7

```

These are the names in the slice's `after` in the newest roadmap, in roadmap order, each once and joined by `; `; a split slice stands for its parts, and with none the line is `Comes after: nothing`. A proof step is `proof step <name>`. The address is asked from `gh` each time, in the working copy of that slice's repository: the first pull request of the branch `slice/<goal>/<slice>` that is open or merged and not from a fork. When none is found, or `gh`, its login, the network or the repository is not there, it is `<slice> in <repository>, pull request not found (branch slice/<goal>/<slice>)`; a slice with no known repository is `<slice>, pull request not found (branch slice/<goal>/<slice>)`. The summary never fails for it. For a goal in one repository there is no such paragraph and no `gh` runs.

## Store show

`shipit store show <kind> --goal <name> [--slice <name>] [--round <n>] [--copy]` prints a store file on stdout,
byte for byte, from any working copy of the project, because Claude Code refuses to read a file under the git
folder, and ShipIt reads it itself. The kinds are the five of Store put at the same places and with the same
flags, `coverage-map` (with a private setup: the slice's map, `--goal` and `--slice`, or a completed goal's private fold, `--goal` alone), and two more:

| kind | flags | file |
|---|---|---|
| `goal` | none | the newest `goals/<goal>/goal.vN.md` |
| `roadmap` | none | the newest `goals/<goal>/roadmap.vN.md` |

Rules:

- It reads the one file and judges nothing: no roadmap is read, and the slice need not be one of the goal's.
- Every level from the user folder down to the file is a real folder, and the file is a regular file, never a link; nothing is made.
- `--copy` prints nothing of the file. It writes a copy into the drafts folder of the current working copy, `<top of the working copy>/.shipit/td/<folder>/store/<file>`, and prints `copied <path>`. For a goal over several repositories, and outside any repository, it is the slice's repository (the first one for `goal` and `roadmap`): its main working copy, unless the command stands in a working copy of it. The folder is the slice, or the goal for `goal` and `roadmap`; the folder `store/` below it, so that a draft in `<folder>` is never touched, is made with a `.gitignore` of the one line `*` (and so is `<folder>` when it has none), so that git ignores both. The file is `build-plan.md`, `plan-review.md`, `round-<n>-<kind>.md`, `goal.vN.md` or `roadmap.vN.md`, and an earlier copy is replaced with an atomic rename. The copy is a draft: ShipIt never reads it back. Claude Code cuts a long file printed in a Bash result to a preview, and reads a file inside the project whole with its Read tool.

Exit 0 shown or copied, 1 the file is not in the store, 2 usage, goal or roadmap error, a link on the way, or a write that failed.

The refusals, each after `shipit: `:

- `shipit store show takes coverage-map, goal, roadmap, build-plan, plan-review, informed-review, second-opinion or review, not <kind>`
- `<kind> takes no --slice or --round` (`goal` and `roadmap`)
- `<kind> needs --slice <name>`, `--round is only for informed-review, second-opinion and review`, `<kind> needs --round <n>`, `--slice <text>: <rule>`, `--round <text>: a number from 1 up, with no sign and no leading zero`, as for Store put
- `<path> is not in the store`
- `no coverage map of <goal>/<slice> at <map>`, or for a fold `no coverage map of <goal> at <fold> (for a slice's map give --slice)` (`coverage-map`; its other refusals are those of Store put), and with `--copy` it writes `.shipit/td/<slice>/store/coverage-map.toml`, or `.shipit/td/<goal>/store/coverage-map.toml` for a fold
- `<level> is a symbolic link; the store holds no links`
- `<level> is a symbolic link; the drafts folder holds no links` (`--copy`, a link below the top of the working copy)
- `no goal named "<goal>" in the store` (the goal has no roadmap folder), `no roadmap in <path>`, `no goal "<goal>" in the store` (`goal` finds no `goal.vN.md`); each exit 2
- `--copy given twice; usage: …`, `--goal given twice; usage: …`, and the other usage errors of Store put (`unknown argument`, `<flag> needs a value`); exit 2

`shipit store show setup [--copy]` prints the private setup `.git/shipit/setup.toml` byte for byte, or with `--copy` writes it to `.shipit/td/setup/store/setup.toml` with the rules of `--copy` above, as a draft for `shipit store put setup` (docs/setup.md, Changing a private setup). With a committed setup it exits 1: `no private setup is in use here: store show setup reads only .git/shipit/setup.toml, and a committed setup is .config/shipit.toml`. Another argument is a usage error (exit 2): `setup takes no --goal, --slice or --round; <usage>`.

## Store repo

`shipit store repo [<name>=]<path> --goal <name>` sets the repository of a goal, for one that moved or has none recorded. It runs from any folder and reads no setup. In a goal in one repository, with none recorded or with a `repos.toml` that cannot be read, the argument is the path, whole, also when it holds a `=`. It replaces `goals/<goal>/repos.toml` whole with the main working copy of the repository at `<path>` (also when `<path>` is a linked worktree) and its folder name, and prints `goal <goal>: repository <name> at <path>`.

A `repos.toml` that cannot be read is replaced too, by that one entry. The command first keeps the old file as `goals/<goal>/repos.toml.bak`, over an earlier copy, and also prints `kept the old file at <file>`. Where the old file listed several repositories, correct the copy and put it back as `repos.toml`. Once slices have started in two repositories, `store repo <path>` cannot repair the file, since no repository holds the branches of all: correct the file by hand, one `[[repo]]` table per repository, in the order they were given. Until the list is back, a goal whose roadmap has the key `repo` runs no slice (Which goals a command means). The other way out is a roadmap version without the key, which `shipit store put roadmap` refuses when a started or shipped slice has the key: such a slice keeps its repository.

The repository must hold the branch of every slice the logbook shows as started and not shipped, as `refs/heads/slice/<goal>/<slice>` or `refs/remotes/origin/slice/<goal>/<slice>`. A shipped slice needs none: its branch is deleted after the merge. In a goal over several, `<name>=<path>` changes the path of that entry alone, and the repository must hold the branches of the slices whose `repo` is `<name>`; the first one also those of the slices with no `repo` (a goal that grew after a start). A goal with no started slice is set with no branch.

| Exit | Message | When |
|---|---|---|
| 0 | `goal <goal>: repository <name> at <path>` | set |
| 1 | `<path> has no branch of the started slices of goal <goal> (slice/<goal>/<a>, slice/<goal>/<b>): name the repository that holds them` | a branch is missing |
| 2 | `no goal named "<goal>" in the store` | the user folder has no folder for the goal |
| 2 | `<path> is not a git repository` | `<path>` is in no git repository |
| 2 | `goal "<goal>" is over several repositories (<names>): shipit store repo <name>=<path> --goal <goal>` | the goal is over several, and the argument is a bare path or names no repository of it |
| 2 | `<name> and <other> are one repository (<path>): a goal names a repository once` | the path is that of another entry |

A write that fails names the sandbox line, as every write in the user folder does.

## Trust

A receipt proves only that this machine ran the checks. Receipts are trusted locally and nowhere
else: the store is not shared, and a CI run rechecks the work and trusts none. A local receipt can be gamed by
design (`shipit check --base <own branch>` compares the slice with itself, and a slice can name a base branch whose setup names itself; `base_ref` shows which base was used): CI's recheck, with its own `--base`, is the gate.

## Check receipt

`receipts/check/<tree>.json`, written by `shipit check`:

```json
{"kind": "check", "version": 1, "key": "<tree hash>", "commit": "<commit hash>",
 "base_ref": "refs/heads/main", "base_commit": "<commit hash of the base>", "base_given": false,
 "size": {"files": 24, "cap": 60}, "commands": ["…"], "setup_source": "committed",
 "time": "2026-11-21T10:00:00Z", "tool": "shipit 0.3.0"}
```

`base_ref` is the full ref the slice was compared with (`refs/heads/<base>` or `refs/remotes/origin/<base>`) and
`base_commit` the commit it was at. For a slice that stands on another one they are the branch below, `refs/heads/slice/<goal>/<below>`, and the
commit the slice was made on. `base_given` is true when `--base` named the base (CI's receipts say so); a receipt
without it reads as not given, and `shipit verify` names the ref of a given base. A check that counted from the record of a slice that stands on another one adds
`"stacked_slice"`, `<goal>/<slice>`, right after `base_given`; the receipt then counts only while that record names `base_ref`'s branch and `base_commit` ([check.md](check.md#a-slice-that-stands-on-another)). When the slice changed only the setup file and the files the base lists in `gate.setup_files` (docs/setup.md), the receipt also has
`"setup_change": true` and `"setup_fields": ["gate.check", "deny.toml"]` (the changed field paths, in the setup's key order, then other keys by name, then the changed listed files by path, in git's order; a file path and a field name share the list),
placed after the setup keys; `shipit verify` says so. Receipts without a setup change have neither key.

`setup_source`, right after `commands`, is the setup the check ran with: `"committed"`, or `"private"` followed by `"setup_hash"`, the git hash of the private file's bytes. A receipt without `setup_source` (0.3.1) reads as committed; one with another word, or `"private"` without a hash, counts as no receipt. A receipt counts only while the setup in use is the one it records (docs/setup.md, Changing a private setup). A private check on a slice branch adds `"map_slice"`, `<goal>/<slice>`, and `"map_hash"`, the git hash of the slice's private map when it has one, after the setup keys; the receipt then counts only while that map is unchanged, and a review of it is keyed by the patch and the map's hash.

## Coverage record

`receipts/coverage/<tree>.json`, written by `shipit coverage` when it runs as a check command of
`shipit check` on a `slice/*` branch, and replaced by a rerun:

```json
{"kind": "coverage", "version": 1, "key": "<tree hash>", "check": "<the check command>",
 "maps": {"demo/beta": {"DW2": ["a test name", "another test name"]}},
 "time": "2026-11-21T10:00:00Z", "tool": "shipit 0.3.0"}
```

`maps` holds every map and folded file committed under `.shipit/coverage/`, keyed `<goal>/<slice>` or `<goal>`, read from
git at the checked commit, with the tests of each done-when item; every one of them ran.

With a private setup, `maps` holds the slice's own map, and the record also has `"kept": [{"map": "old", "item": "old:DW1", "test": "old two"}]` after `maps`: each guarded test the check warned on, keyed by the label of its map. It is left out when empty, so a committed project's record is as before.

## Run records

`goals/<goal>/runs.jsonl` holds one JSON object per line for each role agent of the goal that ended. The agent count (the hook `shipit claude-agent-count`) writes it, and nobody types a line. The records stay in the store: local only, never pushed.

```json
{"kind":"run","version":2,"session":"s1","agent":"a1","role":"maker","goal":"demo","slice":"alpha","time":"2026-11-29T10:02:00Z"}
```

`role`, `goal` and `slice` come from the agent's admitted line (docs/claude-code.md, The record); `slice` is `null` for a role with no slice of its own. A line of version 1 or of 0.3.0 has more keys (tokens, turns, minutes); they are not read, and a line with no agent is not read.

**When a run is recorded.** A role agent (one the agent gate admitted with a goal) is recorded at its stop. A foreground agent stops before its call returns, when no line pairs it with its call yet, so its call's return tells it when the agent's own transcript holds a reply; the return of a background agent's call comes at its launch, when it holds none. `shipit status` reads the lines to name the worktrees of agents that ended.

**The sessions file.** `sessions.jsonl`, in the user folder, has `{"repo":…,"session":…,"transcript":…,"branch":…,"time":…}` for each session, appended at a session start (`startup` and `resume`) and at the return of a role agent's call. It is written only when the user folder and the repository's store folder exist and the hook input names `transcript_path`. The hook makes both folders at a session start (`startup` and `resume`) and at the return of a role agent's call, only in a repository whose setup file is in the working tree or at HEAD. The notice that a session is not in the record reads it, and is not printed for a session that an `admitted` line of the agent record names.

`shipit complete` deletes `runs.jsonl` with the goal's folder. Lines are only appended, never rewritten.

The message of the hook, after `shipit: agent count: `: `goal <goal> is not in the store; the run of agent <id> is not recorded`. A goal that was completed (its `metrics/<goal>.toml` exists) is told nothing, and so is a goal whose `repos.toml` names no repository or another one: its run gets no line. A failure is told on stderr; the hook never stops the work (exit 0).

## Completion record

`metrics/<goal>.toml`, written by `shipit complete <goal> --confirm` when every slice and proof step of the
goal has shipped (a split slice through its parts or a slice after it, which name each of its items). It is all that stays of the goal in the store: the goal's own folder, with its roadmap,
build plans, logbook and run records, is deleted after it is written. Its receipts go too (Leftovers). The session and agent records, in the user folder, lose only the goal's lines (Leftovers).

```toml
[complete]
issues = ["https://example.invalid/issues/1"]
repo = "/home/u/Projects/shipit"
```

A file of 0.3.0 or earlier also holds tables of numbers (`[slices.<slice>]`, `[models.<slice>]`): they are not read, and the file is not rewritten. `[complete]`
holds the addresses of the GitHub issues made for the goal's open known issues, in order, and `repo`, the path of the goal's repository, which keeps the name taken; it is written
before anything is deleted, so a rerun after a failure creates only the missing ones. Until that rerun, once the file records an issue, `shipit log` refuses a known issue, a fix or a join that would change an issue the completion already made (its title or its place among the first ones) (`goal <goal> has a half-done completion (metrics/<goal>.toml): rerun shipit complete <goal> --confirm before logging a known issue, a fix or a join`), so the rerun groups the made issues as the failed run did; a known issue that comes after them, such as one of a slice added later, is logged. Over several repositories only the issues made in the slice's own repository count; when a slice names a repository the goal does not have, nobody can tell which issues are whose, and the event is refused with that line, exit 2. A known issue or a join that goes into an issue already made keeps its title and is logged too, but the issue already on GitHub is not written again, so its `Also logged as` line lacks it. A goal name is
never used again: `shipit store put goal` refuses a name that another repository uses or that a completion record or mark holds (Which goals a command means), and the first start of a goal (its logbook has no `started` entry) is refused when its name has a slice branch on the remote, a `metrics/<goal>.toml` or a `used/<goal>` (in the user folder, or in this repository for a goal completed before 0.3.1), and by nothing else. Over several repositories the remote branch and the files in a repository are judged at the first start in each of them (no `started` entry of a slice of that repository), while those in the user folder are the whole goal's: after any `started` entry of the goal they refuse no start. A record that names the goal (a session line, an admitted line of the agent record) never refuses it, whatever its time, since a lead may label an agent with a goal before the goal is stored. With `metrics.keep = false` (docs/setup.md) `shipit complete` writes the file `used/<goal>`, which holds the repository's path, after it deletes the goal's folder, then deletes this file, last. What stays of the goal is that mark and the joined coverage file in the repository; the name stays taken by the mark. If writing the mark fails, this file stays; if the last delete fails, both stay. The refusal, after `shipit: `: `goal "<goal>" is already used (<where>): pick another goal name; if the remote branches are new, fetch first`, where `<where>` is the remote branch, `metrics/<goal>.toml` or `used/<goal>`.

**The fold.** For a goal with slice maps, `shipit complete <goal> --confirm` first folds them into the file `.shipit/coverage/<goal>.toml` (Folded coverage file in docs/formats.md). It reads the maps committed at HEAD and never the working tree. It removes the goal's slice maps with git, writes the file in the working copy and adds it to the index. This is the first effect, before the metrics file and the issues, so a failed stage leaves no half-done completion. The dry run shows it as `Folds: <n> coverage maps into .shipit/coverage/<goal>.toml.` (`1 coverage map` for one), and a fold that cannot be made is refused in the dry run too, before anything is written. A goal with no slice map folds nothing, and a folded file with no slice map left to fold is not folded again.

The command runs only on the base branch, with every commit of its base ref in it (the last fetch decides: it asks for no network). Otherwise a local base that lacks the goal's merges, and so its maps, would fold nothing in silence. The refusal, exit 2, in the dry run too, for every goal: `shipit: the fold of goal <goal> reads its coverage maps at HEAD: run shipit complete on the branch <base> with every commit of <base ref> in it (git switch <base>, then git pull)`, where `<base ref>` is `origin/<base>`, or `<base>` when there is no remote-tracking branch. The other refusals, before anything is changed:

| Refusal | Exit | When |
|---|---|---|
| `shipit: goal <goal> cannot be folded: <gaps>; nothing was changed` | 1 | a map names an item with no line in the newest goal version or with no test (the gaps are in docs/formats.md, joined by `; `) |
| `shipit: goal <goal> has coverage maps but no goal version in the store: the fold takes each item's line from the newest one` | 2 | the goal has slice maps and the store holds no goal version |
| `shipit: cannot stage the fold of goal <goal>: git rm failed; commit or restore the changes to the maps under <dir> that are not committed, or wait for the git command that holds the index, then run it again; nothing in the store was changed` | 2 | git refuses to remove the maps: one has a change that is not committed or is staged, or another git holds the index (`<dir>` is `.shipit/coverage/<goal>/`) |
| `shipit: cannot stage the fold of goal <goal>: git add failed; take out the ignore rule that matches .shipit/coverage/<goal>.toml (git check-ignore -v .shipit/coverage/<goal>.toml names it), or wait for the git command that holds the index, then run it again; nothing in the store was changed` | 2 | git cannot add the folded file (an ignore rule matches it, or another git holds the index); the maps are already removed in this working copy, so it gives no advice to commit: a commit of that would leave HEAD with no map, and the rerun folds them again from HEAD |

A failed write keeps `cannot write in <dir>`. A GitHub failure after the fold is staged leaves it staged, and its refusal ends `the coverage fold is staged in this working copy and nothing else was deleted: do not commit it before the rerun` (without a fold it ends `nothing was deleted`). Do not commit it before the rerun: the rerun stages the same change, and a commit would put the fold on the base branch, where the rerun finds no slice map, folds nothing and names no fold in its done line, so the plain pull request is easy to forget.

**The pull request.** After the goal's folder is deleted and the leftovers are removed (below), a fold that was staged goes on a new branch `plain/<goal>-coverage` and into a plain pull request, when `gh` is on the PATH and logged in (`gh auth status`) and the repository has a remote `origin`: `git switch -c plain/<goal>-coverage`, `git commit -m <title> -- ':/.shipit/coverage/<goal>.toml' ':/.shipit/coverage/<goal>/'` with the title `Coverage <goal>: the <n> slice maps folded into .shipit/coverage/<goal>.toml (shipit complete <goal>)`, `git push -u origin plain/<goal>-coverage`, `gh pr create --base <base> --head plain/<goal>-coverage`, then `git switch <base>`. The done line ends `<n> coverage maps folded into .shipit/coverage/<goal>.toml and committed on plain/<goal>-coverage: pull request <address>`. The commit takes only the fold: what else the owner has staged stays staged. Without `gh` or the remote, or when a step fails, the completion stays done (exit 0) and the done line says how far the fold got (`staged in this working copy`, `staged on the new branch ...` or `committed on plain/<goal>-coverage`) and why, and then prints, one per line, the commands that are left. Run from outside any repository, it names the repository's folder in each of them: `git -C <path> ...` and `cd <path> && gh ...`. The owner merges the pull request. A lost fold loses no proof: the maps stay committed and CI still reads them. But the fold cannot be made again, since the goal's folder is deleted.

**A private completion.** With a private setup the fold is `.git/shipit/coverage/<goal>.toml`, made from the slices' maps in the git folder and the goal's earlier private fold first, on any branch; the completion record gets no issue address, no issue is opened and no pull request is made: the known issues are printed instead (docs/setup.md, A private slice). After the move to the team setup, `shipit init` writes the private folds and the maps of shipped and running slices as committed files (docs/setup.md, Moving to the team setup); the private maps stay in the git folder, and ShipIt removes nothing there.

**A completion over several repositories.** `shipit complete <goal>` runs from any folder, as every command of such a goal (Which goals a command means). The maps, the fold, the known issues and the leftovers of a slice are its own repository's; the known issues of a proof step, and of a slice the roadmap no longer has, are the first one's. A repository other than the first that holds no slice is left alone: it is not checked and has no line. Only its `metrics.keep` counts: the record `metrics/<goal>.toml` goes only when every repository of the goal says `metrics.keep = false`, and one that cannot be asked did not say it.

The dry run prints one line for the goal, one for each repository with its removals (Leftovers) below it, and the owner's line:

```
goal demo is complete, over several repositories (backend, frontend). Keeps: metrics/demo.toml. Deletes: goals/demo/.
repository backend (/p/backend): GitHub issues to create (1): demo/alpha: second-opinion F1: a problem. Folds: 1 coverage map into .shipit/coverage/demo.toml, in a pull request of its own.
- branch slice/demo/alpha
repository frontend (/p/frontend): Known issues to print (0): none. Folds: 2 coverage maps into .git/shipit/coverage/demo.toml.
- nothing else
Owner: confirm, then run it again with --confirm.
```

A plan review is in the user folder, where every repository finds it: its line is printed once. The issues a private repository prints come after its removals. The parts that change:

| When | Text |
|---|---|
| some say `metrics.keep = false`, not all | `Keeps: metrics/demo.toml (metrics.keep is not false in frontend). Deletes: goals/demo/.` (the names joined by `, `) |
| every one says `false` | `Keeps: nothing ([metrics] keep = false in every repository). Deletes: goals/demo/ and metrics/demo.toml.` |
| no map to fold, committed or private | `Folds: nothing.` |
| joined or fixed known issues | the count: `(1; 2 joined, 0 fixed)` |
| the repository's setup has `owner.decisions` | at the end of its line: ` Owner decisions (1): alpha second-opinion F2: owner: keep the name.` or ` Owner decisions (0): none.`, with the answers of its own slices |
| a repository with answers | the last line: `Owner: check that each owner decision is in docs/decisions.md of backend and in docs/decisions.md of frontend, then confirm, then run it again with --confirm.` (only the repositories with answers) |
| the record has the repository as done | `repository backend (/p/backend): done before: pull request https://example.invalid/pull/2.`; private: `done before: folded into .git/shipit/coverage/demo.toml.`; no map: `done before: no coverage map to fold.` |
| the same, with issues still to make | then ` GitHub issues to create (1): ...` or ` Known issues to print (1): ...` |

**The check of all.** The dry run and `--confirm` first check every repository that has work, and change nothing until all are ready. Every one that is not is named, exit 1 when each problem is a gap in the maps, else 2:

```
shipit: goal demo is not ready in every repository; this run changed nothing:
repository backend (/p/backend): goal demo cannot be folded: DW1 names no test in .shipit/coverage/demo/alpha.toml: name its tests there, or take it out, in a plain pull request; nothing was changed
repository frontend: no git working copy at /p/frontend; if it moved: shipit store repo frontend=<new path> --goal demo
```

The problems: no working copy; a setup that does not load; a slice whose repository the goal does not have, told alone, since then no known issue has a sure place; not on the base tip; a fold that cannot be made; more issues recorded than the goal has; and a coverage branch that ShipIt did not make: `the branch plain/<goal>-coverage is there and is not this fold: rename it (git branch -m plain/<goal>-coverage <new name>)`. A repository whose fold is recorded is not asked for its base or its maps again.

**--confirm over several repositories.** The part of one repository runs to its end before the next one starts, in the order of the goal's list: the fold, its known issues, the coverage pull request with only its own issues, the record, and one line. Then once: the goal's folder goes, and the record too when every repository says `metrics.keep = false` (`used/<goal>` then holds the first one's path); then the leftovers of each repository, under a line `repository <name> (<path>):` when it has any; then the end:

```
repository backend (/p/backend): 1 issues created (https://example.invalid/issues/1); 1 coverage map folded into .shipit/coverage/demo.toml and committed on plain/demo-coverage: pull request https://example.invalid/pull/2
repository frontend (/p/frontend): 0 known issues printed above; 2 coverage maps folded into .git/shipit/coverage/demo.toml
repository backend (/p/backend):
deleted branch slice/demo/alpha
goal demo completed over several repositories (backend, frontend): metrics/demo.toml kept, goals/demo/ deleted
```

| When | Text |
|---|---|
| no map to fold | `...: 1 issues created (<address>); no coverage map to fold`; private: `...: 0 known issues printed above; no coverage map to fold` |
| the pull request could not be opened | `...: 1 issues created (<address>); 1 coverage map folded into .shipit/coverage/demo.toml, committed on plain/demo-coverage, and no pull request is open (git push failed); run each of these alone:`, then the commands that are left, one per line, for that folder: `git -C <path> ...` and `cd <path> && gh ...`. The other repositories go on (exit 0) |
| the record had it as done | `...: done before: pull request <address>`, `done before: folded into .git/shipit/coverage/demo.toml` or `done before: no coverage map to fold`; with new issues then `; 1 issues created (<address>)` or `; 1 known issues printed above` |
| some say `metrics.keep = false`, not all | the end: `goal demo completed over several repositories (backend, frontend): metrics/demo.toml kept (metrics.keep is not false in frontend), goals/demo/ deleted` |
| every one says `false` | the end: `goal demo completed over several repositories (backend, frontend): goals/demo/ and metrics/demo.toml deleted` |

The record holds the addresses of all issues and the first repository's path, as for one repository, then one table for each repository, written after every change:

```toml
[complete]
issues = ["https://example.invalid/issues/1"]
repo = "/p/backend"

[[complete.repository]]
name = "backend"
path = "/p/backend"
issues = ["https://example.invalid/issues/1"]
fold = "https://example.invalid/pull/2"

[[complete.repository]]
name = "frontend"
path = "/p/frontend"
issues = []
fold = "private"
```

`fold` is there once the repository is done: the address of its pull request, `private` for a private fold, or `none` when it had no map to fold. A pull request that could not be opened leaves it out.

**A run that stopped.** What stops the part of one repository (a failed issue, a stage that git refuses, a coverage branch that `git branch -d` does not delete) keeps the goal, with its exit code and its text for one repository, without the words `; nothing in the store was changed`, in this form: `repository <name> (<path>): <text>; done: <the names of the repositories with a fold in the record, or none>; run shipit complete <goal> --confirm again, and it goes on from here`. The rerun, from any folder, does only what is left: a repository with `fold` in the record makes only the known issues logged since; an issue in the record is not made again; a coverage branch with one commit on top of the base branch that holds this same fold is pushed and gets the pull request that is there, or a new one; one with no commit of its own is deleted and made again. A run killed while it stood on the coverage branch leaves that working copy there: the check then names the base branch to switch to. A private repository prints its known issues on every run until the goal is deleted.

**Leftovers.** After the goal's folder is deleted `shipit complete --confirm` removes what the store says belongs to the goal, and says each removal in one line: the worktrees of its shipped slices (`.shipit/wt/<goal>/<slice>`) and of the agents its records name (`.claude/worktrees/agent-<id>`), only when clean (one with changes is listed as `kept, it has changes:` with the command that removes it); the local branches `slice/<goal>/<slice>` of its shipped slices (`git branch -D`; one a kept worktree holds stays); the branches `worktree-agent-<id>` of those agents, also when their worktree is already gone, when they hold no commit of their own, that is every commit of theirs is on the base ref or on a local branch that stays; another agent branch being judged is no branch that stays, so two of them on the same commit of their own are both kept (`git branch -D`; one with commits of its own is kept and named, one a kept worktree holds stays, and one git cannot check is kept); the drafts folders `.shipit/td/<name>` and `.shipit/drive/<name>` for the goal and its slices, except a name another goal's roadmap also holds (when the goals folder cannot be listed or another goal's roadmap cannot be read, only the goal's own drafts folders go); and the goal's lines in `shipit-makers.jsonl` (the calls whose admitted line or `slice/<goal>/…` branch names the goal) and in `sessions.jsonl` (a session only when every goal it names is this one, and never the session that runs the command, which `CLAUDE_CODE_SESSION_ID` names when `CLAUDECODE` is `1`: without its line the next command would say that the hooks are not loaded. That line then names no goal, so it stays unless the session later works for another goal and the completion of that goal removes it). Both files are in the user folder: only the lines of this repository go, read again under each file's lock. A file left with no line is removed. A line that is not a record, or is of another repository, is never touched. A file that cannot be locked, read or written stays and is said: `kept <file>: it cannot be written. <hint>`. When one of the two cannot be locked or read, both keep the goal's lines, and only the one that failed is named. Before those record lines, which go last, it removes the goal's start marks (`<git common dir>/shipit/started/<goal>/`, and `<git common dir>/shipit/stands-on/<goal>/` with the records of what its slices stood on: `shipit start` writes both, and the path tells which), the goal's receipts, and the receipts of work that nothing still holds:

- A review (`informed-review`, `second-opinion`), test-drive or plan-review receipt is the goal's when its `subject` names the goal (`subject.branch` is `slice/<goal>/<slice>`, or `subject.file` starts with `goals/<goal>/`), or, when its `subject` names no goal, when an entry of the goal's logbook names its kind and key (the logbook as the completion read it, before it deleted the goal's folder). A receipt whose `subject` names another goal, or whose kind and key an entry of another goal's logbook names, is never removed; when one of those logbooks, or the goals folder, cannot be read, every receipt of the goal stays.
- A check receipt, coverage receipt or remembered red run names no goal. It stays when its key is the tree (check, coverage) or the commit (red run) of the tip of a holder or of the base ref, or of a commit that a holder reaches and the base ref does not. A holder is a local branch, the HEAD of a worktree (a detached one too), or a remote-tracking branch `origin/slice/<g>/<slice>` of another open goal `<g>` (a slice in review whose local branch was deleted). What the completion removes (its shipped branches, its clean worktrees) holds nothing. Behind the tips, work on the base needs no receipt, so a commit the base reaches holds none: a branch that stays keeps the receipts of its tip, also after a merge into the base, but not of the merged commits behind it, and a squash commit with a slice's tree holds that tree only while it is the tip of the base. When git cannot list the worktrees or the branches, cannot find the base ref, or cannot read the commits of a holder, or the goals folder cannot be listed, all of them stay.
- Only a file whose name is a hash and `.json` (`receipts/review/<patch id>/<kind>.json` for a review) is removed; a temporary file, any other name and a symbolic link are never touched. An emptied `receipts/review/<patch id>/` folder is removed.

The dry run's paragraph holds `After the issues it also removes what the lines below name.`; after the paragraph comes one line per removal, in the order of --confirm. Both modes print each kept line in the place of its step:

| Dry run | --confirm |
|---|---|
| `- worktree <path>` | `removed worktree <path>` |
| `- kept, it has changes: <worktree line>` | `kept, it has changes: <worktree line>` |
| `- branch <branch>` | `deleted branch <branch>` |
| `- kept branch <branch>: a worktree has it checked out` | `kept branch <branch>: a worktree has it checked out` |
| `- kept branch worktree-agent-<id>: it has commits of its own (git branch -D worktree-agent-<id>)` | the same without `- ` |
| `- kept branch worktree-agent-<id>: git cannot tell whether it has commits of its own` | the same without `- ` |
| `- drafts .shipit/<td or drive>/<name>` | `removed drafts .shipit/<td or drive>/<name>` |
| `- kept drafts .shipit/<td or drive>/<name>: it holds the worktree <paths>` (a worktree git lists inside it) | the same without `- ` |
| `- start marks <git common dir>/shipit/started/<goal>`, and the same for `<git common dir>/shipit/stands-on/<goal>` | `removed start marks <path>` |
| `- receipt <path>` (sorted by path) | `removed receipt <path>` |
| `- <a> check receipts, <b> coverage receipts and <c> red runs that no local branch or worktree holds, in <git common dir>/shipit` (only when one is not 0; `1 check receipt`, `1 coverage receipt`, `1 red run` for one) | `removed <the same text>` |
| `- <n> lines of goal <goal> from <file>` (`1 line` for one) | `removed <n> lines of goal <goal> from <file>` |
| `- <file>: no line of another goal is in it` (the file would be left with no line) | `removed <file>: no line of another goal was in it` |
| `- kept the receipts of goal <goal>: the logbook of goal <other> cannot be read` or `: the goals folder <user folder>/goals cannot be listed` | the same without `- ` |
| `- kept the check and coverage receipts and red runs: <why>` | the same without `- ` |
| `- nothing else` (no line above) | nothing |

`<why>` is `cannot list the worktrees (git worktree list failed)`, `cannot list the slice branches`, `cannot list the local branches`, `git log failed`, `git log printed a line that is not a commit and a tree`, `the goals folder <user folder>/goals cannot be listed`, or the message of a base branch that is not found. A file that cannot be removed is said as `kept <path>: it cannot be removed`. Each check receipt, coverage receipt and red run gets no line of its own: the count and the folder name them all. --confirm finds the receipts of work again after the branches step, from the worktrees and branches that are really left, so it may keep more than the dry run said, never less. Nothing here stops the completion, which is already done. A completion stopped after the goal's folder is deleted leaves what it had not removed yet: a rerun stops at the missing goal, so remove the rest by hand.

## In code

`src/edge/store.rs` finds the store folder (it creates nothing) and writes each file as above.
