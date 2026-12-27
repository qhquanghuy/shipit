#!/usr/bin/env bats

bats_require_minimum_version 1.5.0
load helpers
load private-helpers

# What `shipit setup` prints for the fixture: the setup as compact JSON.
PRINTED='{"version":1,"gate":{"base":"main","max_files":60,"check":["nix flake check --print-build-logs"],"environment":{"prefix":[]},"setup_files":[],"recheck":true},"agents":{"max_fix_rounds":2,"order":["haiku","sonnet","opus","fable"],"other_vendors":[],"roles":{"lead":{"models":["opus"],"default":"opus:high"},"slice_lead":{"models":["sonnet"],"default":"sonnet:high"},"planner":{"models":["opus"],"default":"opus:high"},"build_plan_reviewer":{"models":["fable"],"default":"fable:high"},"maker":{"models":["sonnet"],"default":"sonnet:high"},"informed_review":{"models":["opus"],"default":"opus:high"},"second_opinion":{"models":["opus"],"default":"opus:high"},"reader":{"models":["haiku"],"default":"haiku:medium"},"tester":{"models":["opus"],"default":"opus:medium"},"scout":{"models":["haiku","sonnet"],"default":"haiku:medium","retries":1,"escalate_to":"sonnet:medium"},"model_scout":{"models":["opus"],"default":"opus:high"}},"parallel":{"slices":5,"agents":10}},"packs":{"domain":"coding","addons":[]},"owner":{"max_lines":30,"status_update_max_lines":10,"example_max_lines":15,"decisions":null},"review":{"full_paths":[],"light_max_files":10,"lock_files":[]},"metrics":{"keep":true},"source":"committed"}'

# What it prints for the model-order fixture.
PRINTED_RANGES='{"version":1,"gate":{"base":"main","max_files":60,"check":["nix flake check --print-build-logs"],"environment":{"prefix":[]},"setup_files":[],"recheck":true},"agents":{"max_fix_rounds":2,"order":["haiku","sonnet","opus","fable"],"other_vendors":[],"roles":{"lead":{"models":["opus"],"default":"opus:medium"},"slice_lead":{"models":["sonnet"],"default":"sonnet:medium"},"planner":{"models":["opus"],"default":"opus:high"},"build_plan_reviewer":{"models":["opus","fable"],"default":"fable:medium","risky":"fable:high"},"maker":{"models":["sonnet","opus"],"default":"sonnet:medium"},"informed_review":{"models":["opus","fable"],"default":"opus:high","risky":"fable:high"},"second_opinion":{"models":["opus"],"default":"opus:high"},"reader":{"models":["haiku","sonnet"],"default":"haiku:high","risky":"sonnet:medium"},"tester":{"models":["opus"],"default":"opus:high"},"scout":{"models":["haiku","sonnet"],"default":"haiku:high","retries":1,"escalate_to":"sonnet:medium"},"model_scout":{"models":["sonnet"],"default":"sonnet:high"}},"parallel":{"slices":5,"agents":10}},"packs":{"domain":"coding","addons":[]},"owner":{"max_lines":30,"status_update_max_lines":10,"example_max_lines":15,"decisions":null},"review":{"full_paths":[],"light_max_files":10,"lock_files":[]},"metrics":{"keep":true},"source":"committed"}'

# The 0.1.0 [agents] tables, which this ShipIt refuses.
TIER_AGENTS='[agents]
max_fix_rounds = 2
effort_cap = "high"

[[agents.tiers]]
tier = 1
model = "haiku"

[[agents.tiers]]
tier = 2
model = "sonnet"

[[agents.tiers]]
tier = 3
model = "opus"

[[agents.tiers]]
tier = 4
model = "fable"
stand_in = { model = "opus", effort = "high" }

[agents.roles.scout]
tier = 1
retries = 1
escalate_to = { tier = 2 }

[agents.roles.planner]
tier = 3
effort = "high"

[agents.roles.maker]
tier = 2
effort = "high"

[agents.roles.tester]
tier = 3
effort = "medium"

[agents.roles.reader]
tier = 1
'

# without_agents: the fixture with its [agents] tables cut out.
without_agents() {
  awk '/^\[agents\]$/ {skip = 1} /^\[packs\]$/ {skip = 0} !skip' "$FIXTURE"
}

# tier_setup: the fixture with the 0.1.0 [agents] tables in place of its own.
tier_setup() {
  without_agents
  printf '%s\n' "$TIER_AGENTS"
}

# stub_run <args>: run `shipit setup <args>` in the current directory.
stub_run() {
  run --separate-stderr "$SHIPIT_BIN" setup "$@"
}

# in_repo <setup toml>: a repo whose committed setup file is the argument, as
# the current directory.
in_repo() {
  local repo
  repo=$(make_repo)
  cd "$repo"
  write_setup "$1"
}

# adopted_on_origin: a repo whose main holds no setup while another clone pushed one to
# origin/main, fetched, as the current directory.
adopted_on_origin() {
  repo=$(make_repo)
  cd "$repo"
  git rm -q .config/shipit.toml
  git commit -q -m "drop setup"
  git init -q --bare "$repo-origin.git"
  git remote add origin "$repo-origin.git"
  git push -q --no-verify origin main
  git clone -q -b main "$repo-origin.git" "$BATS_TEST_TMPDIR/other"
  (
    cd "$BATS_TEST_TMPDIR/other"
    git config user.name "Another Clone"
    git config user.email "other@example.invalid"
    mkdir .config
    valid_setup >.config/shipit.toml
    git add .config/shipit.toml
    git commit -q -n -m "adopt ShipIt"
    git push -q --no-verify origin main
  )
  git fetch -q origin
}

@test "setup: a setup in the model-order shape is printed as compact JSON with no notice" {
  in_repo "$(cat "$RANGES")"
  stub_run
  [ "$status" -eq 0 ]
  [ -z "$stderr" ]
  [ "$output" = "$PRINTED_RANGES" ]
}

@test "setup: a setup that names packs.skill or packs.model gives exit 2 and one unknown key line each" {
  in_repo "$(sed -e '/^domain = /i skill = "superpowers"' -e '/^domain = /a model = "claude"' "$FIXTURE")"
  stub_run
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: .config/shipit.toml is invalid:
.packs.skill: unknown key
.packs.model: unknown key" ]
}

@test "setup: a 0.1.0 setup gives exit 2 and one line that sends the user to ShipIt 0.2.0 and docs/upgrade.md" {
  in_repo "$(tier_setup | sed -e '/^domain = /i skill = "superpowers"' -e '/^domain = /a model = "claude"')"
  stub_run
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: .config/shipit.toml has the 0.1.0 [agents] tables (tiers or effort_cap), which this ShipIt does not read: rewrite them with ShipIt 0.2.0, as docs/upgrade.md says" ]
  [ -z "$output" ]
}

@test "status: a 0.1.0 setup on the base branch gives exit 2 and the same one line" {
  in_repo "$(tier_setup)"
  git checkout -q -b other
  write_setup "$(cat "$FIXTURE")"
  run --separate-stderr "$SHIPIT_BIN" status
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: main:.config/shipit.toml has the 0.1.0 [agents] tables (tiers or effort_cap), which this ShipIt does not read: rewrite them with ShipIt 0.2.0, as docs/upgrade.md says" ]
}

@test "no setup file dies 2 with what to do" {
  repo=$(make_repo)
  cd "$repo"
  git rm -q .config/shipit.toml
  git commit -q -m "drop setup"
  stub_run
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: no setup file at .config/shipit.toml (see docs/setup.md)" ]
}

@test "the JSON setup file of earlier versions is not read" {
  repo=$(make_repo)
  cd "$repo"
  git rm -q .config/shipit.toml
  mkdir -p .config
  echo '{"version": 1}' >.config/shipit.json
  git add .config/shipit.json
  git commit -q -m "setup in the old place"
  stub_run
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: no setup file at .config/shipit.toml (see docs/setup.md)" ]
}

@test "text that is not TOML is refused with exit 2 and the toml message" {
  in_repo 'cap ='
  stub_run
  [ "$status" -eq 2 ]
  [[ $stderr == "shipit: .config/shipit.toml is not valid TOML: "* ]]
  [[ $stderr == *"cap ="* ]]
}

@test "several broken rules give several lines, each with its path" {
  in_repo "$(fixture_with 'gate.max_files=0' 'gate.base=""' 'agents.roles.maker.default="opus:high"' 'packs.domain=3')"
  stub_run
  [ "$status" -eq 2 ]
  [[ $stderr == *$'\n'".gate.max_files: "* ]]
  [[ $stderr == *$'\n'".gate.base: "* ]]
  [[ $stderr == *$'\n'".agents.roles.maker.default: "* ]]
  [[ $stderr == *$'\n'".packs.domain: "* ]]
  [ "$(printf '%s\n' "$stderr" | wc -l)" -eq 5 ]
}

@test "from a subfolder, the top-level file is used" {
  repo=$(make_repo)
  mkdir -p "$repo/a/b"
  cd "$repo/a/b"
  stub_run
  [ "$status" -eq 0 ]
  [ "$output" = "$PRINTED" ]
}

@test "from a subfolder, a setup file there is ignored" {
  repo=$(make_repo)
  mkdir -p "$repo/a/.config"
  echo 'not = "the setup"' >"$repo/a/.config/shipit.toml"
  cd "$repo/a"
  stub_run
  [ "$status" -eq 0 ]
}

@test "load_setup reads the committed file, never the working copy" {
  repo=$(make_repo)
  cd "$repo"
  echo 'not = "the setup"' >.config/shipit.toml
  stub_run
  [ "$status" -eq 0 ]
  [ "$output" = "$PRINTED" ]
  stub_run HEAD
  [ "$status" -eq 0 ]
  git checkout -q -- .config/shipit.toml
  git checkout -q -b other
  write_setup 'not = "the setup"'
  stub_run main
  [ "$status" -eq 0 ]
  [ "$output" = "$PRINTED" ]
  stub_run
  [ "$status" -eq 2 ]
  [[ $stderr == "shipit: .config/shipit.toml is invalid:"* ]]
}

@test "load_setup <ref> names the ref in its messages" {
  repo=$(make_repo)
  cd "$repo"
  git checkout -q -b other
  write_setup 'version = 2'
  stub_run other
  [ "$status" -eq 2 ]
  [[ $stderr == "shipit: other:.config/shipit.toml is invalid:"* ]]
  stub_run nonesuch
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: no setup file at nonesuch:.config/shipit.toml (see docs/setup.md)" ]
}

@test "when the adoption is on origin and the local base is behind, status and check say how to bring the base up" {
  local hint
  adopted_on_origin
  hint="shipit: no setup file at .config/shipit.toml (see docs/setup.md); a setup is committed on origin/main and not yet on the local main: run git switch main and git merge --ff-only origin/main, then shipit status"
  run --separate-stderr "$SHIPIT_BIN" status
  [ "$status" -eq 2 ]
  [ "$stderr" = "$hint" ]
  run --separate-stderr "$SHIPIT_BIN" check
  [ "$status" -eq 2 ]
  [ "$stderr" = "$hint" ]
}

@test "status --all says how to bring the base up when the setup is on origin and the local base is behind" {
  adopted_on_origin
  run --separate-stderr "$SHIPIT_BIN" status --all
  [ "$status" -eq 0 ]
  [[ "$output$stderr" == *"a setup is committed on origin/main and not yet on the local main: run git switch main and git merge --ff-only origin/main, then shipit status"* ]]
}

@test "load_setup <ref> reports text that is not TOML with the ref" {
  repo=$(make_repo)
  cd "$repo"
  git checkout -q -b other
  write_setup 'cap ='
  stub_run other
  [ "$status" -eq 2 ]
  [[ $stderr == "shipit: other:.config/shipit.toml is not valid TOML: "* ]]
}

@test "outside a repository dies 2" {
  cd "$BATS_TEST_TMPDIR"
  GIT_CEILING_DIRECTORIES="$BATS_TEST_TMPDIR" run --separate-stderr "$SHIPIT_BIN" setup
  [ "$status" -eq 2 ]
  [[ $stderr == "shipit: not inside a git repository"* ]]
}

@test "an empty ref is a usage error, not HEAD" {
  in_repo "$(cat "$FIXTURE")"
  stub_run ""
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: empty ref; usage: shipit setup [ref] | shipit setup --changes" ]
  [ -z "$output" ]
}

@test "setup: a private setup is printed with its source, and a setup committed at HEAD or on the base wins over it" {
  repo=$(private_repo)
  cd "$repo"
  private_setup "$(fixture_with gate.max_files=7)"
  stub_run
  [ "$status" -eq 0 ]
  [ "$(jq .gate.max_files <<<"$output")" = 7 ]
  [ "$(jq -r .source <<<"$output")" = private ]
  git worktree add -q "$BATS_TEST_TMPDIR/linked" -b linked
  (
    cd "$BATS_TEST_TMPDIR/linked"
    stub_run
    [ "$status" -eq 0 ]
    [ "$(jq .gate.max_files <<<"$output")" = 7 ]
    [ "$(jq -r .source <<<"$output")" = private ]
  )
  write_setup "$(cat "$FIXTURE")"
  stub_run
  [ "$status" -eq 0 ]
  [ "$(jq .gate.max_files <<<"$output")" = 60 ]
  [ "$(jq -r .source <<<"$output")" = committed ]
  git checkout -q --orphan other
  git rm -rqf .
  git commit -q --allow-empty -m "no setup here"
  stub_run
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: no setup file at .config/shipit.toml (see docs/setup.md); a setup is committed on main and not on this branch: run shipit status on main" ]
}
