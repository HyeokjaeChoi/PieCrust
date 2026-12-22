#!/bin/bash
# Usage: model_check.sh [approval_small|approval_large]
# Checks every invariant in every reachable state, and that every observation is reachable.
set -euo pipefail
cd "$(dirname "$0")"
report=$(mktemp -d)/report.json
quint verify --backend tlc --main "${1:-approval_small}" --search-observations --out "$report" spec/approval_check.qnt
# Quint exits with 0 when an observation is never reached, so compare the names.
node -e '
  const fs = require("fs");
  const report = JSON.parse(fs.readFileSync(process.argv[1]));
  const names = kind => [...fs.readFileSync("spec/approval.qnt", "utf8").matchAll(new RegExp(`^  ${kind} (\\w+)`, "gm"))].map(m => m[1]);
  const last = name => name.split("::").at(-1);
  const missing = [
    ...names("invariant").filter(name => !report.invariants.map(last).includes(name)),
    ...names("observation").filter(name => !report.reached.map(last).includes(name)),
  ];
  if (names("invariant").length === 0 || names("observation").length === 0 || missing.length > 0) {
    console.error("not checked or not reachable:", missing);
    process.exit(1);
  }
  console.log(`${names("invariant").length} invariants hold; ${names("observation").length} observations reached`);
' "$report"
