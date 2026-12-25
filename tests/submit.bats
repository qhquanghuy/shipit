#!/usr/bin/env bats

bats_require_minimum_version 1.5.0
load helpers
load slice-helpers

# write_plan_review <file> [outcome]: a plan review of slice beta; an outcome "oops" is not one.
write_plan_review() {
  {
    printf '## Form\n\n```toml\nkind = "plan-review"\noutcome = "%s"\ninput = "a build plan"\n```\n\n' "${2-approve}"
    printf '## Summary\nIt holds.\n\n## Done-when\n- [covered] DW1: slice beta\n\n'
    printf '## Verified\n- none\n\n## Inferred\n- none\n\n## Unverifiable\n- none\n'
  } >"$1"
}

@test "submit: a plan review is checked, put in the store and given its receipt in one call" {
  make_slice_repo
  write_build_plan beta "the plan"
  write_plan_review review.md
  run --separate-stderr "$SHIPIT_BIN" submit plan-review review.md --goal demo --slice beta --author opus:high --by fable:high
  [ "$status" -eq 0 ]
  [ "${lines[0]}" = 'valid plan-review: approve (0 must fix, 0 nice to fix, 0 must answer)' ]
  [ "${lines[1]}" = "stored $(user_folder)/goals/demo/slices/beta/plan-review.md" ]
  [[ ${lines[2]} == 'receipt written: plan-review for beta'* ]]
  [ "$(cat "$(user_folder)/goals/demo/slices/beta/plan-review.md")" = "$(cat review.md)" ]
  key=$(git hash-object --no-filters "$(user_folder)/goals/demo/slices/beta/build-plan.md")
  [ -e "$(user_folder)/receipts/plan-review/$key.json" ]
}

@test "submit: a draft that is not valid exits 1 with validate's message and stores and records nothing" {
  make_slice_repo
  write_build_plan beta "the plan"
  write_plan_review review.md oops
  run --separate-stderr "$SHIPIT_BIN" submit plan-review review.md --goal demo --slice beta --author opus:high --by fable:high
  [ "$status" -eq 1 ]
  [[ $stderr == "shipit: review.md is not a valid plan-review:"* ]]
  [ -z "$output" ]
  [ ! -e "$(user_folder)/goals/demo/slices/beta/plan-review.md" ]
  [ ! -e "$(store)/receipts" ]
}
