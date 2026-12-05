#!/usr/bin/env bats

bats_require_minimum_version 1.5.0
load helpers

# repo_with <toml>: a new repo as the current directory, this setup on main.
repo_with() {
  local repo
  repo=$(make_repo)
  cd "$repo"
  write_setup "$1"
}

@test "pack: prints the domain pack, then each add-on in the setup's order" {
  repo_with "$(fixture_with | sed '/^\[packs\]$/a addons = ["property-tests", "functional"]')"
  run --separate-stderr "$SHIPIT_BIN" pack
  [ "$status" -eq 0 ]
  [ "$output" = "$(
    cat "$SHIPIT_SRC"/data/packs/domain/coding.md
    echo
    cat "$SHIPIT_SRC"/data/packs/addon/property-tests.md
    echo
    cat "$SHIPIT_SRC"/data/packs/addon/functional.md
  )" ]
  run --separate-stderr "$SHIPIT_BIN" pack extra
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: usage: shipit pack" ]
}

@test "pack: a domain pack this binary does not hold is refused, naming it" {
  repo_with "$(fixture_with 'packs.domain="cooking"')"
  run --separate-stderr "$SHIPIT_BIN" pack
  [ "$status" -eq 2 ]
  [ -z "$output" ]
  [ "$stderr" = 'shipit: this binary has no domain pack "cooking" (packs.domain); it has: coding' ]
}

@test "pack: an unknown add-on stops it with exit 2" {
  repo_with "$(fixture_with | sed '/^\[packs\]$/a addons = ["nope"]')"
  run --separate-stderr "$SHIPIT_BIN" pack
  [ "$status" -eq 2 ]
  [ -z "$output" ]
  [[ $stderr == *".packs.addons[0]: must be an add-on of this binary: functional, property-tests"* ]]
}

@test "pack: the maker and the planner run shipit pack before their first step" {
  for agent in maker slice; do
    grep -qF '`shipit pack`' "$SHIPIT_SRC/agents/$agent.md"
    grep -qF 'Code part' "$SHIPIT_SRC/agents/$agent.md"
  done
  grep -qF 'after the switch' "$SHIPIT_SRC/agents/maker.md"
}

@test "pack: the slice skill tells the planner to run shipit pack before the build plan" { grep -qF '`shipit pack`' "$SHIPIT_SRC/skills/shipit-slice/SKILL.md"; }
