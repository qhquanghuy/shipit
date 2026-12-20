#!/usr/bin/env bats

bats_require_minimum_version 1.5.0
load helpers
load slice-helpers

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
    "$1" "$2" "$3" "$4" >>"$(store)/goals/demo/logbook.jsonl"
}

# a_metric <slice> <name> <value> [goal]: a metric record of a slice.
a_metric() {
  local dir
  dir="$(store)/receipts/metric/$(printf '%040d' "$RANDOM")"
  mkdir -p "$dir"
  printf '{"kind":"metric","version":1,"key":"x","goal":"%s","slice":"%s","name":"%s","value":%s,"time":"2026-11-21T10:00:00Z","tool":"shipit 0.1.0"}\n' \
    "${4:-demo}" "$1" "$2" "$3" >"$dir/$2.json"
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
# was not logged, two metrics, and a second goal w2 that is not finished.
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
  a_metric alpha clone-ratio 3
  a_metric beta clone-ratio 5
  a_metric alpha clone-ratio 99 w2
}

# log_answer <slice> <kind> <n> <finding> <text>: an owner answer in the logbook of goal demo.
log_answer() {
  printf '{"slice":"%s","event":"answer","kind":"%s","key":"%040d","finding":"%s","text":"%s","by":"opus:high","time":"2026-11-21T10:00:00Z","tool":"shipit 0.1.0"}\n' \
    "$1" "$2" "$3" "$4" "$5" >>"$(store)/goals/demo/logbook.jsonl"
}

# keep_nothing [decisions-file]: commit the setup with [metrics] keep = false, and owner.decisions
# when a file is given.
keep_nothing() {
  local text
  text=$(fixture_with 'gate.check=[]')
  [ -z "${1:-}" ] || text+=$'\n'"decisions = \"$1\""
  write_setup "$text"$'\n\n[metrics]\nkeep = false'
}

# log_note <slice> <text>: a note in the logbook of goal demo.
log_note() {
  jq -cn --arg slice "$1" --arg text "$2" '{slice: $slice, event: "note", text: $text, time: "2026-11-21T10:00:00Z", tool: "shipit 0.1.0"}' \
    >>"$(store)/goals/demo/logbook.jsonl"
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
  find "$(store)" | sort | xargs stat -c '%n %s %Y' | md5sum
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
  [ "$output" = "goal demo is complete. Keeps: metrics of 2 slices (metrics/demo.toml). GitHub issues to create (2): demo/alpha: second-opinion F1: a problem; demo/beta: informed-review F1: a problem. Deletes: goals/demo/. Also removes what belongs to the goal: its clean worktrees, the local branches of its shipped slices, its drafts folders and its lines in the maker and session records. Owner: confirm, then run it again with --confirm." ]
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
  log_note alpha "same: informed-review F2 at $key as informed-review F1 at $key by opus:high"
  log_note alpha "fixed: informed-review F3 at $key by opus:high: fixed in beta"
  complete_goal demo
  [ "$status" -eq 0 ]
  [[ $output == *"GitHub issues to create (1; 2 joined, 1 fixed): demo/alpha: informed-review F1: The path is not quoted. Deletes"* ]]
  [ ! -e "$GH_LOG" ]
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  [ "$output" = "goal demo completed: metrics kept, 1 issues created (https://example.invalid/issues/1), goals/demo/ deleted" ]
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

@test "complete: confirmed, it keeps only the metrics, makes the issues and deletes the rest" {
  a_finished_goal
  git branch slice/demo/alpha main
  local receipts before_files
  receipts=$(find "$(store)/receipts" -type f | sort | xargs md5sum | md5sum)
  before_files=$(find "$(store)" -type f | sort)
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  [ "$output" = $'deleted branch slice/demo/alpha\ngoal demo completed: metrics kept, 2 issues created (https://example.invalid/issues/1, https://example.invalid/issues/2), goals/demo/ deleted' ]
  [ ! -e "$(store)/goals/demo" ]
  [ -f "$(store)/goals/w2/roadmap.v1.md" ]
  [ "$(find "$(store)/receipts" -type f | sort | xargs md5sum | md5sum)" = "$receipts" ]
  [ "$(cat "$(store)/metrics/demo.toml")" = $'[slices.alpha]\nclone-ratio = 3\n\n[slices.beta]\nclone-ratio = 5\n\n[complete]\nissues = ["https://example.invalid/issues/1", "https://example.invalid/issues/2"]' ]
  [ "$(cat "$GH_LOG")" = $'issue create demo/alpha: second-opinion F1: a problem\nissue create demo/beta: informed-review F1: a problem' ]
  diff <({ grep -v '/goals/demo/' <<<"$before_files"; printf '%s\n' "$(store)/metrics/demo.toml"; } | sort) <(find "$(store)" -type f | sort)
  [ -z "$(git branch --list slice/demo/alpha)" ]
  [ -z "$(git status --porcelain)" ]
}

@test "complete: a failing gh deletes nothing and names the issues created" {
  a_finished_goal
  GH_FAIL_AT=2 complete_goal demo --confirm
  [ "$status" -eq 1 ]
  [ "$stderr" = 'shipit: cannot create the issue "demo/beta: informed-review F1: a problem": gh issue create failed (exit 1): gh: something went wrong; issues created so far: https://example.invalid/issues/1; nothing was deleted' ]
  [ -f "$(store)/goals/demo/roadmap.v1.md" ]
  [ -f "$(store)/goals/demo/logbook.jsonl" ]
  grep -q 'issues = \["https://example.invalid/issues/1"\]' "$(store)/metrics/demo.toml"
}

@test "complete: a rerun after a failure creates only the missing issues" {
  a_finished_goal
  GH_FAIL_AT=2 complete_goal demo --confirm
  [ "$status" -eq 1 ]
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  [ "$output" = "goal demo completed: metrics kept, 2 issues created (https://example.invalid/issues/1, https://example.invalid/issues/3), goals/demo/ deleted" ]
  [ "$(wc -l <"$GH_LOG")" -eq 3 ]
  [ ! -e "$(store)/goals/demo" ]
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
  mkdir -p "$(store)/metrics"
  printf '[alpha]\nclone-ratio = 1\n' >"$(store)/metrics/demo.toml"
  complete_goal demo --confirm
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: metrics/demo.toml exists and is not a half-done completion of this goal" ]
  [ -f "$(store)/goals/demo/roadmap.v1.md" ]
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
  [ "$output" = "goal demo completed: metrics kept, 0 issues created (), goals/demo/ deleted" ]
  [ ! -e "$GH_LOG" ]
  [ "$(cat "$(store)/metrics/demo.toml")" = "[complete]
issues = []" ]
}

@test "complete: a slice named complete keeps its metrics beside the issues" {
  a_finished_goal
  sed -i 's/gamma/complete/g' "$(store)/goals/demo/roadmap.v1.md"
  ship_entry complete
  a_metric complete clone-ratio 7
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  [ "$(grep -c '^\[complete\]' "$(store)/metrics/demo.toml")" -eq 1 ]
  grep -q '^\[slices.complete\]' "$(store)/metrics/demo.toml"
  run --separate-stderr "$SHIPIT_BIN" metric clone-ratio 1
  [ "$status" -eq 0 ]
  [ -z "$stderr" ]
}

@test "complete: the run records' sums, an open session and the models per role are kept" {
  a_finished_goal
  local transcript="$BATS_TEST_TMPDIR/t/s3.jsonl"
  mkdir -p "$BATS_TEST_TMPDIR/t"
  printf '%s\n' '{"kind":"run","version":2,"session":"s1","agent":"a1","role":"maker","label":"demo·alpha·maker·sonnet:medium","goal":"demo","slice":"alpha","models":{"claude-sonnet-5-5":{"input":1010,"output":3000,"cache_write_5m":10000,"cache_write_1h":0,"cache_read":20000,"searches":0}},"turns":2,"minutes":1,"unread":0,"take":null,"shares":{},"time":"2026-11-29T10:02:00Z","tool":"shipit 0.3.0"}' \
    >"$(store)/goals/demo/runs.jsonl"
  # A session that has not ended: the sessions file names its transcript and its branch.
  jq -cn '{type: "assistant", timestamp: "2026-11-29T10:05:00.000Z", gitBranch: "slice/demo/beta",
    message: {id: "m1", model: "claude-sonnet-5-5", usage: {input_tokens: 1000, output_tokens: 0,
      cache_creation_input_tokens: 0, cache_read_input_tokens: 0}}}' >"$transcript"
  jq -cn --arg path "$transcript" '{session: "s3", transcript: $path, branch: "slice/demo/beta", time: "2026-11-29T10:00:00Z"}' \
    >"$(store)/sessions.jsonl"
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  [ ! -e "$(store)/goals/demo" ]
  [ -f "$(store)/sessions.jsonl" ]
  [ "$(cat "$(store)/metrics/demo.toml")" = '[slices.alpha]
clone-ratio = 3
run-claude-sonnet-5-5-cache-read = 20000
run-claude-sonnet-5-5-cache-write-5m = 10000
run-claude-sonnet-5-5-input = 1010
run-claude-sonnet-5-5-output = 3000
run-count = 1
run-minutes = 1
run-turns = 2

[slices.beta]
clone-ratio = 5
run-claude-sonnet-5-5-input = 1000
run-count = 1
run-minutes = 0
run-turns = 1

[models.alpha]
maker = "claude-sonnet-5-5"

[models.beta]
slice_lead = "claude-sonnet-5-5"

[complete]
issues = ["https://example.invalid/issues/1", "https://example.invalid/issues/2"]' ]
}

@test "complete: with owner.decisions and keep = false, the dry run lists each owner answer and names the deleted metrics file" {
  a_finished_goal
  keep_nothing docs/decisions.md
  log_answer alpha second-opinion 1 F2 "owner: keep the name"
  local before
  before=$(fingerprint)
  complete_goal demo
  [ "$status" -eq 0 ]
  [ "$output" = "goal demo is complete. Keeps: nothing ([metrics] keep = false). GitHub issues to create (2): demo/alpha: second-opinion F1: a problem; demo/beta: informed-review F1: a problem. Deletes: goals/demo/ and metrics/demo.toml. Also removes what belongs to the goal: its clean worktrees, the local branches of its shipped slices, its drafts folders and its lines in the maker and session records. Owner decisions (1): alpha second-opinion F2: owner: keep the name. Owner: check that each owner decision is in docs/decisions.md, then confirm, then run it again with --confirm." ]
  [ "$(fingerprint)" = "$before" ]
}

@test "complete: with keep = false, --confirm deletes the metrics file too" {
  a_finished_goal
  keep_nothing
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  [ "$output" = "goal demo completed: 2 issues created (https://example.invalid/issues/1, https://example.invalid/issues/2), goals/demo/ and metrics/demo.toml deleted" ]
  [ ! -e "$(store)/goals/demo" ]
  [ ! -e "$(store)/metrics/demo.toml" ]
}

@test "complete: with keep = false, a failing gh still records the issues made" {
  a_finished_goal
  keep_nothing
  GH_FAIL_AT=2 complete_goal demo --confirm
  [ "$status" -eq 1 ]
  [ -d "$(store)/goals/demo" ]
  grep -q 'issues = \["https://example.invalid/issues/1"\]' "$(store)/metrics/demo.toml"
}

@test "complete: with keep = false, start refuses the name by the used mark that complete leaves" {
  a_finished_goal
  keep_nothing
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  [ -f "$(store)/used/demo" ]
  [ ! -s "$(store)/used/demo" ]
  rm -r "$(store)/receipts/metric"
  add_goal demo
  plan_ready alpha
  run --separate-stderr "$SHIPIT_BIN" start alpha --goal demo
  [ "$status" -eq 2 ]
  [ "$stderr" = 'shipit: goal "demo" is already used (used/demo): pick another goal name; if the remote branches are new, fetch first' ]
  rm "$(store)/used/demo"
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
  cp "$SHIPIT_SRC/tests/fixtures/goal.md" "$(store)/goals/demo/goal.v1.md"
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
  cp "$SHIPIT_SRC/tests/fixtures/goal.md" "$(store)/goals/demo/goal.v1.md"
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
  cp "$SHIPIT_SRC/tests/fixtures/goal.md" "$(store)/goals/demo/goal.v1.md"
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
  cp "$SHIPIT_SRC/tests/fixtures/goal.md" "$(store)/goals/demo/goal.v1.md"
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
  cat >"$(store)/goals/demo/goal.v1.md" <<'GOAL'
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
  [[ $output == *"Deletes: goals/demo/. Also removes what belongs to the goal: its clean worktrees, the local branches of its shipped slices, its drafts folders and its lines in the maker and session records. Folds: 2 coverage maps into .shipit/coverage/demo.toml. Owner: confirm"* ]]
  [ "$(fingerprint)" = "$before" ]
  [ -z "$(git status --porcelain)" ]
  GH_FAIL_AT=2 complete_goal demo --confirm
  [ "$status" -eq 1 ]
  [ "$stderr" = 'shipit: cannot create the issue "demo/beta: informed-review F1: a problem": gh issue create failed (exit 1): gh: something went wrong; issues created so far: https://example.invalid/issues/1; the coverage fold is staged in this working copy and nothing else was deleted: do not commit it before the rerun' ]
  [ "$(git status --porcelain)" = $'A  .shipit/coverage/demo.toml\nD  .shipit/coverage/demo/alpha.toml\nD  .shipit/coverage/demo/beta.toml' ]
  [ -d "$(store)/goals/demo" ]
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
  [ ! -e "$(store)/goals/demo" ]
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
  sed -e 's/The demo goal, in one paragraph\./The newer aim./' -e 's/The first item\./The first item, reworded./' "$(store)/goals/demo/goal.v1.md" >"$(store)/goals/demo/goal.v2.md"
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
  rm "$(store)/goals/demo/goal.v1.md"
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
  [ -d "$(store)/goals/demo" ]
  [ ! -e "$(store)/metrics/demo.toml" ]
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
  [ -d "$(store)/goals/demo" ]
  [ ! -e "$(store)/metrics/demo.toml" ]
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

@test "complete: a fix of an id open in two rounds is refused until a note names the receipt" {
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
  [ "$stderr" = "shipit: informed-review F1 is an open known issue at 2 receipts ($(printf '%040d' 1), $(printf '%040d' 2)): log the one fixed as a note, fixed: informed-review F1 at <key> by <w>: <where>" ]
  log_note alpha "fixed: informed-review F1 at $(printf '%040d' 1) by opus:high: fixed in the next commit"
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
  [ ! -e "$(store)/goals/demo" ]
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

# a_maker_record <session> <call> <goal> <agent>: the lines of one launch in the maker record.
a_maker_record() {
  local file
  file="$(git rev-parse --git-common-dir)/shipit-makers.jsonl"
  jq -cn --arg s "$1" --arg c "$2" --arg g "$3" --arg a "$4" '
    {event: "admitted", session: $s, call: $c, role: "maker", model: "sonnet", label: "x", goal: $g, owner_model: false, time: "2026-11-21T10:00:00Z"},
    {event: "start", session: $s, call: $c, branch: ("slice/" + $g + "/alpha")},
    {event: "launched", session: $s, call: $c, agent: $a},
    {event: "run", session: $s, call: $c, agent: $a}' >>"$file"
  jq -cn --arg s "$1" '{session: $s, transcript: "/nowhere", branch: null, time: "2026-11-21T10:00:00Z"}' >>"$(store)/sessions.jsonl"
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
  [[ $output == *"removed 4 lines of goal demo from "*"/shipit-makers.jsonl"* ]]
  [[ $output == *"removed 1 line of goal demo from "*"/sessions.jsonl"* ]]
  [[ $output != *"worktree-agent-bb22"* && $output != *"slice/w2"* ]]
  [ "$(git worktree list --porcelain | grep -c '^worktree ')" -eq 3 ]
  [ -z "$(git branch --list slice/demo/alpha)" ]
  [ -n "$(git branch --list slice/demo/beta)" ]
  [ -n "$(git branch --list slice/w2/alpha)" ]
  [ ! -e .shipit/td/demo ]
  [ -d .shipit/td/alpha ]
  [ -d .shipit/td/lead ]
  [ "$(jq -r .session "$(git rev-parse --git-common-dir)/shipit-makers.jsonl" | sort -u)" = s2 ]
  [ "$(jq -r .session "$(store)/sessions.jsonl")" = s2 ]
}

@test "complete: a session that also served another goal keeps its line" {
  a_finished_goal
  a_maker_record s1 c1 demo aa11
  a_maker_record s3 c3 demo cc33
  a_maker_record s3 c4 w2 dd44
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  [[ $output == *"removed 1 line of goal demo from "*"/sessions.jsonl"* ]]
  [ "$(jq -r .session "$(store)/sessions.jsonl" | sort -u)" = s3 ]
  [ "$(jq -r 'select(.event == "admitted") | .goal' "$(git rev-parse --git-common-dir)/shipit-makers.jsonl")" = w2 ]
}

@test "complete: a record file with nothing else in it is removed" {
  a_finished_goal
  a_maker_record s1 c1 demo aa11
  complete_goal demo --confirm
  [ "$status" -eq 0 ]
  [[ $output == *"removed "*"/shipit-makers.jsonl: no line of another goal was in it"* ]]
  [ ! -e "$(git rev-parse --git-common-dir)/shipit-makers.jsonl" ]
  [ ! -e "$(store)/sessions.jsonl" ]
}
