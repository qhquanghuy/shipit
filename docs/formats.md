# Formats

Every machine-readable format ShipIt reads is written as a fenced `toml` block (or, for the goal, as a numbered list) in a
Markdown file; the one exception is the test output that `shipit coverage` reads (Test lines). This page says each one in plain words. Terms are in [vocab.md](vocab.md); the setup file is in
[setup.md](setup.md). Every problem is one line, `<path>: <message>`, in the same form as the setup's.

The hidden command `shipit format` runs the readers and prints what they parsed as one line of compact JSON. It is how
the formats are tested; other commands call the same readers. `shipit format messages` prints every message the code can print, one per line,
and a test holds this page against it: every message
in a table's `Message` column is one of them, and every one of them is in one of those
columns. The messages marked below as shared come from the setup's rules.

## Reading a text file

A file is read as UTF-8 text. Nothing is created. Exit 2 with one of:

| Message | When |
|---|---|
| `no file at <path>` | the path is missing, is a folder, or cannot be read |
| `<path> is not UTF-8 text` | the bytes are not UTF-8 |

## Fenced block

A section is the lines under a heading line (`## Slices`, written exactly, no trailing space) up to the next line that
starts with `# ` or `## `. Fences are read as in CommonMark: a line of three or more backticks or tildes, up to three
spaces in, opens a fence, and a line of the same mark, at least as long, closes it. A heading, a block or a numbered
line inside a fence is text, not structure. A byte order mark at the start and carriage returns are ignored.

The block is the one fence in the section whose info string is exactly `toml` (so not `TOML`, not `toml x`). A fence
inside another fence is never a block, and a block in another section is never borrowed. If the heading is missing or
the section has no block, there is no block. These are errors, never guesses, in every file the formats read (roadmap, goal, plan):

| Message | When |
|---|---|
| `a fence opened at line <line> is never closed` | a fence anywhere in the file has no closing line |
| `"<heading>" appears twice` | the heading is there twice outside a fence |
| `more than one toml block under "<heading>"` | the section has two `toml` fences |
| `raw HTML opens at line <line>, which hides text from the reader` | a line outside a fence, anywhere in the file, starts (after spaces) with `<` and a letter, `/`, `!` or `?`, or holds `<!--` |

TOML errors give line numbers that count from the first line of the block, not of the file.

## Roadmap

Heading `## Slices`. `shipit format roadmap <file> [<goal file>]` reads it; it needs no setup and no repository.

```toml
goal = "demo"             # the goal's name: lowercase letters, digits and "-", starting with a letter

[[slice]]
name = "alpha"            # lowercase letters, digits and "-", starting with a letter; not "roadmap"
after = []                # names of slices or proof steps; no repeats; not itself
meets = ["DW1"]           # done-when ids of this goal: DW1 or demo:DW1; no repeats
owns = ["src/alpha.rs", "docs/"]   # at least one path, no repeats
test_drive = false

[[proof]]                 # work outside a slice (an owner's live test, another repository)
name = "live-proof"
after = ["alpha"]
meets = ["DW15", "DW16"]
how = "a pull request to another repository, run from its session"
```

The top level holds exactly `goal` and `slice` (required, at least one) and `proof` (optional). A slice has exactly the
keys above and may also hold `repo = "backend"`, the repository of the slice (below), and `split_into = ["alpha-a"]`: the slices that carry the work of a started slice split for being
over the cap; a proof step has `name`, `after`, `meets` and `how`. Names are unique across slices and proof steps. Indexes
in paths start at 0 (`.slice[2].owns[0]`). Roadmap order is the slices, then the proof steps.

**Repositories.** A goal can be stored with several repositories (docs/store.md, The repositories of a goal). Each slice
of its roadmap then names its own with the key `repo`; a goal in one repository leaves the key out, and a proof step has
none. A name holds letters, digits, `-`, `_` and `.`, and starts with a letter or digit. `shipit validate roadmap --goal`
and `shipit store put roadmap` hold each name against the goal's list; with `--goal-file` and in `shipit format roadmap`
only the form of the key is checked. For a goal over several, the two commands then read each repository, and refuse the
roadmap while one cannot run a slice (docs/store.md, The repositories of a goal). The paths of `owns` and `split_into` are compared inside one repository: two
parallel slices may own the same path in two repositories, and a part holds a path of the split slice only in the same
repository. `shipit format roadmap` prints the key only where a slice has it.

**Goal names.** A roadmap names its goal. A slice's branch is `slice/<goal>/<slice>`; it is derived, never written in the
file. Inside a roadmap a plain `DW<n>` is an id of its own goal, and `<goal>:DW<n>` is accepted only when it names that
same goal. Views that span goals write the qualified form, and `shipit format roadmap` prints every done-when id
qualified. That a goal name is unique among goals that have not shipped is not checked here: receipts-and-status owns it,
because only it sees more than one goal.

**Paths.** An `owns` path is written as git lists it: relative, no `.` or `..` segment, no empty segment, no segment that starts or ends with a space, no `\`, `*`, `?` or
`[`, and only printable ASCII characters (so no control character and no non-ASCII one). A trailing `/` is dropped, so `docs/` and `docs` are one path. A path holds itself and every
path below it (`docs` holds `docs/x.md`; `src/a` does not hold `src/ab.rs`). Case and Unicode spellings are not compared: `SRC/a` is another path (a known issue).

A done-when item that no automated test can prove is met by a proof step, never by a slice.

The rules that need the whole roadmap run only when every element is valid on its own, in this order: unknown names
(`after`, then `split_into`), then a split slice's paths its parts do not own, then a cycle, then overlapping `owns`.

| Path | Message |
|---|---|
| `.<key>` | `unknown key`, `missing` (shared) |
| `.slice[i]` | `must be an object` (shared) |
| `.goal` | `must be lowercase letters, digits and "-", starting with a letter` |
| `.slice` | `must be a non-empty array of objects` |
| `.proof` | `must be an array of objects` |
| `.slice[i].name` | `must be lowercase letters, digits and "-", starting with a letter, and not "roadmap"` |
| `.slice[i].name` | `"<name>" is used twice` |
| `.slice[i].after` | `must be an array of slice or proof step names` |
| `.slice[i].after[j]` | `must be a slice or proof step name` |
| `.slice[i].after[j]` | `"<item>" is listed twice` |
| `.slice[i].after[j]` | `"<name>" cannot come after itself` |
| `.slice[i].meets` | `must be an array of done-when ids` |
| `.slice[i].meets[j]` | `must be a done-when id of this goal, written DW4 or <goal>:DW4` |
| `.slice[i].owns` | `must be an array of paths`, `must list at least one path` |
| `.slice[i].owns[j]` | `must be a path inside the repository, written like src/a.rs or docs/` |
| `.slice[i].test_drive` | `must be true or false` |
| `.proof[i].how` | `must be a non-empty string` |
| `.slice[i].after[j]` | `no slice or proof step named "<name>"` |
| `.slice` | `after makes a cycle: <names>` |
| `.slice[i].owns[j]` | `"<path>" is also owned by <name>, which runs in parallel` |
| `.slice[i].split_into` | `must be a non-empty array of slice names` |
| `.slice[i].split_into[j]` | `must be a slice name` |
| `.slice[i].split_into[j]` | `"<name>" cannot be split into itself` |
| `.slice[i].split_into[j]` | `no slice named "<name>"` |
| `.slice[i].owns[j]` | `"<path>" is not owned by a slice it is split into` |
| `.slice[i].repo` | `must be a repository name: letters, digits, "-", "_" and ".", starting with a letter or digit` |
| `.slice[i].repo` | `the goal has no repository "<name>": <names>` |
| `.slice[i].repo` | `must name the repository of the slice: <names>` |
| `.slice[i].repo` | `leave it out: the goal is in one repository` |

The last three `repo` messages need the goal's list (--goal): they are checked once the form is valid, and listed before those on frozen entries.

`.meets[j]`, `.owns[j]` and `.split_into[j]` also say `"<item>" is listed twice` for a repeat (after the path is normalized). `.proof[i]`
replaces `.slice[i]` for a proof step. A cycle is named from the first element, in order, that lies on one, along the
shortest way back to itself, following `after`; for a proof step the path is `.proof`.

**Parallel.** Two elements run in parallel when neither reaches the other through `after`, directly or through others.
Two parallel slices of one repository may not own paths that overlap. The message names the earlier slice, at the later one's path. A slice with `split_into` is left out: each of its `owns` paths must be owned, itself or through a folder above it, by one
of its parts in the same repository, so the check guards them there.

**Waves.** An element with no `after` is in wave 1; any other is one wave after the latest of its `after`. The command
prints the names of each wave, in roadmap order.

**A new version.** With `--goal`, `shipit validate roadmap` (and so `shipit store put roadmap`) compares the draft with
the goal's newest stored roadmap version once the draft's form is valid; with no stored version only the `split_into`
rule below runs, and with `--goal-file` nothing runs (a `split_into` is not checked there; `--goal` is). `shipit format roadmap` checks only the form of `split_into`, not the
rule below, and its JSON leaves it out. An entry is the comment lines right above a `[[slice]]` or
`[[proof]]` header and its table, up to the next entry; a comment with a blank line before the next header belongs to
the entry above it; the lines before the first entry are no entry. An entry is the same when its words (comment markers
and whitespace aside), keys and values are; its place and its whitespace never count. Comment lines above, inside and below the table count; an end-of-line comment does not. A slice or proof step is started
or shipped when the goal's logbook has a start or shipped entry for it. A shipped one cannot change or go; a started one
cannot go, and may change only by gaining `split_into`, its comments and table otherwise equal; one that has not started may change,
move or go. In a goal over several repositories a stored slice with no `repo` (the goal grew after its start) is read as
naming the first one. A slice may carry `split_into` only when the logbook says it has started and not shipped, or when its stored
entry already had the same list; a new list names only slices the newest stored roadmap does not have. A shipped
slice's drift is noted by the plan review, not written into its entry. A split slice is closed: `shipit start` refuses it
(`<slice> is split into <parts>: start one of its parts`), `shipit log <slice> shipped` refuses it (`<slice> is split into
<parts>: its parts ship, not <slice>`), and `shipit status` shows it as split and names its parts. The goal counts it done
when its parts, or a slice after it, name each of its items and have shipped; otherwise `shipit complete` says
`no part of <slice> and no slice after it names <items>`. Limits:
"started" means a start entry in the logbook, so a slice branch made without `shipit start`, or a start made on another
clone, is not seen.

| Message | When |
|---|---|
| `<what> <name> has shipped: its entry cannot change` | a shipped entry changed, `split_into` included |
| `<what> <name> has started: its entry may only gain split_into` | a started entry changed otherwise |
| `<what> <name> has started: its repo cannot change` | a started entry names another repository, or no longer names its own |
| `<what> <name> has <state>: its entry cannot be removed` | no entry of that name in the draft; a rename counts |
| `<file>: cannot tell the entries of the Slices block apart; write each header as a plain [[slice]] or [[proof]] line` | a header the reader cannot see as one, or an entry that is not one table; also, wrongly, a multi-line string whose last line starts with `#` right above a header |
| `slice <name> cannot gain split_into: only a started slice that has not shipped splits, into slices the stored roadmap does not have` | a `split_into` the rule above refuses |

`<what>` is `slice` or `proof step`, `<state>` is `started` or `shipped`; each refusal is a line after
`<file> is not a valid roadmap:`, exit 1, the frozen entries in the stored roadmap's order and then the `split_into`
refusals in the draft's order, at most one per name; the `<file>: cannot tell ..` message is exit 2 when it is about the
newest stored version, and the recovery is to copy in by hand, as the next `roadmap.v<N>.md`, a version whose headers
are plain lines (status shows it as not recorded). That copy is the new baseline: the compare reads the newest stored
file, not the newest recorded one.

## Goal

The goal's done-when items are the lines under a line that is exactly `## Done-when`, up to the next heading, outside
fences, as above. An item is a line that starts `<n>. ` (a number from 1, no sign, no leading zero, no leading space); it
is the id `DW<n>`.

The goal's aim is the first paragraph under a line that is exactly `## The goal`, or under `## Goal` when the first has
no paragraph. Only the fold reads it (Folded coverage file): a goal with neither heading
is folded with `goal = "<name>"` only, and the fold is not refused.

| Message | When |
|---|---|
| `goal: DW<n> is numbered twice` | a number is used by two items |
| `goal: no numbered items under "## Done-when"` | there is no section or no item |
| `goal: <why>` | the file cannot be read with certainty: any message of the fenced block table that applies |

With a goal file, the roadmap is checked against the items:

| Path | Message |
|---|---|
| `<path>.meets[j]` | `"<id>" is not a done-when item of the goal` |
| `DW3` | `no slice` |

The first kind comes first, in path order; the second, in number order, names each item that no slice or proof step meets.

## `shipit format roadmap`

Prints `{"roadmap": …, "waves": [[…], …], "branches": ["slice/demo/alpha", …], "goal": ["demo:DW1", …] | null}`; done-when
ids are printed qualified, paths as normalized, and `branches` holds the derived branch of each slice. Every failure is exit 2:

| Message | When |
|---|---|
| `usage: shipit format <roadmap\|map\|findings\|messages\|branch> …` | no form, or an unknown one |
| `usage: shipit format roadmap <file> [<goal file>]` | other arguments |
| `<file> has no toml block under "<heading>"` | no block under `## Slices` (or `## Done-when coverage` for `map`) |
| `<file>: <why>` | the file cannot be read with certainty: any message of the fenced block table |
| `<file> is not valid TOML: <why>` | the block does not parse |
| `<file> is invalid:` | followed by one problem per line, any problem above, including the goal checks (shared) |

## Slice branch

A slice's branch is `slice/<goal>/<slice>`, built from the goal's name and the slice's name. Any branch that starts with
`slice/` is a slice branch, so a malformed one such as `slice/x` is judged by these rules and never taken for some other
branch; it only parses back into a goal and a slice when it has exactly the two names.

`shipit format branch <branch>` prints `{"is_slice_branch": …, "goal": … | null, "slice": … | null}`.

| Message | When |
|---|---|
| `usage: shipit format branch <branch>` | other arguments |

## Done-when map

A committed file `.shipit/coverage/<goal>/<slice>.toml`, and the same table in the build plan under `## Done-when
coverage`. It says which tests prove each done-when item the change meets. Keys are plain `DW<n>`: the goal is in the path.

```toml
DW4 = ["status: a slice walks from planned to shipped"]

[DW5]
text = "A slice with a done-when item that no named test confirms is never ready to ship."
tests = ["the_state_is_the_longest_chain_that_holds"]
```

Each key is a done-when id; each value is a bare item or a table item. A bare item is a non-empty array of test names. A table item has `tests` (an array of test names, which may be empty: the skeleton `shipit start` writes; the check refuses it until the item names a test) and, optionally, `text`: the item's line from the goal. The build plan's block is compared with the map by its tests only, so it may stay bare. Only the committed map may have empty `tests` (`shipit format map` reads it so too): in the build plan's block, such an item is `.DW4: must be an array of non-empty strings`. Test names are distinct and non-empty. A test name must not
carry a done-when id: `dw` in any case followed at once by a digit (`dw4`, `DW12`; not `dw 4` or `DW-4`). Ids live in the
plan, not in the code. An empty table is valid: it says the change meets no done-when item. Problems are in file order.

| Path | Message |
|---|---|
| `.<key>` | `must be a done-when id such as "DW4"` |
| `.DW4` | `must be an array of non-empty strings`, `must list at least one test name` |
| `.DW4[j]` | `must be a non-empty string` |
| `.DW4[j]` | `a test name must not carry a done-when id` |
| `.DW4.<key>` | `unknown key` (shared) |
| `.DW4.tests` | `missing` (shared), `must be an array of non-empty strings` |
| `.DW4.text` | `must be a non-empty string` |
| `.DW4.tests[j]` | `must be a non-empty string`, `a test name must not carry a done-when id`, `"<item>" is listed twice` |

`shipit format map <file>` reads a TOML file or, for a name ending `.md` (in any case), the block under `## Done-when
coverage`. It prints the map as compact JSON in number order: a bare item as its array, an item with a text as `{"text": …, "tests": […]}`.

| Refusal | When |
|---|---|
| `<goal>:DW<n>: names no test yet: list its tests in <path>` | an item's `tests` is empty; CI checks it too |
| `<goal>:DW<n> "<text>": test not found: <name> (<path>); if it was renamed, write its new name there; if it was removed, name there the test that now proves this item` | a test that a map or the folded file names did not run in the suite; an item with no text leaves out the quoted text |
| `DW<n>: not a done-when item of goal v<N>: ids are never renumbered; ask the owner to restore the item or to rule on the slice` | the store's newest goal version has no item `n` |
| `DW<n>: text differs from goal v<N>; copy its line: <line>` | the item's `text`, every run of whitespace read as one space, is not the goal's line |
| `goal v<N> cannot be read[: <why>]` (exit 2) | the newest goal version cannot be read with certainty |

The two goal rows run for the slice under check when its goal, read from the user folder, has a goal version. `shipit check` on a slice branch reads the goal of the branch in three cases:

- The goal is a goal of this repository and can be read, and the slice is in this repository: the map is compared with it. When this repository has no start mark for the slice (`<git common dir>/shipit/started/<goal>/<slice>`, which `shipit start` writes before it makes the branch), the mark is written first.
- The goal cannot be read, or the slice is in another repository of it, and this repository started the slice: the check fails (exit 2) with `slice <goal>/<slice> was started in this repository, but its goal cannot be read: <why>`.
- The same, and this repository did not start the slice (a teammate's branch, a second clone): only the committed map is checked, and coverage says `shipit: coverage: this repository did not start slice <goal>/<slice> and its goal cannot be read here: only the committed map is checked`.

Without a user folder (`HOME` is not set) the check fails with `no user folder: HOME is not set`. A bare item has no text to compare; its id is still checked.

`shipit start` commits the skeleton as the first commit of the new branch: one commit on the base's tip (or on the head of the slice it is made on) that adds only `.shipit/coverage/<goal>/<slice>.toml`, an item for each id of the slice's `meets`, its `text` the item's line from the newest goal version in the store (no `text` when the store has no goal version, that version has no such item, or the item has no words) and `tests = []`. It writes no file in a working copy and moves no HEAD. A goal version that cannot be read stops the start (exit 2) before anything is made. So does an entry of the base in the map's way (`.shipit` as a file, or a folder at the map's path): it is never replaced. The commit needs `user.name` and `user.email`; without them the start stops (exit 2) and says so. `shipit status` counts a branch whose change is only that skeleton as not made yet. A map already on the base at that path is replaced in the commit (or kept, when the base has the same skeleton), and status still reads `build plan ready` right after the start; the change does not add the map, so once the slice has work the check names it missing. When `shipit check` judges whether a change is setup-only, it leaves the slice's own map out, so a setup-only slice started with `shipit start` still passes.

With a private setup the map is `.git/shipit/coverage/<goal>/<slice>.toml` in the git folder, never committed: `shipit start` makes no commit and writes the skeleton there (docs/setup.md, A private slice).

`shipit status --summary` lists each item the slice meets on its own line, with how it is confirmed and, after ` — `, its line from the newest goal version in the store (none when there is no goal version or it cannot be read).

| Message | When |
|---|---|
| `usage: shipit format map <file>` | other arguments |

`shipit status` reads the coverage record of a slice's current version: an item of the map counts as tested when the record holds it, its key is the version's tree, and the line that wrote it is a `shipit coverage -- ` line of the setup. A record is a local file that anyone on the machine can write: it is a guardrail, and CI's recheck is the gate. The other ways an item is confirmed are in `docs/design.md` (Slice states).

### Folded coverage file

When a goal is complete, its slices' maps are folded into one file, `.shipit/coverage/<goal>.toml`, which a teammate without ShipIt can read. It starts with comment lines that say what the file is and what to do when CI fails on a test it names. Then comes the key `goal` (a non-empty string: the goal's name and its aim) and, for each done-when item, a table with the item's line from the goal as `text` and `tests`, a non-empty array of test names:

```toml
goal = "demo: The demo goal, in one paragraph."

[DW1]
text = "The first item."
tests = ["a test name"]
```

`shipit coverage`, `shipit status` and `shipit format map` read it like a map (the last prints its items as for a map, without the goal line): a test it names that did not run fails the check with the refusal in the table above. An item no slice map names (one proved by a proof step or a test drive, for example) has no block in the file, which is not a fault. The two goal rows above (the text and the id against the newest goal version) never run on a folded file. A table with a top-level `goal` key is read as a folded file, so a slice map that holds one needs a `text` and tests for each item: stricter, never looser. A file `.shipit/coverage/<name>.toml` whose name is no goal name keeps the refusal `<path> is invalid: a coverage map is .shipit/coverage/<goal>/<slice>.toml or .shipit/coverage/<goal>.toml`. Problems come `.goal` first, then each key in file order:

| Path | Message |
|---|---|
| `.goal` | `missing` (shared), `must be a non-empty string` |
| `.<key>` | `must be a done-when id such as "DW4"` |
| `.DW4` | `must be an object` (shared), `must be an array of non-empty strings` (an item with no test) |
| `.DW4.text` | `missing` (shared), `must be a non-empty string` |
| `.DW4.tests` | `missing` (shared), `must be an array of non-empty strings` |
| `.DW4.<key>` | `unknown key` (shared) |
| `.DW4.tests[j]` | `must be a non-empty string`, `a test name must not carry a done-when id`, `"<item>" is listed twice` |

**Who writes it.** `shipit complete <goal> --confirm` writes it, and nobody types it (Completion record in docs/store.md). Over several repositories each one gets its own file, with the tests of its own maps. It starts with these three comment lines, for the goal `<goal>`:

```toml
# The done-when items of goal <goal>, each with the tests that prove it. shipit complete wrote this file from the slices' coverage maps when the goal was completed.
# If CI fails on a test named here: it was renamed (write its new name here) or removed (name here the test that now proves the item).
# The words (goal, done-when, slice) are explained in docs/vocab.md of ShipIt: https://github.com/qhquanghuy/shipit
```

The key `goal` is `<name>: <aim>`: the aim is the first paragraph under `## The goal` of the newest goal version, or under `## Goal` when it has no paragraph under the first, with each line break and run of spaces made one space. A goal with neither is only `<name>`. Each item's `text` is its line in the newest goal version: a text that a map holds is never kept. Its `tests` are the tests of every map of the goal that names the item, each once, in the order the maps are read: the folded file of the goal first, when HEAD holds one, then the slice maps in path order. Two gaps stop the fold, and the refusal names every one:

| Gap | When |
|---|---|
| `DW<n> of <path> has no line in goal v<N>: ask the owner to restore the item, or take it out of <path> in a plain pull request` | the newest goal version has no such item, or its line has no words; `<path>` is the first map that names it |
| `DW<n> names no test in <path>[, <path>…]: name its tests there, or take it out, in a plain pull request` | the maps that name the item name no test for it |

A private fold, `.git/shipit/coverage/<goal>.toml`, has the same form; its second comment line is `# Kept in the git folder by a private setup, and in no commit: if a test named here was renamed or removed, ask the owner for the test that now proves the item, and put this map with shipit store put coverage-map <draft> --goal <goal>.`, and its gaps end as docs/setup.md (A private slice) says. When the team setup takes the private files over, `shipit init` writes it as the committed fold `.shipit/coverage/<goal>.toml` with the committed second line, every other byte kept (docs/setup.md, Moving to the team setup).
## Files a build plan names

The build plan lists the files it changes or relies on under `## Files`, in one toml block:

```toml
commit = "a0e4914eef201b7017629170ff994c38e9aedf03"
files = ["src/commands/start.rs", "docs/store.md"]
```

`commit` is the full id of the commit the files were read at. `files` holds paths as the roadmap's `owns` does (a path
holds everything below it), each once; a file that is not there yet and that an earlier slice adds is listed too. Both keys
are required, and there is no other key.

| Path | Message |
|---|---|
| `.<key>` | `unknown key`, `missing` (shared) |
| `.commit` | `must be a full commit id` |
| `.files` | `must be an array of paths`, `must list at least one path` |
| `.files[i]` | `must be a path inside the repository, written like src/a.rs or docs/`, `"<item>" is listed twice` |

`shipit start` is the last to read it: after its other refusals it compares the trees at `commit` and at the commit
where the branch will be made (the base's tip, or the head of the slice it is made on), so a change made between the reading and the review is seen too. A changed path that
is a listed one, below it or a folder above it stops the start. A stopped start writes nothing. The short update that
follows is step 2 of the skill `shipit-slice`.

| Exit | After `shipit: ` | When |
|---|---|---|
| 1 | `files that the build plan of <slice> names changed since <commit>: <paths>; update the build plan to <target> first (shipit-slice, step 2)` | a listed file changed; `<paths>` names each one, and `<target>` is the new `commit`: the base's tip, or the head of the slice it is made on |
| 1 | `the build plan of <slice> was read at <commit>, which this repository does not have; update the build plan to <target> first (shipit-slice, step 2)` | no such commit in the slice's repository |
| 2 | `the build plan of <slice> has a Files part that cannot be read: <problems>` | a stored build plan with a wrong block (a copy by hand) |
| 0 | `the build plan of <slice> names no files, so changes since its review are not looked for` | a build plan with no such block, from an older ShipIt: a note, and the slice starts |

## What a slice stands on

A slice made on the open branch of another slice (a stacked slice) has a record of it, a whole TOML file in the git
common directory: `shipit/stands-on/<goal>/<slice>.toml`, one for each such slice. Every working copy sees it, and it
outlives the branch below. `shipit start` writes it, and `shipit onto-base` removes it. A slice with no record stands on the base.

```toml
branch = "slice/demo/alpha"                          # the branch of the slice below, of the same goal
commit = "0c83f7d44d8ff4e7206d81cb0b5071dd0fc45010"  # its head when this slice was made on it
```

Both keys are required and no other is known. The slice's own changes are those since `commit` ([check.md](check.md#a-slice-that-stands-on-another)).

| Path | Message |
|---|---|
| `.<key>` | `unknown key`, `missing` (shared) |
| `.branch` | `must be the branch of another slice of this goal` |
| `.commit` | `must be a full commit id` |

## Test lines

`shipit coverage` reads the output of the test command, stdout and stderr together (nextest prints its `PASS` lines on stderr), line by line and keeps the name of each test that passed. Before a line is read, a Nix log prefix is read away: one word with no space in it, then `> ` (`demo-tests> `), once; a word with a space in it is no prefix, and the line is read whole. Then the spaces around the line are read away. A line counts in one of these forms:

- libtest (`cargo test`): `test <name> ... ok`; the name is everything between `test ` and ` ... ok`, so a `#[should_panic]` test, printed `test tests::x - should panic ... ok`, is named `tests::x - should panic`, and a map that names `x` does not find it.
- nextest: `PASS [<time>] <name>`; the name is the last word of the line, so the binary that nextest prints before it is read away.
- TAP (as bats prints it): `ok <n> <name>` or `ok <n> - <name>`, where `<n>` is digits. A TAP line whose name holds `# skip` or `# todo`, in any case, does not count.

Any other line does not count: a failed or ignored test, `not ok`, nextest's `FAIL`, a summary line. A test that prints a line in one of these forms itself is counted as run: the check cannot tell it from the runner's line.

A name in a map matches a passed name that equals it, or else exactly one passed name that ends with `::<name>`: `one` finds `tests::one`. When several end so, the check refuses with `<name>: matches several tests (<names>): give the path`.

A TAP line carries no file, so two bats tests of one name in two files are one name to this check: a map that names it stays proven while either passes. `shipit check` refuses a new test that takes the name of an older one, which passes at the commit that added it; two tests that already share a name are not told apart.

Each row below is an example line, the name it gives, and whether it counts. A test in tests/coverage.bats runs `shipit coverage` over every line of the table and holds that the names of the `yes` rows ran and those of the `no` rows did not.

| Line | Name | Counts |
|---|---|---|
| `test tests::one ... ok` | `tests::one` | yes |
| `PASS [   0.004s] demo tests::two` | `tests::two` | yes |
| `ok 3 coverage: three` | `coverage: three` | yes |
| `ok 4 - coverage: four` | `coverage: four` | yes |
| `demo-tests> ok 5 coverage: five` | `coverage: five` | yes |
| `test tests::six ... FAILED` | `tests::six` | no |
| `test tests::seven ... ignored` | `tests::seven` | no |
| `FAIL [   0.004s] demo tests::eight` | `tests::eight` | no |
| `not ok 9 coverage: nine` | `coverage: nine` | no |
| `ok 10 coverage: ten # SKIP not run` | `coverage: ten # SKIP not run` | no |
| `ok 11 coverage: eleven # todo later` | `coverage: eleven # todo later` | no |
| `two words> test tests::twelve ... ok` | `tests::twelve` | no |
| `a> b> ok 13 coverage: thirteen` | `coverage: thirteen` | no |
| `ok 14a coverage: fourteen` | `coverage: fourteen` | no |

## Findings

A finding is one line, `<label> [(<decorations>)]: <text>` (Conventional Comments), with no control character in it.
Labels: `issue`, `suggestion`, `question`, `nitpick`. Decorations are comma-separated: `blocking`, `non-blocking`, a
proof level (`shown`, `traced` or `opinion`), or a perspective (any other word of lowercase letters and `-`, such as
`security`).

| Label | Decoration | Class |
|---|---|---|
| `issue`, `suggestion` | exactly one `blocking` | must fix |
| `issue`, `suggestion` | exactly one `non-blocking` | nice to fix |
| `nitpick` | no `blocking` | nice to fix |
| `question` | neither | must answer |

**Proof levels.** A must-fix finding names how it is proved:

| Level | What the reviewer gives | What it does |
|---|---|---|
| `shown` | a command that fails today, found in this order: try a test of your own, then the project's program with an input of your own, then a search, before a trace; what it printed and what was expected | blocks as a must fix; the maker commits the failing test first, then the fix |
| `traced` | the steps from an input to the wrong result, each with its file and line, and why no test can show it | blocks; status asks the maker to agree or dispute it |
| `opinion` | no steps | a question or nice to fix; never blocking, so never a fix round on its own: status asks the owner (`owner: answer <kind> <Fn>`) |

A finding about a broken convention ends with `check: <the lint, type or test that would enforce it>` or `check: none, <why>`; when a check can enforce it, the fix adds that check. The tool does not read this part.

A finding names at most one level. A finding with no level is kept without one and counts by its class, as before proof levels; `shipit receipt` names each blocking one of an informed review or a second opinion on stderr, as `shipit: <Fn> names no proof level: a blocking finding is shown or traced`, and still writes the receipt. A receipt written before proof levels reads the same way. The receipt keeps the level as `"proof"`, and `shipit format findings` prints it when the finding names one.

**A receipt from a file.** `shipit receipt <kind> <slice> --from <file>` reads the outcome and the Findings items of a file of that kind, with the checks of `shipit validate`. A file that is not valid gives no receipt: it is refused as `shipit validate` refuses it, exit 1. `shipit validate` names the receipt as the next step of a plan review, an informed review, a second opinion or a test drive (`Next: shipit receipt <kind> <slice> --from <file>`, with ` --goal <goal>` at its end in a folder outside any repository, where `receipt` needs it; `shipit validate` with no `--goal` reads no setup there), and `shipit receipt` names `Next: shipit status`. `--result` and `--finding` still type them by hand, never beside `--from`.

**Verdicts.** The maker answers a traced finding with `shipit log <slice> agree --kind <kind> --finding <Fn> --by <w>` or
`shipit log <slice> dispute --kind <kind> --finding <Fn> --by <w> --reason <why>`. Each appends an entry of its own to the logbook, with
`key` the receipt's key:

```text
{"slice":"<slice>","event":"agree","kind":"<kind>","finding":"<Fn>","key":"<key>","by":"<w>","time":"…","tool":"…"}
{"slice":"<slice>","event":"dispute","kind":"<kind>","finding":"<Fn>","key":"<key>","by":"<w>","reason":"<why>","time":"…","tool":"…"}
```

The text of a `note` is never read as a verdict, so `shipit log <slice> note --text "agree: …"` is only a note. The newest verdict on a finding counts; an `agree` after a `dispute` is the owner ruling for the reviewer, logged by the lead. Only an open traced must-fix finding of the receipt for the slice's current version takes a verdict. `shipit log <slice> answer` closes a finding that is not a question only when it is traced and its newest verdict is a dispute. A line typed into the logbook file by hand in the form above also reads as a verdict, without the checks of `agree` and `dispute`: the logbook is a local file and a guardrail, as the coverage record is.

| Refusal | When |
|---|---|
| `<kind> <Fn> is not traced: only a traced must-fix finding is agreed or disputed` | the finding is not a must fix, or names no `traced` level |
| `a plan-review finding is not agreed or disputed: fix the plan, or log it as a known issue` | `--kind plan-review`: status never asks for a verdict on the plan |
| `<kind> <Fn> is already agreed` | the newest verdict is `agree` |
| `<kind> <Fn> is already disputed` | the newest verdict is `dispute` |
| `<kind> <Fn> is already closed` | a known issue or an answer closed it |
| `dispute needs a --reason that is not blank; <usage>` | `--reason` is empty or only spaces |

**Joins and fixes.** Two more entries of the logbook are for `shipit complete`, which makes one GitHub issue
for each distinct finding that no fix closed:

```text
{"slice":"<slice>","event":"same","kind":"<kind>","finding":"<Fn>","key":"<key>","as_kind":"<kind>","as_finding":"<Fn>","as_key":"<key>","by":"<w>","time":"…","tool":"…"}
{"slice":"<slice>","event":"fixed","kind":"<kind>","finding":"<Fn>","key":"<key>","by":"<w>","text":"<where>","time":"…","tool":"…"}
```

`shipit log <slice> same --kind <kind> --finding <Fn> --as <kind>:<Fn> --by <w>` joins two known issues of one slice: they
make one issue (the second goes into the draft of the first), counted as joined. `shipit log <slice> fixed --kind <kind>
--finding <Fn> --by <w> --text <where>` says where a known issue was fixed: it makes no issue, and is counted as fixed. Both
name the newest known issue of that kind and id, or, with `--key <key>` (and `--as-key <key>` for the second one of `same`), the one of that receipt. A note is never read as either. A fixed known issue is also left out of the "Known issues" of the pull request text (`shipit status --summary`).

| Refusal | When |
|---|---|
| `<kind> <Fn> is not a known issue of <slice>` | `same` or `fixed` names a finding the slice has not logged as a known issue |
| `<kind> <Fn> is already joined with <kind> <Fn>` | `same` names two known issues that one join already links |
| `<kind> <Fn> is already fixed` | `fixed` names a known issue that a `fixed` note already closed |
| `<kind> <Fn> is an open known issue at <n> receipts (<key>, ...): say which was fixed with --key <key>` | `fixed` names an id that is open in more than one receipt, with no `--key`; ids restart in each receipt, so the newest would be a guess |
| `fixed needs a --text that says where it was fixed; <usage>` | `fixed` with no `--text`, or a blank one |
| `--as takes <kind>:<Fn>, for example informed-review:F2; <usage>` | `same` with an `--as` that is not `<kind>:<Fn>` |
| `"<slice>" is a proof step: it has no known issues` | `same` or `fixed` on a proof step |
| `goal <goal> has a half-done completion (metrics/<goal>.toml): rerun shipit complete <goal> --confirm before logging a known issue, a fix or a join` | once a failed `shipit complete --confirm` has made an issue (the kept file records one), a known issue, a `same` or a `fixed` that changes an issue already made (its title or its place) |

**No-wait.** Past the fix-round limit, the reviewer who raised an open must-fix finding says whether it may wait. Its yes is a known issue (`shipit log <slice> known-issue`, with the reviewer's `--by` and its reason). Its no is
`shipit log <slice> no-wait --kind <kind> --finding <Fn> --by <w> --reason <why>`, which appends an entry of its own:

```text
{"slice":"<slice>","event":"no-wait","kind":"<kind>","finding":"<Fn>","key":"<key>","by":"<w>","reason":"<why>","time":"…","tool":"…"}
```

Status then names the finding for the owner (`owner: decide <kind> <Fn>`), at any round, until a known issue closes it or a new version is reviewed. A note is never read as a no-wait. The refusals of a known issue hold too: no receipt for the current version, no such finding, already closed, a question.

| Refusal | When |
|---|---|
| `no-wait needs a --reason that is not blank; <usage>` | `--reason` is empty or only spaces |
| `a plan-review finding takes no no-wait: fix the plan, or log it as a known issue` | `--kind plan-review` |

Ids are `F1…Fn` in the order given. Every refusal is `finding "<finding>": <why>` (a control character in the finding is
shown escaped, so a refusal is one line); the `<why>` is one of:

| Message | When |
|---|---|
| `finding "<finding>": <why>` | the form of every refusal below |
| `a finding is one line, without control characters` | a newline, tab or other control character |
| `must start with issue, suggestion, question or nitpick, then ": "` | no known label, or no `: ` after it and its decorations |
| `"<word>" is not a decoration` | a decoration that is not `blocking`, `non-blocking`, a proof level or a perspective |
| `a finding names at most one proof level: shown, traced or opinion` | two or more of `shown`, `traced`, `opinion` |
| `an opinion is never blocking` | `opinion` with `blocking` |
| `issue and suggestion need (blocking) or (non-blocking)` | neither, or both |
| `a nitpick is never blocking` | `nitpick (blocking)` |
| `a question is neither blocking nor non-blocking` | `question (blocking)` or `question (non-blocking)` |
| `the text after ": " is empty` | nothing after `: ` |

## Results

Review results are `approve`, `approve-after-fixes`, `rework`; test-drive results are `pass`, `findings`. A review or a
test drive is accepted only with a result of its own kind. The blocking rule: `approve` and `pass` allow no must-fix
finding; `approve-after-fixes`, `rework` and `findings` need at least one. Must-answer findings go with any result, and
nice-to-fix findings never decide one.

| Message | When |
|---|---|
| `<result> is a test-drive result` | a review with `pass` or `findings` |
| `<result> is a review result` | a test drive with `approve`, `approve-after-fixes` or `rework` |
| `<result> needs a must-fix finding` | `approve-after-fixes`, `rework` or `findings` without one |
| `<result> allows no must-fix finding` | `approve` or `pass` with one |

`shipit format findings <review|test-drive> <result> [<finding>…]` prints `{"result": …, "findings": […]}`. Findings
that cannot be read are all named, one per line, before the result is judged.

| Message | When |
|---|---|
| `usage: shipit format findings <review\|test-drive> <result> [<finding>…]` | missing arguments, or a kind that is not `review` or `test-drive` |
| `"<word>" is not a result: approve, approve-after-fixes, rework, pass or findings` | an unknown result |

## Harness file

`harness/claude-code.txt` lists the files that may name the harness. It is a plain text file, read by `shipit lint` at the
base branch of the setup (never at the slice's own commit, so a slice cannot loosen the lint for itself). A missing file
lists nothing. Any other tool that reads the file follows the same rules:

- One glob per line, with white space at both ends dropped.
- A blank line, and a line that starts with `#`, say nothing.
- A glob is a path relative to the repository root, written as git lists it. `*` stands for any text inside one folder and
  never crosses a `/`; there is no `**`, no `?` and no negation.

A file that a glob matches may name the harness (Claude Code and its folders and files) without a finding; the lint's other
rules, model names among them, still apply to it. A test of `shipit lint` holds each of these rules.
