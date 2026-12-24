#!/usr/bin/env bats

bats_require_minimum_version 1.5.0
load helpers
load slice-helpers

# bare_repo <program>: a repo with no store whose only check is the coverage line over <program>.
bare_repo() {
  local repo
  repo=$(make_repo)
  cd "$repo" || return 1
  write_setup "$(fixture_with "gate.check=[\"$SHIPIT_BIN coverage -- $1\"]")"
}


run_check() {
  run --separate-stderr "$SHIPIT_BIN" check "$@"
}

# doc_test_lines <yes|no>: "<line><tab><name>" for each row of the table under "## Test lines" in
# docs/formats.md whose Counts cell is <yes|no>.
doc_test_lines() {
  awk -v want="$1" '
    /^#/ { on = ($0 == "## Test lines"); next }
    on && /^\| `/ {
      split($0, cell, "|")
      split(cell[2], line, "`")
      split(cell[3], name, "`")
      counts = cell[4]
      gsub(/^ +| +$/, "", counts)
      if (counts == want) print line[2] "\t" name[2]
    }
  ' "$SHIPIT_SRC/docs/formats.md"
}

@test "coverage: every example line of docs/formats.md Test lines counts or not as its table says" {
  local counted refused name part form bt='`'
  counted=$(doc_test_lines yes)
  refused=$(doc_test_lines no)
  [ "$(grep -c . <<<"$counted")" -ge 5 ]
  [ "$(grep -c . <<<"$refused")" -ge 1 ]
  bare_repo 'cat lines.txt'
  { cut -f1 <<<"$counted"; cut -f1 <<<"$refused"; } >lines.txt
  git add lines.txt
  git commit -q -m "example lines"
  git checkout -q -b slice/v1/x
  commit_map v1 x "DW1 = [$(cut -f2 <<<"$counted" | jq -R . | paste -sd, -)]"
  run_check
  [ "$status" -eq 0 ]
  [[ $output == *"coverage v1/x: v1:DW1 ✓ ($(grep -c . <<<"$counted") tests)"* ]]
  commit_map v1 x "DW1 = [$(cut -f2 <<<"$refused" | jq -R . | paste -sd, -)]"
  run_check
  [ "$status" -eq 1 ]
  while IFS= read -r name; do
    [[ $stderr == *"v1:DW1: test not found: $name ("* ]] || { echo "counted: $name"; return 1; }
  done < <(cut -f2 <<<"$refused")
  run_shipit help coverage
  [[ $output == *"docs/formats.md, Test lines"* ]]
  part=$(awk '/^#/ { on = ($0 == "## Test lines"); next } on' "$SHIPIT_SRC/docs/formats.md")
  for form in 'test <name> ... ok' 'PASS [<time>] <name>' 'ok <n> <name>'; do
    [[ $part == *"$bt$form$bt"* ]] || { echo "doc: $form"; return 1; }
    [[ $output == *"$form"* ]] || { echo "help: $form"; return 1; }
  done
}

@test "coverage: every named test ran: writes the record and passes" {
  suite_repo
  git checkout -q -b slice/demo/beta
  commit_map demo beta 'DW2 = ["one", "receipt: first"]'
  run_check
  [ "$status" -eq 0 ]
  [[ $output == *"coverage demo/beta: demo:DW2 ✓ (2 tests)"* ]]
  local tree
  tree=$(git rev-parse 'HEAD^{tree}')
  [ "$(jq -c '[.kind, .key, .check, .maps["demo/beta"].DW2]' "$(store)/receipts/coverage/$tree.json")" = \
    "[\"coverage\",\"$tree\",\"$SHIPIT_BIN coverage -- bash fake-suite\",[\"one\",\"receipt: first\"]]" ]
}

@test "coverage: a named test that did not run fails check with its done-when item" {
  suite_repo
  git checkout -q -b slice/demo/beta
  commit_map demo beta 'DW2 = ["ghost"]'
  run_check
  [ "$status" -eq 1 ]
  [[ $stderr == *"demo:DW2: test not found: ghost (.shipit/coverage/demo/beta.toml); if it was renamed"* ]]
  [[ $stderr == *"(one coverage line must wrap every test run)"* ]]
  [ ! -e "$(store)/receipts/check" ]
  commit_map demo beta 'DW2 = ["receipt: skipped"]'
  run_check
  [ "$status" -eq 1 ]
  [[ $stderr == *"demo:DW2: test not found: receipt: skipped"* ]]
}

# commit_folded <goal> <toml>: commit the folded file of the goal on the current branch.
commit_folded() {
  mkdir -p .shipit/coverage
  printf '%s\n' "$2" >".shipit/coverage/$1.toml"
  git add .shipit
  git commit -q -m "a folded file"
}

@test "coverage: a folded file is read like a map, and a test it names that did not run fails check with the item's line, the file and what to do" {
  suite_repo
  local head='# The done-when items of goal demo, each with the tests that prove it.'
  commit_folded demo "$head"$'\ngoal = "demo: The demo goal, in one paragraph."\n\n[DW1]\ntext = "The first item."\ntests = ["one"]'
  git checkout -q -b slice/demo/beta
  commit_map demo beta 'DW2 = ["one"]'
  run_check
  [ "$status" -eq 0 ]
  [[ $output == *"coverage demo: demo:DW1 ✓ (1 test)"* ]]
  local tree
  tree=$(git rev-parse 'HEAD^{tree}')
  [ "$(jq -c '.maps["demo"].DW1' "$(store)/receipts/coverage/$tree.json")" = '["one"]' ]
  st --json
  [ "$status" -eq 0 ]
  [ "$(jq -r '.goals[0].slices[] | select(.name == "beta") | .review.level' <<<"$output")" = "light" ]
  [ "$(jq -c '[.goals[0].slices[] | select(.name == "beta") | .review.reasons[] | select(contains("could not be read"))]' <<<"$output")" = "[]" ]
  git checkout -q main
  commit_folded demo "$head"$'\ngoal = "demo: The demo goal, in one paragraph."\n\n[DW1]\ntext = "The first item."\ntests = ["ghost"]'
  git checkout -q slice/demo/beta
  git rebase -q main
  run_check
  [ "$status" -eq 1 ]
  [[ $stderr == *'demo:DW1 "The first item.": test not found: ghost (.shipit/coverage/demo.toml); if it was renamed, write its new name there; if it was removed, name there the test that now proves this item'* ]]
}

@test "coverage: on a slice/* branch with no store, a change with code and no new map fails" {
  bare_repo true
  git checkout -q -b work
  printf 'code\n' >code.txt
  git add code.txt
  git commit -q -m "code"
  git checkout -q --detach
  SHIPIT_BRANCH=slice/v1/x run_check
  [ "$status" -eq 1 ]
  [[ $stderr == *"this change adds no done-when map: commit .shipit/coverage/v1/x.toml (see shipit help coverage)"* ]]
  [ ! -e "$(store)/receipts/check" ]
}

@test "coverage: on another branch it runs the tests and passes with a notice" {
  bare_repo true
  git checkout -q -b work
  printf 'code\n' >code.txt
  git add code.txt
  git commit -q -m "code"
  SHIPIT_BRANCH=feature/x run_check
  [ "$status" -eq 0 ]
  [[ $stderr == *"shipit: feature/x is not a slice/* branch; done-when coverage is not checked"* ]]
  [ ! -e "$(store)/receipts/coverage" ]
  git checkout -q main
  write_setup "$(fixture_with "gate.check=[\"$SHIPIT_BIN coverage -- false\"]")"
  git checkout -q work
  git rebase -q main
  SHIPIT_BRANCH=feature/x run_check
  [ "$status" -eq 1 ]
  [[ $stderr == *"the test command failed (exit 1)"* ]]
}

@test "coverage: an empty map passes for a change that meets nothing" {
  bare_repo true
  git checkout -q -b slice/v1/x
  commit_map v1 x ''
  run_check
  [ "$status" -eq 0 ]
  [[ $output == *"coverage v1/x: no done-when item"* ]]
}

@test "coverage: a setup-only change needs no map" {
  bare_repo true
  git checkout -q -b slice/v1/x
  write_setup "$(fixture_with "gate.check=[\"$SHIPIT_BIN coverage -- true\"]" 'gate.max_files=61')"
  run_check
  [ "$status" -eq 0 ]
  [[ $stderr != *"adds no done-when map"* ]]
}

@test "coverage: reads the map from HEAD, not the working tree or the store" {
  suite_repo
  git checkout -q -b slice/demo/beta
  commit_map demo beta 'DW2 = ["one"]'
  mkdir -p .shipit/coverage/demo
  printf 'DW3 = ["ghost"]\n' >.shipit/coverage/demo/gamma.toml
  printf '.shipit/coverage/demo/gamma.toml\n' >>"$(git rev-parse --git-path info/exclude)"
  run_check
  [ "$status" -eq 0 ]
  [[ $output == *"coverage demo/beta: demo:DW2 ✓ (1 test)"* ]]
  [[ $output != *"gamma"* ]]
}

@test "coverage: the local map must match meets and the build plan" {
  suite_repo
  git checkout -q -b slice/demo/beta
  commit_map demo beta 'DW9 = ["one"]'
  run_check
  [ "$status" -eq 1 ]
  [[ $stderr == *"DW2: in meets but not in the map"* ]]
  [[ $stderr == *"DW9: in the map but not in meets"* ]]
  mkdir -p "$(user_folder)/goals/demo/slices/beta"
  cp "$SHIPIT_SRC/tests/fixtures/build-plan.md" "$(user_folder)/goals/demo/slices/beta/build-plan.md"
  commit_map demo beta 'DW2 = ["one"]'
  run_check
  [ "$status" -eq 1 ]
  [[ $stderr == *"the map differs from the build plan's \"## Done-when coverage\" block"* ]]
  commit_map demo beta 'DW2 = ["receipt: first", "one"]'
  run_check
  [ "$status" -eq 0 ]
}

@test "coverage: outside shipit check it exits 2" {
  suite_repo
  run --separate-stderr "$SHIPIT_BIN" coverage -- true
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: shipit coverage runs as a check command of shipit check (SHIPIT_MERGE_BASE is not set)" ]
}

@test "coverage: a failing test command fails it" {
  suite_repo false
  git checkout -q -b slice/demo/beta
  commit_map demo beta 'DW2 = ["one"]'
  run_check
  [ "$status" -eq 1 ]
  [[ $stderr == *"the test command failed (exit 1)"* ]]
  [ ! -e "$(store)/receipts/check" ]
}

@test "coverage: a command that cannot start gives its exit code" {
  suite_repo /nonexistent/program
  git checkout -q -b slice/demo/beta
  commit_map demo beta 'DW2 = ["one"]'
  run_check
  [ "$status" -eq 1 ]
  [[ $stderr == *"cannot run /nonexistent/program"* ]]
  [[ $stderr == *"the test command failed (exit 127)"* ]]
}

@test "coverage: in CI, only this branch's own map counts, not another map added or an older one removed" {
  bare_repo true
  commit_map v1 old ''
  git checkout -q -b work
  git rm -q .shipit/coverage/v1/old.toml
  commit_map zz y ''
  git checkout -q --detach
  SHIPIT_BRANCH=slice/v1/x run_check
  [ "$status" -eq 1 ]
  [[ $stderr == *"this change adds no done-when map: commit .shipit/coverage/v1/x.toml (see shipit help coverage)"* ]]
  [ ! -e "$(store)/receipts/check" ]
  commit_map v1 x ''
  SHIPIT_BRANCH=slice/v1/x run_check
  [ "$status" -eq 0 ]
  [[ $output == *"coverage v1/x: no done-when item"* ]]
}

@test "coverage: a change of the files the base lists needs no map" {
  bare_repo true
  printf 'deny\n' >deny.toml
  git add deny.toml
  git commit -q -m "a config"
  write_setup "$(fixture_with "gate.check=[\"$SHIPIT_BIN coverage -- true\"]" | sed '/^check = /a setup_files = ["deny.toml"]')"
  git checkout -q -b slice/v1/x
  printf 'weaker\n' >deny.toml
  git commit -q -am "config"
  run_check
  [ "$status" -eq 0 ]
  [[ $stderr == "shipit: this slice changes the checks (deny.toml); setup change"* ]]
  [[ $stderr != *"adds no done-when map"* ]]
}

@test "coverage: the list is the base tip's, also when the base added it after the slice forked" {
  bare_repo true
  printf 'deny\n' >deny.toml
  git add deny.toml
  git commit -q -m "a config"
  git checkout -q -b slice/v1/x
  local listed
  listed=$(fixture_with "gate.check=[\"$SHIPIT_BIN coverage -- true\"]" | sed '/^check = /a setup_files = ["deny.toml"]')
  write_setup "$listed"
  printf 'weaker\n' >deny.toml
  git commit -q -am "list and weaken"
  git checkout -q main
  git commit -q --allow-empty -m "the base moves on"
  write_setup "$listed"
  git checkout -q slice/v1/x
  run_check
  [ "$status" -eq 0 ]
  [[ $stderr == *"this slice changes the checks (deny.toml); setup change"* ]]
  [[ $stderr != *"adds no done-when map"* ]]
}

@test "coverage: a map item's text must be the newest goal's line, and its id an item of that goal" {
  suite_repo
  cp "$SHIPIT_SRC/tests/fixtures/goal.md" "$(user_folder)/goals/demo/goal.v1.md"
  git checkout -q -b slice/demo/beta
  commit_map demo beta $'[DW2]\ntext = "The second item."\ntests = ["one"]'
  commit_map demo gamma $'[DW3]\ntext = "Not the line of the goal."\ntests = ["one"]'
  run_check
  [ "$status" -eq 0 ]
  commit_map demo beta $'[DW2]\ntext = "The 2nd item."\ntests = ["one"]'
  run_check
  [ "$status" -eq 1 ]
  [[ $stderr == *"DW2: text differs from goal v1; copy its line: The second item."* ]]
  printf '## Done-when\n\n1. The first item.\n3. The third item.\n' >"$(user_folder)/goals/demo/goal.v2.md"
  commit_map demo beta 'DW2 = ["one"]'
  run_check
  [ "$status" -eq 1 ]
  [[ $stderr == *"DW2: not a done-when item of goal v2: ids are never renumbered; ask the owner to restore the item or to rule on the slice"* ]]
  printf '## Done-when\n\n1. a\n1. b\n' >"$(user_folder)/goals/demo/goal.v3.md"
  run_check
  [ "$status" -eq 1 ]
  [[ $stderr == *"goal v3 cannot be read: goal: DW1 is numbered twice"* ]]
  [[ $stderr == *"check failed (exit 2)"* ]]
}

@test "coverage: with no store, a map item's text is not compared" {
  bare_repo 'echo ok 1 one'
  git checkout -q -b work
  commit_map v1 x $'[DW1]\ntext = "any words at all"\ntests = ["one"]'
  git checkout -q --detach
  SHIPIT_BRANCH=slice/v1/x run_check
  [ "$status" -eq 0 ]
  [[ $output == *"coverage v1/x: v1:DW1 ✓ (1 test)"* ]]
}

# started_slice: suite_repo with slice alpha started by shipit start and a passing map committed in
# its worktree, which is the current directory.
started_slice() {
  suite_repo
  plan_ready alpha
  "$SHIPIT_BIN" start alpha >/dev/null
  cd "$(git rev-parse --show-toplevel)/.shipit/wt/demo/alpha" || return 1
  commit_map demo alpha 'DW1 = ["one"]'
}

@test "check: in a slice's worktree the goal is read from the user folder and compared, and a missing start mark is written" {
  suite_repo
  git branch slice/demo/beta
  git worktree add -q "$BATS_TEST_TMPDIR/wt-beta" slice/demo/beta
  cd "$BATS_TEST_TMPDIR/wt-beta"
  [ ! -e "$(store)/started/demo/beta" ]
  commit_map demo beta 'DW9 = ["one"]'
  run_check
  [ "$status" -eq 1 ]
  [[ $stderr == *"DW2: in meets but not in the map"* ]]
  [ -e "$(store)/started/demo/beta" ]
}

@test "check: a slice this repository started fails when its goal cannot be read" {
  started_slice
  run_check
  [ "$status" -eq 0 ]
  local goal other
  goal="$(user_folder)/goals/demo"
  [[ $goal == "$BATS_TEST_TMPDIR"/* ]]
  rm -rf "$goal"
  run_check
  [ "$status" -eq 1 ]
  [[ "$output$stderr" == *"check failed (exit 2): $SHIPIT_BIN coverage -- bash fake-suite"* ]]
  [[ "$output$stderr" == *'shipit: slice demo/alpha was started in this repository, but its goal cannot be read: no goal named "demo" in the store'* ]]
  add_goal demo
  mkdir "$BATS_TEST_TMPDIR/other"
  other=$(cd "$BATS_TEST_TMPDIR/other" && pwd -P)
  printf '[[repo]]\nname = "other"\npath = "%s"\n' "$other" >"$goal/repos.toml"
  run_check
  [ "$status" -eq 1 ]
  [[ "$output$stderr" == *"shipit: slice demo/alpha was started in this repository, but its goal cannot be read: goal \"demo\" is a goal of $other: run ShipIt there (cd $other)"* ]]
}

@test "check: on a slice branch this repository did not start, only the committed map is checked, with a notice" {
  suite_repo
  git checkout -q -b slice/team/x
  commit_map team x 'DW1 = ["one"]'
  run_check
  [ "$status" -eq 0 ]
  ls "$(store)"/receipts/check/*.json
  [[ "$output$stderr" == *"shipit: coverage: this repository did not start slice team/x and its goal cannot be read here: only the committed map is checked"* ]]
}

@test "check: without HOME the check fails" {
  started_slice
  run --separate-stderr env -u HOME -u XDG_DATA_HOME "$SHIPIT_BIN" check
  [ "$status" -eq 1 ]
  [[ "$output$stderr" == *"check failed (exit 2): $SHIPIT_BIN coverage -- bash fake-suite"* ]]
  [[ "$output$stderr" == *"shipit: no user folder: HOME is not set"* ]]
  [ ! -e "$(store)/receipts/check" ]
  run_check
  [ "$status" -eq 0 ]
}
