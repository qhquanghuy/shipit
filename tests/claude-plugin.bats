#!/usr/bin/env bats

bats_require_minimum_version 1.5.0
load helpers
load claude-helpers
load private-helpers

# The repository root is the plugin root.
PLUGIN=$SHIPIT_SRC

# plugin_copy: a copy of the launcher, the build script and the hooks, as a folder of the sources
# with no build; its path is in $COPY.
plugin_copy() {
  COPY=$(mktemp -d "$BATS_TEST_TMPDIR/plugin.XXXXXX")
  COPY=$(cd -P "$COPY" && pwd)
  mkdir -p "$COPY/bin" "$COPY/scripts" "$COPY/hooks"
  cp "$PLUGIN/bin/shipit" "$COPY/bin/shipit"
  cp "$PLUGIN/scripts/shipit-build" "$COPY/scripts/shipit-build"
  cp "$PLUGIN/hooks/hooks.json" "$COPY/hooks/hooks.json"
}

# stub_nix: a nix on a new PATH folder ($STUBS) that records its arguments in $STUBS/calls and
# makes the build the --out-link names.
stub_nix() {
  STUBS=$(mktemp -d "$BATS_TEST_TMPDIR/stubs.XXXXXX")
  cat >"$STUBS/nix" <<STUB
#!/bin/sh
printf '%s\n' "\$*" >>"$STUBS/calls"
while [ \$# -gt 0 ]; do
  if [ "\$1" = --out-link ]; then
    mkdir -p "\$2/bin"
    printf '#!/bin/sh\n' >"\$2/bin/shipit"
    chmod +x "\$2/bin/shipit"
  fi
  shift
done
STUB
  chmod +x "$STUBS/nix"
}

# fake_uname <os> <arch>: a uname in $STUBS, a PATH folder made at the first call.
fake_uname() {
  STUBS=${STUBS:-$(mktemp -d "$BATS_TEST_TMPDIR/stubs.XXXXXX")}
  printf '#!/bin/sh\ncase $1 in -s) echo %s ;; -m) echo %s ;; esac\n' "$1" "$2" >"$STUBS/uname"
  chmod +x "$STUBS/uname"
}

@test "the manifests parse and hold their fields" {
  jq -e '.name == "shipit" and .license == "MIT" and (.keywords | length > 0) and (.author.name | length > 0) and (.description | length > 0)' \
    "$PLUGIN/.claude-plugin/plugin.json"
  jq -e '.name == "shipit" and (.owner.name | length > 0) and (.description | length > 0) and (.plugins | length == 1) and .plugins[0].name == "shipit" and .plugins[0].source == {source: "url", url: "https://github.com/qhquanghuy/shipit.git", ref: "plugin"}' \
    "$PLUGIN/.claude-plugin/marketplace.json"
  # With a version, Claude Code would not take a new commit as an update.
  run ! grep -q '"version"' "$PLUGIN/.claude-plugin/plugin.json" "$PLUGIN/.claude-plugin/marketplace.json"
}

@test "the plugin texts name no removed gate" {
  jq -e '[.description] | map(ascii_downcase | test("install|shipping|ships") | not) | all' "$PLUGIN/.claude-plugin/plugin.json"
  jq -e '[.description, .plugins[].description] | map(ascii_downcase | test("install|shipping|ships") | not) | all' "$PLUGIN/.claude-plugin/marketplace.json"
}

@test "every hook is in exec form and runs the launcher" {
  [ -x "$PLUGIN/bin/shipit" ]
  jq -e '[.hooks[][].hooks[].command] | unique == ["${CLAUDE_PLUGIN_ROOT}/bin/shipit"]' "$PLUGIN/hooks/hooks.json"
  jq -e '[.hooks[][].hooks[] | .type == "command" and (.args | type == "array") and (.timeout > 0)] | all' "$PLUGIN/hooks/hooks.json"
  # A start that cannot be judged is refused; a message that cannot be judged is sent.
  jq -e '[.hooks.PreToolUse[] | .matcher as $on | .hooks[] | [$on, .onFailure, .timeout]] == [["Agent|Task", "block", 120], ["SendMessage", "continue", 10]]' "$PLUGIN/hooks/hooks.json"
  jq -e '[.hooks | to_entries[] | select(.key != "PreToolUse") | .value[].hooks[] | .onFailure == "continue"] | all' "$PLUGIN/hooks/hooks.json"
  # The ledger is cleared at startup and at resume, so the count hook must be run for both.
  jq -e '.hooks.SessionStart | map(select(.hooks[0].args[0] == "claude-agent-count")) | .[0].matcher == "startup|resume"' "$PLUGIN/hooks/hooks.json"
}

@test "every hook command is known to the binary" {
  local arg folder
  folder=$(mktemp -d "$BATS_TEST_TMPDIR/scratch.XXXXXX")
  cd "$folder"
  while IFS= read -r arg; do
    run --separate-stderr "$SHIPIT_BIN" "$arg" <<<"{}"
    [[ $stderr != *"unknown command"* ]]
    if [[ $arg == claude-worktree-create ]]; then
      # It must give a path or fail: an event with no folder is a usage error.
      [ "$status" -eq 2 ]
      [[ $stderr == *"usage: shipit claude-worktree-create (the hook input is read from stdin)"* ]]
    else
      [ "$status" -eq 0 ]
      [ -z "$output" ]
    fi
  done < <(jq -r '.hooks[][].hooks[] | select(.command | endswith("/bin/shipit")) | .args[0]' "$PLUGIN/hooks/hooks.json" | sort -u)
  [ "$(jq -r '.hooks[][].hooks[] | select(.command | endswith("/bin/shipit")) | .args[0]' "$PLUGIN/hooks/hooks.json" | sort -u | wc -l)" -eq 4 ]
}

@test "the gates and the agent count refuse an argument with their usage" {
  local name
  for name in claude-agent-gate claude-message-gate claude-agent-count; do
    run --separate-stderr "$SHIPIT_BIN" "$name" extra <<<"{}"
    [ "$status" -eq 2 ]
    [[ $stderr == *"usage: shipit $name (the hook input is read from stdin)"* ]]
    [ -z "$output" ]
  done
}

@test "the install gate is no command: shipit help does not list it and shipit refuses it as unknown" {
  run "$SHIPIT_BIN" help
  [ "$status" -eq 0 ]
  [[ $output != *claude-install-gate* ]]
  run --separate-stderr "$SHIPIT_BIN" claude-install-gate <<<"{}"
  [ "$status" -eq 2 ]
  [[ $stderr == *"unknown command 'claude-install-gate'; run 'shipit help' to list the commands"* ]]
}

@test "one call through the launcher reaches the built tool" {
  plugin_copy
  mkdir -p "$COPY/target/plugin/shipit/bin"
  ln -s "$SHIPIT_BIN" "$COPY/target/plugin/shipit/bin/shipit"
  local repo
  repo=$(shipit_repo)
  run --separate-stderr bash -c 'cd "$1" && CLAUDE_PROJECT_DIR="$2" exec "$3" claude-agent-gate <<<"not json"' \
    _ "$BATS_TEST_TMPDIR" "$repo" "$COPY/bin/shipit"
  [ "$status" -eq 0 ]
  [ "$(decision)" = deny ]
}

@test "launcher without a build: the agent gate of a ShipIt project blocks, the rest allow" {
  plugin_copy
  local repo plain hook
  repo=$(shipit_repo)
  plain="$BATS_TEST_TMPDIR/plain"
  git init -q "$plain"
  for hook in claude-agent-gate; do
    run --separate-stderr bash -c 'cd "$1" && CLAUDE_PROJECT_DIR="$2" exec "$3" "$4" <<<"{}"' \
      _ "$BATS_TEST_TMPDIR" "$repo" "$COPY/bin/shipit" "$hook"
    [ "$status" -eq 2 ]
    [ -z "$output" ]
    [[ $stderr == "ShipIt: the shipit tool is not built for this plugin yet ($COPY/target/plugin/shipit/bin/shipit). Run: '$COPY/scripts/shipit-build'" ]]
  done
  for hook in claude-agent-count claude-message-gate; do
    run --separate-stderr bash -c 'cd "$1" && CLAUDE_PROJECT_DIR="$2" exec "$3" "$4" <<<"{}"' \
      _ "$BATS_TEST_TMPDIR" "$repo" "$COPY/bin/shipit" "$hook"
    [ "$status" -eq 0 ]
    [ -z "$output$stderr" ]
  done
  for hook in claude-agent-gate claude-agent-count claude-message-gate; do
    run --separate-stderr bash -c 'cd "$1" && CLAUDE_PROJECT_DIR="$2" exec "$3" "$4" <<<"{}"' \
      _ "$BATS_TEST_TMPDIR" "$plain" "$COPY/bin/shipit" "$hook"
    [ "$status" -eq 0 ]
    [ -z "$output$stderr" ]
  done
  run --separate-stderr bash -c 'cd "$1" && unset CLAUDE_PROJECT_DIR && exec "$2" claude-agent-gate <<<"{}"' \
    _ "$repo" "$COPY/bin/shipit"
  [ "$status" -eq 2 ]
  run --separate-stderr "$COPY/bin/shipit" check
  [ "$status" -eq 2 ]
  [[ $stderr == "ShipIt: the shipit tool is not built for this plugin yet"* ]]
}

# counted_as_project <bare> <built> <folder>: "<launcher> <tool>", each yes or no, for whether the
# launcher of the copy without a build and the one with the build count the folder as a ShipIt
# project: the agent gate blocks (exit 2) or denies input it cannot read.
counted_as_project() {
  local launcher=no tool=no
  run --separate-stderr bash -c 'cd "$1" && CLAUDE_PROJECT_DIR="$2" exec "$3" claude-agent-gate <<<"{}"' \
    _ "$BATS_TEST_TMPDIR" "$3" "$1/bin/shipit"
  [ "$status" -eq 2 ] && launcher=yes
  run --separate-stderr bash -c 'cd "$1" && CLAUDE_PROJECT_DIR="$2" exec "$3" claude-agent-gate <<<"not json"' \
    _ "$BATS_TEST_TMPDIR" "$3" "$2/bin/shipit"
  [ "$(decision)" = deny ] && tool=yes
  printf '%s %s\n' "$launcher" "$tool"
}

@test "launcher without a build and the built tool agree on which folders are ShipIt projects, a private setup included" {
  local bare built plain head default store private linked both i
  plugin_copy
  bare=$COPY
  plugin_copy
  built=$COPY
  mkdir -p "$built/target/plugin/shipit/bin"
  ln -s "$SHIPIT_BIN" "$built/target/plugin/shipit/bin/shipit"
  plain=$(private_repo)
  head=$(shipit_repo)
  default=$(make_repo)
  git -C "$default" checkout -q --orphan other
  git -C "$default" rm -rqf .
  git -C "$default" commit -q --allow-empty -m "no setup here"
  store=$(private_repo)
  mkdir "$store/.git/shipit"
  private=$(private_repo)
  (cd "$private" && private_setup "$(cat "$FIXTURE")")
  linked="$BATS_TEST_TMPDIR/linked"
  git -C "$private" worktree add -q "$linked" -b linked
  both=$(make_repo)
  (cd "$both" && private_setup "$(cat "$FIXTURE")")
  local folders=("$plain" "$head" "$default" "$store" "$private" "$linked" "$both")
  local wanted=(no yes yes yes yes yes yes)
  for i in "${!folders[@]}"; do
    [ "$(counted_as_project "$bare" "$built" "${folders[$i]}")" = "${wanted[$i]} ${wanted[$i]}" ] || {
      echo "${folders[$i]}: $(counted_as_project "$bare" "$built" "${folders[$i]}")"
      return 1
    }
  done
}

@test "launcher with ready binaries: each system runs its own" {
  plugin_copy
  local os arch system
  while read -r os arch system; do
    mkdir -p "$COPY/libexec/$system"
    printf '#!/bin/sh\necho "%s $*"\n' "$system" >"$COPY/libexec/$system/shipit"
    chmod +x "$COPY/libexec/$system/shipit"
    fake_uname "$os" "$arch"
    run --separate-stderr env PATH="$STUBS:$PATH" "$COPY/bin/shipit" status --all
    [ "$output$stderr" = "$system status --all" ]
  done <<'SYSTEMS'
Linux x86_64 linux-x86_64
Linux aarch64 linux-aarch64
Darwin arm64 darwin-arm64
Darwin x86_64 darwin-x86_64
SYSTEMS
}

@test "launcher with ready binaries but none for the system: the message names the system" {
  plugin_copy
  mkdir -p "$COPY/libexec/linux-x86_64"
  local repo
  repo=$(shipit_repo)
  fake_uname FreeBSD amd64
  run --separate-stderr bash -c 'cd "$1" && CLAUDE_PROJECT_DIR="$1" PATH="$2:$PATH" exec "$3" claude-agent-gate <<<"{}"' \
    _ "$repo" "$STUBS" "$COPY/bin/shipit"
  [ "$status" -eq 2 ]
  [ -z "$output" ]
  [ "$stderr" = "ShipIt: this plugin has no shipit for FreeBSD amd64" ]
}

# session_start <cwd> <source> <PATH>: the count hook on the start of a session, through the launcher of $COPY.
session_start() {
  # shellcheck disable=SC2016 # the script is for the inner bash, which expands it
  run --separate-stderr bash -c 'PATH=$1 exec "$2" claude-agent-count <<<"$3"' _ "$3" "$COPY/bin/shipit" \
    "$(jq -cn --arg cwd "$1" --arg source "$2" '{hook_event_name: "SessionStart", session_id: "s1", cwd: $cwd, source: $source}')"
  [ "$status" -eq 0 ]
  [ -z "$stderr" ]
}

@test "a session start in a ShipIt project names a shipit on the PATH that is not the plugin's" {
  export CLAUDE_PLUGIN_DATA="$BATS_TEST_TMPDIR/data"
  plugin_copy
  mkdir -p "$COPY/libexec/linux-x86_64"
  cp "$SHIPIT_BIN" "$COPY/libexec/linux-x86_64/shipit"
  fake_uname Linux x86_64
  local tool tools=$STUBS other=$BATS_TEST_TMPDIR/other plugin=$BATS_TEST_TMPDIR/outer plain=$BATS_TEST_TMPDIR/plain repo source
  # A PATH of its own: the machine that runs the tests may have a shipit.
  for tool in bash dirname readlink git; do
    ln -s "$(command -v "$tool")" "$tools/$tool"
  done
  mkdir -p "$other" "$plugin/bin" "$plugin/.claude-plugin"
  printf '#!/bin/sh\n' >"$other/shipit"
  chmod +x "$other/shipit"
  cp "$other/shipit" "$plugin/bin/shipit"
  printf '{}\n' >"$plugin/.claude-plugin/plugin.json"
  repo=$(shipit_repo)
  git init -q "$plain"
  for source in startup resume; do
    session_start "$repo" "$source" "$other:$tools"
    [ "$(jq -r .systemMessage <<<"$output")" = "ShipIt: Claude's commands use $other/shipit in place of the plugin's own shipit. Remove it, so that the commands and the plugin are one version" ]
  done
  session_start "$repo" compact "$other:$tools"
  [ -z "$output" ]
  session_start "$plain" startup "$other:$tools"
  [ -z "$output" ]
  session_start "$repo" startup "$tools"
  [ -z "$output" ]
  # The bin folder of a plugin is on the PATH of a session that another session started.
  session_start "$repo" startup "$plugin/bin:$tools"
  [ -z "$output" ]
  # A checkout runs its own build: the developer has the tool on the PATH on purpose. A copy, not a
  # link: the plugin's workflow tests a binary that is in a libexec folder.
  rm -r "$COPY/libexec"
  mkdir -p "$COPY/target/plugin/shipit/bin"
  cp "$SHIPIT_BIN" "$COPY/target/plugin/shipit/bin/shipit"
  session_start "$repo" startup "$other:$tools"
  [ -z "$output" ]
}

@test "launcher with a binary that cannot start: the agent gate of a ShipIt project blocks" {
  plugin_copy
  mkdir -p "$COPY/libexec/linux-x86_64"
  printf '\177ELF\000\000' >"$COPY/libexec/linux-x86_64/shipit"
  chmod +x "$COPY/libexec/linux-x86_64/shipit"
  fake_uname Linux x86_64
  local repo
  repo=$(shipit_repo)
  run --separate-stderr bash -c 'cd "$1" && CLAUDE_PROJECT_DIR="$1" PATH="$2:$PATH" exec "$3" claude-agent-gate <<<"{}"' \
    _ "$repo" "$STUBS" "$COPY/bin/shipit"
  [ "$status" -eq 2 ]
  [ -z "$output" ]
  [[ $stderr == *"ShipIt: this plugin has no shipit for Linux x86_64" ]]
}

@test "launcher in a checkout: a change since the build is told, and the tool still runs" {
  plugin_copy
  stub_nix
  git init -q "$COPY"
  git -C "$COPY" add -A
  git -C "$COPY" -c user.name=t -c user.email=t@example.invalid -c commit.gpgsign=false commit -q -m base
  PATH="$STUBS:$PATH" "$COPY/scripts/shipit-build"
  # A git hook of another repository sets GIT_DIR: the checkout is still compared with itself.
  local other
  other=$(make_repo)
  run --separate-stderr env GIT_DIR="$other/.git" "$COPY/bin/shipit" status
  [ "$status" -eq 0 ]
  [ -z "$output$stderr" ]
  printf '# edit\n' >>"$COPY/scripts/shipit-build"
  run --separate-stderr env PATH="$STUBS:$PATH" "$COPY/bin/shipit" status
  [ "$status" -eq 0 ]
  [ -z "$output" ]
  [ "$stderr" = "ShipIt: $COPY changed since its shipit tool was built. Run: '$COPY/scripts/shipit-build'" ]
  [ "$(wc -l <"$STUBS/calls")" -eq 1 ]
}

@test "the assembled plugin runs with only git and bash, and holds every file its texts and hooks name" {
  local binaries system tools tool tree file link command total=0
  binaries=$(mktemp -d "$BATS_TEST_TMPDIR/binaries.XXXXXX")
  for system in linux-x86_64 linux-aarch64; do
    mkdir "$binaries/$system"
    cp "$SHIPIT_BIN" "$binaries/$system/shipit"
  done
  # The files come from HEAD, not from the working copy: commit a change before this test can see it.
  tree=$BATS_TEST_TMPDIR/tree
  "$PLUGIN/scripts/shipit-plugin" "$tree" "$binaries"
  [ "$(cat "$tree/libexec/commit")" = "$(git -C "$PLUGIN" rev-parse HEAD)" ]

  tools=$(mktemp -d "$BATS_TEST_TMPDIR/tools.XXXXXX")
  for tool in bash dirname readlink uname git; do
    ln -s "$(command -v "$tool")" "$tools/$tool"
  done
  run --separate-stderr env PATH="$tools" "$tree/bin/shipit" --version
  [ "$status" -eq 0 ]
  [ "$output" = "$("$SHIPIT_BIN" --version)" ]

  while IFS= read -r command; do
    [ -x "$tree/${command#'${CLAUDE_PLUGIN_ROOT}/'}" ]
  done < <(jq -r '.hooks[][].hooks[].command' "$tree/hooks/hooks.json" | sort -u)
  while IFS=: read -r file link; do
    total=$((total + 1))
    [ -e "$tree/${file%/*}/${link%.}" ] || { echo "$file: not in the plugin: $link"; return 1; }
  done < <(cd "$tree" && grep -roE '(\.\./)+[A-Za-z0-9_./-]*' skills agents)
  [ "$total" -gt 0 ]

  # A system without its binary: no plugin.
  rm "$binaries/linux-aarch64/shipit"
  run "$PLUGIN/scripts/shipit-plugin" "$BATS_TEST_TMPDIR/incomplete" "$binaries"
  [ "$status" -ne 0 ]
  [ ! -e "$BATS_TEST_TMPDIR/incomplete" ]
}

@test "launcher without a build: the worktree hook makes the default worktree" {
  plugin_copy
  local repo event
  repo=$(shipit_repo)
  event=$(jq -cn --arg cwd "$repo" '{hook_event_name: "WorktreeCreate", cwd: $cwd, name: "agent-a1"}')
  # shellcheck disable=SC2016 # the script is for the inner bash, which expands it
  run --separate-stderr bash -c 'cd "$1" && exec "$2" claude-worktree-create <<<"$3"' _ "$repo" "$COPY/bin/shipit" "$event"
  [ "$status" -eq 0 ]
  [ "$output" = "$repo/.claude/worktrees/agent-a1" ]
  [ "$(git -C "$output" branch --show-current)" = worktree-agent-a1 ]
  # No name: nothing printed, as every other hook without a build; a name that is not plain is refused.
  # shellcheck disable=SC2016
  run --separate-stderr bash -c 'cd "$1" && exec "$2" claude-worktree-create <<<"$3"' _ "$repo" "$COPY/bin/shipit" "{\"cwd\":\"$repo\"}"
  [ "$status" -eq 0 ]
  [ -z "$output$stderr" ]
  event=$(jq -cn --arg cwd "$repo" '{hook_event_name: "WorktreeCreate", cwd: $cwd, name: "../x"}')
  # shellcheck disable=SC2016
  run --separate-stderr bash -c 'cd "$1" && exec "$2" claude-worktree-create <<<"$3"' _ "$repo" "$COPY/bin/shipit" "$event"
  [ "$status" -ne 0 ]
  [ -z "$output" ]
  [ ! -e "$repo/.claude/x" ]
}

# build: scripts/shipit-build of $COPY with the nix of $STUBS.
build() {
  run --separate-stderr env PATH="$STUBS:$PATH" "$COPY/scripts/shipit-build"
}

@test "shipit-build of a folder with no commit builds each time" {
  plugin_copy
  stub_nix
  build
  [ "$status" -eq 0 ]
  [ "$(cat "$STUBS/calls")" = "build $COPY#default --out-link $COPY/target/plugin/shipit" ]
  [ -x "$COPY/target/plugin/shipit/bin/shipit" ]
  git init -q "$COPY"
  build
  [ "$status" -eq 0 ]
  [ "$(wc -l <"$STUBS/calls")" -eq 2 ]
}

@test "shipit-build of a committed checkout builds again only when the tracked source changed" {
  plugin_copy
  stub_nix
  git init -q "$COPY"
  git -C "$COPY" add -A
  git -C "$COPY" -c user.name=t -c user.email=t@example.invalid -c commit.gpgsign=false commit -q -m base
  build
  build
  [ "$status" -eq 0 ]
  [ "$(wc -l <"$STUBS/calls")" -eq 1 ]
  printf 'new\n' >"$COPY/untracked"
  build
  [ "$(wc -l <"$STUBS/calls")" -eq 1 ]
  printf '# edit\n' >>"$COPY/scripts/shipit-build"
  # A build that failed is not the build of the new source: its status is nix's, and the next run builds.
  mv "$STUBS/nix" "$STUBS/good"
  printf '#!/bin/sh\necho broken >&2\nexit 3\n' >"$STUBS/nix"
  chmod +x "$STUBS/nix"
  build
  [ "$status" -eq 3 ]
  [ "$stderr" = broken ]
  mv "$STUBS/good" "$STUBS/nix"
  build
  build
  [ "$status" -eq 0 ]
  [ "$(wc -l <"$STUBS/calls")" -eq 2 ]
}

@test "the nine agents are named by their files, and the gated ones are in the hook code" {
  local names
  names=$(cd "$PLUGIN/agents" && printf '%s\n' *.md | sed 's/\.md$//' | LC_ALL=C sort | tr '\n' ' ')
  [ "$names" = "maker model-scout plan-reviewer planner reader scout slice tester work-reviewer " ]
  grep -q '"shipit:work-reviewer"' "$PLUGIN/src/pure/claude_hook.rs"
  grep -q '"shipit:tester"' "$PLUGIN/src/pure/claude_hook.rs"
  local n
  for n in $names; do
    grep -q "\"shipit:$n\"" "$PLUGIN/src/pure/claude_hook.rs"
  done
  run ! grep -q 'const .*"shipit:\(plan-reviewer\|planner\|reader\|scout\|model-scout\|slice\)"' "$PLUGIN/src/pure/claude_hook.rs"
}

@test "an agent file holds a description, no model and no effort, and only the slice agent may start agents" {
  local file name
  for file in "$PLUGIN"/agents/*.md; do
    [ "$(sed -n 1p "$file")" = "---" ]
    grep -q '^description: .' "$file"
    run ! grep -qE '^(model|effort|name):' "$file"
    name=$(basename "$file" .md)
    if [ "$name" = slice ]; then
      run ! grep -q '^tools:' "$file"
    else
      grep -q '^tools: ' "$file"
      run ! grep -q '^tools:.*Agent' "$file"
    fi
  done
  grep -q '^tools: Read, Grep, Glob, Bash, Write$' "$PLUGIN/agents/plan-reviewer.md"
  grep -q '^tools: Read, Grep, Glob, Bash$' "$PLUGIN/agents/reader.md"
  grep -q '^tools: Read, Grep, Glob, Bash, Write$' "$PLUGIN/agents/scout.md"
  grep -q '^tools: Read, Grep, Glob, Bash, Write, Edit$' "$PLUGIN/agents/work-reviewer.md"
  grep -q '^tools: Read, Grep, Glob, Bash, WebSearch, WebFetch$' "$PLUGIN/agents/model-scout.md"
  grep -q '^tools: Read, Grep, Glob, Bash, Write, Edit$' "$PLUGIN/agents/maker.md"
  grep -q '^tools: Read, Grep, Glob, Bash, Write, Edit$' "$PLUGIN/agents/planner.md"
  grep -q '^tools: Read, Grep, Glob, Bash, Write, Edit$' "$PLUGIN/agents/tester.md"
  grep -qx 'skills:' "$PLUGIN/agents/tester.md"
  grep -qx '  - shipit:shipit-test-drive' "$PLUGIN/agents/tester.md"
  grep -qF 'if its text is not in your context, say so and stop' "$PLUGIN/agents/tester.md"
  [ "$(sed -n '/^skills:$/,/^---$/p' "$PLUGIN/agents/slice.md" | grep '^  - ' | tr -d '\n')" = '  - shipit:shipit-slice  - shipit:shipit-review' ]
  grep -qF 'if its text is not in your context, say so and stop' "$PLUGIN/agents/slice.md"
}

@test "the agent files pass the lint" {
  local repo
  repo=$(make_repo)
  mkdir -p "$repo/agents" "$repo/harness" "$repo/docs"
  cp "$PLUGIN"/agents/*.md "$repo/agents/"
  cp "$PLUGIN/harness/claude-code.txt" "$repo/harness/"
  cp "$PLUGIN/docs/vocab.md" "$repo/docs/"
  git -C "$repo" add -A
  git -C "$repo" commit -q -m "agents"
  cd "$repo"
  run_shipit lint
  [ "$status" -eq 0 ]
  [[ $output == "lint: "*" files clean" ]]
}

@test "plugin: the model scout reads the setup's models" {
  grep -q "order of models and each role's models" "$PLUGIN/agents/model-scout.md"
  run ! grep -q 'tiers' "$PLUGIN/agents/model-scout.md"
}

@test "the harness list matches files, and lists every file of the plugin" {
  local glob file listed
  while IFS= read -r glob; do
    [[ -z $glob || $glob == '#'* ]] && continue
    # shellcheck disable=SC2086
    compgen -G "$PLUGIN/$glob" >/dev/null
  done <"$PLUGIN/harness/claude-code.txt"
  while IFS= read -r file; do
    listed=no
    while IFS= read -r glob; do
      [[ -z $glob || $glob == '#'* ]] && continue
      # shellcheck disable=SC2053
      [[ $file == $glob ]] && listed=yes
    done <"$PLUGIN/harness/claude-code.txt"
    [ "$listed" = yes ] || { echo "not listed: $file"; return 1; }
  done < <(cd "$PLUGIN" && find .claude-plugin hooks agents bin scripts src/commands -type f \( -path 'src/commands/*' -name 'claude_*.rs' -o -not -path 'src/commands/*' \) | sed 's|^\./||' | sort)
}

# Every warning of `claude plugin validate` that is accepted. The versions of Claude Code word the one about bin/ in two
# ways, and only the newer ones print the one about the icon.
ACCEPTED_WARNINGS='^(version: No version specified|root: CLAUDE\.md at the plugin root is not loaded|bin: claude\.ai refuses a plugin with files in its bin/ folder|Claude Code loads plugins with files in bin/, but claude\.ai refuses them|\.claude-plugin/plugin\.json icon: No icon)'

# warnings <validate output>: its warnings, one for each line; what it lists as provided or advised is none.
warnings() {
  awk '/^(Validating |⚠ Found )/ { on = 1 } /^(Provides:|About these checks:|ℹ Advice)/ { on = 0 } on && sub(/^ *❯ /, "")' <<<"$1"
}

@test "validate prints only the accepted warnings" {
  command -v claude >/dev/null || skip "claude is not on the PATH"
  run claude plugin validate "$PLUGIN"
  [ "$status" -eq 0 ]
  [[ $output == *"Validation passed with warnings"* ]]
  [[ $output != *"✘ Found"*"problems"*"Validating"* ]]
  grep -q 'agents: shipit:work-reviewer' <<<"$output"
  local found
  found=$(warnings "$output")
  run ! grep -vE "$ACCEPTED_WARNINGS" <<<"$found"
  [ "$(grep -c 'version: No version specified' <<<"$found")" -eq 1 ]
  [ "$(grep -c '^root: CLAUDE.md' <<<"$found")" -eq 1 ]
  [ "$(grep -c 'claude.ai refuses' <<<"$found")" -eq 1 ]
  # A warning that is not on the list is found.
  found=$(warnings $'⚠ Found 1 warning:\n\n  ❯ agents/x.md: No description\n\nProvides:\n\n  ❯ bin: shipit')
  [ "$(grep -vE "$ACCEPTED_WARNINGS" <<<"$found")" = 'agents/x.md: No description' ]
}

# hook_table [hooks file]: the PreToolUse table, one line: each matcher with the gates it runs.
hook_table() {
  jq -c '[.hooks.PreToolUse[] | [.matcher, [.hooks[].args[0]]]]' "${1:-$PLUGIN/hooks/hooks.json}"
}

# post_tool_use_ok <hooks file>: PostToolUse runs only the agent count, on Agent|Task, and never blocks.
post_tool_use_ok() {
  jq -e '.hooks.PostToolUse == [{matcher: "Agent|Task", hooks: [{type: "command", command: "${CLAUDE_PLUGIN_ROOT}/bin/shipit", args: ["claude-agent-count"], timeout: 10, onFailure: "continue"}]}]' "$1"
}

@test "the hook table holds only the agent gate and the message gate before a tool runs, and no hook on an event that can refuse" {
  local hooks=$PLUGIN/hooks/hooks.json broken=$BATS_TEST_TMPDIR/hooks.json
  [ "$(hook_table)" = '[["Agent|Task",["claude-agent-gate"]],["SendMessage",["claude-message-gate"]]]' ]
  # No matcher of any event names Bash or Monitor.
  jq -e '[.hooks[][] | (.matcher // "") | test("Bash|Monitor") | not] | all' "$hooks"
  jq '.hooks.PostToolUseFailure[0].matcher = "Agent|Task|Bash"' "$hooks" >"$broken"
  run jq -e '[.hooks[][] | (.matcher // "") | test("Bash|Monitor") | not] | all' "$broken"
  [ "$status" -ne 0 ]
  # No other event: PermissionRequest and UserPromptSubmit can refuse or block, and have no hook; PostToolUse
  # runs only the agent count, on Agent|Task, and never blocks.
  [ "$(jq -c '.hooks | keys' "$hooks")" = '["PostToolUse","PostToolUseFailure","PreToolUse","SessionStart","Stop","SubagentStart","SubagentStop","WorktreeCreate"]' ]
  # WorktreeCreate decides no tool and refuses nothing; a failure fails only the start it could not place.
  jq -e '.hooks.WorktreeCreate == [{hooks: [{type: "command", command: "${CLAUDE_PLUGIN_ROOT}/bin/shipit", args: ["claude-worktree-create"], timeout: 120, onFailure: "continue"}]}]' "$hooks"
  post_tool_use_ok "$hooks"
  jq '.hooks.PostToolUse[0].hooks[0].args = ["claude-form-gate"]' "$hooks" >"$broken"
  run post_tool_use_ok "$broken"
  [ "$status" -ne 0 ]
  jq '.hooks.PostToolUse[0].hooks[0].onFailure = "block"' "$hooks" >"$broken"
  run post_tool_use_ok "$broken"
  [ "$status" -ne 0 ]
  # Stop and SubagentStop can block too: there only the agent count runs, and it never blocks.
  jq -e '[.hooks.Stop[], .hooks.SubagentStop[] | .hooks[] | .args[0] == "claude-agent-count" and .onFailure == "continue"] | all' "$hooks"
  # A gate added with no matcher runs on every tool: the table shows it.
  jq '.hooks.PreToolUse += [{hooks: [{type: "command", command: "x", args: ["claude-form-gate"], timeout: 10, onFailure: "block"}]}]' "$hooks" >"$broken"
  [ "$(hook_table "$broken")" != '[["Agent|Task",["claude-agent-gate"]],["SendMessage",["claude-message-gate"]]]' ]
  jq '.hooks.PermissionRequest = [{hooks: [{type: "command", command: "x", args: ["claude-form-gate"], timeout: 10, onFailure: "block"}]}]' "$hooks" >"$broken"
  [ "$(jq -c '.hooks | keys' "$broken")" != '["PostToolUse","PostToolUseFailure","PreToolUse","SessionStart","Stop","SubagentStart","SubagentStop","WorktreeCreate"]' ]
}

@test "the install gate and the machine notes are gone: no source file and no text names them" {
  cd "$SHIPIT_SRC"
  local f
  for f in src/pure/shell_words.rs src/pure/install_gate.rs src/pure/machine_notes.rs src/commands/claude_install_gate.rs src/edge/terminal.rs tests/claude-install-gate.bats docs/machine-notes.md; do
    [ ! -e "$f" ]
  done
  # docs/upgrade.md may name them for the people who still have the files.
  run grep -rniE --exclude=upgrade.md 'install gate|install-gate|machine notes|machine-notes|shell_words|machine\.md' README.md docs skills agents bin hooks .claude-plugin src
  [ "$status" -eq 1 ]
  [ -z "$output" ]
}
