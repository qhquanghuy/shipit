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

names_text() {
  printf "ShipIt: %s never reads or changes the owner's main working copy or another worktree, and this command names %s; work in its own worktree, or outside the project (docs/claude-code.md, Scratch guard)." "$1" "$2"
}

cdpath_text() {
  printf 'ShipIt: %s never runs cd %s in a command that names CDPATH: the shell may look the folder up there, so ShipIt cannot tell where it runs; write cd ./%s or a full path (docs/claude-code.md, Scratch guard).' "$1" "$2" "$2"
}

# denied_as <command> <text>: a maker's Bash call from its own worktree is refused with the text.
denied_as() {
  call shipit:maker "$OWN" Bash "$(command_input "$1")"
  [ "$(decision)" = deny ] && [ "$(reason)" = "$2" ]
}

passes() {
  call shipit:maker "$OWN" Bash "$(command_input "$1")"
  [ -z "$output" ]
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

@test "scratch guard: a redirect target the shell expands is refused where it may land in the main working copy" {
  local parent=${REPO%/*} name=${REPO##*/}
  denied_as "printf x > $parent/${name%?}?/README.md" "$(write_text shipit:maker "$REPO")"
  denied_as "printf x > $parent/{${name:0:1}..${name:0:1}}${name:1}/README.md" "$(write_text shipit:maker "$REPO")"
  denied_as "printf x > ~nobody/README.md" "$(write_text shipit:maker "$REPO")"
  denied_as "printf x > $REPO/R*.md" "$(write_text shipit:maker "$REPO")"
  passes "printf x > out*.txt"
}

@test "scratch guard: GIT_WORK_TREE, GIT_DIR and --git-dir run git in the folder they name" {
  denied_as "GIT_WORK_TREE=$REPO git checkout -- ." "$(runs_text shipit:maker "$REPO")"
  denied_as "GIT_DIR=$REPO/.git git add ." "$(runs_text shipit:maker "$REPO/.git")"
  denied_as "git --git-dir=$REPO/.git add ." "$(runs_text shipit:maker "$REPO/.git")"
  denied_as "git --git-dir $REPO/.git status" "$(runs_text shipit:maker "$REPO/.git")"
}

@test "scratch guard: in a command that names CDPATH a cd to a bare name is refused" {
  local name=${REPO##*/}
  denied_as "export CDPATH=${REPO%/*}; cd $name && printf x > README.md" "$(cdpath_text shipit:maker "$name")"
  passes "export CDPATH=${REPO%/*}; cd ./src && ls"
}

@test "scratch guard: a readable word that names a path in the main working copy is refused, whatever the program" {
  denied_as "sed -i s/a/b/ $REPO/README.md" "$(names_text shipit:maker "$REPO/README.md")"
  denied_as "rm $REPO/README.md" "$(names_text shipit:maker "$REPO/README.md")"
  denied_as "tee $REPO/README.md" "$(names_text shipit:maker "$REPO/README.md")"
  denied_as "cat ../../../README.md" "$(names_text shipit:maker "$REPO/README.md")"
  denied_as "cp a $REPO/zz" "$(names_text shipit:maker "$REPO/zz")"
  denied_as "dd if=a of=$REPO/zz" "$(names_text shipit:maker "$REPO/zz")"
  denied_as "env git -C $REPO status" "$(names_text shipit:maker "$REPO")"
  denied_as "cat $REPO/R*.md" "$(names_text shipit:maker "$REPO")"
  passes "cat README.md $OWN/README.md /tmp/x"
  passes "git log @{u}.."
  passes "sed -i 's/a.*b/c/' README.md"
}

@test "scratch guard: a link through a folder that does not exist yet and .. is judged where it lands" {
  ln -s "${REPO%/*}/zz/../${REPO##*/}/README.md" "$OWN/lz"
  call shipit:maker "$OWN" Write "$(path_input "$OWN/lz")"
  [ "$(decision)" = deny ]
  [ "$(reason)" = "$(write_text shipit:maker "$REPO/README.md")" ]
}
