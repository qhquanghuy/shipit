#!/usr/bin/env bats

bats_require_minimum_version 1.5.0
load helpers

# These tests read skills/ and agents/ and check their structure, not their sentences: the parts a
# skill has, that what it names exists (commands, flags, roles, files, links), that the paragraphs
# copied into many files are identical, and that each file stays under its word limit. Whether an
# agent follows a skill well is not tested here. Each check prints one line for each thing wrong
# and returns 1; the tests also break a copy of the plugin and expect the named line.

SKILL_NAMES=(shipit shipit-roadmap shipit-slice shipit-test-drive shipit-review)

# One limit for each skill and role file: its words when the limit was set, plus at most about 5%. A file
# over its limit is cut, not given a higher limit; a new duty may raise it.
WORD_LIMITS=(
  skills/shipit/SKILL.md:1363
  skills/shipit-roadmap/SKILL.md:2154
  skills/shipit-slice/SKILL.md:3053
  skills/shipit-review/SKILL.md:2306
  skills/shipit-test-drive/SKILL.md:692
  agents/maker.md:837
  agents/model-scout.md:274
  agents/plan-reviewer.md:529
  agents/planner.md:483
  agents/reader.md:267
  agents/scout.md:298
  agents/slice.md:513
  agents/tester.md:150
  agents/work-reviewer.md:729
)
MAX_LINE_WORDS=130

# copy_plugin <dest>: the parts of the plugin a skill reads or links to, to break.
copy_plugin() {
  local part
  mkdir -p "$1"
  for part in skills docs agents data README.md; do
    [[ -e $SHIPIT_SRC/$part ]] && cp -r "$SHIPIT_SRC/$part" "$1/$part"
  done
  return 0
}

# holds <check>: the check is silent on the plugin as it is.
holds() {
  run "$1" "$SHIPIT_SRC"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
}

# broken <check> <file> <sed expression> <line>: the check prints the line on a copy of the plugin
# that the sed expression changed.
broken() {
  local copy=$BATS_TEST_TMPDIR/broken-$RANDOM
  copy_plugin "$copy"
  sed -i -e "$3" "$copy/$2"
  run "$1" "$copy"
  [ "$status" -eq 1 ]
  [[ $output == *"$4"* ]] || { echo "not printed: $4"; echo "$output"; return 1; }
}

# appended <check> <file> <text> <line>: the same, for a text added at the end of the file.
appended() {
  local copy=$BATS_TEST_TMPDIR/appended-$RANDOM
  copy_plugin "$copy"
  printf '\n%s\n' "$3" >>"$copy/$2"
  run "$1" "$copy"
  [ "$status" -eq 1 ]
  [[ $output == *"$4"* ]] || { echo "not printed: $4"; echo "$output"; return 1; }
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

# frontmatter <file>: the lines between the opening and closing ---; fails when it does not open or close.
frontmatter() {
  awk 'NR == 1 { if ($0 != "---") exit 1; next } $0 == "---" { closed = 1; exit } { print } END { exit closed ? 0 : 1 }' "$1"
}

# section <file> <name>: the lines under "## <name>", up to the next "## " heading.
section() {
  awk -v heading="## $2" '$0 == heading { on = 1; next } /^## / { on = 0 } on' "$1"
}

skill_file() {
  printf '%s\n' "$1/skills/$2/SKILL.md"
}

check_frontmatter() {
  local root=$1 name file path line key val front desc bad=0
  local mark='^[][{}&*!|>'\''"%#@`,?-]'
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
  # A plain value may not hold ": " or " #", end with ":" or start with a mark (a "[" makes a list);
  # such a value stands in double quotes, with no bare " or \ inside.
  for file in "$root"/skills/*/SKILL.md "$root"/agents/*.md; do
    path=${file#"$root"/}
    front=$(frontmatter "$file") || {
      # A skill was reported by the loop above.
      [[ $path == agents/* ]] || continue
      echo "$path: frontmatter does not open and close with ---"
      bad=1
      continue
    }
    while IFS= read -r line; do
      [[ $line =~ ^([a-z-]+):\ +(.*)$ ]] || continue
      key=${BASH_REMATCH[1]} val=${BASH_REMATCH[2]}
      if [[ $val == \"*\" ]]; then
        [[ ${val:1:${#val}-2} != *[\"\\]* ]] || { echo "$path: $key has a bare double quote or backslash inside its quotes"; bad=1; }
      elif [[ $val == *': '* || $val == *' #'* || $val == *: || $val =~ $mark ]]; then
        echo "$path: $key needs double quotes"
        bad=1
      fi
    done <<<"$front"
  done
  return "$bad"
}

# check_shape: each skill has Inputs, Output, Effects, Outcomes and Steps, in that order, in its
# first 60 lines; Effects has a Never: line; each outcome says Next:; the steps number 1 to N.
check_shape() {
  local root=$1 name file head60 heading count at prev line items want n bad=0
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
    items=0
    while IFS= read -r line; do
      [[ $line == '- '* ]] || continue
      items=$((items + 1))
      [[ $line =~ ^-\ \*\*[^*]+\*\*:\ .*Next:\  ]] || { echo "$name: outcome without Next: ${line:0:60}"; bad=1; }
    done < <(section "$file" Outcomes)
    [[ $items -ge 1 ]] || { echo "$name: no outcome"; bad=1; }
    want=1
    while IFS= read -r n; do
      if [[ $n -ne $want ]]; then
        echo "$name: step $n comes where step $want should"
        bad=1
        break
      fi
      want=$((want + 1))
    done < <(section "$file" Steps | grep -oE '^[0-9]+\. ' | tr -d '. ' || true)
    [[ $want -gt 1 ]] || { echo "$name: no numbered step"; bad=1; }
  done
  return "$bad"
}

# check_outputs: the output of each skill is a form the tool prints, and each outcome the form lists has a line.
check_outputs() {
  local root=$1 name file out kinds kind outcomes outcome outcome_section bad=0
  five_skills "$root" || return 1
  for name in "${SKILL_NAMES[@]}"; do
    file=$(skill_file "$root" "$name")
    out=$(section "$file" Output)
    if [[ $name == shipit-slice ]]; then
      grep -qF 'shipit status --summary' "$file" || { echo "$name: does not name shipit status --summary"; bad=1; }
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

# tool_spans <root>: one line "<file><TAB><span>" for each code span of a skill or role file that names a shipit command,
# without the `cd` into the worktree before it.
tool_spans() {
  local root=$1 file
  for file in "$root"/skills/*/SKILL.md "$root"/agents/*.md; do
    grep -oE '`(cd [^` ]+ && )?shipit [a-z][a-z-]*[^`]*`' "$file" | tr -d '`' | sed -E -e 's/^cd [^ ]+ && //' -e "s|^|${file#"$root"/}\t|" || true
  done
}

# check_tool_names: each shipit command a skill or role file names is a command of the tool, each flag
# it gives is in that command's help, a log verb is one the help lists, and a form is one the tool prints.
check_tool_names() {
  local root=$1 file span cmd word flag total=0 bad=0
  local -A helps=()
  five_skills "$root" || return 1
  while IFS=$'\t' read -r file span; do
    total=$((total + 1))
    read -ra words <<<"$span"
    cmd=${words[1]}
    if [[ $cmd == help ]]; then
      word=${words[2]:-}
      [[ ! $word =~ ^[a-z-]+$ ]] || "$SHIPIT_BIN" help "$word" >/dev/null 2>&1 || { echo "$file: no such command: shipit $word"; bad=1; }
      continue
    fi
    if [[ -z ${helps[$cmd]+x} ]]; then
      helps[$cmd]=$("$SHIPIT_BIN" help "$cmd" 2>/dev/null) || helps[$cmd]=
    fi
    [[ -n ${helps[$cmd]} ]] || { echo "$file: no such command: shipit $cmd"; bad=1; continue; }
    for flag in $(grep -oE -- '--[a-z][a-z-]*' <<<"$span" || true); do
      grep -qF -- "$flag" <<<"${helps[$cmd]}" || { echo "$file: shipit $cmd does not accept $flag"; bad=1; }
    done
    word=${words[3]:-}
    if [[ $cmd == log && $word =~ ^[a-z-]+$ ]]; then
      grep -qE -- "[<|]$word[|>]" <<<"${helps[log]}" || { echo "$file: shipit log has no verb $word"; bad=1; }
    fi
    word=${words[2]:-}
    if [[ $cmd =~ ^(template|validate)$ && $word =~ ^[a-z-]+$ ]]; then
      "$SHIPIT_BIN" template "$word" >/dev/null 2>&1 || { echo "$file: no form: shipit $cmd $word"; bad=1; }
    fi
  done < <(tool_spans "$root")
  [[ $total -ge 20 ]] || { echo "fewer than 20 shipit commands named in skills and role files"; bad=1; }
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

# check_if_missing: every numbered step of shipit-review that runs a shipit command says what to do without it.
check_if_missing() {
  local root=$1 file line count=0 bad=0
  five_skills "$root" || return 1
  file=$(skill_file "$root" shipit-review)
  while IFS= read -r line; do
    [[ $line == *'`shipit '* ]] || continue
    count=$((count + 1))
    [[ $line == *'If missing:'* ]] || { echo "shipit-review: a tool step without If missing: ${line:0:60}"; bad=1; }
  done < <(section "$file" Steps | grep -E '^[0-9]+\. ' || true)
  [[ $count -ge 3 ]] || { echo "shipit-review: fewer than three tool steps"; bad=1; }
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
      role=$(tr -d '`' <<<"$span")
      role=${role#shipit:}
      [[ $role == shipit* ]] && continue
      total=$((total + 1))
      [[ -f $root/agents/$role.md ]] || { echo "$name: role without an agent file: $role"; bad=1; }
    done < <(grep -oE '`shipit:[a-z-]+`' "$file" || true)
  done
  [[ $total -ge 1 ]] || { echo "no role in any skill"; bad=1; }
  return "$bad"
}

# check_named_roles: a step that starts an agent names its role.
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

check_docs_name_skills() {
  local root=$1 word bad=0
  five_skills "$root" || return 1
  # shellcheck disable=SC2046
  for word in $(grep -ohE 'shipit-[a-z]+(-[a-z]+)*' "$root/README.md" "$root"/docs/*.md | sort -u); do
    [[ $word == shipit-branch || $word == shipit-makers || $word == shipit-build || $word == shipit-stopped || $word == shipit-repo || -d $root/skills/$word ]] || { echo "a doc names a skill that does not exist: $word"; bad=1; }
  done
  return "$bad"
}

# check_claim_lists: every skill that makes a report or a review names the three lists of a claim.
check_claim_lists() {
  local root=$1 name file found bad=0
  five_skills "$root" || return 1
  for name in shipit-review shipit-slice shipit-roadmap shipit-test-drive; do
    file=$(skill_file "$root" "$name")
    found=$(grep -E 'Verified' "$file" | grep -E 'Inferred' | grep -cE 'Unverifiable' || true)
    [[ $found -ge 1 ]] || { echo "$name: no line names Verified, Inferred and Unverifiable"; bad=1; }
  done
  return "$bad"
}

# has_all <text> <phrase>...: succeeds when the text holds every phrase.
has_all() {
  local text=$1 phrase
  shift
  for phrase in "$@"; do
    grep -qF -- "$phrase" <<<"$text" || return 1
  done
}

# check_plain_forms: the five plain forms have no template, so no text runs the tool on them, and
# the texts that give their shape still name its parts.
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
  for name in shipit shipit-roadmap shipit-review; do
    found=0
    while IFS= read -r line; do
      has_all "$line" '[project · slice · phase]' What Context Recommendation Next 'stands on its own' && found=1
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

# check_validate_named: the roles that fill a checked form (the planner and the two reviewers; the tester
# gets the command from its skill) name `shipit validate`, so they fix the form before they answer.
check_validate_named() {
  local root=$1 file bad=0
  for file in plan-reviewer work-reviewer planner; do
    grep -qF 'shipit validate' "$root/agents/$file.md" || { echo "agents/$file.md: does not name shipit validate"; bad=1; }
  done
  return "$bad"
}

# has_tool <agent file> <tool>: an agent file with no tools line has every tool.
has_tool() {
  local tools
  tools=$(grep '^tools:' "$1" || true)
  [[ -z $tools || $tools == *"$2"* ]]
}

# shared_files <root> <kind>: the files that must hold the shared paragraph of that kind. shipit-slice is not one:
# its one reader, the slice lead, loads shipit-review with it (claude-plugin.bats holds that), and it says so. A role
# file that loads a skill that holds the paragraph needs none of its own.
shared_files() {
  local root=$1 kind=$2 file
  case $kind in
    form)
      printf '%s\n' "$root"/skills/{shipit,shipit-roadmap,shipit-review,shipit-test-drive}/SKILL.md
      for file in "$root"/agents/*.md; do has_tool "$file" Bash && ! grep -qE '^  - shipit:(shipit|shipit-roadmap|shipit-review|shipit-test-drive)$' "$file" && echo "$file"; done
      ;;
    write)
      for file in "$root"/agents/*.md; do has_tool "$file" Write && echo "$file"; done
      ;;
    # not the maker: it runs the program of its worktree, by a line of its own
    program) printf '%s\n' "$root"/agents/{plan-reviewer,work-reviewer,planner}.md ;;
    wait) printf '%s\n' "$root"/skills/{shipit,shipit-roadmap,shipit-review}/SKILL.md ;;
    owner | decision) printf '%s\n' "$root"/skills/{shipit,shipit-roadmap,shipit-review}/SKILL.md "$root/agents/planner.md" ;;
    scout) printf '%s\n' "$root"/skills/{shipit-roadmap,shipit-slice}/SKILL.md ;;
    store) printf '%s\n' "$root"/skills/{shipit-roadmap,shipit-review}/SKILL.md ;;
  esac
}

# shared_text <file> <kind> <line start>: the shared paragraph of that kind in the file: the first line that
# starts so; for the scout question its sentences; for the store its section. A role file is one folder
# less deep than a skill, so its link to docs/ is read as a skill writes it.
shared_text() {
  case $2 in
    scout) grep -oE 'Background facts: .*read the source yourself\.' "$1" | head -n 1 || true ;;
    store) section "$1" 'Store files' ;;
    *) awk -v start="$3" 'index($0, start) == 1 { if (FILENAME ~ /\/agents\/[^\/]*$/) gsub(/\(\.\.\/docs\//, "(../../docs/"); print; exit }' "$1" ;;
  esac
}

# check_shared: a paragraph that many files hold is the same in all of them, and each file that needs it has it.
check_shared() {
  local root=$1 kind start file text ref first bad=0
  five_skills "$root" || return 1
  while IFS='|' read -r kind start; do
    ref=
    while IFS= read -r file; do
      text=$(shared_text "$file" "$kind" "$start")
      [[ -n $text ]] || { echo "${file#"$root"/}: no $kind paragraph"; bad=1; continue; }
      if [[ -z $ref ]]; then
        ref=$text
        first=$file
      elif [[ $text != "$ref" ]]; then
        echo "${file#"$root"/}: the $kind paragraph differs from ${first#"$root"/}"
        bad=1
      fi
    done < <(shared_files "$root" "$kind")
  done <<'EOF'
form|Run each command alone
write|Write and edit files
program|Run the project's program
wait|A background agent
owner|Questions to the owner
decision|A `decision-point` is plain text
scout|
store|
EOF
  grep -qF "Run the project's program as \`cd .shipit/wt/<goal>/<slice> && ./<program> <args>\`" "$root/agents/maker.md" || { echo "agents/maker.md: no program line for its worktree"; bad=1; }
  grep -qF 'are those of `shipit-review`, loaded with this skill' "$(skill_file "$root" shipit-slice)" || { echo "shipit-slice: does not say where its shared rules are"; bad=1; }
  while IFS= read -r file; do
    shared_text "$file" decision 'A `decision-point` is plain text' | grep -qF '```example' || { echo "${file#"$root"/}: the decision-point paragraph has no example block"; bad=1; }
  done < <(shared_files "$root" decision)
  return "$bad"
}

# check_word_limits: each skill and role file is within its word limit, and has one.
check_word_limits() {
  local root=$1 entry file limit count bad=0
  for entry in "${WORD_LIMITS[@]}"; do
    file=${entry%%:*}
    limit=${entry##*:}
    count=$(wc -w <"$root/$file")
    [[ $count -le $limit ]] || { echo "$file: $count words, over the limit of $limit"; bad=1; }
  done
  for file in "$root"/skills/*/SKILL.md "$root"/agents/*.md; do
    [[ " ${WORD_LIMITS[*]} " == *" ${file#"$root"/}:"* ]] || { echo "${file#"$root"/}: no word limit"; bad=1; }
  done
  return "$bad"
}

# check_line_words: no line of a skill or role file holds more than MAX_LINE_WORDS words: a long line is split into steps.
check_line_words() {
  local root=$1 file n words bad=0
  for file in "$root"/skills/*/SKILL.md "$root"/agents/*.md; do
    while IFS=: read -r n words; do
      echo "${file#"$root"/}:$n: $words words in one line, over $MAX_LINE_WORDS"
      bad=1
    done < <(awk -v max="$MAX_LINE_WORDS" 'NF > max { print NR ":" NF }' "$file")
  done
  return "$bad"
}

# check_stays_small: the roadmap skill, its form and the plan reviewer all name the line of a small slice that stays small.
check_stays_small() {
  local root=$1 file bad=0
  five_skills "$root" || return 1
  for file in skills/shipit-roadmap/SKILL.md data/templates/roadmap.md agents/plan-reviewer.md; do
    grep -qF 'stays small' "$root/$file" || { echo "$file: no stays small line"; bad=1; }
  done
  return "$bad"
}

# check_drafts_in_project: no text names a /tmp/shipit folder; each skill that drafts names its folder inside the
# project, and the test drive's folder is not the drafts folder.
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
  if grep -qF '.shipit/td/' "$(skill_file "$root" shipit-test-drive)"; then echo "shipit-test-drive: names the drafts folder"; bad=1; fi
  return "$bad"
}

# check_no_stale: no skill names a path under .git/, a 0.1.0 rank rule or a removed way to run slices, the
# roadmap skill never starts a slice, shipit-slice names the start only in a numbered step, and a single slice
# is a wave of one.
check_no_stale() {
  local root=$1 name rule bad=0
  five_skills "$root" || return 1
  if grep -rnF '.git/' "$root/skills"; then bad=1; fi
  for name in "${SKILL_NAMES[@]}"; do
    rule=$(grep -oE 'agents\.tiers|agents\.effort_cap|--fresh|@<tier>|stand.in|\btiers?\b|one session per slice|slice session|three ways|session-name <goal> <slice>' "$(skill_file "$root" "$name")" | head -1 || true)
    [[ -z $rule ]] || { echo "$name: names a removed rule: $rule"; bad=1; }
  done
  if grep -nE 'shipit[[:space:]]+start' "$(skill_file "$root" shipit-roadmap)"; then
    echo "shipit-roadmap: a line names shipit start"
    bad=1
  fi
  if grep -E 'shipit[[:space:]]+start' "$(skill_file "$root" shipit-slice)" | grep -qvE '^[0-9]+\. '; then
    echo "shipit-slice: a line that is not a numbered step names shipit start"
    bad=1
  fi
  grep -qF 'a single slice is a wave of one' "$(skill_file "$root" shipit-roadmap)" || { echo "shipit-roadmap: a single slice is not a wave of one"; bad=1; }
  return "$bad"
}

# check_setup_read: a skill reads the setup with shipit setup, which picks the committed or the private
# one: no line names the setup file together with HEAD, and each skill that reads the setup names
# shipit setup.
check_setup_read() {
  local root=$1 name bad=0
  five_skills "$root" || return 1
  for name in "${SKILL_NAMES[@]}"; do
    if grep -F '.config/shipit.toml' "$(skill_file "$root" "$name")" | grep -qF 'HEAD'; then
      echo "$name: a line reads the setup file at HEAD"
      bad=1
    fi
  done
  for name in shipit shipit-slice shipit-roadmap shipit-review; do
    grep -qF 'shipit setup' "$(skill_file "$root" "$name")" || { echo "$name: does not name shipit setup"; bad=1; }
  done
  return "$bad"
}

# check_slice_roles: the main lead starts slice leads in the background and no other agent of a slice; a slice lead starts
# the planner and every other agent of its slice with run_in_background: false, and waits when a call only launched one,
# with Poll or by ending its turn (an interactive session ignores the false). A slice lead may hand its slice to a fresh
# one, so its file and its skill name that ending and the roadmap skill says what the main lead does on it.
check_slice_roles() {
  local root=$1 file roadmap=skills/shipit-roadmap/SKILL.md want bad=0
  five_skills "$root" || return 1
  for file in agents/slice.md skills/shipit-slice/SKILL.md; do
    for want in 'shipit:planner' 'run_in_background: false' 'only says the agent was launched' 'Poll' 'waiting on <agents>'; do
      grep -qF "$want" "$root/$file" || { echo "$file: does not name $want"; bad=1; }
    done
    if grep -qF 'run_in_background: true' "$root/$file"; then echo "$file: starts an agent in the background"; bad=1; fi
  done
  for want in 'shipit:slice' 'agents.roles.slice_lead' 'run_in_background: true' 'waiting on <agents>'; do
    grep -qF "$want" "$root/$roadmap" || { echo "$roadmap: does not name $want"; bad=1; }
  done
  for file in agents/slice.md skills/shipit-slice/SKILL.md "$roadmap"; do
    grep -q '^- \*\*next phase\*\*:' "$root/$file" || { echo "$file: has no **next phase** item"; bad=1; }
  done
  for want in 'Then end as **next phase**.' 'end as **next phase** before the maker'; do
    grep -qF "$want" "$root/skills/shipit-slice/SKILL.md" || { echo "skills/shipit-slice/SKILL.md: does not name $want"; bad=1; }
  done
  for want in 'shipit:planner' 'shipit:maker' 'shipit:work-reviewer'; do
    if grep -qF "$want" "$root/$roadmap"; then echo "$roadmap: names $want, which a slice lead starts"; bad=1; fi
  done
  return "$bad"
}

# check_status_named: a file that leans on the `main lead:` line also names `shipit status`, which prints it.
check_status_named() {
  local root=$1 file bad=0
  five_skills "$root" || return 1
  for file in "$root"/skills/*/SKILL.md "$root"/agents/*.md; do
    if grep -qF 'main lead:' "$file" && ! grep -qF 'shipit status' "$file"; then
      echo "${file#"$root"/}: names the main lead: line but not shipit status"
      bad=1
    fi
  done
  return "$bad"
}

@test "skills: a skill reads the setup with shipit setup, never as the file at HEAD" {
  holds check_setup_read
  appended check_setup_read skills/shipit-slice/SKILL.md 'Run `git show HEAD:.config/shipit.toml`.' "shipit-slice: a line reads the setup file at HEAD"
  broken check_setup_read skills/shipit-roadmap/SKILL.md 's/shipit setup/shipit settings/g' "shipit-roadmap: does not name shipit setup"
}

@test "skills: a file that names the main lead: line also names the command that prints it" {
  holds check_status_named
  broken check_status_named agents/slice.md 's/shipit status/shipit state/g' "agents/slice.md: names the main lead: line but not shipit status"
}

@test "skills: the main lead starts the slice leads, and a slice lead starts every agent of its slice" {
  holds check_slice_roles
  broken check_slice_roles agents/slice.md 's/shipit:planner/planner/g' "agents/slice.md: does not name shipit:planner"
  broken check_slice_roles skills/shipit-slice/SKILL.md 's/run_in_background: false/run_in_background: true/' "skills/shipit-slice/SKILL.md: starts an agent in the background"
  broken check_slice_roles agents/slice.md 's/waiting on <agents>/done/g' "agents/slice.md: does not name waiting on <agents>"
  broken check_slice_roles agents/slice.md 's/ When it only says the agent was launched,.*Wait again while a result is missing\.//' "agents/slice.md: does not name"
  broken check_slice_roles agents/slice.md 's/with your `Poll` tool, inside your turn; without one, /by /' "agents/slice.md: does not name Poll"
  broken check_slice_roles skills/shipit-roadmap/SKILL.md 's/agents\.roles\.slice_lead/agents.roles.planner/g' "skills/shipit-roadmap/SKILL.md: does not name agents.roles.slice_lead"
  appended check_slice_roles skills/shipit-roadmap/SKILL.md 'Start `shipit:maker`.' "skills/shipit-roadmap/SKILL.md: names shipit:maker, which a slice lead starts"
  broken check_slice_roles agents/slice.md '/^- \*\*next phase\*\*:/d' "agents/slice.md: has no **next phase** item"
  broken check_slice_roles skills/shipit-slice/SKILL.md '/^- \*\*next phase\*\*:/d' "skills/shipit-slice/SKILL.md: has no **next phase** item"
  broken check_slice_roles skills/shipit-roadmap/SKILL.md '/^- \*\*next phase\*\*:/d' "skills/shipit-roadmap/SKILL.md: has no **next phase** item"
  broken check_slice_roles skills/shipit-slice/SKILL.md 's/end as \*\*next phase\*\* before the maker/start the maker/' "skills/shipit-slice/SKILL.md: does not name end as **next phase** before the maker"
  broken check_slice_roles skills/shipit-slice/SKILL.md 's/ Then end as \*\*next phase\*\*\.//' "skills/shipit-slice/SKILL.md: does not name Then end as **next phase**."
}

@test "skills: the five skills exist, each named by its folder" {
  holds check_frontmatter
  broken check_frontmatter skills/shipit-slice/SKILL.md 's/^name: shipit-slice$/name: shipit-slices/' "shipit-slice: name is not the folder name"
  broken check_frontmatter skills/shipit/SKILL.md '0,/^description: /s/^description: /description: <b> /' "shipit: angle bracket in the description"
  broken check_frontmatter agents/planner.md '0,/^description: /s/^description: /description: a: /' "agents/planner.md: description needs double quotes"
  broken check_frontmatter skills/shipit-roadmap/SKILL.md 's/^argument-hint: "\[goal\]"$/argument-hint: [goal]/' "skills/shipit-roadmap/SKILL.md: argument-hint needs double quotes"
  broken check_frontmatter agents/planner.md 's/^description: .*/description: "a \\ b"/' "agents/planner.md: description has a bare double quote or backslash inside its quotes"
  broken check_frontmatter skills/shipit-roadmap/SKILL.md 's/^argument-hint: .*/argument-hint: #goal/' "skills/shipit-roadmap/SKILL.md: argument-hint needs double quotes"
  broken check_frontmatter skills/shipit-roadmap/SKILL.md 's/^argument-hint: .*/argument-hint:  [goal]/' "skills/shipit-roadmap/SKILL.md: argument-hint needs double quotes"
  broken check_frontmatter agents/planner.md 4d "agents/planner.md: frontmatter does not open and close with ---"
}

@test "skills: each skill has its parts in order, each outcome says Next, and the steps number 1 to N" {
  holds check_shape
  broken check_shape skills/shipit-roadmap/SKILL.md 's/^## Effects$/## Allowed/' "shipit-roadmap: ## Effects appears 0 times"
  broken check_shape skills/shipit/SKILL.md '/^## Outcomes$/,/^## Steps$/s/ Next: / Then: /' "shipit: outcome without Next:"
  broken check_shape skills/shipit-review/SKILL.md 's/^3\. /X. /' "shipit-review: step 4 comes where step 3 should"
}

@test "skills: each output is a form the tool prints, and each of its outcomes has a line" {
  holds check_outputs
  broken check_outputs skills/shipit-test-drive/SKILL.md 's/^- \*\*pass\*\*:/- **passed**:/' "shipit-test-drive: no outcome item for pass"
}

@test "skills: every shipit command, flag, log verb and form that a skill or role file names is the tool's" {
  holds check_tool_names
  appended check_tool_names skills/shipit/SKILL.md 'Run `shipit nosuch`.' "skills/shipit/SKILL.md: no such command: shipit nosuch"
  appended check_tool_names agents/maker.md 'Run `shipit store put x --nope`.' "agents/maker.md: shipit store does not accept --nope"
  appended check_tool_names skills/shipit-slice/SKILL.md 'Run `shipit log <slice> nosuchverb`.' "shipit log has no verb nosuchverb"
  appended check_tool_names skills/shipit-slice/SKILL.md 'Run `shipit validate nosuchform x.md`.' "no form: shipit validate nosuchform"
  appended check_tool_names skills/shipit-slice/SKILL.md 'Run `shipit help nosuch`.' "no such command: shipit nosuch"
}

@test "skills: model advice and machine facts have their steps, and the review gives a fallback for each tool step" {
  holds check_advice_and_machine
  broken check_advice_and_machine skills/shipit-test-drive/SKILL.md 's/shipit doctor/shipit status/g' "shipit-test-drive: no shipit doctor"
  holds check_if_missing
  broken check_if_missing skills/shipit-review/SKILL.md '/^6\. /s/If missing:/If absent:/' "shipit-review: a tool step without If missing:"
}

@test "skills: every relative link names a file of the plugin" {
  holds check_links
  appended check_links skills/shipit/SKILL.md 'See ../../docs/nothing.md.' "shipit: link to a missing file: ../../docs/nothing.md"
}

@test "skills: every role a skill starts has an agent file, and a step that starts an agent names its role" {
  holds check_roles_have_files
  appended check_roles_have_files skills/shipit/SKILL.md 'Start `shipit:nobody`.' "shipit: role without an agent file: nobody"
  holds check_named_roles
  broken check_named_roles skills/shipit-review/SKILL.md '/^## Steps$/,$s/^5\. Start the `shipit:work-reviewer` agents/5. Start the reviewer agents/' "shipit-review: a start line without a named role"
}

@test "skills: the docs name only skills that exist" {
  holds check_docs_name_skills
  appended check_docs_name_skills README.md 'Run shipit-nothing.' "a doc names a skill that does not exist: shipit-nothing"
}

@test "skills: every report and review splits verified, inferred and unverifiable claims" {
  holds check_claim_lists
  broken check_claim_lists skills/shipit-test-drive/SKILL.md 's/Unverifiable/Unknown/g' "shipit-test-drive: no line names Verified, Inferred and Unverifiable"
}

@test "skills: no text runs the tool on a plain form, and each plain form names its parts" {
  holds check_plain_forms
  appended check_plain_forms agents/scout.md 'Then run `shipit validate scout-report out.md`.' "agents/scout.md:"
  broken check_plain_forms skills/shipit-review/SKILL.md 's/Recommendation/Advice/g' "shipit-review: does not name the parts of a decision-point"
  broken check_plain_forms skills/shipit-roadmap/SKILL.md 's/stands on its own/is clear/' "shipit-roadmap: does not name the parts of a decision-point"
  broken check_plain_forms agents/scout.md 's/(source: /(from: /g' "agents/scout.md: does not name the parts of its report"
  broken check_plain_forms skills/shipit-slice/SKILL.md 's/who found it/who saw it/g' "shipit-slice: does not name the parts of a known issue"
}

@test "skills: each role that fills a checked form names shipit validate" {
  holds check_validate_named
  broken check_validate_named agents/planner.md 's/shipit validate/shipit check/' "agents/planner.md: does not name shipit validate"
  broken check_validate_named agents/work-reviewer.md 's/shipit validate/shipit check/g' "agents/work-reviewer.md: does not name shipit validate"
  broken check_validate_named agents/plan-reviewer.md 's/shipit validate/shipit check/g' "agents/plan-reviewer.md: does not name shipit validate"
}

@test "skills: the paragraphs that many files hold are the same in every file that needs them" {
  holds check_shared
  broken check_shared skills/shipit-review/SKILL.md 's/^Run each command alone/Run each command on its own/' "skills/shipit-review/SKILL.md: no form paragraph"
  broken check_shared agents/tester.md 's/shipit:shipit-test-drive/shipit:shipit-slice/' "agents/tester.md: no form paragraph"
  broken check_shared agents/scout.md 's/^Run each command alone in its own Bash call/Run each command alone in a Bash call/' "agents/scout.md: the form paragraph differs from "
  broken check_shared skills/shipit-review/SKILL.md 's/^- Read with /- Read it with /' "skills/shipit-review/SKILL.md: the store paragraph differs from "
  broken check_shared skills/shipit-slice/SKILL.md 's/, loaded with this skill//' "shipit-slice: does not say where its shared rules are"
  broken check_shared skills/shipit-slice/SKILL.md 's/with no turn limit/with no limit/' "skills/shipit-slice/SKILL.md: the scout paragraph differs from "
  broken check_shared agents/work-reviewer.md "s/^Run the project's program as/Run the program as/" "agents/work-reviewer.md: no program paragraph"
  broken check_shared agents/maker.md "s/^Run the project's program as .*/Run the project's program./" "agents/maker.md: no program line for its worktree"
  broken check_shared skills/shipit/SKILL.md 's/```` ```example ```` block/block/' "skills/shipit/SKILL.md: the decision-point paragraph has no example block"
}

@test "skills: each skill and role file is within its word limit, and a long line is split" {
  local copy=$BATS_TEST_TMPDIR/long
  holds check_word_limits
  holds check_line_words
  copy_plugin "$copy"
  yes word | head -n 3000 | tr '\n' ' ' >>"$copy/skills/shipit-slice/SKILL.md"
  run check_word_limits "$copy"
  [ "$status" -eq 1 ]
  [[ $output =~ skills/shipit-slice/SKILL.md:\ [0-9]+\ words,\ over\ the\ limit\ of\ [0-9]+ ]]
  run check_line_words "$copy"
  [ "$status" -eq 1 ]
  [[ $output == *"skills/shipit-slice/SKILL.md:"*" words in one line, over $MAX_LINE_WORDS"* ]]
  printf 'x\n' >"$copy/agents/extra.md"
  run check_word_limits "$copy"
  [[ $output == *"agents/extra.md: no word limit"* ]]
}

@test "skills: a review outside a slice may have a fix round, so its path waits for the last one" {
  run ! grep -F 'Outside a slice there is one round' "$SHIPIT_SRC/skills/shipit-review/SKILL.md"
}

@test "skills: no list item is joined into the line before it" {
  run git -C "$SHIPIT_SRC" grep -n -E '[^ ]   - ' -- skills agents
  [ "$status" -eq 1 ]
}

@test "skills: a small slice that stays small says why, and the skill, the form and the plan reviewer name that line" {
  holds check_stays_small
  broken check_stays_small data/templates/roadmap.md 's/stays small/stays little/g' "data/templates/roadmap.md: no stays small line"
}

# step_of <file> <n>: the numbered step n under "## Steps", with the lines below it.
step_of() {
  section "$1" Steps | awk -v n="$2. " '/^[0-9]+\. / { on = index($0, n) == 1 } on'
}

# names_each <label> <text> <phrase>...: prints a line for each phrase the text does not hold.
names_each() {
  local label=$1 text=$2 phrase bad=0
  shift 2
  for phrase in "$@"; do
    grep -qF -- "$phrase" <<<"$text" || { echo "$label: does not name $phrase"; bad=1; }
  done
  return "$bad"
}

# check_short_update: a start refused for changed files does not stop the slice: step 2 has the build plan updated and,
# on a full slice, what changed in it reviewed; the planner and the plan reviewer know both ends of it.
check_short_update() {
  local root=$1 bad=0
  five_skills "$root" || return 1
  names_each "shipit-slice step 2" "$(step_of "$(skill_file "$root" shipit-slice)" 2)" \
    'the short update, not **stopped**' '`shipit:planner`' 'sets `commit` to the new id' '`shipit:plan-reviewer` reads only what changed' || bad=1
  names_each agents/planner.md "$(cat "$root/agents/planner.md")" '`## Files`' 'not there yet' 'an update' || bad=1
  names_each agents/plan-reviewer.md "$(cat "$root/agents/plan-reviewer.md")" '`## Files`' 'an update' || bad=1
  return "$bad"
}

@test "skills: a build plan whose files changed gets a short update before the start" {
  holds check_short_update
  broken check_short_update skills/shipit-slice/SKILL.md 's/the short update, not \*\*stopped\*\*/end as **stopped**/' "shipit-slice step 2: does not name the short update, not **stopped**"
  broken check_short_update skills/shipit-slice/SKILL.md '/^2\. /,/^3\. /s/`shipit:plan-reviewer` reads only what changed/nobody reads it/' "shipit-slice step 2: does not name \`shipit:plan-reviewer\` reads only what changed"
  broken check_short_update agents/planner.md 's/^Given an update/Given one/' "agents/planner.md: does not name an update"
}

# check_stacked: a slice can be made on the open branch of the one it follows; the slice lead gives the maker the commit it
# stands on, waits for that merge and moves the slice, and the review compares with that commit.
check_stacked() {
  local root=$1 bad=0
  five_skills "$root" || return 1
  names_each "shipit-slice step 2" "$(step_of "$(skill_file "$root" shipit-slice)" 2)" \
    'made on <branch>' 'stands_on.commit' || bad=1
  names_each "shipit-slice step 7" "$(step_of "$(skill_file "$root" shipit-slice)" 7)" \
    'Next: wait for <slices> to ship' 'shipit onto-base' '--leave-conflict' || bad=1
  names_each "shipit-review Inputs" "$(section "$(skill_file "$root" shipit-review)" Inputs)" 'stands_on' || bad=1
  names_each "shipit-roadmap How slices run" "$(section "$(skill_file "$root" shipit-roadmap)" 'How slices run')" \
    'may name slices to make on that one' || bad=1
  return "$bad"
}

@test "skills: a slice made on another waits for that merge, moves, is checked again, and is reviewed from the commit it stands on" {
  holds check_stacked
  broken check_stacked skills/shipit-slice/SKILL.md 's/stands_on\.commit/the base/g' "shipit-slice step 2: does not name stands_on.commit"
  broken check_stacked skills/shipit-slice/SKILL.md 's/--leave-conflict//g' "shipit-slice step 7: does not name --leave-conflict"
  broken check_stacked skills/shipit-review/SKILL.md 's/stands_on/the record/g' "shipit-review Inputs: does not name stands_on"
}

# check_plans_first: the roadmap skill has one slice lead for each slice, also one that waits, write its build plan
# only, and the slice lead ends there.
check_plans_first() {
  local root=$1 bad=0
  five_skills "$root" || return 1
  names_each "shipit-roadmap step 9" "$(step_of "$(skill_file "$root" shipit-roadmap)" 9 | grep -- '- Build plans:')" \
    '`shipit:slice` for each slice, also for one that waits' '"build plan only"' '`agents.parallel.slices`' || bad=1
  names_each "shipit-slice outcomes" "$(section "$(skill_file "$root" shipit-slice)" Outcomes)" '- **build plan ready**:' || bad=1
  names_each "shipit-slice step 1" "$(step_of "$(skill_file "$root" shipit-slice)" 1)" 'end here as **build plan ready**' || bad=1
  names_each agents/slice.md "$(cat "$root/agents/slice.md")" '- **build plan ready**:' || bad=1
  return "$bad"
}

@test "skills: after the roadmap is approved, one slice lead for each slice writes its build plan only" {
  holds check_plans_first
  broken check_plans_first skills/shipit-roadmap/SKILL.md 's/, also for one that waits//' "shipit-roadmap step 9: does not name"
  broken check_plans_first skills/shipit-slice/SKILL.md 's/end here as \*\*build plan ready\*\*/go on/' "shipit-slice step 1: does not name end here as **build plan ready**"
  broken check_plans_first agents/slice.md '/^- \*\*build plan ready\*\*:/d' "agents/slice.md: does not name - **build plan ready**:"
}

# check_facts_file: one scout, which can write, makes the facts file, and the planner of each slice gets it.
check_facts_file() {
  local root=$1 facts='.shipit/td/<goal>/facts.md' bad=0
  five_skills "$root" || return 1
  names_each "shipit-roadmap step 9" "$(step_of "$(skill_file "$root" shipit-roadmap)" 9 | grep -- '- Facts:')" \
    'one `shipit:scout`' "$facts" || bad=1
  names_each "shipit-slice step 1" "$(step_of "$(skill_file "$root" shipit-slice)" 1)" "$facts" || bad=1
  names_each agents/planner.md "$(cat "$root/agents/planner.md")" 'facts.md' || bad=1
  has_tool "$root/agents/scout.md" Write || { echo "agents/scout.md: cannot write the facts file"; bad=1; }
  return "$bad"
}

@test "skills: one scout writes the facts file, and every planner gets it" {
  holds check_facts_file
  broken check_facts_file skills/shipit-roadmap/SKILL.md '/^   - Facts:/d' "shipit-roadmap step 9: does not name one"
  broken check_facts_file agents/scout.md '/^tools:/s/, Write//' "agents/scout.md: cannot write the facts file"
  broken check_facts_file agents/planner.md 's/facts\.md/facts/g' "agents/planner.md: does not name facts.md"
}

# check_cross_check: one plan reviewer reads all build plans before a slice is made.
check_cross_check() {
  local root=$1 bad=0
  five_skills "$root" || return 1
  names_each "shipit-roadmap step 9" "$(step_of "$(skill_file "$root" shipit-roadmap)" 9)" \
    'one `shipit:plan-reviewer`' '.shipit/td/<goal>/cross-check.md' 'No slice is made before the cross-check approves' || bad=1
  names_each agents/plan-reviewer.md "$(cat "$root/agents/plan-reviewer.md")" 'all build plans of a goal' || bad=1
  return "$bad"
}

@test "skills: one plan reviewer checks that all build plans agree before a slice is made" {
  holds check_cross_check
  broken check_cross_check skills/shipit-roadmap/SKILL.md '/No slice is made before/d' "shipit-roadmap step 9: does not name No slice is made before the cross-check approves"
  broken check_cross_check agents/plan-reviewer.md 's/all build plans of a goal/a build plan/' "agents/plan-reviewer.md: does not name all build plans of a goal"
}

# check_questions_together: the questions of the build plans come after the last build plan and before the cross-check,
# and the two other texts that say to ask at once name that hold.
check_questions_together() {
  local root=$1 roadmap order bad=0
  five_skills "$root" || return 1
  roadmap=$(skill_file "$root" shipit-roadmap)
  order=$(step_of "$roadmap" 9 | grep -oE '^   - (Build plans|Questions|Cross-check):' | tr -d '\n')
  [[ $order == '   - Build plans:   - Questions:   - Cross-check:' ]] || { echo "shipit-roadmap step 9: the questions are not between the build plans and the cross-check"; bad=1; }
  names_each "shipit-roadmap step 9" "$(step_of "$roadmap" 9 | grep -- '- Questions:')" \
    'Ask nothing while a build plan is being written' 'together, before any code' || bad=1
  names_each "shipit-roadmap blocked" "$(section "$roadmap" 'How slices run' | grep -- '- \*\*blocked\*\*:')" 'before the first start waits for step 9' || bad=1
  names_each "shipit step 4" "$(step_of "$(skill_file "$root" shipit)" 4)" 'before the first start waits for `shipit-roadmap` step 9' || bad=1
  return "$bad"
}

@test "skills: the questions of all build plans are asked together, before any code" {
  holds check_questions_together
  broken check_questions_together skills/shipit-roadmap/SKILL.md '/^   - Questions:/d' "shipit-roadmap step 9: the questions are not between the build plans and the cross-check"
  broken check_questions_together skills/shipit-roadmap/SKILL.md '/^- \*\*blocked\*\*:/s/waits for step 9/is asked/' "shipit-roadmap blocked: does not name before the first start waits for step 9"
  broken check_questions_together skills/shipit/SKILL.md '/^4\. /s/waits for `shipit-roadmap` step 9/is asked/' "shipit step 4: does not name before the first start waits for"
}

# check_merges_last: a slice that merges last ends as stopped while it waits, and every list of reasons to stop says so; the pack names the line.
check_merges_last() {
  local root=$1 file bad=0
  for file in agents/slice.md skills/shipit-slice/SKILL.md skills/shipit-roadmap/SKILL.md; do
    grep -qF 'waits for <slices> to merge' "$root/$file" || { echo "$file: no waits for <slices> to merge"; bad=1; }
  done
  grep -qF '<slice> merges last: <why>' "$root/data/packs/domain/coding.md" || { echo "data/packs/domain/coding.md: no merges last line"; bad=1; }
  return "$bad"
}

@test "skills: a slice that merges last stops while it waits, and the lists of reasons to stop and the pack agree" {
  holds check_merges_last
  broken check_merges_last agents/slice.md 's/waits for <slices> to merge/waits/' "agents/slice.md: no waits for <slices> to merge"
  broken check_merges_last skills/shipit-slice/SKILL.md 's/waits for <slices> to merge/waits/g' "skills/shipit-slice/SKILL.md: no waits for <slices> to merge"
  broken check_merges_last skills/shipit-roadmap/SKILL.md 's/waits for <slices> to merge/waits/' "skills/shipit-roadmap/SKILL.md: no waits for <slices> to merge"
  broken check_merges_last data/packs/domain/coding.md 's/merges last/merges late/g' "data/packs/domain/coding.md: no merges last line"
}

@test "skills: every drafts and test-drive folder is inside the project, and the two are apart" {
  holds check_drafts_in_project
  appended check_drafts_in_project skills/shipit-slice/SKILL.md 'Make it with `mktemp -d /tmp/shipit.XXXXXX`.' "under /tmp/shipit"
  broken check_drafts_in_project skills/shipit-test-drive/SKILL.md 's|\.shipit/drive/|.shipit/x/|g' "shipit-test-drive: no folder under .shipit/drive/"
  appended check_drafts_in_project skills/shipit-test-drive/SKILL.md 'Draft in `.shipit/td/x`.' "shipit-test-drive: names the drafts folder"
}

@test "skills: no skill names a path under .git/ or a removed rule, and a slice starts only in a numbered step of shipit-slice" {
  holds check_no_stale
  appended check_no_stale skills/shipit/SKILL.md 'cp x .git/shipit/y' ".git/shipit/y"
  appended check_no_stale skills/shipit-slice/SKILL.md '- `agents.effort_cap`' "shipit-slice: names a removed rule: agents.effort_cap"
  appended check_no_stale skills/shipit-roadmap/SKILL.md '3. one session per slice: you open 2 sessions now' "shipit-roadmap: names a removed rule: one session per slice"
  broken check_no_stale skills/shipit-roadmap/SKILL.md 's/^Never: write code/Never: run `shipit start`, write code/' "shipit-roadmap: a line names shipit start"
  broken check_no_stale skills/shipit-slice/SKILL.md 's/^- \*\*blocked\*\*: /- **blocked**: run `shipit start <slice>` first. /' "shipit-slice: a line that is not a numbered step names shipit start"
}
