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

@test "Stop drops what background_tasks does not list" {
  fill 3
  event SubagentStart '{"session_id":"s1","agent_id":"a1"}'
  event SubagentStart '{"session_id":"s1","agent_id":"a2"}'
  event SubagentStart '{"session_id":"s1","agent_id":"a3"}'
  call t4
  admitted
  [ "$(entries | grep -c '^a-')" -eq 3 ]
  event Stop '{"session_id":"s1","background_tasks":[{"type":"subagent"},{"type":"shell"}]}'
  [ "$(entries | grep -c '^a-')" -eq 1 ]
  [ "$(entries | grep -c '^r-')" -eq 0 ]
  event Stop '{"session_id":"s1"}'
  [ "$(entries | grep -c '^a-')" -eq 1 ]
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
  event Stop '{"session_id":"s1","background_tasks":[{"type":"subagent"}]}'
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

# done <type> <call> <response-json> [extra tool_input]: the PostToolUse of an Agent call.
done_call() {
  run_hook claude-agent-count "$(agent_input "$REPO" "$1" "work" "${4:-}" |
    jq -c --arg id "$2" --argjson response "$3" '.hook_event_name = "PostToolUse" | .tool_use_id = $id | .tool_response = $response')" "$REPO"
}

# log_events: the event and call of every line of the record, in order.
log_events() {
  jq -r '[.event, .call // .agent] | join(" ")' "$(git rev-parse --path-format=absolute --git-common-dir)/shipit-makers.jsonl"
}

@test "agent count: the launch of every role's agent is recorded with its call" {
  local log
  log="$(git rev-parse --path-format=absolute --git-common-dir)/shipit-makers.jsonl"
  done_call shipit:work-reviewer t1 '{"status":"async_launched","agentId":"a1"}'
  [ -z "$output" ]
  [ "$(cat "$log")" = '{"event":"run","session":"s1","call":"t1","agent":"a1"}' ]
  done_call general-purpose t2 '{"status":"async_launched","agentId":"a2"}'
  done_call shipit:tester t3 '{"status":"completed"}'
  [ "$(wc -l <"$log")" -eq 1 ]
  done_call shipit:maker t4 '{"status":"async_launched","agentId":"a4"}' '{"isolation":"worktree"}'
  [ "$(log_events | tail -n 2)" = $'launched t4\nrun t4' ]
  [ "$(wc -l <"$log")" -eq 3 ]
}

# The transcripts of the run records: $T is the project's transcript folder.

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

# record_file: the agent record of the repository.
record_file() {
  printf '%s/shipit-makers.jsonl\n' "$(git rev-parse --path-format=absolute --git-common-dir)"
}

# admit <session> <call> <role> <goal> <slice> [agent]: the admitted line of a call in the agent
# record, and the run line of its agent.
admit() {
  jq -cn --arg s "$1" --arg c "$2" --arg role "$3" --arg goal "$4" --arg slice "$5" \
    '{event: "admitted", session: $s, call: $c, role: $role, model: "sonnet", effort: "medium",
      label: "\($goal)·\($slice)·\($role)·sonnet:medium", goal: $goal, slice: $slice,
      owner_model: false, time: "2026-11-29T09:00:00Z"}' >>"$(record_file)"
  if [[ -n ${6:-} ]]; then
    jq -cn --arg s "$1" --arg c "$2" --arg a "$6" '{event: "run", session: $s, call: $c, agent: $a}' >>"$(record_file)"
  fi
}

# with_transcript <json fields>: the fields and the transcript_path of their session.
with_transcript() {
  jq -cn --argjson fields "$1" --arg folder "$T" \
    '$fields + {transcript_path: "\($folder)/\($fields.session_id).jsonl"}'
}

# runs_file [goal]: the run lines of a goal.
runs_file() {
  printf '%s/goals/%s/runs.jsonl\n' "$(store)" "${1:-demo}"
}

# logged <slice> <event> <time>: an entry of goal demo's logbook; the run records read only the
# slice, the event and the time of it.
logged() {
  jq -cn --arg slice "$1" --arg event "$2" --arg time "$3" \
    '{slice: $slice, event: $event, time: $time, tool: "shipit 0.1.0"}' >>"$(store)/goals/demo/logbook.jsonl"
}

# agent_return <type> <call> <agent>: the PostToolUse of a role's call that launched an agent.
agent_return() {
  run_hook claude-agent-count "$(agent_input "$REPO" "$1" work |
    jq -c --arg id "$2" --arg agent "$3" --arg path "$T/s1.jsonl" \
      '.hook_event_name = "PostToolUse" | .tool_use_id = $id
       | .tool_response = {status: "async_launched", agentId: $agent} | .transcript_path = $path')" "$REPO"
}

@test "agent count: a role agent's run is recorded from its transcript in runs.jsonl" {
  add_goal demo
  local T="$BATS_TEST_TMPDIR/t" runs agent before
  runs=$(runs_file)
  agent="$T/s1/subagents"
  mkdir -p "$agent"
  admit s1 c1 maker demo alpha a1
  assistant "$agent/agent-a1.jsonl" m1 2026-11-29T10:00:00.000Z 1000 2000 10000 0
  assistant "$agent/agent-a1.jsonl" m1 2026-11-29T10:00:00.400Z 1000 2000 10000 0
  user_line "$agent/agent-a1.jsonl" 2026-11-29T10:00:30.500Z
  assistant "$agent/agent-a1.jsonl" m2 2026-11-29T10:01:00.000Z 10 1000 0 20000
  # 1. the stop of a background agent
  event SubagentStop "$(with_transcript '{"session_id":"s1","agent_id":"a1"}')"
  [ -z "$output" ]
  [ -z "$stderr" ]
  tail -n 1 "$runs" | jq -e '.session == "s1" and .agent == "a1" and .role == "maker"
    and .label == "demo·alpha·maker·sonnet:medium" and .slice == "alpha"
    and .models == {"claude-sonnet-5-5": {input: 1010, output: 3000, cache_write_5m: 10000,
      cache_write_1h: 0, cache_read: 20000, searches: 0}}
    and .version == 2 and .turns == 2 and .minutes == 1
    and .unread == 0 and .take == null and .shares == {}
    and (keys_unsorted | join(",")) == "kind,version,session,agent,role,label,goal,slice,models,turns,minutes,unread,take,shares,time,tool"'
  # 2. a role call's return writes its run line, then the run
  admit s1 c2 informed_review demo beta
  assistant "$agent/agent-a2.jsonl" m3 2026-11-29T10:05:00.000Z 100 10 0 0
  agent_return shipit:work-reviewer c2 a2
  [ -z "$output" ]
  [ "$(tail -n 1 "$(record_file)" | jq -r '[.event, .call, .agent] | join(" ")')" = "run c2 a2" ]
  tail -n 1 "$runs" | jq -e '.agent == "a2" and .slice == "beta" and .models["claude-sonnet-5-5"].input == 100
    and .models["claude-sonnet-5-5"].output == 10 and .turns == 1'
  # 3. a roadmap-level agent has no slice: its turn is shared among the slices open then
  logged alpha started 2026-11-29T09:00:00Z
  logged beta started 2026-11-29T10:00:00Z
  admit s1 c4 planner demo roadmap a4
  assistant "$agent/agent-a4.jsonl" m4 2026-11-29T10:15:00.000Z 100 0 0 0
  event SubagentStop "$(with_transcript '{"session_id":"s1","agent_id":"a4"}')"
  tail -n 1 "$runs" | jq -e '.agent == "a4" and .slice == null and .take.models["claude-sonnet-5-5"].input == 100
    and .take.turns == 1 and .shares.alpha.models["claude-sonnet-5-5"].input == 50
    and .shares.beta.models["claude-sonnet-5-5"].input == 50'
  # 4. a transcript with lines and no turn
  admit s1 c5 maker demo alpha a5
  user_line "$agent/agent-a5.jsonl" 2026-11-29T10:20:00.000Z
  event SubagentStop "$(with_transcript '{"session_id":"s1","agent_id":"a5"}')"
  tail -n 1 "$runs" | jq -e '.agent == "a5" and .turns == 0 and .models == {}'
  # a background agent's launch with no turn yet writes nothing
  admit s1 c8 maker demo alpha a8
  user_line "$agent/agent-a8.jsonl" 2026-11-29T10:21:00.000Z
  before=$(wc -l <"$runs")
  agent_return shipit:maker c8 a8
  [ "$(wc -l <"$runs")" -eq "$before" ]
  # 5. no transcript
  admit s1 c6 maker demo alpha a6
  event SubagentStop "$(with_transcript '{"session_id":"s1","agent_id":"a6"}')"
  [ "$stderr" = "shipit: agent count: no transcript at $agent/agent-a6.jsonl; the run of agent a6 is not recorded" ]
  # 6. a goal that is not in the store
  admit s1 c3 maker nogoal alpha a3
  assistant "$agent/agent-a3.jsonl" m5 2026-11-29T10:25:00.000Z 1 1 0 0
  event SubagentStop "$(with_transcript '{"session_id":"s1","agent_id":"a3"}')"
  [ "$stderr" = "shipit: agent count: goal nogoal is not in the store; the run of agent a3 is not recorded" ]
  [ ! -e "$(store)/goals/nogoal" ]
  mkdir -p "$(store)/metrics"
  : >"$(store)/metrics/nogoal.toml"
  event SubagentStop "$(with_transcript '{"session_id":"s1","agent_id":"a3"}')"
  [ -z "$stderr" ]
  [ ! -e "$(store)/goals/nogoal" ]
  # 7. an agent no role admitted
  before=$(wc -l <"$runs")
  event SubagentStop "$(with_transcript '{"session_id":"s1","agent_id":"a7"}')"
  [ -z "$stderr" ]
  [ "$(wc -l <"$runs")" -eq "$before" ]
}

# session_end <id> [extra fields]: the SessionEnd of a session, with its transcript.
session_end() {
  event SessionEnd "$(with_transcript "$(jq -cn --arg id "$1" '{session_id: $id, reason: "other"}')")"
}

@test "agent count: a session is recorded at its end, each turn on its slice branch or shared among the slices open then" {
  add_goal demo
  local T="$BATS_TEST_TMPDIR/t" runs sessions before agents
  runs=$(runs_file)
  sessions="$(store)/sessions.jsonl"
  agents="$T/s9/subagents"
  mkdir -p "$agents"
  logged alpha started 2026-11-29T09:00:00Z
  logged beta started 2026-11-29T10:00:00Z
  logged alpha shipped 2026-11-29T10:30:00Z
  admit s9 c7 maker demo alpha a7
  assistant "$T/s9.jsonl" m1 2026-11-29T08:00:00.000Z 100 0 0 0
  assistant "$T/s9.jsonl" m2 2026-11-29T09:30:00.000Z 200 0 0 0
  assistant "$T/s9.jsonl" m3 2026-11-29T11:00:00.000Z 400 0 0 0
  assistant "$T/s9.jsonl" m4 2026-11-29T11:30:00.000Z 50 0 0 0 slice/demo/gamma
  assistant "$agents/agent-x1.jsonl" m5 2026-11-29T10:15:00.000Z 301 0 0 0
  assistant "$agents/agent-a7.jsonl" m6 2026-11-29T10:00:00.000Z 7000 0 0 0
  assistant "$agents/agent-a7.jsonl" m7 2026-11-29T10:01:00.000Z 7000 0 0 0
  # 1. the sessions file: a start, a start with no transcript, a role call of a session no start named
  event SessionStart "$(with_transcript '{"session_id":"s9","source":"startup"}')"
  [ -z "$output" ]
  jq -e --arg path "$T/s9.jsonl" '.session == "s9" and .transcript == $path and .branch == "main"' "$sessions"
  before=$(wc -l <"$sessions")
  event SessionStart '{"session_id":"s9","source":"startup"}'
  [ "$(wc -l <"$sessions")" -eq "$before" ]
  admit s13 c1 maker demo alpha a13
  run_hook claude-agent-count "$(agent_input "$REPO" shipit:maker work |
    jq -c --arg t "$T/s13.jsonl" '.hook_event_name = "PostToolUse" | .tool_use_id = "c1" | .session_id = "s13"
      | .tool_response = {status: "async_launched", agentId: "a13"} | .transcript_path = $t')" "$REPO"
  jq -e --arg path "$T/s13.jsonl" 'select(.session == "s13") | .transcript == $path' "$sessions"
  # 2. the end of a session: its own turns and the agents that have no record of their own; the
  # slices open by the logbook and the branch share it (the numbers of the split are proven in
  # the_turns_of_a_goal_are_split_as_the_slices_were_open)
  session_end s9
  [ -z "$output" ]
  [ -z "$stderr" ]
  [ "$(grep -c '"session":"s9"' "$runs")" -eq 1 ]
  tail -n 1 "$runs" | jq -e '.session == "s9" and .agent == null and .role == "lead" and .label == null
    and .slice == null and .turns == 5 and .take.models["claude-sonnet-5-5"].input == 1051 and .take.turns == 5
    and (.shares | keys) == ["alpha", "beta", "gamma"]'
  # 3. a session whose every turn is on one slice branch is that slice's lead
  assistant "$T/s10.jsonl" m1 2026-11-29T11:30:00.000Z 50 0 0 0 slice/demo/gamma
  assistant "$T/s10.jsonl" m2 2026-11-29T11:31:00.000Z 60 0 0 0 slice/demo/gamma
  session_end s10
  tail -n 1 "$runs" | jq -e '.session == "s10" and .role == "slice_lead" and .slice == "gamma"
    and .take == null and .shares == {} and .models["claude-sonnet-5-5"].input == 110'
  # 4. no goal: no line; a transcript with no turn: a line with no tokens
  before=$(wc -l <"$runs")
  assistant "$T/s20.jsonl" m1 2026-11-29T11:30:00.000Z 50 0 0 0
  session_end s20
  [ "$(wc -l <"$runs")" -eq "$before" ]
  admit s14 c1 maker demo alpha a14
  user_line "$T/s14.jsonl" 2026-11-29T11:30:00.000Z
  session_end s14
  tail -n 1 "$runs" | jq -e '.session == "s14" and .turns == 0 and .models == {} and .role == "lead"'
  # 5. a transcript that is not there
  admit s11 c1 maker demo alpha a11
  session_end s11
  [ "$stderr" = "shipit: agent count: no transcript at $T/s11.jsonl; the run of session s11 is not recorded" ]
  # 6. a goal that is not in the store, and one that was completed
  admit s12 c1 maker gone alpha a12
  assistant "$T/s12.jsonl" m1 2026-11-29T11:30:00.000Z 50 0 0 0
  session_end s12
  [ "$stderr" = "shipit: agent count: goal gone is not in the store; the run of session s12 is not recorded" ]
  [ ! -e "$(store)/goals/gone" ]
  mkdir -p "$(store)/metrics"
  : >"$(store)/metrics/gone.toml"
  session_end s12
  [ -z "$stderr" ]
  [ ! -e "$(store)/goals/gone" ]
  # 7. a byte that is not UTF-8 makes its one line unread, and an agent file that cannot be read one more
  admit s15 c1 maker demo alpha a15
  assistant "$T/s15.jsonl" m1 2026-11-29T11:30:00.000Z 50 0 0 0
  printf '{"type":"user","text":"\xff"}\n' >>"$T/s15.jsonl"
  assistant "$T/s15.jsonl" m2 2026-11-29T11:31:00.000Z 60 0 0 0
  mkdir -p "$T/s15/subagents"
  assistant "$T/s15/subagents/agent-x2.jsonl" m3 2026-11-29T11:32:00.000Z 70 0 0 0
  chmod 000 "$T/s15/subagents/agent-x2.jsonl"
  session_end s15
  [ -z "$stderr" ]
  tail -n 1 "$runs" | jq -e '.session == "s15" and .models["claude-sonnet-5-5"].input == 110 and .turns == 2
    and .unread == 2'
}

@test "agent count: a start in a project with no store folder notes no session and makes no folder" {
  local common
  common=$(git rev-parse --git-common-dir)
  event SessionStart '{"session_id":"s1","source":"compact","transcript_path":"/x/s1.jsonl"}'
  [ ! -e "$common/shipit" ]
  event SessionStart '{"session_id":"s1","source":"startup","transcript_path":"/x/s1.jsonl"}'
  [ -d "$common/shipit" ]
  [ "$(jq -r .session "$common/shipit/sessions.jsonl")" = s1 ]
}
