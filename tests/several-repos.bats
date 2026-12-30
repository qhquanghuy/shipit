#!/usr/bin/env bats

bats_require_minimum_version 1.5.0
load helpers
load slice-helpers
load claude-helpers

# ship <args>: run shipit, stdout in $output, stderr in $stderr.
ship() {
  run --separate-stderr "$SHIPIT_BIN" "$@"
}

# passes <args>: the same, and the test stops when it does not exit 0.
passes() {
  ship "$@"
  [ "$status" -eq 0 ] || {
    echo "shipit $*: exit $status: $stderr" >&2
    return 1
  }
}

# printed <slice> <key>: the line "<key>: ..." that status prints under <slice>, without its key.
printed() {
  passes status --goal demo
  awk -v head="demo/$1 " -v key="  $2: " 'index($0, head) == 1 { own = 1; next }
    !/^  / { own = 0 } own && index($0, key) == 1 { print substr($0, length(key) + 1) }' <<<"$output"
}

# run_printed <slice>: the run: line of <slice>, in a subshell, since a printed cd stays in it.
run_printed() {
  local line
  line=$(printed "$1" run)
  (eval "$line" >/dev/null)
}

# receipt_for <slice> <kind>: status asks for this kind, and it is written.
receipt_for() {
  local result=approve
  [[ $2 != test-drive ]] || result=pass
  passes status --goal demo
  grep -q "^demo/$1 .*Next: missing: ${2//-/ }" <<<"$output"
  passes receipt "$2" "$1" --goal demo --author sonnet:high --by opus:high --result "$result"
}

# made <slice> <id> <kind>...: in the worktree that status names, one commit of work and the filled
# map; then the check, the receipts and the push that status asks for.
made() {
  local slice=$1 id=$2 worktree kind
  shift 2
  worktree=$(printed "$slice" worktree)
  printf 'work\n' >"$worktree/$slice-work"
  sed -i 's/^tests = \[\]$/tests = ["one"]/' "$worktree/.shipit/coverage/demo/$slice.toml"
  git -C "$worktree" add -A
  git -C "$worktree" commit -q -m "$id: work on $slice"
  run_printed "$slice"
  for kind in "$@"; do
    receipt_for "$slice" "$kind"
  done
  run_printed "$slice"
}

# merged <slice> <repository>: the owner merges the pushed branch as a squash in a clone of the origin.
merged() {
  local clone="$BATS_TEST_TMPDIR/owner-$1"
  git clone -q -c user.name=t -c user.email=t@example.invalid "$BATS_TEST_TMPDIR/$2.git" "$clone"
  git -C "$clone" merge -q --squash "origin/slice/demo/$1" >/dev/null
  git -C "$clone" commit -q -m "$1 (#1)"
  git -C "$clone" push -q origin main
}

# A foreground agent's commands run before its call returns, and only the return notes the session.
@test "several repositories: a maker the gate admits from the parent folder is not told that the hooks are not loaded" {
  two_repo_goal
  plan_ready alpha
  passes start alpha --goal demo
  cd "$BACKEND/.shipit/wt/demo/alpha"
  run --separate-stderr env CLAUDECODE=1 CLAUDE_CODE_SESSION_ID=s1 "$SHIPIT_BIN" pre-commit
  [[ $stderr == "shipit: notice: this Claude Code session is not in ShipIt's session record:"* ]]
  export CLAUDE_PLUGIN_DATA="$BATS_TEST_TMPDIR/plugin-data"
  run_hook claude-agent-gate "$(agent_input "$PARENT" shipit:maker \
    $'shipit-branch: slice/demo/alpha\nWork in backend/.shipit/wt/demo/alpha.' '{"model":"sonnet","effort":"high"}')"
  [ "$(decision)" != deny ]
  run --separate-stderr env CLAUDECODE=1 CLAUDE_CODE_SESSION_ID=s1 "$SHIPIT_BIN" pre-commit
  [ "$status" -eq 0 ]
  [ -z "$stderr" ]
}

@test "several repositories: a goal runs from its parent folder to completed, each slice in its own repository" {
  local setup repo
  setup=$(fixture_with "gate.check=[\"$SHIPIT_BIN coverage -- bash fake-suite\"]")
  two_repo_goal "$setup"
  sed -i '/^name = "gamma"$/,/^meets/s/^after = .*/after = []/' "$(user_folder)/goals/demo/roadmap.v1.md"
  for repo in "$BACKEND" "$FRONTEND"; do
    cd "$repo"
    # The git hooks run the installed shipit.
    rm -f .git/hooks/pre-push .git/hooks/pre-commit
    printf 'echo "ok 1 one"\n' >fake-suite
    git add fake-suite
    write_setup "$setup"
    git init -q --bare -b main "$BATS_TEST_TMPDIR/${repo##*/}.git"
    git remote add origin "$BATS_TEST_TMPDIR/${repo##*/}.git"
    git push -q origin main
  done
  cd "$PARENT"
  # The lines that status prints name shipit: the one under test.
  mkdir -p "$BATS_TEST_TMPDIR/bin"
  ln -s "$SHIPIT_BIN" "$BATS_TEST_TMPDIR/bin/shipit"
  PATH="$BATS_TEST_TMPDIR/bin:$PATH"
  fake_gh_across
  plan_ready alpha
  plan_ready beta
  plan_ready gamma

  passes start alpha --goal demo
  passes start gamma --goal demo
  ship start beta --goal demo
  [ "$status" -eq 1 ]
  made alpha DW1 informed-review
  merged alpha backend
  ship start beta --goal demo
  [ "$status" -eq 1 ]
  passes wait alpha --goal demo --timeout 5 --every 1
  passes start beta --goal demo
  made gamma DW3 informed-review
  merged gamma frontend
  passes wait gamma --goal demo --timeout 5 --every 1
  made beta DW2 informed-review test-drive
  merged beta frontend
  passes wait beta --goal demo --timeout 5 --every 1

  passes log proof shipped --goal demo --note "run by the owner"
  passes complete demo
  passes complete demo --confirm
  [ "$(grep -c "^$BACKEND pr create " "$GH_LOG")" = 1 ]
  [ "$(grep -c "^$FRONTEND pr create " "$GH_LOG")" = 1 ]
  [ ! -e "$(user_folder)/goals/demo" ]
  [ "$(ls -A "$PARENT")" = $'backend\nfrontend' ]
}
