#!/usr/bin/env bash
# Prints what changed since <base>, including uncommitted work: "gui", "code", "docs" or "none".
# "gui" is code that the GUI is built from. It takes minutes, so the everyday gate leaves it out
# of other changes. Prints "gui", which checks the most, when it cannot tell.
set -uo pipefail
cd "$(dirname "$0")/.." || exit

changed_files() {
  local start
  start=$(git merge-base "${1:-origin/main}" HEAD) &&
    git diff --name-only --no-renames "$start" &&
    git ls-files --others --exclude-standard
}

if ! files=$(changed_files "$@"); then
  echo gui
elif [ -z "$files" ]; then
  echo none
elif grep -qE '^(apps/gui/|crates/(core|policy|testkit)/|Cargo\.(toml|lock)$|rust-toolchain\.toml$)' <<<"$files"; then
  echo gui
# critical-paths.md is a document, but it lists the required tests.
elif grep -qx 'docs/critical-paths.md' <<<"$files" || grep -qvE '^(docs/|[^/]+\.md$|LICENSE-)' <<<"$files"; then
  echo code
else
  echo docs
fi
