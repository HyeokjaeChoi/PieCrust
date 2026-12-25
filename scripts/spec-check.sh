#!/usr/bin/env bash
# Checks a specification in every order of events within a bound: all invariants, that the model
# reaches what it has to reach, and for approval.qnt that every request ends.
# Usage: spec-check.sh <specification>_small | <specification>_large
# Needs QUINT_HOME, see spec-setup.sh.
set -euo pipefail
cd "$(dirname "$0")/.."
quint=$PWD/specs/node_modules/.bin/quint
main=$1
spec=${main%_*}

# Apalache leaves a directory where it runs. Two checks at once would fight over its port.
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
cp specs/*.qnt "$dir"
cd "$dir"

"$quint" typecheck "${spec}_check.qnt"
"$quint" verify --backend tlc --main "$main" --search-observations "${spec}_check.qnt" >log 2>&1 || {
  cat log
  exit 1
}
grep -E '^\[ok\]|distinct states found, 0 states left' log

# Quint ends with 0 also when it did not reach one.
declared() { sed -n 's/^  observation \([A-Za-z]*\) .*/\1/p' "$spec.qnt" | sort; }
reached() { sed -n 's/ was observed$//p' log | sort; }
missing=$(comm -23 <(declared) <(reached))
if [ -n "$missing" ] || [ -z "$(reached)" ]; then
  echo "spec-check: the model never reaches: ${missing:-anything}" >&2
  exit 1
fi
echo "reached: $(reached | tr '\n' ' ')"

# Progress needs the whole graph again, so only in the small model.
if [ "$main" = approval_small ]; then
  "$quint" verify --backend tlc --main "$main" --no-invariant --temporal everyRequestEnds approval_check.qnt >log 2>&1 || {
    cat log
    exit 1
  }
  echo "everyRequestEnds: $(grep '^\[ok\]' log)"
fi
