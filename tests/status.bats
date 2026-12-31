#!/usr/bin/env bats

bats_require_minimum_version 1.5.0
load helpers
load slice-helpers

# split_alpha [meets]: alpha is split into a new part alpha-a that owns what alpha owns and meets [meets].
split_alpha() {
  local road
  road="$(user_folder)/goals/demo/roadmap.v1.md"
  sed -i '/^name = "alpha"$/a split_into = ["alpha-a"]' "$road"
  sed -i "/^\[\[proof\]\]/i [[slice]]\nname = \"alpha-a\"\nafter = []\nmeets = [${1:-}]\nowns = [\"src/alpha.rs\", \"docs/alpha/\"]\ntest_drive = false\n" "$road"
}

PUSHED="owner: merge the pull request; lead: shipit log alpha shipped --merge <merge commit> --goal demo"
READY="lead: git push -u origin slice/demo/alpha; $PUSHED"

@test "status: a slice walks from planned to shipped" {
  suite_repo
  st
  [ "$status" -eq 0 ]
  [ "$(sed -n 1p <<<"$output")" = "open findings: must fix 0, must answer 0, nice to fix 0 · started: 0 of 5" ]
  [ "$(sed -n 2p <<<"$output")" = "goal demo: roadmap needs a review (shipit receipt plan-review roadmap --goal demo). roadmap v1: stored by hand, not recorded." ]
  [ "$(the_line alpha)" = "demo/alpha: planned. Next: planner: write the build plan at $(user_folder)/goals/demo/slices/alpha/build-plan.md" ]
  [ "$(the_line proof)" = "demo/proof: planned. Next: wait for beta, gamma to ship" ]
  write_build_plan alpha "the plan"
  st
  [ "$(the_line alpha)" = "demo/alpha: build plan ready. Next: lead: start it with shipit start alpha --goal demo" ]
  plan_ready alpha
  plan_ready beta
  "$SHIPIT_BIN" receipt plan-review roadmap --author opus:high --by fable:high --result approve
  st
  [ "$(sed -n 2p <<<"$output")" = "goal demo: roadmap reviewed (claimed: author, reviewer). roadmap v1: stored by hand, not recorded." ]
  [ "$(the_line alpha)" = "demo/alpha: build plan ready. Next: lead: start it with shipit start alpha --goal demo. Claims: plan-review claimed: author, reviewer." ]
  [ "$(the_line beta)" = "demo/beta: build plan ready. Next: wait for alpha to ship. Claims: plan-review claimed: author, reviewer." ]
  mapped_work alpha DW1
  st
  [ "$(the_line alpha)" = "demo/alpha: made. Next: run shipit check on slice/demo/alpha. Claims: plan-review claimed: author, reviewer. Started without shipit start." ]
  [[ $output == *"started: 1 of 5"* ]]
  check_here
  st
  [ "$(the_line alpha)" = "demo/alpha: checked. Next: missing: informed review. Claims: plan-review claimed: author, reviewer. Started without shipit start." ]
  "$SHIPIT_BIN" receipt informed-review alpha --author sonnet:high --by opus:high --result approve
  "$SHIPIT_BIN" receipt second-opinion alpha --author sonnet:high --by opus:high --result approve
  st
  [ "$(the_line alpha)" = "demo/alpha: ready to ship. Next: $READY. Claims: plan-review claimed: author, reviewer; informed-review claimed: author, reviewer; second-opinion claimed: author, reviewer. Started without shipit start." ]
  git checkout -q main
  git merge -q --no-ff slice/demo/alpha -m "merge alpha"
  lg alpha shipped --merge HEAD
  [ "$status" -eq 0 ]
  st --json
  [ "$(jq -c '.goals[0].slices[] | select(.name == "alpha") | [.branch, has("review")]' <<<"$output")" = '["slice/demo/alpha",false]' ]
  st
  [[ $output == *"started: 0 of 5"* ]]
  [[ $output == *"shipped (demo): alpha"* ]]
  [ "$(the_line beta)" = "demo/beta: build plan ready. Next: lead: start it with shipit start beta --goal demo. Claims: plan-review claimed: author, reviewer." ]
}

@test "status: a ready slice names the push command until its branch is pushed" {
  suite_repo
  ready alpha DW1
  git init -q --bare "$BATS_TEST_TMPDIR/origin.git"
  git remote add origin "$BATS_TEST_TMPDIR/origin.git"
  git push -q -u origin slice/demo/alpha
  st
  [ "$(the_line alpha)" = "demo/alpha: ready to ship. Next: $PUSHED. Claims: plan-review claimed: author, reviewer; informed-review claimed: author, reviewer; second-opinion claimed: author, reviewer. Started without shipit start." ]
  git update-ref refs/remotes/origin/slice/demo/alpha main
  st
  [ "$(the_line alpha)" = "demo/alpha: ready to ship. Next: $READY. Claims: plan-review claimed: author, reviewer; informed-review claimed: author, reviewer; second-opinion claimed: author, reviewer. Started without shipit start." ]
}

@test "status: a roadmap reviewed with fixes is reviewed" {
  suite_repo
  run "$SHIPIT_BIN" receipt plan-review roadmap --author opus:high --by fable:high --result approve-after-fixes --finding 'issue (blocking): one slice is too big'
  [ "$status" -eq 0 ]
  st
  [ "$(sed -n 2p <<<"$output")" = "goal demo: roadmap reviewed (claimed: author, reviewer). roadmap v1: stored by hand, not recorded." ]
}

@test "status: a light slice is ready to ship with the informed review alone" {
  suite_repo
  plan_ready alpha
  mapped_work alpha DW1
  check_here
  "$SHIPIT_BIN" receipt informed-review alpha --author sonnet:high --by opus:high --result approve
  st
  [ "$(the_line alpha)" = "demo/alpha: ready to ship. Next: $READY. Claims: plan-review claimed: author, reviewer; informed-review claimed: author, reviewer. Started without shipit start." ]
}

@test "status: a slice not started shows a full review estimate from its owns" {
  make_slice_repo
  write_setup "$(cat .config/shipit.toml)"$'\n\n[review]\nfull_paths = ["docs/"]'
  st
  [ "$status" -eq 0 ]
  [ "$(the_line alpha)" = "demo/alpha: planned. Next: planner: write the build plan at $(user_folder)/goals/demo/slices/alpha/build-plan.md. Review estimate: full (risky path docs/alpha)." ]
  [[ $(the_line beta) != *Review* ]]
  st --json
  [ "$(jq -c '.goals[0].slices[] | select(.name == "alpha") | .review' <<<"$output")" = '{"level":"full","from":"owns","reasons":["risky path docs/alpha"]}' ]
  [ "$(jq -c '.goals[0].slices[] | select(.name == "proof") | has("review")' <<<"$output")" = false ]
}

@test "status: a lock file, a risky path, more files than review.light_max_files, an edited mapped test or a base given by hand make the review full" {
  suite_repo
  write_setup "$(cat .config/shipit.toml)"$'\n\n[review]\nfull_paths = ["risky/"]\nlight_max_files = 3'
  mkdir -p tests .shipit/coverage/demo
  printf '@test "one" {\n  true\n}\n\n@test "two" {\n  true\n}\n' >tests/one.bats
  printf 'DW3 = ["one"]\n' >.shipit/coverage/demo/gamma.toml
  git add tests .shipit
  git commit -q -m "a mapped test"
  plan_ready alpha
  mapped_work alpha DW1
  check_here
  local light="demo/alpha: checked. Next: missing: informed review. Claims: plan-review claimed: author, reviewer. Started without shipit start."
  local full="demo/alpha: checked. Next: missing: informed review, second opinion. Claims: plan-review claimed: author, reviewer. Review: full"
  st
  [ "$(the_line alpha)" = "$light" ]
  "$SHIPIT_BIN" check --base main >/dev/null 2>&1
  st
  [ "$(the_line alpha)" = "$light" ]
  git branch side main
  "$SHIPIT_BIN" check --base side >/dev/null 2>&1
  st
  [ "$(the_line alpha)" = "$full (check base given by hand: side; checked against side, not main). Started without shipit start." ]
  check_here
  st
  [ "$(the_line alpha)" = "$light" ]
  printf 'lock\n' >Cargo.lock
  git add Cargo.lock
  git commit -q -m "a lock file"
  check_here
  st
  [ "$(the_line alpha)" = "$full (lock file Cargo.lock). Started without shipit start." ]
  st --json
  [ "$(jq -c '.goals[0].slices[] | select(.name == "alpha") | .review' <<<"$output")" = '{"level":"full","from":"diff","reasons":["lock file Cargo.lock"]}' ]
  git reset -q --hard HEAD~1
  mkdir risky
  printf 'a\n' >risky/a
  git add risky
  git commit -q -m "a risky path"
  check_here
  st
  [ "$(the_line alpha)" = "$full (risky path risky/a). Started without shipit start." ]
  git reset -q --hard HEAD~1
  printf '1\n' >extra-1
  printf '2\n' >extra-2
  git add extra-1 extra-2
  git commit -q -m "more files"
  check_here
  st
  [ "$(the_line alpha)" = "$full (4 files, light allows 3). Started without shipit start." ]
  git reset -q --hard HEAD~1
  sed -i 's/true/false/' tests/one.bats
  git commit -q -am "a weaker test"
  check_here
  st
  [ "$(the_line alpha)" = "$full (mapped test \"one\" edited or removed). Started without shipit start." ]
  git reset -q --hard HEAD~1
  sed -i "1i @skip" tests/one.bats
  git commit -q -am "a skipped test"
  check_here
  st
  [ "$(the_line alpha)" = "$full (mapped test \"one\" edited or removed). Started without shipit start." ]
  git reset -q --hard HEAD~1
  sed -i "6s/true/false/" tests/one.bats
  git commit -q -am "an unmapped test"
  check_here
  st
  [ "$(the_line alpha)" = "$light" ]
  git checkout -q main
  printf 'DW4 = ["two"]\n' >.shipit/coverage/demo/delta.toml
  git add .shipit
  git commit -q -m "a test mapped after the fork"
  git checkout -q slice/demo/alpha
  st
  [ "$(the_line alpha)" = "$full (mapped test \"two\" edited or removed). Started without shipit start." ]
}

@test "status: a reviewed slice stays checked until each done-when item is confirmed" {
  make_slice_repo
  plan_ready alpha
  make_work slice/demo/alpha 1
  check_here
  "$SHIPIT_BIN" receipt informed-review alpha --author sonnet:high --by opus:high --result approve \
    --finding "nitpick: DW1 has no test yet" >/dev/null
  "$SHIPIT_BIN" receipt second-opinion alpha --author sonnet:high --by opus:high --result approve >/dev/null
  st
  [ "$status" -eq 0 ]
  [ "$(the_line alpha)" = "demo/alpha: checked. Next: missing: proof of demo:DW1. Open: nice to fix 1. Claims: plan-review claimed: author, reviewer; informed-review claimed: author, reviewer; second-opinion claimed: author, reviewer. Started without shipit start." ]
  st --json
  [ "$(jq -c '.goals[0].slices[] | select(.name == "alpha") | .unconfirmed' <<<"$output")" = '["demo:DW1"]' ]
  lg alpha known-issue --kind informed-review --finding F1 --reason "DW1: waits for the owner's run" --by sonnet:high
  [ "$status" -eq 0 ]
  st
  [ "$(the_line alpha)" = "demo/alpha: ready to ship. Next: $READY. Not proven: demo:DW1. Claims: plan-review claimed: author, reviewer; informed-review claimed: author, reviewer; second-opinion claimed: author, reviewer. Started without shipit start." ]
}

@test "status: deleting each receipt lowers the state" {
  suite_repo
  write_setup "$(cat .config/shipit.toml)"$'\n\n[review]\nlight_max_files = 0'
  ready alpha DW1
  st
  [[ $(the_line alpha) == "demo/alpha: ready to ship."* ]]
  local file
  for file in "$(store)"/receipts/review/*/informed-review.json "$(store)"/receipts/review/*/second-opinion.json; do
    mv "$file" "$file.away"
    st
    [[ $(the_line alpha) == "demo/alpha: checked. Next: missing: "* ]]
    mv "$file.away" "$file"
  done
  file=$(ls "$(store)"/receipts/check/*.json)
  mv "$file" "$file.away"
  st
  [[ $(the_line alpha) == "demo/alpha: made."* ]]
  mv "$file.away" "$file"
  file=$(ls "$(user_folder)"/receipts/plan-review/*.json)
  mv "$file" "$file.away"
  st
  [[ $(the_line alpha) == "demo/alpha: planned. Next: build plan reviewer"* ]]
}

@test "status: a new commit after the reviews drops the state" {
  suite_repo
  ready alpha DW1
  printf 'more\n' >>alpha-1
  git commit -q -am "more work"
  st
  [[ $(the_line alpha) == "demo/alpha: made. Next: run shipit check on slice/demo/alpha"* ]]
  check_here
  st
  [[ $(the_line alpha) == "demo/alpha: checked. Next: missing: informed review."* ]]
}

@test "status: a rebase with the same change keeps the reviews, not the check" {
  suite_repo
  ready alpha DW1
  git checkout -q main
  printf 'unrelated\n' >unrelated.txt
  git add unrelated.txt
  git commit -q -m "unrelated"
  git rebase -q main slice/demo/alpha
  st
  [[ $(the_line alpha) == "demo/alpha: made."* ]]
  check_here
  st
  [[ $(the_line alpha) == "demo/alpha: ready to ship."* ]]
}

@test "status: a changed build plan loses its review" {
  make_slice_repo
  lg alpha raise --reason "a risky change"
  plan_ready alpha
  write_build_plan alpha "a different plan"
  st
  [[ $(the_line alpha) == "demo/alpha: planned. Next: build plan reviewer"* ]]
}

@test "status: a branch made without shipit start shows over the cap" {
  make_slice_repo
  write_setup "$(fixture_with 'gate.check=[]'; printf '\n[agents.parallel]\nslices = 1\n')"
  git branch slice/demo/alpha main
  git branch slice/demo/beta main
  st
  [ "$status" -eq 0 ]
  [ "$(sed -n 1p <<<"$output")" = "open findings: must fix 0, must answer 0, nice to fix 0 · started: 2 of 1, over the cap" ]
  [[ $(the_line alpha) == *"Started without shipit start." ]]
  [[ $(the_line beta) == *"Started without shipit start." ]]
}

@test "status: the fix-round limit comes from the base branch's setup" {
  make_slice_repo
  plan_ready alpha
  make_work slice/demo/alpha 1
  check_here
  "$SHIPIT_BIN" receipt informed-review alpha --author sonnet:high --by opus:high --result approve-after-fixes \
    --finding "issue (blocking): first"
  st
  [[ $(the_line alpha) == "demo/alpha: checked. Next: maker: fix round 1 of 2: fix informed-review F1 or log them as known issues"* ]]
  [[ $(the_line alpha) == *"Open: must fix 1."* ]]
  printf 'fixed\n' >>alpha-1
  git commit -q -am "a fix"
  check_here
  "$SHIPIT_BIN" receipt informed-review alpha --author sonnet:high --by opus:high --result approve-after-fixes \
    --finding "issue (blocking): second"
  st
  [[ $(the_line alpha) == "demo/alpha: checked. Next: maker: fix round 2 of 2: fix informed-review F1 or log them as known issues"* ]]
  git checkout -q main
  write_setup "$(fixture_with 'gate.check=[]' 'agents.max_fix_rounds=1')"
  git checkout -q slice/demo/alpha
  st
  [[ $(the_line alpha) == "demo/alpha: checked. Next: reviewer: fix-round limit (1) reached: say whether informed-review F1 (opus:high) may wait as known issues"* ]]
}

@test "status: stays within the line limit" {
  make_slice_repo 'gate.check=[]' 'owner.status_update_max_lines=2'
  st
  [ "$status" -eq 0 ]
  [ "$(wc -l <<<"$output")" -eq 2 ]
  [ "$(sed -n 2p <<<"$output")" = "… 6 more: shipit status --all" ]
  st --all
  [ "$(wc -l <<<"$output")" -eq 7 ]
  st --json
  [ "$status" -eq 0 ]
  [ "$(jq -c '[.started.cap, .started.over, (.goals[0].slices | length), .goals[0].roadmap.reviewed]' <<<"$output")" = "[5,false,4,false]" ]
}

@test "status: a damaged logbook line exits 2 naming it" {
  make_slice_repo
  mkdir -p "$(user_folder)/goals/demo"
  printf '{\n' >"$(user_folder)/goals/demo/logbook.jsonl"
  st
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: logbook $(user_folder)/goals/demo/logbook.jsonl line 1 is not a logbook entry; fix that line by hand" ]
}

@test "status: writes nothing and creates no folder" {
  suite_repo
  ready alpha DW1
  git checkout -q main
  local before after
  before=$(find "$(store)" "$(user_folder)" | sort | xargs stat -c '%n %s %Y' | md5sum)
  st
  [ "$status" -eq 0 ]
  st --json
  after=$(find "$(store)" "$(user_folder)" | sort | xargs stat -c '%n %s %Y' | md5sum)
  [ "$before" = "$after" ]
  rm -rf "$(user_folder)/goals" "$(store)/receipts"
  mkdir -p "$(user_folder)/goals/demo"
  cp "$SHIPIT_SRC/tests/fixtures/roadmap.md" "$(user_folder)/goals/demo/roadmap.v1.md"
  st
  [ "$status" -eq 0 ]
  [ ! -e "$(store)/receipts" ]
  [ ! -e "$(user_folder)/goals/demo/logbook.jsonl" ]
  [ -z "$(git status --porcelain)" ]
}

@test "status: says when a goal has shipped and what completes it" {
  make_slice_repo
  local slice
  for slice in alpha beta gamma proof; do
    ship_entry "$slice"
  done
  st
  [ "$status" -eq 0 ]
  [[ $output == *"shipped (demo): alpha, beta, gamma, proof"* ]]
  [[ $output == *"goal demo is shipped. Next: lead: shipit complete demo (a dry run); owner: shipit complete demo --confirm" ]]
}

@test "status: shows every goal; status --goal shows one and still counts the cap over all goals" {
  make_slice_repo
  add_goal w2
  git branch slice/demo/alpha main
  git branch slice/demo/beta main
  git branch slice/w2/alpha main
  st --all
  [ "$status" -eq 0 ]
  [[ $output == *"started: 3 of 5"* ]]
  [[ $output == *"demo/alpha:"* && $output == *"w2/alpha:"* ]]
  st --goal w2
  [ "$status" -eq 0 ]
  [[ $output == *"started: 3 of 5"* ]]
  [[ $output == *"w2/alpha:"* && $output != *"demo/alpha:"* ]]
}

# roadmap_ready [goal]: a review of the goal's roadmap that counts.
roadmap_ready() {
  "$SHIPIT_BIN" receipt plan-review roadmap --goal "${1:-demo}" --author opus:high --by fable:high --result approve >/dev/null
}

SLICE_LEADS="start or continue the slice lead (shipit:slice), if none runs:"

@test "status: a slice whose slice below is ready to ship is named to be started on it" {
  local slice
  suite_repo
  roadmap_ready
  plan_ready beta
  plan_ready gamma
  ready alpha DW1
  st
  [ "$status" -eq 0 ]
  for slice in beta gamma; do
    [[ $(the_line "$slice") == "demo/$slice: build plan ready. Next: lead: start it with shipit start $slice --goal demo; it is made on slice/demo/alpha until that one is merged. "* ]]
    grep -qxF "  run: shipit start $slice --goal demo" <<<"$output"
  done
  [ "$(sed -n 3p <<<"$output")" = "  main lead: $SLICE_LEADS alpha, beta, gamma" ]

  git checkout -q main
  git merge -q --squash slice/demo/alpha
  git commit -q -m "squash alpha"
  st
  [[ $output == *"demo/alpha: merged into the base at "* ]]
  [[ $(the_line beta) == "demo/beta: build plan ready. Next: wait for alpha to ship. "* ]]
}

@test "status: a question file with text is an ask for the main lead, an emptied one is not" {
  make_slice_repo
  roadmap_ready
  ship_entry alpha
  mkdir -p .shipit/td/beta
  printf 'Which of the two?\n' >.shipit/td/beta/question.md
  git worktree add -q --detach "$BATS_TEST_TMPDIR/linked"
  local top=$PWD folder
  for folder in "$top" "$BATS_TEST_TMPDIR/linked"; do
    cd "$folder"
    st
    [ "$status" -eq 0 ]
    [ "$(sed -n 3p <<<"$output")" = "  main lead: ask the owner: .shipit/td/beta/question.md; $SLICE_LEADS gamma" ]
  done
  cd "$top"
  printf ' \n' >.shipit/td/beta/question.md
  st
  [ "$(sed -n 3p <<<"$output")" = "  main lead: $SLICE_LEADS beta, gamma" ]
}

PLAN_LEADS="start or continue the slice lead (shipit:slice) for the build plan only, if none runs:"

@test "status: before any slice starts, the main lead line names every slice with no build plan, also one that waits" {
  make_slice_repo
  roadmap_ready
  # lead_line <acts>: the whole main lead line of goal demo.
  lead_line() {
    st
    [ "$(sed -n 3p <<<"$output")" = "  main lead: $1" ] || {
      echo "$output"
      return 1
    }
  }
  lead_line "$PLAN_LEADS alpha, beta, gamma"
  mkdir -p .shipit/td/beta
  printf 'Which of the two?\n' >.shipit/td/beta/question.md
  lead_line "$PLAN_LEADS alpha, gamma"
  plan_ready alpha
  plan_ready gamma
  lead_line "ask the owner: .shipit/td/beta/question.md"
  : >.shipit/td/beta/question.md
  plan_ready beta
  lead_line "once the build plans agree (shipit-roadmap, step 9), $SLICE_LEADS alpha"
}

@test "status: before the first start a question of a stored build plan that waits is an ask" {
  make_slice_repo
  roadmap_ready
  plan_ready alpha
  plan_ready beta
  plan_ready gamma
  mkdir -p .shipit/td/beta
  printf 'Which of the two?\n' >.shipit/td/beta/question.md
  st
  [[ "$(sed -n 3p <<<"$output")" == *"ask the owner: .shipit/td/beta/question.md"* ]]
}

@test "status: the free places go to the goals in order, and --goal shows the same main lead line" {
  make_slice_repo
  write_setup "$(fixture_with 'gate.check=[]'; printf '\n[agents.parallel]\nslices = 4\n')"
  add_goal w2
  sed -i 's/^after = \["alpha"\]$/after = []/' "$(user_folder)"/goals/{demo,w2}/roadmap.v1.md
  roadmap_ready demo
  roadmap_ready w2
  ship_entry alpha w2
  git branch slice/demo/alpha main
  st --all
  [ "$(grep '^  main lead: ' <<<"$output")" = "  main lead: $SLICE_LEADS alpha, beta, gamma"$'\n'"  main lead: $SLICE_LEADS beta" ]
  st --goal w2
  [ "$(sed -n 3p <<<"$output")" = "  main lead: $SLICE_LEADS beta" ]
}

@test "status: the roadmap receipt command of the main lead line runs as printed when the planner has no recorded run" {
  make_slice_repo
  admitted_run r1 build_plan_reviewer fable high roadmap
  local review="$BATS_TEST_TMPDIR/review.md" act
  printf '%s\n' '## Form' '' '```toml' 'kind = "plan-review"' 'outcome = "approve"' 'input = "the roadmap and its goal"' '```' '' \
    '## Summary' 'The roadmap covers the goal.' '' '## Done-when' '- [covered] DW1: slice alpha' '' \
    '## Findings' '- nitpick: one word could be shorter' '' '## Verified' '- none' '' '## Inferred' '- none' '' \
    '## Unverifiable' '- none' >"$review"
  st
  act=$(sed -n 's/^  main lead: //p' <<<"$output")
  [[ $act == "shipit receipt plan-review roadmap "* ]]
  act=${act/<file>/$review}
  act=${act/<model>:<effort>/opus:high}
  # shellcheck disable=SC2086
  run --separate-stderr "$SHIPIT_BIN" ${act#shipit }
  [ "$status" -eq 0 ]
  st
  [[ $(sed -n 2p <<<"$output") == "goal demo: roadmap reviewed"* ]]
}

@test "status: a store with no goal names the next step and exits 0" {
  make_slice_repo
  rm -r "$(user_folder)/goals"
  git branch slice/ghost/one main
  st
  [ "$status" -eq 0 ]
  [ "$output" = "open findings: must fix 0, must answer 0, nice to fix 0 · started: 1 of 5
no goal in the store. Next: main lead: write the goal with the owner (skill shipit-roadmap)
unknown goal ghost: slice/ghost/one. Next: put its roadmap in the store, or delete the branch" ]
  st --json
  [ "$status" -eq 0 ]
  [ "$(jq -c .goals <<<"$output")" = "[]" ]
  local args
  for args in "--goal demo" "--summary alpha"; do
    # shellcheck disable=SC2086
    st $args
    [ "$status" -eq 2 ]
    [ "$stderr" = "shipit: no goal in the store" ]
  done
}

@test "status: a roadmap whose goal differs from its folder exits 2" {
  make_slice_repo
  sed -i 's/^goal = "demo"/goal = "other"/' "$(user_folder)/goals/demo/roadmap.v1.md"
  st
  [ "$status" -eq 2 ]
  [[ $stderr == *'roadmap.v1.md: goal "other" does not match its folder "demo"' ]]
}

@test "status: an unknown goal exits 2" {
  make_slice_repo
  st --goal nope
  [ "$status" -eq 2 ]
  [ "$stderr" = 'shipit: no goal named "nope" in the store' ]
}

@test "status: a branch of a goal with no folder shows as unknown goal and counts toward the cap" {
  make_slice_repo
  git branch slice/ghost/one main
  git branch slice/old-name main
  st
  [ "$status" -eq 0 ]
  [[ $output == *"started: 1 of 5"* ]]
  [[ $output == *"unknown goal ghost: slice/ghost/one. Next: put its roadmap in the store, or delete the branch"* ]]
  [[ $output != *"old-name"* ]]
  git branch slice/demo/nowhere main
  st
  [[ $output == *"started: 2 of 5"* ]]
  [[ $output == *"unknown slice nowhere in goal demo: slice/demo/nowhere. Next: add it to the roadmap, or delete the branch"* ]]
}

@test "status: ids are qualified as <goal>:DWn" {
  make_slice_repo
  st --json
  [ "$(jq -c '.goals[0].slices[] | select(.name == "beta") | .meets' <<<"$output")" = '["demo:DW2"]' ]
}

@test "status: a claimed author shows in the line" {
  make_slice_repo
  plan_ready alpha
  make_work slice/demo/alpha 1
  check_here
  "$SHIPIT_BIN" receipt informed-review alpha --author haiku:high --by fable:high --result approve
  "$SHIPIT_BIN" receipt second-opinion alpha --author fable:high --by fable:high --result approve
  st
  [[ $(the_line alpha) == *"Claims: plan-review claimed: author, reviewer; informed-review author is not the setup's maker; informed-review claimed: author, reviewer; second-opinion author is not the setup's maker; second-opinion claimed: author, reviewer."* ]]
  st --json
  [ "$(jq -c '.goals[0].slices[] | select(.name == "alpha") | .claims' <<<"$output")" = '["plan-review claimed: author, reviewer","informed-review author is not the setup'"'"'s maker","informed-review claimed: author, reviewer","second-opinion author is not the setup'"'"'s maker","second-opinion claimed: author, reviewer"]' ]
}

@test "status: a goal reworded since the slice started names the item, and a version stored or changed by hand is called out" {
  make_slice_repo
  cp "$SHIPIT_SRC/tests/fixtures/goal.md" g.md
  run "$SHIPIT_BIN" store put goal g.md --goal demo
  [ "$status" -eq 0 ]
  logged_start alpha
  sed -e 's/^2\. The second item\./2. The second item, reworded./' -e '/^3\. The third item\./d' g.md >g2.md
  run "$SHIPIT_BIN" store put goal g2.md --goal demo
  [ "$status" -eq 0 ]
  cp g2.md "$(user_folder)/goals/demo/goal.v3.md"
  printf 'edited\n' >>"$(user_folder)/goals/demo/goal.v2.md"
  st
  [ "$status" -eq 0 ]
  [[ $output == *"goal v2: changed by hand after it was stored; goal v3: stored by hand, not recorded; roadmap v1: stored by hand, not recorded."* ]]
  [[ $(the_line alpha) == *"Changed: goal v1 -> v3 since start: DW2 reworded, DW3 removed."* ]]
  run --separate-stderr "$SHIPIT_BIN" status --summary alpha --goal demo
  [ "$status" -eq 0 ]
  [[ $output == *$'Goal and roadmap versions:\n- goal v1 -> v3 since start: DW2 reworded, DW3 removed\n- goal v2: changed by hand after it was stored\n- goal v3: stored by hand, not recorded\n- roadmap v1: stored by hand, not recorded'* ]]
  st --json
  [ "$(jq -c '.goals[0].version_flags' <<<"$output")" = '["goal v2: changed by hand after it was stored","goal v3: stored by hand, not recorded","roadmap v1: stored by hand, not recorded"]' ]
  [ "$(jq -c '.goals[0].slices[] | select(.name == "alpha") | .changes' <<<"$output")" = '["goal v1 -> v3 since start: DW2 reworded, DW3 removed"]' ]
}

@test "status: a disputed traced finding goes to the owner" {
  make_slice_repo
  plan_ready alpha
  make_work slice/demo/alpha 1
  check_here
  "$SHIPIT_BIN" receipt informed-review alpha --author sonnet:high --by opus:high --result approve-after-fixes \
    --finding "issue (blocking, traced): a race in the lock"
  lg alpha dispute --kind informed-review --finding F1 --reason "the lock is held" --by sonnet:high
  [ "$status" -eq 0 ]
  st
  [[ $(the_line alpha) == "demo/alpha: checked. Next: owner: answer disputed informed-review F1."* ]]
}

@test "status: a split slice shows its parts, and names an item no part took over" {
  suite_repo
  split_alpha
  st
  [ "$status" -eq 0 ]
  [ "$(the_line alpha)" = "demo/alpha: split. Next: planner: name demo:DW1 in the meets of a part or of a slice after alpha in a new roadmap version" ]
  sed -i '/^name = "alpha-a"$/{n;n;s/meets = \[\]/meets = ["DW1"]/}' "$(user_folder)/goals/demo/roadmap.v1.md"
  plan_ready beta
  st
  [ "$(the_line alpha)" = "demo/alpha: split. Next: nothing: its work moved to alpha-a" ]
  [ "$(the_line beta)" = "demo/beta: build plan ready. Next: wait for alpha-a to ship. Claims: plan-review claimed: author, reviewer." ]
  [[ $output != *"shipped (demo)"* ]]
  st --json
  [ "$(jq -c '.goals[0].slices[] | select(.name == "alpha") | [.state, .parts]' <<<"$output")" = '["split",["alpha-a"]]' ]
}

@test "status: a goal with no roadmap shows its one slice and hides no other goal" {
  make_slice_repo
  own_goal solo
  cp "$SHIPIT_SRC/tests/fixtures/goal.md" "$(user_folder)/goals/solo/goal.v1.md"
  st
  [ "$status" -eq 0 ]
  grep -q '^goal solo: one slice, no roadmap' <<<"$output"
  [[ $(the_line solo solo) == "solo/solo: planned."* ]]
  [ -n "$(the_line alpha)" ]
  st --goal demo
  [ "$status" -eq 0 ]
}

@test "status: names each worktree of an ended agent with its size and the command that removes it" {
  make_slice_repo
  local a1=.claude/worktrees/agent-a1 bytes size line
  git worktree add -q -b worktree-agent-a1 "$a1"
  git worktree add -q -b worktree-agent-b2 .claude/worktrees/agent-b2
  head -c 2000000 /dev/zero >"$a1/big.bin"
  mkdir -p "$(user_folder)/goals/demo"
  printf '%s\n' '{"kind":"run","version":2,"session":"s1","agent":"a1","role":"maker","goal":"demo","slice":"alpha","time":"2026-11-29T10:02:00Z"}' \
    >>"$(user_folder)/goals/demo/runs.jsonl"
  bytes=$(find "$a1" -type f -printf '%s\n' | awk '{ sum += $1 } END { print sum }')
  size=$(awk -v bytes="$bytes" 'BEGIN { printf "%d.%d MB", bytes / 1000000, (bytes % 1000000) / 100000 }')
  st --all
  [ "$status" -eq 0 ]
  line="worktree $a1, $size, its agent ended: git worktree remove $a1 --force, then git branch -d worktree-agent-a1"
  grep -qxF "$line" <<<"$output"
  [[ $output != *agent-b2* ]]
  # the printed commands, each alone
  git worktree remove "$a1" --force
  [[ $(git worktree list --porcelain) != *agent-a1* ]]
  git branch -d worktree-agent-a1
  [ -z "$(git branch --list worktree-agent-a1)" ]
}

# ended_agent <id>: a worktree of agent <id> in the repo, and the run line of the agent that ended.
ended_agent() {
  git worktree add -q -b "worktree-agent-$1" ".claude/worktrees/agent-$1"
  mkdir -p "$(user_folder)/goals/demo"
  printf '%s\n' '{"kind":"run","version":2,"session":"s1","agent":"'"$1"'","role":"maker","goal":"demo","slice":"alpha","time":"2026-11-29T10:02:00Z"}' \
    >>"$(user_folder)/goals/demo/runs.jsonl"
}

@test "status: a worktree Claude Code left locked is named with the command that forces its removal" {
  make_slice_repo
  local a1=.claude/worktrees/agent-a1
  ended_agent a1
  git worktree lock --reason "claude agent agent-a1 (pid 1)" "$a1"
  st --all
  [ "$status" -eq 0 ]
  grep -qF "its agent ended: git worktree remove $a1 -f -f, then git branch -d worktree-agent-a1" <<<"$output"
  # the printed command, alone
  git worktree remove "$a1" -f -f
  [[ $(git worktree list --porcelain) != *agent-a1* ]]
}

@test "status: the worktree lines come right after the first line, so a line limit cuts the goal lines" {
  make_slice_repo 'gate.check=[]' 'owner.status_update_max_lines=3'
  ended_agent a1
  st
  [ "$status" -eq 0 ]
  [ "$(wc -l <<<"$output")" -eq 3 ]
  [[ $(sed -n 2p <<<"$output") == "worktree .claude/worktrees/agent-a1, "* ]]
  [[ $(sed -n 3p <<<"$output") == "… "*" more: shipit status --all" ]]
}

@test "status: worktree lines count toward the line limit" {
  make_slice_repo 'gate.check=[]' 'owner.status_update_max_lines=3'
  ended_agent a1
  ended_agent a2
  ended_agent a3
  st
  [ "$status" -eq 0 ]
  [ "$(wc -l <<<"$output")" -le 3 ]
  [[ $(sed -n 2p <<<"$output") == "worktree .claude/worktrees/agent-a"* ]]
}

@test "status: a limit of one line prints one line" {
  make_slice_repo 'gate.check=[]' 'owner.status_update_max_lines=1'
  st
  [ "$status" -eq 0 ]
  [ "$(wc -l <<<"$output")" -eq 1 ]
}

# run_line <slice>: the line under the slice's line, from $output.
run_line() {
  grep -A1 -F "demo/$1:" <<<"$output" | tail -n1
}

@test "status: an open slice names the one command of its next step under its line" {
  suite_repo
  write_build_plan alpha "the plan"
  st
  [ "$(run_line alpha)" = "  run: shipit start alpha --goal demo" ]
  plan_ready alpha
  mapped_work alpha DW1
  st
  [ "$(run_line alpha)" = "  run: shipit check" ]
  check_here
  st
  [ "$(run_line alpha)" = "  run: shipit receipt informed-review alpha --from <file> --goal demo" ]
  "$SHIPIT_BIN" receipt informed-review alpha --author sonnet:high --by opus:high --result approve >/dev/null
  "$SHIPIT_BIN" receipt second-opinion alpha --author sonnet:high --by opus:high --result approve >/dev/null
  st
  [ "$(run_line alpha)" = "  run: git push -u origin slice/demo/alpha" ]
  git init -q --bare "$BATS_TEST_TMPDIR/origin.git"
  git remote add origin "$BATS_TEST_TMPDIR/origin.git"
  git push -q -u origin slice/demo/alpha
  st
  [ "$(run_line alpha)" = "  run: shipit wait alpha --goal demo" ]
  st --json
  [ "$(jq -r '.goals[0].slices[] | select(.name == "alpha") | .command' <<<"$output")" = "shipit wait alpha --goal demo" ]
  [ "$(jq -r '.goals[0].slices[] | select(.name == "proof") | has("command")' <<<"$output")" = false ]
}

@test "status: a slice merged by squash, merge commit or fast-forward is told as merged with the log command until it is logged shipped" {
  make_slice_repo
  reviewed alpha
  reviewed beta
  local squash merge fast
  git merge -q --squash slice/demo/alpha >/dev/null
  git commit -q -m "alpha (#1)"
  squash=$(git rev-parse HEAD)
  git merge -q --no-ff slice/demo/beta -m "merge beta"
  merge=$(git rev-parse HEAD)
  reviewed gamma
  git merge -q --ff-only slice/demo/gamma
  fast=$(git rev-parse HEAD)
  st
  [ "$(the_line alpha)" = "demo/alpha: merged into the base at ${squash:0:12}, not logged shipped. Next: lead: shipit log alpha shipped --merge $squash --goal demo" ]
  [ "$(the_line beta)" = "demo/beta: merged into the base at ${merge:0:12}, not logged shipped. Next: lead: shipit log beta shipped --merge $merge --goal demo" ]
  [ "$(the_line gamma)" = "demo/gamma: merged into the base at ${fast:0:12}, not logged shipped. Next: lead: shipit log gamma shipped --merge $fast --goal demo" ]
  st --json
  [ "$(jq -r '.goals[0].slices[] | select(.name == "alpha") | [.merged, .command] | join(" | ")' <<<"$output")" = "$squash | shipit log alpha shipped --merge $squash --goal demo" ]
  lg alpha shipped --merge "$squash"
  [ "$status" -eq 0 ]
  lg beta shipped --merge "$merge"
  [ "$status" -eq 0 ]
  st
  [[ $output == *"shipped (demo): alpha, beta"* ]]
  [[ $(the_line gamma) == "demo/gamma: merged into the base at "* ]]
}

@test "status: a branch that is not merged, or whose base commit only looks alike, is not told as merged" {
  make_slice_repo
  reviewed alpha
  git checkout -q -b other main
  printf 'something else\n' >unrelated
  git add unrelated
  git commit -q -m "another change"
  git checkout -q main
  git merge -q --ff-only other
  st
  [[ $(the_line alpha) != *merged* ]]
}

@test "status: in a repository only its own goals count, and a goal of another repository is refused, naming it" {
  local a b
  a=$(make_repo)
  b=$(make_repo)
  a=$(cd "$a" && pwd -P)
  b=$(cd "$b" && pwd -P)
  (cd "$a" && add_goal demo)
  cd "$b"
  add_goal other
  st
  [ "$status" -eq 0 ]
  grep -q '^goal other:' <<<"$output"
  [[ $output != *demo* ]]
  mkdir -p "$(user_folder)/goals/stray"
  st
  local plain=$output
  st --all
  [ "$status" -eq 0 ]
  [ "$output" = "$plain
demo in $(basename "$a"): cd $a" ]
  st --goal other
  plain=$output
  st --goal other --all
  [ "$output" = "$plain" ]
  st --goal demo
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: goal \"demo\" is a goal of $a: run ShipIt there (cd $a)" ]
  run --separate-stderr "$SHIPIT_BIN" start alpha --goal demo
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: goal \"demo\" is a goal of $a: run ShipIt there (cd $a)" ]
  st --goal nope
  [ "$status" -eq 2 ]
  [ "$stderr" = 'shipit: no goal named "nope" in the store' ]
}

@test "status: outside a repository every open goal is listed with its repository and the cd command" {
  local a b spaced
  a=$(make_repo)
  b=$(make_repo)
  a=$(cd "$a" && pwd -P)
  b=$(cd "$b" && pwd -P)
  (cd "$a" && add_goal demo)
  (cd "$b" && add_goal other)
  mkdir -p "$(user_folder)/goals/stray" "$BATS_TEST_TMPDIR/my repo" "$(user_folder)/goals/spaced"
  spaced=$(cd "$BATS_TEST_TMPDIR/my repo" && pwd -P)
  printf '[[repo]]\nname = "my repo"\npath = "%s"\n' "$spaced" >"$(user_folder)/goals/spaced/repos.toml"
  mkdir "$BATS_TEST_TMPDIR/plain"
  cd "$BATS_TEST_TMPDIR/plain"
  local want="demo in $(basename "$a"): cd $a
other in $(basename "$b"): cd $b
spaced in my repo: cd '$spaced'
stray: no repository recorded; shipit store repo <path> --goal stray"
  st
  [ "$status" -eq 0 ]
  [ "$output" = "$want" ]
  st --all
  [ "$status" -eq 0 ]
  [ "$output" = "$want" ]
  st --json
  [ "$status" -eq 2 ]
  [[ $stderr == "shipit: not inside a git repository; go to the project folder first: "* ]]
  XDG_DATA_HOME="$BATS_TEST_TMPDIR/empty" st
  [ "$status" -eq 0 ]
  [ "$output" = "no open goal in $BATS_TEST_TMPDIR/empty/shipit" ]
  git init -q -b main "$BATS_TEST_TMPDIR/no-setup"
  cd "$BATS_TEST_TMPDIR/no-setup"
  st --all
  [ "$status" -eq 0 ]
  [ "$output" = "$want" ]
  st
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: no setup file at .config/shipit.toml (see docs/setup.md)" ]
}

@test "status: a goal whose repository moved shows as missing with the command that sets the new path, never as not started" {
  make_slice_repo
  plan_ready alpha
  "$SHIPIT_BIN" start alpha >/dev/null
  local a a2 line
  a=$(pwd -P)
  a2="$a-moved"
  cd "$BATS_TEST_TMPDIR"
  mv "$a" "$a2"
  line="demo in $(basename "$a"): missing, $a is gone; if it moved: shipit store repo <new path> --goal demo"
  cd "$a2"
  st
  [ "$status" -eq 0 ]
  grep -qxF "$line" <<<"$output"
  [ "$(grep -cE 'not started|planned' <<<"$output" || true)" = 0 ]
  # only the missing line speaks for the goal: no unknown goal, no branch to delete, no goal to write
  [[ $output != *"unknown goal demo"* ]]
  [[ $output != *"delete the branch"* ]]
  [[ $output != *"no goal in the store"* ]]
  [[ $output == *"started: 1 of "* ]]
  mkdir "$BATS_TEST_TMPDIR/plain"
  cd "$BATS_TEST_TMPDIR/plain"
  st
  [ "$status" -eq 0 ]
  grep -qxF "$line" <<<"$output"
  rm "$(user_folder)/goals/demo/repos.toml"
  cd "$a2"
  st
  [ "$status" -eq 0 ]
  grep -qxF "demo: no repository recorded; shipit store repo <path> --goal demo" <<<"$output"
  [[ $output != *"unknown goal demo"* ]]
  [[ $output != *"no goal in the store"* ]]
}

@test "status: with a repository of the goal gone, status and start count the same started slices" {
  two_repo_goal
  mv "$FRONTEND" moved
  cd "$BACKEND"
  # The hooks run the installed shipit.
  rm -f .git/hooks/pre-push .git/hooks/pre-commit
  write_setup "$(fixture_with 'gate.check=[]')"$'\n\n[agents.parallel]\nslices = 1'
  add_goal back
  plan_ready alpha back
  git branch slice/demo/alpha main
  logged_start alpha
  st --json
  [ "$status" -eq 0 ]
  [ "$(jq -c '.started | [.count, .cap]' <<<"$output")" = '[1,1]' ]
  run --separate-stderr "$SHIPIT_BIN" start alpha --goal back
  [ "$status" -eq 1 ]
  [ "$stderr" = 'shipit: 1 slices are started and not shipped, in demo ([agents.parallel] slices = 1): ship one first' ]
  ship_entry alpha
  st --json
  [ "$(jq -c '[.started.count, .started.cap, .unknown]' <<<"$output")" = '[0,1,[]]' ]
  run --separate-stderr "$SHIPIT_BIN" start alpha --goal back
  [ "$status" -eq 0 ]
}
