#!/usr/bin/env bats

bats_require_minimum_version 1.5.0
load helpers
load claude-helpers
load slice-helpers

# A repo on main whose setup has no checks and a cap of 4 agents, and a plugin data folder for the
# ledger.
setup() {
  REPO=$(shipit_repo)
  DATA="$BATS_TEST_TMPDIR/plugin-data"
  export CLAUDE_PLUGIN_DATA="$DATA"
  cd "$REPO" || return 1
  write_setup "$(fixture_with 'gate.check=[]')"$'\n[agents.parallel]\nagents = 4'
}

# lead <tool_use_id> [<goal>·<slice>·]: the cap gate on the start of a slice lead (of demo·alpha· by default), on a
# listed model and with its true label, so that an admitted start prints nothing.
lead() {
  run_hook claude-agent-gate "$(agent_input "$REPO" shipit:slice "Run it." |
    jq -c --arg id "$1" --arg place "${2:-demo·alpha·}" \
      '.tool_use_id = $id | .tool_input += {model: "sonnet", description: "\($place)slice_lead·sonnet"}')"
}

# older <entry>: a running agent that started before any start still in flight.
older() {
  [ -e "$DATA/agents/s1/$1" ]
  date -u -d '10 minutes ago' +%Y-%m-%dT%H:%M:%SZ >"$DATA/agents/s1/$1"
}

# call <tool_use_id> [session]: the cap gate on an Agent call (a role that needs no receipt).
call() {
  run_hook claude-agent-gate "$(agent_input "$REPO" general-purpose "Do it." |
    jq -c --arg id "$1" --arg session "${2:-s1}" '.tool_use_id = $id | .session_id = $session')"
}

# event <name> <json fields>: a bookkeeping event; no tool_name and no tool_input.
event() {
  run_hook claude-agent-count "$(hook_input "$(jq -cn --arg name "$1" --arg cwd "$REPO" \
    --argjson fields "${2:-{\}}" '{hook_event_name: $name, cwd: $cwd} + $fields')")"
}

admitted() {
  [ -z "$output" ]
}

refused() {
  [ "$(decision)" = deny ]
  [[ $(reason) == *"([agents.parallel] agents)"* ]]
}

# fill <n>: n admitted calls, t1…tn.
fill() {
  local i
  for i in $(seq 1 "$1"); do
    call "t$i"
    admitted
  done
}

entries() {
  find "$DATA/agents/${1:-s1}" -type f \( -name 'r-*' -o -name 'a-*' \) -printf '%f\n' | sort
}

# rounds of calls started all at once, each round in a session of its own: the lock is what
# makes the count exact, and a few starts alone could miss a missing lock.
@test "thirty-two agents started at once, ten times: exactly four admitted each time" {
  local round i input go="$BATS_TEST_TMPDIR/go"
  for round in $(seq 1 10); do
    rm -f "$go"
    input=$(agent_input "$REPO" general-purpose "Do it." | jq -c --arg session "round$round" '.session_id = $session')
    for i in $(seq 1 32); do
      (
        jq -c --arg id "t$i" '.tool_use_id = $id' <<<"$input" >"$BATS_TEST_TMPDIR/in.$i"
        until [[ -e $go ]]; do :; done
        "$SHIPIT_BIN" claude-agent-gate <"$BATS_TEST_TMPDIR/in.$i" >"$BATS_TEST_TMPDIR/out.$i"
      ) &
    done
    sleep 0.5
    touch "$go"
    wait
    local empty=0 denied=0
    for i in $(seq 1 32); do
      if [[ ! -s $BATS_TEST_TMPDIR/out.$i ]]; then
        empty=$((empty + 1))
      elif jq -e '.hookSpecificOutput.permissionDecision == "deny" and (.hookSpecificOutput.permissionDecisionReason | contains("[agents.parallel] agents"))' \
        "$BATS_TEST_TMPDIR/out.$i" >/dev/null; then
        denied=$((denied + 1))
      fi
    done
    [ "$empty" -eq 4 ]
    [ "$denied" -eq 28 ]
    [ "$(entries "round$round" | wc -l)" -eq 4 ]
  done
}

@test "a start, then a stop, frees a place" {
  fill 4
  call t5
  refused
  event SubagentStart '{"session_id":"s1","agent_id":"a1"}'
  call t5
  refused
  [ "$(entries | grep -c '^a-')" -eq 1 ]
  [ "$(entries | grep -c '^r-')" -eq 3 ]
  event SubagentStop '{"session_id":"s1","agent_id":"a1"}'
  call t5
  admitted
  event SubagentStop '{"session_id":"s1","agent_id":"nobody"}'
}

@test "a failed Agent call frees its reservation" {
  fill 4
  event PostToolUseFailure '{"session_id":"s1","tool_use_id":"t2"}'
  call t5
  admitted
  call t6
  refused
}

@test "slice leads and other agents have a limit each" {
  write_setup "$(fixture_with 'gate.check=[]')"$'\n[agents.parallel]\nagents = 1\nslices = 1'
  lead t1
  admitted
  call t2
  admitted
  lead t3
  [ "$(decision)" = deny ]
  [[ $(reason) == *"1 slice leads are already running"*"([agents.parallel] slices)"* ]]
  call t4
  refused
  event SubagentStart '{"session_id":"s1","agent_id":"a1","agent_type":"shipit:slice"}'
  lead t5
  [ "$(decision)" = deny ]
  event SubagentStop '{"session_id":"s1","agent_id":"a1"}'
  lead t6
  admitted
  call t7
  refused
}

@test "Stop drops what background_tasks does not list" {
  fill 3
  event SubagentStart '{"session_id":"s1","agent_id":"a1"}'
  event SubagentStart '{"session_id":"s1","agent_id":"a2"}'
  event SubagentStart '{"session_id":"s1","agent_id":"a3"}'
  call t4
  admitted
  [ "$(entries | grep -c '^a-')" -eq 3 ]
  older a-a1
  older a-a2
  event Stop '{"session_id":"s1","background_tasks":[{"type":"subagent","id":"a1"},{"type":"shell","id":"b1"}]}'
  [ "$(entries | grep '^a-')" = $'a-a1\na-a3' ]
  [ "$(entries | grep -c '^r-')" -eq 1 ]
  event Stop '{"session_id":"s1"}'
  [ "$(entries | grep -c '^a-')" -eq 2 ]
}

@test "a Stop after a lost SubagentStop keeps the slice lead that still runs" {
  write_setup "$(fixture_with 'gate.check=[]')"$'\n[agents.parallel]\nslices = 1'
  lead t1
  admitted
  event SubagentStart '{"session_id":"s1","agent_id":"lead1","agent_type":"shipit:slice"}'
  event SubagentStart '{"session_id":"s1","agent_id":"plan1","agent_type":"shipit:planner"}'
  event SubagentStart '{"session_id":"s1","agent_id":"make1","agent_type":"shipit:maker"}'
  older sa-lead1
  older a-plan1
  older a-make1
  event Stop '{"session_id":"s1","background_tasks":[
    {"id":"lead1","type":"subagent","status":"running","description":"d","agent_type":"shipit:slice"},
    {"id":"make1","type":"subagent","status":"running","description":"d","agent_type":"shipit:maker"}]}'
  [ "$(find "$DATA/agents/s1" -name '*a-*' -printf '%f\n' | sort)" = $'a-make1\na-plan1\nsa-lead1' ]
  lead t2
  [ "$(decision)" = deny ]
  [[ $(reason) == *"([agents.parallel] slices)"* ]]
}

@test "a second slice lead of a slice is refused until the first has ended" {
  local text="ShipIt: a slice lead of slice/demo/alpha is still running; wait for it to end, or continue it with SendMessage (docs/claude-code.md, How slices run)."
  add_goal demo
  lead t1 demo·alpha·
  admitted
  lead t2 demo·alpha·
  [ "$(reason)" = "$text" ]
  lead t3 demo·beta·
  admitted
  event PostToolUseFailure '{"session_id":"s1","tool_use_id":"t3"}'
  event SubagentStart '{"session_id":"s1","agent_id":"a1","agent_type":"shipit:slice"}'
  done_call shipit:slice t1 '{"status":"async_launched","agentId":"a1"}'
  lead t4 demo·alpha·
  [ "$(reason)" = "$text" ]
  event SubagentStop '{"session_id":"s1","agent_id":"a1"}'
  lead t5 demo·alpha·
  admitted
}

@test "a slice lead whose slice is unknown is refused, and a shipit-branch line names it before the branch exists" {
  free() {
    run_hook claude-agent-gate "$(agent_input "$REPO" shipit:slice "$1" '{"model": "sonnet", "description": "Run slice demo/alpha"}')"
  }
  free "Run it."
  [ "$(decision)" = deny ]
  [ "$(reason)" = 'ShipIt: name the slice: add a line "shipit-branch: <branch>" to the prompt of shipit:slice.' ]
  [ ! -e "$DATA" ]
  free "shipit-branch: slice/demo/alpha"
  [ "$(decision)" != deny ]
  lead t2 demo·alpha·
  [[ $(reason) == "ShipIt: a slice lead of slice/demo/alpha is still running;"* ]]
}

@test "startup clears the ledger and removes ledgers older than 7 days" {
  fill 1
  mkdir -p "$DATA/agents/old" "$DATA/agents/young"
  date -u -d '8 days ago' +%Y-%m-%dT%H:%M:%SZ >"$DATA/agents/old/started"
  date -u +%Y-%m-%dT%H:%M:%SZ >"$DATA/agents/young/started"
  event SessionStart '{"session_id":"s1","source":"startup"}'
  [ ! -e "$DATA/agents/s1" ]
  [ ! -e "$DATA/agents/old" ]
  [ -d "$DATA/agents/young" ]
}

@test "compact, clear and fork keep the ledger, and a resume drops the agents of the run before" {
  fill 2
  local source
  for source in compact clear fork; do
    event SessionStart "{\"session_id\":\"s1\",\"source\":\"$source\"}"
    [ "$(entries | wc -l)" -eq 2 ]
  done
  call t3
  admitted
  call t4
  admitted
  call t5
  refused
  event SessionStart '{"session_id":"s1","source":"resume"}'
  [ ! -e "$DATA/agents/s1" ]
  call t6
  admitted
}

@test "each bookkeeping event is read without tool_name or tool_input" {
  fill 1
  event SubagentStart '{"session_id":"s1","agent_id":"a1"}'
  [ "$(entries | grep -c '^a-a1')" -eq 1 ]
  [ -z "$stderr" ]
  event Stop '{"session_id":"s1","background_tasks":[{"type":"subagent","id":"a1"}]}'
  [ "$(entries | grep -c '^a-a1')" -eq 1 ]
  event PostToolUseFailure '{"session_id":"s1","tool_use_id":"t9"}'
  event SubagentStop '{"session_id":"s1","agent_id":"a1"}'
  [ "$(entries | wc -l)" -eq 0 ]
  [ -z "$stderr" ]
}

@test "an unsafe id is a bad input" {
  call "../x"
  [ "$(decision)" = deny ]
  [[ $(reason) == "ShipIt: the agent cannot start: the hook input has no safe tool_use_id." ]]
  call t1 "../escape"
  [ "$(decision)" = deny ]
  [[ $(reason) == *"no safe session_id"* ]]
  event SubagentStart '{"session_id":"s1","agent_id":"a/b"}'
  [ ! -e "$DATA/agents/escape" ]
  mkdir -p "$DATA/agents/s1"
  event SubagentStart '{"session_id":"s1","agent_id":"a/b"}'
  [[ $stderr == "shipit: agent count: the hook input has no safe agent_id" ]]
  [ "$(find "$DATA" -type f -name 'a-*' | wc -l)" -eq 0 ]
}

@test "without CLAUDE_PLUGIN_DATA the gate denies" {
  unset CLAUDE_PLUGIN_DATA
  call t1
  [ "$(decision)" = deny ]
  [ "$(reason)" = "ShipIt cannot count the running agents: CLAUDE_PLUGIN_DATA is not set." ]
  event SubagentStart '{"session_id":"s1","agent_id":"a1"}'
  [[ $stderr == "shipit: agent count: CLAUDE_PLUGIN_DATA is not set" ]]
}

@test "outside a ShipIt project no ledger is written" {
  local plain="$BATS_TEST_TMPDIR/plain"
  git init -q "$plain"
  run_hook claude-agent-gate "$(agent_input "$plain" general-purpose "Do it.")" "$plain"
  [ -z "$output" ]
  [ ! -e "$DATA" ]
  event SubagentStart '{"session_id":"s1","agent_id":"a1"}'
  [ ! -e "$DATA/agents/s1" ]
}

@test "an invalid setup file denies the agent start" {
  git checkout -q -b slice/v1/x
  printf 'not = [valid\n' >.config/shipit.toml
  git commit -q -am "break the setup"
  call t1
  [ "$(decision)" = deny ]
  [[ $(reason) == "ShipIt: the agent cannot start: "*"shipit.toml"* ]]
  [ ! -e "$DATA" ]
}

@test "a slice cannot raise its own cap" {
  git checkout -q -b slice/v1/x
  write_setup "$(fixture_with 'gate.check=[]')"$'\n[agents.parallel]\nagents = 100'
  fill 4
  call t5
  refused
}

@test "the cap is read from the base branch's setup" {
  write_setup "$(fixture_with 'gate.check=[]')"$'\n[agents.parallel]\nagents = 2'
  git checkout -q -b slice/v1/x
  fill 2
  call t3
  [ "$(decision)" = deny ]
  [[ $(reason) == *"the setup allows 2 "* ]]
}

@test "the review gate comes before the cap" {
  git checkout -q -b slice/v1/x
  run_hook claude-agent-gate "$(agent_input "$REPO" shipit:work-reviewer $'shipit-branch: slice/v1/x\nReview.')"
  [ "$(decision)" = deny ]
  [[ $(reason) == *"needs a check receipt"* ]]
  [ ! -e "$DATA" ]
}

# The store folder makes a repository a project whatever a later commit or checkout shows.
@test "a start or a resume in a project makes the store folder, and in no other folder nothing" {
  local common source other="$BATS_TEST_TMPDIR/other"
  common=$(git rev-parse --git-common-dir)
  [ ! -e "$common/shipit" ]
  for source in compact clear fork; do
    event SessionStart "{\"session_id\":\"s1\",\"source\":\"$source\"}"
    [ ! -e "$common/shipit" ]
  done
  event SessionStart '{"session_id":"s1","source":"startup"}'
  [ -d "$common/shipit" ]
  rmdir "$common/shipit"
  event SessionStart '{"session_id":"s1","source":"resume"}'
  [ -d "$common/shipit" ]
  git init -q "$other"
  run_hook claude-agent-count "$(hook_input "$(jq -cn --arg cwd "$other" \
    '{hook_event_name: "SessionStart", cwd: $cwd, session_id: "s2", source: "startup"}')")"
  [ ! -e "$other/.git/shipit" ]
  # A repository whose setup file is only on another branch is not made a project.
  git -C "$other" -c user.name=t -c user.email=t@example.invalid commit -q --allow-empty -m first
  git -C "$other" checkout -q -b side
  mkdir "$other/.config"
  cp "$REPO/.config/shipit.toml" "$other/.config/shipit.toml"
  git -C "$other" add .config
  git -C "$other" -c user.name=t -c user.email=t@example.invalid commit -q -m setup
  git -C "$other" checkout -q -
  run_hook claude-agent-count "$(hook_input "$(jq -cn --arg cwd "$other" \
    '{hook_event_name: "SessionStart", cwd: $cwd, session_id: "s2", source: "startup"}')")"
  [ ! -e "$other/.git/shipit" ]
}

@test "agent count: a session start in a ShipIt project makes the user folder, and one elsewhere does not" {
  local plain="$BATS_TEST_TMPDIR/plain"
  event SessionStart '{"session_id":"s1","source":"startup"}'
  [ -d "$(user_folder)" ]
  [[ $(user_folder) == "$BATS_TEST_TMPDIR"/* ]]
  rm -r "$(user_folder)"
  event SessionStart '{"session_id":"s1","source":"compact","transcript_path":"/x/s1.jsonl"}'
  [ ! -e "$(user_folder)" ]
  git init -q "$plain"
  run_hook claude-agent-count "$(hook_input "$(jq -cn --arg cwd "$plain" \
    '{hook_event_name: "SessionStart", cwd: $cwd, session_id: "s2", source: "startup"}')")"
  [ ! -e "$(user_folder)" ]
}

# A folder under a regular file cannot be made, also by root.
@test "agent count: a user folder that cannot be made names the settings line for Claude's sandbox" {
  local folder hint
  export XDG_DATA_HOME="$BATS_TEST_TMPDIR/blocked"
  : >"$XDG_DATA_HOME"
  folder=$(user_folder)
  hint="If Claude's sandbox refused it, add this to ~/.claude/settings.json: \"sandbox\": {\"filesystem\": {\"allowWrite\": [\"$folder\"]}}"
  event SessionStart '{"session_id":"s1","source":"startup"}'
  [[ $stderr == "shipit: agent count: cannot make $folder: "*". $hint"* ]]
  grep -qF "If Claude's sandbox refused it, add this to ~/.claude/settings.json" "$SHIPIT_SRC/docs/claude-code.md"
}

@test "agent count: the session record is kept in the user folder, each line with its repository" {
  local common sessions plain="$BATS_TEST_TMPDIR/plain"
  common=$(git rev-parse --path-format=absolute --git-common-dir)
  sessions="$(user_folder)/sessions.jsonl"
  mkdir -p "$(user_folder)"
  event SessionStart '{"session_id":"s1","source":"compact","transcript_path":"/x/s1.jsonl"}'
  [ ! -e "$sessions" ]
  [ ! -e "$common/shipit" ]
  event SessionStart '{"session_id":"s1","source":"startup","transcript_path":"/x/s1.jsonl"}'
  [[ $(cat "$sessions") == "{\"repo\":\"$common\",\"session\":\"s1\","* ]]
  [ ! -e "$common/shipit/sessions.jsonl" ]
  git init -q "$plain"
  run_hook claude-agent-count "$(hook_input "$(jq -cn --arg cwd "$plain" \
    '{hook_event_name: "SessionStart", cwd: $cwd, session_id: "s2", source: "startup", transcript_path: "/x/s2.jsonl"}')")"
  [ "$(wc -l <"$sessions")" -eq 1 ]
}

# done <type> <call> <response-json> [extra tool_input]: the PostToolUse of an Agent call.
done_call() {
  run_hook claude-agent-count "$(agent_input "$REPO" "$1" "work" "${4:-}" |
    jq -c --arg id "$2" --argjson response "$3" '.hook_event_name = "PostToolUse" | .tool_use_id = $id | .tool_response = $response')" "$REPO"
}

# log_events: the event and call of every line of the record, in order.
log_events() {
  jq -r '[.event, .call // .agent] | join(" ")' "$(user_folder)/shipit-makers.jsonl"
}

@test "agent count: the launch of every role's agent is recorded with its call" {
  local common log
  common=$(git rev-parse --path-format=absolute --git-common-dir)
  log="$(user_folder)/shipit-makers.jsonl"
  done_call shipit:work-reviewer t1 '{"status":"async_launched","agentId":"a1"}'
  [ -z "$output" ]
  [ "$(cat "$log")" = "{\"repo\":\"$common\",\"event\":\"run\",\"session\":\"s1\",\"call\":\"t1\",\"agent\":\"a1\"}" ]
  done_call general-purpose t2 '{"status":"async_launched","agentId":"a2"}'
  done_call shipit:tester t3 '{"status":"completed"}'
  [ "$(wc -l <"$log")" -eq 1 ]
  done_call shipit:maker t4 '{"status":"async_launched","agentId":"a4"}'
  [ "$(log_events | tail -n 1)" = 'run t4' ]
  [ "$(wc -l <"$log")" -eq 2 ]
}

# The transcripts of the agents: $T is the project's transcript folder.

# assistant <file> <id> <time> <input> <output> <writes> <reads> [branch]: one line of a message
# of claude-sonnet-5-5 whose cache writes are all 5-minute writes.
assistant() {
  jq -cn --arg id "$2" --arg time "$3" --argjson i "$4" --argjson o "$5" --argjson w "$6" \
    --argjson r "$7" --arg branch "${8:-main}" \
    '{type: "assistant", timestamp: $time, gitBranch: $branch,
      message: {id: $id, model: "claude-sonnet-5-5", usage: {input_tokens: $i, output_tokens: $o,
        cache_creation_input_tokens: $w, cache_read_input_tokens: $r,
        cache_creation: {ephemeral_5m_input_tokens: $w, ephemeral_1h_input_tokens: 0}}}}' >>"$1"
}

# user_line <file> <time>: a line of another type.
user_line() {
  jq -cn --arg time "$2" '{type: "user", timestamp: $time}' >>"$1"
}

# record_file: the agent record.
record_file() {
  printf '%s/shipit-makers.jsonl\n' "$(user_folder)"
}

# admit <session> <call> <role> <goal> <slice> [agent]: the admitted line of a call in the agent
# record, and the run line of its agent.
admit() {
  local repo
  repo=$(git rev-parse --path-format=absolute --git-common-dir)
  mkdir -p "$(user_folder)"
  jq -cn --arg repo "$repo" --arg s "$1" --arg c "$2" --arg role "$3" --arg goal "$4" --arg slice "$5" \
    '{repo: $repo, event: "admitted", session: $s, call: $c, role: $role, model: "sonnet", effort: "medium",
      label: "\($goal)·\($slice)·\($role)·sonnet:medium", goal: $goal, slice: $slice,
      owner_model: false, time: "2026-11-29T09:00:00Z"}' >>"$(record_file)"
  if [[ -n ${6:-} ]]; then
    jq -cn --arg repo "$repo" --arg s "$1" --arg c "$2" --arg a "$6" \
      '{repo: $repo, event: "run", session: $s, call: $c, agent: $a}' >>"$(record_file)"
  fi
}

# runs_file [goal]: the run lines of a goal.
runs_file() {
  printf '%s/goals/%s/runs.jsonl\n' "$(user_folder)" "${1:-demo}"
}

# agent_return <type> <call> <agent>: the PostToolUse of a role's call that launched an agent.
agent_return() {
  run_hook claude-agent-count "$(agent_input "$REPO" "$1" work |
    jq -c --arg id "$2" --arg agent "$3" --arg path "$T/s1.jsonl" \
      '.hook_event_name = "PostToolUse" | .tool_use_id = $id
       | .tool_response = {status: "async_launched", agentId: $agent} | .transcript_path = $path')" "$REPO"
}

@test "agent count: a role agent's run line tells that it ended, at its stop or at the return of its call" {
  add_goal demo
  local T="$BATS_TEST_TMPDIR/t" runs agent before
  runs=$(runs_file)
  agent="$T/s1/subagents"
  mkdir -p "$agent"
  # 1. the stop of a background agent: no transcript is read
  admit s1 c1 maker demo alpha a1
  event SubagentStop '{"session_id":"s1","agent_id":"a1"}'
  [ -z "$output" ]
  [ -z "$stderr" ]
  tail -n 1 "$runs" | jq -e '.session == "s1" and .agent == "a1" and .role == "maker" and .slice == "alpha"
    and .goal == "demo" and .version == 2
    and (keys_unsorted | join(",")) == "kind,version,session,agent,role,goal,slice,time"'
  # 2. the return of a foreground agent's call, whose agent has replied
  admit s1 c2 informed_review demo beta
  assistant "$agent/agent-a2.jsonl" m3 2026-11-29T10:05:00.000Z 100 10 0 0
  agent_return shipit:work-reviewer c2 a2
  [ -z "$output" ]
  [ "$(tail -n 1 "$(record_file)" | jq -r '[.event, .call, .agent] | join(" ")')" = "run c2 a2" ]
  tail -n 1 "$runs" | jq -e '.agent == "a2" and .slice == "beta"'
  # 3. a roadmap-level agent has no slice
  admit s1 c4 planner demo roadmap a4
  event SubagentStop '{"session_id":"s1","agent_id":"a4"}'
  tail -n 1 "$runs" | jq -e '.agent == "a4" and .slice == null'
  # 4. the launch of a background agent that has not replied yet writes nothing
  admit s1 c8 maker demo alpha a8
  user_line "$agent/agent-a8.jsonl" 2026-11-29T10:21:00.000Z
  before=$(wc -l <"$runs")
  agent_return shipit:maker c8 a8
  [ "$(wc -l <"$runs")" -eq "$before" ]
  # 5. a goal that is not in the store
  admit s1 c3 maker nogoal alpha a3
  event SubagentStop '{"session_id":"s1","agent_id":"a3"}'
  [ "$stderr" = "shipit: agent count: goal nogoal is not in the store; the run of agent a3 is not recorded" ]
  [ ! -e "$(user_folder)/goals/nogoal" ]
  mkdir -p "$(user_folder)/metrics"
  : >"$(user_folder)/metrics/nogoal.toml"
  event SubagentStop '{"session_id":"s1","agent_id":"a3"}'
  [ -z "$stderr" ]
  [ ! -e "$(user_folder)/goals/nogoal" ]
  # 6. an agent no role admitted
  before=$(wc -l <"$runs")
  event SubagentStop '{"session_id":"s1","agent_id":"a7"}'
  [ -z "$stderr" ]
  [ "$(wc -l <"$runs")" -eq "$before" ]
}

@test "agent count: a role agent's run is recorded in its goal's folder in the user folder" {
  add_goal demo
  admit s1 c1 maker demo alpha a1
  event SubagentStop '{"session_id":"s1","agent_id":"a1"}'
  [ -z "$stderr" ]
  jq -e '.agent == "a1" and .goal == "demo"' "$(user_folder)/goals/demo/runs.jsonl"
  [ ! -e "$(store)/goals/demo/runs.jsonl" ]
}

@test "agent count: a run in one repository is never recorded in a goal of another repository" {
  local other
  add_goal demo
  other=$(make_repo)
  other=$(cd "$other" && pwd -P)
  printf '[[repo]]\nname = "%s"\npath = "%s"\n' "$(basename "$other")" "$other" >"$(user_folder)/goals/demo/repos.toml"
  admit s1 c1 maker demo alpha a1
  event SubagentStop '{"session_id":"s1","agent_id":"a1"}'
  [ -z "$stderr" ]
  [ ! -e "$(runs_file)" ]
}
