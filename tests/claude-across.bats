#!/usr/bin/env bats

# The hooks of Claude Code for a session that stays in a parent folder, or in another repository
# than the slice's.

bats_require_minimum_version 1.5.0
load helpers
load slice-helpers
load claude-helpers

setup() {
  export CLAUDE_PLUGIN_DATA="$BATS_TEST_TMPDIR/plugin-data"
}

# start <call> <folder> <role> <prompt> [<json-object>]: the agent gate on that start, with the
# session in that folder; the object is merged into the tool input. $SESSION names the session.
start() {
  run_hook claude-agent-gate "$(agent_input "$2" "shipit:$3" "$4" "${5:-}" |
    jq -c --arg id "$1" --arg session "${SESSION:-s1}" '.tool_use_id = $id | .session_id = $session')"
}

# as <label> <model>: the tool input of a start with that label and model.
as() {
  jq -cn --arg label "$1" --arg model "$2" '{description: $label, model: $model}'
}

starts() {
  start "$@"
  [ "$(decision)" != deny ] || {
    printf 'refused: %s\n' "$(reason)"
    return 1
  }
}

# denied <text> <start args>: the start is refused, and the reason holds the text.
denied() {
  local text=$1
  shift
  start "$@"
  [ "$(decision)" = deny ] || {
    printf 'started, not refused with: %s\n' "$text"
    return 1
  }
  [[ $(reason) == *"$text"* ]] || {
    printf 'refused with: %s\nnot with: %s\n' "$(reason)" "$text"
    return 1
  }
}

# no_hooks <repository>: its git hooks go, since they run the installed shipit.
no_hooks() {
  rm -f "$1/.git/hooks/pre-push" "$1/.git/hooks/pre-commit"
}

# worktree_of <repository> <goal> <slice>: the slice's worktree, where `shipit start` makes it.
worktree_of() {
  no_hooks "$1"
  git -C "$1" worktree add -q "$1/.shipit/wt/$2/$3" -b "slice/$2/$3" main
}

# maker <call> <folder> <path> [<json-object>]: the gate on a maker of beta whose prompt names that worktree.
maker() {
  start "$1" "$2" maker $'shipit-branch: slice/demo/beta\nWork in '"$3." "${4:-$(as d sonnet)}"
}

# reviewer <call> <prompt text> [<json-object>]: the gate on a work reviewer of beta, from $PARENT.
reviewer() {
  start "$1" "$PARENT" work-reviewer $'shipit-branch: slice/demo/beta\n'"$2" "${3:-$(as d opus)}"
}

# checked_beta: beta with one commit of work in its worktree in frontend, and a check receipt.
checked_beta() {
  worktree_of "$FRONTEND" demo beta
  (
    cd "$FRONTEND/.shipit/wt/demo/beta"
    printf 'work\n' >work
    git add work
    git commit -q -m work
    "$SHIPIT_BIN" check >/dev/null
  )
}

# event <name> <folder> <json-object>: a bookkeeping event of the session in that folder. It never
# stops the work, and nothing is told on stderr.
event() {
  run_hook claude-agent-count "$(hook_input "$(jq -cn --arg name "$1" --arg cwd "$2" --argjson fields "$3" \
    '{hook_event_name: $name, cwd: $cwd} + $fields')")"
  [ -z "$output$stderr" ] || {
    echo "$1: $output$stderr"
    return 1
  }
}

# returned <name> <call> <role> <prompt> [<agent>]: the event at the return of that call in $PARENT,
# whose agent, when given, was launched.
returned() {
  event "$1" "$PARENT" "$(agent_input "$PARENT" "shipit:$3" "$4" "$(as 'demo·beta·d·m' sonnet)" |
    jq -c --arg call "$2" --arg agent "${5:-}" --arg path "$BATS_TEST_TMPDIR/s1.jsonl" \
      'del(.hook_event_name) | .tool_use_id = $call | .transcript_path = $path
       | if $agent == "" then . else .tool_response = {status: "async_launched", agentId: $agent} end')"
}

# message <folder> <agent>: the gate on a SendMessage call of the session in that folder.
message() {
  run_hook claude-message-gate "$(hook_input "$(jq -cn --arg cwd "$1" --arg to "$2" \
    '{cwd: $cwd, tool_name: "SendMessage", tool_input: {to: $to, message: "Go on."}}')")"
}

# common <repository>: its git folder, as the records name it.
common() {
  git -C "$1" rev-parse --path-format=absolute --git-common-dir
}

# records <event>: the repository and the call of each line of that event in the agent record.
records() {
  jq -r --arg event "$1" 'select(.event == $event) | [.repo, .call] | join(" ")' \
    "$(user_folder)/shipit-makers.jsonl"
}

@test "agents across: models and the number of agents are those of the slice's repository" {
  local folder prompt='Plan it.'
  two_repo_goal "$(fixture_with 'gate.check=[]' 'agents.roles.planner.models=["sonnet"]' 'agents.roles.planner.default="sonnet:high"')
[agents.parallel]
agents = 1"
  worktree_of "$FRONTEND" demo beta
  denied '(agents.roles.planner.models: sonnet)' p1 "$PARENT" planner "$prompt" "$(as 'demo·beta·planner·opus' opus)"
  starts p2 "$PARENT" planner "$prompt" "$(as 'demo·beta·planner·sonnet' sonnet)"
  denied 'the setup allows 1' p3 "$PARENT" planner "$prompt" "$(as 'demo·beta·planner·sonnet' sonnet)"
  denied '(agents.roles.planner.models: opus)' p4 "$PARENT" planner "$prompt" "$(as 'demo·alpha·planner·sonnet' sonnet)"
  starts p5 "$PARENT" planner "$prompt" "$(as 'demo·alpha·planner·opus' opus)"
  for folder in "$BACKEND" "$FRONTEND/.shipit/wt/demo/beta"; do
    SESSION="s-${folder##*/}"
    denied '(agents.roles.planner.models: sonnet)' p1 "$folder" planner "$prompt" "$(as 'demo·beta·planner·opus' opus)"
    starts p2 "$folder" planner "$prompt" "$(as 'demo·beta·planner·sonnet' sonnet)"
  done
}

@test "agents across: a start over the limit is told whose limit it is, and one of a goal in the session's one repository is not" {
  local full='ShipIt: 1 slice leads are already running in this session; the setup allows 1 ([agents.parallel] slices' folder
  local wait='). Wait for one to finish, then start it again.'
  two_repo_goal "$(fixture_with 'gate.check=[]')
[agents.parallel]
slices = 1"
  (cd "$FRONTEND" && add_goal solo)
  # The count is of the session, so a slice lead of backend fills the limit of frontend.
  starts l1 "$PARENT" slice 'Run it.' "$(as 'demo·alpha·slice_lead·sonnet' sonnet)"
  for folder in "$PARENT" "$FRONTEND"; do
    denied "$full of the repository $FRONTEND$wait" l2 "$folder" slice 'Run it.' "$(as 'demo·beta·slice_lead·sonnet' sonnet)"
  done
  denied "$full of the repository $FRONTEND$wait" l2 "$PARENT" slice 'Run it.' "$(as 'solo·alpha·slice_lead·sonnet' sonnet)"
  denied "$full$wait" l2 "$FRONTEND" slice 'Run it.' "$(as 'solo·alpha·slice_lead·sonnet' sonnet)"
}

@test "agents across: the person's settings for the slice's repository win from the parent folder" {
  two_repo_goal
  mkdir -p "$XDG_CONFIG_HOME/shipit"
  printf '[project."%s".models]\nplanner = "sonnet:high"\n' "$FRONTEND" >"$XDG_CONFIG_HOME/shipit/user.toml"
  starts p1 "$PARENT" planner 'Plan it.' "$(as 'demo·beta·planner·sonnet' sonnet)"
  denied 'planner list' p2 "$PARENT" planner 'Plan it.' "$(as 'demo·alpha·planner·sonnet' sonnet)"
}

@test "agents across: a slice whose repository has no setup or is not known is refused" {
  local beta
  beta=$(as 'demo·beta·planner·opus' opus)
  two_repo_goal
  denied "the shipit-repo line names $BACKEND, and slice demo/beta is in $FRONTEND." \
    p1 "$PARENT" planner 'shipit-repo: backend' "$beta"
  denied "$PARENT/nowhere is not a git repository." p1 "$PARENT" planner 'shipit-repo: nowhere' "$beta"
  denied 'the prompt names two repositories.' p1 "$PARENT" planner $'shipit-repo: backend\nshipit-repo: frontend' "$beta"
  denied 'no slice named "nope" in the roadmap of goal "demo".' \
    p1 "$PARENT" planner 'Plan it.' "$(as 'demo·nope·planner·opus' opus)"
  denied 'name the slice: add a line "shipit-branch: <branch>" to the prompt of shipit:tester.' \
    p1 "$PARENT" tester 'Drive it.' "$(as 'demo·beta·tester·opus' opus)"
  denied 'the agent cannot start: no goal named "nope" in the store.' \
    p1 "$PARENT" planner 'shipit-branch: slice/nope/beta' "$(as d opus)"
  # A goal whose repos.toml lost the list of several has no slice whose repository is known.
  (cd "$BACKEND" && add_goal solo)
  sed -i '/^name = "beta"$/a repo = "frontend"' "$(user_folder)/goals/solo/roadmap.v1.md"
  denied 'lists one repository: put the list of several back there' \
    p1 "$PARENT" planner 'Plan it.' "$(as 'solo·beta·planner·opus' opus)"
  mv "$FRONTEND" moved
  denied "repository frontend: no git working copy at $FRONTEND; if it moved: shipit store repo frontend=<new path> --goal demo." \
    p1 "$PARENT" planner 'Plan it.' "$beta"
  mv moved "$FRONTEND"
  no_hooks "$FRONTEND"
  git -C "$FRONTEND" rm -q .config/shipit.toml
  git -C "$FRONTEND" commit -q -m "no setup"
  denied "the agent cannot start: no ShipIt setup in $FRONTEND." p1 "$PARENT" planner 'Plan it.' "$beta"
  [ ! -e "$(user_folder)/shipit-makers.jsonl" ]
}

@test "agents across: a goal whose list of repositories cannot be read is refused inside a repository too" {
  two_repo_goal "$(fixture_with 'gate.check=[]' 'agents.roles.planner.models=["sonnet"]' 'agents.roles.planner.default="sonnet:high"')"
  printf 'not toml [[\n' >"$(user_folder)/goals/demo/repos.toml"
  denied 'repos.toml cannot be read' p1 "$PARENT" planner 'Plan it.' "$(as 'demo·beta·planner·opus' opus)"
  denied 'repos.toml cannot be read' p1 "$BACKEND" planner 'Plan it.' "$(as 'demo·beta·planner·opus' opus)"
  rm "$(user_folder)/goals/demo/repos.toml"
  denied 'the agent cannot start: demo: no repository recorded; shipit store repo <path> --goal demo.' \
    p1 "$BACKEND" planner 'Plan it.' "$(as 'demo·beta·planner·opus' opus)"
  [ ! -e "$(user_folder)/shipit-makers.jsonl" ]
}

@test "agents across: a goal whose list of several was replaced by one repository is refused inside that repository too" {
  local folder
  two_repo_goal "$(fixture_with 'gate.check=[]' 'agents.roles.planner.models=["sonnet"]' 'agents.roles.planner.default="sonnet:high"')"
  printf 'not toml [[\n' >"$(user_folder)/goals/demo/repos.toml"
  "$SHIPIT_BIN" store repo backend --goal demo >/dev/null
  # The repository that the list lost judges no slice of the other one either.
  denied 'lists one repository' p1 "$FRONTEND" planner 'Plan it.' "$(as 'demo·alpha·planner·sonnet' sonnet)"
  for folder in "$PARENT" "$BACKEND"; do
    denied 'lists one repository' p1 "$folder" planner 'Plan it.' "$(as 'demo·beta·planner·opus' opus)"
  done
  [ ! -e "$(user_folder)/shipit-makers.jsonl" ]
}

@test "agents across: goal work follows the first repository, and an agent with no goal the repository its line names" {
  local roadmap
  roadmap=$(as 'demo·roadmap·build_plan_reviewer·fable' fable)
  two_repo_goal "$(fixture_with 'gate.check=[]' 'agents.roles.build_plan_reviewer.models=["opus"]' \
    'agents.roles.build_plan_reviewer.default="opus:high"' 'agents.roles.scout.models=["sonnet", "opus"]' \
    'agents.roles.scout.default="sonnet:medium"' 'agents.roles.scout.escalate_to="opus:medium"')"
  starts r1 "$PARENT" plan-reviewer 'Review the roadmap.' "$roadmap"
  starts r2 "$FRONTEND" plan-reviewer 'Review the roadmap.' "$roadmap"
  denied "the shipit-repo line names $FRONTEND, and goal demo is in $BACKEND." \
    r3 "$PARENT" plan-reviewer 'shipit-repo: frontend' "$roadmap"
  denied '(agents.roles.scout.models: sonnet, opus)' c1 "$PARENT" scout 'shipit-repo: frontend' '{"model":"haiku"}'
  starts c2 "$PARENT" scout 'shipit-repo: frontend' '{"model":"sonnet"}'
  starts c3 "$BACKEND" scout "shipit-repo: $FRONTEND" '{"model":"sonnet"}'
  denied "shipit:scout cannot start in $PARENT: it is not in a ShipIt project. Run \"cd <project folder>\" alone in its own Bash call, or name the slice (shipit-branch: <branch>) or the repository (shipit-repo: <path>) in its prompt, then start it again." \
    c4 "$PARENT" scout 'Look.' '{"model":"haiku"}'
  # A repository with no setup is what it is to a session in it: a scout passes, a slice's role does not.
  git init -q plain
  starts c5 "$PARENT" scout 'shipit-repo: plain' '{"model":"haiku"}'
  denied "shipit:planner cannot start in $PARENT/plain: it is not in a ShipIt project." \
    c6 "$PARENT" planner 'shipit-repo: plain' '{"model":"opus"}'
  [ "$(records admitted)" = "$(common "$BACKEND") r1
$(common "$BACKEND") r2
$(common "$FRONTEND") c2
$(common "$FRONTEND") c3" ]
}

@test "agents across: a goal in one repository starts its agents from a parent folder with no cd" {
  two_repo_goal
  (cd "$BACKEND" && add_goal solo && plan_ready alpha solo)
  worktree_of "$BACKEND" solo alpha
  starts a1 "$PARENT" slice 'Run it.' "$(as 'solo·alpha·slice_lead·sonnet' sonnet)"
  starts a2 "$PARENT" planner 'Plan it.' "$(as 'solo·alpha·planner·opus' opus)"
  starts a3 "$PARENT" maker $'shipit-branch: slice/solo/alpha\nWork in backend/.shipit/wt/solo/alpha.' "$(as d sonnet)"
  starts a4 "$PARENT" planner 'Cut the roadmap.' "$(as 'solo·roadmap·planner·opus' opus)"
  [ "$(records admitted)" = "$(common "$BACKEND") a1
$(common "$BACKEND") a2
$(common "$BACKEND") a3
$(common "$BACKEND") a4" ]
}

@test "agents across: in a repository that is no project a goal in one repository is told the cd alone, which is what helps" {
  local prompt=$'shipit-branch: slice/solo/alpha\nshipit-repo: backend\nWork in backend/.shipit/wt/solo/alpha.'
  two_repo_goal
  (cd "$BACKEND" && add_goal solo)
  worktree_of "$BACKEND" solo alpha
  git init -q "$PARENT"
  start m1 "$PARENT" maker "$prompt" "$(as d sonnet)"
  [ "$(reason)" = "ShipIt: shipit:maker cannot start in $PARENT: it is not in a ShipIt project. Run \"cd <project folder>\" alone in its own Bash call, then start it again." ]
  # A start whose lines can lead elsewhere is told of them.
  denied 'or name the slice (shipit-branch: <branch>) or the repository' m1 "$PARENT" maker 'Make it.' "$(as d sonnet)"
}

@test "agents across: inside a project a line that names a repository with no setup is refused" {
  local role
  two_repo_goal
  git init -q plain
  for role in work-reviewer scout; do
    denied "the agent cannot start: no ShipIt setup in $PARENT/plain." r1 "$BACKEND" "$role" "shipit-repo: $PARENT/plain" "$(as d opus)"
  done
  [ ! -e "$(user_folder)/shipit-makers.jsonl" ]
}

@test "agents across: a maker starts when its prompt names the worktree by its path from the session" {
  local path=frontend/.shipit/wt/demo/beta folder n=0
  two_repo_goal
  worktree_of "$FRONTEND" demo beta
  maker m1 "$PARENT" .shipit/wt/demo/beta
  [ "$(decision)" = deny ]
  [ "$(reason)" = "ShipIt: name the slice's worktree: add its path $path to the prompt of shipit:maker." ]
  maker m2 "$PARENT" "$path"
  [ "$(decision)" != deny ]
  maker m3 "$PARENT" "$path"
  [ "$(decision)" = deny ]
  [[ $(reason) == 'ShipIt: a maker of slice/demo/beta is still running'* ]]
  ln -s "$PARENT" link
  for folder in "$PARENT:$PARENT/$path" "$PARENT/link:$path" "$BACKEND:$PARENT/$path"; do
    SESSION="s$((n += 1))-$n"
    maker "m4$n" "${folder%%:*}" "${folder#*:}"
    [ "$(decision)" != deny ]
  done
}

@test "agents across: a reviewer gets a new worktree of the slice's repository at the checked commit" {
  local path=.claude/worktrees/review/demo/beta/r1-informed backend
  two_repo_goal
  backend=$(git -C "$BACKEND" worktree list)
  worktree_of "$FRONTEND" demo beta
  reviewer r1 "Review it in frontend/$path."
  [ "$(decision)" = deny ]
  [[ $(reason) == 'ShipIt: shipit:work-reviewer needs a check receipt: '* ]]
  [ ! -e "$FRONTEND/.claude" ]
  git -C "$FRONTEND" worktree remove .shipit/wt/demo/beta
  git -C "$FRONTEND" branch -q -D slice/demo/beta
  checked_beta
  reviewer r1 "Review it in frontend/$path."
  [ "$(decision)" != deny ]
  [ "$(git -C "$FRONTEND/$path" rev-parse HEAD)" = "$(git -C "$FRONTEND" rev-parse slice/demo/beta)" ]
  run git -C "$FRONTEND/$path" symbolic-ref -q HEAD
  [ "$status" -ne 0 ]
  [ "$(git -C "$BACKEND" worktree list)" = "$backend" ]
  [ "$(records admitted)" = "$(common "$FRONTEND") r1" ]
}

@test "agents across: a reviewer's worktree in the wrong place or already there is refused, and a refused start leaves none" {
  local wanted before folder=.claude/worktrees/review/demo/beta
  two_repo_goal "$(fixture_with 'gate.check=[]')
[agents.parallel]
agents = 1"
  checked_beta
  before=$(git -C "$FRONTEND" worktree list)
  wanted="ShipIt: start shipit:work-reviewer without isolation: this session is not in the slice's repository. Name a new worktree in its prompt, frontend/$folder/<name>: ShipIt makes it at the checked commit (docs/claude-code.md, The gates)."
  reviewer r1 "Review it in frontend/$folder/r1." "$(as d opus | jq -c '. + {isolation: "worktree"}')"
  [ "$(reason)" = "$wanted" ]
  reviewer r1 'Review it.'
  [ "$(reason)" = "$wanted" ]
  reviewer r1 "Review it in backend/$folder/r1."
  [ "$(reason)" = "$wanted" ]
  reviewer r1 "Review it in frontend/$folder/r1+x."
  [ "$(reason)" = 'ShipIt: the agent cannot start: the worktree name "review/demo/beta/r1+x" is not a plain name.' ]
  reviewer r1 "Review it in frontend/$folder/r1, not in frontend/$folder/r2."
  [ "$(reason)" = 'ShipIt: the agent cannot start: the prompt names two review worktrees.' ]
  denied 'name the slice: add a line' r1 "$PARENT" work-reviewer 'Review it.' "$(as 'demo·beta·informed_review·opus' opus)"
  start r1 "$PARENT" work-reviewer 'shipit-repo: frontend' "$(as d opus)"
  [ "$(reason)" = "ShipIt: shipit:work-reviewer cannot start in $PARENT: with no slice there is no checked commit to make its worktree at. Run \"cd $FRONTEND\" alone in its own Bash call, then start it again." ]
  [ "$(git -C "$FRONTEND" worktree list)" = "$before" ]
  reviewer r1 "Review it in frontend/$folder/r1."
  [ "$(decision)" != deny ]
  before=$(git -C "$FRONTEND" worktree list)
  reviewer r2 "Review it in frontend/$folder/r1."
  [ "$(reason)" = "ShipIt: the agent cannot start: $FRONTEND/$folder/r1 is there already: give the reviewer a new name." ]
  reviewer r2 "Review it in frontend/$folder/r2."
  [ "$(decision)" = deny ]
  [[ $(reason) == *'the setup allows 1'* ]]
  [ "$(git -C "$FRONTEND" worktree list)" = "$before" ]
  [ ! -e "$FRONTEND/$folder/r2" ]
}

@test "agents across: a reviewer's worktree whose checkout fails after git made it is removed, and its name is free again" {
  local path=.claude/worktrees/review/demo/beta/r1 hook before
  two_repo_goal
  checked_beta
  before=$(git -C "$FRONTEND" worktree list)
  hook=$(common "$FRONTEND")/hooks/post-checkout
  printf '#!/bin/sh\nexit 1\n' >"$hook"
  chmod +x "$hook"
  denied "cannot make the worktree $FRONTEND/$path (git worktree add --detach $FRONTEND/$path " \
    r1 "$PARENT" work-reviewer $'shipit-branch: slice/demo/beta\n'"Review it in frontend/$path." "$(as d opus)"
  [ "$(git -C "$FRONTEND" worktree list)" = "$before" ]
  [ ! -e "$FRONTEND/$path" ]
  rm "$hook"
  reviewer r1 "Review it in frontend/$path."
  [ "$(decision)" != deny ]
}

@test "agents across: the record lines of an agent name the slice's repository" {
  local path=frontend/.shipit/wt/demo/beta prompt repo
  prompt=$'shipit-branch: slice/demo/beta\nWork in '"$path."
  two_repo_goal
  repo=$(common "$FRONTEND")
  checked_beta
  maker m1 "$PARENT" "$path" '{"model":"sonnet","effort":"high"}'
  [ "$(decision)" != deny ]
  event SubagentStart "$PARENT" '{"agent_id": "a1", "agent_type": "shipit:maker"}'
  returned PostToolUse m1 maker "$prompt" a1
  maker m2 "$PARENT" "$path"
  [[ $(reason) == *'is still running'* ]]
  event SubagentStop "$PARENT" '{"agent_id": "a1"}'
  jq -e '.agent == "a1" and .goal == "demo" and .slice == "beta" and .role == "maker"' "$(user_folder)/goals/demo/runs.jsonl"
  [ "$(wc -l <"$(user_folder)/goals/demo/runs.jsonl")" -eq 1 ]
  [ "$(jq -r .repo "$(user_folder)/sessions.jsonl")" = "$repo" ]
  # A call that failed launched nothing, so the next maker does not wait for it.
  maker m3 "$PARENT" "$path"
  [ "$(decision)" != deny ]
  returned PostToolUseFailure m3 maker "$prompt"
  maker m4 "$PARENT" "$path"
  [ "$(decision)" != deny ]
  [ "$(jq -r '[.repo, .event, .call] | join(" ")' "$(user_folder)/shipit-makers.jsonl")" = "$repo admitted m1
$repo start m1
$repo run m1
$repo admitted m3
$repo start m3
$repo failed m3
$repo admitted m4
$repo start m4" ]
  # The stop of an agent whose goal is completed by then writes nothing and tells nothing.
  mkdir -p "$(user_folder)/metrics"
  : >"$(user_folder)/metrics/demo.toml"
  mv "$(user_folder)/goals/demo" demo-goal
  event SubagentStop "$PARENT" '{"agent_id": "a1"}'
  [ ! -e "$(user_folder)/goals/demo" ]
  mv demo-goal "$(user_folder)/goals/demo"
  run --separate-stderr "$SHIPIT_BIN" receipt informed-review beta --goal demo --by opus:high --result approve
  [ "$status" -eq 0 ]
  [[ ${lines[0]} == *'opus:high above sonnet:high (claimed: reviewer)' ]]
}

@test "agents across: the run of a goal in one repository is recorded when its agent stops while the session is in another repository" {
  local prompt=$'shipit-branch: slice/solo/alpha\nWork in backend/.shipit/wt/solo/alpha.'
  two_repo_goal
  (cd "$BACKEND" && add_goal solo && plan_ready alpha solo)
  worktree_of "$BACKEND" solo alpha
  starts a1 "$PARENT" maker "$prompt" "$(as d sonnet)"
  event SubagentStart "$PARENT" '{"agent_id": "g1", "agent_type": "shipit:maker"}'
  returned PostToolUse a1 maker "$prompt" g1
  event SubagentStop "$FRONTEND" '{"agent_id": "g1"}'
  [ "$(wc -l <"$(user_folder)/goals/solo/runs.jsonl")" -eq 1 ]
}

@test "agents across: the stop of an agent in a folder of no project says nothing, also with no user folder" {
  local plain
  plain=$(mktemp -d "$BATS_TEST_TMPDIR/plain.XXXXXX")
  unset HOME XDG_DATA_HOME
  event SubagentStop "$plain" '{"agent_id": "a1", "agent_type": "general-purpose"}'
}

@test "agents across: a session that stays in the parent folder continues its agents, and one that left is refused" {
  local folder slice agent
  two_repo_goal
  for slice in alpha beta; do
    starts "$slice" "$PARENT" planner 'Plan it.' "$(as "demo·$slice·planner·opus" opus)"
    event SubagentStart "$PARENT" "{\"agent_id\": \"of-$slice\", \"agent_type\": \"shipit:planner\"}"
  done
  for folder in "$PARENT" "$BACKEND" "$PARENT"; do
    for agent in of-alpha of-beta; do
      message "$folder" "$agent"
      if [[ $folder == "$PARENT" ]]; then
        [ -z "$output" ]
      else
        [ "$(reason)" = "ShipIt: agent $agent works in $PARENT, and the session is now in $BACKEND. Run \"cd $PARENT\" alone in its own Bash call, then send the message again." ]
      fi
    done
  done
}

@test "agents across: the printed rules allow the drafts folder of a session in a parent folder" {
  local rules="$BATS_TEST_TMPDIR/rules"
  two_repo_goal
  (cd "$FRONTEND" && "$SHIPIT_BIN" init --rules-for "$PARENT") | sed -n 's/^Bash(\(.*\))$/\1/p' >"$rules"
  covered 'mkdir -p frontend/.shipit/td/beta' "$rules"
  covered 'mkdir -p .shipit/td/beta' "$rules"
}

@test "agents across: the printed rules allow the commands that status gives in a parent folder" {
  local repo part rules="$BATS_TEST_TMPDIR/rules" said="$BATS_TEST_TMPDIR/said"
  two_repo_goal
  for repo in "$BACKEND" "$FRONTEND"; do
    cd "$repo"
    run --separate-stderr "$SHIPIT_BIN" init --rules-for "$PARENT"
    [ "$status" -eq 0 ]
    [ -z "$(git status --porcelain)" ]
    sed -n 's/^Bash(\(.*\))$/\1/p' <<<"$output" >>"$rules"
  done
  run --separate-stderr "$SHIPIT_BIN" init --rules-for ../nowhere
  [ "$status" -eq 2 ]
  [ -z "$output" ]
  [ "$stderr" = 'shipit: --rules-for needs a folder that is there: ../nowhere' ]
  cd "$PARENT"
  # next_run: the command of beta's next step, as status prints it here.
  next_run() {
    st --goal demo
    sed -n '/^demo\/beta /,/^demo\/gamma /s/^  run: //p' <<<"$output" >>"$said"
  }
  plan_ready beta
  logged_start beta
  worktree_of "$FRONTEND" demo beta
  printf 'work\n' >"$FRONTEND/.shipit/wt/demo/beta/work"
  git -C "$FRONTEND/.shipit/wt/demo/beta" add work
  git -C "$FRONTEND/.shipit/wt/demo/beta" commit -q -m work
  next_run
  (cd "$FRONTEND/.shipit/wt/demo/beta" && "$SHIPIT_BIN" check >/dev/null)
  next_run
  "$SHIPIT_BIN" receipt informed-review beta --goal demo --author sonnet:high --by opus:high --result approve >/dev/null
  "$SHIPIT_BIN" receipt test-drive beta --goal demo --author sonnet:high --by opus:medium --result pass >/dev/null
  next_run
  git -C "$FRONTEND" worktree add -q -b worktree-agent-a1 .claude/worktrees/agent-a1
  printf '%s\n' '{"kind":"run","version":2,"session":"s1","agent":"a1","role":"maker","goal":"demo","slice":"beta","time":"2026-11-29T10:02:00Z"}' \
    >"$(user_folder)/goals/demo/runs.jsonl"
  st --goal demo --all
  sed -n 's/^worktree .* its agent ended: //p' <<<"$output" | sed 's/, then /\n/' >>"$said"
  [ "$(sed 's/ --from .*//' "$said")" = "cd frontend/.shipit/wt/demo/beta && shipit check
shipit receipt informed-review beta
git -C frontend push -u origin slice/demo/beta
git -C frontend worktree remove $FRONTEND/.claude/worktrees/agent-a1 --force
git -C frontend branch -d worktree-agent-a1" ]
  echo 'git -C frontend/.claude/worktrees/review/demo/beta/r1-informed switch --detach slice/demo/beta' >>"$said"
  while IFS= read -r part; do
    covered "$part" "$rules" || {
      echo "no rule for: $part"
      return 1
    }
  done < <(sed 's/ && /\n/g' "$said")
  for part in 'git -C frontend push origin main' \
    'git -C frontend/.claude/worktrees/review/demo/beta/r1-informed commit -m x'; do
    run covered "$part" "$rules"
    [ "$status" -eq 1 ]
  done
}
