#!/usr/bin/env bats

bats_require_minimum_version 1.5.0
load helpers
load slice-helpers

@test "summary: lists every receipt, known issue and done-when item" {
  suite_repo
  plan_ready beta
  git checkout -q -b slice/demo/beta
  commit_map demo beta 'DW2 = ["one", "receipt: first"]'
  check_here
  rec second-opinion beta --author sonnet:high --by opus:high --result approve-after-fixes \
    --finding "issue (blocking): a problem" --finding "nitpick: a detail" --finding "issue (blocking, traced): a race"
  rec informed-review beta --author sonnet:high --by sonnet:high --result approve \
    --finding "question: why this?"
  lg beta note --text "owner model: maker opus:high"
  [ "$status" -eq 0 ]
  lg beta known-issue --kind second-opinion --finding F1 --reason later --by sonnet:high
  lg beta answer --kind informed-review --finding F1 --text because --by sonnet:high
  lg beta dispute --kind second-opinion --finding F3 --reason "the lock is held" --by sonnet:high
  lg beta answer --kind second-opinion --finding F3 --text "owner: not a bug" --by opus:high
  run --separate-stderr "$SHIPIT_BIN" status --summary beta
  [ "$status" -eq 0 ]
  local key
  key=$(git diff --binary --full-index main HEAD | git patch-id --stable | cut -c1-12)
  [ "$(sed -n 1p <<<"$output")" = "### ShipIt: beta is checked" ]
  [[ $output == *$'Done-when (.shipit/coverage/demo/beta.toml):\n- demo:DW2 ✓ local (2 tests)\n'* ]]
  [[ $output == *"| check | $(git rev-parse 'HEAD^{tree}' | cut -c1-12) (current) | shipit | | | pass, size 1 files (cap 60), base main |"* ]]
  [[ $output == *"| second-opinion | $key (current) | opus high (claimed) | sonnet high (claimed) | above | approve-after-fixes (must fix 2, nice to fix 1) |"* ]]
  [[ $output == *"| informed-review | $key (current) | sonnet high (claimed) | sonnet high (claimed) | same rank as its author (sonnet) | approve (must answer 1) |"* ]]
  [[ $output == *"Open findings: must fix 0, must answer 0, nice to fix 1"* ]]
  [[ $output == *"Owner's model for one run: maker opus high (informed-review, second-opinion)"* ]]
  [[ $output == *$'\nReview level: light: one ranked review.\n'* ]]
  [[ $output == *$'Known issues:\n- second-opinion F1 (must fix), logged by sonnet:high: a problem. Reason: later\n- second-opinion F3 (must fix), disputed: a race. Dispute: the lock is held. Answered by opus:high: owner: not a bug\n\n'* ]]
  [[ $output == *$'Known issues (not fixed, nice to fix):\n- second-opinion F2: a detail'* ]]
  [[ $output == *$'Answers:\n- informed-review F1, answered by sonnet:high: because'* ]]
}

@test "summary: a typed model with no recorded run says claimed in the status line and the summary" {
  make_slice_repo
  make_work slice/demo/beta 1
  check_here
  admitted_run a1 maker sonnet high beta
  rec informed-review beta --by opus:high --result approve
  [ "$status" -eq 0 ]
  st
  [[ $(the_line beta) == *" Claims: informed-review claimed: reviewer."* ]]
  run --separate-stderr "$SHIPIT_BIN" status --summary beta
  [ "$status" -eq 0 ]
  [[ $output == *"| opus high (claimed) | sonnet high | above | approve |"* ]]
}

@test "summary: with gate.recheck = false in the base's setup the summary says checked locally, not rechecked" {
  make_slice_repo
  write_setup "$(fixture_with 'gate.check=[]' | sed '/^\[gate\]$/a recheck = false')"
  git checkout -q -b slice/demo/alpha
  write_setup "$(fixture_with 'gate.check=[]' | sed '/^\[gate\]$/a recheck = true')"
  run --separate-stderr "$SHIPIT_BIN" status --summary alpha
  [ "$status" -eq 0 ]
  [ "$(sed -n 1p <<<"$output")" = "### ShipIt: alpha is planned, checked locally, not rechecked" ]
  [[ $output == *"(✓ local: this machine's run; CI recheck is off in the setup (gate.recheck = false), so no CI run confirms it.)"* ]]
}

@test "summary: an unknown slice exits 2" {
  make_slice_repo
  run --separate-stderr "$SHIPIT_BIN" status --summary nowhere
  [ "$status" -eq 2 ]
  [ "$stderr" = 'shipit: no slice named "nowhere" in the roadmap of goal "demo"' ]
  run --separate-stderr "$SHIPIT_BIN" status --summary proof
  [ "$status" -eq 2 ]
  [ "$stderr" = 'shipit: "proof" is a proof step: it has no work to summarise' ]
  run --separate-stderr "$SHIPIT_BIN" status --summary beta --json
  [ "$status" -eq 2 ]
}

@test "summary: a slice with no branch and no map still has a summary" {
  make_slice_repo
  run --separate-stderr "$SHIPIT_BIN" status --summary alpha
  [ "$status" -eq 0 ]
  [ "$(sed -n 1p <<<"$output")" = "### ShipIt: alpha is planned" ]
  [[ $output == *$'Done-when (.shipit/coverage/demo/alpha.toml):\n- demo:DW1 ✗ not confirmed for this version\n'* ]]
  [[ $output == *"Known issues: none"* ]]
}

@test "summary: each done-when item shows its line from the newest goal" {
  make_slice_repo
  printf '## Done-when\n\n1. The first item, reworded.\n2. The second item.\n' >"$(user_folder)/goals/demo/goal.v1.md"
  run --separate-stderr "$SHIPIT_BIN" status --summary alpha
  [ "$status" -eq 0 ]
  [[ $output == *$'\n- demo:DW1 ✗ not confirmed for this version — The first item, reworded.\n\n'* ]]
  printf '## Done-when\n\n1. a\n1. b\n' >"$(user_folder)/goals/demo/goal.v2.md"
  run --separate-stderr "$SHIPIT_BIN" status --summary alpha
  [ "$status" -eq 0 ]
  [[ $output == *$'\n- demo:DW1 ✗ not confirmed for this version\n'* ]]
}

@test "summary: a known issue that a fix closed is no known issue" {
  make_slice_repo
  make_work slice/demo/beta 1
  check_here
  rec second-opinion beta --author sonnet:high --by opus:high --result approve-after-fixes \
    --finding "issue (blocking): a problem"
  lg beta known-issue --kind second-opinion --finding F1 --reason later --by sonnet:high
  [ "$status" -eq 0 ]
  lg beta fixed --kind second-opinion --finding F1 --by opus:high --text "fixed in the next commit"
  [ "$status" -eq 0 ]
  run --separate-stderr "$SHIPIT_BIN" status --summary beta
  [ "$status" -eq 0 ]
  [[ $output == *"Known issues: none"* ]]
}

@test "summary: over several repositories, it names the goal and the pull requests before it, and no path of this machine" {
  local calls
  two_repo_goal
  fake_gh_across
  (cd "$BACKEND" && gh pr create --base main --head slice/demo/alpha >/dev/null)
  run --separate-stderr "$SHIPIT_BIN" status --summary beta --goal demo
  [ "$status" -eq 0 ]
  [ "$(sed -n 1,6p <<<"$output")" = "### ShipIt: beta is planned

Goal demo, over several repositories (backend, frontend). This pull request is in frontend.
Comes after: alpha in backend, https://example.invalid/pull/1

Done-when (.shipit/coverage/demo/beta.toml):" ]
  [[ $output != *"$PARENT"* && $output != *"$HOME"* ]]
  [ "$(sed -n 2p "$GH_LOG")" = "$BACKEND pr list --head slice/demo/alpha --state all --json url,state,isCrossRepository" ]
  [ "$(wc -l <"$GH_LOG")" -eq 2 ]
  GH_FAIL_AT=3 run --separate-stderr "$SHIPIT_BIN" status --summary beta --goal demo
  [ "$status" -eq 0 ]
  [ "$(sed -n 4p <<<"$output")" = "Comes after: alpha in backend, pull request not found (branch slice/demo/alpha)" ]
  # In a goal of one repository no gh runs.
  cd "$BACKEND"
  add_goal w2
  calls=$(cat "$GH_LOG")
  run --separate-stderr "$SHIPIT_BIN" status --summary beta --goal w2
  [ "$status" -eq 0 ]
  [[ $output != *"Comes after"* ]]
  [ "$(cat "$GH_LOG")" = "$calls" ]
}
