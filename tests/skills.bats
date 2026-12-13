#!/usr/bin/env bats

bats_require_minimum_version 1.5.0
load helpers
load slice-helpers

# These tests read skills/ and what a skill says about itself. A skill is prose, so they check its
# shape (the function parts), what each part must name, and that what it names exists. Whether an
# agent follows a skill well is not tested here. Each check prints one line for each thing wrong and
# returns 1; the tests also break a copy of the plugin and expect the named line.

SKILL_NAMES=(shipit shipit-roadmap shipit-slice shipit-test-drive shipit-review)

# copy_plugin <dest>: the parts of the plugin a skill reads or links to, to break.
copy_plugin() {
  local part
  mkdir -p "$1"
  for part in skills docs agents data README.md; do
    [[ -e $SHIPIT_SRC/$part ]] && cp -r "$SHIPIT_SRC/$part" "$1/$part"
  done
  return 0
}

# five_skills <root>: fails unless exactly the five skill folders exist, each with a SKILL.md.
five_skills() {
  local root=$1 name entry bad=0
  for name in "${SKILL_NAMES[@]}"; do
    [[ -f $root/skills/$name/SKILL.md ]] || { echo "missing skill: $name"; bad=1; }
  done
  if [[ -d $root/skills ]]; then
    for entry in "$root"/skills/*; do
      [[ -e $entry ]] || continue
      name=${entry##*/}
      [[ " ${SKILL_NAMES[*]} " == *" $name "* ]] || { echo "unexpected entry in skills: $name"; bad=1; }
    done
  fi
  return "$bad"
}

# frontmatter <file>: the lines between the opening and closing ---; fails when it does not open
# or close.
frontmatter() {
  awk 'NR == 1 { if ($0 != "---") exit 1; next } $0 == "---" { closed = 1; exit } { print } END { exit closed ? 0 : 1 }' "$1"
}

# section <file> <name>: the lines under "## <name>", up to the next "## " heading.
section() {
  awk -v heading="## $2" '$0 == heading { on = 1; next } /^## / { on = 0 } on' "$1"
}

# step_line <file> <number>: the numbered Steps line that starts "<number>. ".
step_line() {
  section "$1" Steps | grep -E "^$2\\. " || true
}

# skill_file <root> <name>
skill_file() {
  printf '%s\n' "$1/skills/$2/SKILL.md"
}

check_frontmatter() {
  local root=$1 name file front desc bad=0
  five_skills "$root" || return 1
  for name in "${SKILL_NAMES[@]}"; do
    file=$(skill_file "$root" "$name")
    front=$(frontmatter "$file") || { echo "$name: frontmatter does not open and close with ---"; bad=1; continue; }
    [[ $(grep '^name: ' <<<"$front" || true) == "name: $name" ]] || { echo "$name: name is not the folder name"; bad=1; }
    desc=$(grep '^description: ' <<<"$front" | sed 's/^description: //' || true)
    [[ -n $desc ]] || { echo "$name: no description"; bad=1; }
    if [[ $desc == *'<'* || $desc == *'>'* ]]; then echo "$name: angle bracket in the description"; bad=1; fi
    if grep -qE '^(model|effort|allowed-tools|context|disable-model-invocation):' <<<"$front"; then
      echo "$name: a field a skill must not set"
      bad=1
    fi
  done
  return "$bad"
}

check_function_parts() {
  local root=$1 name file head60 heading count at prev bad=0
  five_skills "$root" || return 1
  for name in "${SKILL_NAMES[@]}"; do
    file=$(skill_file "$root" "$name")
    head60=$(head -60 "$file")
    prev=0
    for heading in Inputs Output Effects Outcomes Steps; do
      count=$(grep -c "^## $heading\$" <<<"$head60" || true)
      if [[ $count -ne 1 ]]; then
        echo "$name: ## $heading appears $count times in the first 60 lines"
        bad=1
        continue
      fi
      at=$(grep -n "^## $heading\$" <<<"$head60" | cut -d: -f1)
      [[ $at -gt $prev ]] || { echo "$name: ## $heading is out of order"; bad=1; }
      prev=$at
    done
    section "$file" Effects | grep -q '^Never:' || { echo "$name: Effects has no line starting Never:"; bad=1; }
  done
  return "$bad"
}

check_outputs() {
  local root=$1 name file out kinds kind outcomes outcome outcome_section bad=0
  five_skills "$root" || return 1
  for name in "${SKILL_NAMES[@]}"; do
    file=$(skill_file "$root" "$name")
    out=$(section "$file" Output)
    if [[ $name == shipit-slice ]]; then
      grep -q 'shipit status --summary' <<<"$out" || { echo "$name: Output does not name shipit status --summary"; bad=1; }
      continue
    fi
    # Its output is a plain decision point; check_plain_forms holds its parts.
    [[ $name == shipit ]] && continue
    kinds=$(grep -oE 'shipit template [a-z-]+' <<<"$out" | sort -u || true)
    if [[ -z $kinds || $(wc -l <<<"$kinds") -ne 1 ]]; then
      echo "$name: Output does not name exactly one shipit template <kind>"
      bad=1
      continue
    fi
    kind=${kinds#shipit template }
    outcomes=$("$SHIPIT_BIN" template "$kind" 2>/dev/null | sed -n 's/^outcome = "\(.*\)"$/\1/p') || true
    [[ -n $outcomes ]] || { echo "$name: shipit template $kind prints no form"; bad=1; continue; }
    outcome_section=$(section "$file" Outcomes)
    while IFS= read -r outcome; do
      outcome=$(sed 's/^ *//; s/ *$//' <<<"$outcome")
      grep -qF -- "- **$outcome**:" <<<"$outcome_section" || { echo "$name: no outcome item for $outcome"; bad=1; }
    done < <(tr '|' '\n' <<<"$outcomes")
  done
  return "$bad"
}

check_outcomes_say_next() {
  local root=$1 name file line items bad=0
  five_skills "$root" || return 1
  for name in "${SKILL_NAMES[@]}"; do
    file=$(skill_file "$root" "$name")
    items=0
    while IFS= read -r line; do
      [[ -n $line ]] || continue
      items=$((items + 1))
      [[ $line =~ ^-\ \*\*[^*]+\*\*:\ .*Next:\  ]] || { echo "$name: outcome without Next: $line"; bad=1; }
    done < <(section "$file" Outcomes)
    [[ $items -ge 1 ]] || { echo "$name: no outcome"; bad=1; }
  done
  return "$bad"
}

check_if_missing() {
  local root=$1 file line count=0 bad=0
  five_skills "$root" || return 1
  file=$(skill_file "$root" shipit-review)
  while IFS= read -r line; do
    [[ $line == *'`shipit '* ]] || continue
    count=$((count + 1))
    [[ $line == *'If missing:'* ]] || { echo "shipit-review: a tool step without If missing: ${line:0:60}"; bad=1; }
  done < <(section "$file" Steps | grep -E '^[0-9]+[a-z]?\. ' || true)
  [[ $count -ge 3 ]] || { echo "shipit-review: fewer than three tool steps"; bad=1; }
  return "$bad"
}

check_step_numbers() {
  local root=$1 name file n want bad=0
  five_skills "$root" || return 1
  for name in "${SKILL_NAMES[@]}"; do
    file=$(skill_file "$root" "$name")
    want=1
    while IFS= read -r n; do
      if [[ $n -gt $want ]]; then
        echo "$name: steps skip $want"
        bad=1
        break
      elif [[ $n -lt $want ]]; then
        echo "$name: step $n comes again after $((want - 1))"
        bad=1
        break
      fi
      want=$((want + 1))
    done < <(section "$file" Steps | grep -oE '^[0-9]+\. ' | tr -d '. ' || true)
    [[ $want -gt 1 ]] || { echo "$name: no numbered step"; bad=1; }
  done
  return "$bad"
}

check_advice_and_machine() {
  local root=$1 name bad=0
  five_skills "$root" || return 1
  grep -qF 'agents.roles.model_scout' "$(skill_file "$root" shipit)" || { echo "shipit: no model advice step"; bad=1; }
  for name in shipit-slice shipit-test-drive; do
    grep -qF 'shipit doctor' "$(skill_file "$root" "$name")" || { echo "$name: no shipit doctor"; bad=1; }
  done
  return "$bad"
}

check_example_blocks() {
  local root=$1 name file line count bad=0
  five_skills "$root" || return 1
  for name in shipit shipit-roadmap shipit-slice shipit-review; do
    file=$(skill_file "$root" "$name")
    count=0
    while IFS= read -r line; do
      [[ $line == *'decision-point'* ]] || continue
      count=$((count + 1))
      [[ $line == *'```example'* ]] || { echo "$name: a step names decision-point without the example fence: ${line:0:60}"; bad=1; }
    done < <(section "$file" Steps)
    [[ $count -ge 1 ]] || { echo "$name: no step names decision-point"; bad=1; }
  done
  return "$bad"
}

check_links() {
  local root=$1 name file link total=0 bad=0
  five_skills "$root" || return 1
  for name in "${SKILL_NAMES[@]}"; do
    file=$(skill_file "$root" "$name")
    while IFS= read -r link; do
      [[ -n $link ]] || continue
      total=$((total + 1))
      link=${link%.}
      [[ -e $(dirname "$file")/$link ]] || { echo "$name: link to a missing file: $link"; bad=1; }
    done < <(grep -oE '\.\./\.\./[A-Za-z0-9_./-]*' "$file" || true)
  done
  [[ $total -ge 1 ]] || { echo "no relative link in any skill"; bad=1; }
  return "$bad"
}

check_roles_have_files() {
  local root=$1 name file span role total=0 bad=0
  five_skills "$root" || return 1
  for name in "${SKILL_NAMES[@]}"; do
    file=$(skill_file "$root" "$name")
    while IFS= read -r span; do
      [[ -n $span ]] || continue
      role=${span#\`shipit:}
      role=${role%\`}
      [[ $role == shipit* ]] && continue
      total=$((total + 1))
      [[ -f $root/agents/$role.md ]] || { echo "$name: role without an agent file: $role"; bad=1; }
    done < <(grep -oE '`shipit:[a-z-]+`' "$file" || true)
  done
  [[ $total -ge 1 ]] || { echo "no role in any skill"; bad=1; }
  return "$bad"
}

check_named_roles() {
  local root=$1 name file line plain spans total=0 bad=0
  five_skills "$root" || return 1
  for name in "${SKILL_NAMES[@]}"; do
    file=$(skill_file "$root" "$name")
    while IFS= read -r line; do
      plain=$(sed 's/`[^`]*`//g' <<<"$line")
      grep -qiE '(^|[^a-z])start' <<<"$plain" || continue
      grep -qiE 'agent|maker|reader|reviewer|tester|scout' <<<"$plain" || continue
      total=$((total + 1))
      spans=$(grep -oE '`shipit:[a-z-]+`' <<<"$line" | grep -v '^`shipit:shipit' || true)
      [[ -n $spans ]] || { echo "$name: a start line without a named role: ${line:0:70}"; bad=1; }
    done < <(section "$file" Steps)
  done
  [[ $total -ge 1 ]] || { echo "no start line in any skill"; bad=1; }
  return "$bad"
}

check_no_store_path() {
  local root=$1 bad=0
  five_skills "$root" || return 1
  if grep -rnF '.git/' "$root/skills"; then bad=1; fi
  return "$bad"
}

check_docs_name_skills() {
  local root=$1 word bad=0
  five_skills "$root" || return 1
  # shellcheck disable=SC2046
  for word in $(grep -ohE 'shipit-[a-z]+(-[a-z]+)*' "$root/README.md" "$root"/docs/*.md | sort -u); do
    [[ $word == shipit-branch || $word == shipit-makers || -d $root/skills/$word ]] || { echo "a doc names a skill that does not exist: $word"; bad=1; }
  done
  return "$bad"
}

check_claim_lists() {
  local root=$1 name file line found bad=0
  five_skills "$root" || return 1
  for name in shipit-review shipit-slice shipit-roadmap shipit-test-drive; do
    file=$(skill_file "$root" "$name")
    found=$(grep -E 'Verified' "$file" | grep -E 'Inferred' | grep -cE 'Unverifiable' || true)
    [[ $found -ge 1 ]] || { echo "$name: no line names Verified, Inferred and Unverifiable"; bad=1; }
  done
  file=$(skill_file "$root" shipit-slice)
  line=$(section "$file" Steps | grep -F -- '--body-file' || true)
  if [[ $line != *Verified* || $line != *Inferred* || $line != *Unverifiable* ]]; then
    echo "shipit-slice: the step that writes the PR body does not name all three lists"
    bad=1
  fi
  return "$bad"
}

check_changed_tests_first() {
  local root=$1 file line word bad=0
  five_skills "$root" || return 1
  file=$(skill_file "$root" shipit-review)
  section "$file" Steps | grep -E '^[0-9]+[a-z]?\. ' | grep -F -- '--name-status' | grep -qF 'removes or loosens' ||
    { echo "shipit-review: no step lists the changed tests (--name-status, removes or loosens)"; bad=1; }
  line=$(step_line "$file" 4a)
  for word in 'Look here' 'changed test' 'weakens'; do
    [[ $line == *"$word"* ]] || { echo "shipit-review: line 4a does not name $word"; bad=1; }
  done
  return "$bad"
}

check_key_claims() {
  local root=$1 file line word bad=0
  five_skills "$root" || return 1
  file=$(skill_file "$root" shipit-review)
  line=$(step_line "$file" 4a)
  for word in 'key claims' 'test each'; do
    [[ $line == *"$word"* ]] || { echo "shipit-review: line 4a does not name $word"; bad=1; }
  done
  return "$bad"
}

check_context_and_blind() {
  local root=$1 file a b word bad=0
  five_skills "$root" || return 1
  file=$(skill_file "$root" shipit-review)
  a=$(step_line "$file" 4a)
  b=$(step_line "$file" 4b)
  [[ -n $a && -n $b ]] || { echo "shipit-review: a line 4a. or 4b. is missing"; return 1; }
  for word in '--comments' 'git log -5' 'callers'; do
    [[ $a == *"$word"* ]] || { echo "shipit-review: line 4a does not name $word"; bad=1; }
    [[ $b != *"$word"* ]] || { echo "shipit-review: line 4b names $word"; bad=1; }
  done
  frontmatter "$file" | grep '^argument-hint:' | grep -qF 'focus' || { echo "shipit-review: argument-hint does not name focus"; bad=1; }
  return "$bad"
}

check_bug_fix() {
  local root=$1 file n next bad=0
  five_skills "$root" || return 1
  file=$(skill_file "$root" shipit-slice)
  n=$(grep -n 'bug fix' "$file" | grep -F 'failing' | grep -F 'before any fix' | head -1 | cut -d: -f1 || true)
  [[ -n $n ]] || { echo "shipit-slice: no line names bug fix, failing and before any fix"; return 1; }
  next=$(sed -n "$((n + 1))p" "$file")
  [[ $next == *'git switch --detach'* ]] || { echo "shipit-slice: the line after the bug fix line does not name git switch --detach"; bad=1; }
  names_all 'shipit-review: step 4a' "$(step_line "$(skill_file "$root" shipit-review)" 4a)" 'must fail' 'must pass' || bad=1
  return "$bad"
}

check_short() {
  local root=$1 name lines bad=0
  five_skills "$root" || return 1
  for name in "${SKILL_NAMES[@]}"; do
    lines=$(wc -l <"$(skill_file "$root" "$name")")
    [[ $lines -le 200 ]] || { echo "$name: $lines lines, over 200"; bad=1; }
  done
  return "$bad"
}

@test "skills: the five skills exist, each named by its folder" {
  run check_frontmatter "$SHIPIT_SRC"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  copy_plugin "$BATS_TEST_TMPDIR/copy"
  sed -i 's/^name: shipit-slice$/name: shipit-slices/' "$BATS_TEST_TMPDIR/copy/skills/shipit-slice/SKILL.md"
  run check_frontmatter "$BATS_TEST_TMPDIR/copy"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit-slice: name is not the folder name"* ]]
  copy_plugin "$BATS_TEST_TMPDIR/copy2"
  sed -i '0,/^description: /s/^description: /description: <b> /' "$BATS_TEST_TMPDIR/copy2/skills/shipit/SKILL.md"
  run check_frontmatter "$BATS_TEST_TMPDIR/copy2"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit: angle bracket in the description"* ]]
}

@test "skills: each skill states its inputs, output, effects and outcomes" {
  run check_function_parts "$SHIPIT_SRC"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  copy_plugin "$BATS_TEST_TMPDIR/copy"
  sed -i 's/^## Effects$/## Allowed/' "$BATS_TEST_TMPDIR/copy/skills/shipit-roadmap/SKILL.md"
  run check_function_parts "$BATS_TEST_TMPDIR/copy"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit-roadmap: ## Effects appears 0 times"* ]]
}

@test "skills: each output is a form the tool prints, and each of its outcomes has a line" {
  run check_outputs "$SHIPIT_SRC"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  copy_plugin "$BATS_TEST_TMPDIR/copy"
  sed -i 's/^- \*\*pass\*\*:/- **passed**:/' "$BATS_TEST_TMPDIR/copy/skills/shipit-test-drive/SKILL.md"
  run check_outputs "$BATS_TEST_TMPDIR/copy"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit-test-drive: no outcome item for pass"* ]]
}

@test "skills: every outcome says what follows" {
  run check_outcomes_say_next "$SHIPIT_SRC"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  copy_plugin "$BATS_TEST_TMPDIR/copy"
  sed -i '/^## Outcomes$/,/^## Steps$/s/ Next: / Then: /' "$BATS_TEST_TMPDIR/copy/skills/shipit/SKILL.md"
  run check_outcomes_say_next "$BATS_TEST_TMPDIR/copy"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit: outcome without Next:"* ]]
}

@test "skills: every tool step of shipit-review says what to do without the tool" {
  run check_if_missing "$SHIPIT_SRC"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  copy_plugin "$BATS_TEST_TMPDIR/copy"
  sed -i '/^5\. /s/If missing:/If absent:/' "$BATS_TEST_TMPDIR/copy/skills/shipit-review/SKILL.md"
  run check_if_missing "$BATS_TEST_TMPDIR/copy"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit-review: a tool step without If missing:"* ]]
}

@test "skills: the steps of each skill are numbered 1 to N with no gap" {
  run check_step_numbers "$SHIPIT_SRC"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  copy_plugin "$BATS_TEST_TMPDIR/copy"
  sed -i 's/^2\. Pick/X. Pick/' "$BATS_TEST_TMPDIR/copy/skills/shipit-review/SKILL.md"
  run check_step_numbers "$BATS_TEST_TMPDIR/copy"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit-review: steps skip 2"* ]]
}

@test "skills: model advice and machine facts have their steps" {
  run check_advice_and_machine "$SHIPIT_SRC"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  copy_plugin "$BATS_TEST_TMPDIR/copy"
  sed -i 's/shipit doctor/shipit status/g' "$BATS_TEST_TMPDIR/copy/skills/shipit-test-drive/SKILL.md"
  run check_advice_and_machine "$BATS_TEST_TMPDIR/copy"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit-test-drive: no shipit doctor"* ]]
}

@test "skills: every step that writes an owner message asks for an example block" {
  run check_example_blocks "$SHIPIT_SRC"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  copy_plugin "$BATS_TEST_TMPDIR/copy"
  sed -i '/^## Steps$/,$s/```example//' "$BATS_TEST_TMPDIR/copy/skills/shipit-slice/SKILL.md"
  run check_example_blocks "$BATS_TEST_TMPDIR/copy"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit-slice: a step names decision-point without the example fence"* ]]
}

# has_all <text> <phrase>...: succeeds when the text holds every phrase.
has_all() {
  local text=$1 phrase
  shift
  for phrase in "$@"; do
    grep -qF -- "$phrase" <<<"$text" || return 1
  done
}

# check_plain_forms <root>: the five plain forms have no template, so no text runs the tool on them,
# and the texts that give their shape still name its parts.
check_plain_forms() {
  local root=$1 file n line name found bad=0
  five_skills "$root" || return 1
  for file in "$root"/skills/*/SKILL.md "$root"/agents/*.md "$root"/docs/*.md "$root"/data/packs/*/*.md "$root/README.md"; do
    [[ -f $file ]] || continue
    [[ $file == "$root/docs/upgrade.md" ]] && continue
    while IFS=: read -r n _; do
      echo "${file#"$root"/}:$n: runs the tool on a plain form"
      bad=1
    done < <(grep -nE 'shipit (template|validate) (decision-point|scout-report|model-advice|explanation|known-issue)|templates/(decision-point|scout-report|model-advice|explanation|known-issue)' "$file" || true)
  done
  for name in shipit shipit-roadmap shipit-slice shipit-review; do
    found=0
    while IFS= read -r line; do
      has_all "$line" '[project · slice · phase]' What Context Recommendation Next && found=1
    done <"$(skill_file "$root" "$name")"
    [[ $found -eq 1 ]] || { echo "$name: does not name the parts of a decision-point"; bad=1; }
  done
  found=0
  while IFS= read -r line; do
    has_all "$line" 'known issue' 'the reason it may wait' 'its effect' 'who found it' && found=1
  done <"$(skill_file "$root" shipit-slice)"
  [[ $found -eq 1 ]] || { echo "shipit-slice: does not name the parts of a known issue"; bad=1; }
  has_all "$(cat "$root/agents/scout.md")" '(source: ' || { echo "agents/scout.md: does not name the parts of its report"; bad=1; }
  has_all "$(cat "$root/agents/model-scout.md")" Sources Next || { echo "agents/model-scout.md: does not name the parts of its report"; bad=1; }
  has_all "$(cat "$root/agents/reader.md")" 'path:line' unclear || { echo "agents/reader.md: does not name the parts of its report"; bad=1; }
  return "$bad"
}

@test "skills: no text runs the tool on a plain form, and each plain form names its parts" {
  run check_plain_forms "$SHIPIT_SRC"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  copy_plugin "$BATS_TEST_TMPDIR/copy"
  printf 'Then run `shipit validate scout-report out.md`.\n' >>"$BATS_TEST_TMPDIR/copy/agents/scout.md"
  run check_plain_forms "$BATS_TEST_TMPDIR/copy"
  [ "$status" -eq 1 ]
  [[ $output == *"agents/scout.md:"*": runs the tool on a plain form"* ]]
  copy_plugin "$BATS_TEST_TMPDIR/copy2"
  sed -i 's/Recommendation/Advice/g' "$BATS_TEST_TMPDIR/copy2/skills/shipit-review/SKILL.md"
  sed -i 's/(source: /(from: /g' "$BATS_TEST_TMPDIR/copy2/agents/scout.md"
  sed -i 's/who found it/who saw it/g' "$BATS_TEST_TMPDIR/copy2/skills/shipit-slice/SKILL.md"
  run check_plain_forms "$BATS_TEST_TMPDIR/copy2"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit-review: does not name the parts of a decision-point"* ]]
  [[ $output == *"agents/scout.md: does not name the parts of its report"* ]]
  [[ $output == *"shipit-slice: does not name the parts of a known issue"* ]]
}

@test "skills: every relative link names a file of the plugin" {
  run check_links "$SHIPIT_SRC"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  copy_plugin "$BATS_TEST_TMPDIR/copy"
  printf '\nSee ../../docs/nothing.md.\n' >>"$BATS_TEST_TMPDIR/copy/skills/shipit/SKILL.md"
  run check_links "$BATS_TEST_TMPDIR/copy"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit: link to a missing file: ../../docs/nothing.md"* ]]
}

@test "skills: every role a skill starts has an agent file" {
  run check_roles_have_files "$SHIPIT_SRC"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  copy_plugin "$BATS_TEST_TMPDIR/copy"
  printf '\nStart `shipit:nobody`.\n' >>"$BATS_TEST_TMPDIR/copy/skills/shipit/SKILL.md"
  run check_roles_have_files "$BATS_TEST_TMPDIR/copy"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit: role without an agent file: nobody"* ]]
}

@test "skills: every agent a skill starts is a named role" {
  run check_named_roles "$SHIPIT_SRC"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  copy_plugin "$BATS_TEST_TMPDIR/copy"
  sed -i '/^## Steps$/,$s/Start `shipit:reader`/Start a reader/' "$BATS_TEST_TMPDIR/copy/skills/shipit-review/SKILL.md"
  run check_named_roles "$BATS_TEST_TMPDIR/copy"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit-review: a start line without a named role"* ]]
}

@test "skills: no skill names a path under .git/" {
  run check_no_store_path "$SHIPIT_SRC"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  copy_plugin "$BATS_TEST_TMPDIR/copy"
  printf '\ncp x .git/shipit/y\n' >>"$BATS_TEST_TMPDIR/copy/skills/shipit/SKILL.md"
  run check_no_store_path "$BATS_TEST_TMPDIR/copy"
  [ "$status" -eq 1 ]
  [[ $output == *".git/shipit/y"* ]]
}

@test "skills: the docs name only skills that exist" {
  run check_docs_name_skills "$SHIPIT_SRC"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  copy_plugin "$BATS_TEST_TMPDIR/copy"
  printf '\nRun shipit-nothing.\n' >>"$BATS_TEST_TMPDIR/copy/README.md"
  run check_docs_name_skills "$BATS_TEST_TMPDIR/copy"
  [ "$status" -eq 1 ]
  [[ $output == *"a doc names a skill that does not exist: shipit-nothing"* ]]
}

@test "skills: every report and review splits verified, inferred and unverifiable claims" {
  run check_claim_lists "$SHIPIT_SRC"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  copy_plugin "$BATS_TEST_TMPDIR/copy"
  sed -i 's/Unverifiable/Unknown/g' "$BATS_TEST_TMPDIR/copy/skills/shipit-test-drive/SKILL.md"
  run check_claim_lists "$BATS_TEST_TMPDIR/copy"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit-test-drive: no line names Verified, Inferred and Unverifiable"* ]]
  copy_plugin "$BATS_TEST_TMPDIR/copy2"
  sed -i '/--body-file/s/Inferred/Guessed/g' "$BATS_TEST_TMPDIR/copy2/skills/shipit-slice/SKILL.md"
  run check_claim_lists "$BATS_TEST_TMPDIR/copy2"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit-slice: the step that writes the PR body does not name all three lists"* ]]
}

@test "skills: the review puts changed tests first in Look here" {
  run check_changed_tests_first "$SHIPIT_SRC"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  copy_plugin "$BATS_TEST_TMPDIR/copy"
  sed -i '/^4a\. /s/weakens/changes/' "$BATS_TEST_TMPDIR/copy/skills/shipit-review/SKILL.md"
  run check_changed_tests_first "$BATS_TEST_TMPDIR/copy"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit-review: line 4a does not name weakens"* ]]
}

@test "skills: the informed reviewer tests the build plan's key claims" {
  run check_key_claims "$SHIPIT_SRC"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  copy_plugin "$BATS_TEST_TMPDIR/copy"
  sed -i '/^4a\. /s/key claims/main claims/' "$BATS_TEST_TMPDIR/copy/skills/shipit-review/SKILL.md"
  run check_key_claims "$BATS_TEST_TMPDIR/copy"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit-review: line 4a does not name key claims"* ]]
}

@test "skills: outside a slice the informed reviewer gathers context and the second opinion stays blind" {
  run check_context_and_blind "$SHIPIT_SRC"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  copy_plugin "$BATS_TEST_TMPDIR/copy"
  sed -i '/^4b\. /s/$/ Read --comments too./' "$BATS_TEST_TMPDIR/copy/skills/shipit-review/SKILL.md"
  run check_context_and_blind "$BATS_TEST_TMPDIR/copy"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit-review: line 4b names --comments"* ]]
  copy_plugin "$BATS_TEST_TMPDIR/copy2"
  sed -i 's/^argument-hint: .*$/argument-hint: [pr number]/' "$BATS_TEST_TMPDIR/copy2/skills/shipit-review/SKILL.md"
  run check_context_and_blind "$BATS_TEST_TMPDIR/copy2"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit-review: argument-hint does not name focus"* ]]
}

# The exact texts of the command forms; the tests hold the files to them word for word.
ROLE_FORM='Run each command alone in its own Bash call, from the folder you started in, in the form this text names. No `;`, `&&`, `|`, `echo` or `$`, and no `cd`, git `-C`, `>`, loop, function or heredoc: a headless run refuses any part the permission list does not hold, and the Bash tool shows a failing command'\''s exit code itself. Read files and search them with the Read, Grep and Glob tools, also outside the project, never with `cat`, `grep` or `ls`.'
WRITE_FORM='Write and edit files with the Write and Edit tools, never with a command or `sed`.'
OWN_TEST='Your test goes in a test file of your worktree, by a path inside it, and you change nothing else there; run it alone with the project'\''s test command, and never commit it. Build only to show a finding: never run `shipit check` or the whole suite, which the check has run; `shipit check` in your worktree rewrites the slice'\''s check receipt. Give your failing test as text in the finding, for the maker to write and commit first.'
PROGRAM='Run the project'\''s program as `./<program> <args>`, as the permission list names it, never by an absolute path.'
WAIT='A background agent'\''s result comes back by itself: wait for it, never with `sleep`, `tail` or the Monitor tool.'

# check_role_forms <root>: every role or skill that runs commands names the one form; a role that
# writes names the file tools; the roles that run the project's program name it.
check_role_forms() {
  local root=$1 file tools name bad=0
  for file in "$root"/agents/*.md; do
    name=agents/${file##*/}
    tools=$(grep '^tools:' "$file" || true)
    if [[ -z $tools || $tools == *Bash* ]]; then
      grep -qF -- "$ROLE_FORM" "$file" || { echo "$name: does not name the one command form"; bad=1; }
    fi
    if [[ -z $tools || $tools == *Write* ]]; then
      grep -qF -- "$WRITE_FORM" "$file" || { echo "$name: does not name the file tools for writing"; bad=1; }
    fi
  done
  for name in plan-reviewer work-reviewer slice maker; do
    grep -qF -- "$PROGRAM" "$root/agents/$name.md" || { echo "agents/$name.md: does not name the project's program"; bad=1; }
  done
  grep -qF -- "$OWN_TEST" "$root/agents/work-reviewer.md" || { echo "agents/work-reviewer.md: does not say where its own test goes"; bad=1; }
  for name in "${SKILL_NAMES[@]}"; do
    grep -qF -- "$ROLE_FORM" "$(skill_file "$root" "$name")" || { echo "skills/$name/SKILL.md: does not name the one command form"; bad=1; }
  done
  return "$bad"
}

# drop_text <file> <text>: the file without the text.
drop_text() {
  local content
  content=$(cat "$1")
  printf '%s\n' "${content//"$2"/}" >"$1"
}

@test "skills: every role and skill that runs commands names the one form, and the file tools for reading and writing" {
  local copy=$BATS_TEST_TMPDIR/copy
  run check_role_forms "$SHIPIT_SRC"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  copy_plugin "$copy"
  drop_text "$copy/agents/scout.md" "$ROLE_FORM"
  drop_text "$copy/agents/slice.md" "$WRITE_FORM"
  drop_text "$copy/agents/work-reviewer.md" "$OWN_TEST"
  run check_role_forms "$copy"
  [ "$status" -eq 1 ]
  [[ $output == *"agents/scout.md: does not name the one command form"* ]]
  [[ $output == *"agents/slice.md: does not name the file tools for writing"* ]]
  [[ $output == *"agents/work-reviewer.md: does not say where its own test goes"* ]]
}

# check_waits <root>: whoever starts an agent says how to wait for its result.
check_waits() {
  local root=$1 file name bad=0
  for name in shipit shipit-roadmap shipit-slice shipit-review; do
    grep -qF -- "$WAIT" "$(skill_file "$root" "$name")" || { echo "skills/$name/SKILL.md: does not say how to wait for an agent"; bad=1; }
  done
  for file in "$root"/agents/*.md; do
    grep -q '^tools:' "$file" && continue
    grep -qF -- "$WAIT" "$file" || { echo "agents/${file##*/}: does not say how to wait for an agent"; bad=1; }
  done
  return "$bad"
}

@test "skills: whoever starts an agent waits for its result, never with sleep, tail or the Monitor tool" {
  local copy=$BATS_TEST_TMPDIR/copy
  run check_waits "$SHIPIT_SRC"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  copy_plugin "$copy"
  drop_text "$copy/skills/shipit-roadmap/SKILL.md" "$WAIT"
  run check_waits "$copy"
  [ "$status" -eq 1 ]
  [[ $output == *"skills/shipit-roadmap/SKILL.md: does not say how to wait for an agent"* ]]
}

@test "skills: a bug fix starts with a failing test committed before the fix" {
  run check_bug_fix "$SHIPIT_SRC"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  copy_plugin "$BATS_TEST_TMPDIR/copy"
  sed -i 's/before any fix/before the fix/' "$BATS_TEST_TMPDIR/copy/skills/shipit-slice/SKILL.md"
  run check_bug_fix "$BATS_TEST_TMPDIR/copy"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit-slice: no line names bug fix, failing and before any fix"* ]]
  copy_plugin "$BATS_TEST_TMPDIR/copy2"
  sed -i '/^4a\. /s/must fail/should fail/' "$BATS_TEST_TMPDIR/copy2/skills/shipit-review/SKILL.md"
  run check_bug_fix "$BATS_TEST_TMPDIR/copy2"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit-review: step 4a: does not name: must fail"* ]]
}

@test "skills: each skill stays short" {
  run check_short "$SHIPIT_SRC"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  copy_plugin "$BATS_TEST_TMPDIR/copy"
  seq 1 201 >>"$BATS_TEST_TMPDIR/copy/skills/shipit/SKILL.md"
  run check_short "$BATS_TEST_TMPDIR/copy"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit: "*" lines, over 200"* ]]
}


# check_start_order: in shipit-slice, on every line of the file, only a numbered step names
# `shipit start`, and it comes after the line that records the build plan's review. The roadmap
# skill never names it, on any line.
check_start_order() {
  local root=$1 file body receipt line n bad=0
  five_skills "$root" || return 1
  file=$(skill_file "$root" shipit-slice)
  body=$(cat "$file")
  receipt=$(grep -n '`shipit receipt plan-review' <<<"$body" | head -1 | cut -d: -f1 || true)
  [[ -n $receipt ]] || { echo "shipit-slice: no line records the build plan's review"; return 1; }
  while IFS=: read -r n line; do
    [[ $line =~ ^[0-9]+\.\  ]] || { echo "shipit-slice: a line that is not a numbered step names shipit start: ${line:0:70}"; bad=1; continue; }
    [[ $n -gt $receipt ]] || { echo "shipit-slice: shipit start comes before the build plan review"; bad=1; }
  done < <(grep -nE 'shipit[[:space:]]+start' <<<"$body" || true)
  grep -qE 'shipit[[:space:]]+start' <<<"$body" || { echo "shipit-slice: no step runs shipit start"; bad=1; }
  if grep -nE 'shipit[[:space:]]+start' "$(skill_file "$root" shipit-roadmap)"; then
    echo "shipit-roadmap: a line names shipit start"
    bad=1
  fi
  return "$bad"
}

@test "skills: the build plan is reviewed before shipit start, and the roadmap skill never names it" {
  run check_start_order "$SHIPIT_SRC"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  copy_plugin "$BATS_TEST_TMPDIR/copy"
  sed -i '/^1\. /s/^1\. /1. Run `shipit start <slice>`. /' "$BATS_TEST_TMPDIR/copy/skills/shipit-slice/SKILL.md"
  run check_start_order "$BATS_TEST_TMPDIR/copy"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit-slice: shipit start comes before the build plan review"* ]]
  copy_plugin "$BATS_TEST_TMPDIR/copy2"
  sed -i 's/^- Its scout and the reviewer/- The lead runs `shipit start <slice>` first. Its scout and the reviewer/' "$BATS_TEST_TMPDIR/copy2/skills/shipit-slice/SKILL.md"
  run check_start_order "$BATS_TEST_TMPDIR/copy2"
  [ "$status" -eq 1 ]
  [[ $output == *"not a numbered step names shipit start"* ]]
  copy_plugin "$BATS_TEST_TMPDIR/copy3"
  sed -i 's/^Never: write code/Never: run `shipit start`, write code/' "$BATS_TEST_TMPDIR/copy3/skills/shipit-roadmap/SKILL.md"
  run check_start_order "$BATS_TEST_TMPDIR/copy3"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit-roadmap: a line names shipit start"* ]]
  copy_plugin "$BATS_TEST_TMPDIR/copy4"
  sed -i 's/^| one session per slice | a slice session the owner opens in the slice'"'"'s worktree |/| one session per slice | a slice session the owner opens, which runs `shipit start` |/' "$BATS_TEST_TMPDIR/copy4/skills/shipit-roadmap/SKILL.md"
  run check_start_order "$BATS_TEST_TMPDIR/copy4"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit-roadmap: a line names shipit start"* ]]
  copy_plugin "$BATS_TEST_TMPDIR/copy5"
  sed -i '/^- \*\*blocked\*\*/s/^- \*\*blocked\*\*: /- **blocked**: run `shipit start <slice>` first. /' "$BATS_TEST_TMPDIR/copy5/skills/shipit-slice/SKILL.md"
  run check_start_order "$BATS_TEST_TMPDIR/copy5"
  [ "$status" -eq 1 ]
  [[ $output == *"not a numbered step names shipit start"* ]]
  copy_plugin "$BATS_TEST_TMPDIR/copy6"
  sed -i '/^Writes the build plan/s/runs `shipit validate`/runs `shipit start`, `shipit validate`/' "$BATS_TEST_TMPDIR/copy6/skills/shipit-slice/SKILL.md"
  run check_start_order "$BATS_TEST_TMPDIR/copy6"
  [ "$status" -eq 1 ]
  [[ $output == *"not a numbered step names shipit start"* ]]
  copy_plugin "$BATS_TEST_TMPDIR/copy7"
  sed -i '/^- \*\*blocked\*\*/s/^- \*\*blocked\*\*: /- **blocked**: run shipit start first. /' "$BATS_TEST_TMPDIR/copy7/skills/shipit-slice/SKILL.md"
  run check_start_order "$BATS_TEST_TMPDIR/copy7"
  [ "$status" -eq 1 ]
  [[ $output == *"not a numbered step names shipit start"* ]]
  copy_plugin "$BATS_TEST_TMPDIR/copy8"
  sed -i '/^- \*\*blocked\*\*/s/^- \*\*blocked\*\*: /- **blocked**: run `shipit  start` first. /' "$BATS_TEST_TMPDIR/copy8/skills/shipit-slice/SKILL.md"
  run check_start_order "$BATS_TEST_TMPDIR/copy8"
  [ "$status" -eq 1 ]
  [[ $output == *"not a numbered step names shipit start"* ]]
  copy_plugin "$BATS_TEST_TMPDIR/copy9"
  sed -i 's/^Never: write code/Never: write code, run shipit start/' "$BATS_TEST_TMPDIR/copy9/skills/shipit-roadmap/SKILL.md"
  run check_start_order "$BATS_TEST_TMPDIR/copy9"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit-roadmap: a line names shipit start"* ]]
}

# check_store_writes: every store write in a skill is a `shipit store put`; a goal or roadmap version is stored once the owner approves it.
check_store_writes() {
  local root=$1 slice review file span target bad=0
  five_skills "$root" || return 1
  slice=$(skill_file "$root" shipit-slice)
  review=$(skill_file "$root" shipit-review)
  grep -qF '`shipit store put build-plan' "$slice" || { echo "shipit-slice: no shipit store put of the build plan"; bad=1; }
  grep -qF '`shipit store put plan-review' "$slice" || { echo "shipit-slice: no shipit store put of the plan review"; bad=1; }
  grep -F '`shipit store put <kind>' "$review" | grep -qF -- '--round' || { echo "shipit-review: no shipit store put of a review with --round"; bad=1; }
  for file in "$root"/skills/*/SKILL.md; do
    while IFS= read -r span; do
      [[ $span == *'<git common dir>/shipit/goals/'* ]] || continue
      target=${span##*/}
      target=${target%'`'}
      [[ $target =~ ^(goal|roadmap)\.v\<N\>\.md$ ]] || { echo "${file#"$root"/}: cp into the store of $target, which is not a goal or roadmap version"; bad=1; }
    done < <(grep -oE '`[^`]*cp [^`]*`' "$file" || true)
  done
  return "$bad"
}

@test "skills: every store write but a goal or roadmap version is a shipit store put" {
  run check_store_writes "$SHIPIT_SRC"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  copy_plugin "$BATS_TEST_TMPDIR/copy"
  printf '\n`cp x <git common dir>/shipit/goals/<goal>/slices/<slice>/build-plan.md`\n' >>"$BATS_TEST_TMPDIR/copy/skills/shipit-slice/SKILL.md"
  run check_store_writes "$BATS_TEST_TMPDIR/copy"
  [ "$status" -eq 1 ]
  [[ $output == *"build-plan.md"* ]]
}

# check_lead_leaves_claims: step 7 of shipit-review says the review lead never edits a reviewer's
# claims and sends the report back, to a new reviewer.
check_lead_leaves_claims() {
  local line bad=0
  line=$(step_line "$(skill_file "$1" shipit-review)" 7)
  [[ $line == *"never edits a reviewer's claims"* ]] || { echo "shipit-review: step 7 does not say the lead never edits a reviewer's claims"; bad=1; }
  [[ $line == *"sends the report back"* ]] || { echo "shipit-review: step 7 does not say the lead sends the report back"; bad=1; }
  [[ $line == *"new reviewer"* ]] || { echo "shipit-review: step 7 does not say the lead starts a new reviewer"; bad=1; }
  return "$bad"
}

@test "skills: the review lead never edits a reviewer's claims" {
  run check_lead_leaves_claims "$SHIPIT_SRC"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  copy_plugin "$BATS_TEST_TMPDIR/copy"
  sed -i "/^7\. /s/ The review lead never edits a reviewer's claims and never resumes a reviewer: it starts a new reviewer (\`shipit:work-reviewer\`, started like the first) and sends the report back to it, or records its own disagreement beside it\.//" "$BATS_TEST_TMPDIR/copy/skills/shipit-review/SKILL.md"
  run check_lead_leaves_claims "$BATS_TEST_TMPDIR/copy"
  [ "$status" -eq 1 ]
  [[ $output == *"never edits a reviewer's claims"* ]]
}

# check_drafts_in_project <root>: no skill or doc names a /tmp/shipit folder, and each skill that
# drafts, or runs a test drive, names its folder inside the project, `.shipit/td/`.
check_drafts_in_project() {
  local root=$1 skill folder bad=0
  five_skills "$root" || return 1
  if grep -rnE 'tmp/shipit' "$root/README.md" "$root/docs" "$root/skills"; then
    echo "a skill or doc names a folder under /tmp/shipit"
    bad=1
  fi
  for skill in "${SKILL_NAMES[@]}"; do
    folder='.shipit/td/'
    [[ $skill == shipit-test-drive ]] && folder='.shipit/drive/'
    grep -qF "$folder" "$(skill_file "$root" "$skill")" || { echo "$skill: no folder under $folder"; bad=1; }
  done
  return "$bad"
}

@test "skills: every drafts and test-drive folder is inside the project, under .shipit/td" {
  run check_drafts_in_project "$SHIPIT_SRC"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  copy_plugin "$BATS_TEST_TMPDIR/copy"
  printf '\nMake it with `mktemp -d /tmp/shipit.XXXXXX`.\n' >>"$BATS_TEST_TMPDIR/copy/skills/shipit-slice/SKILL.md"
  run check_drafts_in_project "$BATS_TEST_TMPDIR/copy"
  [ "$status" -eq 1 ]
  [[ $output == *"under /tmp/shipit"* ]]
  copy_plugin "$BATS_TEST_TMPDIR/copy2"
  sed -i 's|\.shipit/drive/|.shipit/x/|g' "$BATS_TEST_TMPDIR/copy2/skills/shipit-test-drive/SKILL.md"
  run check_drafts_in_project "$BATS_TEST_TMPDIR/copy2"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit-test-drive: no folder under .shipit/drive/"* ]]
}

@test "skills: an owner's answer is logged with the lead's model and effort, and names the owner in --text" {
  local line
  line=$(step_line "$SHIPIT_SRC/skills/shipit-slice/SKILL.md" 6)
  [[ $line == *'--by <model>:<effort>'* ]]
  [[ $line == *'--text'* ]]
  [[ $line == *'`--by owner` is refused'* ]]
}

@test "skills: the test drive has its own folder, apart from the drafts folder of the slice" {
  local slice drive drafts file
  slice=$SHIPIT_SRC/skills/shipit-slice/SKILL.md
  drive=$(grep -oE '\.shipit/(td|drive)/<slice>' "$SHIPIT_SRC/skills/shipit-test-drive/SKILL.md" | sort -u)
  drafts=$(grep -oE '\.shipit/(td|drive)/<slice>' "$slice" | sort -u)
  [ "$drive" = ".shipit/drive/<slice>" ]
  [ "$drafts" = ".shipit/td/<slice>" ]
  [ "$drive" != "$drafts" ]
  for file in "$SHIPIT_SRC/skills/shipit-test-drive/SKILL.md" "$SHIPIT_SRC/agents/tester.md"; do
    grep -qF '.shipit/drive/<slice>/<program>' "$file"
    grep -qiF 'driven sessions exist only when the result under test is an agent tool' "$file"
  done
}

@test "skills: the owner-answer command of shipit-slice runs against the binary" {
  local span cmd
  make_slice_repo
  make_work "slice/demo/beta" 1
  check_here
  rec second-opinion beta --author sonnet:high --by opus:high --result approve \
    --finding "question: F1 text"
  [ "$status" -eq 0 ]
  span=$(step_line "$SHIPIT_SRC/skills/shipit-slice/SKILL.md" 6 | grep -oE '`shipit log <slice> answer[^`]*`' | tr -d '`')
  [ -n "$span" ]
  cmd=$(sed -e 's/<slice>/beta/' -e 's/<Fn>/F1/' -e 's/<model>:<effort>/sonnet:high/' \
    -e 's/<kind>/second-opinion/' -e 's/<answer>/because/' <<<"$span")
  [[ $cmd != *"<"* ]]
  read -ra words <<<"$cmd"
  run --separate-stderr "$SHIPIT_BIN" "${words[@]:1}"
  [ "$status" -eq 0 ]
  [ "$output" = "logged answer for beta" ]
}

@test "skills: the store is read with shipit store show" {
  local file skill
  for file in "$SHIPIT_SRC"/skills/*/SKILL.md "$SHIPIT_SRC"/agents/*.md; do
    run grep -nF -e 'Read: with the file tools' -e '`goal.vN.md` with the file tools' "$file"
    [ "$output" = "" ]
    [ "$status" -eq 1 ]
  done
  for skill in shipit-slice shipit-roadmap shipit-review; do
    grep -qF 'shipit store show' "$SHIPIT_SRC/skills/$skill/SKILL.md"
  done
}

@test "skills: the maker runs each command alone" {
  local maker="$SHIPIT_SRC/agents/maker.md" drive="$SHIPIT_SRC/skills/shipit-test-drive/SKILL.md" name
  grep -qF '`./test.sh`' "$maker"
  grep -qF 'No `;`, `&&`, `|`, `echo` or `$`' "$maker"
  grep -qF 'shipit store show build-plan' "$maker"
  grep -qF "split a step's \`&&\` chain into separate calls" "$maker"
  grep -qF 'test-drive.md' "$drive"
  # Claude Code refuses an agent's Write of a file named report…, summary…, findings… or analysis….
  while read -r name; do
    [[ ${name##*/} != [Rr][Ee][Pp][Oo][Rr][Tt]* ]]
    [[ ${name##*/} != [Ss][Uu][Mm][Mm][Aa][Rr][Yy]* ]]
    [[ ${name##*/} != [Ff][Ii][Nn][Dd][Ii][Nn][Gg][Ss]* ]]
    [[ ${name##*/} != [Aa][Nn][Aa][Ll][Yy][Ss][Ii][Ss]* ]]
  done < <(grep -oE '[A-Za-z0-9_./-]+\.md' "$drive")
}

# check_run_modes <root>: the roadmap skill offers the three ways in order, step 9 asks for exactly one recommendation, the example offers three ways and marks one, and the roadmap skill and the three docs say three ways, never four.
check_run_modes() {
  local root=$1 file rows block marked ways doc bad=0
  five_skills "$root" || return 1
  file=$(skill_file "$root" shipit-roadmap)
  rows=$(section "$file" 'How slices run' | grep -E '^\| ' | tail -n +2 | cut -d'|' -f2 | sed -e 's/^ *//' -e 's/ *$//' -e 's/`//g' | paste -sd, -)
  [[ $rows == 'same session,subagents,one session per slice' ]] || { echo "shipit-roadmap: the ways are not the three, in order: $rows"; bad=1; }
  step_line "$file" 9 | grep -qF 'recommends exactly one' || { echo "shipit-roadmap: step 9 does not say recommends exactly one"; bad=1; }
  step_line "$file" 9 | grep -qF 'the owner picks' || { echo "shipit-roadmap: step 9 does not say the owner picks"; bad=1; }
  block=$(section "$file" 'How slices run' | awk '/^```example$/ { on = 1; next } /^```$/ { on = 0 } on')
  marked=$(grep -c '(recommended)' <<<"$block" || true)
  [[ $marked -eq 1 ]] || { echo "shipit-roadmap: the example has $marked recommended lines, not one"; bad=1; }
  ways=$(grep -oE '^[0-9]+\.' <<<"$block" | paste -sd' ' -)
  [[ $ways == '1. 2. 3.' ]] || { echo "shipit-roadmap: the example does not offer exactly three ways: $ways"; bad=1; }
  for doc in skills/shipit-roadmap/SKILL.md docs/decisions.md docs/guide.md docs/claude-code.md; do
    grep -qiF 'three ways' "$root/$doc" || { echo "$doc: does not say three ways"; bad=1; }
    if grep -qiF 'four ways' "$root/$doc"; then echo "$doc: says four ways"; bad=1; fi
  done
  return "$bad"
}

@test "skills: the lead offers three ways to run slices, recommends exactly one, and the owner picks" {
  cd "$SHIPIT_SRC"
  run grep -rniE 'one agent per slice|lead fan-out|start your makers|claude code workflow' README.md docs skills agents
  [ "$status" -eq 1 ]
  [ "$output" = "" ]
  grep -qF 'the owner opens a new session in the worktree' skills/shipit-slice/SKILL.md
  grep -qF 'the owner opens a new session in the worktree' docs/guide.md
  grep -qF 'the owner opens a new session in the worktree' docs/claude-code.md
  run check_run_modes "$SHIPIT_SRC"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  copy_plugin "$BATS_TEST_TMPDIR/copy"
  sed -i 's/^3\. one session per slice:/3. one session per slice (recommended):/' "$BATS_TEST_TMPDIR/copy/skills/shipit-roadmap/SKILL.md"
  run check_run_modes "$BATS_TEST_TMPDIR/copy"
  [ "$status" -eq 1 ]
  [[ $output == *"the example has 2 recommended lines"* ]]
  copy_plugin "$BATS_TEST_TMPDIR/copy2"
  sed -i 's/three ways/four ways/' "$BATS_TEST_TMPDIR/copy2/docs/guide.md"
  run check_run_modes "$BATS_TEST_TMPDIR/copy2"
  [ "$status" -eq 1 ]
  [ "$output" = $'docs/guide.md: does not say three ways\ndocs/guide.md: says four ways' ]
  copy_plugin "$BATS_TEST_TMPDIR/copy3"
  sed -i '/^| one session per slice |/a | `Claude Code workflow` | a script the lead writes | never yet |' "$BATS_TEST_TMPDIR/copy3/skills/shipit-roadmap/SKILL.md"
  run check_run_modes "$BATS_TEST_TMPDIR/copy3"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit-roadmap: the ways are not the three, in order: same session,subagents,one session per slice,Claude Code workflow"* ]]
  copy_plugin "$BATS_TEST_TMPDIR/copy4"
  sed -i '/^3\. one session per slice/a 4. a script runs the makers' "$BATS_TEST_TMPDIR/copy4/skills/shipit-roadmap/SKILL.md"
  run check_run_modes "$BATS_TEST_TMPDIR/copy4"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit-roadmap: the example does not offer exactly three ways: 1. 2. 3. 4."* ]]
}

@test "skills: an isolated maker switches to its slice branch, checks it, and is never resumed" {
  local slice=$SHIPIT_SRC/skills/shipit-slice/SKILL.md maker=$SHIPIT_SRC/agents/maker.md switch
  grep -qF 'isolation: "worktree"' "$slice"
  grep -qF 'run_in_background: true' "$slice"
  grep -qF '`git switch slice/<goal>/<slice>`' "$slice"
  grep -qF 'not checked' "$slice"
  grep -qF 'never resume' "$slice"
  switch=$(grep -nF '`git switch slice/<goal>/<slice>`' "$slice" | head -1 | cut -d: -f1)
  sed -n "$((switch + 1)),\$p" "$slice" | grep -qF '`shipit pre-commit`'
  grep -qF 'shipit pre-commit' "$maker"
  grep -qF 'not checked' "$maker"
}

@test "skills: a maker stops near the cap, and a slice over it is split by the planner" {
  local slice=$SHIPIT_SRC/skills/shipit-slice/SKILL.md
  grep -qF '80%' "$slice"
  grep -qF 'git diff --shortstat' "$slice"
  grep -qF 'new roadmap version' "$slice"
  grep -qF '`git checkout slice/<goal>/<old-slice> -- <paths>`' "$slice"
  grep -qF '80%' "$SHIPIT_SRC/agents/maker.md"
  grep -qF 'split_into' "$slice"
  grep -qF 'split_into' "$SHIPIT_SRC/skills/shipit-roadmap/SKILL.md"
}

# check_plain_pr <root>: the shipit skill has the small change outcome, the plain pull request: no goal,
# roadmap or build plan, a plain agent given agents/maker.md (never shipit:maker, which the agent gate
# admits only on a slice branch), one reviewer only for a risky path or a setup file; the review skill has
# the plain case, with one reviewer and no reader, and the slice skill starts no plain maker.
check_plain_pr() {
  local root=$1 shipit review slice outcome row part bad=0
  five_skills "$root" || return 1
  shipit=$(skill_file "$root" shipit)
  review=$(skill_file "$root" shipit-review)
  slice=$(skill_file "$root" shipit-slice)
  outcome=$(section "$shipit" Outcomes | grep -F -- '- **small change**:' || true)
  if [[ -z $outcome ]]; then
    echo "shipit: the plain pull request route is missing the small change outcome"
    return 1
  fi
  for part in 'plain pull request' 'no goal, roadmap or build plan' 'one reviewer' '[review] full_paths' 'gate.setup_files' 'shipit-review' 'general-purpose' 'agents/maker.md'; do
    [[ $outcome == *"$part"* ]] || { echo "shipit: the plain pull request route is missing $part"; bad=1; }
  done
  [[ $outcome != *'shipit:maker'* ]] || { echo "shipit: the plain pull request route starts shipit:maker"; bad=1; }
  row=$(section "$review" Cases | grep -E '^\| [0-9]+\. a plain pull request' || true)
  [[ -n $row ]] || { echo "shipit-review: the plain pull request route is missing the plain case"; return 1; }
  for part in 'one reviewer' 'no reader'; do
    [[ $row == *"$part"* ]] || { echo "shipit-review: the plain pull request route is missing $part"; bad=1; }
  done
  [[ $(sed 's/no second opinion//g' <<<"$row") != *'second opinion'* ]] || { echo "shipit-review: the plain pull request route starts a second opinion"; bad=1; }
  for part in 'general-purpose' 'agents/maker.md'; do
    [[ $(cat "$slice") != *"$part"* ]] || { echo "shipit-slice: names $part, the plain maker of the plain pull request"; bad=1; }
  done
  return "$bad"
}

@test "skills: the shipit skill offers a plain pull request for a small change, with one reviewer only for a risky path or a setup file" {
  run check_plain_pr "$SHIPIT_SRC"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  copy_plugin "$BATS_TEST_TMPDIR/copy"
  sed -i '/^- \*\*small change\*\*/s/one reviewer/a reviewer/g' "$BATS_TEST_TMPDIR/copy/skills/shipit/SKILL.md"
  run check_plain_pr "$BATS_TEST_TMPDIR/copy"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit: the plain pull request route is missing one reviewer"* ]]
  copy_plugin "$BATS_TEST_TMPDIR/copy2"
  sed -i '/^| [0-9]*\. a plain pull request/s/one reviewer/a reviewer/g' "$BATS_TEST_TMPDIR/copy2/skills/shipit-review/SKILL.md"
  run check_plain_pr "$BATS_TEST_TMPDIR/copy2"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit-review: the plain pull request route is missing one reviewer"* ]]
  copy_plugin "$BATS_TEST_TMPDIR/copy3"
  sed -i '/^| [0-9]*\. a plain pull request/s/no second opinion/a second opinion/' "$BATS_TEST_TMPDIR/copy3/skills/shipit-review/SKILL.md"
  run check_plain_pr "$BATS_TEST_TMPDIR/copy3"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit-review: the plain pull request route starts a second opinion"* ]]
  copy_plugin "$BATS_TEST_TMPDIR/copy4"
  sed -i '/^- \*\*small change\*\*/s/Next: /Next: the lead starts `shipit:maker`. /' "$BATS_TEST_TMPDIR/copy4/skills/shipit/SKILL.md"
  run check_plain_pr "$BATS_TEST_TMPDIR/copy4"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit: the plain pull request route starts shipit:maker"* ]]
  copy_plugin "$BATS_TEST_TMPDIR/copy5"
  printf '\nA plain maker is a general-purpose agent.\n' >>"$BATS_TEST_TMPDIR/copy5/skills/shipit-slice/SKILL.md"
  run check_plain_pr "$BATS_TEST_TMPDIR/copy5"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit-slice: names general-purpose"* ]]
}

# check_owner_moments <root>: in the five skills and the guide, the owner (or "you", in the guide) only
# decides, verifies, reviews or merges. (1) A line where the owner runs, copies, creates, writes, stores,
# logs or opens something fails, unless it names a session or is the release, shipit complete --confirm.
# (2) A line that asks the owner, and does not say never, holds decision point.
check_owner_moments() {
  local root=$1 file rel n line rest verb bad=0 verbs='(run|runs|copy|copies|create|creates|write|writes|store|stores|log|logs|open|opens)'
  five_skills "$root" || return 1
  for file in "$root"/skills/*/SKILL.md "$root/docs/guide.md"; do
    rel=${file#"$root"/}
    while IFS=: read -r n line; do
      [[ $line == *session* || $line == *'--confirm'* ]] && continue
      rest=${line,,}
      while [[ $rest =~ (^|[^a-z])(the\ owner|you)[[:space:]]+$verbs([^a-z]|$) ]]; do
        verb=${BASH_REMATCH[3]}
        rest=${rest#*"${BASH_REMATCH[0]}"}
        echo "$rel:$n: the owner $verb: only decide, verify, review or merge"
        bad=1
        break
      done
    done < <(grep -n '' "$file")
    while IFS=: read -r n line; do
      if [[ ${line,,} =~ (^|[^a-z])(asks?|asking)[[:space:]]+the[[:space:]]+owner ]] && [[ ! ${line,,} =~ (^|[^a-z])never([^a-z]|$) ]] && [[ ! ${line,,} =~ decision[\ -]point ]]; then
        echo "$rel:$n: a question to the owner that is not a decision point"
        bad=1
      fi
    done < <(grep -n '' "$file")
  done
  return "$bad"
}

@test "skills: the owner only decides, verifies, reviews or merges, and every question to the owner is a decision point" {
  run check_owner_moments "$SHIPIT_SRC"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  copy_plugin "$BATS_TEST_TMPDIR/copy"
  printf '\nNext: the owner runs `shipit log`.\n' >>"$BATS_TEST_TMPDIR/copy/skills/shipit-slice/SKILL.md"
  run check_owner_moments "$BATS_TEST_TMPDIR/copy"
  [ "$status" -eq 1 ]
  [[ $output == *"skills/shipit-slice/SKILL.md:"*": the owner runs: only decide, verify, review or merge"* ]]
  copy_plugin "$BATS_TEST_TMPDIR/copy2"
  printf '\nYou copy the file to the store.\n' >>"$BATS_TEST_TMPDIR/copy2/docs/guide.md"
  run check_owner_moments "$BATS_TEST_TMPDIR/copy2"
  [ "$status" -eq 1 ]
  [[ $output == *"docs/guide.md:"*": the owner copy: only decide, verify, review or merge"* ]]
  copy_plugin "$BATS_TEST_TMPDIR/copy3"
  printf '\nThe lead asks the owner which branch to use.\n' >>"$BATS_TEST_TMPDIR/copy3/skills/shipit-review/SKILL.md"
  run check_owner_moments "$BATS_TEST_TMPDIR/copy3"
  [ "$status" -eq 1 ]
  [[ $output == *"skills/shipit-review/SKILL.md:"*": a question to the owner that is not a decision point"* ]]
  copy_plugin "$BATS_TEST_TMPDIR/copy4"
  printf '\nIt never asks the owner for one.\nThe lead asks the owner as a decision point.\nThe owner opens a slice session.\n' >>"$BATS_TEST_TMPDIR/copy4/skills/shipit-review/SKILL.md"
  run check_owner_moments "$BATS_TEST_TMPDIR/copy4"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  copy_plugin "$BATS_TEST_TMPDIR/copy5"
  printf '\nYou create the setup file.\n' >>"$BATS_TEST_TMPDIR/copy5/docs/guide.md"
  run check_owner_moments "$BATS_TEST_TMPDIR/copy5"
  [ "$status" -eq 1 ]
  [[ $output == *"docs/guide.md:"*": the owner create: only decide"* ]]
  copy_plugin "$BATS_TEST_TMPDIR/copy6"
  printf '\nYou run `shipit init` and create `.claude/settings.json`.\n' >>"$BATS_TEST_TMPDIR/copy6/docs/guide.md"
  run check_owner_moments "$BATS_TEST_TMPDIR/copy6"
  [ "$status" -eq 1 ]
  [[ $output == *"docs/guide.md:"*": the owner run: only decide"* ]]
  copy_plugin "$BATS_TEST_TMPDIR/copy7"
  printf '\nYou create `.claude/settings.json` and you run `shipit log`.\n' >>"$BATS_TEST_TMPDIR/copy7/docs/guide.md"
  run check_owner_moments "$BATS_TEST_TMPDIR/copy7"
  [ "$status" -eq 1 ]
  [[ $output == *"docs/guide.md:"*": the owner create: only decide"* ]]
  copy_plugin "$BATS_TEST_TMPDIR/copy8"
  printf '\nYou create `.claude/settings.json`.\n' >>"$BATS_TEST_TMPDIR/copy8/docs/guide.md"
  run check_owner_moments "$BATS_TEST_TMPDIR/copy8"
  [ "$status" -eq 1 ]
  [[ $output == *"docs/guide.md:"*": the owner create: only decide"* ]]
}

@test "skills: a reviewer tries a test, a script, then a search before a trace" {
  local review=$SHIPIT_SRC/skills/shipit-review/SKILL.md reviewer=$SHIPIT_SRC/agents/work-reviewer.md steps phrase
  steps=$(section "$review" Steps)
  for phrase in '`shown`' '`traced`' "try a test of your own, then the project's program with an input of your own, then a search, before a trace" 'never runs `shipit check`' \
    'in its own worktree' 'git switch --detach' "never in the slice's worktree" 'never a commit'; do
    grep -qF -- "$phrase" <<<"$steps"
  done
  for phrase in '`shown`' '`traced`' 'in its own worktree' 'git switch --detach' "never in the slice's worktree" 'never commit'; do
    grep -qF -- "$phrase" "$reviewer"
  done
  [[ $(cat "$review" "$reviewer") != *'git worktree add'* ]]
}

@test "skills: every work reviewer starts in its own worktree and takes the change with one form" {
  local review=$SHIPIT_SRC/skills/shipit-review/SKILL.md line cases phrase
  line=$(step_line "$review" 4)
  [[ $line == *'isolation: "worktree"'* ]]
  [[ $line == *'`shipit:work-reviewer`'* ]]
  [[ $line != *'plain agent'* ]]
  cases=$(section "$review" Cases)
  for phrase in 'git fetch origin pull/<n>/head' 'FETCH_HEAD' 'plain/<name>' 'git switch --detach'; do
    grep -qF -- "$phrase" <<<"$cases"
  done
  grep -qF -- 'git worktree remove .claude/worktrees/agent-<id> --force' "$review"
}

@test "skills: the maker commits a shown finding's test first and runs tests in the foreground with a timeout" {
  local maker=$SHIPIT_SRC/agents/maker.md slice=$SHIPIT_SRC/skills/shipit-slice/SKILL.md step phrase
  for phrase in 'For a shown finding, commit the failing test first, then the fix.' 'adds a check that makes the bug impossible' \
    'in the foreground with a timeout and never poll a background run' 'only the test files it touches' \
    'the full suite runs only in `shipit check`'; do
    grep -qF -- "$phrase" "$maker"
  done
  grep -qF 'in the foreground with a timeout and never polls a background run' "$slice"
  step=$(step_line "$slice" 6)
  for phrase in traced agree dispute owner 'makes the bug impossible' 'gives a test as text'; do
    grep -qF -- "$phrase" <<<"$step"
  done
}

@test "skills: the agree and dispute commands of shipit-slice run against the binary" {
  local word span cmd
  make_slice_repo
  make_work "slice/demo/beta" 1
  check_here
  rec second-opinion beta --author sonnet:high --by opus:high --result approve-after-fixes \
    --finding "issue (blocking, traced): F1 text"
  [ "$status" -eq 0 ]
  for word in dispute agree; do
    span=$(step_line "$SHIPIT_SRC/skills/shipit-slice/SKILL.md" 6 | grep -oE "\`shipit log <slice> $word[^\`]*\`" | tr -d '`')
    [ -n "$span" ]
    cmd=$(sed -e 's/<slice>/beta/' -e 's/<Fn>/F1/' -e 's/<model>:<effort>/sonnet:high/' \
      -e 's/<kind>/second-opinion/' -e 's/<why>/because/' <<<"$span")
    [[ $cmd != *"<"* ]]
    read -ra words <<<"$cmd"
    run --separate-stderr "$SHIPIT_BIN" "${words[@]:1}"
    [ "$status" -eq 0 ]
    [ "$output" = "logged $word for beta" ]
  done
}

# names_all <label> <text> <phrase>...: one line "<label>: does not name: <phrase>" for each fixed
# phrase the text lacks; fails when there is one.
names_all() {
  local label=$1 text=$2 phrase bad=0
  shift 2
  for phrase in "$@"; do
    grep -qF -- "$phrase" <<<"$text" || { echo "$label: does not name: $phrase"; bad=1; }
  done
  return "$bad"
}

# check_role_models: each agent starts on its role's model with the label; no skill but the review
# skill (ranks-recorded's) names a 0.1.0 rank rule.
check_role_models() {
  local root=$1 name rule bad=0
  five_skills "$root" || return 1
  names_all shipit-slice "$(cat "$(skill_file "$root" shipit-slice)")" \
    '<goal>·<slice>·<role>·<model>:<effort>' 'agents.roles' 'ask the owner once' 'one by one' || bad=1
  grep -qF '<goal>·roadmap·build_plan_reviewer·<model>:<effort>' "$(skill_file "$root" shipit-roadmap)" ||
    { echo "shipit-roadmap: no agent label"; bad=1; }
  for name in "${SKILL_NAMES[@]}"; do
    [[ $name == shipit-review ]] && continue
    rule=$(grep -oE 'agents\.tiers|agents\.effort_cap|--fresh|@<tier>|stand.in|\btiers?\b' "$(skill_file "$root" "$name")" | head -1 || true)
    [[ -z $rule ]] || { echo "$name: names a 0.1.0 rank rule: $rule"; bad=1; }
  done
  return "$bad"
}

@test "skills: each agent starts on its role's model with the label, and no skill names a 0.1.0 rank rule" {
  run check_role_models "$SHIPIT_SRC"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  copy_plugin "$BATS_TEST_TMPDIR/copy"
  printf '%s\n' '- `agents.effort_cap`' >>"$BATS_TEST_TMPDIR/copy/skills/shipit-slice/SKILL.md"
  run check_role_models "$BATS_TEST_TMPDIR/copy"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit-slice: names a 0.1.0 rank rule: agents.effort_cap"* ]]
  copy_plugin "$BATS_TEST_TMPDIR/copy2"
  sed -i 's/build_plan_reviewer·<model>:<effort>/build_plan_reviewer/' "$BATS_TEST_TMPDIR/copy2/skills/shipit-roadmap/SKILL.md"
  run check_role_models "$BATS_TEST_TMPDIR/copy2"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit-roadmap: no agent label"* ]]
}

# check_plan_detail: step 1 of the build plan names the detail of each step; the review ends with
# the maker's advice.
check_plan_detail() {
  local root=$1 bad=0
  five_skills "$root" || return 1
  names_all 'shipit-slice: the build plan step' "$(step_line "$(skill_file "$root" shipit-slice)" 1)" \
    'interface' 'tests by name with an example input and result' 'edge cases' 'files and code to reuse' \
    'what must not change' 'the command that shows the step is done' 'Test lines' 'shipit help coverage' || bad=1
  names_all shipit-slice "$(cat "$(skill_file "$root" shipit-slice)")" 'Maker: <model:effort>. Reason:' || bad=1
  names_all plan-reviewer "$(cat "$root/agents/plan-reviewer.md")" 'Maker: <model:effort>. Reason:' 'Test lines' 'shipit help coverage' || bad=1
  return "$bad"
}

@test "skills: the build plan names each step's detail, and its review advises the maker's model" {
  run check_plan_detail "$SHIPIT_SRC"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  copy_plugin "$BATS_TEST_TMPDIR/copy"
  sed -i '/^1\. /s/edge cases/corner cases/' "$BATS_TEST_TMPDIR/copy/skills/shipit-slice/SKILL.md"
  run check_plan_detail "$BATS_TEST_TMPDIR/copy"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit-slice: the build plan step: does not name: edge cases"* ]]
  copy_plugin "$BATS_TEST_TMPDIR/copy2"
  sed -i 's/Test lines/test counts/' "$BATS_TEST_TMPDIR/copy2/agents/plan-reviewer.md"
  run check_plan_detail "$BATS_TEST_TMPDIR/copy2"
  [ "$status" -eq 1 ]
  [[ $output == *"plan-reviewer: does not name: Test lines"* ]]
}

# check_scout_question: a scout question is narrow or wide, asked once more narrower, then on the
# next model, with no turn limit.
check_scout_question() {
  local root=$1 name line bad=0
  five_skills "$root" || return 1
  for name in shipit-slice shipit-roadmap; do
    line=$(grep -E 'start `shipit:scout`' "$(skill_file "$root" "$name")" || true)
    names_all "$name: the scout line" "$line" 'narrow' 'wide' 'agents.roles.scout.escalate_to' 'no turn limit' || bad=1
  done
  names_all scout "$(cat "$root/agents/scout.md")" 'wide' 'every place you looked' || bad=1
  return "$bad"
}

@test "skills: a scout question is narrow or wide, asked once more narrower, then on the next model" {
  run check_scout_question "$SHIPIT_SRC"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  copy_plugin "$BATS_TEST_TMPDIR/copy"
  sed -i 's/no turn limit/no limit/' "$BATS_TEST_TMPDIR/copy/skills/shipit-roadmap/SKILL.md"
  run check_scout_question "$BATS_TEST_TMPDIR/copy"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit-roadmap: the scout line: does not name: no turn limit"* ]]
}

# check_raise_and_owner_model: a maker run goes one step up on evidence; the owner's model is
# logged, in the gate's fixed text, before its start.
check_raise_and_owner_model() {
  local root=$1 body bad=0
  five_skills "$root" || return 1
  body=$(cat "$(skill_file "$root" shipit-slice)")
  names_all shipit-slice "$body" 'two failed checks or one shown must-fix' 'effort first' || bad=1
  grep -qF 'shipit log <slice> note --text "owner model: <role> <model>:<effort>"' <<<"$body" ||
    { echo "shipit-slice: no owner model note"; bad=1; }
  return "$bad"
}

@test "skills: a maker run goes one step up on evidence, and the owner's model is logged before its start" {
  run check_raise_and_owner_model "$SHIPIT_SRC"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  copy_plugin "$BATS_TEST_TMPDIR/copy"
  sed -i 's/owner model:/owner-model:/' "$BATS_TEST_TMPDIR/copy/skills/shipit-slice/SKILL.md"
  run check_raise_and_owner_model "$BATS_TEST_TMPDIR/copy"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit-slice: no owner model note"* ]]
}

# check_map_line: the maker fills in the committed map's tests and keeps each item's text.
check_map_line() {
  local root=$1
  five_skills "$root" || return 1
  grep -qF 'keeps each item'"'"'s `text`' <<<"$(step_line "$(skill_file "$root" shipit-slice)" 3)" &&
    grep -qF '.shipit/coverage/<goal>/<slice>.toml' <<<"$(step_line "$(skill_file "$root" shipit-slice)" 3)" ||
    { echo "shipit-slice: the map line is missing"; return 1; }
}

@test "skills: the maker fills in the committed map's tests and keeps each item's text" {
  run check_map_line "$SHIPIT_SRC"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  copy_plugin "$BATS_TEST_TMPDIR/copy"
  sed -i "s/ and keeps each item's \`text\`//" "$BATS_TEST_TMPDIR/copy/skills/shipit-slice/SKILL.md"
  run check_map_line "$BATS_TEST_TMPDIR/copy"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit-slice: the map line is missing"* ]]
}

# check_one_slice: the roadmap skill stops for a goal of one slice, with no roadmap and no question on
# how the slices run; step 1 of shipit-slice tells the lead when to raise a slice before its plan.
check_one_slice() {
  local root=$1 roadmap slice outcome bad=0
  five_skills "$root" || return 1
  roadmap=$(skill_file "$root" shipit-roadmap)
  slice=$(skill_file "$root" shipit-slice)
  outcome=$(section "$roadmap" Outcomes | grep -F -- '- **one slice**:' || true)
  { [[ $outcome == *'no roadmap'* && $outcome == *'named after the goal'* && $outcome == *'no question on how the slices run'* ]]; } ||
    { echo "shipit-roadmap: no one-slice outcome"; bad=1; }
  step_line "$roadmap" 3 | grep -qF 'stop as **one slice**' || { echo "shipit-roadmap: step 3 does not stop for one slice"; bad=1; }
  step_line "$slice" 1 | grep -qF 'shipit log <slice> raise --reason' || { echo "shipit-slice: step 1 does not tell the lead to raise"; bad=1; }
  step_line "$slice" 1 | grep -qF 'review.light_max_files' || { echo "shipit-slice: step 1 does not name review.light_max_files"; bad=1; }
  return "$bad"
}

@test "skills: a goal of one slice has no roadmap and no question on how the slices run" {
  run check_one_slice "$SHIPIT_SRC"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  copy_plugin "$BATS_TEST_TMPDIR/copy"
  sed -i '/^- \*\*one slice\*\*:/d' "$BATS_TEST_TMPDIR/copy/skills/shipit-roadmap/SKILL.md"
  run check_one_slice "$BATS_TEST_TMPDIR/copy"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit-roadmap: no one-slice outcome"* ]]
  copy_plugin "$BATS_TEST_TMPDIR/copy2"
  sed -i 's/stop as \*\*one slice\*\*/go on/' "$BATS_TEST_TMPDIR/copy2/skills/shipit-roadmap/SKILL.md"
  run check_one_slice "$BATS_TEST_TMPDIR/copy2"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit-roadmap: step 3 does not stop for one slice"* ]]
  copy_plugin "$BATS_TEST_TMPDIR/copy3"
  sed -i 's/raise --reason/note --text/' "$BATS_TEST_TMPDIR/copy3/skills/shipit-slice/SKILL.md"
  run check_one_slice "$BATS_TEST_TMPDIR/copy3"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit-slice: step 1 does not tell the lead to raise"* ]]
  copy_plugin "$BATS_TEST_TMPDIR/copy4"
  sed -i 's/review\.light_max_files/ten/' "$BATS_TEST_TMPDIR/copy4/skills/shipit-slice/SKILL.md"
  run check_one_slice "$BATS_TEST_TMPDIR/copy4"
  [ "$status" -eq 1 ]
  [[ $output == *"shipit-slice: step 1 does not name review.light_max_files"* ]]
}
