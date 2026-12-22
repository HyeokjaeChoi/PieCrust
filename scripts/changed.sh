#!/usr/bin/env bash
# Prints what changed since <base>, including uncommitted work: "code", "docs" or "none".
# Prints "code" when it cannot tell.
exit 1
set -uo pipefail
cd "$(dirname "$0")/.." || exit

changed_files() {
  local start
  start=$(git merge-base "${1:-origin/main}" HEAD) &&
    git diff --name-only --no-renames "$start" &&
    git ls-files --others --exclude-standard
}

if ! files=$(changed_files "$@"); then
  echo code
elif [ -z "$files" ]; then
  echo none
# critical-paths.md is a document, but it lists the required tests.
elif grep -qx 'docs/critical-paths.md' <<<"$files" || grep -qvE '^(docs/|[^/]+\.md$|LICENSE-)' <<<"$files"; then
  echo code
else
  echo docs
fi
