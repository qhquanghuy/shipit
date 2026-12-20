#!/usr/bin/env bats

bats_require_minimum_version 1.5.0
load helpers
load claude-helpers

# A repo on main with the slice branch slice/v1/x, ShipIt's hooks installed, and shipit first on the
# PATH, as git runs the hook with it.
setup() {
  REPO=$(shipit_repo)
  export CLAUDE_PLUGIN_DATA="$BATS_TEST_TMPDIR/plugin-data"
  git -C "$REPO" branch slice/v1/x
  mkdir -p "$BATS_TEST_TMPDIR/bin"
  ln -sf "$SHIPIT_BIN" "$BATS_TEST_TMPDIR/bin/shipit"
  PATH="$BATS_TEST_TMPDIR/bin:$PATH"
  export PATH
  (cd "$REPO" && "$SHIPIT_BIN" init --hook-only >/dev/null)
}

MAKER_CALL='{"model":"sonnet","effort":"high","isolation":"worktree","run_in_background":true}'

# maker_call <tool_use_id> <branch>: the Agent call of an isolated maker for that slice branch.
maker_call() {
  agent_input "$REPO" shipit:maker "shipit-branch: $2" "$MAKER_CALL" | jq -c --arg id "$1" '.tool_use_id = $id'
}

# start_maker <tool_use_id> <branch>: the start line of an isolated maker. The gate no longer admits
# one, so a record from before it is written as it was.
start_maker() {
  jq -cn --arg call "$1" --arg branch "$2" '{event: "start", session: "s1", call: $call, branch: $branch}' >>"$(makers_log)"
}

# launched <tool_use_id> <agent_id> <branch>: the call returns at once with the agent's id.
launched() {
  run_hook claude-agent-count "$(maker_call "$1" "$3" |
    jq -c --arg agent "$2" '.hook_event_name = "PostToolUse" | .tool_response = {status: "async_launched", agentId: $agent}')" "$REPO"
  [ -z "$output" ]
}

# maker_started <agent_id> <cwd>: the agent starts, or is started again, in that folder.
maker_started() {
  run_hook claude-agent-count "$(hook_input "$(jq -cn --arg cwd "$2" --arg agent "$1" \
    '{hook_event_name: "SubagentStart", cwd: $cwd, agent_id: $agent, agent_type: "shipit:maker"}')")" "$REPO"
}

# the record the agent hooks write, in the git common dir.
makers_log() {
  git -C "$REPO" rev-parse --path-format=absolute --git-common-dir | sed 's|$|/shipit-makers.jsonl|'
}

# agent_tree <agent_id>: the worktree Claude Code makes for the agent, on its own branch; its path is printed.
agent_tree() {
  git -C "$REPO" worktree add -q "$REPO/.claude/worktrees/agent-$1" -b "worktree-agent-$1" main
  printf '%s\n' "$REPO/.claude/worktrees/agent-$1"
}

# commit_here <message>: stage a new file and commit; stderr is in $stderr, the exit code in $status.
commit_here() {
  printf '%s\n' "$1" >"./file-$1.txt"
  git add -A
  run --separate-stderr git commit -q -m "$1"
}

@test "pre-commit: an isolated maker commits only on its slice branch" {
  local tree head
  start_maker t1 slice/v1/x
  tree=$(agent_tree a1)
  maker_started a1 "$tree"
  [ -z "$output" ]
  launched t1 a1 slice/v1/x
  cd "$tree"
  head=$(git rev-parse HEAD)
  commit_here off-branch
  [ "$status" -ne 0 ]
  [[ $stderr == *"shipit: this worktree is shipit:maker's for slice/v1/x; commit there: git switch slice/v1/x (docs/claude-code.md, Parallel makers)"* ]]
  [ "$(git rev-parse HEAD)" = "$head" ]
  git switch -q slice/v1/x
  commit_here on-branch
  [ "$status" -eq 0 ]
  [[ $stderr != *"shipit:"* ]]
  [ "$(git rev-parse HEAD)" != "$head" ]
  cd "$REPO"
  git switch -q -c plain/y
  commit_here on-plain
  [ "$status" -eq 0 ]
  [ -z "$stderr" ]
}

@test "pre-commit: a maker whose slice is not known is warned, and a resumed maker too" {
  local tree
  start_maker t2 slice/v1/x
  tree=$(agent_tree a2)
  maker_started a2 "$tree"
  cd "$tree"
  commit_here unknown
  [ "$status" -eq 0 ]
  [ "$stderr" = "shipit: not checked: this maker's slice branch is not known; start it again with run_in_background (docs/claude-code.md, Parallel makers)" ]
  tree=$(agent_tree a3)
  cd "$tree"
  git switch -q slice/v1/x
  commit_here unpaired
  [ "$status" -eq 0 ]
  [ "$stderr" = "shipit: not checked: no maker record names this worktree, but a maker was started for slice/v1/x (docs/claude-code.md, Parallel makers)" ]
  cd "$REPO"
  launched t2 a2 slice/v1/x
  maker_started a2 "$REPO"
  [ "$(jq -r '.hookSpecificOutput.hookEventName' <<<"$output")" = SubagentStart ]
  [ "$(jq -r '.hookSpecificOutput.additionalContext' <<<"$output")" = "ShipIt: not checked: agent a2 is an isolated shipit:maker started again outside its worktree; stop and tell the lead to start a new maker (docs/claude-code.md, Parallel makers)" ]
}

@test "pre-commit: a known maker on a detached HEAD is warned, not refused" {
  local tree
  start_maker t4 slice/v1/x
  tree=$(agent_tree a4)
  maker_started a4 "$tree"
  launched t4 a4 slice/v1/x
  cd "$tree"
  git switch -q --detach
  commit_here rebase-stop
  [ "$status" -eq 0 ]
  [ "$stderr" = "shipit: not checked: HEAD is detached in this maker's worktree, so its commit cannot be matched to its slice branch slice/v1/x (docs/claude-code.md, Parallel makers)" ]
}

@test "pre-commit: a maker started outside an agent worktree is no record, and its resume prints nothing" {
  local call
  call=$(agent_input "$REPO" shipit:maker "work" '{"model":"sonnet","effort":"high","run_in_background":true}' | jq -c '.tool_use_id = "t5"')
  run_hook claude-agent-count "$(jq -c '.hook_event_name = "PostToolUse" | .tool_response = {status: "async_launched", agentId: "n1"}' <<<"$call")" "$REPO"
  [ -z "$output" ]
  mkdir -p "$REPO/.shipit/wt/x"
  maker_started n1 "$REPO/.shipit/wt/x"
  [ -z "$output" ]
  maker_started n1 "$REPO/.shipit/wt/x"
  [ -z "$output" ]
  [ ! -e "$(makers_log)" ] || ! grep -E '"event":"(launched|maker)"[^}]*"n1"' "$(makers_log)"
}

@test "pre-commit: a launch that failed no longer leaves its start unpaired" {
  local tree
  start_maker t6 slice/v1/x
  run_hook claude-agent-count "$(maker_call t6 slice/v1/x | jq -c '.hook_event_name = "PostToolUseFailure"')" "$REPO"
  [ -z "$output" ]
  tree=$(agent_tree a6)
  cd "$tree"
  git switch -q slice/v1/x
  commit_here after-failure
  [ "$status" -eq 0 ]
  [ -z "$stderr" ]
}

@test "pre-commit: the self-check says so when the worktree's pre-commit hook has no shipit line" {
  local tree
  tree=$(agent_tree a7)
  cd "$tree"
  run --separate-stderr "$SHIPIT_BIN" pre-commit
  [ "$status" -eq 0 ]
  [ -z "$stderr" ]
  git config core.hooksPath .no-hooks
  run --separate-stderr "$SHIPIT_BIN" pre-commit
  [ "$status" -eq 0 ]
  [ "$stderr" = "shipit: not checked: the pre-commit hook of this worktree has no shipit pre-commit line, so a commit here may not be checked (docs/claude-code.md, Parallel makers)" ]
}

# stub_case <stub text> <config file> <config text>: the hook file git runs is a generated stub; the
# self-check in an agent worktree warns until the committed config holds the shipit entry.
stub_case() {
  local tree hook
  hook=$(git -C "$REPO" rev-parse --path-format=absolute --git-path hooks/pre-commit)
  printf '%s\n' "$1" >"$hook"
  chmod +x "$hook"
  tree=$(agent_tree stub)
  cd "$tree"
  run --separate-stderr "$SHIPIT_BIN" pre-commit
  [ "$status" -eq 0 ]
  [[ $stderr == *"has no shipit pre-commit line"* ]]
  cd "$REPO"
  printf '%s\n' "$3" >"$2"
  git add "$2"
  git commit -q -n -m "the config"
  git worktree remove --force "$tree"
  tree=$(agent_tree stub2)
  cd "$tree"
  run --separate-stderr "$SHIPIT_BIN" pre-commit
  [ "$status" -eq 0 ]
  [ -z "$stderr" ]
}

@test "pre-commit: the pre-commit framework's stub is judged by the committed config" {
  stub_case $'#!/usr/bin/env bash\n# File generated by pre-commit: https://pre-commit.com' .pre-commit-config.yaml "$(cat "$SHIPIT_SRC/data/hooks-snippets/pre-commit-commit.yml")"
}

@test "pre-commit: a commit line in a committed lefthook-local.yml is seen" {
  stub_case $'#!/bin/sh\n# lefthook\ncall_lefthook run "pre-commit" "$@"' lefthook-local.yml "$(cat "$SHIPIT_SRC/data/hooks-snippets/lefthook-commit.yml")"
}

@test "pre-commit: lefthook's stub is judged by the committed config" {
  stub_case $'#!/bin/sh\n# lefthook\ncall_lefthook run "pre-commit" "$@"' lefthook.yml "$(cat "$SHIPIT_SRC/data/hooks-snippets/lefthook-commit.yml")"
}

@test "pre-commit: a commit on the base branch is refused, a branch of its own and a fast-forward pass" {
  local head
  head=$(git -C "$REPO" rev-parse HEAD)
  cd "$REPO"
  commit_here on-base
  [ "$status" -ne 0 ]
  [[ $stderr == *"shipit: this is the base branch main, which only moves by fast-forward; make the change on a branch of its own: git switch -c plain/<name>"* ]]
  [ "$(git rev-parse HEAD)" = "$head" ]
  git switch -q -c plain/x
  commit_here on-plain
  [ "$status" -eq 0 ]
  [[ $stderr != *"shipit:"* ]]
  git switch -q main
  run --separate-stderr git merge --ff-only plain/x
  [ "$status" -eq 0 ]
}
