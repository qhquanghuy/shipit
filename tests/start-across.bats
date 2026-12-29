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
    echo "shipit $*: exit $status: $stderr"
    return 1
  }
}

# files_of <folder>...: every file below, as text to compare.
files_of() {
  find "$@" -type f -exec cksum {} + | sort
}

# draft_roadmap <file>: the stored roadmap of the goal demo as a whole draft.
draft_roadmap() {
  {
    printf '## Form\n\n```toml\nkind = "roadmap"\noutcome = "ready-for-review"\ninput = "a goal"\n```\n\n'
    cat "$(user_folder)/goals/demo/roadmap.v1.md"
    printf '\n## Goal\nThe demo goal.\n\n## Shared contracts\n- none\n\n## Owner decisions\n- none\n\n## Risks\n- none\n'
  } >"$1"
}

@test "across: a goal over two repositories is stored, planned and read from a parent folder" {
  local dir plan
  two_repo_goal
  dir="$(user_folder)/goals/demo"
  plan="$SHIPIT_SRC/tests/fixtures/build-plan.md"
  draft_roadmap road.md
  rm -r "$dir"
  cp "$SHIPIT_SRC/tests/fixtures/goal.md" goal.md
  passes store put goal goal.md --goal demo --repo backend=backend --repo "frontend=$FRONTEND"
  [ "$output" = "stored $dir/goal.v1.md" ]
  passes validate roadmap road.md --goal demo
  passes store put roadmap road.md --goal demo
  [ "$output" = "stored $dir/roadmap.v1.md" ]
  passes store put build-plan "$plan" --goal demo --slice beta
  [ "$output" = "stored $dir/slices/beta/build-plan.md" ]
  passes store show build-plan --slice beta --goal demo --copy
  [ "$output" = "copied $FRONTEND/.shipit/td/beta/store/build-plan.md" ]
  passes store show roadmap --goal demo --copy
  [ "$output" = "copied $BACKEND/.shipit/td/demo/store/roadmap.v1.md" ]
  # A repository that the goal does not name works for it too, and is left as it is.
  cd "$(make_repo)"
  passes store show build-plan --slice beta --goal demo
  "$SHIPIT_BIN" store show build-plan --slice beta --goal demo | cmp - "$plan"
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
