#!/usr/bin/env bats

load helpers

@test "HOME points at a temp folder" {
  [[ $HOME == "$BATS_TEST_TMPDIR"/* ]]
  [ -d "$HOME" ]
}

@test "every bats file runs with its own user folder" {
  [[ $XDG_DATA_HOME == "$BATS_TEST_TMPDIR"/* ]]
  local file
  for file in "$SHIPIT_SRC"/tests/*.bats; do
    # action.bats reads action.yml and runs no shipit, so it needs no user folder.
    [[ ${file##*/} == action.bats ]] && continue
    grep -qx 'load helpers' "$file" || {
      printf '%s runs without its own user folder: add load helpers\n' "${file##*/}"
      return 1
    }
  done
}

@test "every test reads its own personal settings folder, never the developer's" {
  [[ $XDG_CONFIG_HOME == "$BATS_TEST_TMPDIR"/* ]]
  [ ! -e "$XDG_CONFIG_HOME/shipit/user.toml" ]
}

@test "make_repo makes a repo on main with identity and a committed valid setup file" {
  local repo
  repo=$(make_repo)
  [[ $repo == "$BATS_TEST_TMPDIR"/* ]]
  [ "$(git -C "$repo" rev-parse --abbrev-ref HEAD)" = main ]
  [ "$(git -C "$repo" config user.name)" != "" ]
  [ "$(git -C "$repo" config user.email)" != "" ]
  [ "$(git -C "$repo" rev-list --count HEAD)" -eq 1 ]
  [ "$(git -C "$repo" ls-tree -r --name-only HEAD)" = ".config/shipit.toml" ]
  [ -z "$(git -C "$repo" status --porcelain --untracked-files=normal)" ]
  diff <(valid_setup) "$repo/.config/shipit.toml"
}

@test "write_setup writes the setup file at the top and commits it" {
  local repo
  repo=$(make_repo)
  mkdir -p "$repo/sub"
  cd "$repo/sub"
  write_setup "version = 1"
  [ "$(cat "$repo/.config/shipit.toml")" = "version = 1" ]
  [ "$(git -C "$repo" rev-list --count HEAD)" -eq 2 ]
  [ -z "$(git -C "$repo" status --porcelain --untracked-files=normal)" ]
}

@test "fixture_with replaces a top-level key and a key in a table, and nothing else" {
  run fixture_with 'gate.max_files=100' 'gate.environment.prefix=["env"]' 'agents.roles.reader.default="haiku:high"'
  [ "$status" -eq 0 ]
  diff <(printf '%s\n' "$output") <(sed \
    -e 's/^max_files = 60$/max_files = 100/' \
    -e 's/^prefix = \[\]$/prefix = ["env"]/' \
    -e '/^\[agents.roles.reader\]$/,/^$/s/^default = .*/default = "haiku:high"/' "$FIXTURE")
}

@test "fixture_with fails on a path the fixture has no line for" {
  run fixture_with 'nonesuch=1'
  [ "$status" -eq 1 ]
  [[ $output == *"no line for nonesuch=1"* ]]
}

@test "ranges_with replaces a key in a role table of the model-order fixture, and nothing else" {
  run ranges_with 'agents.roles.maker.default="opus:medium"' 'agents.max_fix_rounds=3'
  [ "$status" -eq 0 ]
  diff <(printf '%s\n' "$output") <(sed \
    -e 's/^max_fix_rounds = 2$/max_fix_rounds = 3/' \
    -e '/^\[agents.roles.maker\]$/,/^$/s/^default = .*/default = "opus:medium"/' "$RANGES")
  run ranges_with 'nonesuch=1'
  [ "$status" -eq 1 ]
  [[ $output == *"ranges_with: no line for nonesuch=1"* ]]
}
