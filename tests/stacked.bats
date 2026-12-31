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
  [ "$stderr" = "shipit: $RECORD says beta stands on slice/demo/alpha at $elsewhere, which is not in its history: the record is out of date; run shipit onto-base beta --goal demo" ]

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
  push_beta
  [ "$status" -eq 0 ]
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
