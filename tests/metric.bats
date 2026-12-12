#!/usr/bin/env bats

bats_require_minimum_version 1.5.0
load helpers
load slice-helpers

metric() {
  run --separate-stderr "$SHIPIT_BIN" metric "$@"
}

# other_slices <count>: a metric record of clone-ratio for each of <count> other slices, valued 1, 2, ...
other_slices() {
  local i dir
  for i in $(seq 1 "$1"); do
    dir="$(store)/receipts/metric/$(printf '%040d' "$i")"
    mkdir -p "$dir"
    printf '{"kind":"metric","version":1,"key":"%040d","goal":"demo","slice":"other-%s","name":"clone-ratio","value":%s,"time":"2026-11-21T10:00:00Z","tool":"shipit 0.1.0"}\n' \
      "$i" "$i" "$i" >"$dir/clone-ratio.json"
  done
}

@test "metric: records the value for the current tree and slice" {
  make_slice_repo
  make_work slice/demo/beta 1
  metric clone-ratio 2.1
  [ "$status" -eq 0 ]
  [ "$output" = "metric: clone-ratio 2.1" ]
  local tree
  tree=$(git rev-parse 'HEAD^{tree}')
  [ "$(jq -c '[.kind, .key, .goal, .slice, .name, .value]' "$(store)/receipts/metric/$tree/clone-ratio.json")" = \
    "[\"metric\",\"$tree\",\"demo\",\"beta\",\"clone-ratio\",2.1]" ]
  git checkout -q main
  metric cognitive-complexity 31
  [ "$status" -eq 0 ]
  [ "$(jq -c '[.goal, .slice]' "$(store)/receipts/metric/$(git rev-parse 'HEAD^{tree}')/cognitive-complexity.json")" = "[null,null]" ]
}

@test "metric: flags an outlier against ten other slices" {
  make_slice_repo
  make_work slice/demo/beta 1
  other_slices 9
  metric clone-ratio 99
  [ "$output" = "metric: clone-ratio 99" ]
  other_slices 10
  metric clone-ratio 15
  [ "$output" = "metric: clone-ratio 15" ]
  metric clone-ratio 16
  [ "$status" -eq 0 ]
  [ "$output" = "metric: clone-ratio 16 (outlier: above 15.5 from 10 slices, local history)" ]
}

@test "metric: history counts the kept metrics of a completed goal" {
  make_slice_repo
  make_work slice/demo/beta 1
  mkdir -p "$(store)/metrics"
  local i
  for i in $(seq 1 10); do
    printf '[slices.s%s]\nclone-ratio = %s\n' "$i" "$i"
  done >"$(store)/metrics/old.toml"
  printf '[complete]\nissues = []\n' >>"$(store)/metrics/old.toml"
  metric clone-ratio 16
  [ "$status" -eq 0 ]
  [ "$output" = "metric: clone-ratio 16 (outlier: above 15.5 from 10 slices, local history)" ]
  printf 'not toml [\n' >"$(store)/metrics/broken.toml"
  metric clone-ratio 16
  [ "$status" -eq 0 ]
  [ "$stderr" = "shipit: metrics/broken.toml is not a metrics file; skipped" ]
}

@test "metric: a dirty tree is refused" {
  make_slice_repo
  make_work slice/demo/beta 1
  printf 'more\n' >>beta-1
  metric clone-ratio 1
  [ "$status" -eq 3 ]
  [ "$stderr" = "shipit: uncommitted changes: commit first, a receipt is per commit content" ]
  [ ! -e "$(store)/receipts/metric" ]
}

@test "metric: a name or a value that is not allowed exits 2" {
  make_slice_repo
  metric Clone 1
  [ "$status" -eq 2 ]
  metric clone-ratio -1
  [ "$status" -eq 2 ]
  metric clone-ratio nan
  [ "$status" -eq 2 ]
  metric clone-ratio
  [ "$status" -eq 2 ]
  [ ! -e "$(store)/receipts/metric" ]
}

# runs_text: the run lines of the tests of --runs: A is a role agent's run on slice alpha, B a
# session shared with alpha, with two lines not read.
runs_text() {
  cat <<'RUNS'
{"kind":"run","version":2,"session":"s1","agent":"a1","role":"maker","label":"demo·alpha·maker·sonnet:medium","goal":"demo","slice":"alpha","models":{"claude-sonnet-5-5":{"input":1010,"output":3000,"cache_write_5m":10000,"cache_write_1h":0,"cache_read":20000,"searches":0}},"turns":2,"minutes":1,"unread":0,"take":null,"shares":{},"time":"2026-11-29T10:02:00Z","tool":"shipit 0.3.0"}
{"kind":"run","version":2,"session":"s2","agent":null,"role":"lead","label":null,"goal":"demo","slice":null,"models":{"claude-zz-9":{"input":1000,"output":0,"cache_write_5m":0,"cache_write_1h":0,"cache_read":0,"searches":0}},"turns":4,"minutes":3,"unread":2,"take":{"models":{"claude-zz-9":{"input":1000,"output":0,"cache_write_5m":0,"cache_write_1h":0,"cache_read":0,"searches":0}},"turns":4,"minutes":3},"shares":{"alpha":{"models":{"claude-zz-9":{"input":500,"output":0,"cache_write_5m":0,"cache_write_1h":0,"cache_read":0,"searches":0}},"turns":2,"minutes":1.5}},"time":"2026-11-29T11:00:00Z","tool":"shipit 0.3.0"}
RUNS
}

# admitted_agent <call> <agent>: the admitted line of a role call of goal demo and the run line of
# its agent, in the agent record.
admitted_agent() {
  local log
  log="$(git rev-parse --path-format=absolute --git-common-dir)/shipit-makers.jsonl"
  printf '{"event":"admitted","session":"s1","call":"%s","role":"maker","model":"sonnet","effort":"medium","label":"demo·alpha·maker·sonnet:medium","goal":"demo","slice":"alpha","owner_model":false,"time":"2026-11-29T09:00:00Z"}\n' "$1" >>"$log"
  printf '{"event":"run","session":"s1","call":"%s","agent":"%s"}\n' "$1" "$2" >>"$log"
}

@test "metric: --runs prints each slice's tokens per model and kind, models and findings per proof level" {
  make_slice_repo
  local key tree
  key=$(printf '%040d' 1)
  tree=$(printf '%040d' 2)
  mkdir -p "$(store)/goals/demo" "$(store)/receipts/review/$key"
  runs_text >"$(store)/goals/demo/runs.jsonl"
  printf '{"slice":"alpha","event":"receipt","kind":"informed-review","key":"%s","tree":"%s","result":"rework","findings":2,"author":"sonnet:high","by":"opus:high","rank":"fresh","time":"2026-11-29T10:00:00Z","tool":"shipit 0.1.0"}\n' \
    "$key" "$tree" >"$(store)/goals/demo/logbook.jsonl"
  printf '{"kind":"informed-review","findings":[{"id":"F1","label":"problem","class":"must fix","text":"a problem","proof":"shown"},{"id":"F2","label":"problem","class":"nice to fix","text":"a nit"}]}\n' \
    >"$(store)/receipts/review/$key/informed-review.json"
  admitted_agent c1 a1
  admitted_agent c5 a5
  printf 'more\n' >>.config/shipit.toml
  metric --runs
  [ "$status" -eq 0 ]
  [ -z "$stderr" ]
  [ "$output" = "goal demo (open):
  alpha: findings-opinion 0, findings-shown 1, findings-traced 0, findings-unlevelled 1, fix-rounds 1, run-claude-sonnet-5-5-cache-read 20000, run-claude-sonnet-5-5-cache-write-5m 10000, run-claude-sonnet-5-5-input 1010, run-claude-sonnet-5-5-output 3000, run-claude-zz-9-input 500, run-count 1, run-minutes 2.5, run-turns 4; models: lead claude-zz-9, maker claude-sonnet-5-5
  no slice: run-claude-zz-9-input 500, run-minutes 1.5, run-turns 2
  lines not read: 2
  admitted agents with no run record yet: 1" ]
  # a broken line is skipped, and a line of another kind is not a run
  printf 'not json\n{"kind":"sum"}\n' >>"$(store)/goals/demo/runs.jsonl"
  metric --runs --goal demo
  [ "$status" -eq 0 ]
  [[ $output == *"run-claude-sonnet-5-5-input 1010"* ]]
  # a shared run of version 1 counts no tokens, and the output says how many there are
  printf '%s\n' '{"kind":"run","version":1,"session":"s3","agent":null,"role":"lead","label":null,"goal":"demo","slice":null,"models":{},"tokens":200,"turns":1,"minutes":0,"dollars":null,"unpriced":[],"unread":0,"take":{"tokens":200,"turns":1,"minutes":0,"dollars":null},"shares":{},"time":"2026-11-29T12:00:00Z","tool":"shipit 0.2.0"}' \
    >>"$(store)/goals/demo/runs.jsonl"
  metric --runs --goal demo
  [ "$status" -eq 0 ]
  [[ $output == *$'\n  shared runs of version 1, counted without tokens: 1\n'* ]]
}

@test "metric: --runs skips a goal with no roadmap and counts a receipt it cannot read as unlevelled findings" {
  make_slice_repo
  local key tree
  key=$(printf '%040d' 3)
  tree=$(printf '%040d' 4)
  mkdir -p "$(store)/goals/alpha-goal" "$(store)/goals/demo"
  printf 'a goal\n' >"$(store)/goals/alpha-goal/goal.v1.md"
  printf '{"slice":"alpha","event":"receipt","kind":"informed-review","key":"%s","tree":"%s","result":"rework","findings":2,"author":"sonnet:high","by":"opus:high","rank":"fresh","time":"2026-11-29T10:00:00Z","tool":"shipit 0.1.0"}\n' \
    "$key" "$tree" >"$(store)/goals/demo/logbook.jsonl"
  metric --runs
  [ "$status" -eq 0 ]
  [ "$stderr" = "shipit: no roadmap in $(store)/goals/alpha-goal; skipped
shipit: receipt informed-review $key cannot be read; its 2 findings count as findings-unlevelled" ]
  [ "$output" = "goal demo (open):
  alpha: findings-opinion 0, findings-shown 0, findings-traced 0, findings-unlevelled 2, fix-rounds 1" ]
}

@test "metric: --runs reads a completed goal from its kept file" {
  make_slice_repo
  mkdir -p "$(store)/metrics"
  printf '[slices.s1]\nrun-count = 1\nrun-dollars = 1.5\nrun-tokens = 9\nrun-unpriced = 0\n[models.s1]\nmaker = "claude-sonnet-5-5"\n' >"$(store)/metrics/old.toml"
  metric --runs --goal old
  [ "$status" -eq 0 ]
  [ "$output" = "goal old (completed):
  s1: run-count 1; models: maker claude-sonnet-5-5" ]
  metric --runs
  [ "$status" -eq 0 ]
  [ "$output" = "goal demo (open):
goal old (completed):
  s1: run-count 1; models: maker claude-sonnet-5-5" ]
  metric --runs --goal nope
  [ "$status" -eq 2 ]
  [ "$stderr" = 'shipit: no goal named "nope" in the store' ]
  metric --runs --goal
  [ "$status" -eq 2 ]
  printf 'not toml [\n' >"$(store)/metrics/broken.toml"
  metric --runs --goal broken
  [ "$status" -eq 0 ]
  [ -z "$output" ]
  [ "$stderr" = "shipit: metrics/broken.toml is not a metrics file; skipped" ]
  rm -r "$(store)/goals" "$(store)/metrics"
  metric --runs
  [ "$output" = "no run records and no kept metrics" ]
}

@test "metric: a name kept by the run records is refused" {
  make_slice_repo
  metric run-turns 3
  [ "$status" -eq 2 ]
  [[ $stderr == "shipit: 'run-turns' is kept by the run records (names that start with run- or findings-, and fix-rounds); usage: "* ]]
  metric fix-rounds 1
  [ "$status" -eq 2 ]
  [ ! -e "$(store)/receipts/metric" ]
}
