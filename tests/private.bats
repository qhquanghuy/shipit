#!/usr/bin/env bats

bats_require_minimum_version 1.5.0
load helpers
load claude-helpers
load private-helpers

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

# init_refused <message> [<args>]: init --private exits 1 with the message and changes nothing.
init_refused() {
  local message=$1 before
  shift
  before=$(private_state)
  run --separate-stderr "$SHIPIT_BIN" init --private "$@"
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: $message" ]
  [ "$(private_state)" = "$before" ]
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

@test "init: without --private, plain init, --hook-only and --ci-job refuse a private setup and write nothing" {
  local repo
  repo=$(private_repo)
  cd "$repo"
  "$SHIPIT_BIN" init --private >/dev/null
  run --separate-stderr "$SHIPIT_BIN" init
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: this project's setup is private, and shipit init without --private cannot change it yet" ]
  run --separate-stderr "$SHIPIT_BIN" init --hook-only
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: this project's setup is private, and shipit init without --private cannot change it yet" ]
  run --separate-stderr "$SHIPIT_BIN" init --ci-job
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: this project's setup is private, and a private setup is never rechecked in CI: init --ci-job writes nothing" ]
  status_is_clean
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
