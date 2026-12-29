#!/usr/bin/env bats

bats_require_minimum_version 1.5.0
load helpers
load slice-helpers

# worktree_of_alpha: the slice's worktree, where `shipit start` makes it and with the exclude it adds.
worktree_of_alpha() {
  printf '/.shipit/wt/\n' >>"$(git rev-parse --git-common-dir)/info/exclude"
  git worktree add -q "$(git rev-parse --show-toplevel)/.shipit/wt/demo/alpha" slice/demo/alpha
}

# origin_repo: a repo whose bare origin holds main and the reviewed slice alpha; HEAD is main.
origin_repo() {
  make_slice_repo
  git init -q --bare -b main "$BATS_TEST_TMPDIR/origin.git"
  git remote add origin "$BATS_TEST_TMPDIR/origin.git"
  git push -q -u origin main
  reviewed alpha
  git push -q origin slice/demo/alpha
}

# squash_on_origin: what a pull request's squash merge does to origin's main, made in another clone.
squash_on_origin() {
  local other="$BATS_TEST_TMPDIR/other"
  git clone -q "$BATS_TEST_TMPDIR/origin.git" "$other"
  git -C "$other" config user.name "ShipIt Test"
  git -C "$other" config user.email "test@example.invalid"
  git -C "$other" merge -q --squash origin/slice/demo/alpha >/dev/null
  git -C "$other" commit -q -m "alpha (#1)"
  git -C "$other" push -q origin main
  git -C "$other" rev-parse HEAD
}

wait_for() {
  run --separate-stderr "$SHIPIT_BIN" wait "$@"
}

@test "wait: times out with a line and a non-zero exit when the slice is not merged" {
  origin_repo
  wait_for alpha --timeout 1 --every 1
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: timeout: alpha is not merged into origin/main after 1 seconds" ]
  [ "$output" = "" ]
  [ ! -s "$(user_folder)/goals/demo/logbook.jsonl" ] || ! grep -q '"shipped"' "$(user_folder)/goals/demo/logbook.jsonl"
}

@test "wait: a fetch that fails at every look is told once, and counted when the time is out" {
  origin_repo
  git remote set-url origin "$BATS_TEST_TMPDIR/missing.git"
  wait_for alpha --timeout 2 --every 1
  [ "$status" -eq 1 ]
  local failed="shipit: cannot fetch main from origin (git fetch origin main failed)"
  [ "$stderr" = "$failed"$'\n'"$failed: 3 looks failed"$'\n'"shipit: timeout: alpha is not merged into origin/main after 2 seconds" ]
}

@test "wait: a squash-merged slice is fast-forwarded to, logged shipped and cleaned up, one line each" {
  origin_repo
  worktree_of_alpha
  local squash
  squash=$(squash_on_origin)
  wait_for alpha --timeout 5 --every 1
  [ "$status" -eq 0 ]
  [ "$(sed -n 1p <<<"$output")" = "alpha is merged into origin/main by $squash" ]
  [ "$(sed -n 2p <<<"$output")" = "fast-forwarded main to origin/main" ]
  [ "$(sed -n 3p <<<"$output")" = "logged shipped for alpha" ]
  [[ $(sed -n 4p <<<"$output") == "removed the worktree "*"/.shipit/wt/demo/alpha" ]]
  [ "$(sed -n 5p <<<"$output")" = "deleted the branch slice/demo/alpha" ]
  [ "$(wc -l <<<"$output")" -eq 5 ]
  [ "$(git rev-parse main)" = "$squash" ]
  [ "$(jq -r 'select(.event == "shipped") | [.slice, .commit, .matched] | join(" ")' "$(user_folder)/goals/demo/logbook.jsonl")" = "alpha $squash true" ]
  [ ! -d .shipit/wt/demo/alpha ]
  ! git rev-parse -q --verify refs/heads/slice/demo/alpha
  wait_for alpha
  [ "$output" = "alpha is already shipped" ]
}

@test "wait: a worktree with changes, and a main working copy that is not on the base, are kept and told why" {
  origin_repo
  worktree_of_alpha
  printf 'work\n' >.shipit/wt/demo/alpha/unsaved
  git switch -q -c side
  squash_on_origin >/dev/null
  wait_for alpha --timeout 5 --every 1
  [ "$status" -eq 0 ]
  [ "$(sed -n 2p <<<"$output")" = "kept main where it is: the main working copy is on side, not on main" ]
  [[ $(sed -n 4p <<<"$output") == "kept the worktree "*"/.shipit/wt/demo/alpha: it has uncommitted changes" ]]
  [ "$(wc -l <<<"$output")" -eq 4 ]
  git rev-parse -q --verify refs/heads/slice/demo/alpha
}

@test "wait: a slice worktree that holds another worktree is kept with its branch, also in an ignored folder" {
  origin_repo
  worktree_of_alpha
  printf '/.claude/worktrees/\n' >>"$(git rev-parse --git-common-dir)/info/exclude"
  git worktree add -q -b mine .shipit/wt/demo/alpha/.claude/worktrees/mine main
  squash_on_origin >/dev/null
  wait_for alpha --timeout 5 --every 1
  [ "$status" -eq 0 ]
  [[ $(sed -n 4p <<<"$output") == "kept the worktree "*"/.shipit/wt/demo/alpha: it holds another worktree" ]]
  [ "$(wc -l <<<"$output")" -eq 4 ]
  [ -d .shipit/wt/demo/alpha/.claude/worktrees/mine ]
  git rev-parse -q --verify refs/heads/slice/demo/alpha
}

@test "wait: a slice with no review receipt is refused at once" {
  origin_repo
  wait_for beta --timeout 1
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: beta has no review receipt: nothing was reviewed to ship" ]
}

@test "wait: a usage mistake exits 2" {
  origin_repo
  wait_for
  [ "$status" -eq 2 ]
  wait_for alpha --timeout 0
  [ "$status" -eq 2 ]
  [[ $stderr == "shipit: --timeout must be a whole number of seconds, 1 or more; usage: shipit wait"* ]]
  wait_for proof
  [ "$status" -eq 2 ]
  [ "$stderr" = 'shipit: "proof" is a proof step: it is never merged' ]
}
