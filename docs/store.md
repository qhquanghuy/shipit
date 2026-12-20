# The store

ShipIt keeps its receipts and records in one folder inside the git common directory, so every
working copy of a project (including `git worktree` copies) sees the same files, and git never
tracks them:

```
<git common dir>/shipit/
  receipts/check/<tree>.json                    shipit check
  receipts/review/<patch id>/<kind>.json        kind: informed-review | second-opinion
  receipts/test-drive/<tree>.json
  receipts/plan-review/<file hash>.json         review of a roadmap or a build plan
  receipts/coverage/<tree>.json                 shipit coverage, run by shipit check
  receipts/metric/<tree>/<name>.json            shipit metric, one number per name
  goals/<goal>/goal.vN.md                      one folder per named goal; a changed goal is a new version
  goals/<goal>/roadmap.vN.md                   the goal's roadmap, versioned the same way
  goals/<goal>/logbook.jsonl                   append-only; one per goal, each entry names its slice, but a stored entry, which records a put goal or roadmap version
  goals/<goal>/logbook.lock                    only while a `shipit log` runs: its process id, made with create-new, removed when it ends
  goals/<goal>/slices/<slice>/build-plan.md    one build plan per slice
  goals/<goal>/slices/<slice>/plan-review.md   the plan review that approved the build plan
  goals/<goal>/slices/<slice>/reviews/round-<k>/<kind>.md   one file per review of a fix round
  goals/<goal>/runs.jsonl                      appended by the agent hooks; one line per agent run and per session
  sessions.jsonl                               appended at each session start: the session's transcript
  metrics/<goal>.toml                          kept metrics: one table per slice, numbers only, and the model of each role
  used/<goal>                                  empty: a used goal name that no metrics file keeps (metrics.keep = false)
```

`shipit check` writes `receipts/check/`; `shipit receipt` writes the review, test-drive and
plan-review receipts; `shipit receipt`, `shipit log` and `shipit start` append to the logbook of a
goal; `shipit coverage` writes `receipts/coverage/` and `shipit metric` writes `receipts/metric/`; the agent count (the hook `shipit claude-agent-count`) appends to `goals/<goal>/runs.jsonl` and `sessions.jsonl`; `shipit complete` first writes the folded coverage file in the working copy and stages it (Kept metrics), then writes `metrics/<goal>.toml` and then
deletes the folder `goals/<goal>/` (with `metrics.keep = false` it then writes `used/<goal>` and deletes `metrics/<goal>.toml`). `shipit store put` puts a goal or roadmap version, recording it in the logbook, and the build plans, plan reviews and reviews (Store put). Later commands add files and never change this layout. Receipts are keyed by the work and not by a goal, so they
stay at the root. The coverage map of a slice is not here: it is committed in the project, at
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
- Check receipts, coverage records, metric records and the metrics file are replaced atomically (the rename above).
- Every receipt is one JSON object with `kind`, `version`, `key`, `time` (UTC, ISO 8601) and
  `tool` (`shipit <version>`).

## Store put

`shipit store put goal|roadmap <draft> --goal <name>` and `shipit store put <kind> <draft> --goal <name> --slice <name> [--round <n>]` put a checked draft into the
store, because Claude Code refuses a write under the git folder before any allow rule, and ShipIt writes
the file itself. A goal or roadmap version is placed in `goals/<goal>/`; each other place is below `goals/<goal>/slices/<slice>/`:

| kind | flags | place | a taken place |
|---|---|---|---|
| `goal` | none | `goal.v<N>.md`, N one above the newest, 1 for the first | refused |
| `roadmap` | none | `roadmap.v<N>.md`, the same | refused |
| `build-plan` | `--slice` | `build-plan.md` | replaced while the slice is not started, refused after |
| `plan-review` | `--slice` | `plan-review.md` (the plan review that approved the build plan) | as `build-plan` |
| `informed-review`, `second-opinion`, `review` | `--slice`, `--round` | `reviews/round-<n>/<kind>.md` | refused |

Rules:

- The draft is checked as `shipit validate <kind> <draft>` checks it, and nothing is written when it is not valid.
- The slice must be a slice of the goal's newest roadmap, not a proof step.
- A goal draft needs numbered done-when items. A roadmap draft is checked as `shipit validate roadmap <draft> --goal <goal>` checks it, and must name that goal in its Slices block.
- Anyone may put a goal or roadmap version, because nothing tells the owner's `!` command from an agent's call (the same file descriptors and environment). An agent puts one only after the owner approves it in chat (the roadmap skill).
- After the file is written, each put appends `{"event":"stored","kind":"goal","version":3,"hash":"<git hash of the file>","time":"…","tool":"shipit …"}` to the goal's logbook. If the hash or the append fails, the version stays and `shipit status` shows it as not recorded.- Names are parsed, so no place leaves `goals/<goal>/`: a round is a number from 1 up.
- Every level from `<git common dir>/shipit` down to the file's folder is a real folder, never a link; a missing level is made.
- A new file is written under a temporary name and hard-linked to its place, so a taken name is never replaced, a link there included.
- A build plan or a plan review is replaced with an atomic rename only while the slice is not started (shown by `shipit status` as planned or build plan ready). At the full level a replaced build plan needs a new plan review, because the receipt is keyed by the file's hash; a light slice's build plan needs none. A replaced plan review is not tracked: no receipt or status reads the file.
- After the start, a changed build plan is the lead's copy by hand. The old plan-review receipt no longer matches the new version, so a full slice needs a new plan review (`shipit status` shows it); a light one needs none.

It prints `stored <path>` or `replaced <path>`, with the absolute path, on stdout. Exit 0 stored, 1 refused (the draft is not valid, a roadmap of another goal, or the place is taken), 2 usage, setup, goal, roadmap or slice error, a link on the way, or a write, hash or append that failed.

The refusals, each after `shipit: `:

- `shipit store put takes goal, roadmap, build-plan, plan-review, informed-review, second-opinion or review, not <kind>`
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

The limits: a stored line typed into the logbook by hand cannot be told from one the tool wrote, and a slice started without `shipit start` has no start to compare with. A version copied by hand before the start is not recorded, so the span since start can begin at an older version and show that copy's changes as changes since start.

## Store show

`shipit store show <kind> --goal <name> [--slice <name>] [--round <n>] [--copy]` prints a store file on stdout,
byte for byte, from any working copy of the project, because Claude Code refuses to read a file under the git
folder, and ShipIt reads it itself. The kinds are the five of Store put at the same places and with the same
flags, and two more:

| kind | flags | file |
|---|---|---|
| `goal` | none | the newest `goals/<goal>/goal.vN.md` |
| `roadmap` | none | the newest `goals/<goal>/roadmap.vN.md` |

Rules:

- It reads the one file and judges nothing: no roadmap is read, and the slice need not be one of the goal's.
- Every level from `<git common dir>/shipit` down to the file is a real folder, and the file is a regular file, never a link; nothing is made.
- `--copy` prints nothing of the file. It writes a copy into the drafts folder of the current working copy, `<top of the working copy>/.shipit/td/<folder>/store/<file>`, and prints `copied <path>`. The folder is the slice, or the goal for `goal` and `roadmap`; the folder `store/` below it, so that a draft in `<folder>` is never touched, is made with a `.gitignore` of the one line `*` (and so is `<folder>` when it has none), so that git ignores both. The file is `build-plan.md`, `plan-review.md`, `round-<n>-<kind>.md`, `goal.vN.md` or `roadmap.vN.md`, and an earlier copy is replaced with an atomic rename. The copy is a draft: ShipIt never reads it back. Claude Code cuts a long file printed in a Bash result to a preview, and reads a file inside the project whole with its Read tool.

Exit 0 shown or copied, 1 the file is not in the store, 2 usage, goal or roadmap error, a link on the way, or a write that failed.

The refusals, each after `shipit: `:

- `shipit store show takes goal, roadmap, build-plan, plan-review, informed-review, second-opinion or review, not <kind>`
- `<kind> takes no --slice or --round` (`goal` and `roadmap`)
- `<kind> needs --slice <name>`, `--round is only for informed-review, second-opinion and review`, `<kind> needs --round <n>`, `--slice <text>: <rule>`, `--round <text>: a number from 1 up, with no sign and no leading zero`, as for Store put
- `<path> is not in the store`
- `<level> is a symbolic link; the store holds no links`
- `<level> is a symbolic link; the drafts folder holds no links` (`--copy`, a link below the top of the working copy)
- `no goal named "<goal>" in the store` (the goal has no roadmap folder), `no roadmap in <path>`, `no goal "<goal>" in the store` (`goal` finds no `goal.vN.md`); each exit 2
- `--copy given twice; usage: …`, `--goal given twice; usage: …`, and the other usage errors of Store put (`unknown argument`, `<flag> needs a value`); exit 2

## Trust

A receipt proves only that this machine ran the checks. Receipts are trusted locally and nowhere
else: the store is not shared, and a CI run rechecks the work and trusts none. A local receipt can be gamed by
design (`shipit check --base <own branch>` compares the slice with itself, and a slice can name a base branch whose setup names itself; `base_ref` shows which base was used): CI's recheck, with its own `--base`, is the gate.

## Check receipt

`receipts/check/<tree>.json`, written by `shipit check`:

```json
{"kind": "check", "version": 1, "key": "<tree hash>", "commit": "<commit hash>",
 "base_ref": "refs/heads/main", "base_commit": "<commit hash of the base>", "base_given": false,
 "size": {"files": 24, "cap": 60}, "commands": ["…"],
 "time": "2026-11-21T10:00:00Z", "tool": "shipit 0.3.0"}
```

`base_ref` is the full ref the slice was compared with (`refs/heads/<base>` or `refs/remotes/origin/<base>`) and
`base_commit` the commit it was at. `base_given` is true when `--base` named the base (CI's receipts say so); a receipt
without it reads as not given, and `shipit verify` names the ref of a given base. When the slice changed only the setup file and the files the base lists in `gate.setup_files` (docs/setup.md), the receipt also has
`"setup_change": true` and `"setup_fields": ["gate.check", "deny.toml"]` (the changed field paths, in the setup's key order, then other keys by name, then the changed listed files by path, in git's order; a file path and a field name share the list),
placed after `commands`; `shipit verify` says so. Receipts without a setup change have neither key.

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

## Metric record

`receipts/metric/<tree>/<name>.json`, written by `shipit metric <name> <value>` and replaced by a rerun:

```json
{"kind": "metric", "version": 1, "key": "<tree hash>", "goal": "demo", "slice": "beta",
 "name": "clone-ratio", "value": 2.1,
 "time": "2026-11-21T10:00:00Z", "tool": "shipit 0.3.0"}
```

`goal` and `slice` come from the current branch `slice/<goal>/<slice>` and are `null` on any other
branch. `value` is a finite number, not negative. The history an outlier is judged against is the newest
record of each other slice that has one, and, for a goal that has completed, the numbers in
`metrics/<goal>.toml`: one `[<slice>]` table of `<name> = <number>` lines for each slice.

## Run records

`goals/<goal>/runs.jsonl` holds one JSON object per line for each agent run and each session of the goal. The agent count (the hook `shipit claude-agent-count`) writes it from the transcript Claude Code keeps of the run, and nobody types a line. It records the full model id that ran (`claude-sonnet-5-5`) beside the agent's label, and the tokens per model and kind, the turns and the minutes. The records stay in the store: local only, never pushed. A role agent on a slice:

```json
{"kind":"run","version":2,"session":"s1","agent":"a1","role":"maker","label":"demo·alpha·maker·sonnet:medium","goal":"demo","slice":"alpha","models":{"claude-sonnet-5-5":{"input":1010,"output":3000,"cache_write_5m":10000,"cache_write_1h":0,"cache_read":20000,"searches":0}},"turns":2,"minutes":1,"unread":0,"take":null,"shares":{},"time":"2026-11-29T10:02:00Z","tool":"shipit 0.3.0"}
```

A lead session shared among slices has `agent` and `label` `null`, `role` `lead`, `slice` `null`, and the part each slice takes: `"take":{"models":{"claude-sonnet-5-5":{"input":1051,"output":0,"cache_write_5m":0,"cache_write_1h":0,"cache_read":0,"searches":0}},"turns":5,"minutes":12.5},"shares":{"alpha":{"models":{"claude-sonnet-5-5":{"input":350,"output":0,"cache_write_5m":0,"cache_write_1h":0,"cache_read":0,"searches":0}},"turns":1.5,"minutes":4}}`.

- `models` keeps the tokens of each model id by kind (input, output, the two cache writes, cache reads), because a session can change model; there is no sum over kinds or models. `turns` counts each message once, however many lines of the transcript it was written in (when copies differ, the last wins); `minutes` is the sum of the gaps between the run's timestamped lines, with a gap of more than 30 minutes counted as idle.
- A message whose cache-write total (`cache_creation_input_tokens`) is larger than its 5-minute and 1-hour parts counts the total: the rest is kept as 5-minute writes.
- A message at any speed, tier or region counts its tokens like any other.
- `unread` counts the lines that were not read: not UTF-8 (one line, not the file), not JSON, or an assistant line with no message id, no model id (1 to 64 letters, digits, `.`, `-`, `_`, and `:`, `@`, `/` of a provider's form such as `us.anthropic.claude-sonnet-5-5-v1:0`), no `input_tokens`, `output_tokens`, `cache_creation_input_tokens` or `cache_read_input_tokens`, or counts only under `usage.iterations`; an agent file of a session that cannot be read counts as one more. No text of a transcript but the model id and the branch name reaches a run line, the kept file or the output.
- A line of version 1 (written by 0.2.0, with `tokens`, `dollars` and `unpriced`) still reads: its models' kinds count, and its `tokens`, `dollars`, `unpriced` and per-model `dollars` are not read. Its `take` and `shares` count turns and minutes but no tokens, since a sum cannot be split back into models and kinds; `shipit metric --runs` says how many such runs it counts. The store is never rewritten: a session's newer line replaces it when the session ends or is folded.
- `role` is the role of the agent's admitted line (docs/claude-code.md, The record). For a session it is `slice_lead` when every turn ran on one slice branch of the goal (the line is then a run on that slice), else `lead`.

**When a run is recorded.** A role agent (one the agent gate admitted with a goal) is recorded at its stop and at the return of its call, whichever finds its run line first; a resumed agent writes a newer line. A session is recorded at its end (the hook `SessionEnd`, with a timeout of 60 seconds), once for each goal it names: the goals of its own admitted lines, and the goals of the slice branches its turns ran on, when the goal is in the store. A session that names no goal is not recorded, so a lead session that starts no role agent from `main` does not count. The session's usage is its own transcript and the transcripts of its agents that have no record of their own: helper agents of no role, whose cost is the lead's work. A role agent whose transcript has no turn is recorded with `turns` 0 and an empty `models` at its stop, and not at its launch.

**The newest line of a run.** A run is keyed by its goal and, for an agent, its agent id (an agent can outlive its session); for a session, its session id. The newest line of a key wins, so a resumed agent or session, recorded again, replaces its earlier line.

**The split.** A turn on a branch `slice/<goal>/<slice>` of one of the run's goals goes wholly to that slice. Every other turn is shared equally among the run's goals that have a slice open at its time (among all of them only when none has), and a goal's piece equally among its slices open then; a slice is open from its `started` entry to its `shipped` entry. What no open slice takes stays on the goal. Each turn's own tokens are shared per model and kind, in whole tokens that never get lost: an integer split gives its remainder to the goals in name order, then to the goal's rest. A run with no slice of its own (a lead session, a roadmap-level role agent) has `take`, what its goal takes, and `shares`, what each slice takes of it, rounded down so that the shares never add up to more than `take`.

**A continued session.** A session continued under a new id starts with copies of the old session's lines; only the assistant copies carry `requestSessionId`, and those lines are skipped. Every line of the file up to the last such copy is a copy too: its time counts no minutes. An agent that ran across the continuation is linked into both sessions' folders and counts in each session only for the lines that carry its own id.

**The sessions file.** `sessions.jsonl`, in the store folder, has `{"session":…,"transcript":…,"branch":…,"time":…}` for each session, appended at a session start (`startup` and `resume`) and at the return of a role agent's call, so a session begun with `/clear` or as a fork (sources the start matcher does not read) is seen too. It is written only when the store folder exists and the hook input names `transcript_path`: the hook never makes the folder for it. `shipit complete` and `shipit metric --runs` fold, for a goal, each session of this file that names the goal (an admitted line, or a seen branch of the goal), whose transcript is there and changed after the session's newest line of the goal, or that has none. The folded line is used for that command and not written, so the session that runs `shipit complete` counts up to now, and so does a session whose end hook was killed.

`shipit complete` deletes `runs.jsonl` with the goal's folder, and keeps the sums (Kept metrics). Lines are only appended, never rewritten.

The known limits: Claude Code's transcript form is not a contract, so a changed form is counted as unread lines; a session is folded while it is open only when the sessions file names it with a branch of the goal, or the agent record holds an admitted line of it for the goal, so a session that starts on `main` (or begins with `/clear` or as a fork), starts no role agent and then works on a slice branch is recorded at its end but not folded while it is open; a session that ends while an agent still runs does not count that agent, whose own record comes at its stop.

The messages of the hook, each after `shipit: agent count: `:

- `no transcript at <path>; the run of agent <id> is not recorded`
- `no transcript at <path>; the run of session <id> is not recorded`
- `goal <goal> is not in the store; the run of agent <id> is not recorded`
- `goal <goal> is not in the store; the run of session <id> is not recorded`
- `the hook input names no transcript; the run of agent <id> is not recorded`, and the same for a session

A goal that was completed (its `metrics/<goal>.toml` exists) is told nothing. A failure is told on stderr; the hook never stops the work (exit 0).

## Kept metrics

`metrics/<goal>.toml`, written by `shipit complete <goal> --confirm` when every slice and proof step of the
goal has shipped (a split slice through its parts or a slice after it, which name each of its items). It is all that stays of the goal in the store: the goal's own folder, with its roadmap,
build plans, logbook and run records, is deleted after it is written. Receipts and records are keyed by the work, so they
stay, and so does `sessions.jsonl`, which is the store's and not a goal's.

```toml
[slices.alpha]
clone-ratio = 3
run-claude-sonnet-5-5-cache-read = 20000
run-claude-sonnet-5-5-cache-write-5m = 10000
run-claude-sonnet-5-5-input = 1010
run-claude-sonnet-5-5-output = 3000
run-count = 1
run-minutes = 1
run-turns = 2

[models.alpha]
maker = "claude-sonnet-5-5"

[complete]
issues = ["https://example.invalid/issues/1"]
```

Each `[slices.<slice>]` table holds numbers only: the newest record of each metric of that slice, and the numbers the tool computes, which win over a record of the same name. These names are reserved, and `shipit metric <name> <value>` refuses them:

- from the run records (the newest line of each run, and the sessions folded now): `run-count` (runs on the slice), `run-turns`, `run-minutes`, and `run-<model>-<kind>` for the tokens of each model and kind (`run-claude-opus-5-5-cache-read = 1020355`). `<model>` is the model id lowercased, with each character that is not a letter, a digit or `-` made `-`; two ids that give the same word add up. `<kind>` is `input`, `output`, `cache-write-5m`, `cache-write-1h`, `cache-read` or `searches`; a count of 0 is left out. `searches` is the count of web searches, not tokens, kept per model as `run-<model>-searches`. A run on the slice counts whole; a shared run counts its share. Tokens are summed as whole numbers and are exact up to 2^53. A shared run of version 1 counts its turns and minutes but no tokens.
- A kept file written by 0.2.0 keeps `run-tokens`, `run-dollars` and `run-unpriced`; they are not read, and the file is not rewritten.
- from the logbook and the review receipts: `fix-rounds` (the rounds of `shipit status`) and `findings-shown`, `findings-traced`, `findings-opinion`, `findings-unlevelled`: the findings of each distinct review, second opinion and test drive the slice's logbook names, by their proof level.

`[models.<slice>]` holds, for each role, the sorted distinct model ids of the runs that count on the slice, joined by `, `: the one other text in the file besides the issues. What no slice takes of a goal's runs stays on the goal and is not kept: the file is per slice. `[complete]`
holds the addresses of the GitHub issues made for the goal's open known issues, in order; it is written
before anything is deleted, so a rerun after a failure creates only the missing ones. Until that rerun, once the file records an issue, `shipit log` refuses a known issue, a fix or a join that would change an issue the completion already made (its title or its place among the first ones) (`goal <goal> has a half-done completion (metrics/<goal>.toml): rerun shipit complete <goal> --confirm before logging a known issue, a fix or a join`), so the rerun groups the made issues as the failed run did; a known issue that comes after them, such as one of a slice added later, is logged. A known issue or a join that goes into an issue already made keeps its title and is logged too, but the issue already on GitHub is not written again, so its `Also logged as` line lacks it. A goal name is
never used again: the first start of a goal (its logbook has no `started` entry) is refused when its name has a slice branch on the remote, a `metrics/<goal>.toml` or a `used/<goal>`, and by nothing else. A record that names the goal (a metric record, a session line, an admitted line of the agent record) never refuses it, whatever its time, since a lead may label an agent with a goal before the goal is stored. With `metrics.keep = false` (docs/setup.md) `shipit complete` writes the empty file `used/<goal>` after it deletes the goal's folder, then deletes this file, last. What stays of the goal is that mark and what is outside the goal's folder: the metric records (`receipts/metric/`); the name stays taken by the mark. If writing the mark fails, this file stays; if the last delete fails, both stay. The refusal, after `shipit: `: `goal "<goal>" is already used (<where>): pick another goal name; if the remote branches are new, fetch first`, where `<where>` is the remote branch, `metrics/<goal>.toml` or `used/<goal>`.

**The fold.** For a goal with slice maps, `shipit complete <goal> --confirm` first folds them into the file `.shipit/coverage/<goal>.toml` (Folded coverage file in docs/formats.md). It reads the maps committed at HEAD and never the working tree. It removes the goal's slice maps with git, writes the file in the working copy and adds it to the index. This is the first effect, before the metrics file and the issues, so a failed stage leaves no half-done completion. The dry run shows it as `Folds: <n> coverage maps into .shipit/coverage/<goal>.toml.` (`1 coverage map` for one), and a fold that cannot be made is refused in the dry run too, before anything is written. A goal with no slice map folds nothing, and a folded file with no slice map left to fold is not folded again.

The command runs only on the base branch, with every commit of its base ref in it (the last fetch decides: it asks for no network). Otherwise a local base that lacks the goal's merges, and so its maps, would fold nothing in silence. The refusal, exit 2, in the dry run too, for every goal: `shipit: the fold of goal <goal> reads its coverage maps at HEAD: run shipit complete on the branch <base> with every commit of <base ref> in it (git switch <base>, then git pull)`, where `<base ref>` is `origin/<base>`, or `<base>` when there is no remote-tracking branch. The other refusals, before anything is changed:

| Refusal | Exit | When |
|---|---|---|
| `shipit: goal <goal> cannot be folded: <gaps>; nothing was changed` | 1 | a map names an item with no line in the newest goal version or with no test (the gaps are in docs/formats.md, joined by `; `) |
| `shipit: goal <goal> has coverage maps but no goal version in the store: the fold takes each item's line from the newest one` | 2 | the goal has slice maps and the store holds no goal version |
| `shipit: cannot stage the fold of goal <goal>: git rm failed; commit or restore the changes to the maps under <dir> that are not committed, or wait for the git command that holds the index, then run it again; nothing in the store was changed` | 2 | git refuses to remove the maps: one has a change that is not committed or is staged, or another git holds the index (`<dir>` is `.shipit/coverage/<goal>/`) |
| `shipit: cannot stage the fold of goal <goal>: git add failed; take out the ignore rule that matches .shipit/coverage/<goal>.toml (git check-ignore -v .shipit/coverage/<goal>.toml names it), or wait for the git command that holds the index, then run it again; nothing in the store was changed` | 2 | git cannot add the folded file (an ignore rule matches it, or another git holds the index); the maps are already removed in this working copy, so it gives no advice to commit: a commit of that would leave HEAD with no map, and the rerun folds them again from HEAD |

A failed write keeps `cannot write in <dir>`. A GitHub failure after the fold is staged leaves it staged, and its refusal ends `the coverage fold is staged in this working copy and nothing else was deleted: do not commit it before the rerun` (without a fold it ends `nothing was deleted`). Do not commit it before the rerun: the rerun stages the same change, and a commit would put the fold on the base branch, where the rerun finds no slice map, folds nothing and names no fold in its done line, so the plain pull request is easy to forget.

**The pull request.** After the goal's folder is deleted and the leftovers are removed (below), a fold that was staged goes on a new branch `plain/<goal>-coverage` and into a plain pull request, when `gh` is on the PATH and logged in (`gh auth status`) and the repository has a remote `origin`: `git switch -c plain/<goal>-coverage`, `git commit` of the staged change with the title `Coverage <goal>: the <n> slice maps folded into .shipit/coverage/<goal>.toml (shipit complete <goal>)`, `git push -u origin plain/<goal>-coverage`, `gh pr create --base <base> --head plain/<goal>-coverage`, then `git switch <base>`. The done line ends `<n> coverage maps folded into .shipit/coverage/<goal>.toml and committed on plain/<goal>-coverage: pull request <address>`. Without `gh` or the remote, or when a step fails, the completion stays done (exit 0) and the done line says how far the fold got (`staged in this working copy`, `staged on the new branch ...` or `committed on plain/<goal>-coverage`) and why, and then prints, one per line, the commands that are left. The owner merges the pull request. A lost fold loses no proof: the maps stay committed and CI still reads them. But the fold cannot be made again, since the goal's folder is deleted.

**Leftovers.** After the goal's folder is deleted `shipit complete --confirm` removes what the store says belongs to the goal, and says each removal in one line: the worktrees of its shipped slices (`.shipit/wt/<goal>/<slice>`) and of the agents its records name (`.claude/worktrees/agent-<id>`), only when clean (one with changes is listed as `kept, it has changes:` with the command that removes it); the local branches `slice/<goal>/<slice>` of its shipped slices (`git branch -D`; one a kept worktree holds stays); the drafts folders `.shipit/td/<name>` and `.shipit/drive/<name>` for the goal and its slices, except a name another goal's roadmap also holds; and the goal's lines in `shipit-makers.jsonl` (the launches that name the goal in an admitted line or a `slice/<goal>/…` branch) and in `sessions.jsonl` (a session only when every goal it names is this one). A file left with no line is removed. A line that is not a record is never touched. The dry run says it in one sentence. Nothing here stops the completion, which is already done.

`shipit metric --runs [--goal <name>]` prints these numbers for each goal of the store, or the one named, without writing anything, and works on uncommitted changes. An open goal's numbers are computed now; a completed goal's are read from its file:

```
goal demo (open):
  alpha: findings-opinion 0, findings-shown 1, findings-traced 0, findings-unlevelled 1, fix-rounds 1, run-claude-sonnet-5-5-cache-read 20000, run-claude-sonnet-5-5-cache-write-5m 10000, run-claude-sonnet-5-5-input 1010, run-claude-sonnet-5-5-output 3000, run-claude-zz-9-input 500, run-count 1, run-minutes 2.5, run-turns 4; models: lead claude-zz-9, maker claude-sonnet-5-5
  no slice: run-claude-zz-9-input 500, run-minutes 1.5, run-turns 2
  lines not read: 2
  admitted agents with no run record yet: 1
```

`no slice` is what the goal's shared runs took that no slice took, printed when it holds a token or a turn. `lines not read: <n>` counts the transcript lines that were not read, whose tokens are missing, when there are any. `shared runs of version 1, counted without tokens: <n>` counts the shared runs of version 1 among the newest lines, whose take and shares count no tokens; the kept file of `shipit complete` counts them the same way. The last line counts the role agents the agent gate admitted for the goal that have no line of their own yet. With no goal in the store it prints `no run records and no kept metrics`.

`run-minutes` are agent minutes, not wall-clock time: a lead that waits for an agent counts its wait under 30 minutes, and the agent counts its own minutes too, so a slice's minutes can be more than the time it was open.

The messages of `shipit metric`, each after `shipit: `:

- `'<name>' is kept by the run records (names that start with run- or findings-, and fix-rounds); usage: …`
- `no goal named "<goal>" in the store`
- `no roadmap in <path>; skipped` (on stderr; `--runs` prints the other goals and exits 0)
- `receipt <kind> <key> cannot be read; its <n> findings count as findings-unlevelled` (on stderr, for each review receipt the logbook names that is not in the store or cannot be read; `<n>` is the count of its logbook entry; `shipit complete` says the same and keeps that count)
## In code

`src/edge/store.rs` finds the store folder (it creates nothing) and writes each file as above.
