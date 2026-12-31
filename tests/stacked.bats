#!/usr/bin/env bats

bats_require_minimum_version 1.5.0
load helpers
load slice-helpers

RECORD=.git/shipit/stands-on/demo/beta.toml

run_check() {
  run --separate-stderr "$SHIPIT_BIN" check "$@"
}

# receipt_here: the check receipt of the tree at HEAD.
receipt_here() {
  printf '%s/receipts/check/%s.json\n' "$(store)" "$(git rev-parse 'HEAD^{tree}')"
}

@test "stacked: a slice is checked by its own files, with the setup of the base" {
  local log="$BATS_TEST_TMPDIR/vars" below
  stacked_pair gate.max_files=1 "gate.check=[\"echo \$SHIPIT_MERGE_BASE \$SHIPIT_BASE_TIP >'$log'\"]"
  below=$(git rev-parse slice/demo/alpha)
  run_check
  [ "$status" -eq 0 ]
  [ "$(jq -r '[.size.files, .base_ref, .base_commit, .base_given] | join(" ")' "$(receipt_here)")" = \
    "1 refs/heads/slice/demo/alpha $below false" ]
  [ "$(cat "$log")" = "$below $(git rev-parse main)" ]

  git branch -q -D slice/demo/alpha
  rm "$(receipt_here)"
  run_check
  [ "$status" -eq 0 ]
  [ "$(jq -r '[.size.files, .base_commit] | join(" ")' "$(receipt_here)")" = "1 $below" ]

  plain_commit beta-2
  run_check
  [ "$status" -eq 1 ]
  [[ $stderr == *"shipit: too big: 2 files (cap 1) against slice/demo/alpha; split the work into smaller changes"* ]]
}

@test "stacked: a review is keyed by the slice's own change" {
  local key
  stacked_pair
  check_here
  rec informed-review beta --author sonnet:high --by opus:high --result approve
  [ "$status" -eq 0 ]
  key=$(git diff --binary --full-index slice/demo/alpha slice/demo/beta | git patch-id --stable | cut -d' ' -f1)
  [ "$(jq -r .subject.merge_base "$(store)/receipts/review/$key/informed-review.json")" = \
    "$(git rev-parse slice/demo/alpha)" ]
}

@test "stacked: shipit measure gives the head of the slice below" {
  stacked_pair
  run --separate-stderr "$SHIPIT_BIN" measure merge-base
  [ "$status" -eq 0 ]
  [ "$output" = "$(git rev-parse slice/demo/alpha)" ]
}

@test "stacked: a record that is out of date or does not read stops the check" {
  local elsewhere
  stacked_pair
  make_work slice/demo/gamma 1
  elsewhere=$(git rev-parse HEAD)
  git checkout -q slice/demo/beta
  stands_on beta alpha "$elsewhere"
  run_check
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: $RECORD says beta stands on slice/demo/alpha at $elsewhere, which is not in its history: the record is out of date; run shipit onto-base beta --goal demo once alpha has shipped, or delete that file to count from the base again" ]

  printf 'branch = \n' >"$(store)/stands-on/demo/beta.toml"
  run_check
  [ "$status" -eq 2 ]
  [[ $stderr == "shipit: $RECORD is not valid TOML: "* ]]
}

@test "stacked: a setup change of the slice below is refused until the owner has merged it" {
  make_slice_repo
  git checkout -q -b slice/demo/alpha
  write_setup "$(fixture_with 'gate.check=[]' gate.max_files=61)"
  git checkout -q -b slice/demo/beta
  stands_on beta alpha
  plain_commit beta-1
  run_check
  [ "$status" -eq 1 ]
  [[ $stderr == *"this slice changes the checks (gate.max_files); the owner merges setup changes on main first"* ]]
}

@test "stacked: --base wins over the record" {
  stacked_pair gate.max_files=3 'gate.check=[]'
  run_check --base main
  [ "$status" -eq 0 ]
  [ "$(jq -r '[.size.files, .base_ref, .base_commit, .base_given] | join(" ")' "$(receipt_here)")" = \
    "3 refs/heads/main $(git rev-parse main) true" ]
}

# stacked_status: alpha with 11 files, one over the light limit, and beta on it with a reviewed plan
# and only the map skeleton of its start; left on beta.
stacked_status() {
  make_slice_repo
  make_work slice/demo/alpha 11
  git checkout -q -b slice/demo/beta
  stands_on beta alpha
  commit_map demo beta $'[DW2]\ntests = []'
  plan_ready beta
}

@test "stacked: status counts and judges only the slice's own change" {
  stacked_status
  st
  [ "$status" -eq 0 ]
  [[ $(the_line beta) == "demo/beta: build plan ready."* ]]
  plain_commit beta-1
  check_here
  st --json
  [ "$status" -eq 0 ]
  [ "$(jq -c '.goals[0].slices[] | select(.name == "beta") | .review' <<<"$output")" = '{"level":"light","from":"diff","reasons":[]}' ]
}

@test "stacked: status stops at a record that does not read and passes over one that is out of date" {
  stacked_status
  stands_on beta alpha "$(git commit-tree -m elsewhere 'main^{tree}')"
  st
  [ "$status" -eq 0 ]
  [[ $(the_line beta) == "demo/beta: made."* ]]
  printf 'branch = \n' >"$(store)/stands-on/demo/beta.toml"
  st
  [ "$status" -eq 2 ]
  [[ $stderr == "shipit: $RECORD is not valid TOML: "* ]]
}

# push_beta: run the pre-push hook as git does for a first push of beta.
push_beta() {
  local head
  head=$(git rev-parse slice/demo/beta)
  run --separate-stderr "$SHIPIT_BIN" pre-push origin /x \
    <<<"refs/heads/slice/demo/beta $head refs/heads/slice/demo/beta $(printf '%040d' 0)"
}

@test "stacked: a push is blocked while the slice stands on another" {
  stacked_pair
  check_here
  push_beta
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: push blocked: slice/demo/beta stands on slice/demo/alpha and stays here until that one is merged; then run shipit onto-base beta --goal demo and shipit check, and push again" ]

  printf 'branch = \n' >"$(store)/stands-on/demo/beta.toml"
  push_beta
  [ "$status" -eq 2 ]
  [[ $stderr == "shipit: $RECORD is not valid TOML: "* ]]

  rm "$(store)/stands-on/demo/beta.toml"
  check_here
  push_beta
  [ "$status" -eq 0 ]
}

@test "stacked: with the record deleted, a check of the stacked slice no longer counts" {
  stacked_pair gate.max_files=1 'gate.check=[]'
  check_here
  rm "$(store)/stands-on/demo/beta.toml"
  run "$SHIPIT_BIN" verify
  [ "$status" -eq 1 ]
  [[ $output == *"the record of what the slice stands on changed after this check"* ]]
  push_beta
  [ "$status" -eq 1 ]
}

@test "stacked: a listed file that the slice below changed is not the upper slice's change" {
  make_slice_repo
  printf 'deny\n' >deny.toml
  git add deny.toml
  write_setup "$(fixture_with 'gate.check=[]' | sed '/^check = /a setup_files = ["deny.toml"]')"
  git checkout -q -b slice/demo/alpha
  printf 'weaker\n' >deny.toml
  git commit -q -am "alpha changes the config"
  git checkout -q -b slice/demo/beta
  stands_on beta alpha
  plain_commit beta-1
  run_check
  [ "$status" -eq 0 ]
  [ -z "$stderr" ]
}

# gamma_line <text>: status gives gamma that state and next step.
gamma_line() {
  st
  [ "$status" -eq 0 ]
  [[ $(the_line gamma) == "demo/gamma: $1. "* ]]
}

# lead_line: the main lead's line, from $output.
lead_line() {
  grep '^  main lead: ' <<<"$output"
}

@test "stacked: a slice is made, checked and reviewed while the one below waits, then moved and ready to ship" {
  local below top
  suite_repo
  top=$PWD
  plan_ready gamma
  ready alpha DW1
  below=$(git rev-parse HEAD)
  git checkout -q main
  "$SHIPIT_BIN" start gamma
  cd .shipit/wt/demo/gamma
  plain_commit gamma-1
  commit_map demo gamma 'DW3 = ["one"]'
  check_here
  [ "$(jq -r '[.size.files, .base_commit] | join(" ")' "$(receipt_here)")" = "2 $below" ]
  "$SHIPIT_BIN" receipt informed-review gamma --author sonnet:high --by opus:high --result approve
  gamma_line "checked. Next: wait for alpha to ship"
  [[ $output != *"run: shipit "*gamma* ]]
  [[ $output != *"onto-base"* ]]
  [[ $(lead_line) != *gamma* ]]
  st --json
  [ "$(jq -c '.goals[0].slices[] | select(.name == "gamma") | .stands_on' <<<"$output")" = \
    '{"slice":"alpha","branch":"slice/demo/alpha","commit":"'"$below"'"}' ]

  cd "$top"
  git checkout -q slice/demo/alpha
  printf 'fixed\n' >>alpha-1
  git commit -q -am "a fix round of alpha"
  git checkout -q main
  squash_alpha
  gamma_line "checked. Next: lead: shipit onto-base gamma --goal demo"
  grep -qxF "  run: shipit onto-base gamma --goal demo" <<<"$output"
  [[ $(lead_line) == *gamma* ]]
  run --separate-stderr "$SHIPIT_BIN" onto-base gamma --goal demo
  [ "$status" -eq 0 ]
  cd .shipit/wt/demo/gamma
  grep -qxF fixed alpha-1
  check_here
  gamma_line "ready to ship. Next: lead: git push -u origin slice/demo/gamma; owner: merge the pull request; lead: shipit log gamma shipped --merge <merge commit> --goal demo"
  st --json
  [ "$(jq -c '.goals[0].slices[] | select(.name == "gamma") | has("stands_on")' <<<"$output")" = false ]
}

onto_base() {
  run --separate-stderr "$SHIPIT_BIN" onto-base "$@"
}

@test "onto-base: a slice is put on the base with its own commits once the slice below is squash-merged" {
  local alpha
  edited_pair
  plan_ready beta
  review_beta
  alpha=$(git rev-parse slice/demo/alpha)
  plain_commit other
  squash_alpha
  git config rebase.updateRefs true
  onto_base beta --goal demo
  [ "$status" -eq 0 ]
  [ "$output" = "moved beta from slice/demo/alpha onto main: run shipit check on it again" ]
  [ "$(git log --reverse --format=%s main..slice/demo/beta)" = $'beta one\nbeta two' ]
  [ "$(git merge-base main slice/demo/beta)" = "$(git rev-parse main)" ]
  [ "$(git rev-parse slice/demo/alpha)" = "$alpha" ]
  [ ! -e "$(store)/stands-on/demo/beta.toml" ]

  cd .shipit/wt/demo/beta
  run "$SHIPIT_BIN" verify
  [ "$status" -eq 1 ]
  check_here
  [ "$(jq -r '[.size.files, .base_ref, .base_commit] | join(" ")' "$(receipt_here)")" = \
    "1 refs/heads/main $(git rev-parse main)" ]
  st
  [ "$status" -eq 0 ]
  [[ $(the_line beta) == "demo/beta: checked. Next: missing: test drive. "* ]]

  onto_base beta --goal demo
  [ "$status" -eq 0 ]
  [ "$output" = "beta stands on no other slice: nothing to move" ]
}

@test "onto-base: the check receipt goes when the move leaves every file as it was" {
  local tree
  edited_pair
  review_beta
  tree=$(git rev-parse 'slice/demo/beta^{tree}')
  squash_alpha
  onto_base beta --goal demo
  [ "$status" -eq 0 ]
  [ "$(git rev-parse 'slice/demo/beta^{tree}')" = "$tree" ]
  cd .shipit/wt/demo/beta
  run "$SHIPIT_BIN" verify
  [ "$status" -eq 1 ]
}

@test "onto-base: a conflict changes nothing, and after the move by hand only the record goes" {
  local before wt left flag
  edited_pair
  squash_alpha
  printf 'main\n' >>alpha-1
  git commit -q -am "main edits the same line"
  before=$(git rev-parse slice/demo/beta)
  wt="$PWD/.shipit/wt/demo/beta"
  left="shipit: git rebase stopped at a conflict and is left in $wt: settle it there with git add and git rebase --continue (where that would open an editor, set GIT_EDITOR=true; git rebase --abort takes it back), then shipit onto-base beta --goal demo again"
  onto_base beta --goal demo
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: git rebase stopped and was taken back: the branch is as before. To settle it: shipit onto-base beta --goal demo --leave-conflict" ]
  [ "$(git rev-parse slice/demo/beta)" = "$before" ]
  [ "$(git -C "$wt" symbolic-ref --short HEAD)" = slice/demo/beta ]
  [ -z "$(git -C "$wt" status --porcelain)" ]
  [ -e "$(store)/stands-on/demo/beta.toml" ]

  mkdir "$BATS_TEST_TMPDIR/bin"
  ln -s "$SHIPIT_BIN" "$BATS_TEST_TMPDIR/bin/shipit"
  PATH="$BATS_TEST_TMPDIR/bin:$PATH" "$SHIPIT_BIN" init --hook-only
  # The second run meets the rebase that the first one left.
  for flag in --leave-conflict ''; do
    onto_base beta --goal demo $flag
    [ "$status" -eq 1 ]
    [ "$stderr" = "$left" ]
    [ "$(git rev-parse slice/demo/beta)" = "$before" ]
    [ -e "$(store)/stands-on/demo/beta.toml" ]
    [ -d "$(git -C "$wt" rev-parse --path-format=absolute --git-path rebase-merge)" ]
  done
  export PATH="$BATS_TEST_TMPDIR/bin:$PATH"
  while [ -d "$(git -C "$wt" rev-parse --path-format=absolute --git-path rebase-merge)" ]; do
    printf 'settled %s\n' "$(git -C "$wt" rev-parse REBASE_HEAD)" >"$wt/alpha-1"
    git -C "$wt" add alpha-1
    GIT_EDITOR=true git -C "$wt" rebase --continue || true
  done
  onto_base beta --goal demo
  [ "$status" -eq 0 ]
  [ "$output" = "beta is on main: only its record of slice/demo/alpha was removed; run shipit check on it again" ]
  [ ! -e "$(store)/stands-on/demo/beta.toml" ]
}

# beta_as_before <commit>: neither the branch nor the record of beta changed.
beta_as_before() {
  [ "$(git rev-parse slice/demo/beta)" = "$1" ]
  [ -e "$(store)/stands-on/demo/beta.toml" ]
}

@test "onto-base: a slice whose slice below was split moves once every part is merged" {
  local before road part
  edited_pair
  before=$(git rev-parse slice/demo/beta)
  road="$(user_folder)/goals/demo/roadmap.v1.md"
  sed -i '/^name = "alpha"$/a split_into = ["alpha-a", "alpha-b"]' "$road"
  for part in 'alpha-a src/alpha.rs' 'alpha-b docs/alpha/'; do
    sed -i "/^\[\[proof\]\]/i [[slice]]\nname = \"${part% *}\"\nafter = []\nmeets = []\nowns = [\"${part#* }\"]\ntest_drive = false\n" "$road"
  done
  git checkout -q slice/demo/alpha -- alpha-1
  git commit -q -m "squash alpha-a"
  ship_entry alpha-a demo "$(git rev-parse HEAD)"
  onto_base beta --goal demo
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: beta stands on alpha, which has not shipped: the owner merges it first" ]
  beta_as_before "$before"

  plain_commit alpha-b
  ship_entry alpha-b demo "$(git rev-parse HEAD)"
  onto_base beta --goal demo
  [ "$status" -eq 0 ]
  [ "$output" = "moved beta from slice/demo/alpha onto main: run shipit check on it again" ]
  [ "$(git merge-base main slice/demo/beta)" = "$(git rev-parse main)" ]
  [ "$(git log --reverse --format=%s main..slice/demo/beta)" = $'beta one\nbeta two' ]
}

@test "onto-base: a refusal changes nothing" {
  local before
  edited_pair
  before=$(git rev-parse slice/demo/beta)
  onto_base beta --goal demo
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: beta stands on alpha, which has not shipped: the owner merges it first" ]
  beta_as_before "$before"
  squash_alpha

  git checkout -q slice/demo/beta
  onto_base beta --goal demo
  [ "$status" -eq 1 ]
  [[ $stderr == "shipit: slice/demo/beta is checked out in $PWD; "* ]]
  beta_as_before "$before"
  git checkout -q main

  git worktree add -q .shipit/wt/demo/beta slice/demo/beta
  printf 'more\n' >>.shipit/wt/demo/beta/alpha-1
  onto_base beta --goal demo
  [ "$status" -eq 3 ]
  beta_as_before "$before"
  git worktree remove --force .shipit/wt/demo/beta

  git update-ref refs/remotes/origin/slice/demo/beta slice/demo/beta
  onto_base beta --goal demo
  [ "$status" -eq 1 ]
  [[ $stderr == "shipit: slice/demo/beta was pushed, and a pushed branch is never rewritten; "* ]]
  beta_as_before "$before"
  git update-ref -d refs/remotes/origin/slice/demo/beta

  git branch -q -D slice/demo/beta
  onto_base beta --goal demo
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: no branch slice/demo/beta here: nothing to move" ]
  [ -e "$(store)/stands-on/demo/beta.toml" ]
}
