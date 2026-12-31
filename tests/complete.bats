#!/usr/bin/env bats

bats_require_minimum_version 1.5.0
load helpers
load slice-helpers
load private-helpers

# a_receipt <kind> <n>: a review receipt in the store with F1 (must fix) and F2 (nice to fix);
# the key is <n> as 40 digits.
a_receipt() {
  local key dir
  key=$(printf '%040d' "$2")
  dir="$(store)/receipts/review/$key"
  mkdir -p "$dir"
  printf '{"kind":"%s","version":1,"key":"%s","findings":[{"id":"F1","label":"issue","class":"must fix","perspectives":[],"text":"a problem"},{"id":"F2","label":"nitpick","class":"nice to fix","perspectives":[],"text":"a detail"}]}\n' \
    "$1" "$key" >"$dir/$1.json"
}

# log_issue <slice> <kind> <n> <finding>: a known issue of the receipt made by a_receipt.
log_issue() {
  printf '{"slice":"%s","event":"known-issue","kind":"%s","key":"%040d","finding":"%s","reason":"later","by":"opus:high","time":"2026-11-21T10:00:00Z","tool":"shipit 0.1.0"}\n' \
    "$1" "$2" "$3" "$4" >>"$(user_folder)/goals/demo/logbook.jsonl"
}

# fake_gh_pr: the fake gh of fake_gh, answering `auth status` (exit $GH_AUTH_EXIT, 0 by default) and
# logging `pr create` to $GH_PR_LOG, which prints a pull request address.
fake_gh_pr() {
  local bin="$BATS_TEST_TMPDIR/ghbin"
  mv "$bin/gh" "$bin/gh.issues"
  GH_PR_LOG="$BATS_TEST_TMPDIR/gh-pr.log"
  export GH_PR_LOG
  printf '#!%s\n' "$BASH" >"$bin/gh"
  cat >>"$bin/gh" <<'GH'
case $1 in
  auth) exit "${GH_AUTH_EXIT:-0}" ;;
  pr)
    printf '%s\n' "$*" >>"$GH_PR_LOG"
    echo "https://example.invalid/pull/1"
    ;;
  *) exec "$(dirname "$0")/gh.issues" "$@" ;;
esac
GH
  chmod +x "$bin/gh"
}

# a_remote: a bare origin holding main.
a_remote() {
  git init -q --bare "$BATS_TEST_TMPDIR/origin.git"
  git remote add origin "$BATS_TEST_TMPDIR/origin.git"
  git push -q origin main
}

# a_finished_goal: goal demo with everything shipped, two known issues, a nice-to-fix finding that
# was not logged, and a second goal w2 that is not finished.
a_finished_goal() {
  make_slice_repo
  fake_gh
  add_goal w2
  local slice
  for slice in alpha beta gamma proof; do
    ship_entry "$slice"
  done
  a_receipt second-opinion 1
  a_receipt informed-review 2
  log_issue alpha second-opinion 1 F1
  log_issue beta informed-review 2 F1
}

# log_answer <slice> <kind> <n> <finding> <text>: an owner answer in the logbook of goal demo.
log_answer() {
  printf '{"slice":"%s","event":"answer","kind":"%s","key":"%040d","finding":"%s","text":"%s","by":"opus:high","time":"2026-11-21T10:00:00Z","tool":"shipit 0.1.0"}\n' \
    "$1" "$2" "$3" "$4" "$5" >>"$(user_folder)/goals/demo/logbook.jsonl"
}

# keep_nothing [decisions-file]: commit the setup with [metrics] keep = false, and owner.decisions
# when a file is given.
keep_nothing() {
  local text
  text=$(fixture_with 'gate.check=[]')
  [ -z "${1:-}" ] || text+=$'\n'"decisions = \"$1\""
  write_setup "$text"$'\n\n[metrics]\nkeep = false'
}

# a_texts_receipt <kind> <n> <text>...: a review receipt whose findings F1, F2, ... have these texts.
a_texts_receipt() {
  local kind=$1 key dir findings='' id=0 text
  key=$(printf '%040d' "$2")
  shift 2
  for text in "$@"; do
    id=$((id + 1))
    findings+="${findings:+,}{\"id\":\"F$id\",\"label\":\"issue\",\"class\":\"must fix\",\"perspectives\":[],\"text\":\"$text\"}"
  done
  dir="$(store)/receipts/review/$key"
  mkdir -p "$dir"
  printf '{"kind":"%s","version":1,"key":"%s","findings":[%s]}\n' "$kind" "$key" "$findings" >"$dir/$kind.json"
}

# write_roadmap <file>: the formats' roadmap fixture, wrapped as a stored roadmap.
write_roadmap() {
  {
    printf '## Form\n\n```toml\nkind = "roadmap"\noutcome = "ready-for-review"\ninput = "a goal"\n```\n\n'
    cat "$SHIPIT_SRC/tests/fixtures/roadmap.md"
    printf '\n## Goal\nThe demo goal.\n\n## Shared contracts\n- none\n\n## Owner decisions\n- none\n\n## Risks\n- none\n'
  } >"$1"
}

# add_slice <file> <name> <path>: a slice after alpha, owning <path>, before the proof step.
add_slice() {
  sed -i "/^\[\[proof\]\]\$/i [[slice]]\nname = \"$2\"\nafter = [\"alpha\"]\nmeets = []\nowns = [\"$3\"]\ntest_drive = false\n" "$1"
}

fingerprint() {
  find "$(store)" "$(user_folder)" | sort | xargs stat -c '%n %s %Y' | md5sum
}

complete_goal() {
  run --separate-stderr "$SHIPIT_BIN" complete "$@"
}

@test "complete: without --confirm it prints the plan and changes nothing" {
  a_finished_goal
  local before
  before=$(fingerprint)
  complete_goal demo
  [ "$status" -eq 0 ]
  [ "$output" = "goal demo is complete. Keeps: metrics/demo.toml. GitHub issues to create (2): demo/alpha: second-opinion F1: a problem; demo/beta: informed-review F1: a problem. Deletes: goals/demo/. After the issues it also removes what the lines below name. Owner: confirm, then run it again with --confirm.
- receipt $(store)/receipts/review/$(k 1)/second-opinion.json
- receipt $(store)/receipts/review/$(k 2)/informed-review.json" ]
  [ "$(fingerprint)" = "$before" ]
  [ ! -e "$GH_LOG" ]
}

@test "complete: one issue per distinct finding, none for a fixed one" {
  make_slice_repo
  fake_gh
  local slice key
  for slice in alpha beta gamma proof; do
    ship_entry "$slice"
  done
  key=$(printf '%040d' 1)
  a_texts_receipt informed-review 1 "The path is not quoted" "a lock leaks" "the exit code is lost"
  a_texts_receipt second-opinion 2 "the path  is not quoted"
  log_issue alpha informed-review 1 F1
  log_issue alpha second-opinion 2 F1
  log_issue alpha informed-review 1 F2
  log_issue alpha informed-review 1 F3
  lg alpha same --kind informed-review --finding F2 --as informed-review:F1 --by opus:high
  [ "$status" -eq 0 ]
  lg alpha fixed --kind informed-review --finding F3 --by opus:high --text "fixed in beta"
  [ "$status" -eq 0 ]
  complete_goal demo
  [ "$status" -eq 0 ]
  [[ $output == *"GitHub issues to create (1; 2 joined, 1 fixed): demo/alpha: informed-review F1: The path is not quoted. Deletes"* ]]
  [ ! -e "$GH_LOG" ]
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  [ "$output" = "removed receipt $(store)/receipts/review/$(k 1)/informed-review.json
removed receipt $(store)/receipts/review/$(k 2)/second-opinion.json
goal demo completed: metrics/demo.toml kept, 1 issues created (https://example.invalid/issues/1), goals/demo/ deleted" ]
  [ "$(wc -l <"$GH_LOG")" -eq 1 ]
}

@test "complete: a goal with an unshipped slice exits 1 and changes nothing" {
  a_finished_goal
  local before
  before=$(fingerprint)
  complete_goal w2 --confirm
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: goal w2 is not complete: alpha, beta, gamma, proof not shipped" ]
  [ "$(fingerprint)" = "$before" ]
  [ ! -e "$GH_LOG" ]
}

@test "complete: confirmed, it keeps only its record, makes the issues and deletes the rest" {
  a_finished_goal
  git branch slice/demo/alpha main
  local before_files
  before_files=$(find "$(user_folder)" -type f ! -name '*.lock' | sort)
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  [ "$output" = "deleted branch slice/demo/alpha
removed receipt $(store)/receipts/review/$(k 1)/second-opinion.json
removed receipt $(store)/receipts/review/$(k 2)/informed-review.json
goal demo completed: metrics/demo.toml kept, 2 issues created (https://example.invalid/issues/1, https://example.invalid/issues/2), goals/demo/ deleted" ]
  [ ! -e "$(user_folder)/goals/demo" ]
  [ -f "$(user_folder)/goals/w2/roadmap.v1.md" ]
  [ -z "$(find "$(store)/receipts" -type f)" ]
  [ "$(cat "$(user_folder)/metrics/demo.toml")" = $'[complete]\nissues = ["https://example.invalid/issues/1", "https://example.invalid/issues/2"]\nrepo = "'"$(git rev-parse --show-toplevel)"'"' ]
  [ "$(cat "$GH_LOG")" = $'issue create demo/alpha: second-opinion F1: a problem\nissue create demo/beta: informed-review F1: a problem' ]
  diff <({ grep -v '/goals/demo/' <<<"$before_files"; printf '%s\n' "$(user_folder)/metrics/demo.toml"; } | sort) <(find "$(user_folder)" -type f ! -name '*.lock' | sort)
  [ -z "$(git branch --list slice/demo/alpha)" ]
  [ -z "$(git status --porcelain)" ]
}

@test "complete: a failing gh deletes nothing and names the issues created" {
  a_finished_goal
  GH_FAIL_AT=2 complete_goal demo --confirm
  [ "$status" -eq 1 ]
  [ "$stderr" = 'shipit: cannot create the issue "demo/beta: informed-review F1: a problem": gh issue create failed (exit 1): gh: something went wrong; issues created so far: https://example.invalid/issues/1; nothing was deleted' ]
  [ -f "$(user_folder)/goals/demo/roadmap.v1.md" ]
  [ -f "$(user_folder)/goals/demo/logbook.jsonl" ]
  grep -q 'issues = \["https://example.invalid/issues/1"\]' "$(user_folder)/metrics/demo.toml"
  [ -f "$(store)/receipts/review/$(k 1)/second-opinion.json" ]
  [ -f "$(store)/receipts/review/$(k 2)/informed-review.json" ]
}

@test "complete: a rerun after a failure creates only the missing issues" {
  a_finished_goal
  GH_FAIL_AT=2 complete_goal demo --confirm
  [ "$status" -eq 1 ]
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  [ "$output" = "removed receipt $(store)/receipts/review/$(k 1)/second-opinion.json
removed receipt $(store)/receipts/review/$(k 2)/informed-review.json
goal demo completed: metrics/demo.toml kept, 2 issues created (https://example.invalid/issues/1, https://example.invalid/issues/3), goals/demo/ deleted" ]
  [ "$(wc -l <"$GH_LOG")" -eq 3 ]
  [ ! -e "$(user_folder)/goals/demo" ]
}

@test "complete: a goal name with a metrics file is refused by start" {
  a_finished_goal
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  add_goal demo
  plan_ready alpha
  run --separate-stderr "$SHIPIT_BIN" start alpha --goal demo
  [ "$status" -eq 2 ]
  [ "$stderr" = 'shipit: goal "demo" is already used (metrics/demo.toml): pick another goal name; if the remote branches are new, fetch first' ]
}

@test "complete: an unknown goal exits 2, and a kept file that is not a half-done run is refused" {
  a_finished_goal
  complete_goal nope
  [ "$status" -eq 2 ]
  [ "$stderr" = 'shipit: no goal named "nope" in the store' ]
  mkdir -p "$(user_folder)/metrics"
  printf '[alpha]\nclone-ratio = 1\n' >"$(user_folder)/metrics/demo.toml"
  complete_goal demo --confirm
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: metrics/demo.toml exists and is not a half-done completion of this goal" ]
  [ -f "$(user_folder)/goals/demo/roadmap.v1.md" ]
  [ ! -e "$GH_LOG" ]
}

@test "complete: a goal with no known issue makes no issue and still deletes" {
  make_slice_repo
  fake_gh
  local slice
  for slice in alpha beta gamma proof; do
    ship_entry "$slice"
  done
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  [ "$output" = "goal demo completed: metrics/demo.toml kept, 0 issues created (), goals/demo/ deleted" ]
  [ ! -e "$GH_LOG" ]
  [ "$(cat "$(user_folder)/metrics/demo.toml")" = "[complete]
issues = []
repo = \"$(git rev-parse --show-toplevel)\"" ]
}

@test "complete: with owner.decisions and keep = false, the dry run lists each owner answer and names the deleted metrics file" {
  a_finished_goal
  keep_nothing docs/decisions.md
  log_answer alpha second-opinion 1 F2 "owner: keep the name"
  local before
  before=$(fingerprint)
  complete_goal demo
  [ "$status" -eq 0 ]
  [ "$output" = "goal demo is complete. Keeps: nothing ([metrics] keep = false). GitHub issues to create (2): demo/alpha: second-opinion F1: a problem; demo/beta: informed-review F1: a problem. Deletes: goals/demo/ and metrics/demo.toml. After the issues it also removes what the lines below name. Owner decisions (1): alpha second-opinion F2: owner: keep the name. Owner: check that each owner decision is in docs/decisions.md, then confirm, then run it again with --confirm.
- receipt $(store)/receipts/review/$(k 1)/second-opinion.json
- receipt $(store)/receipts/review/$(k 2)/informed-review.json" ]
  [ "$(fingerprint)" = "$before" ]
}

@test "complete: with keep = false, --confirm deletes the metrics file too" {
  a_finished_goal
  keep_nothing
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  [ "$output" = "removed receipt $(store)/receipts/review/$(k 1)/second-opinion.json
removed receipt $(store)/receipts/review/$(k 2)/informed-review.json
goal demo completed: 2 issues created (https://example.invalid/issues/1, https://example.invalid/issues/2), goals/demo/ and metrics/demo.toml deleted" ]
  [ ! -e "$(user_folder)/goals/demo" ]
  [ ! -e "$(user_folder)/metrics/demo.toml" ]
}

@test "complete: with keep = false, a failing gh still records the issues made" {
  a_finished_goal
  keep_nothing
  GH_FAIL_AT=2 complete_goal demo --confirm
  [ "$status" -eq 1 ]
  [ -d "$(user_folder)/goals/demo" ]
  grep -q 'issues = \["https://example.invalid/issues/1"\]' "$(user_folder)/metrics/demo.toml"
}

@test "complete: with keep = false, start refuses the name by the used mark that complete leaves" {
  a_finished_goal
  keep_nothing
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  [ -f "$(user_folder)/used/demo" ]
  [ "$(cat "$(user_folder)/used/demo")" = "$(git rev-parse --show-toplevel)" ]
  add_goal demo
  plan_ready alpha
  run --separate-stderr "$SHIPIT_BIN" start alpha --goal demo
  [ "$status" -eq 2 ]
  [ "$stderr" = 'shipit: goal "demo" is already used (used/demo): pick another goal name; if the remote branches are new, fetch first' ]
  rm "$(user_folder)/used/demo"
  run --separate-stderr "$SHIPIT_BIN" start alpha --goal demo
  [ "$status" -eq 0 ]
}

@test "start: an agent labelled with the goal before the goal is stored does not take its name" {
  make_slice_repo
  admitted_start c1 scout haiku medium roadmap
  cp "$SHIPIT_SRC/tests/fixtures/goal.md" g.md
  "$SHIPIT_BIN" store put goal g.md --goal demo
  plan_ready alpha
  run --separate-stderr "$SHIPIT_BIN" start alpha --goal demo
  [ "$status" -eq 0 ]
}

@test "complete: a goal is not complete while a split slice has an item no part names" {
  make_slice_repo
  cp "$SHIPIT_SRC/tests/fixtures/goal.md" "$(user_folder)/goals/demo/goal.v1.md"
  ship_entry alpha
  logged_start beta
  write_roadmap c.md
  sed -i '/^name = "beta"$/a split_into = ["beta-a", "beta-b"]' c.md
  add_slice c.md beta-a src/beta.rs
  add_slice c.md beta-b src/beta/
  run --separate-stderr "$SHIPIT_BIN" store put roadmap c.md --goal demo
  [ "$status" -eq 0 ]
  for s in beta-a beta-b gamma proof; do ship_entry "$s"; done
  st --all
  [[ $output == *"demo/beta: split. Next: planner: name demo:DW2 in the meets of a part or of a slice after beta in a new roadmap version"* ]]
  [[ $output != *"goal demo is shipped"* ]]
  run --separate-stderr "$SHIPIT_BIN" complete demo
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: goal demo is not complete: no part of beta and no slice after it names demo:DW2" ]
}

@test "complete: a fix logged between a failed --confirm and its rerun loses no issue" {
  make_slice_repo
  fake_gh
  local slice
  for slice in alpha beta gamma proof; do ship_entry "$slice"; done
  a_texts_receipt informed-review 1 "first problem" "second problem" "third problem"
  log_issue alpha informed-review 1 F1
  log_issue alpha informed-review 1 F2
  log_issue alpha informed-review 1 F3
  GH_FAIL_AT=2 complete_goal demo --confirm
  [ "$status" -eq 1 ]
  lg alpha fixed --kind informed-review --finding F1 --by opus:high --text "fixed after the release failed"
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: goal demo has a half-done completion (metrics/demo.toml): rerun shipit complete demo --confirm before logging a known issue, a fix or a join" ]
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  [ "$(grep -cF "informed-review F2: second problem" "$GH_LOG")" -eq 2 ]
}

@test "complete: a goal that gains a proof step after a failed --confirm can still be completed" {
  make_slice_repo
  fake_gh
  cp "$SHIPIT_SRC/tests/fixtures/goal.md" "$(user_folder)/goals/demo/goal.v1.md"
  local slice
  for slice in alpha beta gamma proof; do ship_entry "$slice"; done
  a_texts_receipt informed-review 1 "first problem" "second problem"
  log_issue alpha informed-review 1 F1
  log_issue alpha informed-review 1 F2
  GH_FAIL_AT=2 complete_goal demo --confirm
  [ "$status" -eq 1 ]
  write_roadmap c.md
  sed -i '/^how = "run by the owner"$/a \\n[[proof]]\nname = "proof2"\nafter = ["gamma"]\nmeets = []\nhow = "run it again"' c.md
  run --separate-stderr "$SHIPIT_BIN" store put roadmap c.md --goal demo
  [ "$status" -eq 0 ]
  lg proof2 shipped --note "seen" --goal demo
  [ "$status" -eq 0 ]
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  [ "$(grep -cF "informed-review F2: second problem" "$GH_LOG")" -eq 2 ]
}

@test "complete: a goal that gains a slice after a failed --confirm that made an issue logs its known issue and completes" {
  make_slice_repo
  fake_gh
  cp "$SHIPIT_SRC/tests/fixtures/goal.md" "$(user_folder)/goals/demo/goal.v1.md"
  local slice
  for slice in alpha beta gamma proof; do ship_entry "$slice"; done
  a_texts_receipt informed-review 1 "first problem" "second problem"
  log_issue alpha informed-review 1 F1
  log_issue alpha informed-review 1 F2
  GH_FAIL_AT=2 complete_goal demo --confirm
  [ "$status" -eq 1 ]
  write_roadmap c.md
  add_slice c.md delta delta.txt
  run --separate-stderr "$SHIPIT_BIN" store put roadmap c.md --goal demo
  [ "$status" -eq 0 ]
  plan_ready delta
  make_work slice/demo/delta 1
  check_here
  rec informed-review delta --author sonnet:high --by opus:high --result approve-after-fixes \
    --finding "issue (blocking): third problem"
  [ "$status" -eq 0 ]
  git checkout -q main
  lg delta known-issue --kind informed-review --finding F1 --by opus:high --reason later
  [ "$status" -eq 0 ]
  ship_entry delta
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  [ "$(grep -cF "second problem" "$GH_LOG")" -eq 2 ]
  [ "$(grep -cF "first problem" "$GH_LOG")" -eq 1 ]
  [ "$(grep -cF "third problem" "$GH_LOG")" -eq 1 ]
}

@test "complete: a fix logged after a failed --confirm that made no issue is read by the rerun" {
  make_slice_repo
  fake_gh
  local slice
  for slice in alpha beta gamma proof; do ship_entry "$slice"; done
  a_texts_receipt informed-review 1 "first problem" "second problem"
  log_issue alpha informed-review 1 F1
  log_issue alpha informed-review 1 F2
  GH_FAIL_AT=1 complete_goal demo --confirm
  [ "$status" -eq 1 ]
  lg alpha fixed --kind informed-review --finding F1 --by opus:high --text "fixed after the release failed"
  [ "$status" -eq 0 ]
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  [ "$(grep -cF "informed-review F1: first problem" "$GH_LOG")" -eq 1 ]
  [ "$(grep -cF "informed-review F2: second problem" "$GH_LOG")" -eq 1 ]
}

@test "complete: an item no part names is taken over by a new slice after the split slice" {
  make_slice_repo
  cp "$SHIPIT_SRC/tests/fixtures/goal.md" "$(user_folder)/goals/demo/goal.v1.md"
  ship_entry alpha
  logged_start beta
  write_roadmap c.md
  sed -i '/^name = "beta"$/a split_into = ["beta-a", "beta-b"]' c.md
  add_slice c.md beta-a src/beta.rs
  add_slice c.md beta-b src/beta/
  run --separate-stderr "$SHIPIT_BIN" store put roadmap c.md --goal demo
  [ "$status" -eq 0 ]
  for s in beta-a beta-b gamma proof; do ship_entry "$s"; done
  add_slice c.md beta-c src/betac.rs
  sed -i '/^name = "beta-c"$/,/^test_drive = false$/{s/^after = \["alpha"\]$/after = ["beta"]/;s/^meets = \[\]$/meets = ["DW2"]/}' c.md
  run --separate-stderr "$SHIPIT_BIN" store put roadmap c.md --goal demo
  [ "$status" -eq 0 ]
  complete_goal demo
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: goal demo is not complete: beta-c not shipped" ]
  ship_entry beta-c
  st --all
  [[ $(the_line beta) == "demo/beta: split. Next: nothing: its work moved to beta-a, beta-b. "* ]]
  complete_goal demo
  [ "$status" -eq 0 ]
}

# a_goal_file: goal version 1 of demo in the store, with an aim and two items.
a_goal_file() {
  cat >"$(user_folder)/goals/demo/goal.v1.md" <<'GOAL'
# Goal

## The goal

The demo goal, in one paragraph.

## Done-when

1. The first item.
2. The second item.
GOAL
}

@test "complete: --confirm folds the goal's maps into one file and stages it with the maps removed" {
  a_finished_goal
  a_goal_file
  commit_map demo alpha 'DW1 = ["one"]'
  commit_map demo beta $'[DW2]\ntext = "old words"\ntests = ["one", "two"]'
  commit_map w2 alpha 'DW1 = ["x"]'
  local before
  before=$(fingerprint)
  complete_goal demo
  [ "$status" -eq 0 ]
  [[ $output == *"Deletes: goals/demo/. After the issues it also removes what the lines below name. Folds: 2 coverage maps into .shipit/coverage/demo.toml. Owner: confirm"* ]]
  [ "$(fingerprint)" = "$before" ]
  [ -z "$(git status --porcelain)" ]
  GH_FAIL_AT=2 complete_goal demo --confirm
  [ "$status" -eq 1 ]
  [ "$stderr" = 'shipit: cannot create the issue "demo/beta: informed-review F1: a problem": gh issue create failed (exit 1): gh: something went wrong; issues created so far: https://example.invalid/issues/1; the coverage fold is staged in this working copy and nothing else was deleted: do not commit it before the rerun' ]
  [ "$(git status --porcelain)" = $'A  .shipit/coverage/demo.toml\nD  .shipit/coverage/demo/alpha.toml\nD  .shipit/coverage/demo/beta.toml' ]
  [ -d "$(user_folder)/goals/demo" ]
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  [[ $output == *"goals/demo/ deleted; 2 coverage maps folded into .shipit/coverage/demo.toml, staged in this working copy, and no pull request is open (the repository has no remote named origin); run each of these alone:"*"git switch -c plain/demo-coverage"*"git commit -m 'Coverage demo: the 2 slice maps folded into .shipit/coverage/demo.toml (shipit complete demo)'"*"git push -u origin plain/demo-coverage"*"gh pr create --base main --head plain/demo-coverage --title "* ]]
  [ "$(cat .shipit/coverage/demo.toml)" = "$(cat <<'FOLDED'
# The done-when items of goal demo, each with the tests that prove it. shipit complete wrote this file from the slices' coverage maps when the goal was completed.
# If CI fails on a test named here: it was renamed (write its new name here) or removed (name here the test that now proves the item).
# The words (goal, done-when, slice) are explained in docs/vocab.md of ShipIt: https://github.com/qhquanghuy/shipit
goal = "demo: The demo goal, in one paragraph."

[DW1]
text = "The first item."
tests = ["one"]

[DW2]
text = "The second item."
tests = ["one", "two"]
FOLDED
)" ]
  [ "$(git status --porcelain)" = $'A  .shipit/coverage/demo.toml\nD  .shipit/coverage/demo/alpha.toml\nD  .shipit/coverage/demo/beta.toml' ]
  [ -f .shipit/coverage/w2/alpha.toml ]
  [ ! -e "$(user_folder)/goals/demo" ]
}

@test "complete: a fold takes the goal's folded file at HEAD first, and a folded file alone is not folded again" {
  a_finished_goal
  a_goal_file
  mkdir -p .shipit/coverage
  printf '%s\n' 'goal = "demo: old aim"' '' '[DW1]' 'text = "old words"' 'tests = ["one", "two"]' >.shipit/coverage/demo.toml
  git add .shipit
  git commit -q -m "a folded file"
  complete_goal demo
  [ "$status" -eq 0 ]
  [[ $output != *"Folds:"* ]]
  commit_map demo alpha $'DW1 = ["three", "one"]\nDW2 = ["two"]'
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  [[ $output == *"; 1 coverage map folded into .shipit/coverage/demo.toml, staged in this working copy, and no pull request is open (the repository has no remote named origin); run each of these alone:"* ]]
  [ "$(sed -n '4,$p' .shipit/coverage/demo.toml)" = "$(cat <<'FOLDED'
goal = "demo: The demo goal, in one paragraph."

[DW1]
text = "The first item."
tests = ["one", "two", "three"]

[DW2]
text = "The second item."
tests = ["two"]
FOLDED
)" ]
  [ "$(git status --porcelain)" = $'M  .shipit/coverage/demo.toml\nD  .shipit/coverage/demo/alpha.toml' ]
}

@test "complete: a fold takes each item's line and the aim from the newest goal version" {
  a_finished_goal
  a_goal_file
  sed -e 's/The demo goal, in one paragraph\./The newer aim./' -e 's/The first item\./The first item, reworded./' "$(user_folder)/goals/demo/goal.v1.md" >"$(user_folder)/goals/demo/goal.v2.md"
  commit_map demo alpha 'DW1 = ["one"]'
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  [ "$(sed -n '4,$p' .shipit/coverage/demo.toml)" = "$(cat <<'FOLDED'
goal = "demo: The newer aim."

[DW1]
text = "The first item, reworded."
tests = ["one"]
FOLDED
)" ]
}

@test "complete: a fold that cannot take each item's line from the newest goal stops before anything changes" {
  a_finished_goal
  a_goal_file
  commit_map demo alpha 'DW1 = ["one"]'
  commit_map demo beta 'DW9 = ["one"]'
  local before want
  before=$(fingerprint)
  want="shipit: goal demo cannot be folded: DW9 of .shipit/coverage/demo/beta.toml has no line in goal v1: ask the owner to restore the item, or take it out of .shipit/coverage/demo/beta.toml in a plain pull request; nothing was changed"
  complete_goal demo
  [ "$status" -eq 1 ]
  [ "$stderr" = "$want" ]
  complete_goal demo --confirm
  [ "$status" -eq 1 ]
  [ "$stderr" = "$want" ]
  [ "$(fingerprint)" = "$before" ]
  [ ! -e "$GH_LOG" ]
  [ -z "$(git status --porcelain)" ]
  rm "$(user_folder)/goals/demo/goal.v1.md"
  complete_goal demo
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: goal demo has coverage maps but no goal version in the store: the fold takes each item's line from the newest one" ]
}

@test "complete: a fold that git cannot stage stops before the store changes, and the rerun folds" {
  a_finished_goal
  a_goal_file
  commit_map demo alpha 'DW1 = ["one"]'
  printf 'DW1 = ["two"]\n' >.shipit/coverage/demo/alpha.toml
  complete_goal demo --confirm
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: cannot stage the fold of goal demo: git rm failed; commit or restore the changes to the maps under .shipit/coverage/demo/ that are not committed, or wait for the git command that holds the index, then run it again; nothing in the store was changed" ]
  [ -d "$(user_folder)/goals/demo" ]
  [ ! -e "$(user_folder)/metrics/demo.toml" ]
  [ ! -e "$GH_LOG" ]
  [ ! -e .shipit/coverage/demo.toml ]
  git checkout -- .shipit/coverage/demo/alpha.toml
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  [ "$(git status --porcelain)" = $'A  .shipit/coverage/demo.toml\nD  .shipit/coverage/demo/alpha.toml' ]
}

@test "complete: a folded file that an ignore rule matches is refused with the rule to take out, and the rerun folds" {
  a_finished_goal
  a_goal_file
  commit_map demo alpha 'DW1 = ["one"]'
  printf '.shipit/coverage/*.toml\n' >>.git/info/exclude
  complete_goal demo --confirm
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: cannot stage the fold of goal demo: git add failed; take out the ignore rule that matches .shipit/coverage/demo.toml (git check-ignore -v .shipit/coverage/demo.toml names it), or wait for the git command that holds the index, then run it again; nothing in the store was changed" ]
  [ -d "$(user_folder)/goals/demo" ]
  [ ! -e "$(user_folder)/metrics/demo.toml" ]
  [ ! -e "$GH_LOG" ]
  sed -i '$d' .git/info/exclude
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  [ "$(git status --porcelain)" = $'A  .shipit/coverage/demo.toml\nD  .shipit/coverage/demo/alpha.toml' ]
}

@test "complete: the fold runs only on the base branch holding every commit of its base ref" {
  a_finished_goal
  a_goal_file
  local before
  git checkout -q -b side
  commit_map demo alpha 'DW1 = ["one"]'
  before=$(fingerprint)
  complete_goal demo
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: the fold of goal demo reads its coverage maps at HEAD: run shipit complete on the branch main with every commit of main in it (git switch main, then git pull)" ]
  [ "$(fingerprint)" = "$before" ]
  git checkout -q main
  git update-ref refs/remotes/origin/main side
  complete_goal demo
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: the fold of goal demo reads its coverage maps at HEAD: run shipit complete on the branch main with every commit of origin/main in it (git switch main, then git pull)" ]
  git merge -q --ff-only side
  complete_goal demo
  [ "$status" -eq 0 ]
  [[ $output == *"Folds: 1 coverage map into .shipit/coverage/demo.toml."* ]]
}

@test "complete: a fix of an id open in two rounds is refused until --key names the receipt" {
  make_slice_repo
  fake_gh
  local slice
  for slice in alpha beta gamma proof; do ship_entry "$slice"; done
  a_texts_receipt informed-review 1 "the four-part branch loses its folder"
  a_texts_receipt informed-review 2 "a detail that may wait"
  log_issue alpha informed-review 1 F1
  log_issue alpha informed-review 2 F1
  lg alpha fixed --kind informed-review --finding F1 --by opus:high --text "fixed in the next commit"
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: informed-review F1 is an open known issue at 2 receipts ($(printf '%040d' 1), $(printf '%040d' 2)): say which was fixed with --key <key>" ]
  lg alpha fixed --kind informed-review --finding F1 --key "$(printf '%040d' 1)" --by opus:high --text "fixed in the next commit"
  [ "$status" -eq 0 ]
  complete_goal demo
  [ "$status" -eq 0 ]
  [[ $output == *"GitHub issues to create (1; 0 joined, 1 fixed): demo/alpha: informed-review F1: a detail that may wait. Deletes"* ]]
  lg alpha fixed --kind informed-review --finding F1 --by opus:high --text "fixed too"
  [ "$status" -eq 0 ]
}

@test "complete: --confirm commits the fold on plain/<goal>-coverage, pushes it and opens the pull request" {
  a_finished_goal
  a_goal_file
  commit_map demo alpha 'DW1 = ["one"]'
  commit_map demo beta $'[DW2]\ntext = "old words"\ntests = ["one", "two"]'
  fake_gh_pr
  a_remote
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  [[ $output == *"2 coverage maps folded into .shipit/coverage/demo.toml and committed on plain/demo-coverage: pull request https://example.invalid/pull/1" ]]
  [ "$(git branch --show-current)" = main ]
  [ -z "$(git status --porcelain)" ]
  [ "$(git rev-parse plain/demo-coverage)" = "$(git --git-dir="$BATS_TEST_TMPDIR/origin.git" rev-parse plain/demo-coverage)" ]
  [ "$(git log -1 --format=%s plain/demo-coverage)" = "Coverage demo: the 2 slice maps folded into .shipit/coverage/demo.toml (shipit complete demo)" ]
  [ "$(git show --name-status --format= plain/demo-coverage | sort)" = $'A\t.shipit/coverage/demo.toml\nD\t.shipit/coverage/demo/alpha.toml\nD\t.shipit/coverage/demo/beta.toml' ]
  [ "$(cat "$GH_PR_LOG")" = "pr create --base main --head plain/demo-coverage --title Coverage demo: the 2 slice maps folded into .shipit/coverage/demo.toml (shipit complete demo) --body shipit complete demo folded the 2 slice maps of goal demo into .shipit/coverage/demo.toml and removed them; GitHub issues made: https://example.invalid/issues/1, https://example.invalid/issues/2." ]
  [ ! -e "$(user_folder)/goals/demo" ]
}

@test "complete: a gh that is not logged in leaves the fold staged and prints the commands" {
  a_finished_goal
  a_goal_file
  commit_map demo alpha 'DW1 = ["one"]'
  fake_gh_pr
  a_remote
  GH_AUTH_EXIT=1 complete_goal demo --confirm
  [ "$status" -eq 0 ]
  [[ $output == *"staged in this working copy, and no pull request is open (gh is not on the PATH or not logged in); run each of these alone:"* ]]
  [ -z "$(git branch --list plain/demo-coverage)" ]
  [ ! -e "$GH_PR_LOG" ]
  [ "$(git status --porcelain)" = $'A  .shipit/coverage/demo.toml\nD  .shipit/coverage/demo/alpha.toml' ]
}

@test "complete: the commands it prints commit only the fold, from a subfolder too, and what else is staged stays staged" {
  a_finished_goal
  a_goal_file
  commit_map demo alpha 'DW1 = ["one"]'
  printf 'unfinished\n' >unfinished.txt
  git add unfinished.txt
  mkdir sub
  cd sub
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  eval "$(grep '^git switch ' <<<"$output")"
  eval "$(grep '^git commit ' <<<"$output")"
  [ "$(git show --no-renames --name-only --format= plain/demo-coverage)" = ".shipit/coverage/demo.toml
.shipit/coverage/demo/alpha.toml" ]
  [ "$(git status --porcelain)" = "A  unfinished.txt" ]
}

@test "complete: a push that fails leaves the commit on its branch and prints the commands that are left" {
  a_finished_goal
  a_goal_file
  commit_map demo alpha 'DW1 = ["one"]'
  fake_gh_pr
  a_remote
  git remote set-url origin "$BATS_TEST_TMPDIR/missing.git"
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  [[ $output == *"committed on plain/demo-coverage, and no pull request is open (git push failed); run each of these alone:"$'\n'"git push -u origin plain/demo-coverage"$'\n'"gh pr create --base main --head plain/demo-coverage"* ]]
  [ "$(git branch --show-current)" = main ]
  [ -n "$(git branch --list plain/demo-coverage)" ]
  [ -z "$(git status --porcelain)" ]
}

@test "complete: --confirm removes the clean worktrees, shipped branches, drafts and record lines of the goal, and no other" {
  a_finished_goal
  a_maker_record s1 c1 demo aa11
  a_maker_record s2 c2 w2 bb22
  git branch slice/demo/alpha main
  git branch slice/demo/beta main
  git branch slice/w2/alpha main
  mkdir -p .shipit/wt/demo
  git worktree add -q .shipit/wt/demo/alpha slice/demo/alpha
  git worktree add -q .shipit/wt/demo/beta slice/demo/beta
  printf 'x\n' >.shipit/wt/demo/beta/new-file
  git worktree add -q -b worktree-agent-aa11 .claude/worktrees/agent-aa11 main
  git worktree add -q -b worktree-agent-bb22 .claude/worktrees/agent-bb22 main
  mkdir -p .shipit/td/demo .shipit/td/alpha .shipit/td/lead
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  [[ $output == *"removed worktree "*"/.shipit/wt/demo/alpha"* ]]
  [[ $output == *"removed worktree "*"/.claude/worktrees/agent-aa11"* ]]
  [[ $output == *"kept, it has changes: worktree "*"/.shipit/wt/demo/beta"*"git worktree remove "*"/.shipit/wt/demo/beta --force"* ]]
  [[ $output == *"deleted branch slice/demo/alpha"* ]]
  [[ $output == *"removed drafts .shipit/td/demo"* ]]
  [[ $output == *"removed 3 lines of goal demo from "*"/shipit-makers.jsonl"* ]]
  [[ $output == *"removed 1 line of goal demo from "*"/sessions.jsonl"* ]]
  [[ $output != *"worktree-agent-bb22"* && $output != *"slice/w2"* ]]
  [ "$(git worktree list --porcelain | grep -c '^worktree ')" -eq 3 ]
  [ -z "$(git branch --list slice/demo/alpha)" ]
  [ -n "$(git branch --list slice/demo/beta)" ]
  [ -n "$(git branch --list slice/w2/alpha)" ]
  [ ! -e .shipit/td/demo ]
  [ -d .shipit/td/alpha ]
  [ -d .shipit/td/lead ]
  [ "$(jq -r .session "$(user_folder)/shipit-makers.jsonl" | sort -u)" = s2 ]
  [ "$(jq -r .session "$(user_folder)/sessions.jsonl")" = s2 ]
}

@test "complete: --confirm never deletes, and status never offers to delete, a worktree that is not ShipIt's inside a worktree it removes, also in an ignored folder" {
  a_finished_goal
  local top line
  top=$(git rev-parse --show-toplevel)
  git branch slice/demo/alpha main
  mkdir -p .shipit/wt/demo
  git worktree add -q .shipit/wt/demo/alpha slice/demo/alpha
  printf '/.claude/worktrees/\n' >>"$(git rev-parse --git-common-dir)/info/exclude"
  git worktree add -q -b mine .shipit/wt/demo/alpha/.claude/worktrees/mine main
  printf 'work\n' >.shipit/wt/demo/alpha/.claude/worktrees/mine/new.rs
  line="kept worktree $top/.shipit/wt/demo/alpha: it holds the worktree $top/.shipit/wt/demo/alpha/.claude/worktrees/mine"
  run --separate-stderr "$SHIPIT_BIN" status
  [ "$status" -eq 0 ]
  [[ $output == *"$line"* ]]
  [[ $output != *"git worktree remove"* ]]
  complete_goal demo
  [ "$status" -eq 0 ]
  grep -qxF -- "- $line" <<<"$output"
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  grep -qxF -- "$line" <<<"$output"
  [[ $output == *"kept branch slice/demo/alpha: a worktree has it checked out"* ]]
  [ -f .shipit/wt/demo/alpha/.claude/worktrees/mine/new.rs ]
  git worktree list --porcelain | grep -qxF "worktree $top/.shipit/wt/demo/alpha"
  git worktree list --porcelain | grep -qxF "worktree $top/.shipit/wt/demo/alpha/.claude/worktrees/mine"
  git rev-parse -q --verify refs/heads/slice/demo/alpha
}

@test "complete: --confirm never deletes, and the dry run never offers to delete, a drafts folder that holds a worktree" {
  a_finished_goal
  local top line
  top=$(git rev-parse --show-toplevel)
  mkdir -p .shipit/td/demo
  git worktree add -q -b mine .shipit/td/demo/wt main
  printf 'work\n' >.shipit/td/demo/wt/new.rs
  line="kept drafts .shipit/td/demo: it holds the worktree $top/.shipit/td/demo/wt"
  complete_goal demo
  [ "$status" -eq 0 ]
  grep -qxF -- "- $line" <<<"$output"
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  grep -qxF -- "$line" <<<"$output"
  [ -f .shipit/td/demo/wt/new.rs ]
  git worktree list --porcelain | grep -qxF "worktree $top/.shipit/td/demo/wt"
}

@test "complete: a session that also served another goal keeps its line" {
  a_finished_goal
  a_maker_record s1 c1 demo aa11
  a_maker_record s3 c3 demo cc33
  a_maker_record s3 c4 w2 dd44
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  [[ $output == *"removed 1 line of goal demo from "*"/sessions.jsonl"* ]]
  [ "$(jq -r .session "$(user_folder)/sessions.jsonl" | sort -u)" = s3 ]
  [ "$(jq -r 'select(.event == "admitted") | .goal' "$(user_folder)/shipit-makers.jsonl")" = w2 ]
}

@test "complete: the line of the session that runs it stays, and the dry run counts what --confirm removes" {
  a_finished_goal
  a_maker_record s1 c1 demo aa11
  a_maker_record s5 c5 demo ee55
  export CLAUDECODE=1 CLAUDE_CODE_SESSION_ID=s5
  complete_goal demo
  [ "$status" -eq 0 ]
  [[ $output == *"- 1 line of goal demo from "*"/sessions.jsonl"* ]]
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  [[ $output == *"removed 1 line of goal demo from "*"/sessions.jsonl"* ]]
  [ "$(jq -r .session "$(user_folder)/sessions.jsonl")" = s5 ]
  run --separate-stderr "$SHIPIT_BIN" session-name v1
  [[ $stderr != *"not in ShipIt's session record"* ]]
}

@test "complete: a record file with nothing else in it is removed" {
  a_finished_goal
  a_maker_record s1 c1 demo aa11
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  [[ $output == *"removed "*"/shipit-makers.jsonl: no line of another goal was in it"* ]]
  [ ! -e "$(user_folder)/shipit-makers.jsonl" ]
  [ ! -e "$(user_folder)/sessions.jsonl" ]
}

# A lock file that is a folder cannot be opened, also by root.
@test "complete: a record in the user folder that cannot be written names the settings line for Claude's sandbox" {
  local common record
  a_finished_goal
  common=$(git rev-parse --path-format=absolute --git-common-dir)
  record="$(user_folder)/shipit-makers.jsonl"
  mkdir -p "$record.lock"
  printf '{"repo":"%s","event":"admitted","session":"s1","call":"c1","role":"maker","model":"sonnet","label":"x","goal":"demo","owner_model":false,"time":"2026-11-21T10:00:00Z"}\n' \
    "$common" >"$record"
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  [[ $output == *"kept $record: it cannot be written. If Claude's sandbox refused it, add this to ~/.claude/settings.json: \"sandbox\": {\"filesystem\": {\"allowWrite\": [\"$(user_folder)\"]}}"* ]]
}

@test "complete: the completion record is written to the user folder and the receipts of work stay in the repository" {
  a_finished_goal
  local receipts slice
  a_receipt informed-review 7
  printf '{"slice":"alpha","event":"receipt","kind":"informed-review","key":"%s","result":"approve","findings":2,"author":"sonnet:high","by":"opus:high","rank":"full","time":"2026-11-21T10:00:00Z","tool":"shipit 0.1.0"}\n' \
    "$(k 7)" >>"$(user_folder)/goals/w2/logbook.jsonl"
  receipts=$(find "$(store)/receipts" -type f ! -path "*/$(k 1)/*" ! -path "*/$(k 2)/*" | sort | xargs md5sum | md5sum)
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  [ -f "$(user_folder)/metrics/demo.toml" ]
  [ ! -e "$(user_folder)/goals/demo" ]
  [ "$(find "$(store)/receipts" -type f | sort | xargs md5sum | md5sum)" = "$receipts" ]
  [ ! -e "$(store)/metrics" ]
  add_goal other
  for slice in alpha beta gamma proof; do
    ship_entry "$slice" other
  done
  keep_nothing
  complete_goal other --confirm
  [ "$status" -eq 0 ]
  [ -f "$(user_folder)/used/other" ]
  [ ! -e "$(store)/used" ]
}

# k <n>: the key <n> as 40 digits.
k() {
  printf '%040d' "$1"
}

# subject_receipt <file> <kind> <n> <subject>: a receipt with no findings, the key k <n> and this
# subject (JSON).
subject_receipt() {
  mkdir -p "$(dirname "$1")"
  printf '{"kind":"%s","version":1,"key":"%s","subject":%s,"findings":[]}\n' "$2" "$(k "$3")" "$4" >"$1"
}

# work_receipts <commit>: a check and a coverage receipt by the commit's tree, and a red run by the
# commit.
work_receipts() {
  local tree
  tree=$(git rev-parse "$1^{tree}")
  mkdir -p "$(store)/receipts/check" "$(store)/receipts/coverage" "$(store)/red-green"
  printf '{}\n' >"$(store)/receipts/check/$tree.json"
  printf '{}\n' >"$(store)/receipts/coverage/$tree.json"
  printf '[]\n' >"$(store)/red-green/$1.json"
}

# has_work_receipts <commit>: all three of work_receipts are there.
has_work_receipts() {
  local tree
  tree=$(git rev-parse "$1^{tree}")
  [ -f "$(store)/receipts/check/$tree.json" ] && [ -f "$(store)/receipts/coverage/$tree.json" ] && [ -f "$(store)/red-green/$1.json" ]
}

# no_work_receipts <commit>: none of work_receipts is there.
no_work_receipts() {
  local tree
  tree=$(git rev-parse "$1^{tree}")
  [ ! -e "$(store)/receipts/check/$tree.json" ] && [ ! -e "$(store)/receipts/coverage/$tree.json" ] && [ ! -e "$(store)/red-green/$1.json" ]
}

@test "complete: --confirm removes the goal's start marks and its review, test-drive and plan-review receipts, and keeps those another open goal names" {
  a_finished_goal
  local gone kept path
  mkdir -p "$(store)/started/demo" "$(store)/started/w2"
  touch "$(store)/started/demo/alpha" "$(store)/started/w2/alpha"
  subject_receipt "$(store)/receipts/review/$(k 3)/second-opinion.json" second-opinion 3 '{"branch":"slice/demo/alpha"}'
  subject_receipt "$(store)/receipts/test-drive/$(k 4).json" test-drive 4 '{"branch":"slice/demo/beta"}'
  subject_receipt "$(user_folder)/receipts/plan-review/$(k 5).json" plan-review 5 '{"file":"goals/demo/roadmap.v1.md"}'
  subject_receipt "$(user_folder)/receipts/plan-review/$(k 6).json" plan-review 6 '{"file":"goals/w2/roadmap.v1.md"}'
  subject_receipt "$(store)/receipts/review/$(k 7)/informed-review.json" informed-review 7 '{"branch":"slice/demo/gamma"}'
  printf '{"slice":"alpha","event":"receipt","kind":"informed-review","key":"%s","result":"approve","findings":0,"author":"sonnet:high","by":"opus:high","rank":"full","time":"2026-11-21T10:00:00Z","tool":"shipit 0.1.0"}\n' \
    "$(k 7)" >>"$(user_folder)/goals/w2/logbook.jsonl"
  printf '{}\n' >"$(store)/receipts/test-drive/.tmp.1.0"
  gone=("$(store)/receipts/review/$(k 1)/second-opinion.json" "$(store)/receipts/review/$(k 2)/informed-review.json"
    "$(store)/receipts/review/$(k 3)/second-opinion.json" "$(store)/receipts/test-drive/$(k 4).json"
    "$(user_folder)/receipts/plan-review/$(k 5).json")
  kept=("$(store)/started/w2/alpha" "$(user_folder)/receipts/plan-review/$(k 6).json"
    "$(store)/receipts/review/$(k 7)/informed-review.json" "$(store)/receipts/test-drive/.tmp.1.0")
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  grep -qFx "removed start marks $(store)/started/demo" <<<"$output"
  [ ! -e "$(store)/started/demo" ]
  for path in "${gone[@]}"; do
    grep -qFx "removed receipt $path" <<<"$output"
    [ ! -e "$path" ]
  done
  [ ! -e "$(store)/receipts/review/$(k 1)" ]
  [ ! -e "$(store)/receipts/review/$(k 3)" ]
  for path in "${kept[@]}"; do
    [ -f "$path" ]
  done
}

@test "complete: --confirm removes the goal's records of what its slices stood on, and keeps those of another goal" {
  a_finished_goal
  mkdir -p "$(store)/stands-on/w2"
  stands_on beta alpha "$(git rev-parse main)"
  cp "$(store)/stands-on/demo/beta.toml" "$(store)/stands-on/w2/beta.toml"
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  grep -qFx "removed start marks $(store)/stands-on/demo" <<<"$output"
  [ ! -e "$(store)/stands-on/demo" ]
  [ -f "$(store)/stands-on/w2/beta.toml" ]
}

@test "complete: check and coverage receipts and red runs go unless a local branch or worktree that stays holds them" {
  a_finished_goal
  local m kept_branch detached pushed shipped
  plain_commit m.txt
  m=$(git rev-parse HEAD)
  a_remote
  git switch -q -c plain/keep main
  plain_commit k.txt
  kept_branch=$(git rev-parse HEAD)
  git switch -q -c slice/demo/alpha main
  plain_commit s.txt
  shipped=$(git rev-parse HEAD)
  git switch -q -c v-only main
  plain_commit v.txt
  pushed=$(git rev-parse HEAD)
  git push -q origin v-only:slice/w2/alpha
  git switch -q main
  git branch -q -D v-only
  git branch slice/w2/beta main
  git worktree add -q --detach .claude/worktrees/review-x main
  (cd .claude/worktrees/review-x && plain_commit d.txt)
  detached=$(git -C .claude/worktrees/review-x rev-parse HEAD)
  for commit in "$kept_branch" "$detached" "$pushed" "$shipped" "$m"; do
    work_receipts "$commit"
  done
  printf '{}\n' >"$(store)/receipts/check/$(k 9).json"
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  grep -qFx "removed 2 check receipts, 1 coverage receipt and 1 red run that no local branch or worktree holds, in $(store)" <<<"$output"
  has_work_receipts "$kept_branch"
  has_work_receipts "$detached"
  has_work_receipts "$pushed"
  no_work_receipts "$shipped"
  has_work_receipts "$m"
  [ ! -e "$(store)/receipts/check/$(k 9).json" ]
}

@test "complete: the work receipts of a local branch of another open goal stay, also when the base has its commits" {
  a_finished_goal
  local merged
  git switch -q -c slice/w2/alpha main
  plain_commit w.txt
  merged=$(git rev-parse HEAD)
  git switch -q main
  git merge -q --ff-only slice/w2/alpha
  plain_commit m.txt
  work_receipts "$merged"
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  [ -n "$(git branch --list slice/w2/alpha)" ]
  has_work_receipts "$merged"
}

@test "complete: a logbook or a holder that cannot be read keeps the receipts it decides, in the dry run and in --confirm" {
  a_finished_goal
  local path
  subject_receipt "$(store)/receipts/review/$(k 3)/second-opinion.json" second-opinion 3 '{"branch":"slice/demo/alpha"}'
  mkdir -p "$(store)/receipts/check"
  printf '{}\n' >"$(store)/receipts/check/$(k 9).json"
  printf 'not an entry\n{"slice":"alpha","event":"note","text":"a note","time":"2026-11-21T10:00:00Z","tool":"shipit 0.1.0"}\n' \
    >>"$(user_folder)/goals/w2/logbook.jsonl"
  git worktree add -q --detach .claude/worktrees/review-y main
  printf '%040d\n' 9 >"$(git rev-parse --path-format=absolute --git-common-dir)/worktrees/review-y/HEAD"
  complete_goal demo
  [ "$status" -eq 0 ]
  grep -qFx -- "- kept the receipts of goal demo: the logbook of goal w2 cannot be read" <<<"$output"
  grep -qFx -- "- kept the check and coverage receipts and red runs: git log failed" <<<"$output"
  [[ $output != *"- receipt "* && $output != *"that no local branch or worktree holds"* ]]
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  grep -qFx "kept the receipts of goal demo: the logbook of goal w2 cannot be read" <<<"$output"
  grep -qFx "kept the check and coverage receipts and red runs: git log failed" <<<"$output"
  [[ $output != *"removed receipt"* && $output != *"that no local branch or worktree holds"* ]]
  for path in "$(store)/receipts/review/$(k 1)/second-opinion.json" "$(store)/receipts/review/$(k 2)/informed-review.json" \
    "$(store)/receipts/review/$(k 3)/second-opinion.json" "$(store)/receipts/check/$(k 9).json"; do
    [ -f "$path" ]
  done
}

@test "complete: a goals folder that cannot be listed removes no receipt another open goal names or holds" {
  a_finished_goal
  local pushed path
  a_remote
  git switch -q -c v-only main
  plain_commit v.txt
  pushed=$(git rev-parse HEAD)
  git push -q origin v-only:slice/w2/alpha
  git switch -q main
  git branch -q -D v-only
  work_receipts "$pushed"
  subject_receipt "$(store)/receipts/review/$(k 7)/informed-review.json" informed-review 7 '{"branch":"slice/demo/gamma"}'
  printf '{"slice":"alpha","event":"receipt","kind":"informed-review","key":"%s","result":"approve","findings":0,"author":"sonnet:high","by":"opus:high","rank":"full","time":"2026-11-21T10:00:00Z","tool":"shipit 0.1.0"}\n' \
    "$(k 7)" >>"$(user_folder)/goals/w2/logbook.jsonl"
  chmod a-r "$(user_folder)/goals"
  complete_goal demo
  chmod u+r "$(user_folder)/goals"
  [ "$status" -eq 0 ]
  [[ $output != *"- receipt "*"/$(k 7)/informed-review.json"* ]]
  [[ $output != *"that no local branch or worktree holds"* ]]
  grep -qFx -- "- kept the receipts of goal demo: the goals folder $(user_folder)/goals cannot be listed" <<<"$output"
  grep -qFx -- "- kept the check and coverage receipts and red runs: the goals folder $(user_folder)/goals cannot be listed" <<<"$output"
  chmod a-r "$(user_folder)/goals"
  complete_goal demo --confirm
  chmod u+r "$(user_folder)/goals"
  [ "$status" -eq 0 ]
  grep -qFx "kept the receipts of goal demo: the goals folder $(user_folder)/goals cannot be listed" <<<"$output"
  grep -qFx "kept the check and coverage receipts and red runs: the goals folder $(user_folder)/goals cannot be listed" <<<"$output"
  for path in "$(store)/receipts/review/$(k 1)/second-opinion.json" "$(store)/receipts/review/$(k 7)/informed-review.json"; do
    [ -f "$path" ]
  done
  has_work_receipts "$pushed"
}

@test "complete: the branches of the goal's agents go when they hold no commit of their own, and the others are kept and named" {
  a_finished_goal
  local mode
  a_maker_record s1 c1 demo aa11
  a_maker_record s2 c2 demo bb22
  a_maker_record s3 c3 demo cc33
  a_maker_record s4 c4 demo dd44
  a_maker_record s5 c5 w2 ee55
  a_maker_record s6 c6 demo ff66
  git worktree add -q -b worktree-agent-aa11 .claude/worktrees/agent-aa11 main
  git branch worktree-agent-bb22 main
  git switch -q -c worktree-agent-cc33 main
  plain_commit c.txt
  git branch worktree-agent-ff66
  git switch -q main
  git worktree add -q -b worktree-agent-dd44 .claude/worktrees/agent-dd44 main
  printf 'x\n' >.claude/worktrees/agent-dd44/new-file
  git branch worktree-agent-ee55 main
  for mode in dry confirm; do
    if [ "$mode" = dry ]; then
      complete_goal demo
      output=$(sed -n 's/^- branch /deleted branch /; s/^- kept branch /kept branch /; /branch worktree-agent-/p' <<<"$output")
    else
      complete_goal demo --confirm
    fi
    [ "$status" -eq 0 ]
    grep -qFx "deleted branch worktree-agent-aa11" <<<"$output"
    grep -qFx "deleted branch worktree-agent-bb22" <<<"$output"
    grep -qFx "kept branch worktree-agent-cc33: it has commits of its own (git branch -D worktree-agent-cc33)" <<<"$output"
    grep -qFx "kept branch worktree-agent-ff66: it has commits of its own (git branch -D worktree-agent-ff66)" <<<"$output"
    grep -qFx "kept branch worktree-agent-dd44: a worktree has it checked out" <<<"$output"
    [[ $output != *"worktree-agent-ee55"* ]]
  done
  [ -z "$(git branch --list worktree-agent-aa11 worktree-agent-bb22)" ]
  [ "$(git branch --list --format='%(refname:short)' worktree-agent-cc33 worktree-agent-dd44 worktree-agent-ee55 worktree-agent-ff66)" = $'worktree-agent-cc33\nworktree-agent-dd44\nworktree-agent-ee55\nworktree-agent-ff66' ]
}

@test "complete: the dry run lists every removal that --confirm then makes" {
  a_finished_goal
  local before common git_files worktrees dry
  a_maker_record s1 c1 demo aa11
  a_maker_record s2 c2 w2 bb22
  git branch slice/demo/alpha main
  git branch slice/demo/beta main
  mkdir -p .shipit/wt/demo
  git worktree add -q .shipit/wt/demo/alpha slice/demo/alpha
  git worktree add -q .shipit/wt/demo/beta slice/demo/beta
  printf 'x\n' >.shipit/wt/demo/beta/new-file
  # A plain git status would refresh this entry in the worktree's index.
  touch -d 2020-01-01 .shipit/wt/demo/alpha/.config/shipit.toml
  mkdir -p .shipit/td/demo "$(store)/started/demo" "$(store)/receipts/check"
  touch "$(store)/started/demo/alpha"
  subject_receipt "$(store)/receipts/review/$(k 3)/second-opinion.json" second-opinion 3 '{"branch":"slice/demo/alpha"}'
  printf '{}\n' >"$(store)/receipts/check/$(k 9).json"
  common=$(git rev-parse --path-format=absolute --git-common-dir)
  before=$(fingerprint)
  git_files=$(find "$common" -type f -exec md5sum {} + | sort)
  worktrees=$(git worktree list)
  complete_goal demo
  [ "$status" -eq 0 ]
  [ "$(fingerprint)" = "$before" ]
  [ "$(find "$common" -type f -exec md5sum {} + | sort)" = "$git_files" ]
  [ "$(git worktree list)" = "$worktrees" ]
  dry=$(grep '^- ' <<<"$output" | sed -e 's/^- worktree /removed worktree /' -e 's/^- branch /deleted branch /' \
    -e 's/^- kept/kept/' -e 's/^- \(drafts\|start marks\|receipt\|[0-9]\)/removed \1/' \
    -e 's/^- \(.*\): no line of another goal is in it$/removed \1: no line of another goal was in it/')
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  diff <(printf '%s\n' "$dry") <(sed '$d' <<<"$output")
}

@test "complete: with a private setup it folds the maps into the git folder, prints the known issues, and opens no issue and no pull request" {
  local before last_dash first_issue
  a_finished_goal
  a_goal_file
  git rm -q .config/shipit.toml
  git commit -q -n -m "no committed setup"
  private_setup "$(fixture_with 'gate.check=[]')"
  mkdir -p .git/shipit/coverage/demo .git/shipit/coverage/w2
  printf 'DW1 = ["one"]\n' >.git/shipit/coverage/demo/alpha.toml
  printf '[DW2]\ntext = "old words"\ntests = ["one", "two"]\n' >"$BATS_TEST_TMPDIR/beta.toml"
  printf 'DW1 = ["x"]\n' >.git/shipit/coverage/w2/alpha.toml
  printf 'goal = "demo: old aim"\n\n[DW1]\ntext = "old words"\ntests = ["zero"]\n' >.git/shipit/coverage/demo.toml
  ln -s "$BATS_TEST_TMPDIR/beta.toml" .git/shipit/coverage/demo/beta.toml
  before=$(fingerprint && find .git/shipit -exec stat -c '%n %s %Y' {} + | sort)
  complete_goal demo
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: .git/shipit/coverage/demo/beta.toml is a symbolic link: ShipIt reads no coverage map through a link" ]
  [ "$(fingerprint && find .git/shipit -exec stat -c '%n %s %Y' {} + | sort)" = "$before" ]
  rm .git/shipit/coverage/demo/beta.toml
  cp "$BATS_TEST_TMPDIR/beta.toml" .git/shipit/coverage/demo/beta.toml
  before=$(fingerprint && find .git/shipit -exec stat -c '%n %s %Y' {} + | sort)
  complete_goal demo
  [ "$status" -eq 0 ]
  [[ $output == *"Known issues to print (2): "* ]]
  [[ $output == *"Folds: 2 coverage maps into .git/shipit/coverage/demo.toml."* ]]
  grep -qxF "known issue: demo/alpha: second-opinion F1: a problem" <<<"$output"
  [[ $(grep -A1 -xF "known issue: demo/alpha: second-opinion F1: a problem" <<<"$output" | sed -n 2p) == "  "?* ]]
  last_dash=$(grep -n '^- ' <<<"$output" | tail -n 1 | cut -d: -f1)
  first_issue=$(grep -n '^known issue: ' <<<"$output" | head -n 1 | cut -d: -f1)
  [ "$first_issue" -gt "$last_dash" ]
  [ "$(fingerprint && find .git/shipit -exec stat -c '%n %s %Y' {} + | sort)" = "$before" ]
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  [ ! -s "$GH_LOG" ]
  [[ $output == *"2 known issues printed above"* ]]
  [[ $output == *"; 2 coverage maps folded into .git/shipit/coverage/demo.toml"* ]]
  grep -qxF "known issue: demo/alpha: second-opinion F1: a problem" <<<"$output"
  [ "$(sed -n 2p .git/shipit/coverage/demo.toml)" = "# Kept in the git folder by a private setup, and in no commit: if a test named here was renamed or removed, ask the owner for the test that now proves the item, and put this map with shipit store put coverage-map <draft> --goal demo." ]
  [ "$(tail -n +4 .git/shipit/coverage/demo.toml)" = "$(cat <<'FOLDED'
goal = "demo: The demo goal, in one paragraph."

[DW1]
text = "The first item."
tests = ["zero", "one"]

[DW2]
text = "The second item."
tests = ["one", "two"]
FOLDED
)" ]
  [ ! -e .git/shipit/coverage/demo ]
  [ -f .git/shipit/coverage/w2/alpha.toml ]
  [ -z "$(git status --porcelain)" ]
  ! git rev-parse -q --verify refs/heads/plain/demo-coverage
}

@test "complete: with a private setup a failure after the goal is deleted still leaves the known issues told" {
  make_slice_repo
  fake_gh
  local slice
  for slice in alpha beta gamma proof; do
    ship_entry "$slice"
  done
  a_receipt second-opinion 1
  log_issue alpha second-opinion 1 F1
  git rm -q .config/shipit.toml
  git commit -q -n -m "no committed setup"
  private_setup "$(fixture_with 'gate.check=[]')"$'\n\n[metrics]\nkeep = false'
  # mark_used cannot write: a file where its folder goes.
  printf 'x\n' >"$(user_folder)/used"
  complete_goal demo --confirm
  [ "$status" -eq 2 ]
  [ ! -d "$(user_folder)/goals/demo" ]
  # The goal is gone, so no rerun can print its known issues: they must have been told already.
  [[ $output == *"known issue: demo/alpha: second-opinion F1: a problem"* ]]
}

@test "complete: a goal in one repository, completed from a parent folder, prints the commands left for the repository's folder" {
  local repo slice
  mkdir -p "$BATS_TEST_TMPDIR/parent"
  make_slice_repo
  fake_gh
  repo=$(pwd -P)
  cp "$SHIPIT_SRC/tests/fixtures/goal.md" "$(user_folder)/goals/demo/goal.v1.md"
  for slice in alpha beta gamma proof; do
    ship_entry "$slice"
  done
  commit_map demo alpha 'DW1 = ["one"]'
  cd "$BATS_TEST_TMPDIR/parent"
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  # No remote: the fold stays staged in the repository, and the commands that are left must run there.
  [[ $output == *"no pull request is open (the repository has no remote named origin)"* ]]
  grep -qxF "git -C $repo switch -c plain/demo-coverage" <<<"$output"
  grep -qxF "git -C $repo push -u origin plain/demo-coverage" <<<"$output"
  grep -q "^cd $repo && gh pr create --base main --head plain/demo-coverage " <<<"$output"
}

# two_finished: the goal demo over $BACKEND and $FRONTEND with everything shipped. Each repository has
# one coverage map on main and one known issue: alpha's receipt k 1 in backend, beta's k 2 in
# frontend. The git hooks go, since they run the installed shipit.
two_finished() {
  local slice repo
  two_repo_goal
  for slice in alpha beta gamma proof; do
    ship_entry "$slice"
  done
  for repo in "$BACKEND" "$FRONTEND"; do
    rm -f "$repo/.git/hooks/pre-push" "$repo/.git/hooks/pre-commit"
  done
  cd "$BACKEND"
  commit_map demo alpha 'DW1 = ["one"]'
  a_receipt second-opinion 1
  log_issue alpha second-opinion 1 F1
  cd "$FRONTEND"
  commit_map demo beta 'DW2 = ["one"]'
  a_receipt informed-review 2
  log_issue beta informed-review 2 F1
  cd "$PARENT"
}

# origins [repo]...: a bare origin holding main, for each (default: $BACKEND and $FRONTEND).
origins() {
  local repo
  [[ $# -gt 0 ]] || set -- "$BACKEND" "$FRONTEND"
  for repo in "$@"; do
    git init -q --bare "$BATS_TEST_TMPDIR/$(basename "$repo").git"
    git -C "$repo" remote add origin "$BATS_TEST_TMPDIR/$(basename "$repo").git"
    git -C "$repo" push -q origin main
  done
}

# gh_calls <repo> <words>: how many calls of fake_gh_across in that folder start with these words.
gh_calls() {
  grep -c "^$1 $2 " "$GH_LOG" || true
}

@test "complete: over several repositories, the dry run lists the part of each and changes nothing" {
  local before folder
  two_finished
  fake_gh_across
  before=$(files_of "$(user_folder)" "$BACKEND" "$FRONTEND")
  for folder in "$PARENT" "$FRONTEND"; do
    cd "$folder"
    complete_goal demo
    [ "$status" -eq 0 ]
    [ "$output" = "goal demo is complete, over several repositories (backend, frontend). Keeps: metrics/demo.toml. Deletes: goals/demo/.
repository backend ($BACKEND): GitHub issues to create (1): demo/alpha: second-opinion F1: a problem. Folds: 1 coverage map into .shipit/coverage/demo.toml, in a pull request of its own.
- receipt $BACKEND/.git/shipit/receipts/review/$(k 1)/second-opinion.json
repository frontend ($FRONTEND): GitHub issues to create (1): demo/beta: informed-review F1: a problem. Folds: 1 coverage map into .shipit/coverage/demo.toml, in a pull request of its own.
- receipt $FRONTEND/.git/shipit/receipts/review/$(k 2)/informed-review.json
Owner: confirm, then run it again with --confirm." ]
  done
  [ "$(files_of "$(user_folder)" "$BACKEND" "$FRONTEND")" = "$before" ]
  [ ! -s "$GH_LOG" ]
}

@test "complete: over several repositories, every one that is not ready is named and nothing is changed" {
  local before gap behind flag first
  two_finished
  (cd "$BACKEND" && commit_map demo alpha $'[DW1]\ntext = "The first item."\ntests = []')
  git -C "$FRONTEND" commit -q --allow-empty -m "more on main"
  origins
  git -C "$FRONTEND" reset -q --hard HEAD~1
  fake_gh_across
  first="shipit: goal demo is not ready in every repository; this run changed nothing:"
  gap="repository backend ($BACKEND): goal demo cannot be folded: DW1 names no test in .shipit/coverage/demo/alpha.toml: name its tests there, or take it out, in a plain pull request; nothing was changed"
  behind="repository frontend ($FRONTEND): the fold of goal demo reads its coverage maps at HEAD: run shipit complete on the branch main with every commit of origin/main in it (git switch main, then git pull)"
  before=$(files_of "$(user_folder)" "$BACKEND" "$FRONTEND")
  for flag in "" --confirm; do
    # shellcheck disable=SC2086
    complete_goal demo $flag
    [ "$status" -eq 2 ]
    [ -z "$output" ]
    [ "$stderr" = "$first"$'\n'"$gap"$'\n'"$behind" ]
  done
  [ "$(files_of "$(user_folder)" "$BACKEND" "$FRONTEND")" = "$before" ]
  git -C "$FRONTEND" merge -q --ff-only origin/main
  complete_goal demo --confirm
  [ "$status" -eq 1 ]
  [ "$stderr" = "$first"$'\n'"$gap" ]
  mv "$FRONTEND" "$PARENT/moved"
  complete_goal demo --confirm
  [ "$status" -eq 2 ]
  [ "$stderr" = "$first"$'\n'"$gap"$'\n'"repository frontend: no git working copy at $FRONTEND; if it moved: shipit store repo frontend=<new path> --goal demo" ]
  [ ! -s "$GH_LOG" ]
  [ ! -e "$(user_folder)/metrics" ]
}

@test "complete: over several repositories, each gets its own issues and pull request, and then the goal goes" {
  local repo slice book
  two_finished
  origins
  fake_gh_across
  book="$(user_folder)/goals/demo"
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  [ "$output" = "repository backend ($BACKEND): 1 issues created (https://example.invalid/issues/1); 1 coverage map folded into .shipit/coverage/demo.toml and committed on plain/demo-coverage: pull request https://example.invalid/pull/1
repository frontend ($FRONTEND): 1 issues created (https://example.invalid/issues/2); 1 coverage map folded into .shipit/coverage/demo.toml and committed on plain/demo-coverage: pull request https://example.invalid/pull/2
repository backend ($BACKEND):
removed receipt $BACKEND/.git/shipit/receipts/review/$(k 1)/second-opinion.json
repository frontend ($FRONTEND):
removed receipt $FRONTEND/.git/shipit/receipts/review/$(k 2)/informed-review.json
goal demo completed over several repositories (backend, frontend): metrics/demo.toml kept, goals/demo/ deleted" ]
  for repo in "$BACKEND" "$FRONTEND"; do
    slice=alpha
    [[ $repo == "$BACKEND" ]] || slice=beta
    [ "$(gh_calls "$repo" "issue create")" -eq 1 ]
    grep -q "^$repo issue create --title demo/$slice: " "$GH_LOG"
    [ "$(gh_calls "$repo" "pr create")" -eq 1 ]
    [ "$(git -C "$repo" show --no-renames --name-status --format= plain/demo-coverage)" = "A	.shipit/coverage/demo.toml
D	.shipit/coverage/demo/$slice.toml" ]
    [ "$(git -C "$repo" show plain/demo-coverage:.shipit/coverage/demo.toml | grep '^\[')" = "[$([[ $slice == alpha ]] && echo DW1 || echo DW2)]" ]
    [ "$(git -C "$repo" show plain/demo-coverage | grep -cF "$PARENT")" -eq 0 ]
    [ "$(git -C "$repo" branch --show-current)" = main ]
  done
  # The log starts each line with the folder of the call; the words after it go to GitHub.
  [ "$(cut -d' ' -f2- "$GH_LOG" | grep -cF "$PARENT")" -eq 0 ]
  [ "$(cat "$(user_folder)/metrics/demo.toml")" = "[complete]
issues = [\"https://example.invalid/issues/1\", \"https://example.invalid/issues/2\"]
repo = \"$BACKEND\"

[[complete.repository]]
name = \"backend\"
path = \"$BACKEND\"
issues = [\"https://example.invalid/issues/1\"]
fold = \"https://example.invalid/pull/1\"

[[complete.repository]]
name = \"frontend\"
path = \"$FRONTEND\"
issues = [\"https://example.invalid/issues/2\"]
fold = \"https://example.invalid/pull/2\"" ]
  [ ! -e "$book" ]
  cd "$FRONTEND"
  cp "$SHIPIT_SRC/tests/fixtures/goal.md" g.md
  run --separate-stderr "$SHIPIT_BIN" store put goal g.md --goal demo
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: goal \"demo\" is already used ($BACKEND): pick another goal name" ]
}

@test "complete: over several repositories, a run that stopped goes on where it was" {
  two_finished
  origins
  fake_gh_across
  # backend makes its issue, asks for the login and opens its pull request: the 4th call is frontend's.
  GH_FAIL_AT=4 complete_goal demo --confirm
  [ "$status" -eq 1 ]
  [[ $output == "repository backend ($BACKEND): 1 issues created "* ]]
  [ "$stderr" = "shipit: repository frontend ($FRONTEND): cannot create the issue \"demo/beta: informed-review F1: a problem\": gh issue create failed (exit 1): gh: something went wrong; issues created so far: none; the coverage fold is staged in this working copy and nothing else was deleted: do not commit it before the rerun; done: backend; run shipit complete demo --confirm again, and it goes on from here" ]
  [ -d "$(user_folder)/goals/demo" ]
  complete_goal demo
  [ "$status" -eq 0 ]
  grep -qxF "repository backend ($BACKEND): done before: pull request https://example.invalid/pull/1." <<<"$output"
  grep -qF "repository frontend ($FRONTEND): GitHub issues to create (1): demo/beta: " <<<"$output"
  cd "$FRONTEND"
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  [ "$(sed -n 1p <<<"$output")" = "repository backend ($BACKEND): done before: pull request https://example.invalid/pull/1" ]
  [[ $(sed -n 2p <<<"$output") == "repository frontend ($FRONTEND): 1 issues created (https://example.invalid/issues/3); "*": pull request https://example.invalid/pull/2" ]]
  # One call of frontend's two failed.
  [ "$(gh_calls "$BACKEND" "issue create")" -eq 1 ]
  [ "$(gh_calls "$FRONTEND" "issue create")" -eq 2 ]
  [ "$(gh_calls "$BACKEND" "pr create")" -eq 1 ]
  [ "$(gh_calls "$FRONTEND" "pr create")" -eq 1 ]
  [ ! -e "$(user_folder)/goals/demo" ]
}

@test "complete: over several repositories, a stage that git refuses stops the run and names what is done" {
  two_finished
  origins
  fake_gh_across
  # A coverage branch with no commit of its own is made again.
  git -C "$BACKEND" branch plain/demo-coverage
  printf 'DW2 = ["two"]\n' >"$FRONTEND/.shipit/coverage/demo/beta.toml"
  complete_goal demo --confirm
  [ "$status" -eq 2 ]
  [[ $output == "repository backend ($BACKEND): "*": pull request https://example.invalid/pull/1" ]]
  [ "$stderr" = "shipit: repository frontend ($FRONTEND): cannot stage the fold of goal demo: git rm failed; commit or restore the changes to the maps under .shipit/coverage/demo/ that are not committed, or wait for the git command that holds the index, then run it again; done: backend; run shipit complete demo --confirm again, and it goes on from here" ]
  [ "$(git -C "$BACKEND" rev-list --count main..plain/demo-coverage)" -eq 1 ]
}

@test "complete: over several repositories, a run killed while it opens a pull request goes on with the branch it made" {
  local before
  two_finished
  origins
  fake_gh_across
  GH_KILL_AT=3 complete_goal demo --confirm
  [ "$status" -eq 137 ]
  [ "$(gh_calls "$BACKEND" "pr create")" -eq 1 ]
  [ "$(git -C "$BACKEND" branch --show-current)" = plain/demo-coverage ]
  before=$(files_of "$(user_folder)" "$BACKEND" "$FRONTEND")
  complete_goal demo --confirm
  [ "$status" -eq 2 ]
  [[ $stderr == *"repository backend ($BACKEND): the fold of goal demo reads its coverage maps at HEAD: run shipit complete on the branch main "* ]]
  [ "$(files_of "$(user_folder)" "$BACKEND" "$FRONTEND")" = "$before" ]
  git -C "$BACKEND" switch -q main
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  [ "$(sed -n 1p <<<"$output")" = "repository backend ($BACKEND): 1 issues created (https://example.invalid/issues/1); 1 coverage map folded into .shipit/coverage/demo.toml and committed on plain/demo-coverage: pull request https://example.invalid/pull/1" ]
  [ "$(gh_calls "$BACKEND" "issue create")" -eq 1 ]
  [ "$(gh_calls "$BACKEND" "pr create")" -eq 1 ]
  [ "$(git -C "$BACKEND" rev-list --count main..plain/demo-coverage)" -eq 1 ]
  [ "$(gh_calls "$FRONTEND" "pr create")" -eq 1 ]
}

@test "complete: over several repositories, a private one gets its private fold and printed issues, and no pull request" {
  two_finished
  cd "$FRONTEND"
  git rm -r -q .config .shipit
  git commit -q -m "no setup and no map"
  private_setup "$(fixture_with 'gate.check=[]')"
  mkdir -p .git/shipit/coverage/demo
  printf 'DW2 = ["one"]\n' >.git/shipit/coverage/demo/beta.toml
  cd "$PARENT"
  origins
  fake_gh_across
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  [ "$(sed -n 1,8p <<<"$output")" = "repository backend ($BACKEND): 1 issues created (https://example.invalid/issues/1); 1 coverage map folded into .shipit/coverage/demo.toml and committed on plain/demo-coverage: pull request https://example.invalid/pull/1
known issue: demo/beta: informed-review F1: a problem
  Known issue of slice beta of goal demo, found by informed-review (must fix) and left unfixed.
  
  Finding F1: a problem
  
  Logged by opus:high. Reason: later
repository frontend ($FRONTEND): 1 known issues printed above; 1 coverage map folded into .git/shipit/coverage/demo.toml" ]
  grep -qxF 'tests = ["one"]' "$FRONTEND/.git/shipit/coverage/demo.toml"
  [ ! -e "$FRONTEND/.git/shipit/coverage/demo" ]
  [ "$(grep -c "^$FRONTEND " "$GH_LOG")" -eq 0 ]
  grep -qxF 'fold = "private"' "$(user_folder)/metrics/demo.toml"
}

@test "complete: over several repositories, one with no remote prints the commands for its folder and the others finish" {
  two_finished
  origins "$FRONTEND"
  fake_gh_across
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  [[ $(sed -n 1p <<<"$output") == "repository backend ($BACKEND): 1 issues created (https://example.invalid/issues/1); 1 coverage map folded into .shipit/coverage/demo.toml, staged in this working copy, and no pull request is open (the repository has no remote named origin); run each of these alone:" ]]
  [ "$(sed -n 2p <<<"$output")" = "git -C backend switch -c plain/demo-coverage" ]
  [[ $(sed -n 3p <<<"$output") == "git -C backend commit -m "* ]]
  [ "$(sed -n 4p <<<"$output")" = "git -C backend push -u origin plain/demo-coverage" ]
  [[ $(sed -n 5p <<<"$output") == "cd backend && gh pr create --base main --head plain/demo-coverage "* ]]
  [[ $(sed -n 6p <<<"$output") == "repository frontend ($FRONTEND): "*": pull request https://example.invalid/pull/1" ]]
}

@test "complete: over several repositories, what the owner has staged stays out of the coverage pull request" {
  two_finished
  origins
  fake_gh_across
  printf 'unfinished\n' >"$FRONTEND/unfinished.txt"
  git -C "$FRONTEND" add unfinished.txt
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  run git -C "$FRONTEND" show --no-renames --name-only --format= plain/demo-coverage
  [ "$output" = ".shipit/coverage/demo.toml"$'\n'".shipit/coverage/demo/beta.toml" ]
  [ "$(git -C "$FRONTEND" status --porcelain)" = "A  unfinished.txt" ]
}

@test "complete: over several repositories, the cleanup takes from each only its own slices" {
  local review
  two_finished
  (cd "$BACKEND" && keep_nothing)
  origins
  fake_gh_across
  git -C "$BACKEND" worktree add -q -b slice/demo/alpha .shipit/wt/demo/alpha
  git -C "$FRONTEND" worktree add -q -b slice/demo/beta .shipit/wt/demo/beta
  git -C "$FRONTEND" branch slice/demo/alpha
  mkdir -p "$FRONTEND/.shipit/td/alpha"
  review="$(user_folder)/receipts/plan-review/$(k 5).json"
  subject_receipt "$review" plan-review 5 '{"file":"goals/demo/roadmap.v1.md"}'
  complete_goal demo
  [ "$status" -eq 0 ]
  [ "$(grep -cF -- "- receipt $review" <<<"$output")" -eq 1 ]
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  [ "$(tail -n +3 <<<"$output")" = "repository backend ($BACKEND):
removed worktree $BACKEND/.shipit/wt/demo/alpha
deleted branch slice/demo/alpha
removed receipt $BACKEND/.git/shipit/receipts/review/$(k 1)/second-opinion.json
removed receipt $review
repository frontend ($FRONTEND):
removed worktree $FRONTEND/.shipit/wt/demo/beta
deleted branch slice/demo/beta
removed receipt $FRONTEND/.git/shipit/receipts/review/$(k 2)/informed-review.json
goal demo completed over several repositories (backend, frontend): metrics/demo.toml kept (metrics.keep is not false in frontend), goals/demo/ deleted" ]
  [ -d "$FRONTEND/.shipit/td/alpha" ]
  git -C "$FRONTEND" rev-parse -q --verify refs/heads/slice/demo/alpha
  [ -f "$(user_folder)/metrics/demo.toml" ]
  [ ! -e "$(user_folder)/used/demo" ]
}

@test "complete: over several repositories, the record goes only when every repository has metrics.keep = false" {
  local list
  two_finished
  (cd "$BACKEND" && keep_nothing)
  (cd "$FRONTEND" && keep_nothing)
  origins
  fake_gh_across
  list="$(user_folder)/goals/demo/repos.toml"
  cp "$list" "$BATS_TEST_TMPDIR/repos.toml"
  printf '\n[[repo]]\nname = "tools"\npath = "%s/tools"\n' "$PARENT" >>"$list"
  complete_goal demo
  [ "$status" -eq 0 ]
  [ "$(sed -n 1p <<<"$output")" = "goal demo is complete, over several repositories (backend, frontend, tools). Keeps: metrics/demo.toml (metrics.keep is not false in tools). Deletes: goals/demo/." ]
  [ "$(grep -c '^repository ' <<<"$output")" -eq 2 ]
  cp "$BATS_TEST_TMPDIR/repos.toml" "$list"
  complete_goal demo
  [ "$(sed -n 1p <<<"$output")" = "goal demo is complete, over several repositories (backend, frontend). Keeps: nothing ([metrics] keep = false in every repository). Deletes: goals/demo/ and metrics/demo.toml." ]
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  [ "$(tail -n 1 <<<"$output")" = "goal demo completed over several repositories (backend, frontend): goals/demo/ and metrics/demo.toml deleted" ]
  [ ! -e "$(user_folder)/metrics/demo.toml" ]
  [ "$(cat "$(user_folder)/used/demo")" = "$BACKEND" ]
  cd "$FRONTEND"
  cp "$SHIPIT_SRC/tests/fixtures/goal.md" g.md
  run --separate-stderr "$SHIPIT_BIN" store put goal g.md --goal demo
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: goal \"demo\" is already used ($BACKEND): pick another goal name" ]
}

@test "complete: a goal over several that gains a repository and a slice after a stopped --confirm starts that slice" {
  local slice third road repo
  two_finished
  for slice in alpha beta gamma; do logged_start "$slice" rule; done
  origins
  fake_gh_across
  # The 4th call is the issue of frontend: backend is done, and metrics/demo.toml is written.
  GH_FAIL_AT=4 complete_goal demo --confirm
  [ "$status" -eq 1 ]
  third="$PARENT/docs"
  mv "$(make_repo)" "$third"
  (cd "$third" && write_setup "$(fixture_with 'gate.check=[]')" && "$SHIPIT_BIN" init --hook-only >/dev/null)
  road="$BATS_TEST_TMPDIR/road.md"
  {
    printf '## Form\n\n```toml\nkind = "roadmap"\noutcome = "ready-for-review"\ninput = "a goal"\n```\n\n'
    sed '/^\[\[proof\]\]$/i [[slice]]\nname = "delta"\nrepo = "docs"\nafter = []\nmeets = []\nowns = ["delta.txt"]\ntest_drive = false\n' \
      "$(user_folder)/goals/demo/roadmap.v1.md"
    printf '\n## Goal\nThe demo goal.\n\n## Shared contracts\n- none\n\n## Owner decisions\n- none\n\n## Risks\n- none\n'
  } >"$road"
  "$SHIPIT_BIN" store put goal "$SHIPIT_SRC/tests/fixtures/goal.md" --goal demo \
    --repo "backend=$BACKEND" --repo "frontend=$FRONTEND" --repo "docs=$third"
  for repo in "$BACKEND" "$FRONTEND"; do
    (cd "$repo" && "$SHIPIT_BIN" init --hook-only >/dev/null)
  done
  "$SHIPIT_BIN" store put roadmap "$road" --goal demo
  plan_ready delta
  run --separate-stderr "$SHIPIT_BIN" start delta --goal demo
  [ "$status" -eq 0 ]
}
