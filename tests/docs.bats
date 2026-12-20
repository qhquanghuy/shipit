#!/usr/bin/env bats

bats_require_minimum_version 1.5.0
load helpers

# This test reads README.md, every file in docs/ and every skill of skills/ and checks that what they
# name exists in the code. A new doc or skill is covered without editing this file.
#
# Checked, in every one of those files (docs/goal.md included):
#   - each --flag is in the usage or summary of a command that `shipit help` lists, or is one of the git, nix and cargo flags
#     listed below;
#   - each backticked setup key path (such as `gate.max_files`) is in the output of `shipit setup`;
#   - each SHIPIT_ variable is in src/ or in tests/helpers.bash.
# Checked, in every file except docs/goal.md (which names planned commands and is approved text):
#   - each `shipit <word>` is a command `shipit help <word>` knows;
#   - each backticked `shipit: …` message, read across line breaks, has every piece between its
#     <placeholders> somewhere in the source of src/ (tests and comments included).
# Not checked: what a doc says a command does, exit codes, which commands need no setup (all of
# these come from `shipit help <command>`, which cannot drift), messages without the `shipit: `
# prefix, receipt fields, store paths and default values.

# Flags of git, gh, nix, cargo and claude (--allowed reads the start of --allowedTools; --add-dir) that the docs mention; any other flag must be one of shipit's.
EXTERNAL_FLAGS=(--all-targets --branch --check --command --ignore-submodules --print-build-logs --release --pager --pre --short --template --numstat --separate-git-dir --stat --target-directory --body-file --allowed --add-dir --shortstat --title --git-common-dir --name-status --comments --detach --format --git-dir --work-tree --settings --permission-mode --admin --no-index --head --force --ff-only --override-input)

# files_in <root>: README.md, every file in docs/ and every skill under <root>.
files_in() {
  local file
  for file in "$1"/README.md "$1"/docs/*.md "$1"/skills/*/SKILL.md; do
    [[ -f $file ]] && printf '%s\n' "$file"
  done
  return 0
}

# source_text: the Rust source with each line continued by a backslash joined to the next, so a
# message split over lines reads as one.
source_text() {
  cat "$SHIPIT_SRC"/src/main.rs "$SHIPIT_SRC"/src/*/*.rs |
    sed -e ':a' -e '/\\$/N; s/\\\n *//; ta'
}

# setup_paths: the key paths of a setup as `shipit setup` prints it, arrays flattened.
setup_paths() {
  local repo
  repo=$(make_repo)
  (cd "$repo" && "$SHIPIT_BIN" setup 2>/dev/null) |
    jq -r '[paths | map(select(type == "string")) | join(".")] | unique[]'
}

# check_docs <root>: print one line for each thing a doc names that the code does not have;
# status 1 if there is any.
check_docs() {
  local root=$1 files others word name flag path var message piece full_help src paths bad=0
  files=$(files_in "$root")
  [[ -n $files ]] || { echo "no docs under $root"; return 1; }
  others=$(grep -v '/docs/goal\.md$' <<<"$files" || true)
  full_help=$(for name in $("$SHIPIT_BIN" help | awk '/^commands:$/ { on = 1; next } /^$/ { on = 0 } on && /^  [a-z]/ { print $1 }'); do "$SHIPIT_BIN" help "$name" | head -n 2; done)
  src=$(source_text)
  # agents.tiers and agents.effort_cap are keys of the 0.1.0 shape; docs/upgrade.md and
  # docs/setup.md name them to say they are refused.
  paths=$(setup_paths; printf '%s\n' agents.tiers agents.effort_cap)

  # shellcheck disable=SC2086
  for word in $(grep -ohE 'shipit [a-z][a-z-]*' $others | cut -d' ' -f2 | sort -u); do
    [[ $word == help ]] && continue
    "$SHIPIT_BIN" help "$word" >/dev/null 2>&1 || { echo "command: shipit $word"; bad=1; }
  done

  # shellcheck disable=SC2086
  for flag in $(grep -ohE -- '--[a-z][a-z-]*' $files | sort -u); do
    [[ " ${EXTERNAL_FLAGS[*]} " == *" $flag "* ]] && continue
    [[ $flag == --help || $flag == --version ]] && continue
    grep -qF -- "$flag" <<<"$full_help" || { echo "flag: $flag"; bad=1; }
  done

  # shellcheck disable=SC2086
  for path in $(grep -ohE '`(version|gate|agents|packs|owner)(\.[a-z_]+)*`' $files | tr -d '`' | sort -u); do
    [[ $path == version || $path =~ ^(gate|agents|packs|owner)$ ]] && continue
    grep -qxF -- "$path" <<<"$paths" || { echo "setup key: $path"; bad=1; }
  done

  # shellcheck disable=SC2086
  for var in $(grep -ohE 'SHIPIT_[A-Z_]+' $files | sort -u); do
    grep -qF -- "$var" <<<"$src" ||
      grep -qF -- "$var" "$SHIPIT_SRC/tests/helpers.bash" || { echo "variable: $var"; bad=1; }
  done

  # A message is checked piece by piece: what stays between its <placeholders> must be in the
  # source (the doc names the setup file where the code has the label of the ref). The docs are
  # joined into one line first, so a message broken over two lines is read whole.
  # shellcheck disable=SC2086
  while IFS= read -r message; do
    [[ -n $message ]] || continue
    message=${message#\`shipit: }
    message=${message%\`}
    message=${message//.config\/shipit.toml/<path>}
    while IFS= read -r piece; do
      [[ -z $piece ]] && continue
      grep -qF -- "$piece" <<<"$src" || { echo "message: $piece"; bad=1; }
    done < <(sed -E 's/<[^>]*>/\n/g' <<<"$message")
  done < <(cat $others | tr '\n' ' ' | grep -ohE '`shipit: [^`]*`' | sed -E 's/  +/ /g')

  return "$bad"
}

# copy_docs <root>: a copy of README.md, docs/ and skills/ to break.
copy_docs() {
  mkdir -p "$1/docs"
  cp "$SHIPIT_SRC/README.md" "$1/README.md"
  cp "$SHIPIT_SRC"/docs/*.md "$1/docs/"
  if [[ -d $SHIPIT_SRC/skills ]]; then cp -r "$SHIPIT_SRC/skills" "$1/skills"; fi
}

@test "everything the reference docs name exists in the code" {
  run check_docs "$SHIPIT_SRC"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
}

@test "the example in docs/setup.md is a valid setup" {
  local repo
  repo=$(make_repo)
  cd "$repo"
  awk '/^```toml$/ { on = 1; next } /^```$/ { on = 0 } on' "$SHIPIT_SRC/docs/setup.md" >example.toml
  [ -s example.toml ]
  write_setup "$(cat example.toml)"
  run_shipit setup
  [ "$status" -eq 0 ]
}

@test "a renamed flag in a doc is found" {
  copy_docs "$BATS_TEST_TMPDIR/docs"
  sed -i 's/--base/--root/g' "$BATS_TEST_TMPDIR/docs/README.md"
  run check_docs "$BATS_TEST_TMPDIR/docs"
  [ "$status" -eq 1 ]
  [[ $output == *"flag: --root"* ]]
}

@test "a command that does not exist in a doc is found" {
  copy_docs "$BATS_TEST_TMPDIR/docs"
  sed -i 's/shipit verify/shipit verifyy/' "$BATS_TEST_TMPDIR/docs/README.md"
  run check_docs "$BATS_TEST_TMPDIR/docs"
  [ "$status" -eq 1 ]
  [[ $output == *"command: shipit verifyy"* ]]
}

@test "a renamed setup key in a doc is found" {
  copy_docs "$BATS_TEST_TMPDIR/docs"
  sed -i 's/`gate\.max_files`/`gate.max_file`/' "$BATS_TEST_TMPDIR/docs/docs/setup.md"
  run check_docs "$BATS_TEST_TMPDIR/docs"
  [ "$status" -eq 1 ]
  [[ $output == *"setup key: gate.max_file"* ]]
}

@test "a renamed environment variable in a doc is found" {
  copy_docs "$BATS_TEST_TMPDIR/docs"
  sed -i 's/SHIPIT_CHECK/SHIPIT_CHEK/' "$BATS_TEST_TMPDIR/docs/docs/setup.md"
  run check_docs "$BATS_TEST_TMPDIR/docs"
  [ "$status" -eq 1 ]
  [[ $output == *"variable: SHIPIT_CHEK"* ]]
}

@test "a quoted message that the code does not print is found" {
  copy_docs "$BATS_TEST_TMPDIR/docs"
  sed -i 's/the owner approves it by merging/the owner approves it by squashing/' "$BATS_TEST_TMPDIR/docs/README.md"
  run check_docs "$BATS_TEST_TMPDIR/docs"
  [ "$status" -eq 1 ]
  [[ $output == *"message: "*"squashing"* ]]
}

@test "a message broken over two lines of a doc is read whole" {
  copy_docs "$BATS_TEST_TMPDIR/docs"
  sed -i 's/^setup change: the owner approves/setup changed: the owner approves/' "$BATS_TEST_TMPDIR/docs/docs/setup.md"
  run check_docs "$BATS_TEST_TMPDIR/docs"
  [ "$status" -eq 1 ]
  [[ $output == *"message: "* ]]
}

@test "a doc added later is checked without editing the test" {
  copy_docs "$BATS_TEST_TMPDIR/docs"
  printf 'Run `shipit check --nope` and see `gate.nothing`.\n' >"$BATS_TEST_TMPDIR/docs/docs/later.md"
  run check_docs "$BATS_TEST_TMPDIR/docs"
  [ "$status" -eq 1 ]
  [[ $output == *"flag: --nope"* ]]
  [[ $output == *"setup key: gate.nothing"* ]]
}

@test "docs/goal.md is checked for keys, flags and variables, but may name planned commands" {
  copy_docs "$BATS_TEST_TMPDIR/docs"
  printf 'The `shipit complete` command, planned, with `gate.max_files`.\n' >>"$BATS_TEST_TMPDIR/docs/docs/goal.md"
  run check_docs "$BATS_TEST_TMPDIR/docs"
  [ "$status" -eq 0 ]
  printf 'Also `gate.max_file` and --no-such-flag and SHIPIT_NOTHING.\n' >>"$BATS_TEST_TMPDIR/docs/docs/goal.md"
  run check_docs "$BATS_TEST_TMPDIR/docs"
  [ "$status" -eq 1 ]
  [[ $output == *"setup key: gate.max_file"* ]]
  [[ $output == *"flag: --no-such-flag"* ]]
  [[ $output == *"variable: SHIPIT_NOTHING"* ]]
}

@test "a command that does not exist in a skill is found" {
  copy_docs "$BATS_TEST_TMPDIR/docs"
  mkdir -p "$BATS_TEST_TMPDIR/docs/skills/x"
  printf -- '---\nname: x\n---\nRun `shipit verifyy` now.\n' >"$BATS_TEST_TMPDIR/docs/skills/x/SKILL.md"
  run check_docs "$BATS_TEST_TMPDIR/docs"
  [ "$status" -eq 1 ]
  [[ $output == *"command: shipit verifyy"* ]]
}

# permission_part <file>: the lines under "### Permissions the skills need", up to the next heading.
permission_part() {
  awk '/^### Permissions the skills need$/ { on = 1; next } /^##/ { on = 0 } on' "$1"
}

# check_headless_list <file>: prints a line and fails when the permission part does not put the list
# in the adoption pull request and say the folder is trusted once, or tells anyone to pass --settings.
check_headless_list() {
  local part bad=0
  part=$(permission_part "$1")
  [[ $part == *'adoption pull request'* ]] || { echo "${1##*/}: the permission part does not put the list in the adoption pull request"; bad=1; }
  [[ $part == *'Trust the folder once in an interactive session'* ]] || { echo "${1##*/}: the permission part does not say: Trust the folder once in an interactive session"; bad=1; }
  [[ $part != *'--settings'* ]] || { echo "${1##*/}: the permission part holds --settings"; bad=1; }
  return "$bad"
}

@test "docs: the permission part says how a headless run gets the list" {
  local file
  for file in README.md docs/claude-code.md; do
    run check_headless_list "$SHIPIT_SRC/$file"
    [ "$output" = "" ]
    [ "$status" -eq 0 ]
  done
  copy_docs "$BATS_TEST_TMPDIR/docs"
  for file in README.md docs/claude-code.md; do
    grep -v '^\*\*Trust and headless runs\.\*\*' "$SHIPIT_SRC/$file" >"$BATS_TEST_TMPDIR/docs/$file"
    run check_headless_list "$BATS_TEST_TMPDIR/docs/$file"
    [ "$status" -eq 1 ]
    [[ $output == *"Trust the folder once in an interactive session"* ]]
  done
}

@test "docs: adoption is one pull request, its permission list written by init" {
  local part step
  part=$(awk '/^## Adopt ShipIt in a project$/ { on = 1; next } /^## / { on = 0 } on' "$SHIPIT_SRC/README.md")
  step=$(grep -m1 '^1\. ' <<<"$part")
  [[ $step == *'shipit init'* ]]
  [[ $part == *'one pull request'* ]]
  [[ $part == *'.claude/settings.json'* ]]
  [[ $part == *'adopt/shipit'* ]]
  [[ $part == *'git push -u origin adopt/shipit'* ]]
  [[ $part == *'trusted'* ]]
  [[ $part != *'Pull request 2'* ]]
  [[ $part != *'three small pull requests'* ]]
  step=$(grep -m1 '\.claude/settings\.json' "$SHIPIT_SRC/docs/guide.md")
  [[ $step == *'merge'* ]]
  [[ $step == *'shipit init'* ]]
}

# user_settings_mentions <root>: the lines of the docs, skills and roles that name the user's own
# Claude Code settings files (as ~, $HOME or ${HOME}); fails when there is one.
user_settings_mentions() {
  ! grep -rnE '(~|\$HOME|\$\{HOME\})/\.claude/settings(\.local)?\.json' "$1/README.md" "$1/docs" "$1/skills" "$1/agents"
}

@test "docs: nobody is told to edit the user settings file" {
  local form
  run user_settings_mentions "$SHIPIT_SRC"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  copy_docs "$BATS_TEST_TMPDIR/docs"
  cp -r "$SHIPIT_SRC/agents" "$BATS_TEST_TMPDIR/docs/agents"
  for form in '~/.claude/settings.json' '$HOME/.claude/settings.local.json' '${HOME}/.claude/settings.json'; do
    cp "$SHIPIT_SRC/docs/guide.md" "$BATS_TEST_TMPDIR/docs/docs/guide.md"
    printf 'Add the list to %s.\n' "$form" >>"$BATS_TEST_TMPDIR/docs/docs/guide.md"
    run user_settings_mentions "$BATS_TEST_TMPDIR/docs"
    [ "$status" -eq 1 ]
    [[ $output == *"guide.md"* ]]
  done
}

# check_newcomer_list <file>: prints a line and fails when the permission part lacks a right a
# newcomer needs, or holds a rule that is too broad.
check_newcomer_list() {
  local part need bad=0
  part=$(permission_part "$1")
  for need in 'acceptEdits' '"Bash(git switch -c *)"' '"Bash(git checkout -b *)"' '"Bash(mkdir -p .shipit/td/*)"' '"Bash(mkdir -p .shipit/drive/*)"' '"Bash(.shipit/drive/*)"' '.shipit/td/' '.shipit/drive/' '"Bash(git switch main)"' '"Bash(git merge --ff-only origin/main)"' '"Bash(./greet.sh *)"' '"Bash(git push -u origin adopt/*)"' '"Bash(git switch --detach *)"' 'and `main` with your base branch'; do
    [[ $part == *"$need"* ]] || { echo "${1##*/}: the permission part lacks $need"; bad=1; }
  done
  for need in '"Edit(//tmp' '"Bash(*)"' '"Edit(*)"' 'mktemp' '"Bash(git merge *)"' '"Bash(git switch *)"' '"Bash(git restore' '"Bash(git checkout *)"' '"Bash(./*)"'; do
    [[ $part != *"$need"* ]] || { echo "${1##*/}: the permission part holds $need"; bad=1; }
  done
  return "$bad"
}

@test "docs: the permission list is what a newcomer needs, and no broader" {
  local file
  for file in README.md docs/claude-code.md; do
    run check_newcomer_list "$SHIPIT_SRC/$file"
    [ "$output" = "" ]
    [ "$status" -eq 0 ]
  done
  copy_docs "$BATS_TEST_TMPDIR/docs"
  sed -i 's/acceptEdits/acceptNothing/g' "$BATS_TEST_TMPDIR/docs/README.md"
  run check_newcomer_list "$BATS_TEST_TMPDIR/docs/README.md"
  [ "$status" -eq 1 ]
  [[ $output == *"lacks acceptEdits"* ]]
  sed -i 's|"Bash(shipit \*)",|"Bash(shipit *)", "Bash(*)",|' "$BATS_TEST_TMPDIR/docs/docs/claude-code.md"
  run check_newcomer_list "$BATS_TEST_TMPDIR/docs/docs/claude-code.md"
  [ "$status" -eq 1 ]
  [[ $output == *'holds "Bash(*)"'* ]]
  copy_docs "$BATS_TEST_TMPDIR/docs2"
  sed -i 's|"Bash(.shipit/drive/\*)",||' "$BATS_TEST_TMPDIR/docs2/README.md"
  run check_newcomer_list "$BATS_TEST_TMPDIR/docs2/README.md"
  [ "$status" -eq 1 ]
  [[ $output == *'lacks "Bash(.shipit/drive/*)"'* ]]
  copy_docs "$BATS_TEST_TMPDIR/docs3"
  sed -i 's|"Bash(git merge --ff-only origin/main)",||' "$BATS_TEST_TMPDIR/docs3/README.md"
  run check_newcomer_list "$BATS_TEST_TMPDIR/docs3/README.md"
  [ "$status" -eq 1 ]
  [[ $output == *'lacks "Bash(git merge --ff-only origin/main)"'* ]]
  copy_docs "$BATS_TEST_TMPDIR/docs4"
  sed -i 's|"Bash(shipit \*)",|"Bash(shipit *)", "Bash(git merge *)",|' "$BATS_TEST_TMPDIR/docs4/docs/claude-code.md"
  run check_newcomer_list "$BATS_TEST_TMPDIR/docs4/docs/claude-code.md"
  [ "$status" -eq 1 ]
  [[ $output == *'holds "Bash(git merge *)"'* ]]
}

# check_decisions <file>: prints one line for each thing the decisions file lacks or must not hold, and returns 1 if there is any.
check_decisions() {
  local out
  [[ -f $1 ]] || { echo "${1##*/}: missing"; return 1; }
  out=$(awk -v name="${1##*/}" '
    function flush() {
      if (!open) return
      if (!bold) print name ":" start ": no bold sentence"
      else {
        if (!why) print name ":" start ": no why"
        if (!ruled) print name ":" start ": no Ruled out or Replaced line"
      }
      open = 0
    }
    /^```/ { fence = !fence; next }
    fence { next }
    /[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]|(^|[^A-Za-z0-9])(Q|F|DW)[0-9]+([^A-Za-z0-9]|$)|(^|[^A-Za-z0-9.])v[0-9]+(-[0-9]+)?([^A-Za-z0-9.]|\.([^0-9]|$)|$)/ {
      print name ":" NR ": a date, a goal name or an id"
    }
    /^#/ { flush(); next }
    /^([*+]|[0-9]+\.) / { flush(); entries++; print name ":" NR ": an entry starts with \"- \""; next }
    /^- / {
      flush(); entries++; open = 1; start = NR; bold = 0; why = 0; ruled = 0; sub_seen = 0
      if ($0 ~ /^- \*\*.+\*\*/) {
        bold = 1
        rest = substr($0, 5)
        rest = substr(rest, index(rest, "**") + 2)
        sub(/^ *\(lead.s call\)/, "", rest)
        if (rest ~ /[^ ]/) why = 1
      }
      next
    }
    open && /^  - / { sub_seen = 1; if ($0 ~ /^  - (Ruled out|Replaced): *[^ ]/) ruled = 1; next }
    open && !sub_seen && /^  [^ ]/ { why = 1 }
    END { flush(); if (!entries) print name ": no entry" }
  ' "$1")
  [[ -z $out ]] || { echo "$out"; return 1; }
}

@test "docs: docs/decisions.md exists and each entry has what, why and what it ruled out" {
  local file=$BATS_TEST_TMPDIR/decisions.md
  refuses() {
    printf '%s' "$2" >"$file"
    run check_decisions "$file"
    [ "$status" -eq 1 ]
    [ "$output" = "$1" ]
  }
  run check_decisions "$SHIPIT_SRC/docs/decisions.md"
  echo "$output"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  refuses 'decisions.md:1: no why' $'- **Rank is by model only.** (lead\'s call)\n  - Ruled out: tiers with stand-ins.\n'
  refuses 'decisions.md:1: no Ruled out or Replaced line' $'- **Rank is by model only.** (lead\'s call)\n  Effort is a choice for the run.\n'
  refuses 'decisions.md:1: no why' $'- **Rank is by model only.**\n  - Ruled out: tiers with stand-ins. A stand-in\n    hid which model ran.\n'
  refuses 'decisions.md:1: no bold sentence' $'- Rank is by model only. Effort is a choice for the run.\n  - Ruled out: tiers with stand-ins.\n'
  refuses 'decisions.md:1: no Ruled out or Replaced line' $'- **Rank is by model only.**\n  Effort is a choice for the run.\n  - Ruled out:\n'
  refuses 'decisions.md:1: an entry starts with "- "' $'* **Rank is by model only.**\n  Effort is a choice for the run.\n  - Ruled out: tiers with stand-ins.\n'
  refuses 'decisions.md:2: a date, a goal name or an id' $'- **Rank is by model only.**\n  The owner said so on 2026-11-24.\n  - Ruled out: tiers with stand-ins.\n'
  refuses 'decisions.md:3: a date, a goal name or an id' $'- **Rank is by model only.**\n  Effort is a choice for the run.\n  - Ruled out: tiers with stand-ins (Q3, F2).\n'
  refuses 'decisions.md:1: a date, a goal name or an id' $'- **Rank is by model only, since v0-2.**\n  Effort is a choice for the run.\n  - Ruled out: tiers with stand-ins.\n'
  refuses 'decisions.md:2: a date, a goal name or an id' $'- **Rank is by model only.**\n  It was different in v1.\n  - Ruled out: tiers with stand-ins.\n'
  refuses 'decisions.md:1: a date, a goal name or an id' $'## 2026-11-24\n\n- **Rank is by model only.**\n  Effort is a choice for the run.\n  - Ruled out: tiers with stand-ins.\n'
  refuses $'decisions.md:4: an entry starts with "- "\ndecisions.md:5: an entry starts with "- "' $'- **Rank is by model only.**\n  Effort is a choice for the run.\n  - Ruled out: tiers with stand-ins.\n+ **Effort is free.**\n1. **Tiers are gone.**\n'
  refuses 'decisions.md: no entry' $'# Decisions\n\nWhy ShipIt is the way it is.\n'
  rm "$file"
  run check_decisions "$file"
  [ "$status" -eq 1 ]
  [ "$output" = "decisions.md: missing" ]
}

# check_records <root>: one line for each owed record missing from decisions.md and vocab.md.
check_records() {
  local root=$1 decisions=$1/docs/decisions.md out=""
  local bold
  bold=$(grep '^- \*\*' "$decisions")
  { grep -F 'agent gate' <<<"$bold" | grep -qF 'worktree'; } || out+=$'decisions.md: no entry on where the agent gate starts an agent\n'
  grep -qF '.shipit/drive/' <<<"$bold" || out+=$'decisions.md: no entry on the test-drive folder\n'
  if ! grep -qF 'one form' <<<"$bold"; then
    out+=$'decisions.md: no entry on one form per command\n'
  elif grep -q '^- Asks:' "$root/docs/claude-code.md"; then
    grep -F 'one form' <<<"$bold" | grep -qF 'link hash' || out+=$'decisions.md: the one-form entry does not name the command that still asks\n'
  fi
  grep -q '^| scratch worktree |' "$root/docs/vocab.md" || out+=$'vocab.md: no row for scratch worktree\n'
  [[ -z $out ]] || { printf '%s' "$out"; return 1; }
}

@test "docs: the owed records are in the decisions file and the vocabulary" {
  run check_records "$SHIPIT_SRC"
  echo "$output"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  copy_docs "$BATS_TEST_TMPDIR/r1"
  sed -i '/^| scratch worktree |/d' "$BATS_TEST_TMPDIR/r1/docs/vocab.md"
  run check_records "$BATS_TEST_TMPDIR/r1"
  [ "$status" -eq 1 ]
  [ "$output" = "vocab.md: no row for scratch worktree" ]
  copy_docs "$BATS_TEST_TMPDIR/r2"
  sed -i 's|\.shipit/drive/|.shipit/x/|g' "$BATS_TEST_TMPDIR/r2/docs/decisions.md"
  run check_records "$BATS_TEST_TMPDIR/r2"
  [ "$status" -eq 1 ]
  [ "$output" = "decisions.md: no entry on the test-drive folder" ]
  copy_docs "$BATS_TEST_TMPDIR/r3"
  sed -i 's/agent gate/hook/g' "$BATS_TEST_TMPDIR/r3/docs/decisions.md"
  run check_records "$BATS_TEST_TMPDIR/r3"
  [ "$status" -eq 1 ]
  [ "$output" = "decisions.md: no entry on where the agent gate starts an agent" ]
  copy_docs "$BATS_TEST_TMPDIR/r4"
  sed -i '/^- \*\*/s/one form/a form/' "$BATS_TEST_TMPDIR/r4/docs/decisions.md"
  printf '  The one form is kept.\n' >>"$BATS_TEST_TMPDIR/r4/docs/decisions.md"
  run check_records "$BATS_TEST_TMPDIR/r4"
  [ "$status" -eq 1 ]
  [ "$output" = "decisions.md: no entry on one form per command" ]
  copy_docs "$BATS_TEST_TMPDIR/r6"
  sed -i '/^- \*\*/s/link hash/hash/g' "$BATS_TEST_TMPDIR/r6/docs/decisions.md"
  run check_records "$BATS_TEST_TMPDIR/r6"
  [ "$status" -eq 1 ]
  [ "$output" = "decisions.md: the one-form entry does not name the command that still asks" ]
  copy_docs "$BATS_TEST_TMPDIR/r5"
  sed -i '/^- \*\*The agent gate decides/s/worktree/folder/g' "$BATS_TEST_TMPDIR/r5/docs/decisions.md"
  run check_records "$BATS_TEST_TMPDIR/r5"
  [ "$status" -eq 1 ]
  [ "$output" = "decisions.md: no entry on where the agent gate starts an agent" ]
}

# sandbox_promises <root>: a doc line that names a sandbox with a version or a promise word, and the write gap if unnamed.
# A line is a whole paragraph: a true sentence on a sandbox must not hold a version or a promise word.
sandbox_promises() {
  local root=$1 f n out=""
  local words='(^|[^[:alnum:]_])(left to ShipIt|will come|comes|coming|planned|later|future|will be|next release)([^[:alnum:]_]|$)'
  for f in "$root"/README.md "$root"/docs/*.md "$root"/skills/*/SKILL.md "$root"/agents/*.md; do
    [[ -f $f ]] || continue
    while IFS=: read -r n _; do
      out+="${f#"$root"/}:$n: a sandbox with a version or a promise word"$'\n'
    done < <(grep -niE sandbox "$f" | grep -E -i "[0-9]+\.[0-9]+\.[0-9]+|$words")
  done
  grep -qF 'a started agent can still write outside its worktree' "$root/docs/claude-code.md" ||
    out+=$'claude-code.md: the gap "a started agent can still write outside its worktree" is not named\n'
  [[ -z $out ]] || { printf '%s' "$out"; return 1; }
}

@test "docs: no doc says a sandbox comes, and the write gap stays named" {
  run sandbox_promises "$SHIPIT_SRC"
  echo "$output"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  copy_docs "$BATS_TEST_TMPDIR/s1"
  printf 'The OS Sandbox: ShipIt 0.4.0.\n' >>"$BATS_TEST_TMPDIR/s1/docs/guide.md"
  run sandbox_promises "$BATS_TEST_TMPDIR/s1"
  [ "$status" -eq 1 ]
  [[ $output == *"docs/guide.md:"* ]]
  [[ $output == *"a sandbox with a version or a promise word"* ]]
  copy_docs "$BATS_TEST_TMPDIR/s2"
  printf 'An OS sandbox Comes.\n' >>"$BATS_TEST_TMPDIR/s2/docs/guide.md"
  run sandbox_promises "$BATS_TEST_TMPDIR/s2"
  [ "$status" -eq 1 ]
  [[ $output == *"docs/guide.md:"* ]]
  [[ $output == *"a sandbox with a version or a promise word"* ]]
  local word
  for word in planned later future 'will be' 'next release'; do
    copy_docs "$BATS_TEST_TMPDIR/w"
    printf 'An OS sandbox is %s.\n' "$word" >>"$BATS_TEST_TMPDIR/w/docs/guide.md"
    run sandbox_promises "$BATS_TEST_TMPDIR/w"
    [ "$status" -eq 1 ]
    [[ $output == *"docs/guide.md:"* ]]
    rm -rf "$BATS_TEST_TMPDIR/w"
  done
  copy_docs "$BATS_TEST_TMPDIR/s3"
  sed -i 's/a started agent can still write outside its worktree/a started agent is held/' "$BATS_TEST_TMPDIR/s3/docs/claude-code.md"
  run sandbox_promises "$BATS_TEST_TMPDIR/s3"
  [ "$status" -eq 1 ]
  [ "$output" = 'claude-code.md: the gap "a started agent can still write outside its worktree" is not named' ]
}

@test "the version docs/upgrade.md says --version prints is the binary's" {
  run_shipit --version
  [ "$status" -eq 0 ]
  grep -qF "\`shipit --version\` prints \`$output\`" "$SHIPIT_SRC/docs/upgrade.md"
}

@test "docs: the router sends a goal of one slice with no build plan to shipit-roadmap first" {
  local line
  line=$(grep -E '^4\. ' "$SHIPIT_SRC/skills/shipit/SKILL.md")
  [[ $line == *'one slice, no roadmap'* && $line == *'shipit-roadmap'* ]]
}

# check_no_lead_ruling <root>: one line for each place that says the lead rules past the fix-round
# limit, and one when the fix rounds used up outcome of shipit-slice does not name no-wait.
check_no_lead_ruling() {
  local root=$1 file n bad=0
  for file in $(files_in "$root") "$root"/data/packs/*/*.md "$root"/src/*/*.rs; do
    [[ -f $file ]] || continue
    while IFS=: read -r n _; do
      echo "${file#"$root"/}:$n: says the lead rules"
      bad=1
    done < <(grep -niE 'the lead (rules|decides)' "$file")
  done
  grep -F -- '- **fix rounds used up**:' "$root/skills/shipit-slice/SKILL.md" | grep -qF 'no-wait' || {
    echo 'shipit-slice: fix rounds used up does not name no-wait'
    bad=1
  }
  return "$bad"
}

@test "docs: no skill or doc says the lead rules" {
  run check_no_lead_ruling "$SHIPIT_SRC"
  echo "$output"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  copy_docs "$BATS_TEST_TMPDIR/l1"
  printf 'Past the limit The Lead Decides.\n' >>"$BATS_TEST_TMPDIR/l1/docs/guide.md"
  run check_no_lead_ruling "$BATS_TEST_TMPDIR/l1"
  [ "$status" -eq 1 ]
  [[ $output == "docs/guide.md:"*"says the lead rules" ]]
  copy_docs "$BATS_TEST_TMPDIR/l2"
  sed -i '/^- \*\*fix rounds used up\*\*:/s/no-wait/note/g' "$BATS_TEST_TMPDIR/l2/skills/shipit-slice/SKILL.md"
  run check_no_lead_ruling "$BATS_TEST_TMPDIR/l2"
  [ "$status" -eq 1 ]
  [ "$output" = "shipit-slice: fix rounds used up does not name no-wait" ]
}

# The order of proof, word for word in the reviewer's role file, the three review forms and docs/formats.md.
REVIEWER_ORDER="try a test of your own, then the project's program with an input of your own, then a search, before a trace"

# reviewer_texts <root>: one line for each reviewer text that lacks the order of proof or names a small script; status 1 if any.
reviewer_texts() {
  local root=$1 file bad=0
  for file in agents/work-reviewer.md data/templates/informed-review.md data/templates/second-opinion.md data/templates/review.md docs/formats.md; do
    grep -qF -- "$REVIEWER_ORDER" "$root/$file" || { echo "$file: does not give the order of proof"; bad=1; }
    ! grep -qF -- "small script" "$root/$file" || { echo "$file: names a small script"; bad=1; }
  done
  return "$bad"
}

@test "docs: the reviewer's role and the review forms give one order of proof and never a small script" {
  local copy=$BATS_TEST_TMPDIR/rt file
  run reviewer_texts "$SHIPIT_SRC"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  mkdir -p "$copy/agents" "$copy/data/templates" "$copy/docs"
  for file in agents/work-reviewer.md data/templates/informed-review.md data/templates/second-opinion.md data/templates/review.md docs/formats.md; do
    cp "$SHIPIT_SRC/$file" "$copy/$file"
  done
  sed -i 's/then a search, before a trace/then a trace/' "$copy/data/templates/second-opinion.md"
  printf 'Try a small script.\n' >>"$copy/agents/work-reviewer.md"
  run reviewer_texts "$copy"
  [ "$status" -eq 1 ]
  [[ $output == *"data/templates/second-opinion.md: does not give the order of proof"* ]]
  [[ $output == *"agents/work-reviewer.md: names a small script"* ]]
}

# owner_pushes_mentions <root>: each line of the shipped text and the source that says the owner pushes; fails when there is one or a path is missing.
# The one line dropped is init's own test that bans the phrase, so a moved test fails here and is never skipped.
owner_pushes_mentions() {
  local root=$1 path bad=0 hits
  for path in README.md docs skills agents data src; do
    [[ -e $root/$path ]] || { echo "$path: missing"; bad=1; }
  done
  hits=$(grep -rniF 'owner pushes' "$root/README.md" "$root/docs" "$root/skills" "$root/agents" "$root/data" "$root/src" | grep -vF 'for banned in') || true
  if [[ -n $hits ]]; then echo "$hits"; bad=1; fi
  return "$bad"
}

@test "docs: no text says the owner pushes" {
  local copy=$BATS_TEST_TMPDIR/op
  run owner_pushes_mentions "$SHIPIT_SRC"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  copy_docs "$copy"
  cp -r "$SHIPIT_SRC/agents" "$copy/agents"
  cp -r "$SHIPIT_SRC/data" "$copy/data"
  cp -r "$SHIPIT_SRC/src" "$copy/src"
  printf 'The owner pushes the branch.\n' >>"$copy/docs/guide.md"
  run owner_pushes_mentions "$copy"
  [ "$status" -eq 1 ]
  [[ $output == *"guide.md"* ]]
  cp "$SHIPIT_SRC/docs/guide.md" "$copy/docs/guide.md"
  printf '// the owner pushes\n' >>"$copy/src/pure/state.rs"
  run owner_pushes_mentions "$copy"
  [ "$status" -eq 1 ]
  [[ $output == *"state.rs"* ]]
  rm -r "$copy/data"
  run owner_pushes_mentions "$copy"
  [ "$status" -eq 1 ]
}
