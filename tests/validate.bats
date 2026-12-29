#!/usr/bin/env bats

bats_require_minimum_version 1.5.0
load helpers
load slice-helpers

# write_review <file>: a valid second opinion with one finding of each class.
write_review() {
  {
    printf '## Form\n\n```toml\nkind = "second-opinion"\noutcome = "approve-after-fixes"\ninput = "the change"\n```\n\n'
    printf '## Summary\nA small change.\n\n## Correctness\n- none found: the one case is covered\n\n## Security\n- none found: no input is read\n\n## Performance\n- not relevant: no loops\n\n'
    printf '## Findings\n- issue (blocking): a name is wrong\n- nitpick: a comma\n- question: why a loop?\n\n'
    printf '## Verified\n- `cargo test`: passed\n\n## Inferred\n- none\n\n## Unverifiable\n- none\n'
  } >"$1"
}

@test "validate: a file is read from the caller's folder, in a subfolder of the repo" {
  repo=$(make_repo)
  mkdir -p "$repo/sub"
  write_review "$repo/out.md"
  cd "$repo/sub"
  run --separate-stderr "$SHIPIT_BIN" validate second-opinion ../out.md
  [ "$status" -eq 0 ]
  [ -z "$stderr" ]
  [ "$output" = 'valid second-opinion: approve-after-fixes (1 must fix, 1 nice to fix, 1 must answer)
Next: shipit receipt second-opinion <slice> --from ../out.md' ]
}

@test "validate: a review prints its result and the findings by class" {
  repo=$(make_repo)
  cd "$repo"
  write_review review.md
  run --separate-stderr "$SHIPIT_BIN" validate second-opinion review.md
  [ "$status" -eq 0 ]
  [ "$output" = 'valid second-opinion: approve-after-fixes (1 must fix, 1 nice to fix, 1 must answer)
Next: shipit receipt second-opinion <slice> --from review.md' ]
}

@test "validate: a checked plan review or test drive names shipit receipt --from as the next step, and a merged review names none" {
  repo=$(make_repo)
  cd "$repo"
  {
    printf '## Form\n\n```toml\nkind = "plan-review"\noutcome = "approve"\ninput = "a build plan"\n```\n\n'
    printf '## Summary\nIt holds.\n\n## Done-when\n- [covered] DW1: slice alpha\n\n'
    printf '## Verified\n- none\n\n## Inferred\n- none\n\n## Unverifiable\n- none\n'
  } >plan.md
  run --separate-stderr "$SHIPIT_BIN" validate plan-review plan.md
  [ "$status" -eq 0 ]
  [ "${lines[1]}" = 'Next: shipit receipt plan-review <slice|roadmap> --from plan.md' ]
  {
    printf '## Form\n\n```toml\nkind = "test-drive"\noutcome = "pass"\ninput = "the built result"\n```\n\n'
    printf '## Done-when\n- [pass] DW1: it ran\n\n## Exploration\nNothing else.\n\n'
    printf '## Verified\n- none\n\n## Inferred\n- none\n\n## Unverifiable\n- none\n'
  } >drive.md
  run --separate-stderr "$SHIPIT_BIN" validate test-drive drive.md
  [ "$status" -eq 0 ]
  [ "${lines[1]}" = 'Next: shipit receipt test-drive <slice> --from drive.md' ]
  {
    printf '## Form\n\n```toml\nkind = "review"\noutcome = "approve"\ninput = "the change"\n```\n\n'
    printf '## Summary\nIt holds.\n\n## Claim\nAdds a line.\n\n## Teach-back\n- [matches] a.txt: adds a line\n\n'
    printf '## Reading path\n- none\n\n## Other files\n- none\n\n## Look here\n- a.txt:1: the only line\n\n'
    printf '## Correctness\n- none found: one case\n\n## Security\n- none found: no input\n\n## Performance\n- none found: no loop\n\n## Skipped\n- none\n\n'
    printf '## Verified\n- none\n\n## Inferred\n- none\n\n## Unverifiable\n- none\n'
  } >merged.md
  run --separate-stderr "$SHIPIT_BIN" validate review merged.md
  [ "$status" -eq 0 ]
  [ "$output" = 'valid review: approve (0 must fix, 0 nice to fix, 0 must answer)' ]
}

@test "validate: an invalid output exits 1 and lists each problem" {
  repo=$(make_repo)
  cd "$repo"
  printf '## Form\n\n```toml\nkind = "second-opinion"\noutcome = "approve"\ninput = "x"\n```\n\n## Summary\nA change.\n' >bad.md
  run --separate-stderr "$SHIPIT_BIN" validate second-opinion bad.md
  [ "$status" -eq 1 ]
  [ -z "$output" ]
  [ "$stderr" = 'shipit: bad.md is not a valid second-opinion:
  part "Correctness" is missing
  part "Security" is missing
  part "Performance" is missing
  part "Verified" is missing
  part "Inferred" is missing
  part "Unverifiable" is missing' ]
}

@test "validate: the five plain forms are unknown kinds" {
  repo=$(make_repo)
  cd "$repo"
  write_review out.md
  for kind in decision-point scout-report model-advice explanation known-issue; do
    run --separate-stderr "$SHIPIT_BIN" validate "$kind" out.md
    [ "$status" -eq 2 ]
    [ -z "$output" ]
    [ "$stderr" = "shipit: unknown kind \"$kind\"; kinds: build-plan, informed-review, plan-review, review, roadmap, second-opinion, test-drive" ]
  done
}

@test "validate: a missing file, an unknown kind and a missing argument exit 2" {
  repo=$(make_repo)
  cd "$repo"
  run --separate-stderr "$SHIPIT_BIN" validate second-opinion nowhere.md
  [ "$status" -eq 2 ]
  [ "$stderr" = 'shipit: no file at nowhere.md' ]
  write_review out.md
  run --separate-stderr "$SHIPIT_BIN" validate nonsense out.md
  [ "$status" -eq 2 ]
  [ "$stderr" = 'shipit: unknown kind "nonsense"; kinds: build-plan, informed-review, plan-review, review, roadmap, second-opinion, test-drive' ]
  run --separate-stderr "$SHIPIT_BIN" validate second-opinion
  [ "$status" -eq 2 ]
  [ "$stderr" = 'shipit: usage: shipit validate <kind> <file> [--goal <name> | --goal-file <path>]' ]
}

@test "validate: a missing setup stops it" {
  repo=$(make_repo)
  cd "$repo"
  write_review out.md
  git rm -q .config/shipit.toml
  git commit -q -m "drop setup"
  run --separate-stderr "$SHIPIT_BIN" validate second-opinion out.md
  [ "$status" -eq 2 ]
  [ "$stderr" = 'shipit: no setup file at .config/shipit.toml (see docs/setup.md)' ]
}

# write_roadmap <file>: the formats' roadmap fixture, wrapped as this kind's output.
write_roadmap() {
  {
    printf '## Form\n\n```toml\nkind = "roadmap"\noutcome = "ready-for-review"\ninput = "a goal"\n```\n\n'
    cat "$SHIPIT_SRC/tests/fixtures/roadmap.md"
    printf '\n## Goal\nThe demo goal.\n\n## Shared contracts\n- none\n\n## Owner decisions\n- none\n\n## Risks\n- none\n'
  } >"$1"
}

# name_repos <draft>: alpha in backend, beta and gamma in frontend
name_repos() {
  sed -i -e '/^name = "alpha"$/a repo = "backend"' -e '/^name = "beta"$/a repo = "frontend"' -e '/^name = "gamma"$/a repo = "frontend"' "$1"
}

# bigger_goal: the goal fixture with a fourth done-when item that no slice meets.
bigger_goal() {
  sed 's/^3\. The third item\./3. The third item.\n4. The fourth item./' "$SHIPIT_SRC/tests/fixtures/goal.md"
}

@test "validate: a roadmap needs its goal, and only a roadmap takes one" {
  repo=$(make_repo)
  cd "$repo"
  write_roadmap road.md
  write_review out.md
  run --separate-stderr "$SHIPIT_BIN" validate roadmap road.md
  [ "$status" -eq 2 ]
  [ "$stderr" = 'shipit: the roadmap needs its goal: shipit validate roadmap <file> --goal <name> or --goal-file <path>' ]
  run --separate-stderr "$SHIPIT_BIN" validate second-opinion out.md --goal demo
  [ "$status" -eq 2 ]
  [ "$stderr" = 'shipit: --goal and --goal-file are only for the roadmap, and only one of them' ]
  run --separate-stderr "$SHIPIT_BIN" validate roadmap road.md --goal demo --goal-file "$SHIPIT_SRC/tests/fixtures/goal.md"
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: --goal and --goal-file are only for the roadmap, and only one of them" ]
}

@test "validate: a roadmap is held against its goal file, read from the caller's folder" {
  repo=$(make_repo)
  mkdir -p "$repo/sub"
  cd "$repo/sub"
  write_roadmap ../road.md
  cp "$SHIPIT_SRC/tests/fixtures/goal.md" ../goal.md
  run --separate-stderr "$SHIPIT_BIN" validate roadmap ../road.md --goal-file ../goal.md
  [ "$status" -eq 0 ]
  [ "$output" = 'valid roadmap: ready-for-review' ]
  bigger_goal >../bigger.md
  run --separate-stderr "$SHIPIT_BIN" validate roadmap ../road.md --goal-file ../bigger.md
  [ "$status" -eq 1 ]
  [ "$stderr" = 'shipit: ../road.md is not a valid roadmap:
  DW4: no slice' ]
}

@test "validate: --goal reads the newest version of the goal in the store" {
  repo=$(make_repo)
  cd "$repo"
  write_roadmap road.md
  store="$(user_folder)/goals/demo"
  own_goal demo
  bigger_goal >"$store/goal.v9.md"
  cp "$SHIPIT_SRC/tests/fixtures/goal.md" "$store/goal.v10.md"
  run --separate-stderr "$SHIPIT_BIN" validate roadmap road.md --goal demo
  [ "$status" -eq 0 ]
  run --separate-stderr "$SHIPIT_BIN" validate roadmap road.md --goal nonesuch
  [ "$status" -eq 2 ]
  [ "$stderr" = 'shipit: no goal "nonesuch" in the store' ]
}

# add_slice <file> <name> <path>: a slice after alpha, owning <path>, before the proof step.
add_slice() {
  sed -i "/^\[\[proof\]\]\$/i [[slice]]\nname = \"$2\"\nafter = [\"alpha\"]\nmeets = []\nowns = [\"$3\"]\ntest_drive = false\n" "$1"
}

# delta_repo: a stored roadmap v1 whose alpha has shipped and whose beta has started.
delta_repo() {
  make_slice_repo
  cp "$SHIPIT_SRC/tests/fixtures/goal.md" "$(user_folder)/goals/demo/goal.v1.md"
  ship_entry alpha
  logged_start beta
}

@test "validate: a roadmap that changes a started or shipped slice's entry is refused by validate and store put, one line each" {
  delta_repo
  write_roadmap a.md
  sed -i -e '/^name = "alpha"$/a # a new note' -e 's/"beta"/"beta-two"/g' -e 's|src/gamma.rs|src/gamma/|' a.md
  run --separate-stderr "$SHIPIT_BIN" validate roadmap a.md --goal demo
  [ "$status" -eq 1 ]
  [ -z "$output" ]
  [ "${stderr_lines[0]}" = 'shipit: a.md is not a valid roadmap:' ]
  [ "${#stderr_lines[@]}" -eq 3 ]
  [[ "${stderr_lines[1]}" == "  slice alpha has shipped"* ]]
  [[ "${stderr_lines[2]}" == "  slice beta has started"* ]]
  run --separate-stderr "$SHIPIT_BIN" store put roadmap a.md --goal demo
  [ "$status" -eq 1 ]
  [ "${#stderr_lines[@]}" -eq 3 ]
  [ ! -e "$(user_folder)/goals/demo/roadmap.v2.md" ]
  write_roadmap b.md
  sed -i -e '/^name = "beta"$/a split_into = ["beta-a", "beta-b"]' -e 's|"src/beta.rs"\]|"src/beta.rs", "src/beta2.rs"]|' b.md
  add_slice b.md beta-a src/beta.rs
  add_slice b.md beta-b src/beta2.rs
  run --separate-stderr "$SHIPIT_BIN" validate roadmap b.md --goal demo
  [ "$status" -eq 1 ]
  [ "${#stderr_lines[@]}" -eq 2 ]
  [[ "${stderr_lines[1]}" == "  slice beta has started"* ]]
}

@test "validate: a started slice may gain split_into naming its parts, and the version is stored" {
  delta_repo
  write_roadmap c.md
  sed -i '/^name = "beta"$/a split_into = ["beta-a", "beta-b"]' c.md
  add_slice c.md beta-a src/beta.rs
  add_slice c.md beta-b src/beta/
  run --separate-stderr "$SHIPIT_BIN" validate roadmap c.md --goal demo
  [ "$status" -eq 0 ]
  [ "$output" = 'valid roadmap: ready-for-review' ]
  run --separate-stderr "$SHIPIT_BIN" store put roadmap c.md --goal demo
  [ "$status" -eq 0 ]
  [ "$output" = "stored $(user_folder)/goals/demo/roadmap.v2.md" ]
}

@test "validate: a goal with no stored roadmap compares no entry, even with a shipped slice" {
  repo=$(make_repo)
  cd "$repo"
  own_goal demo
  cp "$SHIPIT_SRC/tests/fixtures/goal.md" "$(user_folder)/goals/demo/goal.v1.md"
  ship_entry alpha
  write_roadmap road.md
  sed -i 's|, "docs/alpha/"||' road.md
  run --separate-stderr "$SHIPIT_BIN" validate roadmap road.md --goal demo
  [ "$status" -eq 0 ]
  [ "$output" = 'valid roadmap: ready-for-review' ]
}

@test "validate: entries that cannot be told apart stop a stored roadmap with exit 2 and refuse a draft with exit 1" {
  make_slice_repo
  cp "$SHIPIT_SRC/tests/fixtures/goal.md" "$(user_folder)/goals/demo/goal.v1.md"
  sed -i 's/^\[\[slice\]\]$/[["slice"]]/' "$(user_folder)/goals/demo/roadmap.v1.md"
  write_roadmap road.md
  run --separate-stderr "$SHIPIT_BIN" validate roadmap road.md --goal demo
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: $(user_folder)/goals/demo/roadmap.v1.md: cannot tell the entries of the Slices block apart; write each header as a plain [[slice]] or [[proof]] line" ]
  cp "$SHIPIT_SRC/tests/fixtures/roadmap.md" "$(user_folder)/goals/demo/roadmap.v1.md"
  sed -i 's/^\[\[slice\]\]$/[["slice"]]/' road.md
  run --separate-stderr "$SHIPIT_BIN" validate roadmap road.md --goal demo
  [ "$status" -eq 1 ]
  [ "${stderr_lines[0]}" = 'shipit: road.md is not a valid roadmap:' ]
  [ "${#stderr_lines[@]}" -eq 2 ]
}

@test "validate: with no stored roadmap, split_into on a slice that has not started is refused" {
  make_slice_repo
  cp "$SHIPIT_SRC/tests/fixtures/goal.md" "$(user_folder)/goals/demo/goal.v1.md"
  rm "$(user_folder)/goals/demo/roadmap.v1.md"
  write_roadmap d.md
  sed -i '/^name = "gamma"$/a split_into = ["gamma-a"]' d.md
  add_slice d.md gamma-a src/gamma.rs
  run --separate-stderr "$SHIPIT_BIN" validate roadmap d.md --goal demo
  [ "$status" -eq 1 ]
  [ "${stderr_lines[0]}" = 'shipit: d.md is not a valid roadmap:' ]
  [ "${#stderr_lines[@]}" -eq 2 ]
  [[ "${stderr_lines[1]}" == "  slice gamma cannot gain"* ]]
}

@test "validate: a roadmap over several repositories is refused by slice until each names its own, then stored" {
  local a b c name repo g dir
  make_slice_repo
  c=$(pwd -P)
  name=$(basename "$c")
  a=$(cd "$(make_repo)" && pwd -P)
  b=$(cd "$(make_repo)" && pwd -P)
  for repo in "$a" "$b" "$c"; do
    (cd "$repo" && "$SHIPIT_BIN" init --hook-only >/dev/null)
  done
  g="$SHIPIT_SRC/tests/fixtures/goal.md"
  dir="$(user_folder)/goals/over"
  cd "$a"
  "$SHIPIT_BIN" store put goal "$g" --goal over --repo "backend=$a" --repo "frontend=$b" >/dev/null
  write_roadmap bad.md
  sed -i -e 's/^goal = "demo"/goal = "over"/' -e '/^name = "beta"$/a repo = "docs"' -e '/^name = "gamma"$/a repo = "backend"' bad.md
  local want="shipit: bad.md is not a valid roadmap:
  .slice[0].repo: must name the repository of the slice: backend, frontend
  .slice[1].repo: the goal has no repository \"docs\": backend, frontend"
  run --separate-stderr "$SHIPIT_BIN" validate roadmap bad.md --goal over
  [ "$status" -eq 1 ]
  [ "$stderr" = "$want" ]
  run --separate-stderr "$SHIPIT_BIN" store put roadmap bad.md --goal over
  [ "$status" -eq 1 ]
  [ "$stderr" = "$want" ]
  [ ! -e "$dir/roadmap.v1.md" ]
  sed -e '/^name = "alpha"$/a repo = "backend"' -e 's/^repo = "docs"/repo = "frontend"/' bad.md >"$b/good.md"
  cd "$b"
  run --separate-stderr "$SHIPIT_BIN" store put roadmap good.md --goal over
  [ "$status" -eq 0 ]
  [ "$output" = "stored $dir/roadmap.v1.md" ]
  "$SHIPIT_BIN" store show roadmap --goal over | cmp - good.md
  cd "$c"
  cp "$g" "$(user_folder)/goals/demo/goal.v1.md"
  logged_start alpha
  "$SHIPIT_BIN" store put goal "$g" --goal demo --repo "$name=$c" --repo "frontend=$b" >/dev/null
  write_roadmap grown.md
  sed -i -e "/^name = \"alpha\"$/a repo = \"$name\"" -e '/^name = "beta"$/a repo = "frontend"' -e '/^name = "gamma"$/a repo = "frontend"' grown.md
  run --separate-stderr "$SHIPIT_BIN" store put roadmap grown.md --goal demo
  [ "$status" -eq 0 ]
  [ "$output" = "stored $(user_folder)/goals/demo/roadmap.v2.md" ]
}

@test "validate: a repository that is gone, named twice, without a setup or without the hooks is refused by name" {
  local a b g dir
  a=$(cd "$(make_repo)" && pwd -P)
  b=$(cd "$(make_repo)" && pwd -P)
  (cd "$a" && "$SHIPIT_BIN" init --hook-only >/dev/null)
  (cd "$b" && "$SHIPIT_BIN" init --hook-only >/dev/null)
  g="$SHIPIT_SRC/tests/fixtures/goal.md"
  dir="$(user_folder)/goals/demo"
  cd "$a"
  "$SHIPIT_BIN" store put goal "$g" --goal demo --repo "backend=$a" --repo "frontend=$b" >/dev/null
  write_roadmap road.md
  name_repos road.md
  # refused <line>
  refused() {
    run --separate-stderr "$SHIPIT_BIN" validate roadmap road.md --goal demo
    [ "$status" -eq 1 ] || { echo "exit $status: $stderr"; return 1; }
    [ "$stderr" = "shipit: road.md is not a valid roadmap:
  $1" ] || { echo "$stderr"; return 1; }
  }
  run --separate-stderr "$SHIPIT_BIN" validate roadmap road.md --goal demo
  [ "$status" -eq 0 ]
  [ "$stderr" = "" ]

  rm "$b/.git/hooks/pre-push"
  refused "repository frontend ($b): no ShipIt pre-push hook in $b/.git/hooks/pre-push: run shipit init --hook-only there"
  run --separate-stderr "$SHIPIT_BIN" store put roadmap road.md --goal demo
  [ "$status" -eq 1 ]
  [ ! -e "$dir/roadmap.v1.md" ]
  (cd "$b" && "$SHIPIT_BIN" init --hook-only >/dev/null)

  git -C "$b" rm -q .config/shipit.toml
  git -C "$b" commit -q --no-verify -m "no setup"
  refused "repository frontend ($b): no setup file at .config/shipit.toml (see docs/setup.md)"

  mv "$b" "$b-away"
  refused "repository frontend: no git working copy at $b; if it moved: shipit store repo frontend=<new path> --goal demo"

  # listed <frontend's path>: repos.toml written by hand
  listed() {
    printf '[[repo]]\nname = "backend"\npath = "%s"\n\n[[repo]]\nname = "frontend"\npath = "%s"\n' "$a" "$1" >"$dir/repos.toml"
  }
  ln -s "$a" "$BATS_TEST_TMPDIR/link"
  listed "$BATS_TEST_TMPDIR/link"
  refused "backend and frontend are one repository ($a): a goal names a repository once"

  # A plain folder inside another repository is no working copy.
  b=$(cd "$(make_repo)" && pwd -P)
  (cd "$b" && "$SHIPIT_BIN" init --hook-only >/dev/null)
  mkdir "$b/inner"
  listed "$b/inner"
  refused "repository frontend: no git working copy at $b/inner; if it moved: shipit store repo frontend=<new path> --goal demo"
}

@test "validate: a hook in a tracked file is a warning, and a private setup counts as a setup" {
  local a b c g hook
  a=$(cd "$(make_repo)" && pwd -P)
  (cd "$a" && "$SHIPIT_BIN" init --hook-only >/dev/null)
  b="$BATS_TEST_TMPDIR/private"
  git init -q -b main "$b"
  git -C "$b" config user.name "ShipIt Test"
  git -C "$b" config user.email "test@example.invalid"
  git -C "$b" commit -q --allow-empty -m "first"
  (cd "$b" && "$SHIPIT_BIN" init --private >/dev/null)
  b=$(cd "$b" && pwd -P)
  g="$SHIPIT_SRC/tests/fixtures/goal.md"
  cd "$a"
  "$SHIPIT_BIN" store put goal "$g" --goal demo --repo "backend=$a" --repo "frontend=$b" >/dev/null
  write_roadmap road.md
  name_repos road.md
  run --separate-stderr "$SHIPIT_BIN" validate roadmap road.md --goal demo
  [ "$status" -eq 0 ]
  [ "$stderr" = "" ]

  c=$(cd "$(make_repo)" && pwd -P)
  mkdir "$c/.githooks"
  for hook in pre-push pre-commit; do
    printf '#!/bin/sh\necho hi\n' >"$c/.githooks/$hook"
    chmod +x "$c/.githooks/$hook"
  done
  git -C "$c" add .githooks
  git -C "$c" commit -q -m "our hooks"
  git -C "$c" config core.hooksPath .githooks
  "$SHIPIT_BIN" store repo "frontend=$c" --goal demo >/dev/null
  run --separate-stderr "$SHIPIT_BIN" validate roadmap road.md --goal demo
  [ "$status" -eq 0 ]
  [ "$output" = "valid roadmap: ready-for-review" ]
  local left="which ShipIt leaves to the project: see that it runs shipit"
  [ "$stderr" = "shipit: repository frontend ($c): the ShipIt pre-push hook is not seen in $c/.githooks/pre-push, $left pre-push
shipit: repository frontend ($c): the ShipIt pre-commit hook is not seen in $c/.githooks/pre-commit, $left pre-commit" ]

  # A refusal prints its line alone, without the warnings.
  sed 's/^goal = "demo"/goal = "other"/' road.md >other.md
  run --separate-stderr "$SHIPIT_BIN" store put roadmap other.md --goal demo
  [ "$status" -eq 1 ]
  [ "$stderr" = 'shipit: other.md names another goal than "demo": a roadmap is put under the goal it names' ]
}

# over_two <backend> <frontend>: the goal demo over the two, and road.md, in the backend
over_two() {
  cd "$1"
  "$SHIPIT_BIN" store put goal "$SHIPIT_SRC/tests/fixtures/goal.md" --goal demo --repo "backend=$1" --repo "frontend=$2" >/dev/null
  write_roadmap road.md
  name_repos road.md
}

@test "validate: a hooks path in the git folder is the clone's own, so a missing hook there is refused" {
  local a b
  a=$(cd "$(make_repo)" && pwd -P)
  b=$(cd "$(make_repo)" && pwd -P)
  (cd "$a" && "$SHIPIT_BIN" init --hook-only >/dev/null)
  (cd "$b" && "$SHIPIT_BIN" init --hook-only >/dev/null)
  over_two "$a" "$b"
  git -C "$b" config core.hooksPath .git/hooks
  rm "$b/.git/hooks/pre-push"
  run --separate-stderr "$SHIPIT_BIN" validate roadmap road.md --goal demo
  [ "$status" -eq 1 ] || { echo "exit $status: $stderr"; return 1; }
  [ "$stderr" = "shipit: road.md is not a valid roadmap:
  repository frontend ($b): no ShipIt pre-push hook in $b/.git/hooks/pre-push: run shipit init --hook-only there" ]
}

@test "validate: a hooks path in the project with no tracked hook file is refused" {
  local a b
  a=$(cd "$(make_repo)" && pwd -P)
  b=$(cd "$(make_repo)" && pwd -P)
  (cd "$a" && "$SHIPIT_BIN" init --hook-only >/dev/null)
  git -C "$b" config core.hooksPath .githooks
  over_two "$a" "$b"
  run --separate-stderr "$SHIPIT_BIN" validate roadmap road.md --goal demo
  [ "$status" -eq 1 ]
  [[ $stderr == *"repository frontend ($b): no ShipIt pre-push hook"* ]]
}

@test "validate: a lefthook entry that lefthook install never synced is no hook" {
  local a b hook
  a=$(cd "$(make_repo)" && pwd -P)
  b=$(cd "$(make_repo)" && pwd -P)
  (cd "$a" && "$SHIPIT_BIN" init --hook-only >/dev/null)
  cd "$b"
  printf 'pre-commit:\n  commands: {}\n' >lefthook.yml
  printf 'lefthook-local.yml\n' >.gitignore
  git add . && git commit -q -m lefthook
  "$SHIPIT_BIN" init --hook-only >/dev/null
  [ ! -e .git/hooks/pre-push ]
  over_two "$a" "$b"
  run --separate-stderr "$SHIPIT_BIN" validate roadmap road.md --goal demo
  [ "$status" -eq 1 ]
  [[ $stderr == *"repository frontend ($b): no ShipIt pre-push hook"* ]]
  # What `lefthook install` writes, as far as ShipIt reads it.
  for hook in pre-push pre-commit; do
    printf '#!/bin/sh\nlefthook run %s "$@"\n' "$hook" >"$b/.git/hooks/$hook"
    chmod +x "$b/.git/hooks/$hook"
  done
  run --separate-stderr "$SHIPIT_BIN" validate roadmap road.md --goal demo
  [ "$status" -eq 0 ]
  [ "$stderr" = "" ]
}
