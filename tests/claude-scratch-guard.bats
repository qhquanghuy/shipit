#!/usr/bin/env bats

bats_require_minimum_version 1.5.0
load helpers
load claude-helpers

setup() {
  REPO=$(shipit_repo)
  REPO=$(git -C "$REPO" rev-parse --show-toplevel)
  OWN=$REPO/.claude/worktrees/agent-a1
  git -C "$REPO" worktree add -q --detach "$OWN"
  export CLAUDE_PROJECT_DIR=$REPO
}

# call <agent_type|-> <cwd> <tool> <tool_input json>: the scratch guard on one tool call; "-" is
# the session's own call, which carries no agent type.
call() {
  local event
  event=$(jq -cn --arg cwd "$2" --arg tool "$3" --argjson input "$4" \
    '{cwd: $cwd, tool_name: $tool, tool_input: $input}')
  if [[ $1 != - ]]; then
    event=$(jq -c --arg type "$1" '. + {agent_type: $type, agent_id: "a1"}' <<<"$event")
  fi
  run_hook claude-scratch-guard "$(hook_input "$event")"
}

command_input() {
  jq -cn --arg command "$1" '{command: $command}'
}

path_input() {
  jq -cn --arg path "$1" '{file_path: $path}'
}

runs_text() {
  printf 'ShipIt: %s works only in its own worktree or outside the project, and this call runs in %s. Never cd out of its own worktree; an agent that was resumed stops and tells the lead to start a new one (docs/claude-code.md, Scratch guard).' "$1" "$2"
}

write_text() {
  printf "ShipIt: %s never writes in the owner's main working copy or another worktree (%s); write in its own worktree, or outside the project (docs/claude-code.md, Scratch guard)." "$1" "$2"
}

@test "scratch guard: a work reviewer whose call runs in the main working copy is refused (the README.md incident)" {
  call shipit:work-reviewer "$REPO" Bash "$(command_input "printf 'x\n' > README.md")"
  [ "$(decision)" = deny ]
  [ "$(reason)" = "$(runs_text shipit:work-reviewer "$REPO")" ]
}

@test "scratch guard: from its own worktree a maker cannot write into the main working copy, with a file tool or with a cd" {
  local tool
  for tool in Write Edit; do
    call shipit:maker "$OWN" "$tool" "$(path_input "$REPO/README.md")"
    [ "$(decision)" = deny ]
    [ "$(reason)" = "$(write_text shipit:maker "$REPO/README.md")" ]
  done
  call shipit:maker "$OWN" Bash "$(command_input "cd $REPO && printf x > README.md")"
  [ "$(decision)" = deny ]
  [ "$(reason)" = "$(runs_text shipit:maker "$REPO")" ]
  call shipit:maker "$OWN" Write "$(path_input "$OWN/README.md")"
  [ -z "$output" ]
}

@test "scratch guard: from its own worktree a Bash redirect into the main working copy is refused, as a Write is" {
  local command
  for command in "printf x > $REPO/README.md" "printf x >> ../../../README.md" "printf x 2> $REPO/README.md" \
    "printf x &> ../../../README.md"; do
    call shipit:maker "$OWN" Bash "$(command_input "$command")"
    [ "$(decision)" = deny ]
    [ "$(reason)" = "$(write_text shipit:maker "$REPO/README.md")" ]
  done
  call shipit:work-reviewer "$OWN" Bash "$(command_input "cat > $REPO/t.bats <<'EOF'
x
EOF")"
  [ "$(decision)" = deny ]
  [ "$(reason)" = "$(write_text shipit:work-reviewer "$REPO/t.bats")" ]
  call shipit:maker "$OWN" Bash "$(command_input "printf x > README.md")"
  [ -z "$output" ]
}

@test "scratch guard: from its own worktree a write to /tmp is allowed" {
  call shipit:work-reviewer "$OWN" Bash "$(command_input "printf x > /tmp/scratch-guard-test")"
  [ -z "$output" ]
  call shipit:work-reviewer "$OWN" Write "$(path_input /tmp/scratch-guard-test)"
  [ -z "$output" ]
}

@test "scratch guard: a guarded agent whose cwd left the project is still judged against the session's project" {
  call shipit:work-reviewer "$BATS_TEST_TMPDIR" Bash "$(command_input "cd $REPO && printf x > README.md")"
  [ "$(decision)" = deny ]
  [ "$(reason)" = "$(runs_text shipit:work-reviewer "$REPO")" ]
  call shipit:work-reviewer "$BATS_TEST_TMPDIR" Bash "$(command_input ls)"
  [ -z "$output" ]
}

@test "scratch guard: a guarded agent that runs git worktree add is refused, and an unreadable one is warned" {
  call shipit:maker "$OWN" Bash "$(command_input "git worktree add /tmp/x")"
  [ "$(decision)" = deny ]
  [ "$(reason)" = "ShipIt: shipit:maker never makes a worktree: it works in its own; take the change there with git switch (docs/claude-code.md, Scratch guard)." ]
  call shipit:maker "$OWN" Bash "$(command_input 'git worktree add "$D"')"
  [ -z "$(decision)" ]
  [ "$(jq -r .hookSpecificOutput.additionalContext <<<"$output")" = "ShipIt: this command may make a worktree; ShipIt cannot read it as plain commands, so it does not refuse it. shipit:maker never makes a worktree (docs/claude-code.md, Scratch guard)." ]
}

@test "scratch guard: a path through a symbolic link is judged by its real path" {
  ln -s "$REPO" "$BATS_TEST_TMPDIR/link"
  call shipit:maker "$OWN" Write "$(path_input "$BATS_TEST_TMPDIR/link/new.txt")"
  [ "$(decision)" = deny ]
  [ "$(reason)" = "$(write_text shipit:maker "$REPO/new.txt")" ]
  call shipit:work-reviewer "$BATS_TEST_TMPDIR/link" Bash "$(command_input ls)"
  [ "$(decision)" = deny ]
  [ "$(reason)" = "$(runs_text shipit:work-reviewer "$REPO")" ]
  # A link whose target does not exist yet: the write would make the target.
  ln -s "$REPO/by-link.txt" "$OWN/dangling"
  ln -s ../../../by-relative-link.txt "$OWN/relative"
  call shipit:maker "$OWN" Write "$(path_input "$OWN/dangling")"
  [ "$(decision)" = deny ]
  [ "$(reason)" = "$(write_text shipit:maker "$REPO/by-link.txt")" ]
  call shipit:maker "$OWN" Bash "$(command_input "printf x > relative")"
  [ "$(decision)" = deny ]
  [ "$(reason)" = "$(write_text shipit:maker "$REPO/by-relative-link.txt")" ]
}

@test "scratch guard: the lead, other agents and other projects are never judged" {
  local who plain="$BATS_TEST_TMPDIR/plain"
  for who in - shipit:tester general-purpose; do
    call "$who" "$REPO" Write "$(path_input "$REPO/README.md")"
    [ -z "$output" ]
  done
  git init -q "$plain"
  export CLAUDE_PROJECT_DIR=$plain
  call shipit:maker "$plain" Bash "$(command_input "printf x > README.md")"
  [ -z "$output" ]
}

@test "scratch guard: a Monitor call that opens a WebSocket runs no command and passes" {
  call shipit:maker "$REPO" Monitor '{"description": "d", "timeout_ms": 1000, "ws": {"url": "ws://localhost:1"}}'
  [ -z "$output" ]
  call shipit:maker "$OWN" Monitor '{"description": "d", "timeout_ms": 1000}'
  [ "$(decision)" = deny ]
}

@test "scratch guard: an unreadable hook input in a ShipIt project is refused, and outside one allowed" {
  run_hook claude-scratch-guard "{}" "$REPO"
  [ "$(decision)" = deny ]
  [ "$(reason)" = "ShipIt: the scratch guard cannot read the hook input (no cwd)." ]
  call shipit:maker "$OWN" Bash '{}'
  [ "$(decision)" = deny ]
  [ "$(reason)" = "ShipIt: the scratch guard cannot read the hook input (the hook input has no tool_input.command)." ]
  unset CLAUDE_PROJECT_DIR
  run_hook claude-scratch-guard "{}"
  [ -z "$output" ]
}
