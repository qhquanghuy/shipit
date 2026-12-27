# shellcheck shell=bash
# Shared helpers for the bats tests. Load with: load helpers

SHIPIT_SRC=$(cd "$BATS_TEST_DIRNAME/.." && pwd)
export SHIPIT_SRC

# The binary under test: cargo build, or set SHIPIT_BIN.
SHIPIT_BIN="${SHIPIT_BIN:-$SHIPIT_SRC/target/debug/shipit}"
export SHIPIT_BIN
if [[ ! -x $SHIPIT_BIN ]]; then
  printf 'shipit binary not found at %s: run cargo build, or set SHIPIT_BIN\n' "$SHIPIT_BIN" >&2
  return 1
fi

# A folder standing in for HOME, so no developer git config leaks into tests.
test_home() {
  local home="${BATS_TEST_TMPDIR:?run under bats}/home"
  mkdir -p "$home"
  printf '%s\n' "$home"
}

# No folder can be made under a file: a run outside a test never reaches the real user folder
# or the developer's personal settings.
export XDG_DATA_HOME=/dev/null/no-user-folder
export XDG_CONFIG_HOME=/dev/null/no-settings
# BATS_TEST_TMPDIR is unset while bats gathers test names.
if [[ -n ${BATS_TEST_TMPDIR:-} ]]; then
  HOME=$(test_home)
  export HOME
  export XDG_DATA_HOME="$BATS_TEST_TMPDIR/xdg-data"
  export XDG_CONFIG_HOME="$BATS_TEST_TMPDIR/xdg-config"
fi
export GIT_CONFIG_NOSYSTEM=1
# A run inside Claude Code must not hand its session to the commands under test.
unset CLAUDECODE CLAUDE_CODE_SESSION_ID
# A recheck in CI must not hand its value to the shipit runs inside the suite.
unset SHIPIT_RECHECK

# The valid setup file: the fixture the unit tests read too.
FIXTURE="$SHIPIT_SRC/tests/fixtures/setup-valid.toml"
RANGES="$SHIPIT_SRC/tests/fixtures/setup-ranges.toml"

# The ShipIt user folder of this test.
user_folder() {
  printf '%s/shipit\n' "${XDG_DATA_HOME:?}"
}

valid_setup() {
  cat "$FIXTURE"
}

# setup_with_edits <helper> <file> <path=value>...: the file with these values replaced, as
# TOML; the helper's name is the one a failure names. A path is the table and the key, dotted:
# `gate.max_files=100`, `gate.environment.prefix=["env"]`, `agents.roles.reader.tier=2`. Each key
# must already be a one-line `key = value` in the file; an edit that matches no line fails.
setup_with_edits() {
  local helper=$1 file=$2 edits
  shift 2
  edits=$(printf '%s\n' "$@")
  HELPER=$helper EDITS=$edits awk '
    BEGIN {
      n = split(ENVIRON["EDITS"], edit, "\n")
      for (i = 1; i <= n; i++) {
        if (edit[i] == "") continue
        eq = index(edit[i], "=")
        path = substr(edit[i], 1, eq - 1)
        dot = 0
        for (j = length(path); j > 0; j--) if (substr(path, j, 1) == ".") { dot = j; break }
        table[i] = dot ? substr(path, 1, dot - 1) : ""
        key[i] = substr(path, dot + 1)
        value[i] = substr(edit[i], eq + 1)
        used[i] = 0
      }
    }
    /^\[/ { current = $0; gsub(/^\[+|\]+$/, "", current) }
    {
      for (i = 1; i <= n; i++) {
        if (edit[i] != "" && table[i] == current && index($0, key[i] " = ") == 1) {
          print key[i] " = " value[i]
          used[i] = 1
          next
        }
      }
      print
    }
    END {
      for (i = 1; i <= n; i++) {
        if (edit[i] != "" && !used[i]) {
          print ENVIRON["HELPER"] ": no line for " edit[i] > "/dev/stderr"
          exit 1
        }
      }
    }
  ' "$file"
}

# fixture_with <path=value>...: the fixture with these values replaced.
fixture_with() {
  setup_with_edits fixture_with "$FIXTURE" "$@"
}

# ranges_with <path=value>...: the same for the model-order fixture.
ranges_with() {
  setup_with_edits ranges_with "$RANGES" "$@"
}

# make_repo: print the path of a new temp git repo on branch main. Its first
# commit holds a valid .config/shipit.toml.
make_repo() {
  local repo
  repo=$(mktemp -d "${BATS_TEST_TMPDIR:?run under bats}/repo.XXXXXX")
  git -C "$repo" init -q -b main
  git -C "$repo" config user.name "ShipIt Test"
  git -C "$repo" config user.email "test@example.invalid"
  git -C "$repo" config commit.gpgsign false
  mkdir -p "$repo/.config"
  valid_setup >"$repo/.config/shipit.toml"
  git -C "$repo" add .config/shipit.toml
  git -C "$repo" commit -q -m "chore: setup file"
  printf '%s\n' "$repo"
}

# write_setup <toml>: write the setup file at the top of the current repo and
# commit it.
write_setup() {
  local top
  top=$(git rev-parse --show-toplevel)
  mkdir -p "$top/.config"
  printf '%s\n' "$1" >"$top/.config/shipit.toml"
  git -C "$top" add .config/shipit.toml
  git -C "$top" commit -q --allow-empty -m "chore: change setup file"
}

# run_shipit <args>: run the binary at SHIPIT_BIN under bats `run`.
run_shipit() {
  run "$SHIPIT_BIN" "$@"
}
