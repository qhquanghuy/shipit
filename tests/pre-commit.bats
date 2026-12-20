#!/usr/bin/env bats

bats_require_minimum_version 1.5.0
load helpers
load claude-helpers

# A repo on main with the slice branch slice/v1/x, ShipIt's hooks installed, and shipit first on the
# PATH, as git runs the hook with it.
setup() {
  REPO=$(shipit_repo)
  export CLAUDE_PLUGIN_DATA="$BATS_TEST_TMPDIR/plugin-data"
  git -C "$REPO" branch slice/v1/x
  mkdir -p "$BATS_TEST_TMPDIR/bin"
  ln -sf "$SHIPIT_BIN" "$BATS_TEST_TMPDIR/bin/shipit"
  PATH="$BATS_TEST_TMPDIR/bin:$PATH"
  export PATH
  (cd "$REPO" && "$SHIPIT_BIN" init --hook-only >/dev/null)
}

# the slice's worktree, made as shipit start makes it.
slice_tree() {
  mkdir -p "$REPO/.shipit/wt/v1"
  git -C "$REPO" worktree add -q "$REPO/.shipit/wt/v1/x" slice/v1/x
  printf '%s\n' "$REPO/.shipit/wt/v1/x"
}

# commit_here <message>: stage a new file and commit; stderr is in $stderr, the exit code in $status.
commit_here() {
  printf '%s\n' "$1" >"./file-$1.txt"
  git add -A
  run --separate-stderr git commit -q -m "$1"
}

@test "pre-commit: a slice's worktree commits only on its slice branch, and warns on a detached HEAD" {
  local tree head
  tree=$(slice_tree)
  cd "$tree"
  head=$(git rev-parse HEAD)
  git switch -q -c plain/off
  commit_here off-branch
  [ "$status" -ne 0 ]
  [[ $stderr == *"shipit: this worktree is shipit:maker's for slice/v1/x; commit there: git switch slice/v1/x (docs/claude-code.md, Parallel makers)"* ]]
  [ "$(git rev-parse HEAD)" = "$head" ]
  git switch -q --detach
  commit_here rebase-stop
  [ "$status" -eq 0 ]
  [ "$stderr" = "shipit: not checked: HEAD is detached in this maker's worktree, so its commit cannot be matched to its slice branch slice/v1/x (docs/claude-code.md, Parallel makers)" ]
  git switch -q slice/v1/x
  commit_here on-branch
  [ "$status" -eq 0 ]
  [[ $stderr != *"shipit:"* ]]
}

@test "pre-commit: a commit on the base branch is refused, a branch of its own and a fast-forward pass" {
  local head
  head=$(git -C "$REPO" rev-parse HEAD)
  cd "$REPO"
  commit_here on-base
  [ "$status" -ne 0 ]
  [[ $stderr == *"shipit: this is the base branch main, which only moves by fast-forward; make the change on a branch of its own: git switch -c plain/<name>"* ]]
  [ "$(git rev-parse HEAD)" = "$head" ]
  git switch -q -c plain/x
  commit_here on-plain
  [ "$status" -eq 0 ]
  [[ $stderr != *"shipit:"* ]]
  git switch -q main
  run --separate-stderr git merge --ff-only plain/x
  [ "$status" -eq 0 ]
}
