#!/usr/bin/env bash
# Rules that rustc, clippy and cargo-deny cannot express. Needs no Rust toolchain.
#   check-repo-rules.sh         checks the files
#   check-repo-rules.sh tests   checks the test names in `cargo nextest list` output on stdin.
#                               With `without-gui` it does not ask for those of the GUI.
set -euo pipefail
cd "$(dirname "$0")/.."

failed=0
fail() {
  echo "repo rule: $1" >&2
  failed=1
}
# grep that finds nothing is fine; grep that breaks stops the script.
find_lines() { grep "$@" || [ $? -eq 1 ]; }
files() { git ls-files -co --exclude-standard "$@"; }

if [ "${1:-}" = tests ]; then
  case "$(uname -s)" in
    Darwin) os=macos ;;
    Linux) os=linux ;;
    *) os=windows ;;
  esac
  found=$(tr -d '\r' | sed -E 's/.*(::| )//')
  required=$(sed -nE 's/^\| CP-[0-9]{2} \| `([a-z0-9_]+)` \| (all|'$os') \|$/\1/p' docs/critical-paths.md)
  if [ "${2:-}" = without-gui ]; then
    # Those of the GUI are the ones that only its files define. One that no file defines stays.
    tests_in() { git grep --untracked -hoE 'fn [a-z0-9_]+' -- "$@" | sort -u; }
    of_gui=$(comm -23 <(tests_in 'apps/gui/*.rs') <(tests_in '*.rs' ':!apps/gui') | cut -d' ' -f2)
    required=$(find_lines -vxF "$of_gui" <<<"$required")
  fi
  [ -n "$required" ] || fail "docs/critical-paths.md requires no test on $os"
  # A row that does not parse would drop its test without a word.
  bad=$(find_lines -E '^\| CP-[0-9]+ \| *`' docs/critical-paths.md |
    find_lines -vE '^\| CP-[0-9]{2} \| `[a-z0-9_]+` \| (all|macos|linux|windows) \|$')
  [ -z "$bad" ] || fail "unreadable row in docs/critical-paths.md: $bad"
  for name in $required; do
    grep -qx "$name" <<<"$found" || fail "required test is missing: $name"
  done
  bad=$(find_lines -vE '^(cp[0-9]{2}|issue_[0-9]+|budget)_' <<<"$found")
  [ -z "$bad" ] || fail "test names must start with cpNN_, issue_N_ or budget_: $(tr '\n' ' ' <<<"$bad")"
  exit $failed
fi

# ban <perl regex> <message>: no Rust file may match. An attribute may span lines.
ban() {
  local hits
  hits=$(files -z '*.rs' | BANNED=$1 xargs -0 perl -0777 -ne '
    while (/$ENV{BANNED}/gm) { print " $ARGV:", 1 + (substr($_, 0, $-[0]) =~ tr/\n//) }')
  [ -z "$hits" ] || fail "$2:$hits"
}
attribute='#!?\s*\[[^\]]*'
groups='warnings|unused|future_incompatible|let_underscore|nonstandard_style|clippy::(?:all|cargo|complexity|correctness|nursery|pedantic|perf|restriction|style|suspicious|allow_attributes\w*)'

[ -n "$(files '*.rs')" ] || fail "found no Rust files to check"
ban "$attribute"'\ballow\s*\(' "use #[expect(lint, reason = \"...\")], not allow"
ban "$attribute"'\b(?:expect|warn)\s*\([^\]]*\b(?:'"$groups"')\s*[,)]' "name one lint, not a group"
ban '\bcfg(?:_attr)?\s*!?\s*\([^\]]*\bclippy\b(?!::)' "do not hide code from clippy"
# Two crates lower the lint for one module each, with exactly these lines.
unsafe_roots='crates/sandbox/src/lib.rs #[expect(unsafe_code, reason = "calls the OS to confine and end processes")]
crates/testkit/src/lib.rs #[expect(unsafe_code, reason = "counts allocations")]'
ban '^(?!#!\[forbid\(unsafe_code\)\]$|#\[expect\(unsafe_code, reason = "(?:calls the OS to confine and end processes|counts allocations)"\)\]$).*\bunsafe_code\b' "the unsafe_code lint may only be forbidden"
others=$(files -z '*.rs' | ROOTS=$unsafe_roots xargs -0 perl -ne '
  BEGIN { %roots = map { ("$_\n" => 1) } split /\n/, $ENV{ROOTS} }
  print " $ARGV:$." if /^#\[expect\(unsafe_code/ && !$roots{"$ARGV $_"}; close ARGV if eof')
[ -z "$others" ] || fail "this file may not lower the unsafe_code lint:$others"
ban '#\s*\[\s*(?:cfg_attr\s*\([^\]]*\b)?ignore\b' "do not skip tests"
ban '\bmutants::' "name mutation exceptions in .cargo/mutants.toml"

for root in $(files 'crates/*/src/lib.rs' 'crates/*/src/main.rs' 'apps/*/src/lib.rs' 'apps/*/src/main.rs'); do
  grep -q "^$root " <<<"$unsafe_roots" || grep -qx '#!\[forbid(unsafe_code)\]' "$root" || fail "$root lacks #![forbid(unsafe_code)]"
done

# A crate's own clippy.toml replaces the root file, so it must repeat every root entry.
entries=$(grep '^  { path = ' clippy.toml) || fail "clippy.toml has no entries"
# The pure crates also ban files, processes and sockets there, and the apps files and sockets.
for crate in crates/policy crates/core crates/pi crates/protocol apps/acp apps/gui apps/headless apps/tui; do
  [ -f "$crate/clippy.toml" ] || fail "$crate/clippy.toml is missing"
done
for config in $(files '*clippy.toml'); do
  case "$config" in
    clippy.toml) ;;
    *.clippy.toml) fail "$config: name it clippy.toml" ;;
    *)
      missing=$(find_lines -vxFf "$config" <<<"$entries")
      [ -z "$missing" ] || fail "$config lacks these root entries:
$missing"
      ;;
  esac
done

# Any other setting could narrow the mutation run. The ceiling only goes down.
ceiling=0
exceptions=$(find_lines -vE '^(#.*|test_tool = "nextest"|additional_cargo_args = \["--locked"\]|exclude_re = \[|\])$' .cargo/mutants.toml)
bad=$(find_lines -vE "^  '[^']+', # .+" <<<"$exceptions")
[ -z "$bad" ] || fail "unexpected line in .cargo/mutants.toml: $bad"
[ -z "$exceptions" ] || [ "$(wc -l <<<"$exceptions")" -le "$ceiling" ] || fail "more than $ceiling mutation exceptions"

# Every ADR says which tests hold its decisions, or that none does.
# This proves that the link exists, not that the text is true.
defined=$(files -z '*.rs' | xargs -0 perl -ne 'print "$1\n" if /\bfn\s+((?:cp[0-9]{2}|issue_[0-9]+|budget)_\w+)\s*[(<]/')
adrs=$(files 'docs/adr/*.md')
[ -n "$adrs" ] || fail "found no ADR to check"
for adr in $adrs; do
  section=$(sed -nE '/^## (Tests|검사)\r*$/,/^## /p' "$adr")
  named=$(find_lines -oE '\b(cp[0-9]+|issue_[0-9]+|budget)_[a-z0-9_]+' <<<"$section")
  [ -n "$named" ] || grep -qE '(No test|검사 없음): ' <<<"$section" || fail "$adr has no section '## Tests' with a test name or 'No test: '"
  # One grep for all names: a process for each took minutes on Windows.
  for name in $(find_lines -vxFf <(echo "$defined") <<<"$named"); do
    fail "$adr names a test that does not exist: $name"
  done
done

# git ignores a hook that is not executable.
for script in .githooks/pre-commit .githooks/pre-push scripts/gate.sh; do
  case "$(git ls-files -s "$script")" in
    100755*) ;;
    *) fail "$script is not committed as executable" ;;
  esac
done

# A CI job that ci-required does not wait for can fail unnoticed.
ci=.github/workflows/ci.yml
jobs=$(sed -n '/^jobs:/,$s/^  \([a-z-]*\):$/\1/p' "$ci" | grep -vx ci-required | sort)
needs=$(sed -n '/^  ci-required:/,$s/^    needs: \[\(.*\)\]$/\1/p' "$ci" | tr -d ' ' | tr ',' '\n' | sort)
[ -n "$jobs" ] && [ "$jobs" = "$needs" ] || fail "ci-required in $ci must need every other job"

exit $failed
