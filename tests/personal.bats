#!/usr/bin/env bats

bats_require_minimum_version 1.5.0
load helpers
load claude-helpers

# A plugin data folder for the ledger of the agent gate.
setup() {
  export CLAUDE_PLUGIN_DATA="$BATS_TEST_TMPDIR/plugin-data"
}

# settings <toml>: the personal settings file of this test.
settings() {
  mkdir -p "$XDG_CONFIG_HOME/shipit"
  printf '%s\n' "$1" >"$XDG_CONFIG_HOME/shipit/user.toml"
}

# scout_call <cwd> <tool_use_id> <folder>: the agent gate on a scout started on opus, run from the folder.
scout_call() {
  run_hook claude-agent-gate "$(agent_input "$1" shipit:scout "Look." '{"model":"opus","description":"scout·opus"}' |
    jq -c --arg id "$2" '.tool_use_id = $id')" "$3"
}

@test "personal settings set the default models, the agent cap and the message length of the project the work belongs to, also from a folder that is no git repository, a general model the project does not know is skipped with a line, and a key they cannot set is refused by name" {
  local a b file scratch linked picked
  a=$(shipit_repo)
  b=$(shipit_repo)
  file="$XDG_CONFIG_HOME/shipit/user.toml"
  settings "$(printf '[models]\nmaker = "fable:medium"\nscout = "opus:low"\nlead = "gpt:high"\n[owner]\nmax_lines = 8\n[project."%s".agents.parallel]\nagents = 1' "$a")"
  picked='[.agents.roles.lead.default, .agents.roles.maker.default, .agents.roles.maker.models, .agents.roles.informed_review.default, .owner.max_lines, .owner.status_update_max_lines, .agents.parallel.agents, .agents.roles.scout.default, .agents.roles.scout.escalate_to]'

  mkdir "$a/sub"
  cd "$a/sub"
  run --separate-stderr "$SHIPIT_BIN" setup
  [ "$status" -eq 0 ]
  [ "$stderr" = "$(printf '%s\n%s' \
    "shipit: $file: models.lead is gpt:high, which this project does not know (not in agents.order): skipped, the project's setting is used" \
    "shipit: $file sets agents.roles.maker, agents.roles.informed_review, agents.roles.second_opinion, agents.roles.tester, agents.roles.scout, agents.parallel.agents, owner.max_lines, owner.status_update_max_lines; the team's values are in .config/shipit.toml")" ]
  [ "$(jq -c "$picked" <<<"$output")" = '["opus:high","fable:medium",["sonnet","fable"],"fable:high",8,8,1,"opus:low","opus:medium"]' ]
  [ "$(jq -r 'keys_unsorted | last' <<<"$output")" = source ]

  linked="$BATS_TEST_TMPDIR/linked"
  git -C "$a" worktree add -q "$linked" -b linked
  scratch=$(mktemp -d "$BATS_TEST_TMPDIR/scratch.XXXXXX")
  export CLAUDE_PROJECT_DIR="$scratch"
  scout_call "$linked" t1 "$scratch"
  [ -z "$output" ]
  scout_call "$linked" t2 "$scratch"
  [ "$(decision)" = deny ]
  [[ $(reason) == *"the setup allows 1 ([agents.parallel] agents)"* ]]

  cd "$b"
  run --separate-stderr "$SHIPIT_BIN" setup
  [ "$status" -eq 0 ]
  [ "$(jq -c '[.agents.roles.maker.default, .agents.parallel.agents]' <<<"$output")" = '["fable:medium",10]' ]
  mkdir -p "$HOME/.config/shipit"
  cp "$file" "$HOME/.config/shipit/user.toml"
  run --separate-stderr env -u XDG_CONFIG_HOME "$SHIPIT_BIN" setup
  [ "$status" -eq 0 ]
  [ "$(jq -c '[.agents.roles.maker.default, .agents.parallel.agents]' <<<"$output")" = '["fable:medium",10]' ]

  cd "$a"
  settings "$(printf '[project."%s".models]\nmaker = "gpt:high"' "$a")"
  run --separate-stderr "$SHIPIT_BIN" setup
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: $file: project.\"$a\".models.maker is gpt:high, which this project does not know (not in agents.order): set a model it knows" ]

  settings "$(printf '[models]\nmaker = "fable:medium"\n[gate]\nmax_files = 100')"
  run --separate-stderr "$SHIPIT_BIN" setup
  [ "$status" -eq 2 ]
  [ "$stderr" = "$(printf 'shipit: %s is invalid:\n.gate: unknown key' "$file")" ]
  run --separate-stderr "$SHIPIT_BIN" status
  [ "$status" -eq 2 ]
  [ "$stderr" = "$(printf 'shipit: %s is invalid:\n.gate: unknown key' "$file")" ]
  scout_call "$linked" t3 "$scratch"
  [ "$(decision)" = deny ]
  [[ $(reason) == "ShipIt: the agent cannot start: $file is invalid:"*".gate: unknown key"* ]]

  settings "$(printf '[models]\nmaker = "fable:medium"')"
  run --separate-stderr env SHIPIT_RECHECK=1 "$SHIPIT_BIN" setup
  [ "$status" -eq 0 ]
  [ "$(jq -r .agents.roles.maker.default <<<"$output")" = sonnet:high ]
}
