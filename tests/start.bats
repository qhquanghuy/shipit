#!/usr/bin/env bats

bats_require_minimum_version 1.5.0
load helpers
load slice-helpers
load private-helpers

# cap_setup <n>: the setup with [agents.parallel] slices = <n>, committed on main.
cap_setup() {
  write_setup "$(fixture_with 'gate.check=[]'; printf '\n[agents.parallel]\nslices = %s\n' "$1")"
}

# an_open_gamma: gamma comes after nothing in goal demo, so that two slices can run at once.
an_open_gamma() {
  sed -i '/^name = "gamma"/{n;s/after = \["alpha"\]/after = []/}' "$(user_folder)/goals/demo/roadmap.v1.md"
}

# split_alpha [meets]: alpha is split into a new part alpha-a that owns what alpha owns and meets [meets].
split_alpha() {
  local road
  road="$(user_folder)/goals/demo/roadmap.v1.md"
  sed -i '/^name = "alpha"$/a split_into = ["alpha-a"]' "$road"
  sed -i "/^\[\[proof\]\]/i [[slice]]\nname = \"alpha-a\"\nafter = []\nmeets = [${1:-}]\nowns = [\"src/alpha.rs\", \"docs/alpha/\"]\ntest_drive = false\n" "$road"
}

sh_start() {
  run --separate-stderr "$SHIPIT_BIN" start "$@"
}

@test "start: creates the branch from the base and logs it" {
  make_slice_repo
  plan_ready alpha
  sh_start alpha
  [ "$status" -eq 0 ]
  [ "$output" = "started alpha on slice/demo/alpha; its worktree: $(git rev-parse --show-toplevel)/.shipit/wt/demo/alpha" ]
  [ "$(git rev-parse 'slice/demo/alpha^')" = "$(git rev-parse main)" ]
  [ "$(git show slice/demo/alpha:.shipit/coverage/demo/alpha.toml)" = $'[DW1]\ntests = []' ]
  [ -z "$(git config --get branch.slice/demo/alpha.remote || true)" ]
  [ "$(jq -r 'select(.event == "started") | [.slice, .branch] | join(" ")' "$(user_folder)/goals/demo/logbook.jsonl")" = "alpha slice/demo/alpha" ]
  st
  [[ $(the_line alpha) == "demo/alpha: build plan ready. Next: maker: make the slice on slice/demo/alpha. Claims: plan-review claimed: author, reviewer." ]]
  [[ $output == *"started: 1 of 5"* ]]
}

@test "start: makes the slice's worktree on its branch and names it" {
  make_slice_repo
  plan_ready alpha
  top=$(git rev-parse --show-toplevel)
  sh_start alpha
  [ "$status" -eq 0 ]
  [ "$output" = "started alpha on slice/demo/alpha; its worktree: $top/.shipit/wt/demo/alpha" ]
  [ "$stderr" = "" ]
  git worktree list --porcelain | grep -qxF "worktree $top/.shipit/wt/demo/alpha"
  [ "$(git -C .shipit/wt/demo/alpha symbolic-ref HEAD)" = refs/heads/slice/demo/alpha ]
  [ "$(git symbolic-ref --short HEAD)" = main ]
}

@test "start: a stale folder at the worktree path warns and the start stands" {
  make_slice_repo
  plan_ready alpha
  top=$(git rev-parse --show-toplevel)
  mkdir -p .shipit/wt/demo/alpha
  printf 'x\n' >.shipit/wt/demo/alpha/stale
  sh_start alpha
  [ "$status" -eq 0 ]
  [ "$output" = "started alpha on slice/demo/alpha" ]
  [ "$stderr" = "shipit: could not make the slice's worktree: cannot make the worktree $top/.shipit/wt/demo/alpha (git worktree add $top/.shipit/wt/demo/alpha slice/demo/alpha failed)" ]
  [ -n "$(git branch --list slice/demo/alpha)" ]
}

@test "start: the map skeleton carries each item's line from the newest goal, committed without a checkout" {
  make_slice_repo
  an_open_gamma
  cp "$SHIPIT_SRC/tests/fixtures/goal.md" "$(user_folder)/goals/demo/goal.v1.md"
  plan_ready alpha
  plan_ready gamma
  head=$(git rev-parse HEAD)
  sh_start alpha
  [ "$status" -eq 0 ]
  [ "$(git rev-parse HEAD)" = "$head" ]
  [ "$(git symbolic-ref --short HEAD)" = main ]
  [ -z "$(git status --porcelain --ignore-submodules=none)" ]
  [ ! -e .shipit/coverage ]
  [ "$(git rev-parse 'slice/demo/alpha^')" = "$(git rev-parse main)" ]
  [ "$(git diff --name-status main slice/demo/alpha)" = $'A\t.shipit/coverage/demo/alpha.toml' ]
  [ "$(git show slice/demo/alpha:.shipit/coverage/demo/alpha.toml)" = $'[DW1]\ntext = "The first item."\ntests = []' ]
  printf '## Done-when\n\n1. a\n1. b\n' >"$(user_folder)/goals/demo/goal.v2.md"
  sh_start gamma
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: goal v2 cannot be read: goal: DW1 is numbered twice" ]
  [ -z "$(git branch --list slice/demo/gamma)" ]
  [ "$(jq -c 'select(.event == "started") | .slice' "$(user_folder)/goals/demo/logbook.jsonl")" = '"alpha"' ]
}

@test "start: refused at the parallel cap" {
  make_slice_repo
  cap_setup 1
  an_open_gamma
  plan_ready alpha
  plan_ready gamma
  sh_start alpha
  [ "$status" -eq 0 ]
  sh_start gamma
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: 1 slices are started and not shipped, in demo ([agents.parallel] slices = 1): ship one first" ]
  [ -z "$(git branch --list slice/demo/gamma)" ]
  [ "$(jq -c 'select(.event == "started") | .slice' "$(user_folder)/goals/demo/logbook.jsonl")" = '"alpha"' ]
}

@test "start: the personal settings set the parallel cap that start and status read" {
  make_slice_repo
  an_open_gamma
  plan_ready alpha
  plan_ready gamma
  mkdir -p "$XDG_CONFIG_HOME/shipit"
  printf '[agents.parallel]\nslices = 1\n' >"$XDG_CONFIG_HOME/shipit/user.toml"
  sh_start alpha
  [ "$status" -eq 0 ]
  sh_start gamma
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: 1 slices are started and not shipped, in demo ([agents.parallel] slices = 1): ship one first" ]
  st
  [ "$status" -eq 0 ]
  [[ $(head -n1 <<<"$output") == *"started: 1 of 1" ]]
}

@test "start: the branches of a completed goal do not count against the cap and give one status line" {
  make_slice_repo
  cap_setup 1
  plan_ready alpha
  mkdir -p "$(user_folder)/metrics" "$(user_folder)/used"
  printf '[complete]\nissues = []\n' >"$(user_folder)/metrics/gone.toml"
  : >"$(user_folder)/used/old"
  git branch slice/gone/one main
  git update-ref refs/remotes/origin/slice/gone/one main
  git update-ref refs/remotes/origin/slice/gone/two main
  git branch slice/old/three main
  sh_start alpha
  [ "$status" -eq 0 ]
  st
  [ "$status" -eq 0 ]
  [ "$(head -n1 <<<"$output")" = "open findings: must fix 0, must answer 0, nice to fix 0 · started: 1 of 1" ]
  [ "$(tail -n1 <<<"$output")" = "old slice branches of completed goals (gone, old): 3, not counted against the cap. Next: git fetch --prune, then delete the local branches slice/gone/one, slice/old/three" ]
  st --goal demo
  [ "$status" -eq 0 ]
  [[ $output != *"old slice branches"* ]]
}

@test "start: the cap counts across goals" {
  make_slice_repo
  cap_setup 1
  add_goal v1
  add_goal w2
  plan_ready alpha v1
  plan_ready alpha w2
  sh_start alpha --goal v1
  [ "$status" -eq 0 ]
  sh_start alpha --goal w2
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: 1 slices are started and not shipped, in v1 ([agents.parallel] slices = 1): ship one first" ]
  [ -z "$(git branch --list slice/w2/alpha)" ]
}

@test "start: refused while a started slice of another goal owns overlapping paths" {
  make_slice_repo
  add_goal v1
  add_goal w2
  plan_ready alpha v1
  plan_ready alpha w2
  sh_start alpha --goal v1
  [ "$status" -eq 0 ]
  sh_start alpha --goal w2
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: w2/alpha and v1/alpha own overlapping paths (docs/alpha, src/alpha.rs): wait for v1/alpha to ship" ]
  [ -z "$(git branch --list slice/w2/alpha)" ]
}

@test "start: the branch is slice/<goal>/<slice>" {
  make_slice_repo
  add_goal w2
  plan_ready alpha w2
  sh_start alpha --goal w2
  [ "$status" -eq 0 ]
  [ -n "$(git branch --list slice/w2/alpha)" ]
  [ -z "$(git branch --list 'slice/demo/*')" ]
  [ -f "$(user_folder)/goals/w2/logbook.jsonl" ]
}

@test "start: --goal, else the current branch, else the only goal" {
  make_slice_repo
  plan_ready alpha
  add_goal w2
  plan_ready alpha w2
  sh_start alpha
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: more than one goal in the store (demo, w2): pass --goal <name>" ]
  git checkout -q -b slice/w2/other
  sh_start alpha
  [ "$status" -eq 0 ]
  [[ $output == "started alpha on slice/w2/alpha;"* ]]
  sh_start alpha --goal nope
  [ "$status" -eq 2 ]
  [ "$stderr" = 'shipit: no goal named "nope" in the store' ]
}

@test "start: refused before the build plan counts or while an after slice is not shipped" {
  make_slice_repo
  sh_start beta
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: beta is planned: its build plan needs a counting review first" ]
  plan_ready beta
  sh_start beta
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: wait for alpha to ship" ]
  [ -z "$(git branch --list slice/demo/beta)" ]
  ship_entry alpha
  sh_start beta
  [ "$status" -eq 0 ]
}

@test "start: refused when the branch exists, and a proof step or an unknown slice exits 2" {
  make_slice_repo
  plan_ready alpha
  git branch slice/demo/alpha main
  sh_start alpha
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: slice/demo/alpha already exists: the slice is started" ]
  sh_start proof
  [ "$status" -eq 2 ]
  [ "$stderr" = 'shipit: "proof" is a proof step: it has no branch to start' ]
  sh_start nowhere
  [ "$status" -eq 2 ]
  [ "$stderr" = 'shipit: no slice named "nowhere" in the roadmap of goal "demo"' ]
}

@test "start: a goal name used on the remote is refused for its first slice, not for later ones" {
  make_slice_repo
  cap_setup 2
  an_open_gamma
  plan_ready alpha
  plan_ready gamma
  git init -q --bare "$BATS_TEST_TMPDIR/origin.git"
  git remote add origin "$BATS_TEST_TMPDIR/origin.git"
  git push -q origin main
  git push -q origin main:refs/heads/slice/demo/zzz
  git fetch -q origin
  sh_start alpha
  [ "$status" -eq 2 ]
  [ "$stderr" = 'shipit: goal "demo" is already used (origin/slice/demo/zzz): pick another goal name; if the remote branches are new, fetch first' ]
  [ -z "$(git branch --list slice/demo/alpha)" ]
  git push -q origin --delete slice/demo/zzz
  git fetch -q --prune origin
  sh_start alpha
  [ "$status" -eq 0 ]
  git push -q origin slice/demo/alpha
  git fetch -q origin
  sh_start gamma
  [ "$status" -eq 0 ]
}

@test "start: keeps the worktree folder out of git once, in the common dir, and never the coverage maps" {
  make_slice_repo
  an_open_gamma
  plan_ready alpha
  plan_ready gamma
  sh_start alpha
  [ "$status" -eq 0 ]
  common=$(git rev-parse --path-format=absolute --git-common-dir)
  [ "$(grep -cxF '/.shipit/wt/' "$common/info/exclude")" -eq 1 ]
  [ "$(grep -cxF '/.claude/worktrees/' "$common/info/exclude")" -eq 1 ]
  [ -z "$(git status --porcelain --ignore-submodules=none)" ]
  run bash -c 'cd .shipit/wt/demo/alpha && "$SHIPIT_BIN" start gamma'
  [ "$status" -eq 0 ]
  [ "$(grep -cxF '/.shipit/wt/' "$common/info/exclude")" -eq 1 ]
  [ "$(grep -cxF '/.claude/worktrees/' "$common/info/exclude")" -eq 1 ]
  [ "$(grep -cE '^/\.(shipit/wt|claude/worktrees)/$' "$common/info/exclude")" -eq 2 ]
  mkdir -p .shipit/coverage/demo
  touch .shipit/coverage/demo/alpha.toml
  run git check-ignore -q .shipit/coverage/demo/alpha.toml
  [ "$status" -eq 1 ]
}

@test "start: names the worktree under the top of the main working copy, from a subfolder or another worktree" {
  make_slice_repo
  an_open_gamma
  plan_ready alpha
  plan_ready gamma
  top=$(git rev-parse --show-toplevel)
  mkdir -p sub/deeper
  run --separate-stderr bash -c 'cd sub/deeper && "$SHIPIT_BIN" start alpha'
  [ "$status" -eq 0 ]
  [ "$output" = "started alpha on slice/demo/alpha; its worktree: $top/.shipit/wt/demo/alpha" ]
  run --separate-stderr bash -c 'cd .shipit/wt/demo/alpha && "$SHIPIT_BIN" start gamma'
  [ "$status" -eq 0 ]
  [ "$output" = "started gamma on slice/demo/gamma; its worktree: $top/.shipit/wt/demo/gamma" ]
}

# in_separate_git_dir <path>: the repo of the current directory with its git folder moved to <path>.
in_separate_git_dir() {
  mkdir -p "$(dirname "$1")"
  git init -q --separate-git-dir "$1"
}

@test "start: a git folder kept outside the project still names the worktree under the project" {
  make_slice_repo
  top=$(git rev-parse --show-toplevel)
  in_separate_git_dir "$BATS_TEST_TMPDIR/store/.git"
  plan_ready alpha
  sh_start alpha
  [ "$status" -eq 0 ]
  [ "$output" = "started alpha on slice/demo/alpha; its worktree: $top/.shipit/wt/demo/alpha" ]
  [ "$stderr" = "" ]
  [ -d "$top/.shipit/wt/demo/alpha" ]
}

@test "start: a git folder not named .git still names a start from a slice worktree under the project" {
  make_slice_repo
  an_open_gamma
  top=$(git rev-parse --show-toplevel)
  in_separate_git_dir "$BATS_TEST_TMPDIR/store/project.git"
  plan_ready alpha
  plan_ready gamma
  sh_start alpha
  [ "$status" -eq 0 ]
  run --separate-stderr bash -c 'cd .shipit/wt/demo/alpha && "$SHIPIT_BIN" start gamma'
  [ "$status" -eq 0 ]
  [ "$output" = "started gamma on slice/demo/gamma; its worktree: $top/.shipit/wt/demo/gamma" ]
  [ -d "$top/.shipit/wt/demo/gamma" ]
}

@test "start: the skeleton commit keeps every file already under .shipit" {
  make_slice_repo
  mkdir -p .shipit/coverage/v1 .shipit/coverage/demo .shipit/other
  printf 'DW1 = ["x"]\n' >.shipit/coverage/v1/x.toml
  printf 'DW3 = ["y"]\n' >.shipit/coverage/demo/gamma.toml
  printf 'y\n' >.shipit/other/y
  git add .shipit
  git commit -q -m "files under .shipit"
  plan_ready alpha
  sh_start alpha
  [ "$status" -eq 0 ]
  [ "$(git diff --name-status main slice/demo/alpha)" = $'A\t.shipit/coverage/demo/alpha.toml' ]
}

@test "start: a branch made by someone else just before the commit is never moved" {
  make_slice_repo
  plan_ready alpha
  local other real bin
  other=$(git rev-parse HEAD)
  git commit -q --allow-empty -m "the base moves on"
  real=$(command -v git)
  bin="$BATS_TEST_TMPDIR/gitbin"
  mkdir -p "$bin"
  printf '#!%s\n' "$BASH" >"$bin/git"
  cat >>"$bin/git" <<WRAP
if [ "\$1" = update-ref ]; then
  "$real" branch slice/demo/alpha "$other"
fi
exec "$real" "\$@"
WRAP
  chmod +x "$bin/git"
  PATH="$bin:$PATH" sh_start alpha
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: cannot create the branch slice/demo/alpha at main" ]
  [ "$(git rev-parse slice/demo/alpha)" = "$other" ]
  [ -z "$(jq -c 'select(.event == "started")' "$(user_folder)/goals/demo/logbook.jsonl" 2>/dev/null)" ]
}

@test "start: with no git identity the refusal names user.name and user.email" {
  make_slice_repo
  plan_ready alpha
  git config --unset user.name
  git config --unset user.email
  git config user.useConfigOnly true
  GIT_AUTHOR_NAME='' GIT_COMMITTER_NAME='' GIT_AUTHOR_EMAIL='' GIT_COMMITTER_EMAIL='' sh_start alpha
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: cannot create the branch slice/demo/alpha at main: git commit-tree failed; it needs user.name and user.email (git config user.name <name>; git config user.email <email>)" ]
  [ -z "$(git branch --list slice/demo/alpha)" ]
}

@test "start: a refused branch leaves no worktree folder in the exclude file" {
  make_slice_repo
  plan_ready alpha
  git config --unset user.name
  git config --unset user.email
  git config user.useConfigOnly true
  GIT_AUTHOR_NAME='' GIT_COMMITTER_NAME='' GIT_AUTHOR_EMAIL='' GIT_COMMITTER_EMAIL='' sh_start alpha
  [ "$status" -eq 2 ]
  run grep -E '^/\.(shipit/wt|claude/worktrees)/$' "$(git rev-parse --path-format=absolute --git-common-dir)/info/exclude"
  [ "$status" -eq 1 ]
}

@test "start: a base where .shipit is a file is refused, and the file is kept" {
  make_slice_repo
  printf 'keep me\n' >.shipit
  git add .shipit
  git commit -q -m "a file named .shipit"
  plan_ready alpha
  sh_start alpha
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: cannot create the branch slice/demo/alpha at main: .shipit on main is not a folder, and the map .shipit/coverage/demo/alpha.toml needs one there; the start never replaces it" ]
  [ -z "$(git branch --list slice/demo/alpha)" ]
  [ "$(git show main:.shipit)" = "keep me" ]
}

@test "start: a base that already has the same map still reads build plan ready" {
  make_slice_repo
  mkdir -p .shipit/coverage/demo
  printf '[DW1]\ntests = []\n' >.shipit/coverage/demo/alpha.toml
  git add .shipit
  git commit -q -m "the skeleton is already on the base"
  plan_ready alpha
  sh_start alpha
  [ "$status" -eq 0 ]
  [ -z "$(git diff --name-status main slice/demo/alpha)" ]
  st
  [[ $(the_line alpha) == "demo/alpha: build plan ready. Next: maker: make the slice on slice/demo/alpha. Claims: plan-review claimed: author, reviewer." ]]
}

@test "start: a setup-only slice still passes shipit check" {
  make_slice_repo
  plan_ready alpha
  sh_start alpha
  [ "$status" -eq 0 ]
  cd .shipit/wt/demo/alpha
  write_setup "$(fixture_with 'gate.check=[]' 'gate.max_files=61')"
  run --separate-stderr "$SHIPIT_BIN" check
  [ "$status" -eq 0 ]
  [[ $stderr == *"this slice changes the checks (gate.max_files); setup change: the owner approves it by merging"* ]]
}

@test "start: a split slice is refused and names its parts" {
  make_slice_repo
  split_alpha
  sh_start alpha
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: alpha is split into alpha-a: start one of its parts" ]
  [ -z "$(git branch --list slice/demo/alpha)" ]
}

@test "start: a light slice starts without a plan review, and a full one is refused" {
  make_slice_repo
  an_open_gamma
  write_build_plan alpha "the plan"
  sh_start alpha
  [ "$status" -eq 0 ]
  [[ $output == "started alpha on slice/demo/alpha;"* ]]
  write_build_plan gamma "the plan"
  lg gamma raise --reason "a risky change"
  sh_start gamma
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: gamma is planned: its build plan needs a counting review first" ]
  [ -z "$(git branch --list slice/demo/gamma)" ]
}

@test "start: a goal with no roadmap starts its one slice, named after the goal" {
  make_slice_repo
  own_goal solo
  cp "$SHIPIT_SRC/tests/fixtures/goal.md" "$(user_folder)/goals/solo/goal.v1.md"
  write_build_plan solo "the plan" solo
  sh_start solo --goal solo
  [ "$status" -eq 0 ]
  [[ $output == "started solo on slice/solo/solo;"* ]]
  local map
  map="$(git show slice/solo/solo:.shipit/coverage/solo/solo.toml)"
  [[ $map == *"[DW1]"* ]]
  [[ $map == *'text = "The first item."'* ]]
  st
  [[ $(the_line solo solo) == "solo/solo: build plan ready."* ]]
}

# plan_at <commit>: a reviewed build plan of alpha that names src/alpha.rs and docs/alpha, read at <commit>.
plan_at() {
  reviewed_plan alpha "$(files_part "$1" src/alpha.rs docs/alpha/)"
}

# nothing_started: goal demo has no slice branch, start mark, start entry or worktree.
nothing_started() {
  [ -z "$(git branch --list 'slice/*')" ]
  [ ! -e "$(store)/started" ]
  [ -z "$(jq -c 'select(.event == "started")' "$(user_folder)/goals/demo/logbook.jsonl")" ]
  [ ! -e .shipit/wt ]
}

@test "start: refused when a file the build plan names changed since the plan was read, and started once the plan is updated" {
  make_slice_repo
  local old new
  old=$(git rev-parse HEAD)
  plan_at "$old"
  mkdir src
  touch src/alpha.rs src/other.rs
  git add src
  git commit -q -m "a named file and another one"
  new=$(git rev-parse HEAD)
  sh_start alpha
  [ "$status" -eq 1 ]
  [ -z "$output" ]
  [ "$stderr" = "shipit: files that the build plan of alpha names changed since $old: src/alpha.rs; update the build plan to $new first (shipit-slice, step 2)" ]
  nothing_started
  plan_at "$new"
  sh_start alpha
  [ "$status" -eq 0 ]
  [ -z "$stderr" ]
}

@test "start: refused when the repository does not have the commit the build plan was read at" {
  make_slice_repo
  local gone=1111111111111111111111111111111111111111
  plan_at "$gone"
  sh_start alpha
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: the build plan of alpha was read at $gone, which this repository does not have; update the build plan to $(git rev-parse HEAD) first (shipit-slice, step 2)" ]
  nothing_started
}

@test "start: a build plan with no list of files starts with a note" {
  make_slice_repo
  reviewed_plan alpha "the plan"
  sh_start alpha
  [ "$status" -eq 0 ]
  [ "$stderr" = "shipit: the build plan of alpha names no files, so changes since its review are not looked for" ]
}

@test "start: a stored build plan whose list of files cannot be read stops the start" {
  make_slice_repo
  plan_at a0e4914
  sh_start alpha
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: the build plan of alpha has a Files part that cannot be read: .commit: must be a full commit id" ]
  nothing_started
}

# after <slice> <names>: what a slice of goal demo follows, as the names in the TOML list.
after() {
  sed -i "/^name = \"$1\"$/{n;s/.*/after = [$2]/}" "$(user_folder)/goals/demo/roadmap.v1.md"
}

# not_made <slice>: the slice has no branch, no record of a slice below and no start mark.
not_made() {
  [ -z "$(git branch --list "slice/demo/$1")" ]
  [ ! -e "$(store)/stands-on/demo/$1.toml" ]
  [ ! -e "$(store)/started/demo/$1" ]
}

# waits <slice> <names>: the start is refused until <names> have shipped, and nothing is made.
waits() {
  sh_start "$1" --goal demo
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: wait for $2 to ship" ]
  not_made "$1"
}

@test "start: a slice is made on the open branch of the slice it follows once that one is ready to ship" {
  local top alpha
  suite_repo
  top=$PWD
  sed -i 's|^owns = \["src/beta.rs"\]|owns = ["src/beta.rs", "src/alpha.rs"]|' "$(user_folder)/goals/demo/roadmap.v1.md"
  add_goal other
  plan_ready beta
  ready alpha DW1
  alpha=$(git rev-parse HEAD)
  git checkout -q main
  git branch slice/other/beta main
  sh_start beta --goal demo
  [ "$status" -eq 1 ]
  [[ $stderr == *"other/beta"*"src/beta.rs"* ]]
  not_made beta
  git branch -q -D slice/other/beta

  sh_start beta --goal demo
  [ "$status" -eq 0 ]
  [ "$output" = "started beta on slice/demo/beta, made on slice/demo/alpha until that one is merged; its worktree: $top/.shipit/wt/demo/beta" ]
  [ "$(git rev-parse 'slice/demo/beta^')" = "$alpha" ]
  [ "$(cat "$(store)/stands-on/demo/beta.toml")" = $'branch = "slice/demo/alpha"\ncommit = "'"$alpha"'"' ]
  [ "$(git -C .shipit/wt/demo/beta symbolic-ref --short HEAD)" = slice/demo/beta ]
}

@test "start: a slice still waits when the one it follows is not ready, stands on another, or is not the only one" {
  local road
  suite_repo
  road="$(user_folder)/goals/demo/roadmap.v1.md"
  sed -i -e 's/^test_drive = true/test_drive = false/' \
    -e '/^\[\[proof\]\]/i [[slice]]\nname = "delta"\nafter = ["beta"]\nmeets = []\nowns = ["src/delta.rs"]\ntest_drive = false\n' "$road"
  after gamma ''
  plan_ready alpha
  plan_ready beta
  plan_ready delta
  mapped_work alpha DW1
  check_here
  git checkout -q main
  waits beta alpha

  "$SHIPIT_BIN" receipt informed-review alpha --author sonnet:high --by opus:high --result approve >/dev/null
  after beta '"alpha", "gamma"'
  waits beta "alpha, gamma"

  plain_commit gamma-1
  ship_entry gamma demo "$(git rev-parse HEAD)"
  waits beta alpha

  git checkout -q slice/demo/alpha
  git merge -q --no-edit main
  check_here
  git checkout -q main
  sh_start beta --goal demo
  [ "$status" -eq 0 ]
  (
    cd .shipit/wt/demo/beta
    plain_commit beta-1
    commit_map demo beta 'DW2 = ["one"]'
    check_here
  )
  "$SHIPIT_BIN" receipt informed-review beta --author sonnet:high --by opus:high --result approve >/dev/null
  st
  [[ $(the_line beta) == "demo/beta: checked. Next: wait for alpha to ship. "* ]]
  waits delta beta
}

@test "start: the build plan of a slice made on another is compared with that one" {
  local base alpha
  suite_repo
  base=$(git rev-parse HEAD)
  reviewed_plan beta "$(files_part "$base" alpha-1)"
  ready alpha DW1
  alpha=$(git rev-parse HEAD)
  git checkout -q main
  sh_start beta
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: files that the build plan of beta names changed since $base: alpha-1; update the build plan to $alpha first (shipit-slice, step 2)" ]
  not_made beta

  reviewed_plan beta "$(files_part "$alpha" alpha-1)"
  plain_commit alpha-1
  sh_start beta
  [ "$status" -eq 0 ]
  [ -z "$stderr" ]
}

@test "start: a start on the base removes the record of an earlier start" {
  make_slice_repo
  plan_ready beta
  ship_entry alpha
  stands_on beta alpha "$(git rev-parse main)"
  sh_start beta
  [ "$status" -eq 0 ]
  [ "$output" = "started beta on slice/demo/beta; its worktree: $PWD/.shipit/wt/demo/beta" ]
  [ ! -e "$(store)/stands-on/demo/beta.toml" ]
}

# across_goal: two_repo_goal with no git hooks, since they run the installed shipit, and a gamma that
# waits for nothing.
across_goal() {
  two_repo_goal "$@"
  rm -f "$BACKEND/.git/hooks/pre-push" "$BACKEND/.git/hooks/pre-commit" \
    "$FRONTEND/.git/hooks/pre-push" "$FRONTEND/.git/hooks/pre-commit"
  sed -i '/^name = "gamma"$/,/^meets/s/^after = .*/after = []/' "$(user_folder)/goals/demo/roadmap.v1.md"
}

@test "start: over several repositories, the branch, the map and the worktree are made in the slice's repository" {
  local refs before
  across_goal
  plan_ready alpha
  plan_ready gamma
  refs=$(git -C "$FRONTEND" for-each-ref)
  before=$(files_of "$FRONTEND")
  sh_start alpha --goal demo
  [ "$status" -eq 0 ]
  [ "$output" = "started alpha on slice/demo/alpha; its worktree: $BACKEND/.shipit/wt/demo/alpha" ]
  [ "$(git -C "$BACKEND" show slice/demo/alpha:.shipit/coverage/demo/alpha.toml)" = $'[DW1]\ntext = "The first item."\ntests = []' ]
  [ "$(git -C "$BACKEND/.shipit/wt/demo/alpha" symbolic-ref HEAD)" = refs/heads/slice/demo/alpha ]
  grep -qxF '/.shipit/wt/' "$BACKEND/.git/info/exclude"
  grep -qxF '/.claude/worktrees/' "$BACKEND/.git/info/exclude"
  [ -e "$BACKEND/.git/shipit/started/demo/alpha" ]
  [ "$(git -C "$FRONTEND" for-each-ref)" = "$refs" ]
  [ "$(files_of "$FRONTEND")" = "$before" ]
  [ "$(ls -A "$PARENT")" = $'backend\nfrontend' ]
  cd "$BACKEND"
  refs=$(git for-each-ref)
  before=$(files_of "$BACKEND")
  sh_start gamma
  [ "$status" -eq 0 ]
  [ "$output" = "started gamma on slice/demo/gamma; its worktree: $FRONTEND/.shipit/wt/demo/gamma" ]
  [ "$(git -C "$FRONTEND/.shipit/wt/demo/gamma" symbolic-ref HEAD)" = refs/heads/slice/demo/gamma ]
  [ "$(git for-each-ref)" = "$refs" ]
  [ "$(files_of "$BACKEND")" = "$before" ]
}

@test "start: over several repositories, a slice follows the base and the private setup of its own repository" {
  across_goal
  git -C "$FRONTEND" rm -q .config/shipit.toml
  git -C "$FRONTEND" commit -q -m "no committed setup"
  git -C "$FRONTEND" branch -m main trunk
  (cd "$FRONTEND" && private_setup "$(fixture_with 'gate.check=[]' 'gate.base="trunk"')")
  plan_ready gamma
  sh_start gamma --goal demo
  [ "$status" -eq 0 ]
  [ "$(git -C "$FRONTEND" rev-parse slice/demo/gamma)" = "$(git -C "$FRONTEND" rev-parse trunk)" ]
  [ -f "$FRONTEND/.git/shipit/coverage/demo/gamma.toml" ]
  [ -z "$(git -C "$BACKEND" for-each-ref 'refs/heads/slice')" ]
}

@test "start: over several repositories, a slice whose repository is gone or not named is refused and nothing is written" {
  local road before
  across_goal
  road="$(user_folder)/goals/demo/roadmap.v1.md"
  plan_ready alpha
  plan_ready gamma
  cp "$road" "$BATS_TEST_TMPDIR/whole.md"
  mv "$FRONTEND" "$BATS_TEST_TMPDIR/moved"
  before=$(files_of "$(user_folder)" "$BACKEND" "$BATS_TEST_TMPDIR/moved")
  sh_start gamma --goal demo
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: repository frontend: no git working copy at $FRONTEND; if it moved: shipit store repo frontend=<new path> --goal demo" ]
  [ "$(files_of "$(user_folder)" "$BACKEND" "$BATS_TEST_TMPDIR/moved")" = "$before" ]
  mv "$BATS_TEST_TMPDIR/moved" "$FRONTEND"
  sed -i '/^name = "gamma"$/{n;d}' "$road"
  before=$(files_of "$(user_folder)" "$BACKEND" "$FRONTEND")
  sh_start gamma --goal demo
  [ "$status" -eq 2 ]
  [ "$stderr" = 'shipit: slice "gamma" names no repository of goal "demo" (backend, frontend): store a roadmap version that names one' ]
  [ "$(files_of "$(user_folder)" "$BACKEND" "$FRONTEND")" = "$before" ]
  cp "$BATS_TEST_TMPDIR/whole.md" "$road"
  mv "$FRONTEND" "$BATS_TEST_TMPDIR/moved"
  sh_start alpha --goal demo
  [ "$status" -eq 0 ]
}

@test "start: over several repositories, the first start in each one refuses a goal name that its remote has used" {
  across_goal
  plan_ready alpha
  plan_ready beta
  plan_ready gamma
  git -C "$FRONTEND" update-ref refs/remotes/origin/slice/demo/old main
  sh_start alpha --goal demo
  [ "$status" -eq 0 ]
  sh_start gamma --goal demo
  [ "$status" -eq 2 ]
  [ "$stderr" = 'shipit: goal "demo" is already used (origin/slice/demo/old): pick another goal name; if the remote branches are new, fetch first' ]
  [ -z "$(git -C "$FRONTEND" branch --list slice/demo/gamma)" ]
  git -C "$FRONTEND" update-ref -d refs/remotes/origin/slice/demo/old
  sh_start gamma --goal demo
  [ "$status" -eq 0 ]
  ship_entry gamma
  ship_entry alpha
  git -C "$FRONTEND" update-ref refs/remotes/origin/slice/demo/gamma slice/demo/gamma
  sh_start beta --goal demo
  [ "$status" -eq 0 ]
}

@test "start: over several repositories, a slice waits for one in another repository, and the others run at the same time" {
  across_goal
  (cd "$BACKEND" && cap_setup 1)
  (cd "$FRONTEND" && cap_setup 1)
  sed -i '/^name = "gamma"$/,/^owns/s|^owns = .*|owns = ["src/alpha.rs", "docs/alpha/"]|' "$(user_folder)/goals/demo/roadmap.v1.md"
  plan_ready alpha
  plan_ready beta
  plan_ready gamma
  sh_start alpha --goal demo
  [ "$status" -eq 0 ]
  sh_start gamma --goal demo
  [ "$status" -eq 0 ]
  sh_start beta --goal demo
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: wait for alpha to ship" ]
  ship_entry alpha
  sh_start beta --goal demo
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: 1 slices are started and not shipped, in demo ([agents.parallel] slices = 1): ship one first" ]
  ship_entry gamma
  sh_start beta --goal demo
  [ "$status" -eq 0 ]
}
