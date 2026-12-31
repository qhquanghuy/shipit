# Check and verify

`shipit check` runs the commands in `.config/shipit.toml` on a clean commit, counts the changed files against the size cap, and writes a receipt.
The receipt is a JSON file in the git common directory, keyed by the commit's tree, so every working copy sees it.
After each command the work must be as it was (commit, tree, `git status`, no hidden-edit flags); a command that changes it fails the check, naming the command, and no receipt is written.
A change over the cap also fails and writes no receipt.
On a slice branch whose done-when map names tests, and with a `shipit coverage --` line among the checks, `shipit check` then runs each of them at the commit of the slice that added it, in a copy of that commit, and refuses one that passes there or does not fail (a build error is not red); no receipt is written. A test older than the slice is not run again. A run that passed is remembered in the git folder (`shipit/red-green/`), keyed by the test, the commit that added it and the test command; the next `shipit check` says it reused it and does not run it again. A run that failed is never remembered. `shipit complete` removes the remembered runs that no local branch or worktree holds (docs/store.md, Leftovers).

`shipit verify` exits 0 if the current commit (or the one given) has a valid receipt, 1 if not. It needs no setup file:
a receipt is valid for a tree and nothing else. With no argument it also needs a clean working tree and no hidden-edit flags.

The setup is read from the commit at `HEAD`, never from the working tree. `check` refuses a tracked file marked
skip-worktree or assume-unchanged (git then hides edits to it), and a sparse checkout (checks would not see every
file: `core.sparseCheckout` must be off).

## The base

The base is the branch the size cap is counted against (the files the current commit changes since it left the base)
and the one whose setup the slice is compared with. It comes from `gate.base` in the setup, or from `shipit check --base <name>`,
which wins; CI passes the pull request's base branch there, because the setup is the branch's own word. A base is a branch
name, as `git check-ref-format --branch` accepts it: never a revision such as `HEAD~1`, and never a tag. ShipIt asks git for
the full refs `refs/heads/<base>` and `refs/remotes/origin/<base>` only, so a tag with the same name cannot stand in for the
branch. The ref used for `<base>`: `origin/<base>` when it exists, else the local branch; if neither exists, exit 2. A
setup change is approved by merging it, so it is on `origin` before it judges anything. When `origin/<base>` is used while the local `<base>` is at another commit, `check` says so on stderr: `shipit: comparing with origin/<base>; the local <base> is at another commit (fetch or push if that is not wanted)`. The receipt records the full ref
(`base_ref`) and the commit it was at (`base_commit`).

The slice's own `gate.base` never judges the slice: if the branch it names has a setup whose `gate.base` is another branch,
ShipIt follows that (at most 5 steps) until a branch names itself. A branch with no record that is stacked on a feature branch is therefore
counted, and its setup judged, against the root base that branch's setup names, so its size includes the files of the
branch under it; a slice with a record counts only its own ([A slice that stands on another](#a-slice-that-stands-on-another)). `--base` is taken as given.

A slice can still name a branch whose own setup names itself (a branch that holds its own code): that branch ends the
steps, and the slice is judged by it. `base_ref` in the receipt shows which branch it was. A local check cannot stop
this; CI's `--base` is the real gate.

A base named by the setup may not be the branch being checked, nor point at the commit being checked: it could not vouch
for the checks. Exit 2, and pass `--base <name>`. With `--base`, the base may be HEAD itself (CI on the base branch):
size is 0 and the checks run.

**What a local check cannot do.** `--base <your own branch>` is trusted, because CI must be able to name the real base: a
local check cannot stop you from passing it, and then the slice is compared with itself (size 0, no setup difference). The
recheck in CI, which passes the pull request's real base and trusts no receipt, is the gate. A receipt written on a
developer's machine can be gamed by design: it says that this machine ran the checks, nothing more. The same holds
for a slice that names a base branch whose setup names itself: it is compared with that branch, and `base_ref` in the
receipt shows it. CI's `--base` is the real gate.

## A slice that stands on another

A slice made on the open branch of another slice has a record of that branch and of the commit it was made on
([formats.md](formats.md#what-a-slice-stands-on)). `shipit start` writes it before it makes the branch.

**When a slice is made on another.** All four hold; else the slice waits until every slice it follows has shipped:

- it waits for one other slice only;
- that one is in the same repository, and its branch is there;
- that one is ready to ship and its merge is not seen yet: once it is merged, the new slice waits for the logbook to say so and starts on the base. A slice that is ready to ship stands on the base itself, so a slice on a slice on a slice is never made;
- the branch of that one holds the merge of every other slice that the new one follows.

The start then says `started <slice> on <branch>, made on <branch below> until that one is merged; its worktree: <path>`. It compares
the build plan with the head of the branch below, and the two slices may own the same paths. A start on the base removes a record that an
earlier start of the slice left. A slice that stands on another is never ready to ship: with everything else there, its next step is
`wait for <below> to ship`, then the move. A fix made on the slice below in the meantime reaches the upper one only with the move.

**What counts.** `shipit check` counts the slice's own changes since the recorded commit: for the size, the changed files,
the commits that added its tests, the clones and the secret scan. The receipt names the branch below, so a review
is keyed by the slice's own change too. `shipit measure` and `shipit status` count from the same commit. The setup that judges
is still the base's, at the base's tip:

- a setup field that the slice below changed is refused on the upper one, because this very check would run with a value that the owner has not merged;
- a listed setup file that the slice below changed is not named on the upper one: it is not its change. The check of the slice below names it, and the check after the move holds the upper slice against the base.

`--base` wins over the record, and CI always passes it.

**A record that cannot be used.** One that does not read stops `check`, `measure`, `status` and the push, exit 2, with its file named. One whose commit is
not in the branch's history stops `check` and `measure`, exit 2: `shipit: <file> says <slice> stands on <branch> at <commit>, which is not in its history: the record is out of date; run shipit onto-base <slice> --goal <goal> once <below> has shipped, or delete that file to count from the base again`; status then reads the slice as one with no record.
The record is one file, `.git/shipit/stands-on/<goal>/<slice>.toml`: where no command settles it, delete the file, and the slice counts from the base again.

**The receipt goes with the record.** A receipt that was counted from a record names the slice (`stacked_slice`, [store.md](store.md#check-receipt)) and counts only while that record
names the same branch and commit. Once the record is deleted or changed, `shipit verify` exits 1 and says so (`shipit: the record of what the slice stands on changed after this check`, then the command to run),
the push is blocked, and `shipit status` and `shipit receipt` ask for a new check.

**The push.** A slice with a record is never pushed, whatever its receipts; exit 1:
`shipit: push blocked: <branch> stands on <branch below> and stays here until that one is merged; then run shipit onto-base <slice> --goal <goal> and shipit check, and push again`.

**The move.** Once the slice below is merged and logged shipped, `shipit onto-base <slice>` puts the slice's own commits on the base's
tip, in the slice's worktree. When the slice below was split, every part must have shipped. It then removes the check receipt of the version it ends on and the record, so `shipit check` must run again,
now against the base and its cap. The review stays when the change is the same. It fetches nothing.
A slice below that went in with a merge commit or a fast-forward put its own commits on the base, so nothing is rebased: a fix made on it
after the upper slice was made is then on the base and not in the upper branch.

| It prints, exit 0 | When |
|---|---|
| `moved <slice> from <branch below> onto <base>: run shipit check on it again` | the commits were moved |
| `<slice> is on <base>: only its record of <branch below> was removed; run shipit check on it again` | the branch was on the base already: the slice below went in with its own commits, or the move was made by hand |
| `<slice> stands on no other slice: nothing to move` | there is no record, also on a second run |

A refusal leaves the branch and its record as they were; only a conflict that `--leave-conflict` leaves for you stays half done in the worktree. The slice's worktree, which the command makes when it is missing, stays:

| Refusal | Exit |
|---|---|
| `<slice> stands on <below>, which has not shipped: the owner merges it first` | 1 |
| `the merge of <below> (<commit>) is not on <base>: run git fetch origin first` | 1 |
| `<slice> holds neither <commit> nor the merge of <below>: its record is out of date; delete <file> if <slice> stands on <base>` | 1 |
| `<branch> was pushed, and a pushed branch is never rewritten; once the owner has brought it up to date with <base>, delete <file>` | 1 |
| the branch is checked out outside the slice's worktree: the text of `shipit start` | 1 |
| the slice's worktree is on another branch, its folder is gone, or it cannot be made: the text of `shipit start` | 1 |
| `git rebase stopped and was taken back: the branch is as before. To settle it: shipit onto-base <slice> --goal <goal> --leave-conflict` | 1 |
| with `--leave-conflict`, and on each later run while that rebase is not finished: `git rebase stopped at a conflict and is left in <worktree>: settle it there with git add and git rebase --continue (where that would open an editor, set GIT_EDITOR=true; git rebase --abort takes it back), then shipit onto-base <slice> --goal <goal> again` | 1 |
| with `--leave-conflict`, when git stopped with no conflict to settle: `git rebase failed and left nothing to settle: the branch is as before` | 1 |
| `no branch <branch> here: nothing to move` | 2 |
| uncommitted changes in the slice's worktree | 3 |

One stop is not taken back: `git rebase stopped and could not be taken back: look at <worktree> (git status there says how to go on)`, exit 2.

## Changing the checks

The whole setup, field by field (`gate.max_files`, `agents.order`, `packs.domain`, …), is compared with the base branch's setup as it was where the slice
forked from it. If the base branch's setup has changed since the fork, the check is refused with "merge or rebase" (a
stale base is never mistaken for the slice's own change; a slice whose fields already equal the base tip's, as after a squash merge of its parent, is not refused). The slice's own change is refused, with one exception. If the
slice's diff against the base touches only `.config/shipit.toml` and the files the base's `gate.setup_files` lists (the configs the check tools read, such as `deny.toml`), `check` runs the slice's new checks with its new `gate.max_files` and
environment, prints `shipit: this slice changes the checks (<fields>); setup change: the owner approves it by merging` on
stderr, and writes the receipt with `"setup_change": true` and `"setup_fields"` (the changed fields, then the changed listed files by path). `shipit verify` then
prints `valid receipt for <tree> (setup change)`, with `; --base <ref>` before the closing parenthesis when `--base` named the base. The owner's merge is the approval, and CI rechecks unless the base's setup says `gate.recheck = false`.

A change to a listed file (or to a folder above it, as a symlink or a submodule does) counts as a setup change, with the changed path among the `<fields>`; a listed file that equals the base tip's is not a change, as for the fields. Any other file in the diff together with a setup change is refused (a check added, removed or reordered, a new cap, any
change to `gate.environment`, another `gate.base`): the owner merges setup changes on the base first, or sends them as a slice of
their own (or merge or rebase the base if it moved on). If the base has no setup file yet (adopting ShipIt), a notice is
printed and nothing is compared, but the slice's diff must be only the setup file, `.github/workflows/shipit.yml` and `.claude/settings.json`: with any other file in it the check
is refused as for any setup change, because a base with no setup vouches for nothing.

A receipt covers the content git tracks, as `git status` reports it with submodules never ignored (`--ignore-submodules=none`)
and no file system monitor (`core.fsmonitor=false`); the counts and lists of changed files use `--ignore-submodules=none` too
(a `.gitmodules` entry with `ignore = all` hides nothing). What git itself does not see is outside the check: ignored files,
`.git/info/exclude`, clean filters and `core.autocrlf` (git compares the converted content, not the bytes on disk).

## Run it without the plugin

With Nix, without cloning:

```
nix run github:qhquanghuy/shipit -- check
```

From a clone, `cargo build --release` and run `target/release/shipit` (for example `shipit check` from
inside your project). On x86_64 Linux, `nix build .#static` builds a static binary that runs anywhere.

Needs git 2.39 or newer, and bash (only to run the check commands) on the `PATH`.

Plain `shipit` lists the commands, one short line each, and `shipit help <command>` gives a command's whole text: its usage, what it needs and its exit codes.
