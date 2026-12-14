#!/usr/bin/env bats

bats_require_minimum_version 1.5.0
load helpers
load claude-helpers

# A repo on main with the slice branch slice/v1/x, checked out, one commit ahead of main. Its
# setup has no check commands, so that shipit check is instant. The agent cap needs a data folder.
setup() {
  REPO=$(shipit_repo)
  export CLAUDE_PLUGIN_DATA="$BATS_TEST_TMPDIR/plugin-data"
  cd "$REPO" || return 1
  git checkout -q -b slice/v1/x
  printf 'work\n' >work.txt
  git add work.txt
  git commit -q -m "work"
}

# model_of <subagent_type>: a model of that role's list in the 0.1.0 fixture, or nothing.
model_of() {
  case $1 in
    shipit:work-reviewer | shipit:tester) printf 'opus\n' ;;
    shipit:plan-reviewer) printf 'fable\n' ;;
    *) ;;
  esac
}

# agent <subagent_type> <prompt> [folder]: the gates on an Agent call in the repo, on a listed model;
# a work reviewer is started in a worktree of its own.
agent() {
  local model extra='{}'
  model=$(model_of "$1")
  [[ -z $model ]] || extra="{\"model\": \"$model\"}"
  [[ $1 != shipit:work-reviewer ]] || extra=$(jq -c '. + {isolation: "worktree"}' <<<"$extra")
  run_hook claude-agent-gate "$(agent_input "$REPO" "$1" "$2" "$extra")" "${3:-}"
}

# reviewer_isolation: the refusal of a work reviewer started without isolation.
reviewer_isolation() {
  printf '%s\n' 'ShipIt: start shipit:work-reviewer with isolation "worktree": it reviews in a worktree of its own and takes the change there with git switch --detach <commit> (docs/claude-code.md, The gates).'
}

receipt() {
  "$SHIPIT_BIN" check >/dev/null 2>&1
}

# admitted: the last start was not denied; it may carry a note for the lead.
admitted() {
  [ "$(decision)" != deny ]
}

common() {
  git -C "$REPO" rev-parse --path-format=absolute --git-common-dir
}

# record: the admitted lines of the agent record, without their times.
record() {
  local log
  log="$(common)/shipit-makers.jsonl"
  [ ! -e "$log" ] || jq -c 'select(.event == "admitted") | del(.time)' "$log"
}

# note <slice> <text>: a note in the logbook of goal v1, as shipit log writes it.
note() {
  local dir
  dir="$(common)/shipit/goals/v1"
  mkdir -p "$dir"
  jq -cn --arg slice "$1" --arg text "$2" \
    '{slice: $slice, event: "note", text: $text, time: "2026-11-29T00:00:00Z", tool: "shipit 0.2.0"}' >>"$dir/logbook.jsonl"
}

# start_as <tool_use_id> <cwd> <subagent_type> <prompt> [<json-object>]: the gate on that call.
start_as() {
  run_hook claude-agent-gate "$(agent_input "$2" "$3" "$4" "${5:-}" | jq -c --arg id "$1" '.tool_use_id = $id')"
}

# up <agent_id>, down <agent_id>: the agent of the last admitted start is up (its reservation
# becomes the agent), or has ended.
up() {
  run_hook claude-agent-count "$(hook_input "$(jq -cn --arg cwd "$REPO" --arg agent "$1" \
    '{hook_event_name: "SubagentStart", cwd: $cwd, agent_id: $agent}')")"
  [ -z "$output" ]
}

down() {
  run_hook claude-agent-count "$(hook_input "$(jq -cn --arg cwd "$REPO" --arg agent "$1" \
    '{hook_event_name: "SubagentStop", cwd: $cwd, agent_id: $agent}')")"
  [ -z "$output" ]
}

# isolated_maker <tool_use_id> <slice branch>: the gate on an isolated maker for that branch.
isolated_maker() {
  start_as "$1" "$REPO" shipit:maker "shipit-branch: $2" '{"model":"sonnet","effort":"high","isolation":"worktree"}'
}

# starts: the branches of the start lines of the record, in order.
starts() {
  local log
  log="$(common)/shipit-makers.jsonl"
  [ ! -e "$log" ] || jq -r 'select(.event == "start") | .branch' "$log"
}

@test "work-reviewer with a receipt passes" {
  receipt
  agent shipit:work-reviewer $'shipit-branch: slice/v1/x\nReview it.'
  admitted
  agent shipit:tester $'shipit-branch: slice/v1/x\nDrive it.'
  admitted
}

@test "work-reviewer without a receipt is denied and names shipit check" {
  agent shipit:work-reviewer $'shipit-branch: slice/v1/x\nReview it.'
  [ "$(decision)" = deny ]
  [[ $(reason) == "ShipIt: shipit:work-reviewer needs a check receipt: "*'Run "shipit check" on slice/v1/x, then start it again.' ]]
  [[ $(reason) == *"run shipit check"* ]]
}

@test "plan-reviewer passes with no receipt" {
  agent shipit:plan-reviewer "Review the build plan."
  admitted
  agent general-purpose "Anything."
  [ -z "$output" ]
}

@test "no branch line: without isolation the working copy's receipt is judged, then the isolation; an isolated reviewer is asked to name the slice" {
  local plain='{"model":"opus"}'
  receipt
  run_hook claude-agent-gate "$(agent_input "$REPO" shipit:work-reviewer "Review it." "$plain")"
  [ "$(decision)" = deny ]
  [ "$(reason)" = "$(reviewer_isolation)" ]
  agent shipit:work-reviewer "Review it."
  [ "$(decision)" = deny ]
  [[ $(reason) == "ShipIt: name the slice: "* ]]
  printf 'more\n' >>work.txt
  run_hook claude-agent-gate "$(agent_input "$REPO" shipit:work-reviewer "Review it." "$plain")"
  [ "$(decision)" = deny ]
  [[ $(reason) == *'Run "shipit check" on this working copy, then start it again.' ]]
}

@test "agent gate: a work reviewer starts only with isolation, after its receipt is judged" {
  local prompt=$'shipit-branch: slice/v1/x\nReview it.'
  start_as t1 "$REPO" shipit:work-reviewer "$prompt" '{"model":"opus"}'
  [ "$(decision)" = deny ]
  [[ $(reason) == 'ShipIt: shipit:work-reviewer needs a check receipt: '* ]]
  receipt
  start_as t2 "$REPO" shipit:work-reviewer "$prompt" '{"model":"opus"}'
  [ "$(decision)" = deny ]
  [ "$(reason)" = "$(reviewer_isolation)" ]
  [ -z "$(record)" ]
  start_as t3 "$REPO" shipit:work-reviewer "$prompt" '{"model":"opus","isolation":"worktree"}'
  admitted
  [ "$(record | jq -r .call)" = t3 ]
}

@test "agent gate: an isolated work reviewer with no shipit-branch line starts with no receipt" {
  start_as t0 "$REPO" shipit:work-reviewer "Review it." '{"model":"opus","isolation":"worktree"}'
  [ "$(decision)" = deny ]
  [ "$(reason)" = 'ShipIt: name the slice: add a line "shipit-branch: <branch>" to the prompt of shipit:work-reviewer.' ]
  git checkout -q main
  start_as t1 "$REPO" shipit:work-reviewer "Review it." '{"model":"opus","isolation":"worktree"}'
  admitted
  [ "$(record | jq -c '[.call, .goal, .slice]')" = '["t1",null,null]' ]
}

@test "agent gate: a maker without isolation never starts in the main working copy, even on a slice branch" {
  [ "$(git -C "$REPO" branch --show-current)" = slice/v1/x ]
  run_hook claude-agent-gate "$(agent_input "$REPO" shipit:maker "Make it." '{"model":"sonnet","effort":"high"}')"
  [ "$(decision)" = deny ]
  [ "$(reason)" = 'ShipIt: start shipit:maker with isolation "worktree" and a line "shipit-branch: <slice branch>" in its prompt, or from a session opened in the slice'"'"'s worktree (docs/claude-code.md, Parallel makers).' ]
  ln -s "$REPO" "$BATS_TEST_TMPDIR/link"
  run_hook claude-agent-gate "$(agent_input "$BATS_TEST_TMPDIR/link" shipit:maker "Make it." '{"model":"sonnet","effort":"high"}')"
  [ "$(decision)" = deny ]
  [ "$(reason)" = 'ShipIt: start shipit:maker with isolation "worktree" and a line "shipit-branch: <slice branch>" in its prompt, or from a session opened in the slice'"'"'s worktree (docs/claude-code.md, Parallel makers).' ]
  git init -q --separate-git-dir "$BATS_TEST_TMPDIR/sep.git" "$REPO"
  run_hook claude-agent-gate "$(agent_input "$REPO" shipit:maker "Make it." '{"model":"sonnet","effort":"high"}')"
  [ "$(decision)" = deny ]
  [ "$(reason)" = 'ShipIt: start shipit:maker with isolation "worktree" and a line "shipit-branch: <slice branch>" in its prompt, or from a session opened in the slice'"'"'s worktree (docs/claude-code.md, Parallel makers).' ]
}

@test "no branch line on main is denied naming shipit-branch" {
  git checkout -q main
  run_hook claude-agent-gate "$(agent_input "$REPO" shipit:work-reviewer "Review it." '{"model":"opus"}')"
  [ "$(decision)" = deny ]
  [[ $(reason) == "ShipIt: name the slice: add a line \"shipit-branch: <branch>\" to the prompt of shipit:work-reviewer." ]]
}

@test "with the branch line an uncommitted change in cwd does not matter" {
  receipt
  printf 'more\n' >>work.txt
  agent shipit:work-reviewer $'shipit-branch: slice/v1/x\nReview it.'
  admitted
  git checkout -q -- work.txt
  git checkout -q main
  printf 'untracked\n' >untracked.txt
  agent shipit:work-reviewer $'shipit-branch: slice/v1/x\nReview it.'
  admitted
}

@test "shipit-branch must name a local slice branch" {
  receipt
  git tag slice/v1/tagged
  git branch feature-x
  local branch
  for branch in HEAD main feature-x slice/v1/tagged slice/v1/missing origin/main "HEAD~1" "--all"; do
    agent shipit:work-reviewer "shipit-branch: $branch"
    [ "$(decision)" = deny ]
    [[ $(reason) == "ShipIt: \"shipit-branch: $branch\" must name a local slice branch, not a base branch or another revision." ]]
  done
  agent shipit:work-reviewer $'shipit-branch: slice/v1/x\nshipit-branch: main'
  [ "$(decision)" = deny ]
  [[ $(reason) == "ShipIt: the agent cannot start: the prompt names two branches." ]]
}

@test "bad stdin in a ShipIt project denies, and outside one allows" {
  run --separate-stderr bash -c 'cd "$1" && CLAUDE_PROJECT_DIR="$2" exec "$3" claude-agent-gate <<<"not json"' \
    _ "$BATS_TEST_TMPDIR" "$REPO" "$SHIPIT_BIN"
  [ "$status" -eq 0 ]
  [ "$(decision)" = deny ]
  [[ $(reason) == "ShipIt: the agent cannot start: "* ]]
  run --separate-stderr bash -c 'cd "$1" && unset CLAUDE_PROJECT_DIR && exec "$2" claude-agent-gate <<<"not json"' _ "$REPO" "$SHIPIT_BIN"
  [ "$status" -eq 0 ]
  [ "$(decision)" = deny ]
  [[ $(reason) == "ShipIt: the agent cannot start: "* ]]
  run_hook claude-agent-gate "not json"
  [ -z "$output" ]
}

@test "outside a ShipIt project every agent starts" {
  local plain="$BATS_TEST_TMPDIR/plain"
  git init -q "$plain"
  run_hook claude-agent-gate "$(agent_input "$plain" shipit:work-reviewer "Review it.")" "$plain"
  [ -z "$output" ]
  run_hook claude-agent-gate "$(agent_input "$plain" shipit:work-reviewer "Review it." '{"isolation":"worktree"}')" "$plain"
  [ -z "$output" ]
}

@test "the review gate answers in under one second" {
  local start end input
  input=$(agent_input "$REPO" shipit:work-reviewer $'shipit-branch: slice/v1/x\nReview it.' '{"model":"opus","isolation":"worktree"}')
  start=$(date +%s%N)
  run_hook claude-agent-gate "$input"
  end=$(date +%s%N)
  [ "$(decision)" = deny ]
  [ $(((end - start) / 1000000)) -lt 1000 ]
  receipt
  start=$(date +%s%N)
  run_hook claude-agent-gate "$input"
  end=$(date +%s%N)
  admitted
  [ $(((end - start) / 1000000)) -lt 1000 ]
}

@test "a setup file that is not committed asks to commit it" {
  local fresh="$BATS_TEST_TMPDIR/fresh"
  mkdir -p "$fresh/.config"
  git -C "$fresh" init -q -b main
  valid_setup >"$fresh/.config/shipit.toml"
  run_hook claude-agent-gate "$(agent_input "$fresh" general-purpose "Look around.")" "$fresh"
  [ "$(decision)" = deny ]
  [[ $(reason) == "ShipIt: the agent cannot start: the setup file .config/shipit.toml is not committed"*"commit it first." ]]
  run_hook claude-agent-gate "$(agent_input "$fresh" shipit:reader "Read it." '{"model":"haiku"}')" "$fresh"
  [ "$(decision)" = deny ]
  [[ $(reason) == "ShipIt: the agent cannot start: the setup file .config/shipit.toml is not committed"*"commit it first." ]]
  [ ! -e "$BATS_TEST_TMPDIR/plugin-data" ]
}

@test "agent gate: a maker starts on a slice branch at the setup's maker rank" {
  local wt="$BATS_TEST_TMPDIR/wt" rank='"model": "sonnet", "effort": "high"' denied
  denied='ShipIt: start shipit:maker with isolation "worktree" and a line "shipit-branch: <slice branch>" in its prompt, or from a session opened in the slice'"'"'s worktree (docs/claude-code.md, Parallel makers).'
  git checkout -q main
  git worktree add -q -b slice/v1/w "$wt"
  # the call's own cwd is not trusted: this Claude Code ignores it, so only the session's folder counts
  run_hook claude-agent-gate "$(agent_input "$REPO" shipit:maker "Make it." "{$rank, \"cwd\": \"$wt\"}")"
  [ "$(decision)" = deny ]
  [ "$(reason)" = "$denied" ]
  run_hook claude-agent-gate "$(agent_input "$wt" shipit:maker "Make it." "{$rank, \"cwd\": \"$REPO\"}")"
  admitted
  run_hook claude-agent-gate "$(agent_input "$REPO" shipit:maker "Make it." "{$rank}")"
  [ "$(decision)" = deny ]
  [ "$(reason)" = "$denied" ]
  run_hook claude-agent-gate "$(agent_input "$REPO" shipit:maker "Make it." "{$rank, \"cwd\": \"$REPO\"}")"
  [ "$(decision)" = deny ]
  [ "$(reason)" = "$denied" ]
  run_hook claude-agent-gate "$(agent_input "$wt" shipit:maker "Make it." "{$rank}")"
  admitted
  run_hook claude-agent-gate "$(agent_input "$REPO" shipit:reader "Read it." '{"model":"haiku"}')"
  admitted
  local extra not_listed
  not_listed='ShipIt: start shipit:maker on a model of the setup'"'"'s maker list (agents.roles.maker.models: sonnet), or on the default (sonnet:high), or ask the owner once; when the owner names a model for this one run, log it first: shipit log <slice> note --text "owner model: maker <model>:<effort>".'
  for extra in '"model": "opus", "effort": "high"' '"effort": "high"' '"model": "fable", "effort": "low"'; do
    run_hook claude-agent-gate "$(agent_input "$wt" shipit:maker "Make it." "{$extra}")"
    [ "$(decision)" = deny ]
    [ "$(reason)" = "$not_listed" ]
  done
  # any effort of a listed model passes: the receipts name the model
  for extra in '"model": "sonnet", "effort": "low"' '"model": "sonnet"'; do
    run_hook claude-agent-gate "$(agent_input "$wt" shipit:maker "Make it." "{$extra}")"
    admitted
  done
  # a maker list of fable alone
  write_setup "$(fixture_with 'gate.check=[]' 'agents.roles.maker.models=["fable"]' 'agents.roles.maker.default="fable:high"')"
  run_hook claude-agent-gate "$(agent_input "$wt" shipit:maker "Make it." '{"model": "opus", "effort": "high"}')"
  [ "$(decision)" = deny ]
  run_hook claude-agent-gate "$(agent_input "$wt" shipit:maker "Make it." '{"model": "fable", "effort": "high"}')"
  admitted
  run_hook claude-agent-gate "$(agent_input "$wt" shipit:maker "Make it." "{$rank}")"
  [ "$(decision)" = deny ]
  [[ $(reason) == *'(agents.roles.maker.models: fable)'* ]]
}

@test "agent gate: an isolated maker needs a shipit-branch line naming a local slice branch" {
  local call='{"model":"sonnet","effort":"high","isolation":"worktree"}'
  git -C "$REPO" checkout -q main
  run_hook claude-agent-gate "$(agent_input "$REPO" shipit:maker "Make it." "$call")"
  [ "$(decision)" = deny ]
  [ "$(reason)" = 'ShipIt: name the slice: add a line "shipit-branch: <branch>" to the prompt of shipit:maker.' ]
  run_hook claude-agent-gate "$(agent_input "$REPO" shipit:maker "shipit-branch: main" "$call")"
  [ "$(decision)" = deny ]
  [ "$(reason)" = 'ShipIt: "shipit-branch: main" must name a local slice branch, not a base branch or another revision.' ]
}

@test "agent gate: a role starts only on a model of its list or its risky choice" {
  receipt
  local prompt=$'shipit-branch: slice/v1/x\nReview it.'
  run_hook claude-agent-gate "$(agent_input "$REPO" shipit:work-reviewer "$prompt" '{"model":"fable","effort":"high","isolation":"worktree"}')"
  [ "$(decision)" = deny ]
  [ "$(reason)" = 'ShipIt: start shipit:work-reviewer on a model of the setup'"'"'s informed_review list (agents.roles.informed_review.models: opus), or on the default (opus:high), or ask the owner once; when the owner names a model for this one run, log it first: shipit log <slice> note --text "owner model: informed_review <model>:<effort>". For the blind review, write second_opinion as the role in the label.' ]
  run_hook claude-agent-gate "$(agent_input "$REPO" shipit:work-reviewer "$prompt" '{"model":"opus","effort":"low","isolation":"worktree"}')"
  [ "$(decision)" != deny ]
  # a type that is no role is never checked
  run_hook claude-agent-gate "$(agent_input "$REPO" general-purpose "Look." '{"model":"fable"}')"
  [ -z "$output" ]
  # the base setup's list admits fable at any effort
  git checkout -q main
  write_setup "$(ranges_with 'gate.check=[]')"
  git checkout -q slice/v1/x
  run_hook claude-agent-gate "$(agent_input "$REPO" shipit:work-reviewer "$prompt" '{"model":"fable","effort":"low","isolation":"worktree"}')"
  [ "$(decision)" != deny ]
  # the base setup is the word, not the slice's: a slice cannot widen its own list
  git checkout -q main
  write_setup "$(fixture_with 'gate.check=[]')"
  git checkout -q slice/v1/x
  write_setup "$(ranges_with 'gate.check=[]' 'agents.roles.reader.models=["haiku", "sonnet", "fable"]')"
  run_hook claude-agent-gate "$(agent_input "$REPO" shipit:reader "Read it." '{"model":"fable"}')"
  [ "$(decision)" = deny ]
  [[ $(reason) == *'(agents.roles.reader.models: haiku)'* ]]
}

@test "agent gate: a blind review with no place reads the second_opinion list from its two-part label" {
  git checkout -q main
  write_setup "$(ranges_with 'gate.check=[]' 'agents.roles.second_opinion.models=["fable"]' 'agents.roles.second_opinion.default="fable:high"')"
  git checkout -q -b feature
  printf "more\n" >feature.txt
  git add feature.txt
  git commit -q -m feature
  receipt
  start_as t1 "$REPO" shipit:work-reviewer "Review it." '{"model":"opus","effort":"high","isolation":"worktree","description":"second_opinion·opus:high"}'
  [ "$(decision)" = deny ]
  [[ $(reason) == *"the setup's second_opinion list (agents.roles.second_opinion.models: fable"* ]]
  [ -z "$(record)" ]
}

@test "agent gate: the owner's model for one run admits one start, logged first as a note" {
  local wt="$REPO/.shipit/wt/v1/w" opus='{"model":"opus","effort":"low"}' refused
  refused='ShipIt: start shipit:maker on a model of the setup'"'"'s maker list (agents.roles.maker.models: sonnet), or on the default (sonnet:high), or ask the owner once; when the owner names a model for this one run, log it first: shipit log <slice> note --text "owner model: maker <model>:<effort>".'
  git checkout -q main
  git worktree add -q -b slice/v1/w "$wt"
  start_as t1 "$wt" shipit:maker "Make it." "$opus"
  [ "$(decision)" = deny ]
  [ "$(reason)" = "$refused" ]
  [ ! -e "$CLAUDE_PLUGIN_DATA/agents" ]
  [ -z "$(record)" ]
  note w "owner model: maker opus:high"
  start_as t1 "$wt" shipit:maker "Make it." "$opus"
  admitted
  up a1
  [ "$(record | jq -r .owner_model)" = true ]
  start_as t2 "$wt" shipit:maker "Make it." "$opus"
  [ "$(decision)" = deny ]
  [ "$(reason)" = "$refused" ]
  note x "owner model: maker opus:high"
  start_as t3 "$wt" shipit:maker "Make it." "$opus"
  [ "$(decision)" = deny ]
  note w "owner model: maker opus:high"
  start_as t3 "$wt" shipit:maker "Make it." "$opus"
  admitted
  up a3
  start_as t4 "$wt" shipit:maker "Make it." "$opus"
  [ "$(decision)" = deny ]
  [ "$(record | wc -l)" -eq 2 ]
  # an isolated maker takes its place from the branch line
  note w "owner model: maker opus:high"
  start_as t5 "$REPO" shipit:maker "shipit-branch: slice/v1/w" '{"model":"opus","effort":"low","isolation":"worktree"}'
  admitted
  [ "$(record | tail -n 1 | jq -r '.slice')" = w ]
  [ "$(record | wc -l)" -eq 3 ]
}

@test "agent gate: eight starts at once from eight sessions on one owner note admit exactly one" {
  local wt="$BATS_TEST_TMPDIR/wt" go="$BATS_TEST_TMPDIR/go" input i admitted_count=0
  git checkout -q main
  git worktree add -q -b slice/v1/w "$wt"
  note w "owner model: maker opus:high"
  input=$(agent_input "$wt" shipit:maker "Make it." '{"model":"opus","effort":"low"}')
  for i in $(seq 1 8); do
    (
      jq -c --arg id "t$i" --arg session "s$i" '.tool_use_id = $id | .session_id = $session' <<<"$input" >"$BATS_TEST_TMPDIR/in.$i"
      until [[ -e $go ]]; do :; done
      cd "$wt" && "$SHIPIT_BIN" claude-agent-gate <"$BATS_TEST_TMPDIR/in.$i" >"$BATS_TEST_TMPDIR/out.$i"
    ) &
  done
  sleep 0.5
  touch "$go"
  wait
  for i in $(seq 1 8); do
    if ! jq -e '.hookSpecificOutput.permissionDecision == "deny"' "$BATS_TEST_TMPDIR/out.$i" >/dev/null 2>&1; then
      admitted_count=$((admitted_count + 1))
    fi
  done
  [ "$admitted_count" -eq 1 ]
  [ "$(record | wc -l)" -eq 1 ]
}

@test "agent gate: a wrong label is told to the lead, never refused" {
  local isolated='"model":"sonnet","effort":"high","isolation":"worktree"'
  receipt
  git checkout -q main
  told() {
    jq -e '.hookSpecificOutput | has("permissionDecision") or has("updatedInput") | not' <<<"$output" >/dev/null
    [ "$(jq -r '.hookSpecificOutput.additionalContext' <<<"$output")" = "$1" ]
  }
  start_as m1 "$REPO" shipit:maker "shipit-branch: slice/v1/x" "{$isolated}"
  told "ShipIt: this agent's label is v1·x·maker·sonnet:high; give it as the description of the Agent call next time."
  up am1
  down am1
  start_as m2 "$REPO" shipit:maker "shipit-branch: slice/v1/x" "{$isolated, \"description\": \"v1·x·maker·sonnet:high\"}"
  [ -z "$output" ]
  up am2
  down am2
  start_as m3 "$REPO" shipit:maker "shipit-branch: slice/v1/x" '{"model":"sonnet","isolation":"worktree"}'
  told "ShipIt: this agent's label is v1·x·maker·sonnet; give it as the description of the Agent call next time."
  up am3
  down am3
  local prompt=$'shipit-branch: slice/v1/x\nReview it.'
  start_as t1 "$REPO" shipit:work-reviewer "$prompt" '{"model":"opus","effort":"high","isolation":"worktree"}'
  told "ShipIt: this agent's label is v1·x·informed_review·opus:high; give it as the description of the Agent call next time. For the blind review, write second_opinion as the role in the label."
  start_as t1 "$REPO" shipit:work-reviewer "$prompt" '{"model":"opus","effort":"high","isolation":"worktree","description":"v9·y·second_opinion·haiku:low"}'
  told "ShipIt: this agent's label is v1·x·second_opinion·opus:high; give it as the description of the Agent call next time."
  start_as t1 "$REPO" shipit:tester "$prompt" '{"model":"fable","effort":"high"}'
  [ "$(decision)" = deny ]
  jq -e '.hookSpecificOutput | has("additionalContext") | not' <<<"$output" >/dev/null
  git checkout -q main
  start_as t1 "$REPO" shipit:plan-reviewer "Review the build plan." '{"model":"fable","effort":"medium","description":"v0-2·roadmap·x·y"}'
  told "ShipIt: this agent's label is v0-2·roadmap·build_plan_reviewer·fable:medium; give it as the description of the Agent call next time."
}

@test "agent gate: each admitted start is recorded with its role, model, effort and label" {
  local prompt=$'shipit-branch: slice/v1/x\nReview it.' log
  receipt
  start_as t1 "$REPO" shipit:work-reviewer "$prompt" '{"model":"opus","effort":"high","isolation":"worktree","description":"v1·x·informed_review·opus:high"}'
  [ -z "$output" ]
  [ "$(record | jq -r '[.call, .role, .model, .effort, .label, .goal, .slice, .owner_model] | map(tostring) | join(" ")')" = "t1 informed_review opus high v1·x·informed_review·opus:high v1 x false" ]
  log="$(common)/shipit-makers.jsonl"
  [[ $(jq -r 'select(.event == "admitted") | .time' "$log") =~ ^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$ ]]
  start_as t2 "$REPO" shipit:tester "$prompt" '{"model":"fable","effort":"high"}'
  [ "$(decision)" = deny ]
  start_as t3 "$REPO" general-purpose "Look." '{"model":"fable"}'
  [ -z "$output" ]
  [ "$(record | wc -l)" -eq 1 ]
  rm -f "$log"
  mkdir "$log"
  start_as t9 "$REPO" shipit:work-reviewer "$prompt" '{"model":"opus","effort":"high","isolation":"worktree"}'
  [ "$(decision)" = deny ]
  [ "$(reason)" = "ShipIt: the agent cannot start: cannot append to $log." ]
  [ ! -e "$CLAUDE_PLUGIN_DATA/agents/s1/r-t9" ]
}

@test "agent gate: an isolated maker starts alone, and no agent starts beside it while it is starting" {
  local alone beside
  alone='ShipIt: start an isolated shipit:maker alone: another agent of this session is still starting, and the worktree hook could not tell them apart. Start it again when that agent is up (at most two minutes) (docs/claude-code.md, Parallel makers).'
  beside='ShipIt: an isolated shipit:maker of this session is still starting; start this agent again when the maker is up (at most two minutes) (docs/claude-code.md, Parallel makers).'
  git branch slice/v1/y
  git checkout -q main
  isolated_maker m1 slice/v1/x
  admitted
  isolated_maker m2 slice/v1/y
  [ "$(decision)" = deny ]
  [ "$(reason)" = "$alone" ]
  start_as g1 "$REPO" general-purpose "Look."
  [ "$(decision)" = deny ]
  [ "$(reason)" = "$beside" ]
  up a1
  isolated_maker m2 slice/v1/y
  admitted
  start_as g1 "$REPO" general-purpose "Look."
  [ "$(decision)" = deny ]
  [ "$(reason)" = "$beside" ]
  up a2
  start_as g1 "$REPO" general-purpose "Look."
  [ -z "$output" ]
  [ "$(starts)" = $'slice/v1/x\nslice/v1/y' ]
}

@test "agent gate: a maker started at once with other agents of its session starts alone" {
  local go="$BATS_TEST_TMPDIR/go" i admitted_count=0 maker_in=false
  git checkout -q main
  write_setup "$(fixture_with 'gate.check=[]')"$'\n[agents.parallel]\nagents = 100'
  agent_input "$REPO" shipit:maker "shipit-branch: slice/v1/x" '{"model":"sonnet","effort":"high","isolation":"worktree"}' |
    jq -c '.tool_use_id = "m1"' >"$BATS_TEST_TMPDIR/in.0"
  for i in 1 2 3 4; do
    agent_input "$REPO" general-purpose "Look." '{"isolation":"worktree"}' |
      jq -c --arg id "g$i" '.tool_use_id = $id' >"$BATS_TEST_TMPDIR/in.$i"
  done
  for i in 0 1 2 3 4; do
    (
      until [[ -e $go ]]; do :; done
      cd "$REPO" && "$SHIPIT_BIN" claude-agent-gate <"$BATS_TEST_TMPDIR/in.$i" >"$BATS_TEST_TMPDIR/out.$i"
    ) &
  done
  sleep 0.5
  touch "$go"
  wait
  for i in 0 1 2 3 4; do
    if ! jq -e '.hookSpecificOutput.permissionDecision == "deny"' "$BATS_TEST_TMPDIR/out.$i" >/dev/null 2>&1; then
      admitted_count=$((admitted_count + 1))
      [[ $i -ne 0 ]] || maker_in=true
    fi
  done
  if [[ $maker_in == true ]]; then
    [ "$admitted_count" -eq 1 ]
    [ "$(starts | wc -l)" -eq 1 ]
  else
    [ -z "$(starts)" ]
  fi
}

@test "agent gate: an isolated maker is refused while another working copy holds its slice branch" {
  [ "$(git -C "$REPO" branch --show-current)" = slice/v1/x ]
  isolated_maker m1 slice/v1/x
  [ "$(decision)" = deny ]
  [ "$(reason)" = "ShipIt: the agent cannot start: slice/v1/x is checked out in $REPO; a maker works only in the slice's worktree $REPO/.shipit/wt/v1/x: switch that working copy to another branch first." ]
  [ -z "$(starts)" ]
  git checkout -q main
  isolated_maker m1 slice/v1/x
  admitted
  [ "$(starts)" = slice/v1/x ]
}

@test "agent gate: a second isolated maker of a slice is refused while the first still runs" {
  git checkout -q main
  isolated_maker m1 slice/v1/x
  admitted
  run_hook claude-agent-count "$(hook_input "$(jq -cn --arg cwd "$REPO" \
    '{hook_event_name: "PostToolUse", cwd: $cwd, tool_name: "Agent", tool_use_id: "m1", tool_input: {subagent_type: "shipit:maker", isolation: "worktree", prompt: "shipit-branch: slice/v1/x"}, tool_response: {agentId: "a1"}}')")"
  up a1
  isolated_maker m2 slice/v1/x
  [ "$(decision)" = deny ]
  [ "$(reason)" = "ShipIt: a maker of slice/v1/x is still running in the slice's worktree; start the next maker of this slice when it has ended (docs/claude-code.md, Parallel makers)." ]
  down a1
  isolated_maker m2 slice/v1/x
  admitted
}

# worktree_hook <session> <name> [folder]: a WorktreeCreate event run from the folder (default: the
# repo); the hook gives no JSON, so the status, the path in $output and $stderr are read as they come.
worktree_hook() {
  local event
  event=$(hook_input "$(jq -cn --arg cwd "${3:-$REPO}" --arg session "$1" --arg name "$2" \
    '{hook_event_name: "WorktreeCreate", cwd: $cwd, session_id: $session, name: $name}')")
  # shellcheck disable=SC2016 # the script is for the inner bash, which expands it
  run --separate-stderr bash -c 'cd "$1" && exec "$2" claude-worktree-create' _ "${3:-$REPO}" "$SHIPIT_BIN" <<<"$event"
}

@test "worktree hook: an isolated maker lands in its slice's worktree, every time" {
  git checkout -q main
  isolated_maker m1 slice/v1/x
  admitted
  worktree_hook s1 agent-a1
  [ "$status" -eq 0 ]
  [ "$output" = "$REPO/.shipit/wt/v1/x" ]
  [ "$(git -C "$output" branch --show-current)" = slice/v1/x ]
  up a1
  down a1
  isolated_maker m2 slice/v1/x
  admitted
  worktree_hook s1 agent-a2
  [ "$status" -eq 0 ]
  [ "$output" = "$REPO/.shipit/wt/v1/x" ]
  [ "$(git worktree list --porcelain | grep -c "^worktree $REPO/.shipit/wt/v1/x\$")" -eq 1 ]
}

@test "worktree hook: any other agent gets the worktree Claude Code would make" {
  local plain="$BATS_TEST_TMPDIR/plain"
  git checkout -q main
  worktree_hook s1 agent-r1
  [ "$status" -eq 0 ]
  [ "$output" = "$REPO/.claude/worktrees/agent-r1" ]
  [ "$(git -C "$output" branch --show-current)" = worktree-agent-r1 ]
  git worktree add -q "$REPO/.shipit/wt/v1/x" slice/v1/x
  worktree_hook s1 agent-r2 "$REPO/.shipit/wt/v1/x"
  [ "$status" -eq 0 ]
  [ "$output" = "$REPO/.claude/worktrees/agent-r2" ]
  git init -q -b main "$plain"
  git -C "$plain" -c user.name=t -c user.email=t@example.invalid commit -q --allow-empty -m init
  worktree_hook s1 agent-r3 "$plain"
  [ "$status" -eq 0 ]
  [ "$output" = "$plain/.claude/worktrees/agent-r3" ]
}

@test "worktree hook: a slice worktree on another branch fails the start and says why" {
  git checkout -q main
  isolated_maker m1 slice/v1/x
  admitted
  git worktree add -q -b other "$REPO/.shipit/wt/v1/x"
  worktree_hook s1 agent-a1
  [ "$status" -ne 0 ]
  [ -z "$output" ]
  [[ $stderr == *"the slice's worktree $REPO/.shipit/wt/v1/x is not on slice/v1/x; switch it back to slice/v1/x there"* ]]
}

# A commit from before the setup file: the repository is still the project's.
old_commit() {
  git commit-tree -m old "$(git hash-object -t tree /dev/null)"
}

# denied_in <folder>: a work reviewer with no isolation and no branch line is refused there; passed_in: the gate says nothing.
denied_in() {
  run_hook claude-agent-gate "$(agent_input "$1" shipit:work-reviewer review '{"model": "opus"}')" "$1"
  [ "$(decision)" = deny ]
}

passed_in() {
  run_hook claude-agent-gate "$(agent_input "$1" shipit:work-reviewer review '{"model": "opus"}')" "$1"
  [ -z "$output" ]
}

@test "a worktree or a checkout from before the setup file is judged as the project" {
  local old wt="$BATS_TEST_TMPDIR/w"
  old=$(old_commit)
  git worktree add -q --detach "$wt" "$old"
  denied_in "$wt"
  git checkout -q --detach "$old"
  [ ! -e .config/shipit.toml ]
  denied_in "$REPO"
}

@test "a repository is a project by its default branch or its store, and not by another branch" {
  local plain="$BATS_TEST_TMPDIR/other"
  git init -q -b main "$plain"
  git -C "$plain" config user.name t
  git -C "$plain" config user.email t@example.invalid
  git -C "$plain" commit -q --allow-empty -m first
  git -C "$plain" checkout -q -b side
  mkdir -p "$plain/.config"
  cp "$REPO/.config/shipit.toml" "$plain/.config/shipit.toml"
  git -C "$plain" add .config
  git -C "$plain" commit -q -m setup
  git -C "$plain" checkout -q main
  # The setup file is on a branch that is not the default: no project.
  passed_in "$plain"
  # On the default branch, a checkout from before it is still the project.
  git -C "$plain" checkout -q --detach
  git -C "$plain" branch -q -f main side
  git -C "$plain" checkout -q --detach "$(git -C "$plain" rev-list --max-parents=0 side)"
  denied_in "$plain"
  # The store folder of the repository makes it one too.
  local store="$BATS_TEST_TMPDIR/store"
  git init -q -b main "$store"
  passed_in "$store"
  mkdir "$store/.git/shipit"
  denied_in "$store"
}

@test "origin's main stands in for the default branch when origin/HEAD is missing and main is gone" {
  git init -q --bare "$BATS_TEST_TMPDIR/remote.git"
  git remote add origin "$BATS_TEST_TMPDIR/remote.git"
  git push -q origin main
  git fetch -q origin
  git symbolic-ref --quiet refs/remotes/origin/HEAD && git remote set-head origin -d
  local old
  old=$(old_commit)
  git checkout -q --detach "$old"
  git branch -q -D main
  denied_in "$REPO"
}
