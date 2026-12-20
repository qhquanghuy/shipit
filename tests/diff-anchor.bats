#!/usr/bin/env bats

bats_require_minimum_version 1.5.0
load helpers

@test "diff-anchor prints diff- and the SHA-256 of each path, as GitHub anchors a file of a pull request" {
  local path want
  for path in src/a.rs README.md 'docs/a b.md' a/b/c/d.toml; do
    want=$(printf '%s' "$path" | sha256sum)
    run_shipit diff-anchor "$path"
    [ "$status" -eq 0 ]
    [ "$output" = "diff-${want%% *} $path" ]
  done
  run_shipit diff-anchor src/a.rs docs/
  [ "$status" -eq 0 ]
  [ "${#lines[@]}" -eq 2 ]
  [[ ${lines[1]} == *" docs" ]]
}

@test "diff-anchor needs a repository path, from no folder in particular" {
  local arg
  run --separate-stderr "$SHIPIT_BIN" diff-anchor
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: usage: shipit diff-anchor <path>..." ]
  for arg in /abs/path ../up ./here 'a//b' '*.rs'; do
    run --separate-stderr "$SHIPIT_BIN" diff-anchor "$arg"
    [ "$status" -eq 2 ]
    [ "$stderr" = "shipit: $arg is not a repository path; usage: shipit diff-anchor <path>..." ]
  done
}
