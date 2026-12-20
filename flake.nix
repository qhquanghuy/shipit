{
  description = "ShipIt: checks and receipts for agent work";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";
    crane.url = "github:ipetkov/crane";
  };

  outputs =
    { nixpkgs, crane, ... }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
        "x86_64-darwin"
        "aarch64-darwin"
      ];
      forAll = f: nixpkgs.lib.genAttrs systems (system: f system nixpkgs.legacyPackages.${system});

      perSystem =
        system: pkgs:
        let
          fs = pkgs.lib.fileset;
          craneLib = crane.mkLib pkgs;

          # The Rust source: cargo files, `.rs` files, the lint and format settings, and
          # `data/` when a slice adds it (build.rs embeds it), and the test fixtures the
          # unit tests include.
          src = fs.toSource {
            root = ./.;
            fileset = fs.unions [
              (craneLib.fileset.commonCargoSources ./.)
              ./clippy.toml
              ./rustfmt.toml
              (fs.maybeMissing ./data)
              ./tests/fixtures
            ];
          };

          commonArgs = {
            inherit src;
            strictDeps = true;
          };

          cargoArtifacts = craneLib.buildDepsOnly commonArgs;
          releaseArgs = commonArgs // {
            inherit cargoArtifacts;
          };

          # Checks run in the dev profile (debug assertions, overflow checks, no LTO).
          devArgs = commonArgs // {
            CARGO_PROFILE = "dev";
          };
          devArtifacts = craneLib.buildDepsOnly devArgs;
          checkArgs = devArgs // {
            cargoArtifacts = devArtifacts;
          };

          # No wrapper: the binary uses `git` and `bash` from PATH.
          shipit = craneLib.buildPackage (
            releaseArgs
            // {
              doCheck = false;
              meta.mainProgram = "shipit";
            }
          );

          # Portable release binary: statically linked against musl, so it runs on any
          # x86_64 Linux. The default package links against /nix/store.
          muslCraneLib = crane.mkLib pkgs.pkgsStatic;
          muslArgs = commonArgs // {
            doCheck = false;
          };
          shipitStatic = muslCraneLib.buildPackage (
            muslArgs
            // {
              cargoArtifacts = muslCraneLib.buildDepsOnly muslArgs;
              meta.mainProgram = "shipit";
            }
          );

          onlyX86Linux = pkgs.lib.optionalAttrs (system == "x86_64-linux");

          # The worktrees of one slice share one cargo build folder (build.build-dir), so a reviewer's
          # build reuses the slice's dependencies; each worktree keeps its own target folder and binary.
          # Two slices never share a folder; elsewhere cargo runs as it is.
          cargoPerSlice = pkgs.writeShellApplication {
            name = "cargo";
            text = ''
              cargo=${pkgs.cargo}/bin/cargo
              git=${pkgs.git}/bin/git
              top=
              if [[ -z ''${CARGO_TARGET_DIR-}''${CARGO_BUILD_TARGET_DIR-}''${CARGO_BUILD_BUILD_DIR-} ]]; then
                top=$($git rev-parse --show-toplevel 2>/dev/null || true)
              fi
              # Another worktree's manifest is not the current worktree's build.
              for arg in "$@"; do
                case $arg in --manifest-path | --manifest-path=*) top= ;; esac
              done
              branch=
              if [[ -n $top && -f $top/Cargo.toml ]]; then
                # A reviewer's worktree is detached: it belongs to the one slice branch that holds its commit,
                # unless main holds it too.
                if ! branch=$($git symbolic-ref --quiet --short HEAD); then
                  if ! $git merge-base --is-ancestor HEAD main 2>/dev/null; then
                    branch=$($git for-each-ref --contains HEAD --format='%(refname:short)' refs/heads/slice/)
                  fi
                fi
              fi
              if [[ $branch != slice/*/* || $branch == slice/*/*/* || $branch == *$'\n'* ]]; then
                exec "$cargo" "$@"
              fi
              common=$($git rev-parse --path-format=absolute --git-common-dir)
              # A slice's folder goes once its branch is gone, unless a build holds its lock. The lock is
              # taken first and the branch read again, which makes a late branch unlikely to lose its folder.
              # Only real folders inside the git folder are swept: a symlink at any level ends the sweep.
              realpath=${pkgs.coreutils}/bin/realpath
              if [[ $($realpath "$common/shipit-cargo/slice" 2>/dev/null) == "$($realpath "$common")/shipit-cargo/slice" ]]; then
                for dir in "$common"/shipit-cargo/slice/*/*; do
                  [[ -d $dir && ! -L $dir && ! -L ''${dir%/*} ]] || continue
                  gone=slice/''${dir#"$common"/shipit-cargo/slice/}
                  if ! $git show-ref --verify --quiet "refs/heads/$gone"; then
                    (
                      ${pkgs.flock}/bin/flock --nonblock 9 || exit 0
                      $git show-ref --verify --quiet "refs/heads/$gone" || ${pkgs.coreutils}/bin/rm -rf "$dir" 2>/dev/null
                    ) 9>>"$dir/.lock" || true
                  fi
                done
              fi
              shared=$common/shipit-cargo/$branch
              config="build.build-dir='$shared/build'"
              ${pkgs.coreutils}/bin/mkdir -p "$shared"
              # One decision and one build at a time per slice: the lock is held until cargo ends, and
              # cargo gets no copy of it, so a process cargo leaves behind does not hold it.
              exec {lock}>>"$shared/.lock"
              ${pkgs.flock}/bin/flock "$lock"
              # build.rs writes the absolute paths of the worktree that ran it into the build. So when
              # another worktree built here last, the workspace's own crates are removed and built
              # again from this worktree's files; the dependencies stay. When the packages cannot be read
              # or resolved offline, the slice's build folder goes instead, and nothing else. The folder
              # sits in the git folder, out of reach of a cargo clean in the main working copy. These
              # steps are frozen: they never write Cargo.lock, so a stale lock still fails --locked in
              # the build itself.
              clean() {
                "$cargo" --config "$config" clean --frozen --quiet --manifest-path "$top/Cargo.toml" "$@" "''${crates[@]/#/--package=}" 2>/dev/null
              }
              last=
              [[ ! -f $shared/.source ]] || last=$(<"$shared/.source")
              if [[ $last != "$top" ]]; then
                if [[ -n $last ]]; then
                  mapfile -t crates < <("$cargo" metadata --no-deps --format-version 1 --frozen --manifest-path "$top/Cargo.toml" 2>/dev/null | ${pkgs.jq}/bin/jq -r '.packages[].name' || true)
                  # The dev and the release profile are the two a build can have here.
                  if ((''${#crates[@]} == 0)) || ! clean || ! clean --release; then
                    ${pkgs.coreutils}/bin/rm -rf "$shared/build"
                  fi
                fi
                printf '%s\n' "$top" >"$shared/.source"
              fi
              "$cargo" --config "$config" "$@" {lock}>&-
            '';
          };
        in
        {
          packages = {
            default = shipit;
          }
          // onlyX86Linux { static = shipitStatic; };

          checks = {
            package = shipit;

            clippy = craneLib.cargoClippy (
              checkArgs
              // {
                cargoClippyExtraArgs = "--all-targets -- -D warnings";
              }
            );

            test = craneLib.cargoTest (
              checkArgs
              // {
                nativeBuildInputs = [ pkgs.git ];
              }
            );

            doc = craneLib.cargoDoc (
              checkArgs
              // {
                cargoDocExtraArgs = "--no-deps --document-private-items";
                RUSTDOCFLAGS = "-D warnings";
              }
            );

            # Every `.rs` file is found by rule: cargo fmt cannot see the files that
            # build.rs generates `mod` lines for.
            fmt =
              pkgs.runCommand "shipit-fmt"
                {
                  nativeBuildInputs = [
                    pkgs.rustfmt
                    pkgs.findutils
                  ];
                }
                ''
                  cd ${src}
                  files=$(find . -type f -name '*.rs')
                  if [ -z "$files" ]; then echo "no Rust files found" >&2; exit 1; fi
                  # shellcheck disable=SC2086
                  rustfmt --check $files
                  touch "$out"
                '';

            bats =
              pkgs.runCommand "shipit-bats"
                {
                  nativeBuildInputs = [
                    pkgs.bats
                    pkgs.git
                    pkgs.jq
                    pkgs.bash
                    pkgs.actionlint
                    pkgs.shellcheck
                    pkgs.pmd
                  ];
                  tests = fs.toSource {
                    root = ./.;
                    fileset = fs.unions [
                      ./tests
                      ./src
                      ./CLAUDE.md
                      (fs.maybeMissing ./.claude-plugin)
                      (fs.maybeMissing ./hooks)
                      (fs.maybeMissing ./agents)
                      (fs.maybeMissing ./bin)
                      (fs.maybeMissing ./scripts)
                      (fs.maybeMissing ./harness)
                      (fs.maybeMissing ./skills)
                      ./docs
                      ./README.md
                      ./action.yml
                      ./data
                    ];
                  };
                }
                ''
                  cp -r "$tests" source
                  chmod -R u+w source
                  cd source
                  patchShebangs .
                  SHIPIT_BIN=${shipit}/bin/shipit bats tests
                  touch "$out"
                '';

            # The dev shell's cargo: one build folder per slice, and the workspace's own crate always
            # built from the files of the worktree that builds it.
            cargo-per-slice =
              pkgs.runCommandCC "shipit-cargo-per-slice"
                {
                  nativeBuildInputs = [
                    cargoPerSlice
                    pkgs.rustc
                    pkgs.git
                    pkgs.flock
                  ];
                }
                ''
                  export HOME=$TMPDIR CARGO_HOME=$TMPDIR/cargo
                  git config --global user.name check
                  git config --global user.email check@localhost
                  git config --global advice.detachedHead false
                  fail() { echo "$1" >&2; exit 1; }
                  expect() { [ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"; }
                  say() { printf 'const SAY: &str = "%s";\n' "$2" >"$1/src/say.rs"; }
                  run() { (cd "$1" && cargo build --offline --quiet && ./target/debug/probe); }
                  record() { cat ".git/shipit-cargo/slice/g/$1/.source"; }
                  git init --quiet -b main repo
                  cd repo
                  wt=$(cd .. && pwd -P)
                  mkdir src
                  printf '[package]\nname = "probe"\nversion = "0.1.0"\nedition = "2021"\n' >Cargo.toml
                  printf 'target/\n' >.gitignore
                  printf 'probe\n' >README
                  # Like ShipIt's build.rs, it writes the absolute path of its worktree into the build.
                  cat >build.rs <<'EOF'
                  use std::path::Path;
                  fn main() {
                      let root = std::env::var("CARGO_MANIFEST_DIR").unwrap();
                      if Path::new(&root).join("slow").exists() {
                          std::thread::sleep(std::time::Duration::from_secs(3));
                      }
                      let out = std::env::var("OUT_DIR").unwrap();
                      let say = format!("{root}/src/say.rs");
                      std::fs::write(Path::new(&out).join("say.rs"), format!("include!({say:?});")).unwrap();
                      println!("cargo:rerun-if-changed=src");
                  }
                  EOF
                  cat >src/main.rs <<'EOF'
                  include!(concat!(env!("OUT_DIR"), "/say.rs"));
                  fn main() {
                      println!("{SAY}");
                  }
                  #[test]
                  fn built_from() {
                      // Outlives cargo, as the hung-tool tests of ShipIt do.
                      let null = std::process::Stdio::null;
                      std::process::Command::new("sleep").arg("5").stdin(null()).stdout(null()).stderr(null()).spawn().unwrap();
                      println!("test built from {SAY}");
                  }
                  EOF
                  say . base
                  cargo generate-lockfile --offline
                  git add -A
                  git commit --quiet -m base
                  git switch --quiet -c slice/g/a
                  say . a1
                  git commit --quiet -am a1
                  say . a2
                  git commit --quiet -am a2
                  git switch --quiet -c slice/g/b main
                  say . b
                  git commit --quiet -am b
                  git switch --quiet main
                  git worktree add --quiet --detach ../old slice/g/a~1
                  git worktree add --quiet ../maker slice/g/a
                  git worktree add --quiet ../other slice/g/b
                  git worktree add --quiet --detach ../review slice/g/a

                  expect "maker" "$(run ../maker)" a2
                  [ ! -e target/slice ] || fail "maker: built in the main working copy's target folder"
                  [ -d .git/shipit-cargo/slice/g/a/build/debug ] && [ ! -e ../maker/target/debug/build ] || fail "maker: not built in the slice's folder"
                  tested=$(cd ../maker && cargo test --offline --quiet -- --nocapture 2>&1)
                  [[ $tested == *"test built from a2"* ]] || fail "maker's test: $tested"
                  flock --nonblock .git/shipit-cargo/slice/g/a/.lock true || fail "the slice's lock outlives cargo"
                  # A cargo clean in the main working copy must not reach the slice's folder.
                  cargo clean --offline --quiet
                  [ -d .git/shipit-cargo/slice/g/a/build/debug ] || fail "main's cargo clean removed the slice's folder"
                  # A reviewer's worktree at the same commit, made before that build, while the maker's
                  # files no longer compile.
                  printf 'not rust\n' >../maker/src/say.rs
                  (cd ../review && cargo check --offline --quiet) || fail "review: compiled another worktree's files"
                  expect "review" "$(run ../review)" a2
                  expect "review's record" "$(record a)" "$wt/review"
                  # A commit, a cargo call that builds nothing, then a build and a test.
                  say ../maker a3
                  git -C ../maker commit --quiet -am a3
                  (cd ../maker && cargo --version >/dev/null)
                  expect "maker after a commit" "$(run ../maker)" a3
                  tested=$(cd ../maker && cargo test --offline --quiet -- --nocapture 2>&1)
                  [[ $tested == *"test built from a3"* ]] || fail "maker's test after a commit: $tested"
                  expect "review's binary after the maker's build" "$(../review/target/debug/probe)" a2
                  rm ../review/README
                  expect "review with a deleted file" "$(run ../review)" a2
                  expect "old" "$(run ../old)" a1
                  # A stale Cargo.lock: the wrapper's own steps never write it, so --locked still fails.
                  sed -i 's/^version = "0.1.0"/version = "0.2.0"/' ../review/Cargo.toml
                  ! (cd ../review && cargo build --offline --quiet --locked 2>/dev/null) || fail "review: a stale Cargo.lock passed --locked"
                  git -C ../review diff --quiet -- Cargo.lock || fail "review: the wrapper wrote Cargo.lock"
                  git -C ../review checkout --quiet -- Cargo.toml
                  # A release build: the clean reaches every profile of the slice's folder.
                  expect "maker's release build" "$(cd ../maker && cargo build --offline --quiet --release && ./target/release/probe)" a3
                  expect "review's release build" "$(cd ../review && cargo build --offline --quiet --release && ./target/release/probe)" a2
                  # Another worktree's manifest: plain cargo, and the record stays.
                  expect "maker before a --manifest-path build" "$(run ../maker)" a3
                  (cd ../review && cargo build --offline --quiet --manifest-path ../maker/Cargo.toml)
                  expect "record after a --manifest-path build" "$(record a)" "$wt/maker"
                  expect "review after a --manifest-path build" "$(run ../review)" a2
                  # An agent's worktree: its own branch at the slice's tip, then detached.
                  git worktree add --quiet -b worktree-agent-1 ../agent slice/g/a
                  git -C ../agent switch --quiet --detach slice/g/a
                  expect "agent" "$(run ../agent)" a3
                  expect "agent's record" "$(record a)" "$wt/agent"
                  expect "other slice" "$(run ../other)" b
                  expect "other slice's record" "$(record b)" "$wt/other"
                  expect "slice a's record after slice b's build" "$(record a)" "$wt/agent"
                  # A slice whose worktrees and branch are gone leaves no build folder behind; another
                  # slice's folder, a busy one and anything outside slice folders stay.
                  mkdir -p .git/shipit-cargo/slice/g/e .git/shipit-cargo/keep
                  touch .git/shipit-cargo/slice/g/e/.source .git/shipit-cargo/keep/file
                  flock .git/shipit-cargo/slice/g/e/.lock sleep 3 &
                  for _ in $(seq 100); do
                    if ! flock --nonblock .git/shipit-cargo/slice/g/e/.lock true; then break; fi
                    sleep 0.1
                  done
                  git worktree remove --force ../other
                  git branch --quiet -D slice/g/b
                  (cd ../maker && cargo --version >/dev/null)
                  [ ! -e .git/shipit-cargo/slice/g/b ] || fail "slice b: its build folder outlives its branch"
                  [ -e .git/shipit-cargo/slice/g/e/.source ] || fail "slice e: a busy folder was removed"
                  [ -e .git/shipit-cargo/slice/g/a/.source ] || fail "slice a: the folder of an existing branch was removed"
                  [ -e .git/shipit-cargo/keep/file ] || fail "a folder outside the slices was removed"
                  wait
                  (cd ../maker && cargo --version >/dev/null)
                  [ ! -e .git/shipit-cargo/slice/g/e ] || fail "slice e: its build folder outlives its branch once free"
                  # A branch with more than three parts is no slice: plain cargo, and no other slice's call takes its build.
                  git worktree add --quiet -b slice/g/x/extra ../deep main
                  expect "four-part branch" "$(run ../deep)" base
                  (cd ../maker && cargo --version >/dev/null)
                  [ -d ../deep/target/debug/build ] || [ -d .git/shipit-cargo/slice/g/x/extra/build ] || fail "four-part branch: another slice's call removed its build"
                  # A symlinked goal folder: the sweep does not follow it out of the git folder.
                  mkdir -p ../outside/victim
                  ln -s "$wt/outside" .git/shipit-cargo/slice/link
                  (cd ../maker && cargo --version >/dev/null)
                  [ -d ../outside/victim ] || fail "the sweep followed a symlink out of the git folder"
                  rm .git/shipit-cargo/slice/link
                  # A symlinked slice folder, or shipit-cargo itself: the same.
                  mv .git/shipit-cargo/slice .git/shipit-cargo/slice.real
                  mkdir -p ../outside/one/victim
                  ln -s "$wt/outside" .git/shipit-cargo/slice
                  (cd ../maker && cargo --version >/dev/null)
                  [ -d ../outside/one/victim ] || fail "the sweep followed a symlinked slice folder out of the git folder"
                  rm .git/shipit-cargo/slice
                  mv .git/shipit-cargo/slice.real .git/shipit-cargo/slice
                  # A symlink to another folder inside the git folder: the same.
                  mv .git/shipit-cargo/slice .git/shipit-cargo/slice.real
                  mkdir -p .git/shipit-cargo/inside/g/victim
                  ln -s "$wt/repo/.git/shipit-cargo/inside" .git/shipit-cargo/slice
                  (cd ../maker && cargo --version >/dev/null)
                  [ -d .git/shipit-cargo/inside/g/victim ] || fail "the sweep followed a symlinked slice folder inside the git folder"
                  rm .git/shipit-cargo/slice
                  rm -rf .git/shipit-cargo/inside
                  mv .git/shipit-cargo/slice.real .git/shipit-cargo/slice
                  mv .git/shipit-cargo .git/shipit-cargo.real
                  mkdir -p ../outside/slice/one/victim
                  ln -s "$wt/outside" .git/shipit-cargo
                  (cd ../maker && cargo --version >/dev/null)
                  [ -d ../outside/slice/one/victim ] || fail "the sweep followed a symlinked shipit-cargo folder out of the git folder"
                  rm .git/shipit-cargo
                  mv .git/shipit-cargo.real .git/shipit-cargo
                  # A folder the sweep cannot remove does not stop cargo.
                  mkdir -p .git/shipit-cargo/slice/g/f/build/ro
                  touch .git/shipit-cargo/slice/g/f/build/ro/file
                  chmod a-w .git/shipit-cargo/slice/g/f/build/ro
                  noise=$(cd ../maker && cargo --version 2>&1 >/dev/null) || fail "a folder the sweep cannot remove stopped cargo"
                  [ -z "$noise" ] || fail "sweep noise on stderr: $noise"
                  chmod u+w .git/shipit-cargo/slice/g/f/build/ro
                  # The slice's lock is held for the whole build.
                  touch ../maker/slow
                  say ../maker a4
                  (cd ../maker && cargo build --offline --quiet) &
                  held=
                  for _ in $(seq 100); do
                    if ! flock --nonblock .git/shipit-cargo/slice/g/a/.lock true; then held=1 && break; fi
                    sleep 0.1
                  done
                  [ -n "$held" ] || fail "the slice's lock is free during a build"
                  wait
                  expect "maker after its locked build" "$(../maker/target/debug/probe)" a4
                  # A dependency that cannot be resolved offline: the clean falls back to the slice's build folder.
                  printf '[dependencies]\nnone-such = "1"\n' >>../old/Cargo.toml
                  (cd ../old && cargo --version >/dev/null) || fail "old: cargo stopped by the clean"
                  expect "old's record" "$(record a)" "$wt/old"
                  [ ! -e .git/shipit-cargo/slice/g/a/build ] || fail "old: the fallback kept the build folder"
                  [ -x ../old/target/debug/probe ] || fail "old: the fallback removed its target folder"
                  expect "main" "$(run .)" base
                  [ -d target/debug/build ] || fail "main: not built in its own folder"
                  # A detached commit that main holds, though one slice branch holds it too: plain cargo.
                  say . m1
                  git commit --quiet -am m1
                  git branch slice/g/d
                  git worktree add --quiet --detach ../mainold main
                  expect "detached main" "$(run ../mainold)" m1
                  [ ! -e .git/shipit-cargo/slice/g/d ] || fail "detached main: shared a slice's folder"
                  [ -d ../mainold/target/debug/build ] || fail "detached main: not built in its own folder"
                  # A git folder on a slice branch with no Cargo.toml of its own, inside the project.
                  git init --quiet -b slice/g/c scratch
                  (cd scratch && cargo --version >/dev/null) || fail "no Cargo.toml: cargo failed"
                  [ ! -e scratch/target ] || fail "no Cargo.toml: a target folder appeared"
                  touch "$out"
                '';

            lint =
              pkgs.runCommand "shipit-lint"
                {
                  nativeBuildInputs = [
                    pkgs.bash
                    pkgs.shellcheck
                    pkgs.actionlint
                    pkgs.findutils
                  ];
                  lintSrc = fs.toSource {
                    root = ./.;
                    fileset = fs.unions [
                      ./tests
                      ./.github
                      ./.shellcheckrc
                      (fs.maybeMissing ./data)
                      (fs.maybeMissing ./bin)
                      (fs.maybeMissing ./scripts)
                    ];
                  };
                }
                ''
                  cp -r "$lintSrc" source
                  chmod -R u+w source
                  cd source

                  # Files are found by rule, never by a list: every file whose first line
                  # is a bash or sh shebang, or `# shellcheck shell=bash` or `shell=sh`, is
                  # shellchecked.
                  bash_files=()
                  sh_files=()
                  while IFS= read -r -d "" file; do
                    IFS= read -r first < "$file" || true
                    case $first in
                      '#!'*'/bash' | '#!'*'/bash '* | '#!'*' bash' | '#!'*' bash '* | '# shellcheck shell=bash') bash_files+=("$file") ;;
                      '#!'*'/sh' | '#!'*'/sh '* | '#!'*' sh' | '#!'*' sh '* | '# shellcheck shell=sh') sh_files+=("$file") ;;
                    esac
                  done < <(find . -type f -print0)
                  if [ "''${#bash_files[@]}" -eq 0 ]; then echo "no bash files found" >&2; exit 1; fi
                  shellcheck "''${bash_files[@]}"
                  if [ "''${#sh_files[@]}" -gt 0 ]; then shellcheck "''${sh_files[@]}"; fi

                  find .github/workflows -type f \( -name '*.yml' -o -name '*.yaml' \) -print0 | xargs -0 -r actionlint

                  touch "$out"
                '';
          }
          // onlyX86Linux { static = shipitStatic; };

          devShells.default = pkgs.mkShell {
            RUST_SRC_PATH = "${pkgs.rustPlatform.rustLibSrc}";
            packages = [
              cargoPerSlice
              pkgs.rustc
              pkgs.cargo
              pkgs.clippy
              pkgs.rustfmt
              pkgs.rust-analyzer
              pkgs.bats
              pkgs.git
              pkgs.jq
              pkgs.shellcheck
              pkgs.actionlint
              pkgs.pmd
              pkgs.cargo-deny
              pkgs.gitleaks
            ];
          };
        };

      built = forAll perSystem;
      pick = name: nixpkgs.lib.mapAttrs (_system: attrs: attrs.${name}) built;
    in
    {
      packages = pick "packages";
      checks = pick "checks";
      devShells = pick "devShells";
    };
}
