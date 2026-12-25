#!/usr/bin/env bats

bats_require_minimum_version 1.5.0
load helpers
load claude-helpers
load private-helpers

ZEROS=0000000000000000000000000000000000000000

# private_project: a repo with only a private setup, with no check commands, as the current
# directory.
private_project() {
  local repo
  repo=$(private_repo)
  cd "$repo"
  private_setup "$(fixture_with 'gate.check=[]')"
}

@test "setup readers: outside the one place, no command or edge file reads the setup file by its path" {
  local found
  found=$(cd "$SHIPIT_SRC" &&
    grep -nE '(show_file|file_exists)\(.*SETUP_PATH' src/commands/*.rs src/edge/*.rs |
    grep -vE '^src/(edge/setup_file|commands/recheck|edge/hook_process)\.rs:' || true)
  [ -z "$found" ] || {
    echo "$found"
    return 1
  }
}

@test "pre-push: a slice branch of a private project needs a check receipt" {
  private_project
  git checkout -q -b slice/g/s
  echo one >f1
  git add f1
  git commit -q -m "add f1"
  local line
  line=$(printf 'refs/heads/slice/g/s %s refs/heads/slice/g/s %s' "$(git rev-parse HEAD)" "$ZEROS")
  run --separate-stderr bash -c '"$SHIPIT_BIN" pre-push origin x <<<"$1"' _ "$line"
  [ "$status" -eq 1 ]
  [[ $stderr == *"push blocked: no check receipt for slice/g/s"* ]]
}

@test "agent count: a session start in a project with a private setup makes the user folder" {
  private_project
  export CLAUDE_PLUGIN_DATA="$BATS_TEST_TMPDIR/plugin-data"
  run_hook claude-agent-count "$(hook_input "$(jq -cn --arg cwd "$PWD" \
    '{hook_event_name: "SessionStart", cwd: $cwd, session_id: "s1", source: "startup"}')")"
  [ -d "$(user_folder)" ]
}
