#!/usr/bin/env bats

bats_require_minimum_version 1.5.0
load helpers
load slice-helpers

PLAN=(--author opus:high --by fable:high --result approve)

# write_second_opinion <file> <finding>…: a valid approve-after-fixes second opinion with these findings.
write_second_opinion() {
  local file=$1 finding
  shift
  {
    printf '## Form\n\n```toml\nkind = "second-opinion"\noutcome = "approve-after-fixes"\ninput = "the change"\n```\n\n'
    printf '## Summary\nA small change.\n\n## Correctness\n- none found: the one case is covered\n\n## Security\n- none found: no input is read\n\n## Performance\n- not relevant: no loops\n\n'
    printf '## Findings\n'
    for finding in "$@"; do
      printf -- '- %s\n' "$finding"
    done
    printf '\n## Verified\n- `cargo test`: passed\n\n## Inferred\n- none\n\n## Unverifiable\n- none\n'
  } >"$file"
}

@test "receipt: a plan review keys the build plan's file hash and logs it" {
  make_slice_repo
  write_build_plan beta "the plan"
  local key
  key=$(git hash-object --no-filters "$(user_folder)/goals/demo/slices/beta/build-plan.md")
  rec plan-review beta "${PLAN[@]}"
  [ "$status" -eq 0 ]
  [[ ${lines[0]} == "receipt written: plan-review for beta (${key:0:12}), fable:high above opus:high (claimed: author, reviewer)" ]]
  local file
  file="$(user_folder)/receipts/plan-review/$key.json"
  [ "$(jq -r '[.kind, .version, .key, .slice, .subject.file, .rank, .result, .author_is_planner] | join(" ")' "$file")" = \
    "plan-review 2 $key beta goals/demo/slices/beta/build-plan.md above approve true" ]
  [ "$(jq -c '[.author.place, .by.place]' "$file")" = "[3,4]" ]
  [ "$(jq -c '.by | has("stand_in")' "$file")" = "false" ]
  [ "$(wc -l <"$(user_folder)/goals/demo/logbook.jsonl")" -eq 1 ]
  [ "$(jq -r '[.slice, .event, .kind, .key, .result, .by] | join(" ")' "$(user_folder)/goals/demo/logbook.jsonl")" = \
    "beta receipt plan-review $key approve fable:high" ]
}

@test "receipt: a roadmap review has no slice and no logbook line" {
  make_slice_repo
  rec plan-review roadmap "${PLAN[@]}"
  [ "$status" -eq 0 ]
  local key
  key=$(git hash-object --no-filters "$(user_folder)/goals/demo/roadmap.v1.md")
  [ "$(jq -c '[.slice, .subject.file]' "$(user_folder)/receipts/plan-review/$key.json")" = '[null,"goals/demo/roadmap.v1.md"]' ]
  [ ! -e "$(user_folder)/goals/demo/logbook.jsonl" ]
}

@test "receipt: a reviewer not above the planner is refused and nothing is written" {
  make_slice_repo
  write_build_plan beta "the plan"
  rec plan-review beta --author opus:high --by sonnet:high --result approve
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: sonnet:high ranks below its author opus:high in the setup's order: use opus or a model above it" ]
  [ ! -e "$(store)/receipts" ]
  [ ! -e "$(user_folder)/goals/demo/logbook.jsonl" ]
}

@test "receipt: the same receipt twice exits 1 and keeps the first file" {
  make_slice_repo
  write_build_plan beta "the plan"
  rec plan-review beta "${PLAN[@]}"
  [ "$status" -eq 0 ]
  local file
  file=$(ls "$(user_folder)"/receipts/plan-review/*.json)
  cp "$file" "$BATS_TEST_TMPDIR/first.json"
  rec plan-review beta --author opus:high --by fable:high --result rework \
    --finding "issue (blocking): a problem"
  [ "$status" -eq 1 ]
  [[ $stderr == "shipit: a plan-review receipt for this version already exists (20"* ]]
  cmp "$file" "$BATS_TEST_TMPDIR/first.json"
  [ "$(wc -l <"$(user_folder)/goals/demo/logbook.jsonl")" -eq 1 ]
}

@test "receipt: a roadmap whose goal differs from its folder exits 2 and writes nothing" {
  make_slice_repo
  sed -i 's/^goal = "demo"/goal = "other"/' "$(user_folder)/goals/demo/roadmap.v1.md"
  write_build_plan beta "the plan"
  rec plan-review beta "${PLAN[@]}"
  [ "$status" -eq 2 ]
  [[ $stderr == *'roadmap.v1.md: goal "other" does not match its folder "demo"' ]]
  [ ! -e "$(store)/receipts" ]
}

@test "receipt: a goal with no folder exits 2" {
  make_slice_repo
  rec plan-review roadmap --goal nope "${PLAN[@]}"
  [ "$status" -eq 2 ]
  [ "$stderr" = 'shipit: no goal named "nope" in the store' ]
}

@test "receipt: an unknown slice and a proof step exit 2" {
  make_slice_repo
  rec plan-review nope "${PLAN[@]}"
  [ "$status" -eq 2 ]
  [ "$stderr" = 'shipit: no slice named "nope" in the roadmap of goal "demo"' ]
  rec plan-review proof "${PLAN[@]}"
  [ "$status" -eq 2 ]
  [ "$stderr" = 'shipit: "proof" is a proof step: it has no build plan' ]
}

@test "receipt: a plan that is not in the store exits 2 naming the path" {
  make_slice_repo
  rec plan-review beta "${PLAN[@]}"
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: no file at $(user_folder)/goals/demo/slices/beta/build-plan.md" ]
}

@test "receipt: the goal comes from --goal, else the branch, else the only goal, else exit 2 naming the goals" {
  make_slice_repo
  write_build_plan beta "the plan"
  rec plan-review beta "${PLAN[@]}"
  [ "$status" -eq 0 ]
  add_goal w2
  write_build_plan beta "the other plan" w2
  rec plan-review beta --author opus:high --by fable:high --result approve
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: more than one goal in the store (demo, w2): pass --goal <name>" ]
  rec plan-review beta --goal w2 "${PLAN[@]}"
  [ "$status" -eq 0 ]
  [ "$(wc -l <"$(user_folder)/goals/w2/logbook.jsonl")" -eq 1 ]
  git checkout -q -b slice/demo/beta
  rec plan-review roadmap --author opus:high --by fable:low --result approve
  [ "$status" -eq 0 ]
  [ "$(jq -r .subject.file "$(user_folder)/receipts/plan-review/$(git hash-object --no-filters "$(user_folder)/goals/demo/roadmap.v1.md").json")" = "goals/demo/roadmap.v1.md" ]
}

@test "receipt: the newest roadmap version is the one reviewed" {
  make_slice_repo
  printf '\n' >>"$(user_folder)/goals/demo/roadmap.v1.md"
  { cat "$(user_folder)/goals/demo/roadmap.v1.md"; printf 'more\n'; } >"$(user_folder)/goals/demo/roadmap.v2.md"
  rec plan-review roadmap "${PLAN[@]}"
  [ "$status" -eq 0 ]
  local key
  key=$(git hash-object --no-filters "$(user_folder)/goals/demo/roadmap.v2.md")
  [ "$(jq -r .subject.file "$(user_folder)/receipts/plan-review/$key.json")" = "goals/demo/roadmap.v2.md" ]
}

@test "receipt: the ranks come from the base branch's setup" {
  make_slice_repo
  write_build_plan beta "the plan"
  git checkout -q -b slice/demo/beta
  write_setup "$(ranges_with 'gate.check=[]' 'agents.other_vendors=["gpt"]')"
  rec plan-review beta --author opus:high --by gpt:high --result approve
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: \"gpt\" is not a model of the setup's order or of agents.other_vendors" ]
  git checkout -q main
  git rm -q .config/shipit.toml
  git commit -q -m "no setup on the base"
  git checkout -q slice/demo/beta
  rec plan-review beta --author opus:high --by gpt:high --result approve
  [ "$status" -eq 0 ]
  [[ ${lines[0]} == "receipt written: plan-review for beta ("*"), gpt:high of another vendor, independent of opus:high (claimed: author, reviewer)" ]]
  local key
  key=$(git hash-object --no-filters "$(user_folder)/goals/demo/slices/beta/build-plan.md")
  [ "$(jq -r .rank "$(user_folder)/receipts/plan-review/$key.json")" = "other-vendor" ]
  [ "$(jq -c '.by | has("place")' "$(user_folder)/receipts/plan-review/$key.json")" = "false" ]
  [[ $stderr == *"shipit: no setup file on main; nothing to compare"* ]]
  [[ $stderr == *"shipit: the policy is this branch's own setup (adoption)"* ]]
  write_build_plan beta "the plan, again"
  rec plan-review beta --author gpt:high --by haiku:low --result approve
  [ "$status" -eq 0 ]
  [[ ${lines[0]} == "receipt written: plan-review for beta ("*"), haiku:low independent of gpt:high, an author of another vendor (claimed: author, reviewer)" ]]
}

@test "receipt: a finding or a result that the formats refuse exits 2 and writes nothing" {
  make_slice_repo
  write_build_plan beta "the plan"
  rec plan-review beta --author opus:high --by fable:high --result rework
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: rework needs a must-fix finding" ]
  rec plan-review beta --author opus:high --by fable:high --result pass
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: pass is a test-drive result" ]
  rec plan-review beta --author opus:high --by fable:high --result approve --finding "oops"
  [ "$status" -eq 2 ]
  [[ $stderr == 'shipit: finding "oops": must start with issue'* ]]
  [ ! -e "$(store)/receipts" ]
}


@test "receipt: --from writes the file's result and findings, then names shipit status as the next step" {
  make_slice_repo
  make_work slice/demo/beta 1
  check_here
  local pid file
  pid=$(patch_id_of slice/demo/beta)
  write_second_opinion review.md "issue (blocking, shown): a test fails" "nitpick: a name"
  rec second-opinion beta --from review.md --author sonnet:high --by opus:high
  [ "$status" -eq 0 ]
  [ "${lines[1]}" = "Next: shipit status" ]
  file="$(store)/receipts/review/$pid/second-opinion.json"
  [ "$(jq -r .result "$file")" = "approve-after-fixes" ]
  [ "$(jq -c '[.findings[] | [.id, .class]]' "$file")" = '[["F1","must fix"],["F2","nice to fix"]]' ]
}

@test "receipt: a --from file that fails its form gives no receipt and writes nothing" {
  make_slice_repo
  make_work slice/demo/beta 1
  check_here
  local who=(--author sonnet:high --by opus:high)
  write_second_opinion review.md "issue: no decoration"
  rec second-opinion beta --from review.md "${who[@]}"
  [ "$status" -eq 1 ]
  [ "$stderr" = 'shipit: review.md is not a valid second-opinion:
  part "Findings" item 1: finding "issue: no decoration": issue and suggestion need (blocking) or (non-blocking)' ]
  write_second_opinion review.md "issue (blocking, shown): a test fails"
  sed -i 's/^kind = "second-opinion"$/kind = "informed-review"/' review.md
  rec second-opinion beta --from review.md "${who[@]}"
  [ "$status" -eq 1 ]
  [[ $stderr == 'shipit: review.md is not a valid second-opinion:'*'header: kind is "informed-review", expected "second-opinion"'* ]]
  rec second-opinion beta --from nowhere.md "${who[@]}"
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: no file at nowhere.md" ]
  rec second-opinion beta --from review.md --result approve "${who[@]}"
  [ "$status" -eq 2 ]
  [[ $stderr == "shipit: --from takes the result and the findings from the file: give no --result or --finding; usage: shipit receipt "* ]]
  rec second-opinion beta "${who[@]}"
  [ "$status" -eq 2 ]
  [[ $stderr == "shipit: --from or --result is required; usage: shipit receipt "* ]]
  [ ! -e "$(store)/receipts/review" ]
  [ ! -e "$(user_folder)/goals/demo/logbook.jsonl" ]
}

@test "receipt: a second opinion keys the patch id of the checked work" {
  make_slice_repo
  make_work slice/demo/beta 2
  check_here
  local pid file
  pid=$(patch_id_of slice/demo/beta)
  rec second-opinion beta --author sonnet:high --by opus:high --result approve-after-fixes \
    --finding "issue (blocking, security): a problem" --finding "nitpick: a detail"
  [ "$status" -eq 0 ]
  [[ ${lines[0]} == "receipt written: second-opinion for beta (${pid:0:12}), opus:high above sonnet:high (claimed: author, reviewer)" ]]
  file="$(store)/receipts/review/$pid/second-opinion.json"
  [ "$(jq -c '[.kind, .key, .slice, .rank, .result, .author_is_maker, .author.place, .by.place]' "$file")" = \
    "[\"second-opinion\",\"$pid\",\"beta\",\"above\",\"approve-after-fixes\",true,2,3]" ]
  [ "$(jq -c '.subject' "$file")" = \
    "{\"branch\":\"slice/demo/beta\",\"commit\":\"$(git rev-parse HEAD)\",\"tree\":\"$(git rev-parse 'HEAD^{tree}')\",\"merge_base\":\"$(git rev-parse main)\"}" ]
  [ "$(jq -c '[.findings[] | [.id, .class]]' "$file")" = '[["F1","must fix"],["F2","nice to fix"]]' ]
  [ "$(wc -l <"$(user_folder)/goals/demo/logbook.jsonl")" -eq 1 ]
  [ "$(jq -r '[.event, .kind, .key, .tree, .commit, .findings] | join(" ")' "$(user_folder)/goals/demo/logbook.jsonl")" = \
    "receipt second-opinion $pid $(git rev-parse 'HEAD^{tree}') $(git rev-parse HEAD) 2" ]
}

@test "receipt: the patch id ignores the user's diff config" {
  make_slice_repo
  printf 'one\ntwo\nthree\n' >old.txt
  git add old.txt
  git commit -q -m "an old file"
  git checkout -q -b slice/demo/beta
  git mv old.txt new.txt
  printf 'four\n' >>new.txt
  mkdir sub
  printf 'x\n' >sub/é.txt
  git add -A
  git commit -q -m "work"
  check_here
  rec second-opinion beta --author sonnet:high --by opus:high --result approve
  [ "$status" -eq 0 ]
  git config diff.noprefix true
  git config diff.algorithm histogram
  git config diff.renames copies
  git config diff.external /bin/false
  git config color.ui always
  git config diff.relative true
  git config core.quotePath false
  git config diff.submodule diff
  cd sub
  rec informed-review beta --author sonnet:high --by opus:high --result approve
  [ "$status" -eq 0 ]
  [ "$(ls "$(store)/receipts/review" | wc -l)" -eq 1 ]
  [ "$(ls "$(store)"/receipts/review/*)" = $'informed-review.json\nsecond-opinion.json' ]
}

@test "receipt: a binary file, then a text change: the key changes" {
  make_slice_repo
  make_work slice/demo/beta 1
  printf '\000\001\002' >bin.dat
  git add bin.dat
  git commit -q -m "a binary file"
  check_here
  rec second-opinion beta --author sonnet:high --by opus:high --result approve
  [ "$status" -eq 0 ]
  printf '\000\001\003' >bin.dat
  git commit -q -am "another binary content"
  check_here
  rec second-opinion beta --author sonnet:high --by opus:high --result approve
  [ "$status" -eq 0 ]
  printf 'text\n' >>beta-1
  git commit -q -am "a text change"
  check_here
  rec second-opinion beta --author sonnet:high --by opus:high --result approve
  [ "$status" -eq 0 ]
  [ "$(ls "$(store)/receipts/review" | wc -l)" -eq 3 ]
}

@test "receipt: no check receipt or no change is refused" {
  make_slice_repo
  make_work slice/demo/beta 1
  rec second-opinion beta --author sonnet:high --by opus:high --result approve
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: no check receipt for this content: run shipit check on slice/demo/beta" ]
  git checkout -q main
  git checkout -q -b slice/demo/gamma
  git commit -q --allow-empty -m "nothing"
  check_here
  rec second-opinion gamma --author sonnet:high --by opus:high --result approve
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: the slice has no changes against main" ]
  [ ! -e "$(store)/receipts/review" ]
}

@test "receipt: a test drive keys the tree and refuses a tester below the maker" {
  make_slice_repo
  make_work slice/demo/beta 1
  check_here
  rec test-drive beta --author sonnet:high --by haiku:high --result pass
  [ "$status" -eq 1 ]
  rec test-drive beta --author sonnet:high --by opus:medium --result pass
  [ "$status" -eq 0 ]
  local tree
  tree=$(git rev-parse 'HEAD^{tree}')
  [ "$(jq -c '[.kind, .key, .subject.tree, .result]' "$(store)/receipts/test-drive/$tree.json")" = \
    "[\"test-drive\",\"$tree\",\"$tree\",\"pass\"]" ]
  rec test-drive alpha --author sonnet:high --by opus:medium --result pass
  [ "$status" -eq 2 ]
  [ "$stderr" = 'shipit: slice "alpha" has no test drive in the roadmap' ]
  rec test-drive beta --author sonnet:high --by opus:medium --result approve
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: approve is a review result" ]
}

@test "receipt: --commit keys that commit" {
  make_slice_repo
  make_work slice/demo/beta 1
  local first
  first=$(git rev-parse HEAD)
  check_here
  printf 'more\n' >>beta-1
  git commit -q -am "more work"
  check_here
  rec second-opinion beta --author sonnet:high --by opus:high --result approve --commit "$first"
  [ "$status" -eq 0 ]
  local pid
  pid=$(patch_id_of "$first")
  [ "$(jq -r .subject.commit "$(store)/receipts/review/$pid/second-opinion.json")" = "$first" ]
  rec second-opinion beta --author sonnet:high --by opus:high --result approve --commit nonsense
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: 'nonsense' is not a commit" ]
}

@test "receipt: a same-rank review is recorded, blind only for the second opinion, and the old flags are refused" {
  make_slice_repo
  write_setup "$(ranges_with 'gate.check=[]')"
  make_work slice/demo/beta 1
  check_here
  local pid
  pid=$(patch_id_of slice/demo/beta)
  rec informed-review beta --author opus:medium --by opus:high --result approve
  [ "$status" -eq 0 ]
  [ "${lines[0]}" = "receipt written: informed-review for beta (${pid:0:12}), opus:high same rank as opus:medium (claimed: author, reviewer)" ]
  rec second-opinion beta --author opus:medium --by opus:low --result approve
  [ "$status" -eq 0 ]
  [ "${lines[0]}" = "receipt written: second-opinion for beta (${pid:0:12}), opus:low same rank as opus:medium, blind (claimed: author, reviewer)" ]
  for kind in informed-review second-opinion; do
    [ "$(jq -r .rank "$(store)/receipts/review/$pid/$kind.json")" = "same" ]
  done
  [ "$(jq -r 'select(.event == "receipt") | .rank' "$(user_folder)/goals/demo/logbook.jsonl" | paste -sd' ')" = "same same" ]
  rec second-opinion beta --author opus:medium --by opus:low --result approve --fresh
  [ "$status" -eq 2 ]
  [[ $stderr == "shipit: unknown argument '--fresh'"* ]]
  rec second-opinion beta --author opus:medium --by opus:high@4 --result approve
  [ "$status" -eq 2 ]
  [[ $stderr == "shipit: --by 'opus:high@4' is not <model>:<effort>;"* ]]
}

@test "receipt: --commit must be on this slice's branch" {
  make_slice_repo
  make_work slice/demo/beta 1
  check_here
  local other
  git checkout -q main
  make_work slice/demo/gamma 1
  check_here
  other=$(git rev-parse HEAD)
  git checkout -q slice/demo/beta
  rec second-opinion beta --author sonnet:high --by opus:high --result approve --commit "$other"
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: $other is not on slice/demo/beta" ]
  [ ! -e "$(store)/receipts/review" ]
}

@test "receipt: the author is checked against the model the gate admitted for its run" {
  make_slice_repo
  make_work slice/demo/beta 1
  check_here
  admitted_run a1 maker sonnet medium beta
  admitted_run r1 reader haiku high beta
  local pid
  pid=$(patch_id_of slice/demo/beta)
  local review=(informed-review beta --author opus:medium --by opus:high --result approve)
  rec informed-review beta --by haiku:high --result approve
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: haiku:high ranks below its author sonnet:medium in the setup's order: use sonnet or a model above it" ]
  rec "${review[@]}" --author-agent r1
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: agent r1 is not a maker run of demo/beta in the agent record: name the author's run" ]
  rec "${review[@]}" --author-agent a1
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: --author opus:medium is not the model the gate admitted for agent a1 (sonnet:medium)" ]
  rec "${review[@]}" --author-agent a9
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: no admitted run of agent a9 in the agent record: name the agent id that the author's Agent call returned" ]
  rec "${review[@]}" --author-agent 'a b'
  [ "$status" -eq 2 ]
  [[ $stderr == "shipit: --author-agent 'a b' is not an agent id;"* ]]
  [ ! -e "$(store)/receipts/review" ]
  admitted_run a2 maker opus medium beta
  rec informed-review beta --author sonnet:medium --author-agent a1 --by opus:high --result approve
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: --author sonnet:medium ranks below agent a2 (opus:medium), a maker run of demo/beta: name that run" ]
  rec "${review[@]}" --author-agent a2
  [ "$status" -eq 0 ]
  [ "$(jq -c '[.author_agent, .claimed]' "$(store)/receipts/review/$pid/informed-review.json")" = '["a2",["by"]]' ]
  admitted_start c9 planner opus high beta
  write_build_plan beta "the plan"
  local key
  key=$(git hash-object --no-filters "$(user_folder)/goals/demo/slices/beta/build-plan.md")
  rec plan-review beta --author opus:high --by fable:high --result approve
  [ "$status" -eq 0 ]
  [ "$(jq -c 'has("author_agent")' "$(user_folder)/receipts/plan-review/$key.json")" = "false" ]
  admitted_run p1 planner opus high roadmap
  rec plan-review roadmap --author opus:high --by fable:high --result approve
  [ "$status" -eq 0 ]
  key=$(git hash-object --no-filters "$(user_folder)/goals/demo/roadmap.v1.md")
  [ "$(jq -r .author_agent "$(user_folder)/receipts/plan-review/$key.json")" = "p1" ]
}

@test "receipt: the models come from the agent record, and a typed model with no run is written as claimed" {
  make_slice_repo
  make_work slice/demo/beta 1
  check_here
  admitted_run a1 maker sonnet medium beta
  admitted_run r1 informed_review opus high beta
  local pid file
  pid=$(patch_id_of slice/demo/beta)
  rec informed-review beta --result approve --by fable:high
  [ "$status" -eq 0 ]
  [ "$stderr" = "shipit: --by fable:high is not the recorded informed_review run r1 (opus:high): the record is used" ]
  [ "${lines[0]}" = "receipt written: informed-review for beta (${pid:0:12}), opus:high above sonnet:medium" ]
  file="$(store)/receipts/review/$pid/informed-review.json"
  [ "$(jq -c '[.author.model, .author.effort, .author_agent, .by.model, .by.effort, .by_agent, has("claimed")]' "$file")" = \
    '["sonnet","medium","a1","opus","high","r1",false]' ]
  [ "$(jq -r '[.author, .by] | join(" ")' "$(user_folder)/goals/demo/logbook.jsonl")" = "sonnet:medium opus:high" ]
  write_second_opinion second.md "issue (blocking, shown): a test fails"
  rec second-opinion beta --from second.md --by opus:high
  [ "$status" -eq 0 ]
  [ "${lines[0]}" = "receipt written: second-opinion for beta (${pid:0:12}), opus:high above sonnet:medium (claimed: reviewer)" ]
  [ "$(jq -c .claimed "$(store)/receipts/review/$pid/second-opinion.json")" = '["by"]' ]
  rec second-opinion beta --from second.md
  [ "$status" -eq 2 ]
  [[ $stderr == "shipit: --by is required; usage: shipit receipt "* ]]
}

@test "receipt: the models come from this repository's lines of the user folder's agent record" {
  make_slice_repo
  make_work slice/demo/beta 1
  check_here
  local common pid run repo agent model
  common=$(git rev-parse --path-format=absolute --git-common-dir)
  pid=$(patch_id_of slice/demo/beta)
  mkdir -p "$(user_folder)"
  # A maker run of demo/beta here, then a later one of the same names in another repository.
  for run in "$common a1 sonnet:medium" "/elsewhere/.git a2 opus:high"; do
    read -r repo agent model <<<"$run"
    printf '{"repo":"%s","event":"admitted","session":"s1","call":"c-%s","role":"maker","model":"%s","effort":"%s","label":"demo·beta·maker·%s","goal":"demo","slice":"beta","owner_model":false,"time":"2026-11-30T09:00:00Z"}\n' \
      "$repo" "$agent" "${model%:*}" "${model#*:}" "$model"
    printf '{"repo":"%s","event":"run","session":"s1","call":"c-%s","agent":"%s"}\n' "$repo" "$agent" "$agent"
  done >"$(user_folder)/shipit-makers.jsonl"
  rec informed-review beta --by opus:high --result approve
  [ "$status" -eq 0 ]
  [ "$(jq -c '[.author.model, .author.effort, .author_agent]' "$(store)/receipts/review/$pid/informed-review.json")" = '["sonnet","medium","a1"]' ]
}

@test "receipt: with no user folder a receipt is refused" {
  make_slice_repo
  make_work slice/demo/beta 1
  check_here
  unset HOME XDG_DATA_HOME
  rec informed-review beta --by opus:high --result approve
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: no user folder: HOME is not set" ]
}

@test "receipt: a long agent record is read once" {
  make_slice_repo
  make_work slice/demo/beta 1
  check_here
  # the helper's two lines for agent g1, copied for g2 to g3000 without a git call each
  admitted_run g1 maker sonnet medium gamma
  local record pair i
  record="$(user_folder)/shipit-makers.jsonl"
  pair=$(<"$record")
  for ((i = 2; i <= 3000; i++)); do
    printf '%s\n' "${pair//g1/g$i}"
  done >>"$record"
  [ "$(wc -l <"$record")" -eq 6000 ]
  run timeout 10 "$SHIPIT_BIN" receipt informed-review beta --author sonnet:medium --by opus:high --result approve
  [ "$status" -eq 0 ]
}

@test "receipt: a review records an author who is not the setup's maker or planner, with a notice, when the reviewer ranks above it" {
  make_slice_repo
  # The personal settings change no receipt: a role is judged by the team's setup.
  mkdir -p "$XDG_CONFIG_HOME/shipit"
  printf '[models]\nmaker = "opus:medium"\nplanner = "sonnet:high"\n' >"$XDG_CONFIG_HOME/shipit/user.toml"
  make_work slice/demo/beta 1
  check_here
  local pid
  pid=$(patch_id_of slice/demo/beta)
  rec second-opinion beta --author opus:medium --by sonnet:high --result approve
  [ "$status" -eq 1 ]
  [ ! -e "$(store)/receipts/review" ]
  rec second-opinion beta --author opus:medium --by fable:high --result approve
  [ "$status" -eq 0 ]
  [ "$stderr" = "shipit: --author opus:medium is not the setup's maker (models sonnet)" ]
  [ "${lines[0]}" = "receipt written: second-opinion for beta (${pid:0:12}), fable:high above opus:medium (claimed: author, reviewer)" ]
  [ "$(jq -c '[.author_is_maker, .author.place, .author.effort, .by.place]' "$(store)/receipts/review/$pid/second-opinion.json")" = '[false,3,"medium",4]' ]
  rec informed-review beta --author haiku:medium --by opus:high --result approve
  [ "$status" -eq 0 ]
  [ "$stderr" = "shipit: --author haiku:medium is not the setup's maker (models sonnet)" ]
  [ "$(jq -r '.author_is_maker' "$(store)/receipts/review/$pid/informed-review.json")" = "false" ]
  [ "$(jq -r 'select(.event == "receipt") | .author' "$(user_folder)/goals/demo/logbook.jsonl" | paste -sd' ')" = "opus:medium haiku:medium" ]
  write_build_plan beta "the plan"
  local key
  key=$(git hash-object --no-filters "$(user_folder)/goals/demo/slices/beta/build-plan.md")
  rec plan-review beta --author sonnet:high --by fable:high --result approve
  [ "$status" -eq 0 ]
  [ "$stderr" = "shipit: --author sonnet:high is not the setup's planner (models opus)" ]
  [ "$(jq -r '.author_is_planner' "$(user_folder)/receipts/plan-review/$key.json")" = "false" ]
}

@test "receipt: a commit without a trailer is no refusal" {
  make_slice_repo
  plan_ready alpha
  run "$SHIPIT_BIN" start alpha
  [ "$status" -eq 0 ]
  logged_start alpha rule
  cd .shipit/wt/demo/alpha
  plain_commit a1
  check_here
  rec informed-review alpha --author sonnet:high --by opus:high --result approve
  [ "$status" -eq 0 ]
  [[ $stderr != *"trailer"* ]]
}

@test "receipt: each finding keeps the proof level it names, and a blocking one without a level gets a notice" {
  make_slice_repo
  make_work slice/demo/beta 1
  check_here
  local pid
  pid=$(patch_id_of slice/demo/beta)
  rec second-opinion beta --author sonnet:high --by opus:high --result approve-after-fixes \
    --finding "issue (blocking, shown): a test fails" --finding "issue (blocking, traced, security): a race" \
    --finding "issue (blocking): no level" --finding "question (opinion): why?" --finding "nitpick: a name"
  [ "$status" -eq 0 ]
  [ "$stderr" = "shipit: F3 names no proof level: a blocking finding is shown or traced" ]
  [ "$(jq -c '[.findings[] | [.id, .class, .proof]]' "$(store)/receipts/review/$pid/second-opinion.json")" = '[["F1","must fix","shown"],["F2","must fix","traced"],["F3","must fix",null],["F4","must answer","opinion"],["F5","nice to fix",null]]' ]
  rec informed-review beta --author sonnet:high --by opus:high --result approve-after-fixes \
    --finding "issue (blocking): no level"
  [ "$status" -eq 0 ]
  [ "$stderr" = "shipit: F1 names no proof level: a blocking finding is shown or traced" ]
  rec test-drive beta --author sonnet:high --by opus:medium --result findings \
    --finding "issue (blocking): no level"
  [ "$status" -eq 0 ]
  [ -z "$stderr" ]
  write_build_plan beta "the plan"
  rec plan-review beta --author opus:high --by fable:high --result approve-after-fixes \
    --finding "issue (blocking): no level"
  [ "$status" -eq 0 ]
  [ -z "$stderr" ]
}
