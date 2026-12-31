#!/usr/bin/env bats

bats_require_minimum_version 1.5.0
load helpers
load slice-helpers

# a_review <slice>: a second opinion on the slice's current version, with an issue, a question
# and a nitpick; the repo is left on the slice's branch.
a_review() {
  make_work "slice/demo/$1" 1
  check_here
  rec second-opinion "$1" --author sonnet:high --by opus:high --result approve-after-fixes \
    --finding "issue (blocking): F1 text" --finding "question: F2 text" --finding "nitpick: F3 text"
  [ "$status" -eq 0 ]
}

# split_alpha [meets]: alpha is split into a new part alpha-a that owns what alpha owns and meets [meets].
split_alpha() {
  local road
  road="$(user_folder)/goals/demo/roadmap.v1.md"
  sed -i '/^name = "alpha"$/a split_into = ["alpha-a"]' "$road"
  sed -i "/^\[\[proof\]\]/i [[slice]]\nname = \"alpha-a\"\nafter = []\nmeets = [${1:-}]\nowns = [\"src/alpha.rs\", \"docs/alpha/\"]\ntest_drive = false\n" "$road"
}

@test "log: each event appends one line and keeps earlier lines" {
  make_slice_repo
  a_review beta
  local book
  book="$(user_folder)/goals/demo/logbook.jsonl"
  lg beta note --text "a note"
  [ "$status" -eq 0 ]
  [ "$output" = "logged note for beta" ]
  lg beta known-issue --kind second-opinion --finding F1 --reason "later" --by sonnet:high
  [ "$status" -eq 0 ]
  [ "$output" = "logged known-issue for beta" ]
  lg beta answer --kind second-opinion --finding F2 --text "because" --by sonnet:high
  [ "$status" -eq 0 ]
  ship_entry beta
  ship_entry gamma
  lg proof shipped --note "run by the owner"
  [ "$status" -eq 0 ]
  [ "$output" = "logged shipped for proof" ]
  [ "$(wc -l <"$book")" -eq 7 ]
  [ "$(jq -r '[.slice, .event] | join(" ")' "$book" | tr '\n' ',')" = \
    "beta receipt,beta note,beta known-issue,beta answer,beta shipped,gamma shipped,proof shipped," ]
  [ "$(jq -r 'select(.event == "known-issue") | [.kind, .finding, .reason, .by] | join(" ")' "$book")" = \
    "second-opinion F1 later sonnet:high" ]
  head -n 2 "$book" >"$BATS_TEST_TMPDIR/first-two"
  lg beta note --text "one more"
  [ "$(wc -l <"$book")" -eq 8 ]
  cmp <(head -n 2 "$book") "$BATS_TEST_TMPDIR/first-two"
}

@test "log: a known issue names a finding of the current version's receipt" {
  make_slice_repo
  a_review beta
  lg beta known-issue --kind second-opinion --finding F9 --reason r --by sonnet:high
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: second-opinion has no finding F9" ]
  lg beta known-issue --kind second-opinion --finding F1 --reason r --by sonnet:high
  [ "$status" -eq 0 ]
  lg beta known-issue --kind second-opinion --finding F1 --reason r --by sonnet:high
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: second-opinion F1 is already closed" ]
  lg beta known-issue --kind informed-review --finding F1 --reason r --by sonnet:high
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: beta has no informed-review receipt for its current version" ]
  printf 'more\n' >>beta-1
  git commit -q -am "a new commit"
  check_here
  lg beta known-issue --kind second-opinion --finding F3 --reason r --by sonnet:high
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: beta has no second-opinion receipt for its current version" ]
}

# two_issue_review: a second opinion on beta's current version with two must-fix findings, F1 and F2.
two_issue_review() {
  rec second-opinion beta --author sonnet:high --by opus:high --result approve-after-fixes \
    --finding "issue (blocking): F1 text" --finding "issue (blocking): F2 text"
  [ "$status" -eq 0 ]
}

@test "log: fixed and same name the newest open known issue, once each" {
  make_slice_repo
  make_work slice/demo/beta 1
  check_here
  two_issue_review
  local book key first
  book="$(user_folder)/goals/demo/logbook.jsonl"
  lg beta known-issue --kind second-opinion --finding F1 --reason r --by opus:high
  [ "$status" -eq 0 ]
  lg beta known-issue --kind second-opinion --finding F2 --reason r --by opus:high
  [ "$status" -eq 0 ]
  key=$(jq -r 'select(.event == "known-issue") | .key' "$book" | head -n 1)
  lg beta same --kind second-opinion --finding F2 --as second-opinion:F1 --by opus:high
  [ "$status" -eq 0 ]
  [ "$output" = "logged same for beta" ]
  [ "$(tail -n 1 "$book" | jq -c '[.event, .kind, .finding, .key, .as_kind, .as_finding, .as_key, .by]')" = "[\"same\",\"second-opinion\",\"F2\",\"$key\",\"second-opinion\",\"F1\",\"$key\",\"opus:high\"]" ]
  lg beta same --kind second-opinion --finding F2 --as second-opinion:F1 --by opus:high
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: second-opinion F2 is already joined with second-opinion F1" ]
  lg beta same --kind second-opinion --finding F2 --as informed-review:F7 --by opus:high
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: informed-review F7 is not a known issue of beta" ]
  lg beta same --kind second-opinion --finding F2 --as F1 --by opus:high
  [ "$status" -eq 2 ]
  [[ $stderr == "shipit: --as takes <kind>:<Fn>, for example informed-review:F2; usage: shipit log"* ]]
  lg beta fixed --kind second-opinion --finding F1 --by opus:high --text " "
  [ "$status" -eq 2 ]
  [[ $stderr == "shipit: fixed needs a --text that says where it was fixed; usage: shipit log"* ]]
  lg proof fixed --kind second-opinion --finding F1 --by opus:high --text "fixed in beta"
  [ "$status" -eq 2 ]
  [ "$stderr" = 'shipit: "proof" is a proof step: it has no known issues' ]
  lg beta fixed --kind second-opinion --finding F1 --by opus:high --text "fixed in beta"
  [ "$status" -eq 0 ]
  [ "$output" = "logged fixed for beta" ]
  [ "$(tail -n 1 "$book" | jq -c '[.event, .kind, .finding, .key, .by, .text]')" = "[\"fixed\",\"second-opinion\",\"F1\",\"$key\",\"opus:high\",\"fixed in beta\"]" ]
  lg beta fixed --kind second-opinion --finding F1 --by opus:high --text "fixed in beta"
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: second-opinion F1 is already fixed" ]
  lg beta fixed --kind second-opinion --finding F3 --by opus:high --text "fixed in beta"
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: second-opinion F3 is not a known issue of beta" ]
  first=$key
  printf 'more\n' >>beta-1
  git commit -q -am "a second round"
  check_here
  two_issue_review
  lg beta known-issue --kind second-opinion --finding F1 --reason r --by opus:high
  [ "$status" -eq 0 ]
  key=$(jq -r 'select(.event == "known-issue") | .key' "$book" | tail -n 1)
  [ "$key" != "$first" ]
  lg beta fixed --kind second-opinion --finding F1 --by opus:high --text "fixed in round 2"
  [ "$status" -eq 0 ]
  [ "$(tail -n 1 "$book" | jq -c '[.event, .key, .text]')" = "[\"fixed\",\"$key\",\"fixed in round 2\"]" ]
  lg beta fixed --kind second-opinion --finding F1 --by opus:high --text "fixed in round 2"
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: second-opinion F1 is already fixed" ]
}

@test "log: an answer closes only a question" {
  make_slice_repo
  a_review beta
  lg beta answer --kind second-opinion --finding F1 --text "no" --by sonnet:high
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: F1 is not a question: fix it, or log it as a known issue" ]
  lg beta known-issue --kind second-opinion --finding F2 --reason r --by sonnet:high
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: F2 is a question: answer it with shipit log beta answer" ]
}

@test "log: a usage mistake exits 2 and appends nothing" {
  make_slice_repo
  a_review beta
  lg beta note
  [ "$status" -eq 2 ]
  lg beta note --text hi --by sonnet:high
  [ "$status" -eq 2 ]
  [[ $stderr == "shipit: note does not take --by; "* ]]
  lg beta known-issue --kind second-opinion --finding F1 --reason r --by nonsense
  [ "$status" -eq 2 ]
  lg beta receipt --text x
  [ "$status" -eq 2 ]
  lg beta started --text x
  [ "$status" -eq 2 ]
  lg beta shipped
  [ "$status" -eq 2 ]
  lg beta shipped --merge HEAD --unmatched
  [ "$status" -eq 2 ]
  lg beta shipped --merge HEAD --note why
  [ "$status" -eq 2 ]
  lg nowhere note --text x
  [ "$status" -eq 2 ]
  [ "$(wc -l <"$(user_folder)/goals/demo/logbook.jsonl")" -eq 1 ]
}

@test "log: shipped needs the merge of this slice's reviewed change" {
  make_slice_repo
  git init -q --bare "$BATS_TEST_TMPDIR/origin.git"
  git remote add origin "$BATS_TEST_TMPDIR/origin.git"
  git push -q origin main
  reviewed beta
  reviewed gamma
  local before merged
  before=$(git rev-parse main)
  git merge -q --no-ff slice/demo/beta -m "merge beta"
  merged=$(git rev-parse HEAD)
  lg beta shipped --merge "$merged"
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: $merged is not a commit on origin/main" ]
  git push -q origin main
  lg alpha shipped --merge "$merged"
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: alpha has no review receipt: nothing was reviewed to ship" ]
  lg beta shipped --merge "$before"
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: $before is not the merge of beta's reviewed change into origin/main" ]
  lg gamma shipped --merge "$merged"
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: $merged is not the merge of gamma's reviewed change into origin/main" ]
  lg beta shipped --merge "$merged"
  [ "$status" -eq 0 ]
  [ "$output" = "logged shipped for beta" ]
  [ "$(jq -r 'select(.event == "shipped") | [.slice, .commit, .matched] | join(" ")' "$(user_folder)/goals/demo/logbook.jsonl")" = \
    "beta $merged true" ]
  lg gamma shipped --merge "$merged"
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: $merged is already named by beta's shipped entry" ]
  git merge -q --squash slice/demo/gamma
  git commit -q -m "squash gamma"
  git push -q origin main
  lg gamma shipped --merge "$(git rev-parse HEAD)"
  [ "$status" -eq 0 ]
}

# shared_work <slice> <line> <word>: slice/demo/<slice> from main with line <line> of shared.txt set
# to <word>, checked and with an informed review; the repo is back on main.
shared_work() {
  git checkout -q -b "slice/demo/$1" main
  sed -i "$2s/.*/$3/" shared.txt
  git commit -q -am "change line $2"
  check_here
  "$SHIPIT_BIN" receipt informed-review "$1" --author sonnet:high --by opus:high --result approve >/dev/null
  git checkout -q main
}

# shared_file: shared.txt with nine lines, committed on main.
shared_file() {
  seq 1 9 >shared.txt
  git add shared.txt
  git commit -q -m "a shared file"
}

@test "log: a squash or a merge commit after a nearby base change matches by trees, also after a rebase" {
  make_slice_repo
  shared_file
  shared_work beta 5 five
  shared_work gamma 8 eight
  sed -i '3s/.*/three/' shared.txt
  git commit -q -am "change line three"
  git rebase -q main slice/demo/beta
  git checkout -q main
  git merge -q --squash slice/demo/beta
  git commit -q -m "squash beta"
  lg beta shipped --merge HEAD
  [ "$status" -eq 0 ]
  git rebase -q main slice/demo/gamma
  git checkout -q main
  git merge -q --no-ff slice/demo/gamma -m "merge gamma"
  lg gamma shipped --merge HEAD
  [ "$status" -eq 0 ]
  [ "$(jq -r 'select(.event == "shipped") | [.slice, .matched] | join(" ")' "$(user_folder)/goals/demo/logbook.jsonl")" = \
    "$(printf 'beta true\ngamma true')" ]
}

@test "log: a slice moved after its review ships with that review" {
  edited_pair
  review_beta
  squash_alpha
  "$SHIPIT_BIN" onto-base beta --goal demo
  (cd .shipit/wt/demo/beta && check_here)
  git merge -q --squash slice/demo/beta
  printf 'not reviewed\n' >>alpha-1
  git commit -q -am "squash beta with one more line"
  lg beta shipped --merge HEAD
  [ "$status" -eq 1 ]
  [[ $stderr == *"HEAD is not the merge of beta's reviewed change into main"* ]]

  git reset -q --hard HEAD~1
  git merge -q --squash slice/demo/beta
  git commit -q -m "squash beta"
  lg beta shipped --merge HEAD
  [ "$status" -eq 0 ]
  [ "$(jq -r 'select(.event == "shipped" and .slice == "beta") | .matched' "$(user_folder)/goals/demo/logbook.jsonl")" = true ]
}

@test "log: a merge that also brings the slice below is not the reviewed change of the slice that stands on it" {
  edited_pair
  review_beta
  git merge -q --squash slice/demo/beta
  git commit -q -m "squash beta, with alpha in it"
  lg beta shipped --merge HEAD
  [ "$status" -eq 1 ]
  [[ $stderr == *"HEAD is not the merge of beta's reviewed change into main"* ]]
}

@test "log: a conflict is refused even when the squash keeps the file as git printed it, then passes with --unmatched --note" {
  make_slice_repo
  shared_file
  git checkout -q -b slice/demo/beta main
  git rm -q shared.txt
  printf 'new\n' >new.txt
  git add new.txt
  git commit -q -m "beta deletes the shared file and adds one"
  check_here
  "$SHIPIT_BIN" receipt informed-review beta --author sonnet:high --by opus:high --result approve >/dev/null
  git checkout -q main
  sed -i '5s/.*/FIVE/' shared.txt
  git commit -q -am "change line five on main"
  git merge -q --squash slice/demo/beta || true
  git add shared.txt
  git commit -q -m "squash beta, keeping the shared file"
  [ "$(git merge-tree --write-tree --no-messages HEAD~1 slice/demo/beta | head -n 1)" = "$(git rev-parse 'HEAD^{tree}')" ]
  lg beta shipped --merge HEAD
  [ "$status" -eq 1 ]
  [[ $stderr == *"is not the merge of beta's reviewed change into main" ]]
  lg beta shipped --merge HEAD --unmatched
  [ "$status" -eq 2 ]
  lg beta shipped --merge HEAD --unmatched --note "the shared file kept by hand"
  [ "$status" -eq 0 ]
  [ "$(jq -r 'select(.event == "shipped") | [.matched, .note] | join(" ")' "$(user_folder)/goals/demo/logbook.jsonl")" = \
    "false the shared file kept by hand" ]
  st
  [[ $output == *"shipped (demo): beta (merge not matched: the shared file kept by hand)"* ]]
  run --separate-stderr "$SHIPIT_BIN" status --summary beta
  [ "$(sed -n 1p <<<"$output")" = "### ShipIt: beta is shipped (merge not matched: the shared file kept by hand)" ]
}

@test "log: a commit before the reviewed change left the base is no match, even with the same change" {
  make_slice_repo
  printf 'slice/demo/beta 1\n' >beta-1
  git add beta-1
  git commit -q -m "the same change on main"
  local first
  first=$(git rev-parse HEAD)
  git rm -q beta-1
  git commit -q -m "take it away"
  reviewed beta
  lg beta shipped --merge "$first"
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: $first is not the merge of beta's reviewed change into main" ]
}

@test "log: a merge commit that adds an unreviewed file is refused" {
  make_slice_repo
  reviewed beta
  git merge -q --no-ff --no-commit slice/demo/beta
  printf 'extra\n' >extra.txt
  git add extra.txt
  git commit -q -m "merge beta"
  local merged
  merged=$(git rev-parse HEAD)
  lg beta shipped --merge "$merged"
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: $merged is not the merge of beta's reviewed change into main" ]
}

@test "log: an empty commit after the merge is refused" {
  make_slice_repo
  reviewed beta
  git merge -q --no-ff slice/demo/beta -m "merge beta"
  local merged after
  merged=$(git rev-parse HEAD)
  git commit -q --allow-empty -m "after"
  after=$(git rev-parse HEAD)
  lg beta shipped --merge "$after"
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: $after is not the merge of beta's reviewed change into main" ]
  lg beta shipped --merge "$merged"
  [ "$status" -eq 0 ]
}

@test "log: the reviewed tip named is a match only as a fast-forward" {
  make_slice_repo
  reviewed beta
  local tip before
  tip=$(git rev-parse slice/demo/beta)
  before=$(git rev-parse main)
  git merge -q --no-ff --no-commit slice/demo/beta
  printf 'extra\n' >extra.txt
  git add extra.txt
  git commit -q -m "merge beta with an extra file"
  lg beta shipped --merge "$tip"
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: $tip is not the merge of beta's reviewed change into main" ]
  git reset -q --hard "$before"
  git merge -q -s ours slice/demo/beta -m "merge beta, taking nothing"
  lg beta shipped --merge "$tip"
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: $tip is not the merge of beta's reviewed change into main" ]
  git reset -q --hard "$before"
  git checkout -q -b side main
  git merge -q --squash slice/demo/beta
  git commit -q -m "squash beta on a side branch"
  git revert --no-edit HEAD
  git checkout -q main
  git merge -q --no-ff side -m "merge the side branch"
  lg beta shipped --merge "$tip"
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: $tip is not a commit on main" ]
  git reset -q --hard "$before"
  git checkout -q -B side main
  git merge -q --no-ff slice/demo/beta -m "merge beta on a side branch"
  git revert -m 1 --no-edit HEAD
  git checkout -q main
  git merge -q --no-ff side -m "merge the side branch"
  lg beta shipped --merge "$tip"
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: $tip is not the merge of beta's reviewed change into main" ]
}

@test "log: every commit named is on the base's own line, not only the reviewed tip" {
  make_slice_repo
  reviewed beta
  git checkout -q -b side main
  git merge -q --squash slice/demo/beta
  git commit -q -m "squash beta on a side branch"
  local squash
  squash=$(git rev-parse HEAD)
  git revert --no-edit HEAD
  printf 'extra\n' >extra.txt
  git add extra.txt
  git commit -q -m "an unreviewed file"
  git checkout -q main
  git merge -q --no-ff side -m "merge the side branch"
  lg beta shipped --merge "$squash"
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: $squash is not on main's own line (its first parents)" ]
  lg beta shipped --merge "$squash" --unmatched --note "on the owner's word"
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: $squash is not on main's own line (its first parents)" ]
}

@test "log: a fast-forward matches, also once the base has moved on" {
  make_slice_repo
  reviewed beta
  git merge -q --ff-only slice/demo/beta
  printf 'later\n' >later.txt
  git add later.txt
  git commit -q -m "a later change"
  lg beta shipped --merge slice/demo/beta
  [ "$status" -eq 0 ]
  [ "$(jq -r 'select(.event == "shipped") | [.slice, .matched] | join(" ")' "$(user_folder)/goals/demo/logbook.jsonl")" = "beta true" ]
}

@test "log: a squash that dedents an added line is refused while the reviewed commit is here" {
  make_slice_repo
  git checkout -q -b slice/demo/beta main
  printf '  indented\n' >text.txt
  git add text.txt
  git commit -q -m "add an indented line"
  check_here
  "$SHIPIT_BIN" receipt informed-review beta --author sonnet:high --by opus:high --result approve >/dev/null
  git checkout -q main
  printf 'indented\n' >text.txt
  git add text.txt
  git commit -q -m "squash beta, dedented"
  lg beta shipped --merge HEAD
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: HEAD is not the merge of beta's reviewed change into main" ]
}

@test "log: --unmatched reads the newest review that counts, not the newest review" {
  make_slice_repo
  make_work slice/demo/beta 1
  check_here
  rec informed-review beta --author sonnet:high --by opus:high --result approve
  [ "$status" -eq 0 ]
  git checkout -q main
  printf 'later\n' >later.txt
  git add later.txt
  git commit -q -m "a change on main after beta forked"
  local later
  later=$(git rev-parse HEAD)
  git checkout -q slice/demo/beta
  git rebase -q main
  check_here
  rec second-opinion beta --author sonnet:high --by opus:high --result rework \
    --finding "issue (blocking, shown): F1 text"
  [ "$status" -eq 0 ]
  git checkout -q main
  lg beta shipped --merge "$later" --unmatched --note "merged on the owner's word"
  [ "$status" -eq 0 ]
}

@test "log: a merge reads no attributes that a commit does not carry" {
  make_slice_repo
  shared_file
  shared_work beta 5 five
  local before
  sed -i '5s/.*/FIVE/' shared.txt
  git commit -q -am "change line five on main"
  before=$(git rev-parse HEAD)
  printf 'shared.txt merge=union\n' >.gitattributes
  git merge -q --squash slice/demo/beta
  git commit -q -m "squash beta, with the union driver"
  [ "$(cat shared.txt | grep -c -e five -e FIVE)" -eq 2 ]
  lg beta shipped --merge HEAD
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: HEAD is not the merge of beta's reviewed change into main" ]
  git reset -q --hard "$before"
  rm .gitattributes
  mkdir -p "$(dirname "$(git rev-parse --git-path info/attributes)")"
  printf 'shared.txt merge=union\n' >"$(git rev-parse --git-path info/attributes)"
  git merge -q --squash slice/demo/beta
  git commit -q -m "squash beta, with the union driver in info/attributes"
  [ "$(grep -c -e five -e FIVE shared.txt)" -eq 2 ]
  lg beta shipped --merge HEAD
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: HEAD is not the merge of beta's reviewed change into main: .git/info/attributes has lines, which a merge reads and a commit does not carry: empty it, or ship with --unmatched --note" ]
  git reset -q --hard "$before"
  : >"$(git rev-parse --git-path info/attributes)"
  printf 'shared.txt merge=union\n' >"$BATS_TEST_TMPDIR/attributes"
  git config core.attributesFile "$BATS_TEST_TMPDIR/attributes"
  git merge -q --squash slice/demo/beta
  git commit -q -m "squash beta, with the union driver in core.attributesFile"
  [ "$(grep -c -e five -e FIVE shared.txt)" -eq 2 ]
  lg beta shipped --merge HEAD
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: HEAD is not the merge of beta's reviewed change into main" ]
}

@test "log: a clone without the merge base says so and does not call it a conflict" {
  make_slice_repo
  reviewed beta
  printf 'one\n' >one.txt
  git add one.txt
  git commit -q -m "main moves on"
  printf 'two\n' >two.txt
  git add two.txt
  git commit -q -m "main moves on again"
  git merge -q --squash slice/demo/beta
  git commit -q -m "squash beta"
  local squashed
  squashed=$(git rev-parse HEAD)
  git clone -q --depth 2 --no-single-branch "file://$PWD" "$BATS_TEST_TMPDIR/shallow"
  cp -r "$(store)" "$BATS_TEST_TMPDIR/shallow/.git/shipit"
  cd "$BATS_TEST_TMPDIR/shallow"
  own_goal demo
  lg beta shipped --merge "$squashed"
  [ "$status" -eq 1 ]
  [[ $stderr == "shipit: $squashed is not the merge of beta's reviewed change into origin/main: "*"fetch the full history"* ]]
}


@test "log: with the reviewed commit missing from this clone, only the patch id matches, and the refusal says so" {
  make_slice_repo
  shared_file
  shared_work beta 5 five
  reviewed gamma
  local tip squashed_beta squashed_gamma
  tip=$(git rev-parse slice/demo/beta)
  sed -i '3s/.*/three/' shared.txt
  git commit -q -am "change line three"
  git merge -q --squash slice/demo/beta
  git commit -q -m "squash beta"
  squashed_beta=$(git rev-parse HEAD)
  git merge -q --squash slice/demo/gamma
  git commit -q -m "squash gamma"
  squashed_gamma=$(git rev-parse HEAD)
  git branch -q -D slice/demo/beta slice/demo/gamma
  git reflog expire --expire=now --all
  git gc -q --prune=now
  ! git cat-file -e "$tip"
  lg beta shipped --merge "$squashed_beta"
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: $squashed_beta is not the merge of beta's reviewed change into main: the reviewed commit $tip is not in this clone" ]
  lg gamma shipped --merge "$squashed_gamma"
  [ "$status" -eq 0 ]
  [ "$(jq -r 'select(.event == "shipped") | [.slice, .matched] | join(" ")' "$(user_folder)/goals/demo/logbook.jsonl")" = "gamma true" ]
}

@test "log: the newest counting review of either kind names the reviewed change" {
  make_slice_repo
  make_work slice/demo/beta 1
  check_here
  rec informed-review beta --author sonnet:high --by opus:high --result approve
  [ "$status" -eq 0 ]
  printf 'two\n' >two.txt
  git add two.txt
  git commit -q -m "second version"
  check_here
  rec second-opinion beta --author sonnet:high --by opus:high --result rework \
    --finding "issue (blocking, shown): F1 text"
  [ "$status" -eq 0 ]
  printf 'three\n' >three.txt
  git add three.txt
  git commit -q -m "third version"
  check_here
  rec second-opinion beta --author sonnet:high --by opus:high --result approve
  [ "$status" -eq 0 ]
  local v2 v3
  v2=$(git rev-parse HEAD~1)
  v3=$(git rev-parse HEAD)
  git checkout -q main
  git merge -q --squash "$v2"
  git commit -q -m "squash the second version"
  lg beta shipped --merge HEAD
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: HEAD is not the merge of beta's reviewed change into main" ]
  git reset -q --hard HEAD~1
  git merge -q --squash "$v3"
  git commit -q -m "squash the third version"
  lg beta shipped --merge HEAD
  [ "$status" -eq 0 ]
  [ "$(jq -r 'select(.event == "shipped") | [.slice, .commit, .matched] | join(" ")' "$(user_folder)/goals/demo/logbook.jsonl")" = \
    "beta $(git rev-parse HEAD) true" ]
}

@test "log: with no review that counts, only --unmatched --note ships" {
  make_slice_repo
  make_work slice/demo/beta 1
  check_here
  rec informed-review beta --author sonnet:high --by opus:high --result rework \
    --finding "issue (blocking, shown): F1 text"
  [ "$status" -eq 0 ]
  git checkout -q main
  git merge -q --no-ff slice/demo/beta -m "merge beta"
  lg beta shipped --merge HEAD
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: beta has no review that counts" ]
  lg beta shipped --merge HEAD --unmatched --note "merged on the owner's word"
  [ "$status" -eq 0 ]
  [ "$(jq -r 'select(.event == "shipped") | [.matched, .note] | join(" ")' "$(user_folder)/goals/demo/logbook.jsonl")" = \
    "false merged on the owner's word" ]
}

@test "log: a proof step ships only after every slice it follows has shipped" {
  make_slice_repo
  lg proof shipped --note "too early"
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: proof is not ready: wait for beta, gamma to ship" ]
  ship_entry beta
  lg proof shipped --note "still early"
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: proof is not ready: wait for gamma to ship" ]
  ship_entry gamma
  lg proof shipped --note "now"
  [ "$status" -eq 0 ]
}

@test "log: a proof step ships with its evidence" {
  make_slice_repo
  ship_entry beta
  ship_entry gamma
  lg proof shipped --note "the owner ran it"
  [ "$status" -eq 0 ]
  lg proof shipped --merge HEAD
  [ "$status" -eq 2 ]
  [ "$stderr" = 'shipit: "proof" is a proof step: it ships with --note <evidence>' ]
  lg beta shipped --note "evidence"
  [ "$status" -eq 2 ]
  [ "$stderr" = 'shipit: "beta" is a slice: it ships with --merge <commit>' ]
}

@test "log: 40 parallel appends from two working copies give 40 entries" {
  make_slice_repo
  git worktree add -q "$BATS_TEST_TMPDIR/wt2" -b other
  local i
  (for i in $(seq 1 20); do "$SHIPIT_BIN" log alpha note --text "a$i" >/dev/null; done) &
  (cd "$BATS_TEST_TMPDIR/wt2" && for i in $(seq 1 20); do "$SHIPIT_BIN" log beta note --text "b$i" >/dev/null; done) &
  wait
  local book
  book="$(user_folder)/goals/demo/logbook.jsonl"
  [ "$(wc -l <"$book")" -eq 40 ]
  [ "$(jq -c . "$book" | wc -l)" -eq 40 ]
  [ "$(jq -r 'select(.slice == "alpha") | .text' "$book" | wc -l)" -eq 20 ]
}

@test "log: an entry over 4096 bytes exits 2 and appends nothing" {
  make_slice_repo
  lg beta note --text "$(head -c 5000 /dev/zero | tr '\0' x)"
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: entry too long; shorten the text" ]
  [ ! -e "$(user_folder)/goals/demo/logbook.jsonl" ]
}

@test "log: a slice cannot be logged as shipped twice" {
  make_slice_repo
  reviewed beta
  git merge -q --no-ff slice/demo/beta -m "merge beta"
  lg beta shipped --merge HEAD
  [ "$status" -eq 0 ]
  lg beta shipped --merge HEAD --unmatched --note "again"
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: beta is already shipped" ]
  ship_entry gamma
  lg proof shipped --note "once"
  [ "$status" -eq 0 ]
  lg proof shipped --note "twice"
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: proof is already shipped" ]
  [ "$(jq -r 'select(.event == "shipped") | .slice' "$(user_folder)/goals/demo/logbook.jsonl" | wc -l)" -eq 3 ]
}

@test "log: --unmatched still needs a commit on the base, after the reviewed change left it" {
  make_slice_repo
  git init -q --bare "$BATS_TEST_TMPDIR/origin.git"
  git remote add origin "$BATS_TEST_TMPDIR/origin.git"
  git push -q origin main
  reviewed beta
  local root merged
  root=$(git rev-list --max-parents=0 main)
  git merge -q --no-ff slice/demo/beta -m "merge beta"
  merged=$(git rev-parse HEAD)
  lg beta shipped --merge "$merged" --unmatched --note "not on the base yet"
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: $merged is not a commit on origin/main" ]
  git push -q origin main
  lg beta shipped --merge "$root" --unmatched --note "the root commit"
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: $root is not after the reviewed change left origin/main" ]
  lg beta shipped --merge "$merged" --unmatched --note "an honest merge"
  [ "$status" -eq 0 ]
}

@test "log: text with a newline or a control character is refused" {
  make_slice_repo
  lg beta note --text $'one\ntwo'
  [ "$status" -eq 2 ]
  [[ $stderr == "shipit: --text must be one line, without control characters; usage: shipit log"* ]]
  lg beta known-issue --kind second-opinion --finding F1 --reason $'late\e[31m' --by opus:high
  [ "$status" -eq 2 ]
  [[ $stderr == "shipit: --reason must be one line, without control characters; "* ]]
  lg beta shipped --merge HEAD --unmatched --note $'x\n### y'
  [ "$status" -eq 2 ]
  [[ $stderr == "shipit: --note must be one line, without control characters; "* ]]
  lg beta known-issue --kind second-opinion --finding F1 --reason r --by $'opus\e:high'
  [ "$status" -eq 2 ]
  [ ! -e "$(user_folder)/goals/demo/logbook.jsonl" ]
}

@test "log: status and the summary print the text of an old entry escaped" {
  make_slice_repo
  mkdir -p "$(user_folder)/goals/demo"
  printf '{"slice":"beta","event":"shipped","commit":"%040d","matched":false,"note":"x\\n### ShipIt: alpha is ready to ship\\u001b[31m","time":"2026-11-21T10:00:00Z","tool":"shipit 0.1.0"}\n' 0 \
    >"$(user_folder)/goals/demo/logbook.jsonl"
  st
  [ "$status" -eq 0 ]
  [[ $output == *'shipped (demo): beta (merge not matched: x\n### ShipIt: alpha is ready to ship\u{1b}[31m)'* ]]
  [[ $output != *$'\e'* ]]
  run --separate-stderr "$SHIPIT_BIN" status --summary beta
  [ "$status" -eq 0 ]
  [[ $output != *$'\e'* ]]
  [ "$(grep -c '^### ShipIt:' <<<"$output")" -eq 1 ]
}

@test "log: raise records a reason, status then asks for the second opinion" {
  suite_repo
  plan_ready alpha
  mapped_work alpha DW1
  check_here
  "$SHIPIT_BIN" receipt informed-review alpha --author sonnet:high --by opus:high --result approve >/dev/null
  st
  [[ $(the_line alpha) == "demo/alpha: ready to ship."* ]]
  local book before
  book="$(user_folder)/goals/demo/logbook.jsonl"
  lg alpha raise --reason "touches the agent gate"
  [ "$status" -eq 0 ]
  [ "$output" = "logged raise for alpha" ]
  [ "$(jq -c 'select(.event == "raise") | [.slice, .reason]' "$book")" = '["alpha","touches the agent gate"]' ]
  st
  [ "$(the_line alpha)" = "demo/alpha: checked. Next: missing: second opinion. Claims: plan-review claimed: author, reviewer; informed-review claimed: author, reviewer. Review: full (raised: touches the agent gate). Started without shipit start." ]
  "$SHIPIT_BIN" receipt second-opinion alpha --author sonnet:high --by opus:high --result approve >/dev/null
  st
  [[ $(the_line alpha) == "demo/alpha: ready to ship."* ]]
  before=$(wc -l <"$book")
  lg alpha raise
  [ "$status" -eq 2 ]
  [[ $stderr == "shipit: raise needs --reason; "* ]]
  lg alpha raise --reason "  "
  [ "$status" -eq 2 ]
  [[ $stderr == "shipit: raise needs a --reason that is not blank; "* ]]
  lg alpha raise --reason x --text y
  [ "$status" -eq 2 ]
  [[ $stderr == "shipit: raise does not take --text; "* ]]
  lg proof raise --reason x
  [ "$status" -eq 2 ]
  [ "$stderr" = 'shipit: "proof" is a proof step: it has no review level' ]
  [ "$(wc -l <"$book")" -eq "$before" ]
}

@test "log: agree and dispute take only an open traced must-fix finding, and only a disputed one takes an answer" {
  make_slice_repo
  make_work slice/demo/beta 1
  check_here
  local pid book
  pid=$(patch_id_of slice/demo/beta)
  rec second-opinion beta --author sonnet:high --by opus:high --result approve-after-fixes \
    --finding "issue (blocking, traced): F1 text" --finding "issue (blocking, shown): F2 text" --finding "question: F3 text"
  [ "$status" -eq 0 ]
  book="$(user_folder)/goals/demo/logbook.jsonl"
  lg beta answer --kind second-opinion --finding F1 --text no --by sonnet:high
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: F1 is not a question: fix it, or log it as a known issue" ]
  lg beta agree --kind second-opinion --finding F2 --by sonnet:high
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: second-opinion F2 is not traced: only a traced must-fix finding is agreed or disputed" ]
  lg beta agree --kind second-opinion --finding F3 --by sonnet:high
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: second-opinion F3 is not traced: only a traced must-fix finding is agreed or disputed" ]
  lg beta agree --kind second-opinion --finding F9 --by sonnet:high
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: second-opinion has no finding F9" ]
  lg beta agree --kind informed-review --finding F1 --by sonnet:high
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: beta has no informed-review receipt for its current version" ]
  lg beta dispute --kind second-opinion --finding F1 --by sonnet:high
  [ "$status" -eq 2 ]
  [[ $stderr == "shipit: dispute needs --reason; "* ]]
  lg beta dispute --kind second-opinion --finding F1 --reason "  " --by sonnet:high
  [ "$status" -eq 2 ]
  [[ $stderr == "shipit: dispute needs a --reason that is not blank; "* ]]
  lg beta agree --kind second-opinion --finding F1 --by sonnet:high --text x
  [ "$status" -eq 2 ]
  [[ $stderr == "shipit: agree does not take --text; "* ]]
  lg proof agree --kind second-opinion --finding F1 --by sonnet:high
  [ "$status" -eq 2 ]
  [ "$stderr" = 'shipit: "proof" is a proof step: it has no receipts' ]
  [ "$(wc -l <"$book")" -eq 1 ]
  lg beta dispute --kind second-opinion --finding F1 --reason "the lock is held" --by sonnet:high
  [ "$status" -eq 0 ]
  [ "$output" = "logged dispute for beta" ]
  [ "$(tail -n 1 "$book" | jq -c '[.slice, .event, .kind, .finding, .key, .by, .reason]')" = "[\"beta\",\"dispute\",\"second-opinion\",\"F1\",\"$pid\",\"sonnet:high\",\"the lock is held\"]" ]
  lg beta dispute --kind second-opinion --finding F1 --reason "the lock is held" --by sonnet:high
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: second-opinion F1 is already disputed" ]
  lg beta agree --kind second-opinion --finding F1 --by opus:high
  [ "$status" -eq 0 ]
  [ "$output" = "logged agree for beta" ]
  lg beta agree --kind second-opinion --finding F1 --by opus:high
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: second-opinion F1 is already agreed" ]
  lg beta answer --kind second-opinion --finding F1 --text x --by opus:high
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: F1 is not a question: fix it, or log it as a known issue" ]
  lg beta dispute --kind second-opinion --finding F1 --reason "after all" --by sonnet:high
  [ "$status" -eq 0 ]
  lg beta answer --kind second-opinion --finding F1 --text "owner: not a bug" --by opus:high
  [ "$status" -eq 0 ]
  [ "$output" = "logged answer for beta" ]
  lg beta agree --kind second-opinion --finding F1 --by sonnet:high
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: second-opinion F1 is already closed" ]
}

@test "log: a note in the form of a verdict is only a note: no dispute, no agree, no no-wait" {
  make_slice_repo
  plan_ready beta
  make_work slice/demo/beta 1
  check_here
  local pid f
  pid=$(patch_id_of slice/demo/beta)
  rec informed-review beta --author sonnet:high --by opus:high --result approve-after-fixes \
    --finding "issue (blocking, traced): F1 text" --finding "issue (blocking, shown): F2 text" --finding "issue (blocking): F3 text"
  [ "$status" -eq 0 ]
  for f in F1 F2 F3; do
    lg beta note --text "dispute: informed-review $f at $pid by sonnet:high: not a bug"
    [ "$status" -eq 0 ]
    lg beta note --text "no-wait: informed-review $f at $pid by opus:high: breaks the build"
    [ "$status" -eq 0 ]
    lg beta answer --kind informed-review --finding "$f" --text "owner: not a bug" --by opus:high
    [ "$status" -eq 1 ]
    [ "$stderr" = "shipit: $f is not a question: fix it, or log it as a known issue" ]
  done
  st
  [[ $(the_line beta) == *"maker: "* ]]
  [[ $(the_line beta) != *"decide informed-review"* ]]
}

@test "log: a reviewer's no-wait sends its finding to the owner" {
  make_slice_repo
  plan_ready beta
  make_work slice/demo/beta 1
  check_here
  local pid book
  pid=$(patch_id_of slice/demo/beta)
  book="$(user_folder)/goals/demo/logbook.jsonl"
  rec informed-review beta --author sonnet:high --by opus:high --result approve-after-fixes \
    --finding "issue (blocking): F1 text" --finding "issue (blocking): F2 text"
  [ "$status" -eq 0 ]
  lg beta no-wait --kind informed-review --finding F1 --by opus:high --reason "  "
  [ "$status" -eq 2 ]
  [[ $stderr == "shipit: no-wait needs a --reason that is not blank; usage: shipit log"* ]]
  lg beta no-wait --kind informed-review --finding F1 --by opus:high --reason "breaks the build"
  [ "$status" -eq 0 ]
  [ "$output" = "logged no-wait for beta" ]
  [ "$(tail -n 1 "$book" | jq -c '[.slice, .event, .kind, .finding, .key, .by, .reason]')" = "[\"beta\",\"no-wait\",\"informed-review\",\"F1\",\"$pid\",\"opus:high\",\"breaks the build\"]" ]
  st
  [[ $(the_line beta) == *"owner: decide informed-review F1"* ]]
  lg beta known-issue --kind informed-review --finding F1 --by opus:medium --reason "owner: may wait"
  [ "$status" -eq 0 ]
  st
  [[ $(the_line beta) != *"informed-review F1"* ]]
  lg beta no-wait --kind plan-review --finding F1 --by opus:high --reason x
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: a plan-review finding takes no no-wait: fix the plan, or log it as a known issue" ]
}

@test "log: a plan-review finding takes no agree or dispute" {
  make_slice_repo
  write_build_plan beta "the plan"
  rec plan-review beta --author opus:high --by fable:high --result approve-after-fixes \
    --finding "issue (blocking, traced): F1 text"
  [ "$status" -eq 0 ]
  lg beta agree --kind plan-review --finding F1 --by sonnet:high
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: a plan-review finding is not agreed or disputed: fix the plan, or log it as a known issue" ]
  lg beta dispute --kind plan-review --finding F1 --reason "no" --by sonnet:high
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: a plan-review finding is not agreed or disputed: fix the plan, or log it as a known issue" ]
}

@test "log: a split slice is not logged shipped, and a proof step after it ships once its parts have" {
  make_slice_repo
  split_alpha
  sed -i '/^name = "proof"$/{n;s/after = .*/after = ["alpha"]/}' "$(user_folder)/goals/demo/roadmap.v1.md"
  lg alpha shipped --merge HEAD
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: alpha is split into alpha-a: its parts ship, not alpha" ]
  lg proof shipped --note done
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: proof is not ready: wait for alpha-a to ship" ]
  ship_entry alpha-a
  lg proof shipped --note done
  [ "$status" -eq 0 ]
}

@test "log: fixed and same take --key for an id that is open in two receipts" {
  make_slice_repo
  make_work slice/demo/beta 1
  check_here
  two_issue_review
  local book first second
  book="$(user_folder)/goals/demo/logbook.jsonl"
  lg beta known-issue --kind second-opinion --finding F1 --reason r --by opus:high
  [ "$status" -eq 0 ]
  lg beta known-issue --kind second-opinion --finding F2 --reason r --by opus:high
  [ "$status" -eq 0 ]
  first=$(jq -r 'select(.event == "known-issue") | .key' "$book" | head -n 1)
  printf 'more\n' >>beta-1
  git commit -q -am "a second round"
  check_here
  two_issue_review
  lg beta known-issue --kind second-opinion --finding F1 --reason r --by opus:high
  [ "$status" -eq 0 ]
  second=$(jq -r 'select(.event == "known-issue") | .key' "$book" | tail -n 1)
  lg beta fixed --kind second-opinion --finding F1 --by opus:high --text "fixed later"
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: second-opinion F1 is an open known issue at 2 receipts ($first, $second): say which was fixed with --key <key>" ]
  lg beta fixed --kind second-opinion --finding F1 --key nowhere --by opus:high --text "fixed later"
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: second-opinion F1 is not a known issue of beta" ]
  lg beta same --kind second-opinion --finding F1 --key "$first" --as second-opinion:F2 --by opus:high
  [ "$status" -eq 0 ]
  [ "$(tail -n 1 "$book" | jq -c '[.key, .as_key]')" = "[\"$first\",\"$first\"]" ]
  lg beta fixed --kind second-opinion --finding F1 --key "$first" --by opus:high --text "fixed later"
  [ "$status" -eq 0 ]
  [ "$(tail -n 1 "$book" | jq -r .key)" = "$first" ]
  lg beta fixed --kind second-opinion --finding F1 --by opus:high --text "fixed in round 2"
  [ "$status" -eq 0 ]
  [ "$(tail -n 1 "$book" | jq -r .key)" = "$second" ]
}

@test "log: a goal locked by another command is refused with the way to clear it, and a log leaves no lock" {
  make_slice_repo
  local lock
  lock="$(user_folder)/goals/demo/logbook.lock"
  lg beta note --text one
  [ "$status" -eq 0 ]
  [ ! -e "$lock" ]
  printf 4242 >"$lock"
  lg beta note --text two
  [ "$status" -eq 2 ]
  [[ $stderr == "shipit: goal demo is locked by another shipit log (process 4242): $lock exists; try again, and if no shipit log is running, delete that file" ]]
  [ "$(wc -l <"$(user_folder)/goals/demo/logbook.jsonl")" -eq 1 ]
  rm "$lock"
  lg beta note --text two
  [ "$status" -eq 0 ]
  [ ! -e "$lock" ]
}

@test "log: a last line cut short is ignored with a warning, and the next entry replaces it" {
  make_slice_repo
  local book
  book="$(user_folder)/goals/demo/logbook.jsonl"
  lg beta note --text one
  [ "$status" -eq 0 ]
  printf '{"slice":"beta","event":"no' >>"$book"
  lg beta note --text two
  [ "$status" -eq 0 ]
  [ "$stderr" = "shipit: logbook $book line 2 is cut short (a write that stopped): it is ignored, and the next entry removes it" ]
  [ "$(wc -l <"$book")" -eq 2 ]
  [ "$(jq -r .text "$book" | paste -sd' ')" = "one two" ]
  lg beta note --text three
  [ "$status" -eq 0 ]
  [ -z "$stderr" ]
  st
  [ "$status" -eq 0 ]
}

@test "log: a bad line before the last one stops the command and names its line" {
  make_slice_repo
  local book
  book="$(user_folder)/goals/demo/logbook.jsonl"
  lg beta note --text one
  printf '{"slice":"beta","event":"no\n' >>"$book"
  lg beta note --text two
  [ "$status" -eq 2 ]
  [ "$stderr" = "shipit: logbook $book line 2 is not a logbook entry; fix that line by hand" ]
}

@test "log: over several repositories, a half-done completion guards only the issues of the slice's own repository" {
  local slice repo key
  two_repo_goal
  # beta's known issue is the first of the whole goal, and the one made is alpha's.
  for slice in beta alpha; do
    repo=$BACKEND key=$(printf '%040d' 1)
    [[ $slice == alpha ]] || { repo=$FRONTEND && key=$(printf '%040d' 2); }
    mkdir -p "$repo/.git/shipit/receipts/review/$key" "$(user_folder)/metrics"
    printf '{"kind":"second-opinion","version":1,"key":"%s","findings":[{"id":"F1","label":"issue","class":"must fix","perspectives":[],"text":"a problem"}]}\n' \
      "$key" >"$repo/.git/shipit/receipts/review/$key/second-opinion.json"
    logged_start "$slice"
    printf '{"slice":"%s","event":"known-issue","kind":"second-opinion","key":"%s","finding":"F1","reason":"later","by":"opus:high","time":"2026-11-21T10:00:00Z","tool":"shipit 0.1.0"}\n' \
      "$slice" "$key" >>"$(user_folder)/goals/demo/logbook.jsonl"
  done
  cat >"$(user_folder)/metrics/demo.toml" <<RECORD
[complete]
issues = ["https://example.invalid/issues/1"]
repo = "$BACKEND"

[[complete.repository]]
name = "backend"
path = "$BACKEND"
issues = ["https://example.invalid/issues/1"]
fold = "https://example.invalid/pull/1"

[[complete.repository]]
name = "frontend"
path = "$FRONTEND"
issues = []
RECORD
  lg beta fixed --goal demo --kind second-opinion --finding F1 --by opus:high --text "fixed after the stop"
  [ "$status" -eq 0 ]
  [ "$output" = "logged fixed for beta" ]
  lg alpha fixed --goal demo --kind second-opinion --finding F1 --by opus:high --text "fixed after the stop"
  [ "$status" -eq 1 ]
  [ "$stderr" = "shipit: goal demo has a half-done completion (metrics/demo.toml): rerun shipit complete demo --confirm before logging a known issue, a fix or a join" ]
}
