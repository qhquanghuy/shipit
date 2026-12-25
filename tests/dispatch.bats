#!/usr/bin/env bats

bats_require_minimum_version 1.5.0
load helpers
load claude-helpers
load private-helpers

@test "--version prints the name and a semantic version" {
  run_shipit --version
  [ "$status" -eq 0 ]
  [[ $output =~ ^shipit\ [0-9]+\.[0-9]+\.[0-9]+$ ]]
}

@test "an unknown command exits 2 and names shipit help" {
  run_shipit nosuchcommand
  [ "$status" -eq 2 ]
  [[ $output == shipit:* ]]
  [[ $output == *"shipit help"* ]]
}

@test "plain shipit and shipit help list each visible command on one line of at most 80 characters, and help <command> keeps the whole text" {
  run_shipit help
  [ "$status" -eq 0 ]
  local helped=$output line
  run_shipit
  [ "$status" -eq 0 ]
  [ "$output" = "$helped" ]
  while IFS= read -r line; do
    (( ${#line} <= 80 )) || { echo "too long: $line"; return 1; }
  done <<<"$helped"
  grep -qE '^  check +Refuses a dirty tree' <<<"$helped"
  grep -qE '^  verify +Says whether a valid check receipt exists' <<<"$helped"
  run ! grep -qE '^  setup' <<<"$helped"
  run ! grep -qF -- '[--base' <<<"$helped"
  run_shipit help check
  [ "$status" -eq 0 ]
  local summary
  summary=$(sed -n 2p <<<"$output")
  (( ${#summary} > 80 ))
}

@test "help <command> gives the usage, the setup need and the exit codes, for hidden commands too" {
  run_shipit help check
  [ "$status" -eq 0 ]
  [[ $output == "usage: shipit check [--base <name>]"* ]]
  [[ $output == *$'needs a setup file: yes\nexit codes:\n  0  receipt written'* ]]
  [[ $output == *$'\n  3  uncommitted changes'* ]]
  run_shipit --help verify
  [ "$status" -eq 0 ]
  [[ $output == *"needs a setup file: no"* ]]
  [[ $output != *"  3  "* ]]
  run_shipit help setup
  [ "$status" -eq 0 ]
  [[ $output == "usage: shipit setup [ref]"* ]]
}

# The commands are the files in src/commands, as build.rs finds them, so hidden ones are run too.
@test "a command stops with exit 2 and no setup file exactly when it says it needs one" {
  local repo file name needs
  repo=$(make_repo)
  cd "$repo"
  git rm -q .config/shipit.toml
  git commit -q -m "drop the setup"
  for file in "$SHIPIT_SRC"/src/commands/*.rs; do
    name=$(basename "$file" .rs)
    name=${name//_/-}
    run_shipit help "$name"
    [ "$status" -eq 0 ]
    needs=no
    [[ $output == *"needs a setup file: yes"* ]] && needs=yes
    run --separate-stderr "$SHIPIT_BIN" "$name"
    if [[ $needs == yes ]]; then
      [ "$status" -eq 2 ]
      [[ $stderr == *"no setup file at .config/shipit.toml"* ]]
    else
      [[ $stderr != *"no setup file"* ]]
    fi
  done
}

@test "with only a private setup, no command stops for want of a setup file" {
  local repo file name
  repo=$(private_repo)
  cd "$repo"
  private_setup "$(fixture_with 'gate.check=[]')"
  for file in "$SHIPIT_SRC"/src/commands/*.rs; do
    name=$(basename "$file" .rs)
    name=${name//_/-}
    # recheck reads only a committed setup, so it stops here; recheck.bats holds that.
    [[ $name == recheck ]] && continue
    run --separate-stderr "$SHIPIT_BIN" "$name"
    [[ $stderr != *"no setup file"* ]] || { echo "$name: $stderr"; return 1; }
  done
}

@test "help of an unknown command or with too many arguments exits 2" {
  run_shipit help nosuchcommand
  [ "$status" -eq 2 ]
  [[ $output == *"unknown command 'nosuchcommand'"* ]]
  run_shipit help check verify
  [ "$status" -eq 2 ]
  [[ $output == *"usage: shipit help [command]"* ]]
}

@test "inside Claude Code a command in a session the session record does not know prints one notice and still runs, doctor too" {
  local repo plain notice
  notice="shipit: notice: this Claude Code session is not in ShipIt's session record: the plugin's hooks are not loaded, or they did not see this session begin here (in another folder, before the setup file, or after /clear). Without the hooks the model check, the review gate, the agent cap, the agent record and the run records are off. If this session was started in another folder with the plugin loaded, go on: the notice ends after the first ShipIt agent started here. Otherwise load the plugin (claude plugin install shipit@shipit, or claude --plugin-dir <ShipIt folder> where the settings file is read-only) and start a new session."
  repo=$(make_repo)
  cd "$repo"
  run --separate-stderr "$SHIPIT_BIN" session-name v1
  plain=$output
  run --separate-stderr env CLAUDECODE=1 CLAUDE_CODE_SESSION_ID=s9 "$SHIPIT_BIN" session-name v1
  [ "$status" -eq 0 ]
  [ "$output" = "$plain" ]
  [ "$stderr" = "$notice" ]
  run --separate-stderr env CLAUDECODE=1 CLAUDE_CODE_SESSION_ID=s9 "$SHIPIT_BIN" doctor
  [ "$status" -eq 0 ]
  [ "$stderr" = "$notice" ]
  [[ $output == *"setup: .config/shipit.toml ok"* ]]
}

@test "the notice ends with the first role agent of a session started in another folder" {
  local repo plain="$BATS_TEST_TMPDIR/plain" folder
  repo=$(shipit_repo)
  git init -q "$plain"
  export CLAUDE_PLUGIN_DATA="$BATS_TEST_TMPDIR/data"
  for folder in "$repo" "$plain"; do
    run_hook claude-agent-count "$(hook_input "$(jq -cn --arg cwd "$folder" \
      '{hook_event_name: "PostToolUse", cwd: $cwd, tool_name: "Agent", transcript_path: "/t/s1.jsonl",
        tool_input: {subagent_type: "shipit:scout"}, tool_response: {agentId: "a1"}}')")"
  done
  # a repository with no setup is not made a project
  [ ! -e "$plain/.git/shipit" ]
  cd "$repo"
  run --separate-stderr env CLAUDECODE=1 CLAUDE_CODE_SESSION_ID=s1 "$SHIPIT_BIN" session-name v1
  [ "$status" -eq 0 ]
  [ -z "$stderr" ]
}

@test "no notice in a session the record knows, outside a ShipIt project, or for help and the version" {
  local repo bare
  repo=$(make_repo)
  cd "$repo"
  mkdir -p "$(user_folder)"
  printf '%s\n' '{"session":"s1","transcript":"/t","branch":"main","time":"2026-12-12T00:00:00Z"}' >"$(user_folder)/sessions.jsonl"
  run --separate-stderr env CLAUDECODE=1 CLAUDE_CODE_SESSION_ID=s1 "$SHIPIT_BIN" session-name v1
  [ "$status" -eq 0 ]
  [ -z "$stderr" ]
  for args in "" "help" "--version"; do
    # shellcheck disable=SC2086
    run --separate-stderr env CLAUDECODE=1 CLAUDE_CODE_SESSION_ID=s9 "$SHIPIT_BIN" $args
    [ "$status" -eq 0 ]
    [ -z "$stderr" ]
  done
  bare="$BATS_TEST_TMPDIR/bare"
  mkdir -p "$bare"
  git -C "$bare" init -q -b main
  git -C "$bare" -c user.name=t -c user.email=t@example.invalid -c commit.gpgsign=false commit -q --allow-empty -m init
  cd "$bare"
  run --separate-stderr env CLAUDECODE=1 CLAUDE_CODE_SESSION_ID=s9 "$SHIPIT_BIN" session-name v1
  [ "$status" -eq 0 ]
  [ -z "$stderr" ]
}
