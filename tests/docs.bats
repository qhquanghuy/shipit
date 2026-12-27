#!/usr/bin/env bats

bats_require_minimum_version 1.5.0
load helpers

# This test reads README.md, every file in docs/ and every skill of skills/ and checks, by structure, that
# what they name exists. A new doc or skill is covered without editing this file. It pins no sentence.
#
# Checked, in every one of those files:
#   - each `shipit <word>` is a command `shipit help <word>` knows;
#   - each --flag is in the usage or summary of a command that `shipit help` lists, or is one of the git, nix and cargo flags
#     listed below;
#   - each backticked setup key path (such as `gate.max_files`) is in the output of `shipit setup`;
#   - each SHIPIT_ variable is in src/ or in tests/helpers.bash;
#   - each backticked `shipit: …` message and each backticked setup message (`.agents.order: …`), read across line
#     breaks, has every piece between its <placeholders> somewhere in the source of src/ (tests and comments included);
#   - each relative link resolves to a file, and each #anchor to a heading of that file;
#   - each "docs/<file>.md, <Heading>" reference (in the docs, the skills and the messages of src/) names a heading or
#     a bold label of that file.
# Not checked: what a doc says a command does, exit codes, which commands need no setup (all of
# these come from `shipit help <command>`, which cannot drift), messages without the `shipit: `
# prefix, receipt fields, store paths and default values.

# Flags of git, gh, nix, cargo and claude (--allowed reads the start of --allowedTools; --add-dir) that the docs mention; any other flag must be one of shipit's.
EXTERNAL_FLAGS=(--all-targets --branch --check --command --ignore-submodules --print-build-logs --release --pager --pre --short --template --numstat --separate-git-dir --stat --target-directory --body-file --allowed --add-dir --shortstat --title --git-common-dir --name-status --comments --detach --format --git-dir --work-tree --settings --permission-mode --admin --no-index --head --force --ff-only --override-input --repo --plugin-dir --marketplace --continue --abort)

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

# slug <heading>: the anchor GitHub gives a heading.
slug() {
  tr 'A-Z' 'a-z' <<<"$1" | sed -E 's/[^a-z0-9 _-]//g; s/ /-/g'
}

# headings <file>: the heading of each `#` line outside code fences.
headings() {
  awk '/^```/ { fence = !fence; next } !fence && /^#+ / { sub(/^#+ +/, ""); print }' "$1"
}

# labels <file>: the headings, and the bold labels that start a paragraph (`**Known gaps.**`).
labels() {
  headings "$1"
  grep -oE '^\*\*[^*]+\*\*' "$1" | sed -E 's/^\*\*//; s/\*\*$//; s/\.$//' || true
}

# check_links <root> <files>: one line for each relative link whose file or #anchor is not there; status 1 if any.
check_links() {
  local root=$1 file dir target path anchor dest slugs bad=0
  shift
  for file in "$@"; do
    dir=${file%/*}
    while IFS= read -r target; do
      [[ $target == *://* || $target == mailto:* ]] && continue
      path=${target%%#*}
      anchor=
      [[ $target == *'#'* ]] && anchor=${target#*#}
      dest=$file
      if [[ -n $path ]]; then
        dest=$dir/$path
        [[ -e $dest ]] || { echo "link: ${file#"$root"/}: $target"; bad=1; continue; }
      fi
      [[ -n $anchor && $dest == *.md ]] || continue
      # Read whole before grep -q stops early: a writer cut off by the closed pipe prints an error
      # where SIGPIPE is ignored (the Nix build sandbox).
      slugs=$(headings "$dest" | while IFS= read -r h; do slug "$h"; done)
      grep -qxF -- "$anchor" <<<"$slugs" ||
        { echo "anchor: ${file#"$root"/}: $target"; bad=1; }
    done < <(grep -oE '\]\([^) ]+\)' "$file" | sed -E 's/^\]\(//; s/\)$//')
  done
  return "$bad"
}

# check_sections <root> <files>: one line for each "docs/<file>.md, <Heading>" reference whose file has no such heading or label.
check_sections() {
  local root=$1 ref path heading found bad=0
  shift
  while IFS= read -r ref; do
    path=${ref%%,*}
    path=${path%\`}
    heading=${ref#*, }
    [[ -f $root/$path ]] || { echo "section: $ref: no file $path"; bad=1; continue; }
    found=$(labels "$root/$path")
    grep -qxF -- "$heading" <<<"$found" || { echo "section: $ref"; bad=1; }
  done < <(cat "$@" "$root"/src/*/*.rs "$root"/src/main.rs |
    grep -ohE '(README\.md|docs/[a-z-]+\.md)`?, [A-Z][A-Za-z ]*[A-Za-z]' | sort -u)
  return "$bad"
}

# check_docs <root>: print one line for each thing a doc names that the code does not have;
# status 1 if there is any.
check_docs() {
  local root=$1 files current word name flag path var message piece full_help src paths bad=0
  files=$(files_in "$root")
  [[ -n $files ]] || { echo "no docs under $root"; return 1; }
  full_help=$(for name in $("$SHIPIT_BIN" help | awk '/^commands:$/ { on = 1; next } /^$/ { on = 0 } on && /^  [a-z]/ { print $1 }'); do "$SHIPIT_BIN" help "$name" | head -n 2; done)
  src=$(source_text)
  # agents.tiers and agents.effort_cap are keys of the 0.1.0 shape; docs/upgrade.md and
  # docs/setup.md name them to say they are refused.
  paths=$(setup_paths; printf '%s\n' agents.tiers agents.effort_cap)

  # shellcheck disable=SC2086
  for word in $(grep -ohE 'shipit [a-z][a-z-]*' $files | cut -d' ' -f2 | sort -u); do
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
  done < <(cat $files | tr '\n' ' ' | grep -ohE '`shipit: [^`]*`' | sed -E 's/  +/ /g')

  # A setup message names its path and then what is wrong; the code builds the path, so the rest is looked for.
  # docs/upgrade.md quotes the messages of older binaries, so it is left out.
  current=$(grep -v '/upgrade\.md$' <<<"$files")
  # shellcheck disable=SC2086
  while IFS= read -r message; do
    message=${message#*: }
    message=${message%\`}
    while IFS= read -r piece; do
      [[ -z $piece ]] && continue
      grep -qF -- "$piece" <<<"$src" || { echo "setup message: $piece"; bad=1; }
    done < <(sed -E 's/<[^>]*>/\n/g' <<<"$message")
  done < <(cat $current | tr '\n' ' ' | grep -ohE '`\.[a-z_]+[^` ]*: [^`]*`' | sed -E 's/  +/ /g')

  # shellcheck disable=SC2086
  check_links "$root" $files || bad=1
  # shellcheck disable=SC2086
  check_sections "$root" $files || bad=1

  return "$bad"
}

# copy_docs <root>: a copy of README.md, docs/ and skills/ to break.
copy_docs() {
  mkdir -p "$1/docs"
  cp "$SHIPIT_SRC/README.md" "$1/README.md"
  cp "$SHIPIT_SRC"/docs/*.md "$1/docs/"
  if [[ -d $SHIPIT_SRC/skills ]]; then cp -r "$SHIPIT_SRC/skills" "$1/skills"; fi
}

# part_of <file> <label>: the paragraphs from the bold label to the next bold label or heading.
part_of() {
  awk -v label="**$2.**" 'index($0, label) == 1 { on = 1; print; next } on && (/^\*\*[^*]+\*\*/ || /^#/) { exit } on { print }' "$1"
}

@test "docs: adopt.md says how to try ShipIt privately, move to the team setup and stop, each with its command" {
  local doc="$SHIPIT_SRC/docs/adopt.md"
  grep -qxF 'Try ShipIt privately' <<<"$(labels "$doc")"
  [[ $(part_of "$doc" 'Try it') == *'shipit init --private'* ]]
  [[ $(part_of "$doc" 'Move to the team setup') == *'shipit init'* ]]
  [[ $(part_of "$doc" 'Stop') == *'shipit deinit'* ]]
}

@test "docs: adopt.md step 4 fetches before it brings the base up" {
  local step
  step=$(grep -E '^4\. ' "$SHIPIT_SRC/docs/adopt.md")
  [[ $step == *'git fetch origin'*'git merge --ff-only origin/<base>'* ]]
}

@test "docs: setup.md says how to set personal settings: the file, what it can set and the part for one project" {
  local doc="$SHIPIT_SRC/docs/setup.md"
  local place can word
  grep -qxF 'Personal settings' <<<"$(labels "$doc")"
  place=$(part_of "$doc" 'The file')
  [[ $place == *'user.toml'* && $place == *'XDG_CONFIG_HOME'* ]]
  can=$(part_of "$doc" 'What it can set')
  for word in agents.parallel.slices agents.parallel.agents owner.max_lines agents.other_vendors escalate_to; do
    [[ $can == *"$word"* ]] || { echo "What it can set does not name $word"; return 1; }
  done
  [[ $(part_of "$doc" 'For one project') == *'[project.'* ]]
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
  sed -i 's/--base/--root/g' "$BATS_TEST_TMPDIR/docs/docs/check.md"
  run check_docs "$BATS_TEST_TMPDIR/docs"
  [ "$status" -eq 1 ]
  [[ $output == *"flag: --root"* ]]
}

@test "a command that does not exist in a doc is found" {
  copy_docs "$BATS_TEST_TMPDIR/docs"
  sed -i 's/shipit verify/shipit verifyy/' "$BATS_TEST_TMPDIR/docs/docs/check.md"
  run check_docs "$BATS_TEST_TMPDIR/docs"
  [ "$status" -eq 1 ]
  [[ $output == *"command: shipit verifyy"* ]]
}

@test "a command that does not exist in the README is found" {
  copy_docs "$BATS_TEST_TMPDIR/docs"
  sed -i 's/shipit coverage/shipit coverag/' "$BATS_TEST_TMPDIR/docs/README.md"
  run check_docs "$BATS_TEST_TMPDIR/docs"
  [ "$status" -eq 1 ]
  [[ $output == *"command: shipit coverag"* ]]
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
  sed -i 's/the owner approves it by merging/the owner approves it by squashing/' "$BATS_TEST_TMPDIR/docs/docs/check.md"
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

@test "a command that does not exist in a skill is found" {
  copy_docs "$BATS_TEST_TMPDIR/docs"
  mkdir -p "$BATS_TEST_TMPDIR/docs/skills/x"
  printf -- '---\nname: x\n---\nRun `shipit verifyy` now.\n' >"$BATS_TEST_TMPDIR/docs/skills/x/SKILL.md"
  run check_docs "$BATS_TEST_TMPDIR/docs"
  [ "$status" -eq 1 ]
  [[ $output == *"command: shipit verifyy"* ]]
}


@test "a link to a file that is not there is found" {
  copy_docs "$BATS_TEST_TMPDIR/docs"
  sed -i 's|(setup.md)|(setups.md)|' "$BATS_TEST_TMPDIR/docs/docs/guide.md"
  run check_docs "$BATS_TEST_TMPDIR/docs"
  [ "$status" -eq 1 ]
  [[ $output == *"link: docs/guide.md: setups.md"* ]]
}

@test "a link to a heading that is not there is found" {
  copy_docs "$BATS_TEST_TMPDIR/docs"
  printf 'See [x](claude-code.md#merging-pushing-and-tags) and [y](claude-code.md#no-such-heading).\n' >>"$BATS_TEST_TMPDIR/docs/docs/guide.md"
  run check_docs "$BATS_TEST_TMPDIR/docs"
  [ "$status" -eq 1 ]
  [[ $output == *"anchor: docs/guide.md: claude-code.md#no-such-heading"* ]]
  [[ $output != *"anchor: docs/guide.md: claude-code.md#merging-pushing-and-tags"* ]]
}

@test "a reference to a section that is not there is found" {
  copy_docs "$BATS_TEST_TMPDIR/docs"
  printf 'See (docs/claude-code.md, The gates).\nAnd (docs/claude-code.md, The nope).\n' >>"$BATS_TEST_TMPDIR/docs/docs/guide.md"
  run check_docs "$BATS_TEST_TMPDIR/docs"
  [ "$status" -eq 1 ]
  [[ $output == *"section: docs/claude-code.md, The nope"* ]]
  [[ $output != *"section: docs/claude-code.md, The gates"* ]]
}

@test "a setup message that the code does not print is found" {
  copy_docs "$BATS_TEST_TMPDIR/docs"
  printf 'It says `.gate.max_files: must be a banana`.\n' >>"$BATS_TEST_TMPDIR/docs/docs/setup.md"
  run check_docs "$BATS_TEST_TMPDIR/docs"
  [ "$status" -eq 1 ]
  [[ $output == *"setup message: must be a banana"* ]]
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

@test "the version docs/upgrade.md says --version prints is the binary's" {
  run_shipit --version
  [ "$status" -eq 0 ]
  grep -qF "\`shipit --version\` prints \`$output\`" "$SHIPIT_SRC/docs/upgrade.md"
}
