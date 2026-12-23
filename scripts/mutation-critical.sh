#!/usr/bin/env bash
# Fails if a mutant of the policy lines changed since <base> survives.
# Usage: mutation-critical.sh <base> <part, such as 0/10>
# For CI. Mutants run changed code, so do not run it on your own machine once policy guards real files.
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/toolchain.sh
base=$1
part=$2
src=crates/policy/src

changed=$(git diff --name-only --no-renames "$base" HEAD -- \
  crates/policy Cargo.toml Cargo.lock rust-toolchain.toml .cargo .config scripts/mutation-critical.sh)
if [ -z "$changed" ]; then
  echo "mutation: policy is unaffected, no mutants to run"
  exit 0
fi

# --in-diff sees only changed code. Weaker tests or another setup can let any mutant through, so
# those run the whole crate.
tests_in() { git show "$1:$2" 2>/dev/null | sed -n '/#\[cfg(test)\]/,$p'; }
whole=
while read -r file; do
  case "$file" in
    "$src"/*tests*) whole=$file ;;
    "$src"/*.rs) [ "$(tests_in "$base" "$file")" = "$(tests_in HEAD "$file")" ] || whole=$file ;;
    *) whole=$file ;;
  esac
done <<<"$changed"

count() { cargo mutants --package piecrust-policy --list "$@" | wc -l; }
diff=$(mktemp)
git diff --no-renames "$base" HEAD -- "$src" >"$diff"
set -- --in-diff "$diff"
# No mutant in the changed lines also covers a test module that the check above does not know.
if [ -n "$whole" ] || [ "$(count "$@")" -eq 0 ]; then
  echo "mutation: running the whole crate${whole:+ because $whole changed}"
  set --
  if [ "$(count)" -eq 0 ]; then
    echo "mutation: policy has no mutants at all" >&2
    exit 1
  fi
fi
all=$(count "$@")
# In turn and not in slices, so that a file with slow mutants is spread over the parts.
set -- "$@" --shard "$part" --sharding round-robin
echo "mutation: part $part has $(count "$@") of $all mutants"
# One failing test decides, so the rest of the suite does not run.
cargo mutants --package piecrust-policy --jobs 2 --output target "$@" -- --fail-fast
