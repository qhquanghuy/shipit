#!/usr/bin/env bats

bats_require_minimum_version 1.5.0
load helpers

# The size of the production Rust (src/**/*.rs, test code left out) has a limit, so that code does
# not grow by habit. The limit is about 3% above the size after the cut of the isolated-maker code.
# To raise it, change LIMIT in its own commit and give the reason in the commit message: the owner
# decides, never the tool that wants the lines.
LIMIT=27770

# production_lines_of <file>: the lines of a file that are not test code. A file that starts with
# #![cfg(test)] has none. Of an item marked #[cfg(test)] nothing counts: a block (a module) up to
# its closing brace alone at the start of a line, any other item up to its line that ends in ;
# (the attribute lines between the mark and the item are skipped too).
production_lines_of() {
  awk '
    /^#!\[cfg\(test\)\]/ { n = 0; exit }
    mode == "attr" { if ($0 ~ /\]$/) mode = "head"; next }
    mode == "head" {
      if ($0 ~ /^#\[/) { if ($0 !~ /\]$/) mode = "attr"; next }
      if ($0 ~ /\{$/) mode = "block"; else if ($0 ~ /;$/) mode = ""
      next
    }
    mode == "block" { if ($0 == "}") mode = ""; next }
    /^#\[cfg\(test\)\]$/ { mode = "head"; next }
    { n++ }
    END { print n + 0 }
  ' "$1"
}

production_lines() {
  local file
  while IFS= read -r file; do
    production_lines_of "$file"
  done < <(find "$SHIPIT_SRC/src" -name '*.rs' | sort) | awk '{ total += $1 } END { print total + 0 }'
}

@test "size: the production Rust is within its limit" {
  local lines
  lines=$(production_lines)
  if ((lines > LIMIT)); then
    echo "production Rust is $lines lines, over the limit of $LIMIT lines."
    echo "Cut code, or raise LIMIT in tests/size.bats on purpose: the owner decides, and the raise is its own commit with the reason."
    return 1
  fi
}

@test "size: test code is not counted" {
  local file="$BATS_TEST_TMPDIR/a.rs"
  printf '%s\n' 'fn one() {}' '#[cfg(test)]' 'use crate::x;' 'fn two() {' '}' \
    '#[cfg(test)]' '#[expect(' '    dead_code,' ')]' 'mod tests {' '    fn t() {}' '    let s = "' ';' '}' \
    'fn three() {}' >"$file"
  [ "$(production_lines_of "$file")" -eq 4 ]
  printf '%s\n' '#![cfg(test)]' 'fn helper() {}' >"$file"
  [ "$(production_lines_of "$file")" -eq 0 ]
}
