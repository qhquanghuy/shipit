# shellcheck shell=bash
# shellcheck disable=SC2154 # status, output and stderr are set by bats `run`
# Helpers for the tests of the Claude Code hooks. Load with: load helpers, then load claude-helpers

# shipit_repo: a repo as make_repo makes it, with no check commands in its setup, so that
# shipit check is instant. It is committed on main.
shipit_repo() {
  local repo
  repo=$(make_repo) || return 1
  (cd "$repo" && write_setup "$(fixture_with 'gate.check=[]')") || return 1
  printf '%s\n' "$repo"
}

# hook_input <json-object>: a hook event; the fields given are merged over these defaults:
# hook_event_name PreToolUse, permission_mode default, session_id s1, tool_use_id t1.
hook_input() {
  local extra=${1:-}
  [[ -n $extra ]] || extra='{}'
  jq -cn --argjson extra "$extra" \
    '{hook_event_name: "PreToolUse", permission_mode: "default", session_id: "s1", tool_use_id: "t1"} + $extra'
}

# run_hook <command> <input> [folder]: run `shipit <command>` with the input on stdin, from the
# folder (default: a new folder outside any repository). Asserts exit 0 and that stdout is empty
# or one JSON object. Stdout is in $output, stderr in $stderr.
run_hook() {
  local command=$1 input=$2 folder=${3:-}
  if [[ -z $folder ]]; then
    folder=$(mktemp -d "${BATS_TEST_TMPDIR:?run under bats}/scratch.XXXXXX")
  fi
  # shellcheck disable=SC2016 # the script is for the inner bash, which expands it
  run --separate-stderr bash -c 'cd "$1" && exec "$2" "$3"' _ "$folder" "$SHIPIT_BIN" "$command" <<<"$input"
  [ "$status" -eq 0 ]
  if [[ -n $output ]]; then
    jq -e 'type == "object"' <<<"$output" >/dev/null
  fi
}

# decision: the permissionDecision of the last hook output; reason: its reason.
decision() {
  jq -r '.hookSpecificOutput.permissionDecision // empty' <<<"$output"
}

reason() {
  jq -r '.hookSpecificOutput.permissionDecisionReason // empty' <<<"$output"
}

# agent_input <cwd> <subagent_type> <prompt> [<json-object>]: the event of an Agent tool call; the
# object, when given, is merged into its tool_input (model, effort, cwd).
agent_input() {
  local extra=${4:-}
  [[ -n $extra ]] || extra='{}'
  hook_input "$(jq -cn --arg cwd "$1" --arg type "$2" --arg prompt "$3" --argjson extra "$extra" \
    '{cwd: $cwd, tool_name: "Agent", tool_input: ({subagent_type: $type, prompt: $prompt, description: "d"} + $extra), permission_mode: "auto"}')"
}

# covered <command> <rules file>: succeeds when an allow rule matches the command, as Claude Code matches: a `*` stands
# for any text, and a last ` *` also for none, but only when it is the one `*` of the rule.
covered() {
  local command=$1 rule
  while IFS= read -r rule; do
    # shellcheck disable=SC2053
    [[ $command == $rule ]] && return 0
    [[ $rule == *' *' && ${rule% \*} != *'*'* && $command == "${rule% \*}" ]] && return 0
  done <"$2"
  return 1
}
