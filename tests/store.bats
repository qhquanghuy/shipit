#!/usr/bin/env bats

bats_require_minimum_version 1.5.0
load helpers
load slice-helpers

# draft_plan <file> [text]: a valid build plan for slice alpha of goal demo; [text] is its Goal part.
draft_plan() {
  {
    cat <<'PLAN'
## Form

```toml
kind = "build-plan"
outcome = "ready-for-review"
input = "slice alpha of goal demo"
```

## Goal
@TEXT@

## Architecture
One file.

PLAN
    files_part "$(git rev-parse HEAD)" docs/not-made.md
    cat <<'PLAN'

## Global constraints
none

## Done-when coverage
Alpha meets DW1.

```toml
DW1 = ["alpha works"]
```

## Steps
1. Make it.

## Review focus
none

## Needs from other slices
none

## Decisions for the owner
none
PLAN
  } >"$1"
  sed -i "s/^@TEXT@\$/${2-Alpha works.}/" "$1"
}

# put <args>: run shipit store put, stdout in $output, stderr in $stderr.
put() {
  run --separate-stderr "$SHIPIT_BIN" store put "$@"
}

@test "store put: a build plan lands where receipt and status read it, and its path is printed" {
  make_slice_repo
  S="$(user_folder)/goals/demo/slices/alpha"
  draft_plan plan.md
  put build-plan plan.md --goal demo --slice alpha
  [ "$status" -eq 0 ]
  [ "$output" = "stored $S/build-plan.md" ]
  cmp plan.md "$S/build-plan.md"
  run "$SHIPIT_BIN" receipt plan-review alpha --author opus:high --by fable:high --result approve
  [ "$status" -eq 0 ]
  st
  [[ $(the_line alpha) == "demo/alpha: build plan ready."* ]]
}

@test "store put: a build plan is replaced while the slice is not started" {
  make_slice_repo
  S="$(user_folder)/goals/demo/slices/alpha"
  draft_plan one.md One.
  draft_plan two.md Two.
  put build-plan one.md --goal demo --slice alpha
  [ "$status" -eq 0 ]
  put build-plan two.md --goal demo --slice alpha
  [ "$status" -eq 0 ]
  [ "$output" = "replaced $S/build-plan.md" ]
  grep -qx 'Two.' "$S/build-plan.md"
  ! grep -qx 'One.' "$S/build-plan.md"
}

@test "store put: after the start a build plan is never replaced" {
  make_slice_repo
  S="$(user_folder)/goals/demo/slices/alpha"
  plan_ready alpha
  run "$SHIPIT_BIN" start alpha
  [ "$status" -eq 0 ]
  cp "$S/build-plan.md" before.md
  draft_plan plan.md
  put build-plan plan.md --goal demo --slice alpha
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: $S/build-plan.md exists and the slice alpha is started: a changed build plan or plan review is then the lead's copy by hand (docs/store.md)" ]
  cmp before.md "$S/build-plan.md"
}

@test "store put: a review of a round lands at its place and is never replaced" {
  make_slice_repo
  S="$(user_folder)/goals/demo/slices/alpha"
  draft_informed_review ir.md
  put informed-review ir.md --goal demo --slice alpha --round 1
  [ "$status" -eq 0 ]
  [ "$output" = "stored $S/reviews/round-1/informed-review.md" ]
  cmp ir.md "$S/reviews/round-1/informed-review.md"
  put informed-review ir.md --goal demo --slice alpha --round 1
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: $S/reviews/round-1/informed-review.md exists; a store file is never replaced" ]
  put informed-review ir.md --goal demo --slice alpha
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: informed-review needs --round <n>" ]
  put informed-review ir.md --goal demo --slice alpha --round 0
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: --round 0: a number from 1 up, with no sign and no leading zero" ]
}

@test "store put: a draft that is not valid is refused with its problems, and nothing is written" {
  make_slice_repo
  S="$(user_folder)/goals/demo/slices/alpha"
  draft_plan bad.md ""
  put build-plan bad.md --goal demo --slice alpha
  [ "$status" -eq 1 ]
  [[ $stderr == "shipit: bad.md is not a valid build-plan:"* ]]
  [ ! -e "$S/build-plan.md" ]
}

@test "store put: a build plan read at a commit the repository does not have is refused" {
  make_slice_repo
  local gone=1111111111111111111111111111111111111111
  S="$(user_folder)/goals/demo/slices/alpha"
  draft_plan plan.md
  sed -i "s/^commit = .*/commit = \"$gone\"/" plan.md
  put build-plan plan.md --goal demo --slice alpha
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: plan.md: the build plan was read at $gone, which this repository does not have" ]
  [ ! -e "$S/build-plan.md" ]
}

# draft_roadmap <file> [goal]: the validate fixture's roadmap, wrapped as the roadmap kind's output,
# naming <goal> (default demo).
draft_roadmap() {
  {
    printf '## Form\n\n```toml\nkind = "roadmap"\noutcome = "ready-for-review"\ninput = "a goal"\n```\n\n'
    sed "s/^goal = \"demo\"/goal = \"${2-demo}\"/" "$SHIPIT_SRC/tests/fixtures/roadmap.md"
    printf '\n## Goal\nThe demo goal.\n\n## Shared contracts\n- none\n\n## Owner decisions\n- none\n\n## Risks\n- none\n'
  } >"$1"
}

@test "store put: anyone may put the next goal or roadmap version, and each put is recorded in the logbook" {
  make_slice_repo
  cp "$SHIPIT_SRC/tests/fixtures/goal.md" g.md
  put goal g.md --goal demo
  [ "$status" -eq 0 ]
  [ "$output" = "stored $(user_folder)/goals/demo/goal.v1.md" ]
  cmp g.md "$(user_folder)/goals/demo/goal.v1.md"
  put goal g.md --goal demo
  [ "$status" -eq 0 ]
  [ "$output" = "stored $(user_folder)/goals/demo/goal.v2.md" ]
  cmp g.md "$(user_folder)/goals/demo/goal.v2.md"
  draft_roadmap r.md
  put roadmap r.md --goal demo
  [ "$status" -eq 0 ]
  [ "$output" = "stored $(user_folder)/goals/demo/roadmap.v2.md" ]
  cmp r.md "$(user_folder)/goals/demo/roadmap.v2.md"
  run jq -c 'select(.event == "stored") | [.kind, .version, .hash, (.time | test("Z$")), (.tool | startswith("shipit "))]' "$(user_folder)/goals/demo/logbook.jsonl"
  [ "$status" -eq 0 ]
  h() { git hash-object --no-filters "$(user_folder)/goals/demo/$1"; }
  [ "$(sed -n 1p <<<"$output")" = "[\"goal\",1,\"$(h goal.v1.md)\",true,true]" ]
  [ "$(sed -n 2p <<<"$output")" = "[\"goal\",2,\"$(h goal.v2.md)\",true,true]" ]
  [ "$(sed -n 3p <<<"$output")" = "[\"roadmap\",2,\"$(h roadmap.v2.md)\",true,true]" ]
  [ "$(wc -l <<<"$output")" -eq 3 ]
}

@test "store put: a goal without done-when items, or a roadmap of another goal, is refused" {
  make_slice_repo
  printf 'x\n' >g.md
  put goal g.md --goal demo
  [ "$status" -eq 1 ]
  [ "$stderr" = $'shipit: g.md is not a valid goal:\n  goal: no numbered items under "## Done-when"' ]
  cp "$SHIPIT_SRC/tests/fixtures/goal.md" "$(user_folder)/goals/demo/goal.v1.md"
  draft_roadmap r.md other
  put roadmap r.md --goal demo
  [ "$status" -eq 1 ]
  [ "$stderr" = 'shipit: r.md names another goal than "demo": a roadmap is put under the goal it names' ]
  [ ! -e "$(user_folder)/goals/demo/roadmap.v2.md" ]
  [ ! -e "$(user_folder)/goals/demo/goal.v2.md" ]
  [ ! -e "$(user_folder)/goals/demo/logbook.jsonl" ]
}

@test "store put: a slice the roadmap does not name, or a proof step, is refused" {
  make_slice_repo
  draft_plan plan.md
  put build-plan plan.md --goal demo --slice nonesuch
  [ "$status" -eq 2 ]
  [ "$stderr" = 'shipit: no slice named "nonesuch" in the roadmap of goal "demo"' ]
  put build-plan plan.md --goal demo --slice proof
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: proof is a proof step: it has no build plan or reviews" ]
}

@test "store put: a link on the way into the store is refused, and nothing is written through it" {
  make_slice_repo
  mkdir "$BATS_TEST_TMPDIR/elsewhere"
  ln -s "$BATS_TEST_TMPDIR/elsewhere" "$(user_folder)/goals/demo/slices"
  draft_plan plan.md
  put build-plan plan.md --goal demo --slice alpha
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: $(user_folder)/goals/demo/slices is a symbolic link; the store holds no links" ]
  [ -z "$(ls -A "$BATS_TEST_TMPDIR/elsewhere")" ]
}

# draft_plan_review <file>: a valid plan review of the build plan of slice alpha.
draft_plan_review() {
  cat >"$1" <<'REVIEW'
## Form

```toml
kind = "plan-review"
outcome = "approve"
input = "the build plan of slice alpha of goal demo"
```

## Summary
It holds.

## Done-when
- [covered] DW1: slice alpha

## Findings
- nitpick: a name

## Verified
- none

## Inferred
- none

## Unverifiable
- none
REVIEW
}

# draft_informed_review <file>: a valid informed review of slice alpha.
draft_informed_review() {
  cat >"$1" <<'REVIEW'
## Form

```toml
kind = "informed-review"
outcome = "approve"
input = "the change, the goal, the build plan and the reader's explanation"
```

## Summary
It holds.

## Teach-back
- [matches] a.txt: adds a line

## Reading path
- none

## Other files
- none

## Look here
- a.txt:1: the only line

## Simple code
- Easy to review.

## Correctness
- none found: one case

## Security
- none found: no input

## Performance
- none found: no loop

## Findings
- nitpick: a name

## Verified
- none

## Inferred
- none

## Unverifiable
- none
REVIEW
}

# show <args>: run shipit store show, stdout in $output, stderr in $stderr.
show() {
  run --separate-stderr "$SHIPIT_BIN" store show "$@"
}

# shown_equals <folder> <file> <args>: shipit store show <args> run in <folder> prints <file> byte
# for byte, and nothing on stderr.
shown_equals() {
  local folder=$1 file=$2
  shift 2
  (cd "$folder" && "$SHIPIT_BIN" store show "$@" >"$BATS_TEST_TMPDIR/got" 2>"$BATS_TEST_TMPDIR/err")
  cmp "$file" "$BATS_TEST_TMPDIR/got"
  [ ! -s "$BATS_TEST_TMPDIR/err" ]
}

# store_with_files: the goal demo, slice alpha: a build plan, a plan review and a round 1 informed
# review put with store put, two versions of the goal and of the roadmap, and a worktree of
# slice/demo/alpha at .shipit/wt/alpha.
store_with_files() {
  local dir
  make_slice_repo
  dir="$(user_folder)/goals/demo"
  draft_plan plan.md
  draft_plan_review pr.md
  draft_informed_review ir.md
  put build-plan plan.md --goal demo --slice alpha
  [ "$status" -eq 0 ]
  put plan-review pr.md --goal demo --slice alpha
  [ "$status" -eq 0 ]
  put informed-review ir.md --goal demo --slice alpha --round 1
  [ "$status" -eq 0 ]
  printf 'goal one\n' >"$dir/goal.v1.md"
  printf 'goal two\n' >"$dir/goal.v2.md"
  cp "$dir/roadmap.v1.md" "$dir/roadmap.v2.md"
  printf '\nversion two\n' >>"$dir/roadmap.v2.md"
  git branch slice/demo/alpha
  git worktree add -q .shipit/wt/alpha slice/demo/alpha
}

@test "store show: prints each kind from any working copy, byte for byte" {
  store_with_files
  local dir
  dir="$(user_folder)/goals/demo"
  for folder in . .shipit/wt/alpha; do
    shown_equals "$folder" plan.md build-plan --goal demo --slice alpha
    shown_equals "$folder" pr.md plan-review --goal demo --slice alpha
    shown_equals "$folder" ir.md informed-review --goal demo --slice alpha --round 1
    shown_equals "$folder" "$dir/goal.v2.md" goal --goal demo
    shown_equals "$folder" "$dir/roadmap.v2.md" roadmap --goal demo
  done
}

@test "store show: a missing file, a link or a wrong flag is refused" {
  store_with_files
  local before
  before=$(find "$(store)" "$(user_folder)" | sort)
  show build-plan --goal demo --slice beta
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: $(user_folder)/goals/demo/slices/beta/build-plan.md is not in the store" ]
  show informed-review --goal demo --slice alpha --round 2
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: $(user_folder)/goals/demo/slices/alpha/reviews/round-2/informed-review.md is not in the store" ]
  show goal --goal demo --slice alpha
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: goal takes no --slice or --round" ]
  show roadmap --goal demo --round 1
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: roadmap takes no --slice or --round" ]
  show nope --goal demo
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: shipit store show takes coverage-map, goal, roadmap, build-plan, plan-review, informed-review, second-opinion or review, not nope" ]
  show informed-review --goal demo --slice alpha
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: informed-review needs --round <n>" ]
  [ "$(find "$(store)" "$(user_folder)" | sort)" = "$before" ]
  mkdir -p "$BATS_TEST_TMPDIR/elsewhere/alpha"
  cp plan.md "$BATS_TEST_TMPDIR/elsewhere/alpha/build-plan.md"
  mv "$(user_folder)/goals/demo/slices" "$BATS_TEST_TMPDIR/kept"
  ln -s "$BATS_TEST_TMPDIR/elsewhere" "$(user_folder)/goals/demo/slices"
  show build-plan --goal demo --slice alpha
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: $(user_folder)/goals/demo/slices is a symbolic link; the store holds no links" ]
  [ -z "$output" ]
  rm "$(user_folder)/goals/demo/slices"
  mv "$BATS_TEST_TMPDIR/kept" "$(user_folder)/goals/demo/slices"
  mv "$(user_folder)/goals/demo/slices/alpha/build-plan.md" "$BATS_TEST_TMPDIR/plan-kept.md"
  ln -s "$BATS_TEST_TMPDIR/plan-kept.md" "$(user_folder)/goals/demo/slices/alpha/build-plan.md"
  show build-plan --goal demo --slice alpha
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: $(user_folder)/goals/demo/slices/alpha/build-plan.md is a symbolic link; the store holds no links" ]
  [ -z "$output" ]
  rm "$(user_folder)/goals/demo/slices/alpha/build-plan.md"
  mv "$BATS_TEST_TMPDIR/plan-kept.md" "$(user_folder)/goals/demo/slices/alpha/build-plan.md"
  mkdir -p .shipit
  ln -s "$BATS_TEST_TMPDIR/elsewhere" .shipit/td
  show build-plan --goal demo --slice alpha --copy
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: $PWD/.shipit/td is a symbolic link; the drafts folder holds no links" ]
  [ ! -e "$BATS_TEST_TMPDIR/elsewhere/alpha/store" ]
}

@test "store show: a copy lands in the drafts folder, ignored by git" {
  store_with_files
  local repo wt dir
  repo=$PWD
  dir="$(user_folder)/goals/demo"
  wt=$(git -C .shipit/wt/alpha rev-parse --show-toplevel)
  cd "$wt"
  mkdir -p .shipit/td/alpha
  printf '*\n' >.shipit/td/alpha/.gitignore
  printf 'my edit\n' >.shipit/td/alpha/build-plan.md
  show build-plan --goal demo --slice alpha --copy
  [ "$status" -eq 0 ]
  [ "$output" = "copied $wt/.shipit/td/alpha/store/build-plan.md" ]
  cmp "$repo/plan.md" .shipit/td/alpha/store/build-plan.md
  [ "$(cat .shipit/td/alpha/store/.gitignore)" = '*' ]
  [ "$(LC_ALL=C ls -A .shipit/td/alpha/store)" = $'.gitignore\nbuild-plan.md' ]
  [ "$(cat .shipit/td/alpha/build-plan.md)" = "my edit" ]
  [ -z "$(git status --porcelain)" ]
  draft_plan "$repo/two.md" Two.
  cp "$repo/two.md" "$dir/slices/alpha/build-plan.md"
  show build-plan --goal demo --slice alpha --copy
  [ "$status" -eq 0 ]
  cmp "$repo/two.md" .shipit/td/alpha/store/build-plan.md
  [ "$(LC_ALL=C ls -A .shipit/td/alpha/store)" = $'.gitignore\nbuild-plan.md' ]
  show roadmap --goal demo --copy
  [ "$status" -eq 0 ]
  [ "$output" = "copied $wt/.shipit/td/demo/store/roadmap.v2.md" ]
  cmp "$dir/roadmap.v2.md" .shipit/td/demo/store/roadmap.v2.md
  [ "$(cat .shipit/td/demo/.gitignore)" = '*' ]
  show goal --goal demo --copy
  [ "$status" -eq 0 ]
  [ "$output" = "copied $wt/.shipit/td/demo/store/goal.v2.md" ]
  cmp "$dir/goal.v2.md" .shipit/td/demo/store/goal.v2.md
  show informed-review --goal demo --slice alpha --round 1 --copy
  [ "$status" -eq 0 ]
  [ "$output" = "copied $wt/.shipit/td/alpha/store/round-1-informed-review.md" ]
  cmp "$repo/ir.md" .shipit/td/alpha/store/round-1-informed-review.md
  [ "$(cat .shipit/td/alpha/build-plan.md)" = "my edit" ]
  [ -z "$(git status --porcelain)" ]
}

@test "store put: the roadmap skill hands over shipit store put after the owner approves" {
  skill="$SHIPIT_SRC/skills/shipit-roadmap/SKILL.md"
  grep -qF '`shipit store put roadmap <draft> --goal <goal>`' "$skill"
  grep -qF '`shipit store put goal <draft> --goal <goal>`' "$skill"
  grep -qF 'approves it in chat' "$skill"
}

@test "skills: a new roadmap version is a copy of the newest, changed only where decided, and reviewed as a diff" {
  skill="$SHIPIT_SRC/skills/shipit-roadmap/SKILL.md"
  grep -qF 'starts as a copy of the newest stored one' "$skill"
  grep -qF 'changes only what was decided' "$skill"
  grep -qF '`git diff --no-index <copy> <draft>`' "$skill"
}

@test "store: the goal, its roadmap, build plans, reviews, plan-review receipts and logbook are written to the user folder and read from there" {
  local repo dir key
  repo=$(make_repo)
  cd "$repo"
  write_setup "$(fixture_with 'gate.check=[]')"
  dir="$(user_folder)/goals/demo"
  cp "$SHIPIT_SRC/tests/fixtures/goal.md" g.md
  put goal g.md --goal demo
  [ "$status" -eq 0 ]
  [ "$output" = "stored $dir/goal.v1.md" ]
  draft_roadmap r.md
  put roadmap r.md --goal demo
  [ "$status" -eq 0 ]
  [ "$output" = "stored $dir/roadmap.v1.md" ]
  draft_plan plan.md
  draft_plan_review pr.md
  draft_informed_review ir.md
  put build-plan plan.md --goal demo --slice alpha
  [ "$output" = "stored $dir/slices/alpha/build-plan.md" ]
  put plan-review pr.md --goal demo --slice alpha
  [ "$output" = "stored $dir/slices/alpha/plan-review.md" ]
  put informed-review ir.md --goal demo --slice alpha --round 1
  [ "$output" = "stored $dir/slices/alpha/reviews/round-1/informed-review.md" ]
  run "$SHIPIT_BIN" receipt plan-review alpha --goal demo --author opus:high --by fable:high --result approve
  [ "$status" -eq 0 ]
  key=$(git hash-object --no-filters "$dir/slices/alpha/build-plan.md")
  [ -f "$(user_folder)/receipts/plan-review/$key.json" ]
  [ "$(jq -r .event "$dir/logbook.jsonl" | paste -sd' ')" = "stored stored receipt" ]
  shown_equals . plan.md build-plan --goal demo --slice alpha
  [ ! -e "$(store)/goals" ]
  [ ! -e "$(store)/receipts/plan-review" ]
}

@test "store: a write in the user folder that fails names the settings line for Claude's sandbox" {
  local repo
  repo=$(make_repo)
  cd "$repo"
  write_setup "$(fixture_with 'gate.check=[]')"
  printf 'a file\n' >"$BATS_TEST_TMPDIR/blocked"
  cp "$SHIPIT_SRC/tests/fixtures/goal.md" g.md
  XDG_DATA_HOME="$BATS_TEST_TMPDIR/blocked" put goal g.md --goal demo
  [ "$status" -eq 2 ]
  [[ $stderr == *". If Claude's sandbox refused it, add this to ~/.claude/settings.json: \"sandbox\": {\"filesystem\": {\"allowWrite\": [\"$BATS_TEST_TMPDIR/blocked/shipit\"]}}" ]]
}

@test "store: a goal name that one repository uses is refused in another, naming it, also once completed" {
  local a b before
  a=$(make_repo)
  b=$(make_repo)
  a=$(cd "$a" && pwd -P)
  b=$(cd "$b" && pwd -P)
  cp "$SHIPIT_SRC/tests/fixtures/goal.md" "$BATS_TEST_TMPDIR/g.md"
  cd "$a"
  put goal "$BATS_TEST_TMPDIR/g.md" --goal demo
  [ "$status" -eq 0 ]
  [ "$(cat "$(user_folder)/goals/demo/repos.toml")" = "[[repo]]
name = \"$(basename "$a")\"
path = \"$a\"" ]
  put goal "$BATS_TEST_TMPDIR/g.md" --goal demo
  [ "$output" = "stored $(user_folder)/goals/demo/goal.v2.md" ]
  cd "$b"
  before=$(find "$(user_folder)" -type f | sort | xargs md5sum)
  put goal "$BATS_TEST_TMPDIR/g.md" --goal demo
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: goal \"demo\" is already used ($a): pick another goal name" ]
  [ "$(find "$(user_folder)" -type f | sort | xargs md5sum)" = "$before" ]
  mkdir -p "$(user_folder)/metrics"
  printf '[complete]\nissues = []\nrepo = "%s"\n' "$a" >"$(user_folder)/metrics/done.toml"
  put goal "$BATS_TEST_TMPDIR/g.md" --goal done
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: goal \"done\" is already used ($a): pick another goal name" ]
  printf '[complete]\nissues = []\n' >"$(user_folder)/metrics/bare.toml"
  put goal "$BATS_TEST_TMPDIR/g.md" --goal bare
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: goal \"bare\" is already used ($(user_folder)/metrics/bare.toml): pick another goal name" ]
  mkdir -p "$b/.git/shipit/metrics"
  printf '[complete]\nissues = []\n' >"$b/.git/shipit/metrics/old.toml"
  put goal "$BATS_TEST_TMPDIR/g.md" --goal old
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: goal \"old\" is already used ($b): pick another goal name" ]
  cd "$a"
  put goal "$BATS_TEST_TMPDIR/g.md" --goal old
  [ "$status" -eq 0 ]
}

@test "store repo: a repository without the branches of the started slices is refused, and the moved one is set" {
  make_slice_repo
  plan_ready alpha
  "$SHIPIT_BIN" start alpha >/dev/null
  ship_entry beta
  local a a2 c before
  st
  before=$(the_line alpha)
  a=$(pwd -P)
  a2="$a-moved"
  cd "$BATS_TEST_TMPDIR"
  mv "$a" "$a2"
  c=$(make_repo)
  c=$(cd "$c" && pwd -P)
  run --separate-stderr "$SHIPIT_BIN" store repo "$c" --goal demo
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: $c has no branch of the started slices of goal demo (slice/demo/alpha): name the repository that holds them" ]
  run --separate-stderr "$SHIPIT_BIN" store repo "$a2" --goal demo
  [ "$status" -eq 0 ]
  [ "$output" = "goal demo: repository $(basename "$a2") at $a2" ]
  printf 'x\n' >"$BATS_TEST_TMPDIR/afile"
  run --separate-stderr "$SHIPIT_BIN" store repo "$BATS_TEST_TMPDIR/afile" --goal demo
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: $BATS_TEST_TMPDIR/afile is not a git repository" ]
  run --separate-stderr "$SHIPIT_BIN" store repo "$a2" --goal nope
  [ "$status" -eq 2 ]
  [ "$stderr" = 'shipit: no goal named "nope" in the store' ]
  cd "$a2"
  st
  [ "$(the_line alpha)" = "$before" ]
}

@test "a goal still in .git/shipit/goals stops every goal command there with one message, and the steps of docs/upgrade.md move it so that work goes on" {
  suite_repo
  add_goal old
  cp "$SHIPIT_SRC/tests/fixtures/goal.md" "$(user_folder)/goals/old/goal.v1.md"
  plan_ready alpha old
  "$SHIPIT_BIN" start alpha --goal old >/dev/null
  ship_entry beta old
  local a wt msg before_a before_b block
  a=$(pwd -P)
  wt="$a/.shipit/wt/old/alpha"
  (cd "$wt" && commit_map old alpha 'DW1 = ["one"]')
  st --all
  [ "$status" -eq 0 ]
  before_a=$(the_line alpha old)
  # A shipped slice has no line; the proof step waits for gamma alone.
  before_b=$(the_line proof old)
  [[ $before_b == *"wait for gamma to ship"* ]]
  # The 0.3.0 layout: the goal and its plan-review receipts under .git/shipit, no repos.toml.
  mkdir -p "$(store)/goals" "$(store)/receipts/plan-review"
  mv "$(user_folder)/goals/old" "$(store)/goals/old"
  rm "$(store)/goals/old/repos.toml"
  mv "$(user_folder)"/receipts/plan-review/*.json "$(store)/receipts/plan-review/"
  sed 's/^goal = "demo"/goal = "old"/' "$SHIPIT_SRC/tests/fixtures/roadmap.md" >"$BATS_TEST_TMPDIR/roadmap.md"
  cp "$SHIPIT_SRC/tests/fixtures/build-plan.md" "$BATS_TEST_TMPDIR/plan.md"
  msg="shipit: $(store)/goals still holds goals that ShipIt no longer reads there (old): move them to the user folder by the steps of docs/upgrade.md, \"The goals move to the user folder\""
  local cmd
  for cmd in "status" \
    "start gamma --goal old" \
    "log alpha note --text x --goal old" \
    "wait alpha --goal old" \
    "receipt plan-review gamma --goal old --author opus:high --by fable:high --result approve" \
    "store show goal --goal old" \
    "store put build-plan $BATS_TEST_TMPDIR/plan.md --goal old --slice gamma" \
    "complete old" \
    "validate roadmap $BATS_TEST_TMPDIR/roadmap.md --goal old"; do
    # shellcheck disable=SC2086 # each command is split into its words on purpose
    run --separate-stderr "$SHIPIT_BIN" $cmd
    [ "$status" -eq 2 ] || { echo "$cmd: exit $status: $stderr"; return 1; }
    [ "$stderr" = "$msg" ] || { echo "$cmd: $stderr"; return 1; }
  done
  cd "$wt"
  run --separate-stderr "$SHIPIT_BIN" check
  [ "$status" -eq 1 ]
  [[ "$output$stderr" == *"check failed (exit 2): $SHIPIT_BIN coverage -- bash fake-suite"* ]]
  [[ "$output$stderr" == *"$msg"* ]]
  # The commands of the upgrade section, its placeholders filled in.
  block=$(awk '/^### The goals move to the user folder/ { on = 1; next }
    on && /^##/ { exit }
    on && /^ *```sh$/ { code = 1; next }
    on && code && /^ *```$/ { exit }
    on && code { sub(/^ +/, ""); print }' "$SHIPIT_SRC/docs/upgrade.md")
  [ -n "$block" ]
  block=${block//<user folder>/$(user_folder)}
  block=${block//<repository>/$a}
  block=${block//<goal>/old}
  block=${block//shipit store/$SHIPIT_BIN store}
  cd "$BATS_TEST_TMPDIR"
  bash -euc "$block"
  cd "$a"
  st --all
  [ "$status" -eq 0 ]
  [ "$(the_line alpha old)" = "$before_a" ]
  [ "$(the_line proof old)" = "$before_b" ]
}

@test "store: a goal with no repository recorded is not taken by a goal put of another repository" {
  make_slice_repo
  cp "$SHIPIT_SRC/tests/fixtures/goal.md" "$(user_folder)/goals/demo/goal.v1.md"
  plan_ready alpha
  "$SHIPIT_BIN" start alpha >/dev/null
  rm "$(user_folder)/goals/demo/repos.toml"
  cd "$(make_repo)"
  run --separate-stderr "$SHIPIT_BIN" store put goal "$SHIPIT_SRC/tests/fixtures/goal.md" --goal demo
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: demo: no repository recorded; shipit store repo <path> --goal demo" ]
  [ ! -e "$(user_folder)/goals/demo/repos.toml" ]
  [ ! -e "$(user_folder)/goals/demo/goal.v2.md" ]
}

@test "store put: a goal over several repositories records each one, and a later version keeps them" {
  local b c other dir want
  b=$(cd "$(make_repo)" && pwd -P)
  c=$(cd "$(make_repo)" && pwd -P)
  other=$(cd "$(make_repo)" && pwd -P)
  git -C "$b" worktree add -q -b side "$BATS_TEST_TMPDIR/linked"
  cp "$SHIPIT_SRC/tests/fixtures/goal.md" "$BATS_TEST_TMPDIR/g.md"
  dir="$(user_folder)/goals/demo"
  cd "$b"
  put goal "$BATS_TEST_TMPDIR/g.md" --goal demo --repo "backend=$BATS_TEST_TMPDIR/linked" --repo "front-end=../$(basename "$c")"
  [ "$status" -eq 0 ]
  [ "$output" = "stored $dir/goal.v1.md" ]
  want="[[repo]]
name = \"backend\"
path = \"$b\"

[[repo]]
name = \"front-end\"
path = \"$c\""
  [ "$(cat "$dir/repos.toml")" = "$want" ]
  cd "$c"
  put goal "$BATS_TEST_TMPDIR/g.md" --goal demo
  [ "$output" = "stored $dir/goal.v2.md" ]
  [ "$(cat "$dir/repos.toml")" = "$want" ]
  cd "$other"
  put goal "$BATS_TEST_TMPDIR/g.md" --goal demo
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: goal \"demo\" is already used ($b): pick another goal name" ]
}

@test "store put: a list of repositories that cannot work is refused, and nothing is written" {
  local a b c g usage before
  a=$(cd "$(make_repo)" && pwd -P)
  b=$(cd "$(make_repo)" && pwd -P)
  c=$(cd "$(make_repo)" && pwd -P)
  g="$BATS_TEST_TMPDIR/g.md"
  cp "$SHIPIT_SRC/tests/fixtures/goal.md" "$g"
  ln -s "$a" "$BATS_TEST_TMPDIR/link"
  cd "$a"
  usage=$("$SHIPIT_BIN" help store | head -n 1)
  [[ $usage == *"--repo <name>=<path>"* ]]
  [[ $usage == *"store repo [<name>=]<path>"* ]]
  mkdir -p "$(user_folder)"
  before=$(find "$(user_folder)" | sort)
  # refused <message> <put args>...
  refused() {
    local want=$1
    shift
    put "$@" --goal demo
    [ "$status" -eq 2 ] || { echo "$*: exit $status: $stderr"; return 1; }
    [ "$stderr" = "shipit: $want" ] || { echo "$*: $stderr"; return 1; }
    [ "$(find "$(user_folder)" | sort)" = "$before" ]
  }
  refused "--repo is only for store put goal; $usage" roadmap "$g" --repo "a=$a" --repo "b=$b"
  refused "--repo 'my repo=$b' is not <name>=<path>, the name in letters, digits, \"-\", \"_\" and \".\"; $usage" goal "$g" --repo "my repo=$b" --repo "a=$a"
  refused "--repo a given twice; $usage" goal "$g" --repo "a=$a" --repo "a=$b"
  refused "--repo names each repository of a goal over several: give two or more, or none for a goal in one repository" goal "$g" --repo "a=$a"
  refused "$g is not a git repository" goal "$g" --repo "a=$a" --repo "b=$g"
  refused "a and b are one repository ($a): a goal names a repository once" goal "$g" --repo "a=$a" --repo "b=$BATS_TEST_TMPDIR/link"
  refused "this repository ($a) is not in the --repo list: store the goal from one of its repositories" goal "$g" --repo "b=$b" --repo "c=$c"
  mkdir -p "$b/.git/shipit/metrics"
  printf '[complete]\nissues = []\n' >"$b/.git/shipit/metrics/demo.toml"
  refused "goal \"demo\" is already used ($b): pick another goal name" goal "$g" --repo "a=$a" --repo "b=$b"
}

@test "store put: once a slice has started, a repository is only added after the others" {
  local a b c g dir two three
  a=$(cd "$(make_repo)" && pwd -P)
  b=$(cd "$(make_repo)" && pwd -P)
  c=$(cd "$(make_repo)" && pwd -P)
  g="$BATS_TEST_TMPDIR/g.md"
  cp "$SHIPIT_SRC/tests/fixtures/goal.md" "$g"
  dir="$(user_folder)/goals/demo"
  cd "$a"
  put goal "$g" --goal demo
  [ "$status" -eq 0 ]
  put goal "$g" --goal demo --repo "backend=$a" --repo "frontend=$b"
  [ "$status" -eq 0 ]
  logged_start alpha
  two=$(cat "$dir/repos.toml")
  put goal "$g" --goal demo --repo "backend=$a" --repo "frontend=$b" --repo "docs=$c"
  [ "$status" -eq 0 ]
  [ "$output" = "stored $dir/goal.v3.md" ]
  three=$(cat "$dir/repos.toml")
  [[ $three == "$two"$'\n'*'name = "docs"'* ]]
  put goal "$g" --goal demo --repo "backend=$a" --repo "web=$b" --repo "docs=$c"
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: goal \"demo\" has started slices: its repositories stay as they are and new ones go at the end; give --repo <name>=<path> for each of these first, in this order: backend=$a, frontend=$b, docs=$c; shipit store repo sets the path of one that moved" ]
  [ ! -e "$dir/goal.v4.md" ]
  [ "$(cat "$dir/repos.toml")" = "$three" ]
}

@test "store repo: a repos.toml that cannot be read is replaced as in 0.3.2, and a copy is kept" {
  make_slice_repo
  local a file old
  a=$(pwd -P)
  file="$(user_folder)/goals/demo/repos.toml"
  old="$BATS_TEST_TMPDIR/old-repos.toml"
  printf 'not toml [\n' >"$file"
  cp "$file" "$old"
  st
  [ "$status" -eq 0 ]
  grep -qxF "demo: no repository recorded; shipit store repo <path> --goal demo" <<<"$output"
  put goal "$SHIPIT_SRC/tests/fixtures/goal.md" --goal demo
  [ "$status" -eq 2 ]
  [[ $stderr == "shipit: $file cannot be read: "* ]]
  # One entry of a list that cannot be read cannot be changed.
  run --separate-stderr "$SHIPIT_BIN" store repo "backend=$a" --goal demo
  [ "$status" -eq 2 ]
  cmp "$file" "$old"
  [ ! -e "$file.bak" ]
  run --separate-stderr "$SHIPIT_BIN" store repo "$a" --goal demo
  [ "$status" -eq 0 ]
  [ "$output" = "goal demo: repository $(basename "$a") at $a
kept the old file at $file.bak" ]
  cmp "$file.bak" "$old"
  [ "$(cat "$file")" = "[[repo]]
name = \"$(basename "$a")\"
path = \"$a\"" ]
}

@test "store repo: a goal set to one repository runs no slice while its roadmap names a repository" {
  make_slice_repo
  local a dir line before
  a=$(pwd -P)
  dir="$(user_folder)/goals/demo"
  line="demo: its roadmap names the repository of a slice, and $dir/repos.toml lists one repository: put the list of several back there, or store a roadmap without the key repo (docs/store.md, Store repo)"
  cp "$SHIPIT_SRC/tests/fixtures/goal.md" "$dir/goal.v1.md"
  plan_ready alpha
  sed -i '/^name = "beta"$/a repo = "frontend"' "$dir/roadmap.v1.md"
  printf 'not toml [\n' >"$dir/repos.toml"
  run --separate-stderr "$SHIPIT_BIN" store repo "$a" --goal demo
  [ "$status" -eq 0 ]
  before=$(cat "$dir/logbook.jsonl")
  run --separate-stderr "$SHIPIT_BIN" start alpha --goal demo
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: $line" ]
  [ "$(cat "$dir/logbook.jsonl")" = "$before" ]
  [ ! -e .shipit/wt/demo/alpha ]
  [ -z "$(git branch --list 'slice/*')" ]
  git branch slice/demo/alpha
  st
  [ "$status" -eq 0 ]
  [ "$(grep -cxF "$line" <<<"$output")" -eq 1 ]
  [ "$(grep -cE 'demo/(alpha|beta|gamma|proof)|unknown goal' <<<"$output")" -eq 0 ]
  grep -qF 'started: 1 of' <<<"$output"
  draft_roadmap r.md
  put roadmap r.md --goal demo
  [ "$status" -eq 0 ]
  st
  [ "$status" -eq 0 ]
  the_line alpha
}

@test "store repo: in a goal over several repositories one entry changes and every other stays" {
  local a b moved other dir road want
  make_slice_repo
  a=$(pwd -P)
  b=$(cd "$(make_repo)" && pwd -P)
  other=$(cd "$(make_repo)" && pwd -P)
  dir="$(user_folder)/goals/demo"
  road="$dir/roadmap.v1.md"
  sed -i -e '/^name = "alpha"$/a repo = "backend"' -e '/^name = "beta"$/a repo = "frontend"' "$road"
  printf '[[repo]]\nname = "backend"\npath = "%s"\n\n[[repo]]\nname = "frontend"\npath = "%s"\n' "$a" "$b" >"$dir/repos.toml"
  # gamma names no repository, as in a goal that grew after its start: its branch is in the first.
  logged_start alpha
  logged_start beta
  logged_start gamma
  git branch slice/demo/alpha
  git branch slice/demo/gamma
  git -C "$b" branch slice/demo/beta
  moved="$a-moved"
  cd "$BATS_TEST_TMPDIR"
  mv "$a" "$moved"
  run --separate-stderr "$SHIPIT_BIN" store repo "backend=$moved" --goal demo
  [ "$status" -eq 0 ]
  [ "$output" = "goal demo: repository backend at $moved" ]
  want="[[repo]]
name = \"backend\"
path = \"$moved\"

[[repo]]
name = \"frontend\"
path = \"$b\""
  [ "$(cat "$dir/repos.toml")" = "$want" ]
  # refused <exit> <argument> <message>
  refused() {
    run --separate-stderr "$SHIPIT_BIN" store repo "$2" --goal demo
    [ "$status" -eq "$1" ] || { echo "$2: exit $status: $stderr"; return 1; }
    [ "$stderr" = "shipit: $3" ] || { echo "$2: $stderr"; return 1; }
    [ "$(cat "$dir/repos.toml")" = "$want" ]
  }
  local form='goal "demo" is over several repositories (backend, frontend): shipit store repo <name>=<path> --goal demo'
  refused 2 "$moved" "$form"
  refused 2 "docs=$moved" "$form"
  refused 1 "backend=$other" "$other has no branch of the started slices of goal demo (slice/demo/alpha, slice/demo/gamma): name the repository that holds them"
  refused 2 "backend=$b" "backend and frontend are one repository ($b): a goal names a repository once"
}
