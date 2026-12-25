# shellcheck shell=bash
# Helpers for a project whose setup is private. Load after helpers.

# private_repo: print the path of a new temp git repo on branch main whose one commit holds no
# setup.
private_repo() {
  local repo
  repo=$(make_repo)
  git -C "$repo" rm -q .config/shipit.toml
  printf 'readme\n' >"$repo/README"
  git -C "$repo" add README
  git -C "$repo" commit -q --amend -m "first"
  printf '%s\n' "$repo"
}

# private_setup <toml>: write the private setup of the current repo by hand.
private_setup() {
  local dir
  dir="$(git rev-parse --path-format=absolute --git-common-dir)/shipit"
  mkdir -p "$dir"
  printf '%s\n' "$1" >"$dir/setup.toml"
}
