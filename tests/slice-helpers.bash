# shellcheck shell=bash
# Helpers for the tests of receipt, log, status, start, coverage and complete.
# Load with: load helpers, then load slice-helpers

# store: the ShipIt store of the current repo.
store() {
  printf '%s/shipit\n' "$(git rev-parse --path-format=absolute --git-common-dir)"
}

# own_goal <name>: the goal's folder in the user folder, with a repos.toml that names the current
# repository's main working copy.
own_goal() {
  local dir top
  dir="$(user_folder)/goals/$1"
  top=$(cd "$(git rev-parse --path-format=absolute --git-common-dir)/.." && pwd -P)
  mkdir -p "$dir"
  printf '[[repo]]\nname = "%s"\npath = "%s"\n' "$(basename "$top")" "$top" >"$dir/repos.toml"
}

# a_maker_record <session> <call> <goal> <agent>: the lines of one launch in the maker record.
a_maker_record() {
  local repo
  repo=$(git rev-parse --path-format=absolute --git-common-dir)
  mkdir -p "$(user_folder)"
  jq -cn --arg repo "$repo" --arg s "$1" --arg c "$2" --arg g "$3" --arg a "$4" '
    {repo: $repo, event: "admitted", session: $s, call: $c, role: "maker", model: "sonnet", label: "x", goal: $g, owner_model: false, time: "2026-11-21T10:00:00Z"},
    {repo: $repo, event: "start", session: $s, call: $c, branch: ("slice/" + $g + "/alpha")},
    {repo: $repo, event: "run", session: $s, call: $c, agent: $a}' >>"$(user_folder)/shipit-makers.jsonl"
  jq -cn --arg repo "$repo" --arg s "$1" '{repo: $repo, session: $s, transcript: "/nowhere", branch: null, time: "2026-11-21T10:00:00Z"}' >>"$(user_folder)/sessions.jsonl"
}

# add_goal <name>: the goal <name> in the store, with the roadmap of tests/fixtures/roadmap.md
# (slices alpha, beta, gamma and the proof step "proof") as its first version.
add_goal() {
  local dir
  dir="$(user_folder)/goals/$1"
  own_goal "$1"
  sed "s/^goal = \"demo\"/goal = \"$1\"/" "$SHIPIT_SRC/tests/fixtures/roadmap.md" >"$dir/roadmap.v1.md"
}

# make_slice_repo [path=value]...: a repo as the current directory. Its setup (the fixture with
# those values replaced; default: no check commands) is committed on main, and the store has
# the goal demo.
make_slice_repo() {
  local repo edits=("$@")
  [[ ${#edits[@]} -gt 0 ]] || edits=('gate.check=[]')
  repo=$(make_repo)
  cd "$repo" || return 1
  write_setup "$(fixture_with "${edits[@]}")"
  add_goal demo
}

# write_build_plan <slice> <text> [goal]: the build plan of a slice, in the store.
write_build_plan() {
  local dir
  dir="$(user_folder)/goals/${3:-demo}/slices/$1"
  mkdir -p "$dir"
  printf '%s\n' "$2" >"$dir/build-plan.md"
}

# files_part <commit> <path>...: the Files part of a build plan, read at <commit>.
files_part() {
  local commit=$1 paths
  shift
  paths=$(printf '"%s", ' "$@")
  # shellcheck disable=SC2016 # the backticks are Markdown
  printf '## Files\n\n```toml\ncommit = "%s"\nfiles = [%s]\n```\n' "$commit" "${paths%, }"
}

# make_work <branch> <count>: a new branch from main with <count> new files in one commit.
make_work() {
  local i
  git checkout -q -b "$1" main
  for i in $(seq 1 "$2"); do
    printf '%s\n' "$1 $i" >"${1##*/}-$i"
  done
  git add -A
  git commit -q -m "work on $1"
}

# stands_on <slice> <below> [commit]: the record that <slice> of goal demo was made on the open branch
# of <below> at <commit> (default: the head of that branch).
stands_on() {
  local dir
  dir="$(store)/stands-on/demo"
  mkdir -p "$dir"
  printf 'branch = "slice/demo/%s"\ncommit = "%s"\n' \
    "$2" "${3:-$(git rev-parse "slice/demo/$2")}" >"$dir/$1.toml"
}

# stacked_pair [path=value]...: make_slice_repo with these values, then slice/demo/alpha with two new
# files from main and slice/demo/beta, made on it and recorded, with one new file; left on beta.
stacked_pair() {
  make_slice_repo "$@"
  make_work slice/demo/alpha 2
  git checkout -q -b slice/demo/beta
  stands_on beta alpha
  plain_commit beta-1
}

# edited_pair: slice/demo/alpha with one new file from main and slice/demo/beta, made on it and
# recorded, which edits that file in two commits; back on main.
edited_pair() {
  make_slice_repo
  make_work slice/demo/alpha 1
  git checkout -q -b slice/demo/beta
  stands_on beta alpha
  printf 'one\n' >>alpha-1
  git commit -q -am "beta one"
  printf 'two\n' >>alpha-1
  git commit -q -am "beta two"
  git checkout -q main
}

# review_beta: beta checked and with an informed review; back on main.
review_beta() {
  git checkout -q slice/demo/beta
  check_here
  "$SHIPIT_BIN" receipt informed-review beta --author sonnet:high --by opus:high --result approve >/dev/null
  git checkout -q main
}

# squash_alpha: alpha squash-merged on main and logged shipped by that commit.
squash_alpha() {
  git merge -q --squash slice/demo/alpha
  git commit -q -m "squash alpha"
  ship_entry alpha demo "$(git rev-parse HEAD)"
}

# rec <args>: run shipit receipt, stdout in $output, stderr in $stderr.
rec() {
  run --separate-stderr "$SHIPIT_BIN" receipt "$@"
}

# check_here: shipit check on the current branch; the test stops when it does not pass.
check_here() {
  "$SHIPIT_BIN" check >/dev/null 2>&1 || {
    "$SHIPIT_BIN" check >&2
    return 1
  }
}

# patch_id_of <rev>: the patch id of the change from main to <rev>, as a plain diff gives it.
patch_id_of() {
  git diff --binary --full-index "$(git merge-base main "$1")" "$1" | git patch-id --stable | cut -d' ' -f1
}

# reviewed <slice> [count]: slice/demo/<slice> with <count> new files, checked and with an
# informed review; the repo is back on main.
reviewed() {
  make_work "slice/demo/$1" "${2:-1}"
  check_here
  "$SHIPIT_BIN" receipt informed-review "$1" --author sonnet:high --by opus:high --result approve >/dev/null
  git checkout -q main
}

# ready <slice> <id>: a counting plan review, work that is checked and confirms <id> through the
# suite's coverage run, and both reviews; the repo needs suite_repo and is left on the slice's branch.
ready() {
  plan_ready "$1"
  mapped_work "$1" "$2"
  check_here
  "$SHIPIT_BIN" receipt informed-review "$1" --author sonnet:high --by opus:high --result approve >/dev/null
  "$SHIPIT_BIN" receipt second-opinion "$1" --author sonnet:high --by opus:high --result approve >/dev/null
}

# lg <args>: run shipit log, stdout in $output, stderr in $stderr.
lg() {
  run --separate-stderr "$SHIPIT_BIN" log "$@"
}

# st <args>: run shipit status, stdout in $output, stderr in $stderr.
st() {
  run --separate-stderr "$SHIPIT_BIN" status "$@"
}

# reviewed_plan <slice> <text> [goal]: the build plan of a slice with a counting plan review.
reviewed_plan() {
  write_build_plan "$1" "$2" "${3:-demo}"
  "$SHIPIT_BIN" receipt plan-review "$1" --goal "${3:-demo}" --author opus:high --by fable:high --result approve >/dev/null
}

# plan_ready <slice> [goal]: a build plan for the slice with a counting plan review. It names a file
# that no test makes, read at the HEAD of the goal's repository; in a goal over several, where the
# slice decides the repository, it is an older plan that names no files.
plan_ready() {
  local text top
  text="the plan of ${2:-demo}/$1"
  top=$(sed -n 's/^path = "\(.*\)"$/\1/p' "$(user_folder)/goals/${2:-demo}/repos.toml")
  if [[ $top != *$'\n'* ]]; then
    text+=$'\n\n'$(files_part "$(git -C "$top" rev-parse HEAD)" docs/not-made.md)
  fi
  reviewed_plan "$1" "$text" "${2:-demo}"
}

# ship_entry <slice> [goal] [commit]: a shipped line in the goal's logbook, as the owner's merge leaves it.
ship_entry() {
  local book
  book="$(user_folder)/goals/${2:-demo}/logbook.jsonl"
  mkdir -p "$(dirname "$book")"
  printf '{"slice":"%s","event":"shipped","commit":"%s","matched":true,"time":"2026-11-21T10:00:00Z","tool":"shipit 0.1.0"}\n' \
    "$1" "${3:-$(printf '%040d' 0)}" >>"$book"
}

# the_line <slice> [goal]: the status line of one slice, from $output.
the_line() {
  # shellcheck disable=SC2154 # `output` is set by bats `run`
  grep -F "${2:-demo}/$1:" <<<"$output"
}

# suite_repo [program]: the repo whose only check is the coverage line over the committed script
# fake-suite, which prints libtest and TAP lines (and a skipped one); the store has the goal demo.
suite_repo() {
  make_slice_repo "gate.check=[\"$SHIPIT_BIN coverage -- ${1:-bash fake-suite}\"]"
  cat >fake-suite <<'SUITE'
echo "test alpha::tests::one ... ok"
echo "ok 1 receipt: first"
echo "ok 2 receipt: skipped # skip not run"
echo "test alpha::tests::slow ... ignored"
SUITE
  git add fake-suite
  git commit -q -m "a suite"
}

# commit_map <goal> <slice> <toml>: commit the map of the slice.
commit_map() {
  mkdir -p ".shipit/coverage/$1"
  printf '%s\n' "$3" >".shipit/coverage/$1/$2.toml"
  git add .shipit
  git commit -q -m "a map"
}

# mapped_work <slice> <id>: slice/demo/<slice> from main with one new file, then the slice's map,
# which names the suite's test "one" for <id>; the repo needs suite_repo.
mapped_work() {
  make_work "slice/demo/$1" 1
  commit_map demo "$1" "$2 = [\"one\"]"
}

# fake_gh: a gh first on PATH. It logs `issue create <title>` for each call to $GH_LOG and prints
# an issue address that carries the number of the call; GH_FAIL_AT=<n> makes the n-th call fail.
fake_gh() {
  local bin="$BATS_TEST_TMPDIR/ghbin"
  mkdir -p "$bin"
  GH_LOG="$BATS_TEST_TMPDIR/gh.log"
  export GH_LOG
  printf '#!%s\n' "$BASH" >"$bin/gh"
  cat >>"$bin/gh" <<'GH'
printf '%s %s %s\n' "$1" "$2" "$4" >>"$GH_LOG"
n=$(wc -l <"$GH_LOG")
if [[ ${GH_FAIL_AT:-} == "$n" ]]; then
  echo "gh: something went wrong" >&2
  exit 1
fi
echo "https://example.invalid/issues/$n"
GH
  chmod +x "$bin/gh"
  PATH="$bin:$PATH"
}

# fake_gh_across: a gh first on PATH for a goal over several repositories. Each call is one line of
# $GH_LOG: the folder it runs in, then its words. Each issue and each pull request has an address of
# its own, and `pr list` answers with the pull request made for that folder and branch, as gh does.
# The n-th call fails with GH_FAIL_AT=<n>; with GH_KILL_AT=<n> it does its work and kills its caller.
fake_gh_across() {
  local bin="$BATS_TEST_TMPDIR/ghbin"
  mkdir -p "$bin"
  GH_LOG="$BATS_TEST_TMPDIR/gh.log"
  export GH_LOG
  : >"$GH_LOG"
  : >"$GH_LOG.prs"
  printf '#!%s\n' "$BASH" >"$bin/gh"
  cat >>"$bin/gh" <<'GH'
words="$*"
printf '%s %s\n' "$(pwd -P)" "${words//$'\n'/ }" >>"$GH_LOG"
n=$(wc -l <"$GH_LOG")
if [[ ${GH_FAIL_AT:-} == "$n" ]]; then
  echo "gh: something went wrong" >&2
  exit 1
fi
kind="$1 $2"
while [[ $# -gt 0 && $1 != --head ]]; do shift; done
key="$(pwd -P) ${2:-}"
case $kind in
  "issue create") echo "https://example.invalid/issues/$(grep -c '^[^ ]* issue create ' "$GH_LOG")" ;;
  "pr create")
    url="https://example.invalid/pull/$(($(wc -l <"$GH_LOG.prs") + 1))"
    printf '%s %s\n' "$key" "$url" >>"$GH_LOG.prs"
    echo "$url"
    ;;
  "pr list")
    url=$(grep -F "$key " "$GH_LOG.prs" | tail -n 1 | cut -d' ' -f3)
    if [[ -n $url ]]; then
      printf '[{"isCrossRepository":false,"state":"OPEN","url":"%s"}]\n' "$url"
    else
      echo '[]'
    fi
    ;;
esac
[[ ${GH_KILL_AT:-} != "$n" ]] || kill -9 "$PPID"
GH
  chmod +x "$bin/gh"
  PATH="$bin:$PATH"
}

# logged_start <slice> [rule]: a started line in the goal's logbook; with `rule` as `shipit start`
# writes it from the author rule on, without it as the older tool wrote it.
logged_start() {
  local book rule=''
  book="$(user_folder)/goals/demo/logbook.jsonl"
  mkdir -p "$(dirname "$book")"
  [[ ${2:-} == rule ]] && rule=',"author_rule":true'
  printf '{"slice":"%s","event":"started","branch":"slice/demo/%s"%s,"time":"2026-11-21T10:00:00Z","tool":"shipit 0.1.0"}\n' \
    "$1" "$1" "$rule" >>"$book"
}

# admitted_start <call> <role> <model> <effort> <slice>: an admitted line of goal demo in the agent
# record, as the agent gate leaves it before the call returns.
admitted_start() {
  mkdir -p "$(user_folder)"
  printf '{"repo":"%s","event":"admitted","session":"s1","call":"%s","role":"%s","model":"%s","effort":"%s","label":"demo·%s·%s·%s:%s","goal":"demo","slice":"%s","owner_model":false,"time":"2026-11-30T09:00:00Z"}\n' \
    "$(git rev-parse --path-format=absolute --git-common-dir)" \
    "$1" "$2" "$3" "$4" "$5" "$2" "$3" "$4" "$5" >>"$(user_folder)/shipit-makers.jsonl"
}

# admitted_run <agent> <role> <model> <effort> <slice>: the admitted line of call c-<agent> and the
# run line that the call's return adds.
admitted_run() {
  admitted_start "c-$1" "$2" "$3" "$4" "$5"
  printf '{"repo":"%s","event":"run","session":"s1","call":"c-%s","agent":"%s"}\n' \
    "$(git rev-parse --path-format=absolute --git-common-dir)" "$1" "$1" \
    >>"$(user_folder)/shipit-makers.jsonl"
}

# two_repo_goal [setup]: the goal demo over $BACKEND and $FRONTEND, in that order: two repos below
# $PARENT, which is no git repository and is left as the current directory. Both have a committed
# setup and the git hooks. The roadmap is the fixture's: alpha is in backend, beta and gamma in
# frontend. [setup] is the whole setup of frontend (default: the fixture with no check commands).
two_repo_goal() {
  local repo dir setup
  setup=$(fixture_with 'gate.check=[]')
  mkdir -p "$BATS_TEST_TMPDIR/parent"
  PARENT=$(cd "$BATS_TEST_TMPDIR/parent" && pwd -P)
  BACKEND="$PARENT/backend"
  FRONTEND="$PARENT/frontend"
  for repo in "$BACKEND" "$FRONTEND"; do
    mv "$(make_repo)" "$repo"
    cd "$repo" || return 1
    [[ $repo == "$BACKEND" ]] || setup=${1:-$setup}
    write_setup "$setup"
    "$SHIPIT_BIN" init --hook-only >/dev/null
  done
  dir="$(user_folder)/goals/demo"
  mkdir -p "$dir"
  printf '[[repo]]\nname = "backend"\npath = "%s"\n\n[[repo]]\nname = "frontend"\npath = "%s"\n' \
    "$BACKEND" "$FRONTEND" >"$dir/repos.toml"
  cp "$SHIPIT_SRC/tests/fixtures/goal.md" "$dir/goal.v1.md"
  sed -e '/^name = "alpha"$/a repo = "backend"' -e '/^name = "beta"$/a repo = "frontend"' \
    -e '/^name = "gamma"$/a repo = "frontend"' "$SHIPIT_SRC/tests/fixtures/roadmap.md" >"$dir/roadmap.v1.md"
  cd "$PARENT" || return 1
}

# files_of <folder>...: every file below, as text to compare.
files_of() {
  find "$@" -type f -exec cksum {} + | sort
}

# plain_commit <file>: a commit of one new file with no trailer.
plain_commit() {
  printf '%s\n' "$1" >"$1"
  git add "$1"
  git commit -q -m "plain $1"
}
