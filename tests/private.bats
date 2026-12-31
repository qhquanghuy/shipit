#!/usr/bin/env bats

bats_require_minimum_version 1.5.0
load helpers
load claude-helpers
load private-helpers
load slice-helpers

ZEROS=0000000000000000000000000000000000000000

# private_project: a repo with only a private setup, with no check commands, as the current
# directory.
private_project() {
  local repo
  repo=$(private_repo)
  cd "$repo"
  private_setup "$(fixture_with 'gate.check=[]')"
}

# status_is_clean: git status shows nothing, untracked files counted one by one.
status_is_clean() {
  [ -z "$(git status --porcelain --untracked-files=all)" ]
}

# private_state: what init --private may change, as text to compare.
private_state() {
  local common
  common=$(git rev-parse --path-format=absolute --git-common-dir)
  find "$common/shipit" "$common/hooks" "$common/info" .claude -type f -exec cksum {} + 2>/dev/null | sort
}

# refused <message> <args>: shipit <args> exits 1 with the message and changes nothing.
refused() {
  local message=$1 before
  shift
  before=$(private_state)
  run --separate-stderr "$SHIPIT_BIN" "$@"
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: $message" ]
  [ "$(private_state)" = "$before" ]
}

# init_refused <message> [<args>]: the same for init --private.
init_refused() {
  local message=$1
  shift
  refused "$message" init --private "$@"
}

# started_line <goal> <slice>: a started line in the goal's logbook, as shipit start writes it.
started_line() {
  local book
  book="$(user_folder)/goals/$1/logbook.jsonl"
  mkdir -p "$(dirname "$book")"
  printf '{"slice":"%s","event":"started","branch":"slice/%s/%s","author_rule":true,"time":"2026-11-21T10:00:00Z","tool":"shipit 0.1.0"}\n' \
    "$2" "$1" "$2" >>"$book"
}

# user_state: the files of the user folder, as text to compare.
user_state() {
  find "$(user_folder)" -type f -exec cksum {} + 2>/dev/null | sort
}

@test "setup readers: outside the one place, no command or edge file reads the setup file by its path" {
  local found
  found=$(cd "$SHIPIT_SRC" &&
    grep -nE '(show_file|file_exists)\(.*SETUP_PATH' src/commands/*.rs src/edge/*.rs |
    grep -vE '^src/(edge/setup_file|commands/recheck|edge/hook_process)\.rs:' || true)
  [ -z "$found" ] || {
    echo "$found"
    return 1
  }
}

@test "pre-push: a slice branch of a private project needs a check receipt" {
  private_project
  git checkout -q -b slice/g/s
  echo one >f1
  git add f1
  git commit -q -m "add f1"
  local line
  line=$(printf 'refs/heads/slice/g/s %s refs/heads/slice/g/s %s' "$(git rev-parse HEAD)" "$ZEROS")
  run --separate-stderr bash -c '"$SHIPIT_BIN" pre-push origin x <<<"$1"' _ "$line"
  [ "$status" -eq 1 ]
  [[ $stderr == *"push blocked: no check receipt for slice/g/s"* ]]
}

@test "agent count: a session start in a project with a private setup makes the user folder" {
  private_project
  export CLAUDE_PLUGIN_DATA="$BATS_TEST_TMPDIR/plugin-data"
  run_hook claude-agent-count "$(hook_input "$(jq -cn --arg cwd "$PWD" \
    '{hook_event_name: "SessionStart", cwd: $cwd, session_id: "s1", source: "startup"}')")"
  [ -d "$(user_folder)" ]
}

@test "init --private: git status shows nothing new after the setup, drafts, a reviewer's worktree and a check" {
  local repo common
  repo=$(private_repo)
  cd "$repo"
  run --separate-stderr "$SHIPIT_BIN" init --private
  [ "$status" -eq 0 ]
  status_is_clean
  common=$(git rev-parse --path-format=absolute --git-common-dir)
  grep -q '^recheck = false' "$common/shipit/setup.toml"
  [ -x "$common/hooks/pre-push" ]
  [ -x "$common/hooks/pre-commit" ]
  mkdir -p .shipit/td/g .claude/worktrees/r
  echo draft >.shipit/td/g/build-plan.md
  echo file >.claude/worktrees/r/f
  status_is_clean
  git checkout -q -b try
  echo one >f1
  git add f1
  git commit -q -n -m "add f1"
  run --separate-stderr "$SHIPIT_BIN" check
  [ "$status" -eq 0 ]
  status_is_clean
}

@test "init --private refuses a setup committed at HEAD or on the base, and writes nothing" {
  local repo
  repo=$(make_repo)
  cd "$repo"
  init_refused "a setup is committed at .config/shipit.toml, and a committed setup always wins: init --private writes nothing"
  git checkout -q --orphan other
  git rm -rqf .
  git commit -q --allow-empty -m "no setup here"
  init_refused "a setup is committed at main:.config/shipit.toml, and a committed setup always wins: init --private writes nothing" --base main
  repo=$(private_repo)
  cd "$repo"
  mkdir .config
  cp "$FIXTURE" .config/shipit.toml
  init_refused "the setup file .config/shipit.toml is in the working tree but not committed: commit it or remove it; init --private writes nothing"
  rm -r .config
  "$SHIPIT_BIN" init --private >/dev/null
  init_refused "a private setup already exists at .git/shipit/setup.toml; init never overwrites it"
}

@test "init --private: when the base cannot be told, the hint names init --private --base" {
  local repo
  repo=$(private_repo)
  cd "$repo"
  git branch other
  run --separate-stderr "$SHIPIT_BIN" init --private
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: cannot tell the base branch; run shipit init --private --base <branch>" ]
  status_is_clean
  run --separate-stderr "$SHIPIT_BIN" init --private --fresh
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: cannot tell the base branch; run shipit init --private --fresh --base <branch>" ]
  status_is_clean
}

# with_origin: a bare origin beside the current repo, with main pushed.
with_origin() {
  git init -q --bare "$PWD-origin.git"
  git remote add origin "$PWD-origin.git"
  git push -q --no-verify origin main
}

@test "init with a private setup refuses --base, --test and --hook-only, and --ci-job until the move, and writes nothing" {
  local repo flags
  repo=$(private_repo)
  cd "$repo"
  "$SHIPIT_BIN" init --private >/dev/null
  flags="this project's setup is private: shipit init moves it to the team setup with its own base and check, and takes no --base, --test or --hook-only; init writes nothing"
  refused "$flags" init --base main
  status_is_clean
  refused "$flags" init --test x
  status_is_clean
  refused "$flags" init --hook-only
  status_is_clean
  refused "this project's setup is private, and a private setup is never rechecked in CI: run shipit init to move it to the team setup first; init --ci-job writes nothing" init --ci-job
  status_is_clean
}

@test "init moves a private setup to the team setup: .config/shipit.toml without gate.recheck = false, no .shipit/ exclude line, the adoption files and steps, then --ci-job writes the job" {
  local repo common before
  repo=$(private_repo)
  cd "$repo"
  with_origin
  "$SHIPIT_BIN" init --private --test 'bash tests/run.sh' >/dev/null
  common=$(git rev-parse --path-format=absolute --git-common-dir)
  before=$(cksum <"$common/shipit/setup.toml")
  run --separate-stderr "$SHIPIT_BIN" init
  [ "$status" -eq 0 ]
  [ "$(diff "$common/shipit/setup.toml" .config/shipit.toml | grep -c '^[<>]')" -eq 2 ]
  diff "$common/shipit/setup.toml" .config/shipit.toml | grep -qxF '> recheck = true  # CI rechecks every pull request (shipit init --ci-job writes the job); false: no CI job'
  [ "$(grep -cxF '.shipit/' "$common/info/exclude")" -eq 0 ]
  grep -qxF '.claude/worktrees/' "$common/info/exclude"
  grep -qF '"Bash(bash tests/run.sh *)"' .claude/settings.json
  [[ $output == *"wrote .config/shipit.toml from the private setup (base main)"* ]]
  [[ $output == *"Then add your other checks to check in .config/shipit.toml"* ]]
  [[ $output == *"removed lines of .git/info/exclude: .shipit/"* ]]
  [[ $output == *"Next: one adoption pull request on adopt/shipit"* ]]
  [ "$(git status --porcelain --untracked-files=all)" = "$(printf '?? .claude/settings.json\n?? .config/shipit.toml')" ]
  [ "$(cksum <"$common/shipit/setup.toml")" = "$before" ]
  run --separate-stderr "$SHIPIT_BIN" init --ci-job --base main
  [ "$status" -eq 0 ]
  [ -f .github/workflows/shipit.yml ]
  run --separate-stderr "$SHIPIT_BIN" init
  [ "$status" -eq 1 ]
  [[ $stderr == *"a setup file already exists"* ]]

  repo=$(private_repo)
  cd "$repo"
  with_origin
  "$SHIPIT_BIN" init --private >/dev/null
  run --separate-stderr "$SHIPIT_BIN" init --no-recheck
  [ "$status" -eq 0 ]
  cmp "$(git rev-parse --path-format=absolute --git-common-dir)/shipit/setup.toml" .config/shipit.toml
  [[ $output != *"shipit init --ci-job"* ]]
}

@test "init refuses to move a private setup while a private slice is started and not shipped, naming it, and writes nothing" {
  local before
  private_suite
  "$SHIPIT_BIN" start alpha >/dev/null
  before=$(cksum <"$(git rev-parse --path-format=absolute --git-common-dir)/info/exclude")
  run --separate-stderr "$SHIPIT_BIN" init
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: a private slice is started and not shipped (demo/alpha): ship it first, or delete its branch (local and on origin) if it was given up; init writes nothing" ]
  [ ! -e .config/shipit.toml ]
  [ "$(cksum <"$(git rev-parse --path-format=absolute --git-common-dir)/info/exclude")" = "$before" ]
}

@test "init --private: a tracked settings.local.json and a tracked hooks file are left as they are and their lines printed" {
  local repo before
  repo=$(private_repo)
  cd "$repo"
  mkdir .claude .githooks
  printf '{"permissions":{"allow":[]}}\n' >.claude/settings.local.json
  printf '#!/bin/sh\necho hello\n' >.githooks/pre-push
  chmod +x .githooks/pre-push
  # -f: a global ignore of the person running the tests may name the file.
  git add -f .claude .githooks
  git commit -q -m "tracked settings and hook"
  git config core.hooksPath .githooks
  before=$(cksum .claude/settings.local.json .githooks/pre-push)
  run --separate-stderr "$SHIPIT_BIN" init --private
  [ "$status" -eq 0 ]
  [ "$(cksum .claude/settings.local.json .githooks/pre-push)" = "$before" ]
  [[ $output == *"not added to .claude/settings.local.json (it is tracked, and a private setup changes no tracked file); add these rules to permissions.allow yourself:"* ]]
  [[ $output == *"/.githooks/pre-push (it is tracked, and a private setup changes no tracked file)"* ]]
  [[ $output == *"/.githooks/pre-commit (a private setup writes no file that git status shows)"* ]]
  [ ! -e .githooks/pre-commit ]
  status_is_clean
}

@test "init --private: rules merge into an untracked settings.local.json, and the record lists only what was added" {
  local repo record
  repo=$(private_repo)
  cd "$repo"
  mkdir .claude
  printf '{"model":"x","permissions":{"allow":["Bash(shipit *)"]}}\n' >.claude/settings.local.json
  run --separate-stderr "$SHIPIT_BIN" init --private
  [ "$status" -eq 0 ]
  [ "$(jq -r .model .claude/settings.local.json)" = x ]
  [ "$(jq '[.permissions.allow[] | select(. == "Bash(shipit *)")] | length' .claude/settings.local.json)" = 1 ]
  record="$(git rev-parse --path-format=absolute --git-common-dir)/shipit/private-init.json"
  jq -e 'all(.settings.rules[]; . != "Bash(shipit *)")' "$record"
  jq -e 'any(.settings.rules[]; . == "Bash(git status *)")' "$record"
  [ "$(jq .settings.created "$record")" = false ]
  [ "$(jq -r '.excludes[]' "$record")" = "$(grep -v '^#' .git/info/exclude)" ]
  [[ $output == *"a session started in a parent folder reads only that folder's settings: add these rules to its permissions.allow (docs/claude-code.md):"$'\n'"  Bash(shipit *)"$'\n'* ]]
  status_is_clean
}

@test "init --private: a merge keeps the mode of settings.local.json" {
  local repo
  repo=$(private_repo)
  cd "$repo"
  mkdir .claude
  printf '{"env":{"TOKEN":"secret"},"permissions":{"allow":[]}}\n' >.claude/settings.local.json
  chmod 600 .claude/settings.local.json
  umask 022
  run --separate-stderr "$SHIPIT_BIN" init --private
  [ "$status" -eq 0 ]
  [ "$(jq -r .env.TOKEN .claude/settings.local.json)" = secret ]
  [ "$(stat -c %a .claude/settings.local.json)" = 600 ]
}

@test "init --private: a settings.local.json that is a link stays a link" {
  local repo
  repo=$(private_repo)
  cd "$repo"
  mkdir .claude "$BATS_TEST_TMPDIR/elsewhere"
  printf '{"permissions":{"allow":[]}}\n' >"$BATS_TEST_TMPDIR/elsewhere/settings.json"
  ln -s "$BATS_TEST_TMPDIR/elsewhere/settings.json" .claude/settings.local.json
  run --separate-stderr "$SHIPIT_BIN" init --private
  [ "$status" -eq 0 ]
  [ -L .claude/settings.local.json ]
}

@test "init --private: a .claude link to a folder inside the project changes no tracked file and git status stays clean" {
  local repo before
  repo=$(private_repo)
  cd "$repo"
  mkdir -p config/claude
  printf '{"permissions":{"allow":[]}}\n' >config/claude/settings.local.json
  ln -s config/claude .claude
  git add -f config .claude
  git commit -q -m "claude settings in a tracked folder"
  before=$(cksum config/claude/settings.local.json)
  run --separate-stderr "$SHIPIT_BIN" init --private
  [ "$status" -eq 0 ]
  [ "$(cksum config/claude/settings.local.json)" = "$before" ]
  status_is_clean
}

@test "init --private: lefthook-local.yml gets the hooks and an exclude line" {
  local repo
  repo=$(private_repo)
  cd "$repo"
  printf 'pre-push:\n  commands: {}\n' >lefthook.yml
  git add lefthook.yml
  git commit -q -m "lefthook"
  run --separate-stderr "$SHIPIT_BIN" init --private
  [ "$status" -eq 0 ]
  [ -f lefthook-local.yml ]
  grep -qxF lefthook-local.yml .git/info/exclude
  [[ $output == *"run lefthook install"* ]]
  [[ $output != *".gitignore"* ]]
  status_is_clean
}

@test "deinit lists what stopping takes away, the goals that stay and the names that goals completed here free, and changes nothing" {
  local repo top before worktrees files
  repo=$(private_repo)
  cd "$repo"
  mkdir .claude
  printf '{"model":"x"}\n' >.claude/settings.local.json
  "$SHIPIT_BIN" init --private >/dev/null
  top=$(git rev-parse --show-toplevel)
  mkdir -p .shipit/td/x
  own_goal g
  a_maker_record s1 c1 g r1
  git worktree add -q --detach .claude/worktrees/agent-r1
  echo change >.claude/worktrees/agent-r1/new
  mkdir -p .git/shipit/metrics
  printf 'x\n' >.git/shipit/metrics/old.toml
  before=$(private_state)
  worktrees=$(git worktree list --porcelain)
  files=$(find .shipit .claude | sort)
  run --separate-stderr "$SHIPIT_BIN" deinit
  [ "$status" -eq 0 ]
  [[ $output == "stopping ShipIt here takes away:"$'\n'* ]]
  [[ $output == *$'\n'"  rules that init --private added to .claude/settings.local.json: "[1-9]* ]]
  [[ $output == *$'\n'"  $top/.git/hooks/pre-push (made by init --private)"$'\n'* ]]
  [[ $output == *$'\n'"  lines of .git/info/exclude: .shipit/, .claude/worktrees/, .claude/settings.local.json"$'\n'* ]]
  [[ $output == *$'\n'"  drafts .shipit/td"$'\n'* ]]
  [[ $output == *$'\n'"  work folder $top/.claude/worktrees/agent-r1 (uncommitted)"$'\n'* ]]
  [[ $output == *$'\n'"goals of this repository stay in $(user_folder): g"$'\n'* ]]
  [[ $output == *$'\n'"goals completed here before 0.3.1, whose names can be used again after this: old"$'\n'* ]]
  [[ $output == *$'\n'"--confirm and --delete are refused while a worktree that deinit would remove has uncommitted work or a lock: $top/.claude/worktrees/agent-r1" ]]
  [ "$(private_state)" = "$before" ]
  [ "$(git worktree list --porcelain)" = "$worktrees" ]
  [ "$(find .shipit .claude | sort)" = "$files" ]
}

@test "deinit --confirm takes away the rules, hook lines, exclude lines, drafts and work folders, keeps the notes in .git/shipit-stopped, and leaves code and branches" {
  local repo mine status_before head tracked user
  repo=$(private_repo)
  cd "$repo"
  printf '#!/bin/sh\necho mine\n' >.git/hooks/pre-push
  chmod +x .git/hooks/pre-push
  mkdir .claude
  # The form init writes: two spaces, sorted keys, a final newline.
  printf '{\n  "model": "x",\n  "permissions": {\n    "allow": [\n      "Bash(ls)"\n    ]\n  }\n}\n' >.claude/settings.local.json
  printf 'mine/\n' >>.git/info/exclude
  mine=$(cksum .git/hooks/pre-push .claude/settings.local.json .git/info/exclude)
  status_before=$(git status --porcelain --untracked-files=all)
  "$SHIPIT_BIN" init --private >/dev/null
  mkdir -p .shipit/td/x
  echo draft >.shipit/td/x/f
  git worktree add -q .shipit/wt/g/s -b slice/g/s
  own_goal g
  a_maker_record s1 c1 g r1
  git worktree add -q --detach .claude/worktrees/agent-r1
  head=$(git rev-parse HEAD)
  tracked=$(git ls-files -s)
  user=$(user_state)
  run --separate-stderr "$SHIPIT_BIN" deinit --confirm
  [ "$status" -eq 0 ]
  [ "$(cksum .git/hooks/pre-push .claude/settings.local.json .git/info/exclude)" = "$mine" ]
  [ ! -e .git/hooks/pre-commit ]
  [ ! -e .shipit ]
  [ ! -e .claude/worktrees ]
  [ "$(git worktree list --porcelain | grep -c '^worktree ')" -eq 1 ]
  git rev-parse --verify --quiet refs/heads/slice/g/s >/dev/null
  [ "$(git rev-parse HEAD)" = "$head" ]
  [ "$(git ls-files -s)" = "$tracked" ]
  [ ! -e .git/shipit ]
  [ -f .git/shipit-stopped/setup.toml ]
  [ -f .git/shipit-stopped/private-init.json ]
  [ "$(git status --porcelain --untracked-files=all)" = "$status_before" ]
  [ "$(user_state)" = "$user" ]
}

@test "deinit --delete leaves nothing of ShipIt in the project or its git folder, also after an earlier --confirm" {
  local repo user
  repo=$(private_repo)
  cd "$repo"
  "$SHIPIT_BIN" init --private >/dev/null
  git checkout -q -b try
  echo one >f1
  git add f1
  git commit -q -n -m "add f1"
  "$SHIPIT_BIN" check >/dev/null
  git checkout -q main
  mkdir .git/shipit-stopped
  echo old >.git/shipit-stopped/setup.toml
  mkdir -p .shipit/td/x
  user=$(user_state)
  run --separate-stderr "$SHIPIT_BIN" deinit --delete
  [ "$status" -eq 0 ]
  [ -z "$(find .git -name 'shipit*')" ]
  [ ! -e .shipit ]
  [ ! -e .claude ]
  [ -z "$(git status --porcelain --untracked-files=all)" ]
  [ "$(user_state)" = "$user" ]
  "$SHIPIT_BIN" init --private --base main >/dev/null
  "$SHIPIT_BIN" deinit --confirm >/dev/null
  run --separate-stderr "$SHIPIT_BIN" deinit
  [ "$status" -eq 0 ]
  [ "$output" = "stopping ShipIt here takes away:
  earlier stopped notes .git/shipit-stopped: deleted with --delete
nothing changed: run it again with --delete to delete them" ]
  run --separate-stderr "$SHIPIT_BIN" deinit --delete
  [ "$status" -eq 0 ]
  [ "$output" = "deleted .git/shipit-stopped" ]
  [ -z "$(find .git -name 'shipit*')" ]
}

@test "deinit: --confirm and --delete refuse, naming the slice, while a slice is started and not shipped, and change nothing" {
  local repo
  repo=$(private_repo)
  cd "$repo"
  "$SHIPIT_BIN" init --private >/dev/null
  own_goal g
  started_line g s
  started_line g t
  started_line g u
  git worktree add -q .shipit/wt/g/s -b slice/g/s
  git update-ref refs/remotes/origin/slice/g/t HEAD
  local message="a private slice is started and not shipped (g/s, g/t): ship it first, or delete its branch (local and on origin) if it was given up; nothing was removed"
  refused "$message" deinit --confirm
  [ -d .shipit/wt/g/s ]
  refused "$message" deinit --delete
  [ -d .shipit/wt/g/s ]
  run --separate-stderr "$SHIPIT_BIN" deinit
  [ "$status" -eq 0 ]
  [[ $output == *$'\n'"--confirm and --delete are refused while a slice is started and not shipped: g/s, g/t" ]]
}

# private_backend: two_repo_goal with a private setup in backend, which is the current directory.
private_backend() {
  two_repo_goal
  cd "$BACKEND"
  git rm -q .config/shipit.toml
  git commit -q --no-verify -m "no setup"
  rm .git/hooks/pre-push .git/hooks/pre-commit
  "$SHIPIT_BIN" init --private >/dev/null
}

@test "deinit: a slice that runs in another repository of its goal does not stop it, and the goal stays whole" {
  local kept map
  private_backend
  logged_start beta
  git -C "$FRONTEND" worktree add -q "$FRONTEND/.shipit/wt/demo/beta" -b slice/demo/beta
  run --separate-stderr "$SHIPIT_BIN" deinit
  [ "$status" -eq 0 ]
  grep -qxF "goals of this repository stay in $(user_folder): demo" <<<"$output"
  [[ $output != *"is started and not shipped"* ]]

  logged_start alpha
  git branch slice/demo/alpha
  run --separate-stderr "$SHIPIT_BIN" deinit --confirm
  [ "$status" -eq 1 ]
  [[ $stderr == *"started and not shipped (demo/alpha):"* ]]
  cd "$PARENT"
  map="$BATS_TEST_TMPDIR/map.toml"
  printf 'DW1 = ["one"]\n' >"$map"
  run --separate-stderr "$SHIPIT_BIN" store put coverage-map "$map" --goal demo --slice alpha
  [ "$status" -eq 0 ]
  cmp "$map" "$BACKEND/.git/shipit/coverage/demo/alpha.toml"
  "$SHIPIT_BIN" store show coverage-map --goal demo --slice alpha | cmp - "$map"

  cd "$BACKEND"
  git branch -q -D slice/demo/alpha
  kept=$(find "$(user_folder)/goals" "$FRONTEND" -type f -exec cksum {} + | sort)
  run --separate-stderr "$SHIPIT_BIN" deinit --confirm
  [ "$status" -eq 0 ]
  [ ! -e .git/shipit ]
  [ "$(find "$(user_folder)/goals" "$FRONTEND" -type f -exec cksum {} + | sort)" = "$kept" ]
}

@test "init moves a private setup of one repository of a goal over several and leaves the other repository and the goal as they are" {
  local kept map
  private_backend
  map="$BATS_TEST_TMPDIR/map.toml"
  printf 'DW1 = ["one"]\n' >"$map"
  logged_start alpha
  "$SHIPIT_BIN" store put coverage-map "$map" --goal demo --slice alpha >/dev/null
  ship_entry alpha
  kept=$(find "$(user_folder)/goals" "$FRONTEND" -type f -exec cksum {} + | sort)
  "$SHIPIT_BIN" init >/dev/null
  git add .config .claude
  git commit -q --no-verify -m "adopt"
  "$SHIPIT_BIN" init >/dev/null
  cmp "$map" "$BACKEND/.shipit/coverage/demo/alpha.toml"
  [ "$(find "$(user_folder)/goals" "$FRONTEND" -type f -exec cksum {} + | sort)" = "$kept" ]
}

@test "deinit --confirm removes only ShipIt's own agent worktrees: an unrecorded worktree, clean or dirty, a folder and a file in .claude/worktrees stay, and git status stays clean" {
  local repo top
  repo=$(private_repo)
  cd "$repo"
  "$SHIPIT_BIN" init --private >/dev/null
  top=$(git rev-parse --show-toplevel)
  own_goal g
  a_maker_record s1 c1 g aa11
  git worktree add -q .claude/worktrees/agent-aa11 -b worktree-agent-aa11
  git worktree add -q .claude/worktrees/clean -b worktree-clean
  git worktree add -q --detach .claude/worktrees/agent-bb22
  echo work >.claude/worktrees/agent-bb22/new.rs
  mkdir -p .claude/worktrees/plain
  echo plain >.claude/worktrees/plain/f
  echo note >.claude/worktrees/note
  run --separate-stderr "$SHIPIT_BIN" deinit --confirm
  [ "$status" -eq 0 ]
  grep -qxF "removed work folder $top/.claude/worktrees/agent-aa11" <<<"$output"
  grep -qxF "kept $top/.claude/worktrees: it holds what ShipIt does not own" <<<"$output"
  [ ! -e .claude/worktrees/agent-aa11 ]
  git rev-parse --verify --quiet refs/heads/worktree-agent-aa11 >/dev/null
  [ -d .claude/worktrees/clean ]
  [ -f .claude/worktrees/agent-bb22/new.rs ]
  [ -f .claude/worktrees/plain/f ]
  [ -f .claude/worktrees/note ]
  [ "$(git worktree list --porcelain | grep -c '^worktree ')" -eq 3 ]
  [ -z "$(git status --porcelain --untracked-files=all)" ]
}

@test "deinit: --confirm and --delete refuse while a worktree in .shipit/wt has uncommitted work or a lock, naming each with its mark, and change nothing" {
  local repo top message
  repo=$(private_repo)
  cd "$repo"
  "$SHIPIT_BIN" init --private >/dev/null
  top=$(git rev-parse --show-toplevel)
  git worktree add -q .shipit/wt/g/s -b slice/g/s
  echo change >.shipit/wt/g/s/new
  git worktree add -q .shipit/wt/g/t -b slice/g/t
  git worktree lock .shipit/wt/g/t
  message="a worktree that deinit would remove has uncommitted work or a lock ($top/.shipit/wt/g/s (uncommitted), $top/.shipit/wt/g/t (locked)): an agent may be working there; commit or remove its work and unlock it first; nothing was removed"
  refused "$message" deinit --confirm
  refused "$message" deinit --delete
  [ -f .shipit/wt/g/s/new ]
  [ -d .shipit/wt/g/t ]
  run --separate-stderr "$SHIPIT_BIN" deinit
  [ "$status" -eq 0 ]
  grep -qxF "  work folder $top/.shipit/wt/g/s (uncommitted)" <<<"$output"
  grep -qxF "  work folder $top/.shipit/wt/g/t (locked)" <<<"$output"
  [[ $output == *$'\n'"--confirm and --delete are refused while a worktree that deinit would remove has uncommitted work or a lock: $top/.shipit/wt/g/s, $top/.shipit/wt/g/t" ]]
}

@test "deinit: a worktree under .shipit outside .shipit/wt refuses --confirm while it has uncommitted work, and goes once clean" {
  local repo top
  repo=$(private_repo)
  cd "$repo"
  "$SHIPIT_BIN" init --private >/dev/null
  top=$(git rev-parse --show-toplevel)
  mkdir -p .shipit/td
  git worktree add -q --detach .shipit/td/w
  echo work >.shipit/td/w/new.rs
  refused "a worktree that deinit would remove has uncommitted work or a lock ($top/.shipit/td/w (uncommitted)): an agent may be working there; commit or remove its work and unlock it first; nothing was removed" deinit --confirm
  [ -f .shipit/td/w/new.rs ]
  rm .shipit/td/w/new.rs
  run --separate-stderr "$SHIPIT_BIN" deinit --confirm
  [ "$status" -eq 0 ]
  [ ! -e .shipit ]
  [ "$(git worktree list --porcelain | grep -c '^worktree ')" -eq 1 ]
}

@test "deinit: --confirm and --delete refuse while a worktree in .claude/worktrees has uncommitted work or a lock, naming each, and change nothing; once clean, --confirm removes it" {
  local repo top message
  repo=$(private_repo)
  cd "$repo"
  "$SHIPIT_BIN" init --private >/dev/null
  top=$(git rev-parse --show-toplevel)
  own_goal g
  a_maker_record s1 c1 g 1
  a_maker_record s2 c2 g 2
  a_maker_record s3 c3 g 3
  git worktree add -q .claude/worktrees/agent-1 -b plain/fix
  echo 'fn work_in_progress() {}' >.claude/worktrees/agent-1/new.rs
  git worktree add -q --detach .claude/worktrees/agent-2
  git worktree lock .claude/worktrees/agent-2
  git worktree add -q --detach .claude/worktrees/agent-3
  message="a worktree that deinit would remove has uncommitted work or a lock ($top/.claude/worktrees/agent-1 (uncommitted), $top/.claude/worktrees/agent-2 (locked)): an agent may be working there; commit or remove its work and unlock it first; nothing was removed"
  refused "$message" deinit --confirm
  refused "$message" deinit --delete
  [ -f .claude/worktrees/agent-1/new.rs ]
  [ -d .claude/worktrees/agent-3 ]
  run --separate-stderr "$SHIPIT_BIN" deinit
  [ "$status" -eq 0 ]
  grep -qxF "  work folder $top/.claude/worktrees/agent-1 (uncommitted)" <<<"$output"
  grep -qxF "  work folder $top/.claude/worktrees/agent-2 (locked)" <<<"$output"
  grep -qxF "  work folder $top/.claude/worktrees/agent-3" <<<"$output"
  rm .claude/worktrees/agent-1/new.rs
  git worktree unlock .claude/worktrees/agent-2
  run --separate-stderr "$SHIPIT_BIN" deinit --confirm
  [ "$status" -eq 0 ]
  [ ! -e .claude/worktrees ]
  [ "$(git worktree list --porcelain | grep -c '^worktree ')" -eq 1 ]
  git rev-parse --verify --quiet refs/heads/plain/fix >/dev/null
}

@test "deinit --confirm refuses for an untracked file in .claude/worktrees also with status.showUntrackedFiles=no" {
  local repo
  repo=$(private_repo)
  cd "$repo"
  "$SHIPIT_BIN" init --private >/dev/null
  own_goal g
  a_maker_record s1 c1 g a
  git worktree add -q --detach .claude/worktrees/agent-a
  echo work >.claude/worktrees/agent-a/new.rs
  git config status.showUntrackedFiles no
  run --separate-stderr "$SHIPIT_BIN" deinit --confirm
  [ -f .claude/worktrees/agent-a/new.rs ]
  [ "$status" -eq 1 ]
}

@test "deinit --confirm refuses for work inside a submodule of a worktree it would remove also when git is told to ignore the submodule" {
  local repo sub="$BATS_TEST_TMPDIR/sub"
  repo=$(private_repo)
  cd "$repo"
  git init -q -b main "$sub"
  git -C "$sub" config user.name t
  git -C "$sub" config user.email t@example.invalid
  git -C "$sub" config commit.gpgsign false
  printf 's\n' >"$sub/s"
  git -C "$sub" add s
  git -C "$sub" commit -q -m s
  git -c protocol.file.allow=always submodule add -q "$sub" vendor
  git commit -q -m "add a submodule"
  "$SHIPIT_BIN" init --private >/dev/null
  own_goal g
  a_maker_record s1 c1 g a
  git worktree add -q --detach .claude/worktrees/agent-a
  git -C .claude/worktrees/agent-a -c protocol.file.allow=always submodule update -q --init
  echo work >.claude/worktrees/agent-a/vendor/new.rs
  git config diff.ignoreSubmodules all
  run --separate-stderr "$SHIPIT_BIN" deinit --confirm
  [ -f .claude/worktrees/agent-a/vendor/new.rs ]
  [ "$status" -eq 1 ]
}

@test "deinit --confirm leaves the entry of a worktree that is not ShipIt's while its folder is away" {
  local repo away="$BATS_TEST_TMPDIR/drive/mine"
  repo=$(private_repo)
  cd "$repo"
  "$SHIPIT_BIN" init --private >/dev/null
  git worktree add -q "$away" -b mine
  echo staged >"$away/staged.rs"
  git -C "$away" add staged.rs
  mv "$BATS_TEST_TMPDIR/drive" "$BATS_TEST_TMPDIR/drive-away"
  run --separate-stderr "$SHIPIT_BIN" deinit --confirm
  [ "$status" -eq 0 ]
  mv "$BATS_TEST_TMPDIR/drive-away" "$BATS_TEST_TMPDIR/drive"
  [ "$(git worktree list --porcelain | grep -c '^worktree ')" -eq 2 ]
  [ "$(git -C "$away" status --porcelain)" = "A  staged.rs" ]
}

@test "deinit --confirm never deletes a worktree that is not ShipIt's inside one it removes, also in an ignored folder" {
  local repo top
  repo=$(private_repo)
  cd "$repo"
  "$SHIPIT_BIN" init --private >/dev/null
  top=$(git rev-parse --show-toplevel)
  own_goal g
  a_maker_record s1 c1 g r1
  git worktree add -q -b worktree-agent-r1 .claude/worktrees/agent-r1
  echo build/ >>.git/info/exclude
  git worktree add -q -b mine .claude/worktrees/agent-r1/build/w
  echo work >.claude/worktrees/agent-r1/build/w/new.rs
  run --separate-stderr "$SHIPIT_BIN" deinit --confirm
  [ -f .claude/worktrees/agent-r1/build/w/new.rs ]
  [ "$(git -C .claude/worktrees/agent-r1/build/w status --porcelain)" = "?? new.rs" ]
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: a folder that deinit would remove holds a worktree that deinit does not remove ($top/.claude/worktrees/agent-r1 holds $top/.claude/worktrees/agent-r1/build/w): move that worktree out first; nothing was removed" ]
  run --separate-stderr "$SHIPIT_BIN" deinit
  [ "$status" -eq 0 ]
  grep -qxF "  work folder $top/.claude/worktrees/agent-r1 (holds $top/.claude/worktrees/agent-r1/build/w)" <<<"$output"
  [[ $output == *$'
'"--confirm and --delete are refused while a folder that deinit would remove holds a worktree that deinit does not remove: $top/.claude/worktrees/agent-r1/build/w" ]]
}

@test "deinit refuses with no private setup in use, over earlier stopped notes, with a record it cannot read and outside the main working copy, and changes nothing" {
  local repo common before red top
  local none="no private setup is in use here: deinit changes nothing"
  repo=$(make_repo)
  cd "$repo"
  write_setup "$(fixture_with 'gate.check=[]')"
  git checkout -q -b try
  echo one >f1
  git add f1
  git commit -q -m "add f1"
  "$SHIPIT_BIN" check >/dev/null
  common=$(git rev-parse --path-format=absolute --git-common-dir)
  [ -n "$(find "$common/shipit" -type f)" ]
  refused "$none" deinit --confirm
  refused "$none" deinit --delete
  mkdir "$common/shipit-stopped" "$common/shipit-red"
  echo old >"$common/shipit-stopped/f"
  echo red >"$common/shipit-red/f"
  refused "$none" deinit --confirm
  before=$(private_state)
  red=$(cksum "$common/shipit-red/f")
  run --separate-stderr "$SHIPIT_BIN" deinit --delete
  [ "$status" -eq 0 ]
  [ "$output" = "deleted .git/shipit-stopped" ]
  [ ! -e "$common/shipit-stopped" ]
  [ "$(private_state)" = "$before" ]
  [ "$(cksum "$common/shipit-red/f")" = "$red" ]

  repo=$(private_repo)
  cd "$repo"
  "$SHIPIT_BIN" init --private >/dev/null
  mkdir .git/shipit-stopped
  refused ".git/shipit-stopped already holds the notes of an earlier stop, and --confirm never overwrites it: move that folder away, or delete both with --delete" deinit --confirm

  repo=$(private_repo)
  cd "$repo"
  "$SHIPIT_BIN" init --private >/dev/null
  printf '{\n' >.git/shipit/private-init.json
  before=$(private_state)
  run --separate-stderr "$SHIPIT_BIN" deinit --confirm
  [ "$status" -eq 1 ]
  [[ $stderr == "shipit: .git/shipit/private-init.json cannot be read ("?*"): nothing was removed; move that file away to stop without it, and take its rules, hook lines and exclude lines out by hand" ]]
  [ "$(private_state)" = "$before" ]

  repo=$(private_repo)
  cd "$repo"
  "$SHIPIT_BIN" init --private >/dev/null
  top=$(git rev-parse --show-toplevel)
  own_goal g
  started_line g s
  git worktree add -q .shipit/wt/g/s -b slice/g/s
  cd .shipit/wt/g/s
  refused "deinit runs only in the main working copy $top" deinit --confirm
}

@test "deinit keeps a recorded file that is outside the project, a link or tracked, and a folder that is a link, and says why" {
  local repo top common outside linked drafts before flag
  repo=$(private_repo)
  cd "$repo"
  "$SHIPIT_BIN" init --private >/dev/null
  top=$(git rev-parse --show-toplevel)
  common=$(git rev-parse --path-format=absolute --git-common-dir)
  outside="$BATS_TEST_TMPDIR/outside-hook"
  linked="$BATS_TEST_TMPDIR/linked-hook"
  drafts="$BATS_TEST_TMPDIR/drafts"
  printf 'x\nLINE\n' >"$outside"
  printf 'y\nLINE\n' >"$linked"
  rm .git/hooks/pre-commit
  ln -s "$linked" .git/hooks/pre-commit
  printf 'z\nLINE\n' >lefthook-local.yml
  git add -f lefthook-local.yml
  git commit -q -n -m "a tracked lefthook-local.yml"
  printf '{"version":1,"settings":null,"hooks":[{"file":"%s","created":false,"text":"LINE"},{"file":"%s","created":false,"text":"LINE"},{"file":"lefthook-local.yml","created":false,"text":"LINE"}],"excludes":[]}\n' \
    "$outside" "$top/.git/hooks/pre-commit" >"$common/shipit/private-init.json"
  mkdir "$drafts"
  echo draft >"$drafts/f"
  mkdir .shipit
  ln -s "$drafts" .shipit/td
  before=$(cksum "$outside" "$linked" lefthook-local.yml "$drafts/f")
  for flag in "" --confirm; do
    run --separate-stderr "$SHIPIT_BIN" deinit ${flag:+"$flag"}
    [ "$status" -eq 0 ]
    grep -qxF "kept $outside: it is outside this project and its git folder" <<<"$output"
    grep -qxF "kept $top/.git/hooks/pre-commit: it is a link" <<<"$output"
    grep -qxF "kept $top/lefthook-local.yml: it is tracked, and a private setup changes no tracked file" <<<"$output"
    grep -qxF "kept $top/.shipit/td: it is a link" <<<"$output"
  done
  [ -L .git/hooks/pre-commit ]
  [ -L .shipit/td ]
  [ "$(cksum "$outside" "$linked" lefthook-local.yml "$drafts/f")" = "$before" ]
}

@test "init --private after a stop writes nothing and names --restore and --fresh; --restore brings the notes back and --fresh deletes them" {
  local repo common notes added before stopped
  repo=$(private_repo)
  cd "$repo"
  common=$(git rev-parse --path-format=absolute --git-common-dir)
  init_refused "nothing to bring back: .git/shipit-stopped is missing" --restore
  printf 'test:\n\ttrue\n' >Makefile
  git add Makefile
  git commit -q -m "a Makefile"
  "$SHIPIT_BIN" init --private --base main --test "make test" >/dev/null
  # The check runs shipit coverage by its name.
  mkdir "$BATS_TEST_TMPDIR/bin"
  ln -s "$SHIPIT_BIN" "$BATS_TEST_TMPDIR/bin/shipit"
  PATH="$BATS_TEST_TMPDIR/bin:$PATH"
  git checkout -q -b try
  echo one >f1
  git add f1
  git commit -q -n -m "add f1"
  "$SHIPIT_BIN" check >/dev/null
  git checkout -q main
  [ -n "$(find "$common/shipit/receipts/check" -type f)" ]
  notes=$(cd "$common/shipit" && find . -type f ! -name private-init.json -exec cksum {} + | sort)
  added=$(cksum .git/hooks/pre-push .git/hooks/pre-commit .git/info/exclude .claude/settings.local.json)
  grep -qF '"Bash(make test *)"' .claude/settings.local.json
  "$SHIPIT_BIN" deinit --confirm >/dev/null

  before=$(private_state)
  stopped=$(find "$common/shipit-stopped" -type f -exec cksum {} + | sort)
  init_refused "ShipIt was stopped here and its notes are in .git/shipit-stopped: shipit init --private --restore brings them back, shipit init --private --fresh deletes them; init --private writes nothing"
  [ "$(find "$common/shipit-stopped" -type f -exec cksum {} + | sort)" = "$stopped" ]

  run --separate-stderr "$SHIPIT_BIN" init --private --restore
  [ "$status" -eq 0 ]
  [ ! -e "$common/shipit-stopped" ]
  [ "$(cd "$common/shipit" && find . -type f ! -name private-init.json -exec cksum {} + | sort)" = "$notes" ]
  [ "$(cksum .git/hooks/pre-push .git/hooks/pre-commit .git/info/exclude .claude/settings.local.json)" = "$added" ]
  status_is_clean
  run --separate-stderr "$SHIPIT_BIN" setup
  [[ $output == *'"source":"private"'* ]]

  "$SHIPIT_BIN" deinit --confirm >/dev/null
  run --separate-stderr "$SHIPIT_BIN" init --private --fresh --base main
  [ "$status" -eq 0 ]
  [ ! -e "$common/shipit-stopped" ]
  [ "$(cd "$common/shipit" && find . -type f | sort)" = "./private-init.json
./setup-changes.jsonl
./setup.toml" ]

  "$SHIPIT_BIN" deinit --confirm >/dev/null
  mkdir "$common/shipit"
  echo mine >"$common/shipit/f"
  before=$(find "$common/shipit" "$common/shipit-stopped" -type f -exec cksum {} + | sort)
  init_refused ".git/shipit is already there, and --restore never overwrites it: move it away first" --restore
  [ "$(find "$common/shipit" "$common/shipit-stopped" -type f -exec cksum {} + | sort)" = "$before" ]
  rm -r "$common/shipit"
  rm "$common/shipit-stopped/setup.toml"
  before=$(find "$common/shipit-stopped" -type f -exec cksum {} + | sort)
  init_refused ".git/shipit-stopped holds no setup.toml: use shipit init --private --fresh" --restore
  [ ! -e "$common/shipit" ]
  [ "$(find "$common/shipit-stopped" -type f -exec cksum {} + | sort)" = "$before" ]
}

@test "init --private --restore keeps naming a hook file that the stop kept" {
  local repo top
  repo=$(private_repo)
  cd "$repo"
  "$SHIPIT_BIN" init --private >/dev/null
  top=$(git rev-parse --show-toplevel)
  sed -i 's/^if command/  if command/' .git/hooks/pre-push
  run --separate-stderr "$SHIPIT_BIN" deinit --confirm
  [ "$status" -eq 0 ]
  grep -qF "kept $top/.git/hooks/pre-push: it no longer holds what init --private added" <<<"$output"
  "$SHIPIT_BIN" init --private --restore >/dev/null
  run --separate-stderr "$SHIPIT_BIN" deinit
  [ "$status" -eq 0 ]
  grep -qF "$top/.git/hooks/pre-push" <<<"$output"
}

@test "init --private --restore refuses with a stopped record it cannot read, and moves nothing" {
  local repo common before
  repo=$(private_repo)
  cd "$repo"
  common=$(git rev-parse --path-format=absolute --git-common-dir)
  "$SHIPIT_BIN" init --private >/dev/null
  "$SHIPIT_BIN" deinit --confirm >/dev/null
  printf '{\n' >"$common/shipit-stopped/private-init.json"
  before=$(private_state && find "$common/shipit-stopped" -type f -exec cksum {} + | sort)
  run --separate-stderr "$SHIPIT_BIN" init --private --restore
  [ "$status" -eq 1 ]
  [[ $stderr == "shipit: .git/shipit-stopped/private-init.json cannot be read ("?*"): nothing was moved; move that file away to bring the notes back without it" ]]
  [ ! -e "$common/shipit" ]
  [ "$(private_state && find "$common/shipit-stopped" -type f -exec cksum {} + | sort)" = "$before" ]
}

@test "a check receipt stops counting once the private setup changes: verify, the review key and status say so" {
  local repo before
  repo=$(private_repo)
  cd "$repo"
  "$SHIPIT_BIN" init --private >/dev/null
  add_goal demo
  plan_ready beta
  make_work slice/demo/beta 1
  logged_start beta
  check_here
  run --separate-stderr "$SHIPIT_BIN" verify
  [ "$status" -eq 0 ]
  printf '# changed by hand\n' >>.git/shipit/setup.toml
  run --separate-stderr "$SHIPIT_BIN" verify
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: the private setup changed after this check: run shipit check" ]
  before=$(private_state && user_state)
  run --separate-stderr "$SHIPIT_BIN" receipt informed-review beta --author sonnet:high --by opus:high --result approve
  [ "$status" -eq 1 ]
  [[ $stderr == *"the private setup changed after this check: run shipit check on slice/demo/beta" ]]
  [ "$(private_state && user_state)" = "$before" ]
  st
  [ "$status" -eq 0 ]
  [[ $output == *"demo/beta: made. Next: the private setup changed after this check: run shipit check on slice/demo/beta."* ]]
  check_here
  run --separate-stderr "$SHIPIT_BIN" verify
  [ "$status" -eq 0 ]
}

@test "store put setup writes a valid draft as the private setup and records what changed and which slices ran" {
  local repo draft last before hand broken fields
  repo=$(private_repo)
  cd "$repo"
  "$SHIPIT_BIN" init --private >/dev/null
  add_goal demo
  make_work slice/demo/beta 1
  logged_start beta
  git checkout -q main
  mkdir -p .shipit/td/s
  draft=.shipit/td/s/setup.toml
  setup_with_edits put .git/shipit/setup.toml gate.max_files=40 >"$draft"
  run --separate-stderr "$SHIPIT_BIN" store put setup "$draft"
  [ "$status" -eq 0 ]
  [ "$output" = "wrote .git/shipit/setup.toml (private): gate.max_files" ]
  cmp "$draft" .git/shipit/setup.toml
  last=$(tail -n 1 .git/shipit/setup-changes.jsonl)
  [ "$(jq -r .by <<<"$last")" = "store put setup" ]
  [ "$(jq -c .fields <<<"$last")" = '["gate.max_files"]' ]
  [ "$(jq -c .during <<<"$last")" = '["demo/beta"]' ]
  [ "$(jq -r .hash <<<"$last")" = "$(git hash-object .git/shipit/setup.toml)" ]

  before=$(cksum .git/shipit/setup-changes.jsonl)
  run --separate-stderr "$SHIPIT_BIN" store put setup "$draft"
  [ "$status" -eq 0 ]
  [ "$output" = ".git/shipit/setup.toml already holds this setup: nothing written" ]
  [ "$(cksum .git/shipit/setup-changes.jsonl)" = "$before" ]

  printf '# by hand\n' >>.git/shipit/setup.toml
  hand=$(git hash-object .git/shipit/setup.toml)
  { cat "$draft" && printf '# another comment\n'; } >"$draft.2"
  run --separate-stderr "$SHIPIT_BIN" store put setup "$draft.2"
  [ "$status" -eq 0 ]
  [ "$output" = "wrote .git/shipit/setup.toml (private): its text only
kept the text ShipIt did not write at .git/shipit/setup-by-hand-$hand.toml" ]
  last=$(tail -n 2 .git/shipit/setup-changes.jsonl | head -n 1)
  [ "$(jq -r .by <<<"$last")" = "by hand" ]
  [ "$(jq -r .hash <<<"$last")" = "$hand" ]
  [ "$(jq -c .during <<<"$last")" = '["demo/beta"]' ]
  last=$(tail -n 1 .git/shipit/setup-changes.jsonl)
  [ "$(jq -r .by <<<"$last")" = "store put setup" ]
  [ "$(jq -r .hash <<<"$last")" = "$(git hash-object "$draft.2")" ]

  printf 'not = [toml\n' >.git/shipit/setup.toml
  broken=$(git hash-object .git/shipit/setup.toml)
  run --separate-stderr "$SHIPIT_BIN" store put setup "$draft"
  [ "$status" -eq 0 ]
  cmp "$draft" .git/shipit/setup.toml
  [ "$(tail -n 2 .git/shipit/setup-changes.jsonl | head -n 1 | jq -r .by)" = "by hand" ]
  last=$(tail -n 1 .git/shipit/setup-changes.jsonl)
  jq -e '.fields | index("version") and index("gate.base") and index("gate.max_files") and index("gate.recheck") and index("agents.roles")' <<<"$last"
  fields=$(jq -r '.fields | join(", ")' <<<"$last")
  [ "$output" = "wrote .git/shipit/setup.toml (private): $fields
kept the text ShipIt did not write at .git/shipit/setup-by-hand-$broken.toml" ]
  status_is_clean
}

@test "store put setup refuses with no private setup in use, an invalid draft, a draft without gate.recheck = false and a base with a committed setup, and writes nothing" {
  local repo draft before
  repo=$(private_repo)
  cd "$repo"
  "$SHIPIT_BIN" init --private >/dev/null
  mkdir -p .shipit/td/s
  draft=.shipit/td/s/setup.toml
  before=$(private_state)
  printf 'not = [toml\n' >"$draft"
  run --separate-stderr "$SHIPIT_BIN" store put setup "$draft"
  [ "$status" -eq 1 ]
  [[ $stderr == "shipit: $draft is not valid TOML: "* ]]
  setup_with_edits put .git/shipit/setup.toml 'agents.max_fix_rounds="x"' >"$draft"
  run --separate-stderr "$SHIPIT_BIN" store put setup "$draft"
  [ "$status" -eq 1 ]
  [[ $stderr == "shipit: $draft is invalid:"* ]]
  [ "$(private_state)" = "$before" ]
  setup_with_edits put .git/shipit/setup.toml gate.recheck=true >"$draft"
  refused "$draft lacks gate.recheck = false: CI never rechecks a private setup; store put setup writes nothing" store put setup "$draft"
  git checkout -q -b team
  mkdir .config
  cp "$FIXTURE" .config/shipit.toml
  git add .config/shipit.toml
  git commit -q -n -m "the team's setup"
  git checkout -q main
  setup_with_edits put .git/shipit/setup.toml 'gate.base="team"' >"$draft"
  refused "a setup is committed at team:.config/shipit.toml, and a committed setup always wins: store put setup writes nothing" store put setup "$draft"
  setup_with_edits put .git/shipit/setup.toml gate.max_files=40 >"$draft"
  run --separate-stderr "$SHIPIT_BIN" store put setup "$draft" --goal demo
  [ "$status" -eq 2 ]
  [[ $stderr == "shipit: setup takes no --goal, --slice or --round; usage: "* ]]
  [ "$(private_state)" = "$before" ]

  repo=$(make_repo)
  cd "$repo"
  cp "$FIXTURE" "$BATS_TEST_TMPDIR/draft.toml"
  refused "no private setup is in use here: store put setup changes only .git/shipit/setup.toml, and a committed setup changes in a setup-only pull request" store put setup "$BATS_TEST_TMPDIR/draft.toml"
}

@test "store show setup prints the private setup and copies it to the drafts, and refuses a committed setup" {
  local repo common top
  repo=$(private_repo)
  cd "$repo"
  top=$PWD
  "$SHIPIT_BIN" init --private >/dev/null
  common=$(git rev-parse --path-format=absolute --git-common-dir)
  "$SHIPIT_BIN" store show setup | cmp - "$common/shipit/setup.toml"
  run --separate-stderr "$SHIPIT_BIN" store show setup --copy
  [ "$status" -eq 0 ]
  [ "$output" = "copied $top/.shipit/td/setup/store/setup.toml" ]
  cmp "$common/shipit/setup.toml" .shipit/td/setup/store/setup.toml
  status_is_clean
  run --separate-stderr "$SHIPIT_BIN" store put setup .shipit/td/setup/store/setup.toml
  [ "$status" -eq 0 ]
  [ "$output" = ".git/shipit/setup.toml already holds this setup: nothing written" ]
  run --separate-stderr "$SHIPIT_BIN" store show setup --goal x
  [ "$status" -eq 2 ]
  [[ $stderr == "shipit: setup takes no --goal, --slice or --round; usage: "* ]]
  git checkout -q -b team
  mkdir .config
  cp "$FIXTURE" .config/shipit.toml
  git add .config/shipit.toml
  git commit -q -n -m "a committed setup"
  refused "no private setup is in use here: store show setup reads only .git/shipit/setup.toml, and a committed setup is .config/shipit.toml" \
    store show setup
}

@test "setup --changes lists init --private, each put and a change by hand, and refuses a committed setup" {
  local repo draft today
  repo=$(private_repo)
  cd "$repo"
  run --separate-stderr "$SHIPIT_BIN" setup --changes
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: no setup file at .config/shipit.toml (see docs/setup.md)" ]
  "$SHIPIT_BIN" init --private >/dev/null
  mkdir -p .shipit/td/s
  draft=.shipit/td/s/setup.toml
  setup_with_edits put .git/shipit/setup.toml gate.max_files=40 >"$draft"
  "$SHIPIT_BIN" store put setup "$draft" >/dev/null
  today=$(date -u +%F)
  run --separate-stderr "$SHIPIT_BIN" setup --changes
  [ "$status" -eq 0 ]
  [ "$output" = "$today init --private
$today store put setup: gate.max_files" ]
  printf '# by hand\n' >>.git/shipit/setup.toml
  run --separate-stderr "$SHIPIT_BIN" setup --changes
  [ "$status" -eq 0 ]
  [ "$output" = "$today init --private
$today store put setup: gate.max_files
changed by hand after $today, not recorded" ]
  run --separate-stderr "$SHIPIT_BIN" setup --changes HEAD
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: usage: shipit setup [ref] | shipit setup --changes" ]

  repo=$(private_repo)
  cd "$repo"
  private_setup "$(fixture_with gate.recheck=false)"
  run --separate-stderr "$SHIPIT_BIN" setup --changes
  [ "$status" -eq 0 ]
  [ "$output" = "no change of .git/shipit/setup.toml is recorded" ]

  repo=$(make_repo)
  cd "$repo"
  run --separate-stderr "$SHIPIT_BIN" setup --changes
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: the setup is committed: its changes are in git log -- .config/shipit.toml" ]
}

@test "status and the summary show the private setup changes made while a slice ran, and a change by hand" {
  local repo draft beta
  repo=$(private_repo)
  cd "$repo"
  "$SHIPIT_BIN" init --private >/dev/null
  add_goal demo
  make_work slice/demo/beta 1
  logged_start beta
  git checkout -q main
  mkdir -p .shipit/td/s
  draft=.shipit/td/s/setup.toml
  setup_with_edits put .git/shipit/setup.toml gate.max_files=40 >"$draft"
  "$SHIPIT_BIN" store put setup "$draft" >/dev/null
  st
  [ "$status" -eq 0 ]
  beta=$(the_line beta)
  [[ $beta == *"Changed: private setup changed during the slice: gate.max_files."* ]]
  [[ $(the_line alpha) != *"private setup"* ]]

  printf '# by hand\n' >>.git/shipit/setup.toml
  st
  [ "$status" -eq 0 ]
  beta=$(the_line beta)
  [[ $beta == *"private setup changed during the slice: gate.max_files"* ]]
  [[ $beta == *"private setup changed by hand, not recorded"* ]]
  st --summary beta
  [ "$status" -eq 0 ]
  [[ $output == *"Private setup:
- private setup changed during the slice: gate.max_files
- private setup changed by hand, not recorded"* ]]
  [[ $output != *".git/shipit"* ]]

  setup_with_edits put .git/shipit/setup.toml gate.max_files=41 >"$draft"
  "$SHIPIT_BIN" store put setup "$draft" >/dev/null
  st
  [ "$status" -eq 0 ]
  beta=$(the_line beta)
  [[ $beta == *"private setup changed during the slice: gate.max_files;"* ]]
  [[ $beta == *"private setup changed by hand, not recorded"* ]]
  [ "$(grep -o 'gate.max_files' <<<"$beta" | wc -l)" -eq 1 ]
}

@test "shipit log finds the review of a shipped slice also after a later store put setup" {
  local repo
  repo=$(private_repo)
  cd "$repo"
  "$SHIPIT_BIN" init --private >/dev/null
  add_goal demo
  plan_ready beta
  logged_start beta
  reviewed beta
  ship_entry beta
  lg beta known-issue --kind informed-review --finding F1 --reason x --by opus:high
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: informed-review has no finding F1" ]
  mkdir -p .shipit/td/s
  setup_with_edits put .git/shipit/setup.toml gate.max_files=40 >.shipit/td/s/setup.toml
  "$SHIPIT_BIN" store put setup .shipit/td/s/setup.toml >/dev/null
  lg beta known-issue --kind informed-review --finding F1 --reason x --by opus:high
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: informed-review has no finding F1" ]
}

# A private setup has no git history: a line typed into it by hand exists only in that file.
@test "store put setup keeps what was typed by hand into the private setup, or writes nothing" {
  local repo draft common
  repo=$(private_repo)
  cd "$repo"
  "$SHIPIT_BIN" init --private >/dev/null
  common=$(git rev-parse --path-format=absolute --git-common-dir)
  mkdir -p .shipit/td/s
  draft=.shipit/td/s/setup.toml
  setup_with_edits put .git/shipit/setup.toml gate.max_files=40 >"$draft"
  printf '# the owner: keep max_files low for the demo\n' >>.git/shipit/setup.toml
  run --separate-stderr "$SHIPIT_BIN" store put setup "$draft"
  echo "put: $status $output $stderr"
  [ "$status" -ne 0 ] || grep -rqF '# the owner: keep max_files low for the demo' "$common/shipit"
}

# private_goal: a project with a private setup and the goal demo, whose slice alpha has a counting
# plan review.
private_goal() {
  local repo
  repo=$(private_repo)
  cd "$repo"
  "$SHIPIT_BIN" init --private >/dev/null
  add_goal demo
  plan_ready alpha
}

@test "store put coverage-map writes a valid map of a started slice, also after it shipped, and store show prints it and copies it to the drafts" {
  local top draft
  private_goal
  top=$(git rev-parse --show-toplevel)
  logged_start alpha
  mkdir -p .shipit/td/alpha
  draft=.shipit/td/alpha/map.toml
  printf 'DW1 = ["one"]\n' >"$draft"
  run --separate-stderr "$SHIPIT_BIN" store put coverage-map "$draft" --goal demo --slice alpha
  [ "$status" -eq 0 ]
  [ "$output" = "wrote the coverage map of demo/alpha (private)" ]
  cmp "$draft" .git/shipit/coverage/demo/alpha.toml
  status_is_clean
  "$SHIPIT_BIN" store show coverage-map --goal demo --slice alpha | cmp - "$draft"
  run --separate-stderr "$SHIPIT_BIN" store show coverage-map --goal demo --slice alpha --copy
  [ "$status" -eq 0 ]
  [ "$output" = "copied $top/.shipit/td/alpha/store/coverage-map.toml" ]
  cmp "$draft" .shipit/td/alpha/store/coverage-map.toml
  status_is_clean
  run --separate-stderr "$SHIPIT_BIN" store put coverage-map "$draft" --goal demo --slice alpha
  [ "$status" -eq 0 ]
  [ "$output" = "the coverage map of demo/alpha already holds this map: nothing written" ]
  ship_entry alpha
  printf 'DW1 = ["two"]\n' >"$draft"
  run --separate-stderr "$SHIPIT_BIN" store put coverage-map "$draft" --goal demo --slice alpha
  [ "$status" -eq 0 ]
  [ "$output" = "wrote the coverage map of demo/alpha (private)" ]
  cmp "$draft" .git/shipit/coverage/demo/alpha.toml
  status_is_clean
}

@test "store put coverage-map refuses a committed setup, a slice that has not started and an invalid draft, and writes nothing" {
  local draft before
  private_goal
  logged_start alpha
  mkdir -p .shipit/td/alpha
  draft=.shipit/td/alpha/map.toml
  printf 'DW1 = ["one"]\n' >"$draft"
  refused "demo/beta is not a started slice: store put coverage-map writes nothing" \
    store put coverage-map "$draft" --goal demo --slice beta
  before=$(private_state)
  printf 'DW1 = [\n' >"$draft"
  run --separate-stderr "$SHIPIT_BIN" store put coverage-map "$draft" --goal demo --slice alpha
  [ "$status" -eq 1 ]
  [[ $stderr == "shipit: $draft is not valid TOML: "* ]]
  printf 'DW1 = "one"\n' >"$draft"
  run --separate-stderr "$SHIPIT_BIN" store put coverage-map "$draft" --goal demo --slice alpha
  [ "$status" -eq 1 ]
  [[ $stderr == "shipit: $draft is invalid:"$'\n'*"DW1"* ]]
  [ "$(private_state)" = "$before" ]
  [ ! -e .git/shipit/coverage ]
  run --separate-stderr "$SHIPIT_BIN" store show coverage-map --goal demo --slice beta
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: no coverage map of demo/beta at .git/shipit/coverage/demo/beta.toml" ]
  run --separate-stderr "$SHIPIT_BIN" store put coverage-map "$draft" --goal demo --slice alpha --round 1
  [ "$status" -eq 2 ]
  [[ $stderr == "shipit: coverage-map takes no --round; usage: shipit store "* ]]
  [ "$(private_state)" = "$before" ]

  make_slice_repo
  logged_start alpha
  mkdir -p .shipit/td/alpha
  printf 'DW1 = ["one"]\n' >"$draft"
  refused "the setup is committed: the coverage map of demo/alpha is .shipit/coverage/demo/alpha.toml in the slice's commits" \
    store put coverage-map "$draft" --goal demo --slice alpha
  refused "the setup is committed: the coverage map of demo/alpha is .shipit/coverage/demo/alpha.toml in the slice's commits" \
    store show coverage-map --goal demo --slice alpha
}

@test "start with a private setup makes the branch at the base's tip with no commit, the map skeleton in the git folder and the worktree, and keeps a map already there" {
  local top
  private_goal
  top=$(git rev-parse --show-toplevel)
  run --separate-stderr "$SHIPIT_BIN" start alpha
  [ "$status" -eq 0 ]
  [ "$output" = "started alpha on slice/demo/alpha; its worktree: $top/.shipit/wt/demo/alpha" ]
  [ "$(git rev-parse slice/demo/alpha)" = "$(git rev-parse main)" ]
  [ "$(cat .git/shipit/coverage/demo/alpha.toml)" = "$(printf '[DW1]\ntests = []')" ]
  [ -z "$(git ls-tree -r --name-only slice/demo/alpha | grep '^\.shipit')" ]
  run --separate-stderr "$SHIPIT_BIN" status
  [ "$status" -eq 0 ]
  [[ $output == *"demo/alpha: build plan ready"* ]]
  status_is_clean
  git worktree remove .shipit/wt/demo/alpha
  git branch -q -D slice/demo/alpha
  printf 'DW1 = ["x"]\n' >.git/shipit/coverage/demo/alpha.toml
  run --separate-stderr "$SHIPIT_BIN" start alpha
  [ "$status" -eq 0 ]
  [ "$(sed -n 1p <<<"$output")" = "kept the coverage map already at .git/shipit/coverage/demo/alpha.toml" ]
  [ "$(sed -n 2p <<<"$output")" = "started alpha on slice/demo/alpha; its worktree: $top/.shipit/wt/demo/alpha" ]
  [ "$(cat .git/shipit/coverage/demo/alpha.toml)" = 'DW1 = ["x"]' ]
  status_is_clean
}

# put_private_setup <path=value>...: store put setup of the private setup with those values.
put_private_setup() {
  local draft
  draft="$(git rev-parse --show-toplevel)/.shipit/td/s/setup.toml"
  mkdir -p "$(dirname "$draft")"
  setup_with_edits put "$(git rev-parse --git-common-dir)/shipit/setup.toml" "$@" >"$draft"
  "$SHIPIT_BIN" store put setup "$draft" >/dev/null
}

# private_suite: private_goal whose only check is the coverage line over a committed fake suite.
private_suite() {
  private_goal
  printf '%s\n' 'echo "test alpha::tests::one ... ok"' 'echo "ok 1 receipt: first"' >fake-suite
  git add fake-suite
  git commit -q -n -m "a suite"
  put_private_setup "gate.check=[\"$SHIPIT_BIN coverage -- bash fake-suite\"]"
}

# put_alpha_map <toml>: store put coverage-map of demo/alpha with that text.
put_alpha_map() {
  mkdir -p .shipit/td/alpha
  printf '%s\n' "$1" >.shipit/td/alpha/map.toml
  "$SHIPIT_BIN" store put coverage-map .shipit/td/alpha/map.toml --goal demo --slice alpha >/dev/null
}

# put_slice_map <slice> <toml>: store put coverage-map of demo/<slice> with that text.
put_slice_map() {
  mkdir -p ".shipit/td/$1"
  printf '%s\n' "$2" >".shipit/td/$1/map.toml"
  "$SHIPIT_BIN" store put coverage-map ".shipit/td/$1/map.toml" --goal demo --slice "$1" >/dev/null
}

# shipped_at <slice> <commit> [goal]: a shipped line with that commit, as the owner's merge leaves it.
shipped_at() {
  local book
  book="$(user_folder)/goals/${3:-demo}/logbook.jsonl"
  mkdir -p "$(dirname "$book")"
  printf '{"slice":"%s","event":"shipped","commit":"%s","matched":true,"time":"2026-11-21T10:00:00Z","tool":"shipit 0.1.0"}\n' \
    "$1" "$2" >>"$book"
}

@test "start: with a private setup a slice is made on another, checked by its own files and moved" {
  local top alpha
  private_suite
  top=$PWD
  plan_ready beta
  "$SHIPIT_BIN" start alpha
  put_alpha_map 'DW1 = ["one"]'
  cd .shipit/wt/demo/alpha
  plain_commit alpha-1
  plain_commit alpha-2
  check_here
  "$SHIPIT_BIN" receipt informed-review alpha --author sonnet:high --by opus:high --result approve
  alpha=$(git rev-parse HEAD)
  cd "$top"
  "$SHIPIT_BIN" start beta
  [ "$(git rev-parse slice/demo/beta)" = "$alpha" ]
  st
  [[ $(the_line beta) == "demo/beta: build plan ready. Next: maker: make the slice on slice/demo/beta. "* ]]
  put_slice_map beta 'DW2 = ["receipt: first"]'
  cd .shipit/wt/demo/beta
  plain_commit beta-1
  check_here
  [ "$(jq -r '[.size.files, .base_commit] | join(" ")' "$(store)/receipts/check/$(git rev-parse 'HEAD^{tree}').json")" = "1 $alpha" ]

  cd "$top"
  git merge -q --squash slice/demo/alpha
  git commit -q -n -m "squash alpha"
  ship_entry alpha demo "$(git rev-parse HEAD)"
  "$SHIPIT_BIN" onto-base beta --goal demo
  cd .shipit/wt/demo/beta
  check_here
  [ "$(jq -r '[.size.files, .base_ref] | join(" ")' "$(store)/receipts/check/$(git rev-parse 'HEAD^{tree}').json")" = "1 refs/heads/main" ]
}

# old_fold <tests>: the fold of the completed goal old, written by hand, whose DW1 lists those tests.
old_fold() {
  local dir
  dir="$(git rev-parse --path-format=absolute --git-common-dir)/shipit/coverage"
  mkdir -p "$dir"
  printf 'goal = "old"\n\n[DW1]\ntext = "The old item."\ntests = [%s]\n' "$1" >"$dir/old.toml"
}

# guarded_project: private_suite with three more tests; alpha started with a map that names
# "shipped one" and shipped at main's tip; and the fold of a completed goal old.
guarded_project() {
  private_suite
  printf '%s\n' 'echo "ok 2 shipped one"' 'echo "ok 3 old one"' 'echo "ok 4 old two"' >>fake-suite
  git add fake-suite
  git commit -q -n -m "more tests"
  "$SHIPIT_BIN" start alpha >/dev/null
  put_alpha_map 'DW1 = ["shipped one"]'
  shipped_at alpha "$(git rev-parse main)"
  old_fold '"old one", "old two"'
}

@test "check with a private setup guards the tests of shipped slices and completed goals: it fails when this change removed one, warns when a teammate did, and asks nothing of what its merge base does not hold yet" {
  local top warned
  guarded_project
  top=$PWD
  warned=", and neither the base nor a slice beside has it, so it was removed or renamed since it was listed, or its name in the map is wrong: ask the owner for its new name or to delete the line (shipit store put coverage-map), or to skip this warning (shipit store put coverage-map --skip), which comes again at each check"
  plan_ready beta
  "$SHIPIT_BIN" start beta >/dev/null
  put_slice_map beta 'DW2 = ["receipt: first"]'
  echo 'echo "ok 5 old three"' >>fake-suite
  git commit -q -n -am "old three"
  old_fold '"old one", "old two", "old three"'

  cd "$top/.shipit/wt/demo/beta"
  sed -i '/shipped one/d' fake-suite
  git commit -q -am "no shipped one"
  run "$SHIPIT_BIN" check
  [ "$status" -eq 1 ]
  [[ $output == *"demo:DW1: test not found: shipped one (.git/shipit/coverage/demo/alpha.toml); the base still has it, so this change removed or renamed it: restore it, or ask the owner for its new name or to delete the line, and put the map with shipit store put coverage-map"* ]]
  [[ $output != *"test not found: old three"* ]]
  git revert --no-edit HEAD >/dev/null
  run "$SHIPIT_BIN" check
  [ "$status" -eq 0 ]

  cd "$top"
  plan_ready gamma
  "$SHIPIT_BIN" start gamma >/dev/null
  put_slice_map gamma 'DW3 = ["beside one"]'
  (cd .shipit/wt/demo/gamma && sed -i 's/shipped one/shipped two/' fake-suite && git commit -q -am "shipped two")
  put_alpha_map 'DW1 = ["shipped two"]'
  cd "$top/.shipit/wt/demo/beta"
  run "$SHIPIT_BIN" check
  [ "$status" -eq 0 ]
  [[ $output != *"test not found: shipped two"* ]]
  [[ $output != *"test not found: beside one"* ]]

  cd "$top"
  git merge -q --no-ff --no-verify -m "gamma" slice/demo/gamma
  shipped_at gamma "$(git rev-parse main)"
  cd "$top/.shipit/wt/demo/beta"
  run "$SHIPIT_BIN" check
  [ "$status" -eq 0 ]
  [[ $output != *"test not found: beside one"* ]]
  [[ $output != *"test not found: shipped two"* ]]

  cd "$top"
  sed -i '/old two/d' fake-suite
  git commit -q -n -am "no old two"
  cd "$top/.shipit/wt/demo/beta"
  git merge -q --no-edit main
  run "$SHIPIT_BIN" check
  [ "$status" -eq 0 ]
  [[ $output == *"shipit: coverage: old:DW1 \"The old item.\": test not found: old two (.git/shipit/coverage/old.toml)$warned"* ]]
  [[ $output == *"shipit: coverage: demo:DW3: test not found: beside one (.git/shipit/coverage/demo/gamma.toml)$warned"* ]]
  [[ $output != *"test not found: old three"* ]]
  [[ $output != *"test not found: shipped two"* ]]
}

@test "check with a private setup warns of a guarded test a teammate removed, also while a slice that forked before the removal runs beside" {
  guarded_project
  plan_ready gamma
  "$SHIPIT_BIN" start gamma >/dev/null
  put_slice_map gamma 'DW3 = ["receipt: first"]'
  sed -i '/old two/d' fake-suite
  git commit -q -n -am "a teammate removes old two"
  plan_ready beta
  "$SHIPIT_BIN" start beta >/dev/null
  put_slice_map beta 'DW2 = ["receipt: first"]'
  cd .shipit/wt/demo/beta
  echo x >f
  git add f
  git commit -q -m f
  run "$SHIPIT_BIN" check
  [ "$status" -eq 0 ]
  [[ $output == *"shipit: coverage: old:DW1 \"The old item.\": test not found: old two (.git/shipit/coverage/old.toml)"* ]]
}

@test "check with a private setup warns, and does not fail, when a teammate removed a guarded test whose name is a prefix of another test's name" {
  local top
  private_suite
  printf '%s\n' 'echo "ok 2 shipped one"' 'echo "ok 3 shipped one again"' >>fake-suite
  git add fake-suite
  git commit -q -n -m "more tests"
  "$SHIPIT_BIN" start alpha >/dev/null
  put_alpha_map 'DW1 = ["shipped one"]'
  shipped_at alpha "$(git rev-parse main)"
  top=$PWD
  plan_ready beta
  "$SHIPIT_BIN" start beta >/dev/null
  put_slice_map beta 'DW2 = ["receipt: first"]'
  sed -i '/ok 2 shipped one"/d' fake-suite
  git commit -q -n -am "a teammate removes shipped one"
  cd "$top/.shipit/wt/demo/beta"
  echo beta >beta-work
  git add beta-work
  git commit -q -m "beta's own work"
  git merge -q --no-edit main
  run "$SHIPIT_BIN" check
  [[ $output != *"the base still has it, so this change removed or renamed it"* ]]
  [ "$status" -eq 0 ]
  [[ $output == *"test not found: shipped one"*"neither the base nor a slice beside has it"* ]]
}

@test "check with a private setup fails when this change switches a guarded test off from outside its lines" {
  guarded_project
  plan_ready beta
  "$SHIPIT_BIN" start beta >/dev/null
  put_slice_map beta 'DW2 = ["receipt: first"]'
  cd .shipit/wt/demo/beta
  sed -i 's/^echo "ok 2 shipped one"$/if false; then\n&\nfi/' fake-suite
  git commit -q -am "switch shipped one off"
  run "$SHIPIT_BIN" check
  [ "$status" -eq 1 ]
  [[ $output == *"demo:DW1: test not found: shipped one (.git/shipit/coverage/demo/alpha.toml); the base still has it, so this change removed or renamed it"* ]]
  [[ $output != *"neither the base nor a slice beside has it"* ]]
}

@test "check with a private setup fails when this change switches a guarded test off from outside its lines, also while the base's tip gained another line that names it" {
  guarded_project
  plan_ready beta
  "$SHIPIT_BIN" start beta >/dev/null
  put_slice_map beta 'DW2 = ["receipt: first"]'
  echo 'echo "ok 9 shipped one more"' >>fake-suite
  git commit -q -n -am "a teammate adds shipped one more"
  cd .shipit/wt/demo/beta
  sed -i 's/^echo "ok 2 shipped one"$/if false; then\n&\nfi/' fake-suite
  git commit -q -am "switch shipped one off"
  run "$SHIPIT_BIN" check
  [ "$status" -eq 1 ]
  [[ $output == *"test not found: shipped one"* ]]
}

@test "store put coverage-map writes the fold of a completed private goal, records each new name, deleted line or skip on a shipped slice's map or a fold, and status and the summary show them and the tests kept with a warning" {
  local top wt common fold record hand hash before
  guarded_project
  top=$PWD
  common=$(git rev-parse --path-format=absolute --git-common-dir)
  fold="$common/shipit/coverage/old.toml"
  record="$common/shipit/coverage-changes.jsonl"
  status_is_clean
  plan_ready beta
  "$SHIPIT_BIN" start beta >/dev/null
  put_slice_map beta 'DW2 = ["receipt: first"]'
  (cd .shipit/wt/demo/beta && sed -i 's/shipped one/shipped two/' fake-suite && git commit -q -am "shipped two")
  sed -i '/old two/d' fake-suite
  git commit -q -n -am "no old two"
  cd .shipit/wt/demo/beta
  wt=$PWD
  git merge -q --no-edit main
  run "$SHIPIT_BIN" check
  [ "$status" -eq 1 ]
  status_is_clean

  "$SHIPIT_BIN" store show coverage-map --goal demo --slice alpha --copy >/dev/null
  sed -i 's/shipped one/shipped two/' .shipit/td/alpha/store/coverage-map.toml
  run --separate-stderr "$SHIPIT_BIN" store put coverage-map .shipit/td/alpha/store/coverage-map.toml --goal demo --slice alpha
  [ "$status" -eq 0 ]
  [ "$output" = "wrote the coverage map of demo/alpha (private)" ]
  run "$SHIPIT_BIN" check
  [ "$status" -eq 0 ]
  [[ $output == *"shipit: coverage: old:DW1 \"The old item.\": test not found: old two (.git/shipit/coverage/old.toml), and neither the base nor a slice beside has it"* ]]
  status_is_clean
  before=$(cat "$fold")
  run --separate-stderr "$SHIPIT_BIN" store put coverage-map --skip "old two" --goal old
  [ "$status" -eq 0 ]
  [ "$output" = "recorded the owner's skip of old two in the coverage map of old" ]
  [ "$(cat "$fold")" = "$before" ]
  run "$SHIPIT_BIN" check
  [ "$status" -eq 0 ]
  [[ $output == *"shipit: coverage: old:DW1 \"The old item.\": test not found: old two"* ]]
  status_is_clean
  st --summary beta
  [ "$status" -eq 0 ]
  [[ $output == *"- guarded coverage map demo/alpha, the owner's choice during the slice: demo:DW1 removed \"shipped one\", demo:DW1 added \"shipped two\""* ]]
  [[ $output == *"- guarded coverage map old, the owner's choice during the slice: old:DW1 skipped \"old two\""* ]]
  [[ $output == *"- guarded test not found, and gone from the base too: old two (old:DW1, coverage map old), skipped by the owner"* ]]
  [[ $output != *".git/"* ]]
  st
  [[ $output == *"guarded coverage map demo/alpha, the owner's choice during the slice: demo:DW1 removed \"shipped one\", demo:DW1 added \"shipped two\""* ]]

  "$SHIPIT_BIN" store show coverage-map --goal old | cmp - "$fold"
  run --separate-stderr "$SHIPIT_BIN" store show coverage-map --goal old --copy
  [ "$status" -eq 0 ]
  [ "$output" = "copied $wt/.shipit/td/old/store/coverage-map.toml" ]
  cmp "$fold" .shipit/td/old/store/coverage-map.toml
  sed -i 's/, "old two"//' .shipit/td/old/store/coverage-map.toml
  run --separate-stderr "$SHIPIT_BIN" store put coverage-map .shipit/td/old/store/coverage-map.toml --goal old
  [ "$status" -eq 0 ]
  [ "$output" = "wrote the coverage map of old (private)" ]
  cmp .shipit/td/old/store/coverage-map.toml "$fold"
  run --separate-stderr "$SHIPIT_BIN" store put coverage-map .shipit/td/old/store/coverage-map.toml --goal old
  [ "$status" -eq 0 ]
  [ "$output" = "the coverage map of old already holds this map: nothing written" ]
  run "$SHIPIT_BIN" check
  [ "$status" -eq 0 ]
  [[ $output != *"shipit: coverage:"* ]]
  st --summary beta
  [[ $output == *"- guarded coverage map old, the owner's choice during the slice: old:DW1 removed \"old two\""* ]]
  [[ $output != *"guarded test not found"* ]]
  status_is_clean

  refused "no coverage map of nope at .git/shipit/coverage/nope.toml (for a slice's map give --slice): store put coverage-map writes nothing" \
    store put coverage-map .shipit/td/old/store/coverage-map.toml --goal nope
  printf 'goal = "old"\n\n[DW1]\ntext = "x"\ntests = []\n' >.shipit/td/old/empty.toml
  before=$(private_state)
  run --separate-stderr "$SHIPIT_BIN" store put coverage-map .shipit/td/old/empty.toml --goal old
  [ "$status" -eq 1 ]
  [[ $stderr == "shipit: .shipit/td/old/empty.toml is invalid:"* ]]
  [ "$(private_state)" = "$before" ]
  refused "demo/beta has not shipped: its map is not guarded, so no warning names it: nothing recorded" \
    store put coverage-map --skip one --goal demo --slice beta
  refused "the coverage map of old lists no test old nine: nothing recorded" \
    store put coverage-map --skip "old nine" --goal old
  sed 's/^goal = "old"$/goal = "demo"/' .shipit/td/old/store/coverage-map.toml >.shipit/td/old/other.toml
  run --separate-stderr "$SHIPIT_BIN" store put coverage-map .shipit/td/old/other.toml --goal old
  [ "$status" -eq 1 ]
  [[ $stderr == "shipit: .shipit/td/old/other.toml is invalid:"* ]]
  [[ $stderr == *'.goal: must be old or start with "old: "'* ]]
  [ "$(private_state)" = "$before" ]
  [ "$(wc -l <"$record")" -eq 3 ]
  [ "$(grep -cF '"during":["demo/beta"]' "$record")" -eq 3 ]

  printf 'goal = "old"\n[DW1\n' >"$fold"
  hand=$(cat "$fold")
  hash=$(git hash-object "$fold")
  run --separate-stderr "$SHIPIT_BIN" store put coverage-map .shipit/td/old/store/coverage-map.toml --goal old
  [ "$status" -eq 0 ]
  [ "$(sed -n 1p <<<"$output")" = "wrote the coverage map of old (private)" ]
  [ "$(sed -n 2p <<<"$output")" = "kept the text ShipIt did not write at .git/shipit/coverage-by-hand-$hash.toml" ]
  [ "$(cat "$common/shipit/coverage-by-hand-$hash.toml")" = "$hand" ]
  [[ $(sed -n 4p "$record") == *'"changes":["old:DW1 added \"old one\""]'* ]]
  status_is_clean
}

@test "status: with a private setup, a change that edits a test of a shipped slice's private map, or removes one the owner then renames, asks for the full review" {
  local top
  guarded_project
  top=$PWD
  plan_ready beta
  "$SHIPIT_BIN" start beta >/dev/null
  put_slice_map beta 'DW2 = ["receipt: first"]'
  cd .shipit/wt/demo/beta
  sed -i "s/^echo \"ok 2 shipped one\"$/printf 'ok 2 shipped one\\\\n'/" fake-suite
  grep -qxF "printf 'ok 2 shipped one\\n'" fake-suite
  git commit -q -am "shipped one, printed"
  check_here
  st
  [[ $(the_line beta) == *'(mapped test "shipped one" edited or removed)'* ]]

  sed -i 's/shipped one/shipped two/' fake-suite
  git commit -q -am "shipped two"
  run "$SHIPIT_BIN" check
  [ "$status" -eq 1 ]
  (cd "$top" && put_alpha_map 'DW1 = ["shipped two"]')
  check_here
  st
  [[ $(the_line beta) == *'(mapped test "shipped one" edited or removed)'* ]]
}

@test "status --summary after a read error of the private maps or their record names no path in the git folder and calls the record by its name" {
  local common record
  guarded_project
  common=$(git rev-parse --path-format=absolute --git-common-dir)
  record="$common/shipit/coverage-changes.jsonl"
  plan_ready beta
  "$SHIPIT_BIN" start beta >/dev/null
  put_slice_map beta 'DW2 = ["receipt: first"]'
  cd .shipit/wt/demo/beta
  echo 'echo "ok 5 beta one"' >>fake-suite
  git commit -q -am "an edit of fake-suite"
  check_here
  printf 'not json\n' >>"$record"
  st --summary beta
  [ "$status" -eq 0 ]
  [[ $output == *"the record of the owner's map changes could not be read"* ]]
  [[ $output != *".git/"* ]]

  sed -i '$d' "$record"
  [ -s "$record" ] || rm "$record"
  printf 'x = [' >"$common/shipit/coverage/demo/alpha.toml"
  st --summary beta
  [ "$status" -eq 0 ]
  [[ $output == *"the private coverage maps could not be read"* ]]
  [[ $output != *"the record of the owner's map changes"* ]]
  [[ $output != *".git/"* ]]
}

@test "when a teammate commits a setup first, theirs counts, status says how each running private slice's map becomes a committed file, and init writes it into the slice's worktree" {
  local top common
  private_suite
  top=$PWD
  common=$(git rev-parse --path-format=absolute --git-common-dir)
  "$SHIPIT_BIN" start alpha >/dev/null
  put_slice_map alpha 'DW1 = ["receipt: first"]'
  mkdir .config
  sed 's/^\([[:space:]]*recheck[[:space:]]*=[[:space:]]*\)false/\1true/' "$common/shipit/setup.toml" >.config/shipit.toml
  grep -q '^recheck = true' .config/shipit.toml
  git add .config/shipit.toml
  git commit -q -n -m "a teammate's setup"
  run --separate-stderr "$SHIPIT_BIN" setup
  [ "$status" -eq 0 ]
  [[ $output == *'"source":"committed"}' ]]
  st
  [ "$status" -eq 0 ]
  [[ $output == *"started with the private setup, and a setup is committed now: rebase it on main, run shipit init, which writes its map into its worktree as .shipit/coverage/demo/alpha.toml, and commit that file on slice/demo/alpha"* ]]

  run --separate-stderr "$SHIPIT_BIN" init
  [ "$status" -eq 0 ]
  [[ $output == *"removed lines of .git/info/exclude: .shipit/"* ]]
  [[ $output == *"wrote .shipit/wt/demo/alpha/.shipit/coverage/demo/alpha.toml: commit it on slice/demo/alpha"* ]]
  [[ $output != *"staged"* ]]
  cmp "$common/shipit/coverage/demo/alpha.toml" .shipit/wt/demo/alpha/.shipit/coverage/demo/alpha.toml

  cd .shipit/wt/demo/alpha
  git rebase -q main
  git add .shipit/coverage/demo/alpha.toml
  git commit -q -m "alpha's map"
  check_here
  cd "$top"
  st
  [ "$status" -eq 0 ]
  [[ $output != *"started with the private setup, and a setup is committed now"* ]]
  [[ $output != *"run shipit init on main"* ]]
  [ -f "$common/shipit/coverage/demo/alpha.toml" ]
}

@test "when the team setup is on origin and the local base is behind, status and check say how to bring the base up, also in a private slice's worktree" {
  local top none
  private_goal
  top=$(git rev-parse --show-toplevel)
  with_origin
  "$SHIPIT_BIN" start alpha >/dev/null
  git clone -q -b main "$top-origin.git" "$BATS_TEST_TMPDIR/teammate"
  (
    cd "$BATS_TEST_TMPDIR/teammate"
    git config user.name "A Teammate"
    git config user.email "teammate@example.invalid"
    mkdir .config
    fixture_with 'gate.check=[]' >.config/shipit.toml
    git add .config/shipit.toml
    git commit -q -n -m "a teammate's setup"
    git push -q --no-verify origin main
  )
  git fetch -q origin
  none="shipit: no setup file at .config/shipit.toml (see docs/setup.md)"
  st
  [ "$status" -eq 2 ]
  [ "$stderr" = "$none; a setup is committed on origin/main and not yet on the local main: run git switch main and git merge --ff-only origin/main, then shipit status" ]
  run --separate-stderr "$SHIPIT_BIN" recheck --base main --branch slice/demo/alpha
  [ "$status" -eq 2 ]
  [[ "$output$stderr" != *"a setup is committed on"* ]]
  cd .shipit/wt/demo/alpha
  run --separate-stderr "$SHIPIT_BIN" check
  [ "$status" -eq 2 ]
  [ "$stderr" = "$none; a setup is committed on origin/main and not yet on the local main: run git switch main and git merge --ff-only origin/main in the main working copy $top, then shipit status" ]

  cd "$top"
  git merge -q --ff-only origin/main
  cd .shipit/wt/demo/alpha
  run --separate-stderr "$SHIPIT_BIN" check
  [ "$status" -eq 2 ]
  [ "$stderr" = "$none; a setup is committed on main and not on this branch: run shipit status on main in the main working copy $top" ]
  cd "$top"
  st
  [ "$status" -eq 0 ]
}

@test "after the team setup is merged and the local base holds it, init writes the maps of shipped private slices and completed private goals as committed files and stages them for one plain pull request; before that, and while that pull request is open, it writes nothing" {
  local top common fold before
  guarded_project
  top=$PWD
  common=$(git rev-parse --path-format=absolute --git-common-dir)
  fold="$common/shipit/coverage/old.toml"
  {
    printf '%s\n' "# The done-when items of goal old, each with the tests that prove it. shipit complete wrote this file from the slices' coverage maps when the goal was completed."
    printf '%s\n' "# Kept in the git folder by a private setup, and in no commit: if a test named here was renamed or removed, ask the owner for the test that now proves the item, and put this map with shipit store put coverage-map <draft> --goal old."
    printf '%s\n' "# The words (goal, done-when, slice) are explained in docs/vocab.md of ShipIt: https://github.com/qhquanghuy/shipit"
    cat "$fold"
  } >"$BATS_TEST_TMPDIR/fold"
  cp "$BATS_TEST_TMPDIR/fold" "$fold"
  with_origin

  run --separate-stderr "$SHIPIT_BIN" init
  [ "$status" -eq 0 ]
  [[ $output == *"once the adoption pull request is merged, bring main up (git fetch origin, git switch main, git merge --ff-only origin/main) and run shipit init again: it writes the coverage maps of the private slices and goals as committed files"* ]]
  git switch -q -c adopt/shipit
  git add .config/shipit.toml .claude/settings.json
  git commit -q -n -m "adopt ShipIt"
  git push -q --no-verify origin adopt/shipit
  run --separate-stderr "$SHIPIT_BIN" init
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: the team setup counts here, and shipit init takes over what the private setup left only on the base branch main: git switch main, then shipit init; init writes nothing" ]

  git switch -q main
  run --separate-stderr "$SHIPIT_BIN" init
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: a team setup is committed on adopt/shipit, and not yet on main: once its pull request is merged, run git fetch origin, git switch main and git merge --ff-only origin/main, then shipit init; if that branch is yours and you want to move again, delete it (local and on origin); init writes nothing" ]
  [ ! -e .config/shipit.toml ]

  git push -q --no-verify origin adopt/shipit:main
  git fetch -q origin
  before=$(git status --porcelain --untracked-files=all)
  run --separate-stderr "$SHIPIT_BIN" init
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: the team setup is merged on origin/main and not yet on the local main: run git switch main and git merge --ff-only origin/main, then shipit init; init writes nothing" ]
  cd .shipit/wt/demo/alpha
  run --separate-stderr "$SHIPIT_BIN" init
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: the team setup counts here, and shipit init takes over what the private setup left only in the main working copy $top; init writes nothing" ]
  cd "$top"
  [ "$(git status --porcelain --untracked-files=all)" = "$before" ]

  git merge -q --ff-only origin/main
  st
  [ "$status" -eq 0 ]
  [[ $output == *"the private setup left files that the team setup takes over: run shipit init on main"* ]]
  run --separate-stderr "$SHIPIT_BIN" init
  [ "$status" -eq 0 ]
  [[ $output == *"wrote .shipit/coverage/demo/alpha.toml from the private coverage map"* ]]
  [[ $output == *"wrote .shipit/coverage/old.toml from the private coverage map"* ]]
  [[ $output == *"staged 2 coverage files in this working copy; run each of these alone:"* ]]
  [[ $output == *"git switch -c plain/private-coverage-maps"* ]]
  cmp "$common/shipit/coverage/demo/alpha.toml" .shipit/coverage/demo/alpha.toml
  [ "$(sed -n 2p .shipit/coverage/old.toml)" = "# If CI fails on a test named here: it was renamed (write its new name here) or removed (name here the test that now proves the item)." ]
  [ "$(sed 2d "$fold")" = "$(sed 2d .shipit/coverage/old.toml)" ]
  [ "$(git diff --cached --name-only)" = "$(printf '%s\n' .shipit/coverage/demo/alpha.toml .shipit/coverage/old.toml)" ]

  git switch -q -c plain/private-coverage-maps
  git commit -q -n -m "the private coverage maps"
  git switch -q main
  run --separate-stderr "$SHIPIT_BIN" init
  [ "$status" -eq 1 ]
  [[ $stderr == *"a setup file already exists"* ]]
  [ ! -e .shipit/coverage/demo/alpha.toml ]
  [ ! -e .shipit/coverage/old.toml ]
  [ -z "$(git diff --cached --name-only)" ]
}

@test "init run again after a failed staging stages the coverage files the first run wrote" {
  local common
  guarded_project
  common=$(git rev-parse --path-format=absolute --git-common-dir)
  mkdir .config
  sed 's/^\([[:space:]]*recheck[[:space:]]*=[[:space:]]*\)false/\1true/' "$common/shipit/setup.toml" >.config/shipit.toml
  printf '.shipit/coverage/\n' >.gitignore
  git add .config/shipit.toml .gitignore
  git commit -q -n -m "a teammate's setup and an ignore rule"
  run --separate-stderr "$SHIPIT_BIN" init
  [ "$status" -eq 2 ]
  [[ $stderr == *"cannot stage the coverage files: git add failed"* ]]
  git rm -q .gitignore
  git commit -q -n -m "the rule taken out"
  run --separate-stderr "$SHIPIT_BIN" init
  [ "$status" -eq 0 ]
  [[ $output == *"staged 2 coverage files in this working copy; run each of these alone:"* ]]
  [ "$(git diff --cached --name-only)" = "$(printf '%s\n' .shipit/coverage/demo/alpha.toml .shipit/coverage/old.toml)" ]
}

@test "init writes no coverage file through a linked .shipit/coverage folder" {
  local common
  guarded_project
  common=$(git rev-parse --path-format=absolute --git-common-dir)
  mkdir .config
  sed 's/^\([[:space:]]*recheck[[:space:]]*=[[:space:]]*\)false/\1true/' "$common/shipit/setup.toml" >.config/shipit.toml
  git add .config/shipit.toml
  git commit -q -n -m "a teammate's setup"
  mkdir "$BATS_TEST_TMPDIR/outside"
  ln -s "$BATS_TEST_TMPDIR/outside" .shipit/coverage
  run --separate-stderr "$SHIPIT_BIN" init
  [ -z "$(find "$BATS_TEST_TMPDIR/outside" -type f)" ]
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: .shipit/coverage is a symbolic link: ShipIt writes no coverage map through a link" ]
}

@test "init moves a private setup with private maps to the team setup in a working copy beside a bare .git" {
  local repo proj
  repo=$(private_repo)
  proj="$BATS_TEST_TMPDIR/proj"
  mkdir "$proj"
  git clone -q --bare "$repo" "$proj/.git"
  git -C "$proj/.git" config user.name "ShipIt Test"
  git -C "$proj/.git" config user.email "test@example.invalid"
  git -C "$proj/.git" config commit.gpgsign false
  git -C "$proj/.git" worktree add -q "$proj/main" main
  cd "$proj/main"
  "$SHIPIT_BIN" init --private >/dev/null
  old_fold '"old one"'
  run --separate-stderr "$SHIPIT_BIN" init
  [ "$status" -eq 0 ]
  [[ $output == *"wrote .config/shipit.toml from the private setup (base main)"* ]]
  [ -f .config/shipit.toml ]
}

@test "check with a private setup runs the tests of the slice's private map, and refuses a change that commits a ShipIt file" {
  local map
  private_suite
  "$SHIPIT_BIN" start alpha >/dev/null
  cd .shipit/wt/demo/alpha
  map="$(git rev-parse --git-common-dir)/shipit/coverage/demo/alpha.toml"
  printf 'a\n' >a.txt
  git add a.txt
  git commit -q -m "a"
  put_alpha_map 'DW1 = ["one"]'
  run "$SHIPIT_BIN" check
  [ "$status" -eq 0 ]
  [[ $output == *"coverage demo/alpha: demo:DW1 ✓ (1 test)"* ]]
  put_alpha_map 'DW1 = ["gone"]'
  run "$SHIPIT_BIN" check
  [ "$status" -eq 1 ]
  [[ $output == *"demo:DW1: test not found: gone (.git/shipit/coverage/demo/alpha.toml); if it was renamed, write its new name there; if it was removed, name there the test that now proves this item"* ]]
  rm "$map"
  run "$SHIPIT_BIN" check
  [ "$status" -eq 1 ]
  [[ $output == *"this slice has no coverage map at .git/shipit/coverage/demo/alpha.toml: shipit start writes it; put one with shipit store put coverage-map"* ]]
  put_alpha_map 'DW1 = ["one"]'
  mkdir -p .shipit/coverage/demo
  cp "$map" .shipit/coverage/demo/alpha.toml
  git add -f .shipit/coverage/demo/alpha.toml
  git commit -q -m "the map"
  run "$SHIPIT_BIN" check
  [ "$status" -eq 1 ]
  [[ $output == *"with a private setup no ShipIt file goes into a commit, and this change has .shipit/coverage/demo/alpha.toml: take them out of the branch"* ]]
  git reset -q --hard HEAD~1
  [ -z "$(git log --format= --name-only main..HEAD -- .shipit)" ]
  printf 'b\n' >b.txt
  git add b.txt
  git commit -q -m "b"
  put_private_setup "gate.check=[\"$SHIPIT_BIN coverage -- bash fake-suite\", \"printf '# x\\\\n' >>$map\"]"
  run "$SHIPIT_BIN" check
  [ "$status" -eq 1 ]
  [[ $output == *"the private coverage map changed while the check ran: run shipit check again"* ]]
  run "$SHIPIT_BIN" verify
  [ "$status" -eq 1 ]
}

@test "check with a private setup refuses a ShipIt file in any commit of the slice, also one a later commit removes" {
  private_suite
  "$SHIPIT_BIN" start alpha >/dev/null
  cd .shipit/wt/demo/alpha
  mkdir -p .shipit/coverage/demo
  printf 'DW1 = ["one"]\n' >.shipit/coverage/demo/alpha.toml
  git add -f .shipit/coverage/demo/alpha.toml
  git commit -q -m "the map"
  git rm -q .shipit/coverage/demo/alpha.toml
  git commit -q -m "no map"
  printf 'a\n' >a.txt
  git add a.txt
  git commit -q -m "a"
  put_alpha_map 'DW1 = ["one"]'
  [ -n "$(git log --format= --name-only main..HEAD -- .shipit)" ]
  run "$SHIPIT_BIN" check
  [ "$status" -eq 1 ]
  [[ $output == *"with a private setup no ShipIt file goes into a commit, and this change has .shipit/coverage/demo/alpha.toml: take them out of the branch"* ]]
}

@test "a check receipt stops counting once the slice's private map changes, and a new check asks for new reviews" {
  local before
  private_suite
  "$SHIPIT_BIN" start alpha >/dev/null
  cd .shipit/wt/demo/alpha
  printf 'a\n' >a.txt
  git add a.txt
  git commit -q -m "a"
  put_alpha_map 'DW1 = ["one"]'
  check_here
  run --separate-stderr "$SHIPIT_BIN" receipt informed-review alpha --author sonnet:high --by opus:high --result approve
  [ "$status" -eq 0 ]
  st
  [[ $output == *"demo/alpha: ready to ship"* ]]
  put_alpha_map 'DW1 = ["one", "receipt: first"]'
  run --separate-stderr "$SHIPIT_BIN" verify
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: the private setup changed after this check: run shipit check" ]
  before=$(private_state && user_state)
  run --separate-stderr "$SHIPIT_BIN" receipt informed-review alpha --author sonnet:high --by opus:high --result approve
  [ "$status" -eq 1 ]
  [[ $stderr == *"the private setup changed after this check: run shipit check on slice/demo/alpha" ]]
  [ "$(private_state && user_state)" = "$before" ]
  st
  [[ $output == *"demo/alpha: made. Next: the private setup changed after this check: run shipit check on slice/demo/alpha."* ]]
  check_here
  run --separate-stderr "$SHIPIT_BIN" verify
  [ "$status" -eq 0 ]
  st
  [[ $output == *"demo/alpha: checked"* ]]
  [[ $output != *"demo/alpha: ready to ship"* ]]
  put_alpha_map 'DW1 = ["one"]'
  check_here
  st
  [[ $output == *"demo/alpha: ready to ship"* ]]
}

@test "a private slice runs from start to its pull request summary: the map stays in the git folder, no ShipIt file is in its change, and git status shows nothing new" {
  local top
  private_suite
  top=$(git rev-parse --show-toplevel)
  status_is_clean
  "$SHIPIT_BIN" start alpha >/dev/null
  status_is_clean
  cd .shipit/wt/demo/alpha
  "$SHIPIT_BIN" store show coverage-map --goal demo --slice alpha --copy >/dev/null
  printf 'DW1 = ["one"]\n' >.shipit/td/alpha/store/coverage-map.toml
  "$SHIPIT_BIN" store put coverage-map .shipit/td/alpha/store/coverage-map.toml --goal demo --slice alpha >/dev/null
  status_is_clean
  printf 'a\n' >a.txt
  git add a.txt
  git commit -q -m "a"
  status_is_clean
  put_private_setup gate.max_files=40
  status_is_clean
  check_here
  status_is_clean
  printf 'The change is fine.\n' >.shipit/td/alpha/informed-review.md
  run --separate-stderr "$SHIPIT_BIN" receipt informed-review alpha --author sonnet:high --by opus:high --result approve
  [ "$status" -eq 0 ]
  status_is_clean
  run --separate-stderr "$SHIPIT_BIN" receipt second-opinion alpha --author sonnet:high --by opus:high --result approve
  [ "$status" -eq 0 ]
  status_is_clean
  (cd "$top" && status_is_clean)
  [ -z "$(git diff --name-only main...slice/demo/alpha | grep '\.shipit')" ]
  st --summary alpha
  [ "$status" -eq 0 ]
  [[ $output == "### ShipIt: alpha is ready to ship, checked locally, not rechecked"* ]]
  [[ $output == *"Done-when (private coverage map):"* ]]
  [[ $output == *"- private setup changed during the slice: gate.max_files"* ]]
  [[ $output != *".git/shipit"* ]]
  [[ $output != *".shipit/coverage"* ]]
}
