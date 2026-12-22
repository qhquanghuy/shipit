#!/usr/bin/env bats

bats_require_minimum_version 1.5.0
load helpers
load claude-helpers

setup() {
  export CLAUDE_PLUGIN_DATA="$BATS_TEST_TMPDIR/plugin-data"
}

# event <name> <cwd> <json fields>: a bookkeeping event in that folder.
event() {
  run_hook claude-agent-count "$(hook_input "$(jq -cn --arg name "$1" --arg cwd "$2" --argjson fields "$3" \
    '{hook_event_name: $name, cwd: $cwd} + $fields')")"
  [ -z "$output$stderr" ]
}

# message <cwd> <to>: the gate on a SendMessage call of the session in that folder.
message() {
  run_hook claude-message-gate "$(hook_input "$(jq -cn --arg cwd "$1" --arg to "$2" \
    '{cwd: $cwd, tool_name: "SendMessage", tool_input: {to: $to, message: "Go on."}}')")"
}

@test "a message to an agent of another project is refused until the session is back" {
  local a b parent="$BATS_TEST_TMPDIR/parent"
  a=$(shipit_repo)
  b=$(shipit_repo)
  mkdir "$parent" "$a/sub"
  git -C "$a" worktree add -q "$a/.shipit/wt/v1/x" -b slice/v1/x
  refused_in() {
    message "$1" a1
    [ "$(decision)" = deny ]
    [ "$(reason)" = "ShipIt: agent a1 works in $a, and the session is now in $1. Run \"cd $a\" alone in its own Bash call, then send the message again." ]
  }
  # an admitted start makes the ledger; the maker starts in a worktree, and the note names the main working copy
  run_hook claude-agent-gate "$(agent_input "$a" general-purpose "Look.")"
  event SubagentStart "$a/.shipit/wt/v1/x" '{"agent_id": "a1", "agent_type": "shipit:maker"}'
  event SubagentStart "$a" '{"agent_id": "a2", "agent_type": "general-purpose"}'
  refused_in "$b"
  refused_in "$parent"
  local folder to
  for folder in "$a" "$a/sub" "$a/.shipit/wt/v1/x"; do
    message "$folder" a1
    [ -z "$output" ]
  done
  # an ordinary agent, an unknown id and an unsafe one are not judged
  for to in a2 a9 ../x; do
    message "$b" "$to"
    [ -z "$output" ]
  done
  # the note outlives the agent's stop, a start in another project and a resume of the session
  event SubagentStop "$a" '{"agent_id": "a1"}'
  event SubagentStart "$b" '{"agent_id": "a1", "agent_type": "shipit:maker"}'
  event SessionStart "$parent" '{"source": "resume"}'
  refused_in "$parent"
  message "$a" a1
  [ -z "$output" ]
  # a project that is gone cannot be gone back to
  mv "$a" "$a.gone"
  message "$parent" a1
  [ -z "$output" ]
  # the resume dropped the agents
  [ -z "$(find "$CLAUDE_PLUGIN_DATA/agents/s1" -name 'a-*' -o -name 'r-*')" ]
}
