#!/usr/bin/env bats

bats_require_minimum_version 1.5.0
load helpers
load slice-helpers

# ship <args>: run shipit, stdout in $output, stderr in $stderr.
ship() {
  run --separate-stderr "$SHIPIT_BIN" "$@"
}

# passes <args>: the same, and the test stops when it does not exit 0.
passes() {
  ship "$@"
  [ "$status" -eq 0 ] || {
    echo "shipit $*: exit $status: $stderr" >&2
    return 1
  }
}

# shows <text>: whole lines of $output, one after the other.
shows() {
  [[ $'\n'"$output"$'\n' == *$'\n'"$1"$'\n'* ]] || {
    printf 'not shown:\n%s\nin:\n%s\n' "$1" "$output"
    return 1
  }
}

# lacks <pattern>: no line of $output has it.
lacks() {
  [ "$(grep -cE -- "$1" <<<"$output" || true)" = 0 ]
}

# files_of <folder>...: every file below, as text to compare.
files_of() {
  find "$@" -type f -exec cksum {} + | sort
}

# other_setup: a setup for frontend with another base branch and another order of the models.
other_setup() {
  fixture_with 'gate.check=[]' 'gate.base="trunk"' 'agents.order=["haiku", "opus", "sonnet", "fable"]'
}

# on_trunk: frontend's base is trunk, as other_setup says.
on_trunk() {
  git -C "$FRONTEND" branch -m main trunk
}

# no_hooks <repository>: its git hooks go, since they run the installed shipit.
no_hooks() {
  rm -f "$1/.git/hooks/pre-push" "$1/.git/hooks/pre-commit"
}

# worktree_of <repository> <slice> <base>: the slice's worktree with one commit of work, where
# `shipit start` makes it; its path is $WT.
worktree_of() {
  WT="$1/.shipit/wt/demo/$2"
  no_hooks "$1"
  printf '/.shipit/wt/\n' >>"$1/.git/info/exclude"
  git -C "$1" worktree add -q "$WT" -b "slice/demo/$2" "$3"
  printf 'work\n' >"$WT/$2-work"
  git -C "$WT" add "$2-work"
  git -C "$WT" commit -q -m "work on $2"
}

# check_in <worktree>: a passing shipit check there.
check_in() {
  (cd "$1" && "$SHIPIT_BIN" check >/dev/null)
}

# draft_plan_review <file>: an approving plan review of beta.
draft_plan_review() {
  {
    printf '## Form\n\n```toml\nkind = "plan-review"\noutcome = "approve"\ninput = "a build plan"\n```\n\n'
    printf '## Summary\nIt holds.\n\n## Done-when\n- [covered] DW2: slice beta\n'
    printf '\n## %s\n- none\n' Verified Inferred Unverifiable
  } >"$1"
}

# draft_roadmap <file>: the stored roadmap of the goal demo as a whole draft.
draft_roadmap() {
  {
    printf '## Form\n\n```toml\nkind = "roadmap"\noutcome = "ready-for-review"\ninput = "a goal"\n```\n\n'
    cat "$(user_folder)/goals/demo/roadmap.v1.md"
    printf '\n## Goal\nThe demo goal.\n\n## Shared contracts\n- none\n\n## Owner decisions\n- none\n\n## Risks\n- none\n'
  } >"$1"
}

# draft_plan <file>: a valid build plan of beta.
draft_plan() {
  {
    printf '## Form\n\n```toml\nkind = "build-plan"\noutcome = "ready-for-review"\ninput = "slice beta of goal demo"\n```\n'
    printf '\n## %s\nnone\n' Goal Architecture 'Global constraints'
    printf '\n## Done-when coverage\nBeta meets DW2.\n\n```toml\nDW2 = ["beta works"]\n```\n'
    printf '\n## Steps\n1. Make it.\n'
    printf '\n## %s\nnone\n' 'Review focus' 'Needs from other slices' 'Decisions for the owner'
  } >"$1"
}

@test "across: a goal over two repositories is stored, planned and read from a parent folder" {
  local dir
  two_repo_goal
  dir="$(user_folder)/goals/demo"
  draft_roadmap road.md
  draft_plan plan.md
  rm -r "$dir"
  cp "$SHIPIT_SRC/tests/fixtures/goal.md" goal.md
  passes store put goal goal.md --goal demo --repo backend=backend --repo "frontend=$FRONTEND"
  [ "$output" = "stored $dir/goal.v1.md" ]
  passes validate roadmap road.md --goal demo
  passes store put roadmap road.md --goal demo
  [ "$output" = "stored $dir/roadmap.v1.md" ]
  passes store put build-plan plan.md --goal demo --slice beta
  [ "$output" = "stored $dir/slices/beta/build-plan.md" ]
  passes store show build-plan --slice beta --goal demo --copy
  [ "$output" = "copied $FRONTEND/.shipit/td/beta/store/build-plan.md" ]
  passes store show roadmap --goal demo --copy
  [ "$output" = "copied $BACKEND/.shipit/td/demo/store/roadmap.v1.md" ]
  # A repository that the goal does not name works for it too, and is left as it is.
  cd "$(make_repo)"
  passes store show build-plan --slice beta --goal demo
  "$SHIPIT_BIN" store show build-plan --slice beta --goal demo | cmp - "$PARENT/plan.md"
  passes store show build-plan --slice beta --goal demo --copy
  [ "$output" = "copied $FRONTEND/.shipit/td/beta/store/build-plan.md" ]
  [ ! -e .shipit ]
}

@test "across: complete refuses a goal over several repositories and changes nothing" {
  local before
  two_repo_goal
  cd "$BACKEND"
  before=$(files_of "$(user_folder)" "$BACKEND" "$FRONTEND")
  ship complete demo --confirm
  [ "$status" -eq 2 ]
  [ "$stderr" = 'shipit: goal "demo" is over several repositories (backend, frontend): this version of ShipIt stores and checks its roadmap, and runs none of its slices' ]
  [ "$(files_of "$(user_folder)" "$BACKEND" "$FRONTEND")" = "$before" ]
}

@test "across: receipts and the logbook follow the setup of the slice's repository" {
  local book
  two_repo_goal "$(other_setup)"
  on_trunk
  book="$(user_folder)/goals/demo/logbook.jsonl"
  write_build_plan beta "the plan"
  # opus ranks above sonnet in backend's order, and below it in frontend's.
  ship receipt plan-review beta --author sonnet:high --by opus:high --result approve --goal demo
  [ "$status" -eq 1 ]
  [[ $stderr == "shipit: opus:high ranks below its author sonnet:high in the setup's order:"* ]]
  passes receipt plan-review beta --author opus:high --by sonnet:high --result approve --goal demo
  worktree_of "$FRONTEND" beta trunk
  logged_start beta
  check_in "$WT"
  passes receipt informed-review beta --author opus:high --by sonnet:high --result approve --goal demo
  [ "$(find "$FRONTEND/.git/shipit/receipts/review" -name informed-review.json | wc -l)" -eq 1 ]
  passes log beta note --text one --goal demo
  passes log proof note --text two --goal demo
  [ "$(jq -r '[.slice, .event, .text // .kind // ""] | join(" ")' "$book")" = "beta receipt plan-review
beta started 
beta receipt informed-review
beta note one
proof note two" ]
  [ ! -e "$BACKEND/.git/shipit" ]
}

@test "across: the roadmap's plan review follows the first repository's setup, and submit stores and records from a parent folder" {
  local key
  two_repo_goal "$(other_setup)"
  on_trunk
  ship receipt plan-review roadmap --author opus:high --by sonnet:high --result approve --goal demo
  [ "$status" -eq 1 ]
  [[ $stderr == "shipit: sonnet:high ranks below its author opus:high in the setup's order:"* ]]
  passes receipt plan-review roadmap --author sonnet:high --by opus:high --result approve --goal demo
  write_build_plan beta "the plan"
  draft_plan_review review.md
  passes submit plan-review review.md --goal demo --slice beta --author opus:high --by sonnet:high
  cmp review.md "$(user_folder)/goals/demo/slices/beta/plan-review.md"
  key=$(git hash-object --no-filters "$(user_folder)/goals/demo/slices/beta/build-plan.md")
  [ -e "$(user_folder)/receipts/plan-review/$key.json" ]
  cd "$BACKEND"
  st
  grep -q '^goal demo: roadmap reviewed' <<<"$output"
}

@test "across: a slice whose repository is not known or gone takes no receipt and no log line" {
  local before road refusal
  two_repo_goal
  road="$(user_folder)/goals/demo/roadmap.v1.md"
  write_build_plan beta "the plan"
  cp "$road" whole.md
  sed -i '/^name = "beta"$/{n;d}' "$road"
  refused() {
    before=$(files_of "$(user_folder)")
    ship receipt plan-review beta --author opus:high --by fable:high --result approve --goal demo
    [ "$status" -eq 2 ]
    [ "$stderr" = "$refusal" ]
    ship log beta note --text one --goal demo
    [ "$status" -eq 2 ]
    [ "$stderr" = "$refusal" ]
    [ "$(files_of "$(user_folder)")" = "$before" ]
    [ -z "$(find "$PARENT" -path '*/.git/shipit*')" ]
  }
  refusal='shipit: slice "beta" names no repository of goal "demo" (backend, frontend): store a roadmap version that names one'
  refused
  cp whole.md "$road"
  mv "$FRONTEND" moved
  refusal="shipit: repository frontend: no git working copy at $FRONTEND; if it moved: shipit store repo frontend=<new path> --goal demo"
  refused
}

@test "across: wait from a parent folder ends the slice in its own repository" {
  local refs squash other="$BATS_TEST_TMPDIR/other"
  two_repo_goal
  worktree_of "$FRONTEND" beta main
  git init -q --bare -b main "$BATS_TEST_TMPDIR/origin.git"
  git -C "$FRONTEND" remote add origin "$BATS_TEST_TMPDIR/origin.git"
  git -C "$FRONTEND" push -q origin main slice/demo/beta
  check_in "$WT"
  (cd "$FRONTEND" && "$SHIPIT_BIN" receipt informed-review beta --goal demo --author sonnet:high --by opus:high --result approve >/dev/null)
  git clone -q "$BATS_TEST_TMPDIR/origin.git" "$other"
  git -C "$other" merge -q --squash origin/slice/demo/beta >/dev/null
  git -C "$other" -c user.name=t -c user.email=t@example.invalid commit -q -m "beta (#1)"
  git -C "$other" push -q origin main
  squash=$(git -C "$other" rev-parse HEAD)
  refs=$(git -C "$BACKEND" for-each-ref)
  passes wait beta --timeout 5 --every 1 --goal demo
  [ "$output" = "beta is merged into origin/main by $squash
fast-forwarded main to origin/main
logged shipped for beta
removed the worktree $WT
deleted the branch slice/demo/beta" ]
  [ "$(git -C "$FRONTEND" rev-parse main)" = "$squash" ]
  [ ! -e "$WT" ]
  [ "$(git -C "$BACKEND" for-each-ref)" = "$refs" ]
}

@test "across: check compares the goal in the slice's repository and fails in another one of the goal" {
  local setup repo
  setup=$(fixture_with "gate.check=[\"$SHIPIT_BIN coverage -- bash fake-suite\"]")
  two_repo_goal
  for repo in "$BACKEND" "$FRONTEND"; do
    cd "$repo"
    no_hooks "$repo"
    printf 'echo "ok 1 one"\n' >fake-suite
    git add fake-suite
    write_setup "$setup"
  done
  worktree_of "$FRONTEND" beta main
  cd "$WT"
  commit_map demo beta 'DW9 = ["one"]'
  ship check
  [ "$status" -eq 1 ]
  [[ $stderr == *"DW2: in meets but not in the map"* ]]
  worktree_of "$BACKEND" beta main
  cd "$WT"
  commit_map demo beta 'DW2 = ["one"]'
  mkdir -p "$BACKEND/.git/shipit/started/demo"
  : >"$BACKEND/.git/shipit/started/demo/beta"
  ship check
  [ "$status" -eq 1 ]
  [[ $stderr == *"slice \"beta\" of goal \"demo\" is in repository frontend ($FRONTEND), not in this one"* ]]
}

@test "across: status shows each slice with its repository and next step from the parent folder and from each repository" {
  local alpha beta where summary
  two_repo_goal "$(fixture_with 'gate.check=[]')
[review]
full_paths = [\"src/beta.rs\"]"
  plan_ready alpha
  plan_ready beta
  worktree_of "$FRONTEND" beta main
  logged_start beta
  mkdir -p "$FRONTEND/.shipit/td/beta"
  echo 'Which one?' >"$FRONTEND/.shipit/td/beta/question.md"
  alpha='demo/alpha (backend): build plan ready. Next: lead: start it with shipit start alpha --goal demo. Claims: plan-review claimed: author, reviewer.
  run: shipit start alpha --goal demo'
  beta='demo/beta (frontend): made. Next: run shipit check on slice/demo/beta. Claims: plan-review claimed: author, reviewer. Review estimate: full (risky path src/beta.rs).'
  passes status --all
  shows "$alpha
$beta
  worktree: frontend/.shipit/wt/demo/beta
  run: cd frontend/.shipit/wt/demo/beta && shipit check"
  grep -q '^  main lead: .*ask the owner: frontend/.shipit/td/beta/question.md' <<<"$output"
  cd "$BACKEND"
  passes status --all
  where="$FRONTEND/.shipit/wt/demo/beta"
  shows "$alpha
$beta
  worktree: $where
  run: cd $where && shipit check"
  cd "$FRONTEND"
  passes status --all
  shows "$alpha
$beta
  run: shipit check"
  passes status --summary beta --goal demo
  summary=$output
  cd "$PARENT"
  passes status --summary beta --goal demo
  [ "$output" = "$summary" ]
  passes status --goal demo --json
  [ "$(jq -c '[.goals[0].slices[] | [.name, .repo]]' <<<"$output")" = '[["alpha","backend"],["beta","frontend"],["gamma","frontend"],["proof",null]]' ]
  [ "$(jq '.goals[0].slices[3] | has("repo")' <<<"$output")" = false ]
}

@test "across: status in a repository the goal does not name shows it only with --all or --goal" {
  two_repo_goal
  worktree_of "$FRONTEND" beta main
  logged_start beta
  cd "$(make_repo)"
  passes status
  [[ $output != *demo* ]]
  passes status --all
  shows 'demo in backend, frontend: shipit status --goal demo'
  passes status --goal demo
  grep -q '^demo/beta (frontend): ' <<<"$output"
  shows "  worktree: $FRONTEND/.shipit/wt/demo/beta"
  passes log beta note --text one --goal demo
  [ ! -e .git/shipit ]
}

@test "across: a repository that is gone or has no setup is named on the goal's line, and no slice reads as not started" {
  local road
  two_repo_goal
  road="$(user_folder)/goals/demo/roadmap.v1.md"
  (cd "$BACKEND" && add_goal other)
  mv "$FRONTEND" moved
  passes status
  shows "demo: repository frontend: no git working copy at $FRONTEND; if it moved: shipit store repo frontend=<new path> --goal demo"
  lacks '^demo/'
  cd "$BACKEND"
  passes status --all
  shows "demo: repository frontend: no git working copy at $FRONTEND; if it moved: shipit store repo frontend=<new path> --goal demo"
  lacks '^demo/'
  grep -q '^other/alpha: planned\.' <<<"$output"
  cd "$PARENT"
  mv moved "$FRONTEND"
  no_hooks "$FRONTEND"
  git -C "$FRONTEND" rm -q .config/shipit.toml
  git -C "$FRONTEND" commit -q -m "no setup"
  passes status
  grep -qF "demo: repository frontend ($FRONTEND): no setup file at .config/shipit.toml" <<<"$output"
  lacks '^demo/'
  git -C "$FRONTEND" reset -q --hard HEAD~1
  # beta runs in a repository that the list no longer has.
  git -C "$FRONTEND" branch slice/demo/beta main
  logged_start beta
  sed -i '/^name = "beta"$/{n;s/frontend/web/}' "$road"
  passes status --all
  grep -q '^goal demo: .*slice "beta" is in repository "web", which goal "demo" does not have (backend, frontend): store a roadmap version that names one of them' <<<"$output"
  lacks '^demo/beta'
  grep -q '^demo/alpha (backend): planned\.' <<<"$output"
}

@test "across: personal settings that do not fit one repository are told on the goal's line, and the goals of another are still shown" {
  two_repo_goal
  (cd "$BACKEND" && add_goal other)
  mkdir -p "$XDG_CONFIG_HOME/shipit"
  printf '[project."%s".models]\nmaker = "nosuch:high"\n' "$FRONTEND" >"$XDG_CONFIG_HOME/shipit/user.toml"
  cd "$BACKEND"
  "$SHIPIT_BIN" setup >/dev/null
  st
  echo "exit $status: $stderr"
  [ "$status" -eq 0 ]
  grep -q '^other/alpha: planned' <<<"$output"
  grep -q '^demo: repository frontend (' <<<"$output"
}

@test "across: the printed removal of a shipped slice's worktree runs from the parent folder and from another repository" {
  local where line
  two_repo_goal
  rm -f "$FRONTEND/.git/hooks/pre-push" "$FRONTEND/.git/hooks/pre-commit"
  logged_start beta
  ship_entry beta
  for where in "$PARENT" "$BACKEND"; do
    git -C "$FRONTEND" worktree add -q "$FRONTEND/.shipit/wt/demo/beta" -B slice/demo/beta main
    cd "$where"
    st --all
    [ "$status" -eq 0 ]
    line=$(grep 'slice demo/beta shipped: ' <<<"$output")
    bash -c "${line#*shipped: }"
    [ ! -e "$FRONTEND/.shipit/wt/demo/beta" ]
  done
}

# goal_in <repository> <name>: a goal in one repository whose slice alpha, with a counting build
# plan, owns the file that demo's slice beta owns.
goal_in() {
  (cd "$1" && add_goal "$2")
  sed -i 's|^owns = \["src/alpha.rs", "docs/alpha/"\]$|owns = ["src/beta.rs"]|;/^name = "beta"$/,/^owns/s|src/beta.rs|src/other.rs|' \
    "$(user_folder)/goals/$2/roadmap.v1.md"
  plan_ready alpha "$2"
}

# with_cap <n>: a setup that lets <n> slices run at once.
with_cap() {
  fixture_with 'gate.check=[]'
  printf '\n[agents.parallel]\nslices = %s\n' "$1"
}

@test "across: each repository counts only its own started slices, against its own cap" {
  two_repo_goal "$(with_cap 1)"
  no_hooks "$BACKEND"
  (cd "$BACKEND" && write_setup "$(with_cap 1)")
  worktree_of "$FRONTEND" beta main
  logged_start beta
  goal_in "$BACKEND" back
  goal_in "$FRONTEND" front
  # started_in <folder> <counts>: the first line of status there ends with these counts.
  started_in() {
    cd "$1"
    passes status
    [[ ${lines[0]} == "open findings: "*" · started: $2" ]] || {
      echo "in $1: ${lines[0]}"
      return 1
    }
  }
  started_in "$PARENT" 'backend 0 of 1, frontend 1 of 1'
  started_in "$FRONTEND" 'frontend 1 of 1, backend 0 of 1'
  ship start alpha --goal front
  [ "$status" -eq 1 ]
  [ "$stderr" = 'shipit: 1 slices are started and not shipped, in demo ([agents.parallel] slices = 1): ship one first' ]
  cd "$BACKEND"
  passes start alpha --goal back
  git -C "$FRONTEND" branch slice/demo/gamma main
  started_in "$PARENT" 'backend 1 of 1, frontend 2 of 1 (over the cap)'
  git -C "$FRONTEND" branch -q -D slice/demo/gamma
  cd "$FRONTEND"
  write_setup "$(with_cap 2)"
  ship start alpha --goal front
  [ "$status" -eq 1 ]
  [ "$stderr" = 'shipit: front/alpha and demo/beta own overlapping paths (src/beta.rs): wait for demo/beta to ship' ]
}

@test "across: a goal in one repository takes its commands with --goal from a parent folder" {
  local goal folder dir
  two_repo_goal
  no_hooks "$BACKEND"
  draft_plan plan.md
  draft_plan_review review.md
  said() {
    passes "$@"
    echo "$output"
  }
  # The same goal twice, on other paths: one from inside its repository, one from the parent.
  for goal in inside outside; do
    (cd "$BACKEND" && add_goal "$goal")
    ship_entry alpha "$goal"
    folder=$BACKEND
    if [[ $goal == outside ]]; then
      folder=$PARENT
      sed -i 's|"src/|"lib/|g; s|"docs/|"lib/docs/|g' "$(user_folder)/goals/$goal/roadmap.v1.md"
    fi
    cd "$folder"
    dir="$BATS_TEST_TMPDIR/$goal"
    mkdir "$dir"
    sed "s/goal demo/goal $goal/" "$PARENT/plan.md" >"$dir/plan.md"
    {
      said store put build-plan "$dir/plan.md" --goal "$goal" --slice beta
      said receipt plan-review beta --from "$PARENT/review.md" --author opus:high --by fable:high --goal "$goal"
      said start beta --goal "$goal"
      said log beta note --text one --goal "$goal"
      said store show build-plan --goal "$goal" --slice beta
      passes status --goal "$goal" --json
      jq -c '.goals[0].slices[] | [.name, .state, .started, .branch]' <<<"$output"
      jq -c 'del(.time)' "$(user_folder)/goals/$goal/logbook.jsonl"
      git -C "$BACKEND" ls-tree -r "slice/$goal/beta"
      (cd "$(user_folder)/goals/$goal" && find . -type f | sort)
      (cd "$BACKEND/.shipit/wt/$goal" && find . -type f -not -name .git | sort)
    } >"$dir/seen"
    # The two plans name their goals, so their keys differ.
    key=$(git hash-object --no-filters "$(user_folder)/goals/$goal/slices/beta/build-plan.md")
    sed "s/$goal/GOAL/g; s/$key/KEY/g; s/${key:0:12}/KEY/g" "$dir/seen" >"$dir/same"
  done
  grep -qxF "started beta on slice/outside/beta; its worktree: $BACKEND/.shipit/wt/outside/beta" "$dir/seen"
  diff "$BATS_TEST_TMPDIR/inside/same" "$BATS_TEST_TMPDIR/outside/same"
  [ -z "$(git -C "$FRONTEND" for-each-ref 'refs/heads/slice')" ]
}

@test "across: pack prints the rules of the slice's repository, and of the first one for the goal, from a parent folder" {
  local back front
  two_repo_goal "$(fixture_with 'gate.check=[]' | sed '/^\[packs\]$/a addons = ["property-tests"]')"
  back=$(cd "$BACKEND" && "$SHIPIT_BIN" pack)
  front=$(cd "$FRONTEND" && "$SHIPIT_BIN" pack)
  [ "$back" != "$front" ]
  passes pack --goal demo --slice beta
  [ "$output" = "$front" ]
  passes pack --goal demo
  [ "$output" = "$back" ]
  ship pack
  [ "$status" -eq 2 ]
  [ -z "$output" ]
  [[ $stderr == "shipit: not inside a git repository;"* ]]
  ship pack --goal demo --slice nope
  [ "$status" -eq 2 ]
  [ -z "$output" ]
  [ "$stderr" = 'shipit: no slice named "nope" in the roadmap of goal "demo"' ]
  cd "$BACKEND"
  passes pack --slice beta --goal demo
  [ "$output" = "$front" ]
  ship pack --slice beta
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: usage: shipit pack [--goal <name> [--slice <name>]]" ]
}

@test "across: pack refuses a goal that the store does not have, inside a repository too" {
  two_repo_goal
  cd "$BACKEND"
  ship pack --goal typo
  [ "$status" -eq 2 ]
  [ -z "$output" ]
  [ "$stderr" = 'shipit: no goal named "typo" in the store' ]
}

@test "across: a form is checked from a parent folder with no setup, and its next step names the goal" {
  local refusal
  two_repo_goal
  draft_plan_review review.md
  draft_plan plan.md
  grep -v '^## Summary$' review.md >short.md
  passes validate plan-review review.md
  [ "$output" = "valid plan-review: approve (0 must fix, 0 nice to fix, 0 must answer)
Next: shipit receipt plan-review <slice|roadmap> --from review.md --goal <goal>" ]
  passes validate build-plan plan.md
  [ "$output" = "valid build-plan: ready-for-review" ]
  ship validate plan-review short.md
  [ "$status" -eq 1 ]
  refusal=$stderr
  cp review.md short.md "$BACKEND"
  cd "$BACKEND"
  ship validate plan-review short.md
  [ "$status" -eq 1 ]
  [ "$stderr" = "$refusal" ]
  passes validate plan-review review.md
  [ "${lines[1]}" = "Next: shipit receipt plan-review <slice|roadmap> --from review.md" ]
}
