#!/usr/bin/env bats

bats_require_minimum_version 1.5.0
load helpers
load slice-helpers

# red_repo: a repo whose only check is the coverage line over the committed script suite, on the
# new branch slice/demo/beta. The suite fails the build when build.txt holds "broken"; else for the
# n-th line of tests.txt it prints "ok <n> <name>" when done.txt holds the line, "not ok <n> <name>"
# when not, and exits 1 when any is not ok. A line "@<word>" names the test "<word> built", a name
# no file writes. Main holds the test "keeps the old".
red_repo() {
  make_slice_repo "gate.check=[\"$SHIPIT_BIN coverage -- bash suite\"]"
  cat >suite <<'SUITE'
if grep -qx broken build.txt 2>/dev/null; then
  echo "error: the build failed"
  exit 101
fi
n=0
failed=0
while IFS= read -r line; do
  n=$((n + 1))
  name=$line
  [[ $line == @* ]] && name="${line#@} built"
  if grep -qxF -- "$line" done.txt; then
    echo "ok $n $name"
  else
    echo "not ok $n $name"
    failed=1
  fi
done <tests.txt
exit "$failed"
SUITE
  printf 'keeps the old\n' >tests.txt
  printf 'keeps the old\n' >done.txt
  git add suite tests.txt done.txt
  git commit -q -m "a suite"
  git checkout -q -b slice/demo/beta
}

# step <message> <file=line>...: one commit that appends each line to its file.
step() {
  local message=$1 edit
  shift
  for edit in "$@"; do
    printf '%s\n' "${edit#*=}" >>"${edit%%=*}"
    git add "${edit%%=*}"
  done
  git commit -q -m "$message"
}

run_check() {
  run --separate-stderr "$SHIPIT_BIN" check "$@"
}

@test "red-green: a test committed together with its code gives no receipt and names the test and the item" {
  red_repo
  step "test and code" "tests.txt=sums two numbers" "done.txt=sums two numbers"
  local short
  short=$(git rev-parse --short HEAD)
  commit_map demo beta 'DW2 = ["sums two numbers"]'
  run_check
  [ "$status" -eq 1 ]
  [[ $stderr == *"shipit: red-green: demo:DW2: sums two numbers passed at $short, the commit that added it; commit the test failing before its code"* ]]
  [ ! -e "$(store)/receipts/check" ]
}

@test "red-green: a test whose first commit does not build gives no receipt" {
  red_repo
  step "the test" "tests.txt=sums two numbers" "build.txt=broken"
  local short
  short=$(git rev-parse --short HEAD)
  : >build.txt
  git add build.txt
  step "the code" "done.txt=sums two numbers"
  commit_map demo beta 'DW2 = ["sums two numbers"]'
  run_check
  [ "$status" -eq 1 ]
  [[ $stderr == *"sums two numbers did not fail at $short, the commit that added it (a build error is not red)"* ]]
  [ ! -e "$(store)/receipts/check" ]
}

@test "red-green: a test committed failing, then its code, gives a receipt and leaves no copy behind" {
  red_repo
  local common short
  common=$(git rev-parse --path-format=absolute --git-common-dir)
  mkdir -p "$common/shipit-red/0000000-1/target"
  step "the test" "tests.txt=sums two numbers"
  short=$(git rev-parse --short HEAD)
  step "the code" "done.txt=sums two numbers"
  commit_map demo beta 'DW2 = ["sums two numbers"]'
  run_check
  [ "$status" -eq 0 ]
  [[ $output == *"red-green: running the tests at $short, the commit that added: sums two numbers"* ]]
  [[ $output == *"red-green demo/beta: 1 of 1 named tests failed at the commit that added them; 0 older than the slice"* ]]
  [ -d "$(store)/receipts/check" ]
  [ ! -e "$common/shipit-red" ]
}

@test "red-green: a passed red run is reused by the next check, whatever commit comes after it" {
  red_repo
  local short
  step "the test" "tests.txt=sums two numbers"
  short=$(git rev-parse --short HEAD)
  step "the code" "done.txt=sums two numbers"
  commit_map demo beta 'DW2 = ["sums two numbers"]'
  run_check
  [ "$status" -eq 0 ]
  step "more code" "done.txt=another line"
  run_check
  [ "$status" -eq 0 ]
  [[ $output == *"red-green: reused the run at $short, the commit that added: sums two numbers"* ]]
  [[ $output != *"red-green: running"* ]]
  [[ $output == *"red-green demo/beta: 1 of 1 named tests failed at the commit that added them"* ]]
}

@test "red-green: a red run that failed is not remembered" {
  red_repo
  local common
  common=$(git rev-parse --path-format=absolute --git-common-dir)
  step "test and code" "tests.txt=sums two numbers" "done.txt=sums two numbers"
  commit_map demo beta 'DW2 = ["sums two numbers"]'
  run_check
  [ "$status" -eq 1 ]
  [ ! -e "$common/shipit/red-green" ]
}

@test "red-green: a test older than the slice is not run at an older commit" {
  red_repo
  step "code" "code.txt=some code"
  commit_map demo beta 'DW2 = ["keeps the old"]'
  run_check
  [ "$status" -eq 0 ]
  [[ $output == *"red-green demo/beta: 0 of 1 named tests failed at the commit that added them; 1 older than the slice"* ]]
  [[ $output == *"red-green demo/beta: older than the slice, not run: keeps the old"* ]]
  [[ $output != *"red-green: running"* ]]
}

@test "red-green: a test that the slice below added is older than the stacked slice" {
  red_repo
  git branch -q -m slice/demo/alpha
  step "test and code" "tests.txt=sums two numbers" "done.txt=sums two numbers"
  git checkout -q -b slice/demo/beta
  stands_on beta alpha
  step "code" "code.txt=some code"
  commit_map demo beta 'DW2 = ["sums two numbers"]'
  run_check
  [ "$status" -eq 0 ]
  [[ $output == *"red-green demo/beta: 0 of 1 named tests failed at the commit that added them; 1 older than the slice"* ]]
}

@test "red-green: a test named like an older one is run at the commit that added it" {
  red_repo
  step "a second test of the old name" "tests.txt=keeps the old"
  local short
  short=$(git rev-parse --short HEAD)
  commit_map demo beta 'DW2 = ["keeps the old"]'
  run_check
  [ "$status" -eq 1 ]
  [[ $stderr == *"keeps the old passed at $short, the commit that added it"* ]]
}

@test "red-green: a test whose name no file writes gives no receipt" {
  red_repo
  step "the test" "tests.txt=@joined"
  step "the code" "done.txt=@joined"
  commit_map demo beta 'DW2 = ["joined built"]'
  run_check
  [ "$status" -eq 1 ]
  [[ $stderr == *"demo:DW2: joined built: no commit of the slice adds this name to a file outside .shipit/coverage/"* ]]
}

@test "red-green: shipit recheck skips the red runs and writes no check receipt" {
  red_repo
  step "test and code" "tests.txt=sums two numbers" "done.txt=sums two numbers"
  commit_map demo beta 'DW2 = ["sums two numbers"]'
  run --separate-stderr "$SHIPIT_BIN" recheck --base main --branch slice/demo/beta
  [ "$status" -eq 0 ]
  [[ $output == *"red-green: not run by shipit recheck, so no check receipt is written; shipit check runs it before it writes one"* ]]
  [[ $output != *"red-green: running"* ]]
  [ ! -e "$(store)/receipts/check" ]
}

@test "red-green: the plan reviewer asks for each test's failing commit and its stub" {
  grep -qF 'for each test the commit that adds it failing and the stub that lets that commit build,' "$SHIPIT_SRC/agents/plan-reviewer.md"
}

@test "red-green: a test committed failing, then its code, keeps its receipt after main gains its name and is merged in" {
  red_repo
  step "the test" "tests.txt=sums two numbers"
  step "the code" "done.txt=sums two numbers"
  git checkout -q main
  step "another mention" "notes.txt=sums two numbers"
  git checkout -q slice/demo/beta
  git merge -q --no-edit main
  commit_map demo beta 'DW2 = ["sums two numbers"]'
  run_check
  [ "$status" -eq 0 ]
}

@test "red-green: a test older than the slice stays older after main drops a mention of its name and is merged in" {
  red_repo
  git checkout -q main
  step "a mention" "notes.txt=keeps the old"
  git checkout -q slice/demo/beta
  git reset -q --hard main
  step "code" "code.txt=some code"
  git checkout -q main
  git rm -q notes.txt
  git commit -q -m "drop the mention"
  git checkout -q slice/demo/beta
  git merge -q --no-edit main
  commit_map demo beta 'DW2 = ["keeps the old"]'
  run_check
  [ "$status" -eq 0 ]
}

@test "red-green: a shipit-red folder that is a symlink is not swept" {
  red_repo
  local common outside
  common=$(git rev-parse --path-format=absolute --git-common-dir)
  outside=$BATS_TEST_TMPDIR/outside
  mkdir -p "$outside/victim"
  touch "$outside/victim/file"
  ln -s "$outside" "$common/shipit-red"
  step "the test" "tests.txt=sums two numbers"
  step "the code" "done.txt=sums two numbers"
  commit_map demo beta 'DW2 = ["sums two numbers"]'
  run_check
  [ -e "$outside/victim/file" ]
  [ "$status" -eq 2 ]
  [[ $stderr == *"$common/shipit-red is not a real folder"* ]]
}

@test "red-green: a test committed with its code on another branch and merged into the slice gives no receipt" {
  red_repo
  git checkout -q -b side
  step "test and code" "tests.txt=sums two numbers" "done.txt=sums two numbers"
  git checkout -q slice/demo/beta
  git merge -q --no-ff --no-edit side
  commit_map demo beta 'DW2 = ["sums two numbers"]'
  run_check
  [ "$status" -eq 1 ]
  [ ! -e "$(store)/receipts/check" ]
}

@test "red-green: a test main adds, brought by a merge, is older and is not run" {
  red_repo
  step "code" "code.txt=some code"
  git checkout -q main
  step "main adds a test" "tests.txt=main adds" "done.txt=main adds"
  git checkout -q slice/demo/beta
  git merge -q --no-edit main
  commit_map demo beta 'DW2 = ["main adds"]'
  run_check
  [ "$status" -eq 0 ]
  [[ $output == *"older than the slice, not run: main adds"* ]]
}
