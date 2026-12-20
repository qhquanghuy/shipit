#!/usr/bin/env bats

bats_require_minimum_version 1.5.0
load helpers
load claude-helpers

SKILLS=$SHIPIT_SRC/skills

# fill <text>: the placeholders of a skill replaced by sample values.
fill() {
  sed -e 's/<goal>/v1/g' -e 's/<slice>/demo/g' -e 's/<n>/1/g' -e 's/<base>/main/g' \
    -e 's|<branch>|slice/v1/demo|g' -e 's|<file>|notes/a.md|g' -e 's|<path>|src/a.rs|g' \
    -e 's/<name>/sample/g' -e 's/<program>/greet.sh/g' -e 's/<[^>]*>/x/g' <<<"$1"
}

@test "claude skills: the plugin lists the five skills" {
  command -v claude >/dev/null || skip "claude is not on the PATH"
  local name
  run claude plugin validate "$SHIPIT_SRC"
  [ "$status" -eq 0 ]
  for name in shipit shipit-roadmap shipit-slice shipit-test-drive shipit-review; do
    grep -qF "skills: shipit:$name" <<<"$output" || { echo "not listed: $name"; return 1; }
  done
}


# forbidden_text <skills dir>: one line for each thing a skill must never say, in a code span or out
# of one, with any whitespace between the words: a merge that is not exactly the fast-forward of the local base, a skipped hook, or a push that is not
# exactly the slice push or the plain push (the form, then the end of the span, a comma, a stop or the end of the line; no option between git and push).
forbidden_text() {
  local dir=$1 pattern pushes slice_pushes plain_pushes merges fast_forwards file
  for pattern in '--no-verify' 'gh[[:space:]]+pr[[:space:]]+merge'; do
    grep -rnE -- "$pattern" "$dir" | sed "s/^/forbidden: /" || true
  done
  for file in "$dir"/*/SKILL.md; do
    merges=$(grep -oE 'git[[:space:]]+([^[:space:]`]+[[:space:]]+)*merge([^[:alnum:]]|$)' "$file" | wc -l)
    fast_forwards=$(grep -oE 'git merge --ff-only origin/<base>([`,;)]|\.?$|\.[[:space:]`)])' "$file" | wc -l)
    [[ $merges -eq $fast_forwards ]] || echo "a merge other than the fast-forward of the local base in $file"
    pushes=$(grep -oE 'git[[:space:]]+([^[:space:]`]+[[:space:]]+)*push([^[:alnum:]]|$)' "$file" | wc -l)
    slice_pushes=$(grep -oE 'git push -u origin slice/<goal>/<slice>([`,;)]|\.?$|\.[[:space:]`)])' "$file" | wc -l)
    plain_pushes=$(grep -oE 'git push -u origin plain/<name>([`,;)]|\.?$|\.[[:space:]`)])' "$file" | wc -l)
    [[ $pushes -eq $((slice_pushes + plain_pushes)) ]] || echo "a push other than the slice push or the plain push in $file"
  done
}

@test "claude skills: no skill merges a branch, skips a hook, or pushes anything but the slice branch or a plain branch; the local base moves only by fast-forward" {
  run forbidden_text "$SKILLS"
  [ "$output" = "" ]
  local text broken n=0
  for text in 'git merge main' 'git   merge main' 'git merge --ff-only origin/<base> main' 'git merge origin/<base>' \
    'git merge --ff-only <branch>' 'git -C . merge --ff-only origin/<base>' 'a --no-verify push' 'gh pr merge 1' 'gh  pr  merge 1' \
    'git push origin main' 'git push -u origin main' 'git push -u origin slice/<goal>/<slice> --force' \
    'git push -u origin slice/<goal>/<slice> main' 'git  push -u origin slice/<goal>/<slice>' \
    'git push -u origin slice/<goal>/<slice>: now' 'then git push' 'git push -u origin slice/<goal>/<slice>.main' 'git -C . push origin main' 'git -C . push -u origin slice/<goal>/<slice>' \
    'git push -u origin plain/<name> --force' 'git push -u origin plain/<name> main' 'git push origin plain/<name>' 'git push -u origin plain/main' 'git -C . push -u origin plain/<name>'; do
    n=$((n + 1))
    broken=$BATS_TEST_TMPDIR/broken-$n
    mkdir -p "$broken"
    cp -r "$SKILLS"/* "$broken"/
    printf '\nOne more line: %s.\n' "$text" >>"$broken/shipit-review/SKILL.md"
    run forbidden_text "$broken"
    [ -n "$output" ] || { echo "not found: $text"; return 1; }
  done
  broken=$BATS_TEST_TMPDIR/plain-push
  mkdir -p "$broken"
  cp -r "$SKILLS"/* "$broken"/
  printf '\nPush it: `git push -u origin plain/<name>`.\n' >>"$broken/shipit-review/SKILL.md"
  run forbidden_text "$broken"
  [ "$output" = "" ]
  broken=$BATS_TEST_TMPDIR/fast-forward
  mkdir -p "$broken"
  cp -r "$SKILLS"/* "$broken"/
  printf '\nBring it up: `git merge --ff-only origin/<base>`.\n' >>"$broken/shipit-review/SKILL.md"
  run forbidden_text "$broken"
  [ "$output" = "" ]
}

@test "claude skills: every command in a role file, a skill or a form is in the one form the permission list accepts" {
  local doc=$SHIPIT_SRC/docs/claude-code.md copy=$BATS_TEST_TMPDIR/forms span want
  run form_refusals "$SHIPIT_SRC" "$doc"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  mkdir -p "$copy/docs"
  cp -r "$SHIPIT_SRC/skills" "$SHIPIT_SRC/agents" "$SHIPIT_SRC/data" "$copy"/
  cp "$doc" "$copy/docs/"
  for span in 'cd .shipit/wt/<slice> && shipit check' 'git -C <path> log' 'for f in a b; do shipit validate x; done' \
    './test.sh; echo "exit $?"' 'W=/tmp/x' 'r() { ./test.sh; }' "cat > x.sh <<'EOF'" './test.sh | grep ok' \
    "printf '%s' x > notes.md" "cat <<'EOF' > x.sh" 'cat <<eof > x.sh' 'cat <in.txt >out.txt' './test.sh|grep ok' \
    './test.sh;echo hi' 'git worktree remove --force .claude/worktrees/agent-<id>' 'sleep 30' 'tail -f /dev/null'; do
    printf '\n`%s`\n' "$span" >>"$copy/agents/tester.md"
  done
  printf '\n```\ncd /tmp\n```\n' >>"$copy/agents/scout.md"
  printf '\n`%s`\n' './test.sh | grep ok' >>"$copy/data/templates/review.md"
  run form_refusals "$copy" "$copy/docs/claude-code.md"
  for want in 'agents/tester.md: cd: cd .shipit/wt/<slice> && shipit check' 'agents/tester.md: chain: cd .shipit/wt/<slice> && shipit check' \
    ': git -C: git -C <path> log' ': loop: for f in a b' ': variable: ./test.sh; echo "exit $?"' ': variable: W=/tmp/x' \
    ': function: r() { ./test.sh; }' ": heredoc: cat > x.sh <<'EOF'" ": redirect: cat > x.sh <<'EOF'" ': pipe: ./test.sh | grep ok' \
    ": redirect: printf '%s' x > notes.md" ": heredoc: cat <<'EOF' > x.sh" ': heredoc: cat <<eof > x.sh' ': redirect: cat <<eof > x.sh' \
    ': redirect: cat <in.txt >out.txt' ': pipe: ./test.sh|grep ok' ': chain: ./test.sh;echo hi' \
    ': --force before the path: git worktree remove --force' ': wait: sleep 30' ': wait: tail -f /dev/null' \
    'agents/scout.md: cd: cd /tmp' 'data/templates/review.md: pipe: ./test.sh | grep ok'; do
    [[ $output == *"$want"* ]] || { echo "not refused: $want"; return 1; }
  done
  [ "$status" -eq 0 ]
  rm -rf "$copy/agents" "$copy/skills" "$copy/data"
  cp -r "$SHIPIT_SRC/skills" "$SHIPIT_SRC/agents" "$SHIPIT_SRC/data" "$copy"/
  for span in 'git worktree remove .claude/worktrees/agent-<id> --force' "printf '%s' '<path>' | sha256sum" "git log --format='%h > %s'" \
    'shipit log <slice> agree --kind <kind> --finding <Fn> --by <model>:<effort>' 'cd' '$' 'sleep'; do
    printf '\n`%s`\n' "$span" >>"$copy/agents/tester.md"
  done
  run form_refusals "$copy" "$copy/docs/claude-code.md"
  [ "$output" = "" ]
}

# allow_rules <doc>: the Bash(...) rules of the allow list under "Permissions the skills need".
allow_rules() {
  awk '/^#+ Permissions the skills need$/ { on = 1; next } /^#+ / { on = 0 } on' "$1" |
    grep -oE '"Bash\([^"]*\)"' | sed -e 's/^"Bash(//' -e 's/)"$//'
}

# ask_prefixes <doc>: the commands the same part says still ask: the code spans of each "- Asks:" line.
ask_prefixes() {
  awk '/^#+ Permissions the skills need$/ { on = 1; next } /^#+ / { on = 0 } on && /^- Asks:/' "$1" |
    grep -oE '`[^`]*`' | tr -d '`'
}

# command_spans <root>: one line "<file relative to root><TAB><span>" for each command in the role files,
# the skills and the forms: an inline code span, or a line of a fenced block, that starts with a program word and a
# space, with ./ or .shipit/drive/, with NAME=, or with name(). A one-word span is a mention, no command.
command_spans() {
  local root=$1 file
  for file in "$root"/agents/*.md "$root"/skills/*/SKILL.md "$root"/data/templates/*.md; do
    [[ -f $file ]] || continue
    awk -v rel="${file#"$root"/}" '
      function cmd(t) {
        return t ~ /^(shipit|git|gh|mkdir|cp|mktemp|printf|cd|echo|sleep|tail|sed|cat|grep|ls|head|chmod|rm|for|while|timeout|bash|sh|sha256sum|shasum) / \
          || t ~ /^\.\// || t ~ /^\.shipit\/drive\// || t ~ /^[A-Za-z_][A-Za-z0-9_]*=/ || t ~ /^[A-Za-z_][A-Za-z0-9_]*\(\)/
      }
      /^```/ { fence = !fence; next }
      fence { t = $0; sub(/^[ \t]+/, "", t); sub(/[ \t]+$/, "", t); if (cmd(t)) print rel "\t" t; next }
      { line = $0; gsub(/```+/, " ", line); n = split(line, parts, "`"); for (i = 2; i < n; i += 2) if (cmd(parts[i])) print rel "\t" parts[i] }
    ' "$file"
  done
}

# form_refusals <root> <doc>: one line "<file>: <form>: <span as written>" for each form a command span holds.
# Placeholders become x first; a quoted string is dropped before the forms that a quote can hide.
form_refusals() {
  local root=$1 doc=$2 file span filled bare prefix first asked ph
  ph="(^|[^<])<[A-Za-z]([^<>'\"]*[^<>'\"[:space:]])?>"
  while IFS=$'\t' read -r file span; do
    filled=$(sed -E "s/$ph/\\1x/g" <<<"$span")
    bare=$(sed -E -e "s/'[^']*'//g" -e 's/"[^"]*"//g' <<<"$filled")
    refuse() { printf '%s: %s: %s\n' "$file" "$1" "$span"; }
    [[ $bare =~ '&&'|'||'|';' ]] && refuse chain
    asked=0
    while IFS= read -r prefix; do
      [[ -n $prefix ]] || continue
      first=${prefix%% *}
      [[ $span == "$first" || $span == "$first "* ]] && asked=1
    done < <(ask_prefixes "$doc")
    [[ $asked -eq 0 && ${bare//||/} == *'|'* ]] && refuse pipe
    # a maker's one cd, alone, into its slice's worktree
    [[ $bare =~ (^|[\;\&\|\(])[[:space:]]*cd([[:space:]]|$) && ! $filled =~ ^cd[[:space:]]+\.shipit/wt/[^[:space:]]+$ ]] && refuse cd
    [[ $filled =~ git[[:space:]]+-C ]] && refuse 'git -C'
    [[ $bare =~ (^|[\;\&\|])[[:space:]]*(for|while|until)[[:space:]] ]] && refuse loop
    [[ $filled == *'$'* || $filled =~ ^[A-Za-z_][A-Za-z0-9_]*= ]] && refuse variable
    [[ $filled =~ ^[A-Za-z_][A-Za-z0-9_]*\(\) ]] && refuse function
    [[ $bare == *'<<'* ]] && refuse heredoc
    [[ ${bare//<</} == *[\<\>]* ]] && refuse redirect
    [[ $filled =~ --force[[:space:]]+[^[:space:]] ]] && refuse '--force before the path'
    [[ $filled == 'sleep '* || $filled =~ tail[[:space:]]+-f ]] && refuse wait
  done < <(command_spans "$root")
  return 0
}

# needed_commands <root>: every command of command_spans, one per line, a compound split at && and at a
# pipe, placeholders filled.
needed_commands() {
  local file span part
  while IFS=$'\t' read -r file span; do
    while IFS= read -r part; do
      printf '%s\n' "$(fill "$part")"
    done < <(sed -e 's/ && /\n/g' -e 's/ | /\n/g' <<<"$span")
  done < <(command_spans "$1")
}

# covered <command> <rules file>: succeeds when an allow rule matches the command.
covered() {
  local command=$1 rule prefix
  while IFS= read -r rule; do
    if [[ $rule == *' *' ]]; then
      prefix=${rule% \*}
      [[ $command == "$prefix" || $command == "$prefix "* ]] && return 0
    else
      # shellcheck disable=SC2053
      [[ $command == $rule ]] && return 0
    fi
  done <"$2"
  return 1
}

# uncovered_commands <root> <doc>: one line for each command a role file or a skill names that no rule allows
# and the doc does not list as asking, and one for each asking entry that no skill names any more.
uncovered_commands() {
  local command prefix commands rules=$BATS_TEST_TMPDIR/rules.$$ asks=$BATS_TEST_TMPDIR/asks.$$
  allow_rules "$2" >"$rules"
  ask_prefixes "$2" >"$asks"
  [[ -s $rules ]] || { echo "no allow rules in $2"; return 0; }
  commands=$(needed_commands "$1" | sort -u)
  while IFS= read -r command; do
    covered "$command" "$rules" && continue
    while IFS= read -r prefix; do
      [[ $command == "$prefix" || $command == "$prefix "* ]] && continue 2
    done <"$asks"
    echo "no allow rule for: $command"
  done <<<"$commands"
  while IFS= read -r prefix; do
    [[ -n $prefix ]] || continue
    grep -qxE "$prefix( .*)?" <<<"$commands" || echo "stale asks entry: $prefix"
  done <"$asks"
}

@test "claude skills: every command a skill or role file names is allowed or listed as asking, and both lists are the same" {
  local doc=$SHIPIT_SRC/docs/claude-code.md broken=$BATS_TEST_TMPDIR/docs/claude-code.md
  run uncovered_commands "$SHIPIT_SRC" "$doc"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  diff <(allow_rules "$SHIPIT_SRC/README.md") <(allow_rules "$doc")
  diff <(ask_prefixes "$SHIPIT_SRC/README.md") <(ask_prefixes "$doc")
  [ -n "$(allow_rules "$SHIPIT_SRC/README.md")" ]
  [ -n "$(ask_prefixes "$SHIPIT_SRC/README.md")" ]
  mkdir -p "$BATS_TEST_TMPDIR/docs"
  grep -v '"Bash(gh pr create \*)"' "$doc" >"$broken"
  run uncovered_commands "$SHIPIT_SRC" "$broken"
  [[ $output == *"no allow rule for: gh pr create"* ]]
  grep -v '"Bash(shipit \*)"' "$doc" >"$broken"
  run uncovered_commands "$SHIPIT_SRC" "$broken"
  [[ $output == *"no allow rule for: shipit "* ]]
  grep -v '"Bash(git push' "$doc" >"$broken"
  run uncovered_commands "$SHIPIT_SRC" "$broken"
  [[ $output == *"no allow rule for: git push -u origin slice/v1/demo"* ]]
  grep -vF '"Bash(git push -u origin plain/*)"' "$doc" >"$broken"
  run uncovered_commands "$SHIPIT_SRC" "$broken"
  [[ $output == *"no allow rule for: git push -u origin plain/sample"* ]]
  grep -v '^- Asks: the review' "$doc" >"$broken"
  run uncovered_commands "$SHIPIT_SRC" "$broken"
  [[ $output == *"no allow rule for: printf"* ]]
  sed 's/its `printf`/its `printf` and `xyzzy`/' "$doc" >"$broken"
  run uncovered_commands "$SHIPIT_SRC" "$broken"
  [[ $output == *"stale asks entry: xyzzy"* ]]
  sed 's/"Bash(sha256sum \*)",//' "$doc" >"$broken"
  run uncovered_commands "$SHIPIT_SRC" "$broken"
  [[ $output == *"no allow rule for: sha256sum"* ]]
  grep -vF '"Bash(git switch main)"' "$doc" >"$broken"
  run uncovered_commands "$SHIPIT_SRC" "$broken"
  [[ $output == *"no allow rule for: git switch main"* ]]
  grep -vF '"Bash(./greet.sh *)"' "$doc" >"$broken"
  run uncovered_commands "$SHIPIT_SRC" "$broken"
  [[ $output == *"no allow rule for: ./greet.sh x"* ]]
}
