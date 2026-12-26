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
  local copy=$BATS_TEST_TMPDIR/forms span want
  run form_refusals "$SHIPIT_SRC"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  mkdir -p "$copy"
  cp -r "$SHIPIT_SRC/skills" "$SHIPIT_SRC/agents" "$SHIPIT_SRC/data" "$copy"/
  for span in 'cd .shipit/wt/<slice> && shipit check' 'git -C <path> log' 'for f in a b; do shipit validate x; done' \
    './test.sh; echo "exit $?"' 'W=/tmp/x' 'r() { ./test.sh; }' "cat > x.sh <<'EOF'" './test.sh | grep ok' \
    "printf '%s' x > notes.md" "cat <<'EOF' > x.sh" 'cat <<eof > x.sh' 'cat <in.txt >out.txt' './test.sh|grep ok' \
    "printf '%s' x | sha256sum" '/usr/bin/env x' \
    './test.sh;echo hi' 'git worktree remove --force .claude/worktrees/agent-<id>' 'sleep 30' 'tail -f /dev/null'; do
    printf '\n`%s`\n' "$span" >>"$copy/agents/tester.md"
  done
  printf '\n```\ncd /tmp\n```\n' >>"$copy/agents/scout.md"
  printf '\n`%s`\n' 'cd .shipit/wt/<goal>/<slice>' >>"$copy/agents/reader.md"
  for span in 'cd .shipit/wt/<goal>/<slice> && git status' 'cd .shipit/wt/<goal>/<slice> && ./test.sh | tee x' 'git -C .shipit/wt/<goal>/<slice>/.. log'; do
    printf '\n`%s`\n' "$span" >>"$copy/agents/slice.md"
  done
  printf '\n`%s`\n' './test.sh | grep ok' >>"$copy/data/templates/review.md"
  for span in 'cd <other>' 'cd <project folder> && shipit status'; do
    printf '\n`%s`\n' "$span" >>"$copy/skills/shipit/SKILL.md"
  done
  printf '\n`%s`\n' 'cd <project folder>' | tee -a "$copy/agents/planner.md" >>"$copy/skills/shipit-slice/SKILL.md"
  run form_refusals "$copy"
  for want in 'agents/tester.md: cd: cd .shipit/wt/<slice> && shipit check' 'agents/tester.md: chain: cd .shipit/wt/<slice> && shipit check' \
    ': git -C: git -C <path> log' ': loop: for f in a b' ': variable: ./test.sh; echo "exit $?"' ': variable: W=/tmp/x' \
    ': function: r() { ./test.sh; }' ": heredoc: cat > x.sh <<'EOF'" ": redirect: cat > x.sh <<'EOF'" ': pipe: ./test.sh | grep ok' \
    ": redirect: printf '%s' x > notes.md" ": heredoc: cat <<'EOF' > x.sh" ': heredoc: cat <<eof > x.sh' ': redirect: cat <<eof > x.sh' \
    ': redirect: cat <in.txt >out.txt' ': pipe: ./test.sh|grep ok' ": pipe: printf '%s' x | sha256sum" ': absolute path: /usr/bin/env x' ': chain: ./test.sh;echo hi' \
    ': --force before the path: git worktree remove --force' ': wait: sleep 30' ': wait: tail -f /dev/null' \
    'agents/scout.md: cd: cd /tmp' 'agents/reader.md: cd: cd .shipit/wt/<goal>/<slice>' \
    'agents/slice.md: cd: cd .shipit/wt/<goal>/<slice> && git status' 'agents/slice.md: pipe: cd .shipit/wt/<goal>/<slice> && ./test.sh | tee x' \
    'agents/slice.md: git -C: git -C .shipit/wt/<goal>/<slice>/.. log' 'data/templates/review.md: pipe: ./test.sh | grep ok' \
    'skills/shipit/SKILL.md: cd: cd <other>' 'skills/shipit/SKILL.md: cd: cd <project folder> && shipit status' \
    'agents/planner.md: cd: cd <project folder>' 'skills/shipit-slice/SKILL.md: cd: cd <project folder>'; do
    [[ $output == *"$want"* ]] || { echo "not refused: $want"; return 1; }
  done
  [ "$status" -eq 0 ]
  rm -rf "$copy/agents" "$copy/skills" "$copy/data"
  cp -r "$SHIPIT_SRC/skills" "$SHIPIT_SRC/agents" "$SHIPIT_SRC/data" "$copy"/
  for span in 'git worktree remove .claude/worktrees/agent-<id> --force' "git log --format='%h > %s'" \
    'shipit log <slice> agree --kind <kind> --finding <Fn> --by <model>:<effort>' 'cd' '$' 'sleep' \
    'git -C .shipit/wt/<goal>/<slice> commit -m "<message>"' 'cd .shipit/wt/<goal>/<slice> && ./test.sh' \
    'git grep -n <text>' 'grep -rn <text> <path>'; do
    printf '\n`%s`\n' "$span" >>"$copy/agents/tester.md"
  done
  # a session started in a parent folder goes to the project first, and only the skill that starts it says so
  printf '\n`%s`\n' 'cd <project folder>' >>"$copy/skills/shipit/SKILL.md"
  run form_refusals "$copy"
  [ "$output" = "" ]
}

# allow_rules <doc>: the Bash(...) rules of the allow list under "Permissions the skills need".
allow_rules() {
  awk '/^#+ Permissions the skills need$/ { on = 1; next } /^#+ / { on = 0 } on' "$1" |
    grep -oE '"Bash\([^"]*\)"' | sed -e 's/^"Bash(//' -e 's/)"$//'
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
          || t ~ /^\.\// || t ~ /^\/[A-Za-z_.~-]/ || t ~ /^\.shipit\/drive\// || t ~ /^[A-Za-z_][A-Za-z0-9_]*=/ || t ~ /^[A-Za-z_][A-Za-z0-9_]*\(\)/
      }
      /^```/ { fence = !fence; next }
      fence { t = $0; sub(/^[ \t]+/, "", t); sub(/[ \t]+$/, "", t); if (cmd(t)) print rel "\t" t; next }
      { line = $0; gsub(/```+/, " ", line); n = split(line, parts, "`"); for (i = 2; i < n; i += 2) if (cmd(parts[i])) print rel "\t" parts[i] }
    ' "$file"
  done
}

# to_project <file> <span>: succeeds for the one `cd` a skill names on its own: the `shipit` skill goes to the project
# when the session was started in a parent folder.
to_project() {
  [[ $1 == skills/shipit/SKILL.md && $2 == 'cd <project folder>' ]]
}

# form_refusals <root>: one line "<file>: <form>: <span as written>" for each form a command span holds.
# The start of a maker's two worktree forms (agents/maker.md) is dropped, and the rest is judged as a command of its own.
# Placeholders become x first; a quoted string is dropped before the forms that a quote can hide.
form_refusals() {
  local root=$1 file span rest filled bare ph
  ph="(^|[^<])<[A-Za-z]([^<>'\"]*[^<>'\"[:space:]])?>"
  while IFS=$'\t' read -r file span; do
    to_project "$file" "$span" && continue
    rest=$(sed -E -e 's#^git -C \.shipit/wt/<goal>/<slice> #git #' \
      -e '\#^cd \.shipit/wt/<goal>/<slice> && *git( |$)#!s#^cd \.shipit/wt/<goal>/<slice> && ##' <<<"$span")
    filled=$(sed -E "s/$ph/\\1x/g" <<<"$rest")
    bare=$(sed -E -e "s/'[^']*'//g" -e 's/"[^"]*"//g' <<<"$filled")
    refuse() { printf '%s: %s: %s\n' "$file" "$1" "$span"; }
    [[ $bare =~ '&&'|'||'|';' ]] && refuse chain
    [[ ${bare//||/} == *'|'* ]] && refuse pipe
    [[ $bare == /* ]] && refuse 'absolute path'
    [[ $bare =~ (^|[\;\&\|\(])[[:space:]]*cd([[:space:]]|$) ]] && refuse cd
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
    to_project "$file" "$span" && continue
    while IFS= read -r part; do
      printf '%s\n' "$(fill "$part")"
    done < <(sed -e 's/ && /\n/g' -e 's/ | /\n/g' <<<"$span")
  done < <(command_spans "$1")
}

# covered <command> <rules file>: succeeds when an allow rule matches the command, as Claude Code matches: a `*` stands
# for any text, and a last ` *` also for none, but only when it is the one `*` of the rule.
covered() {
  local command=$1 rule
  while IFS= read -r rule; do
    # shellcheck disable=SC2053
    [[ $command == $rule ]] && return 0
    [[ $rule == *' *' && ${rule% \*} != *'*'* && $command == "${rule% \*}" ]] && return 0
  done <"$2"
  return 1
}

# generated_rules: the Bash rules that `shipit init --test ./test.sh` writes into a fresh project, one per line,
# and the rule for the project's program, which the docs tell the owner to add.
generated_rules() {
  local repo=$BATS_TEST_TMPDIR/generated
  git init -q -b main "$repo"
  (cd "$repo" && "$SHIPIT_BIN" init --no-hook --test ./test.sh >/dev/null)
  jq -r '.permissions.allow[] | select(startswith("Bash(")) | ltrimstr("Bash(") | rtrimstr(")")' "$repo/.claude/settings.json"
  echo './greet.sh *'
}

# uncovered_commands <root> <rules file>: one line for each command a role file or a skill names that no rule allows.
uncovered_commands() {
  local command
  [[ -s $2 ]] || { echo "no allow rules in $2"; return 0; }
  while IFS= read -r command; do
    covered "$command" "$2" || echo "no allow rule for: $command"
  done < <(needed_commands "$1" | sort -u)
}

@test "claude skills: every command a skill or role file names is allowed by the list shipit init writes, and the docs hold the same list" {
  local rules=$BATS_TEST_TMPDIR/rules broken=$BATS_TEST_TMPDIR/broken
  generated_rules >"$rules"
  run uncovered_commands "$SHIPIT_SRC" "$rules"
  [ "$output" = "" ]
  [ "$status" -eq 0 ]
  diff <(grep -vxF -e './test.sh *' -e './greet.sh *' <(allow_rules "$SHIPIT_SRC/docs/claude-code.md")) <(grep -vxF -e './test.sh *' -e './greet.sh *' "$rules")
  local gone
  for gone in 'gh pr create *' 'shipit *' 'git push -u origin slice/*' 'git push -u origin plain/*' 'git switch main' './greet.sh *' 'git switch --detach *' \
    'git worktree remove .claude/worktrees/*' '.shipit/drive/*' 'cd .shipit/wt/*' 'git -C .shipit/wt/* commit *' 'git -C .shipit/wt/* checkout slice/*'; do
    grep -vxF -- "$gone" "$rules" >"$broken"
    run uncovered_commands "$SHIPIT_SRC" "$broken"
    [[ $output == *"no allow rule for: "* ]] || { echo "still allowed without: $gone"; return 1; }
  done
  mkdir -p "$BATS_TEST_TMPDIR/spans/skills/shipit" "$BATS_TEST_TMPDIR/spans/agents"
  printf '`%s`\n' 'cd <project folder>' 'cd <other>' >"$BATS_TEST_TMPDIR/spans/skills/shipit/SKILL.md"
  [ "$(needed_commands "$BATS_TEST_TMPDIR/spans")" = 'cd x' ]
  echo 'git -C .shipit/wt/* status *' >"$broken"
  run covered 'git -C .shipit/wt/v1/demo status' "$broken"
  [ "$status" -eq 1 ]
  : >"$broken"
  run uncovered_commands "$SHIPIT_SRC" "$broken"
  [[ $output == "no allow rules in "* ]]
}

@test "claude skills: the rebase of a slice that merges last is allowed on the exact base, and no further" {
  local rules=$BATS_TEST_TMPDIR/rules
  generated_rules >"$rules"
  covered 'git -C .shipit/wt/v1/demo rebase origin/main' "$rules"
  run covered 'git -C .shipit/wt/v1/demo rebase origin/main --exec true' "$rules"
  [ "$status" -eq 1 ]
  run covered 'git -C .shipit/wt/v1/demo rebase origin/other' "$rules"
  [ "$status" -eq 1 ]
}

@test "claude skills: a maker can finish or give up a rebase that stops at a conflict" {
  local rules=$BATS_TEST_TMPDIR/rules end
  generated_rules >"$rules"
  for end in --continue --abort; do
    covered "git -C .shipit/wt/v1/demo rebase $end" "$rules" || { echo "no allow rule for: rebase $end"; return 1; }
  done
}

@test "claude skills: a maker's git grep in its worktree has an allow rule" {
  local rules=$BATS_TEST_TMPDIR/rules
  generated_rules >"$rules"
  covered 'git -C .shipit/wt/v1/demo grep -n text' "$rules"
}
