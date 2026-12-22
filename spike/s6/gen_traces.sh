#!/bin/bash
# Usage: gen_traces.sh <outdir> <seed> <count>. Same seed, same traces.
# Sample i uses seed + i: keep two seeds at least <count> apart. More than a few
# thousand traces in one call exhaust the memory of Node.
set -euo pipefail
rm -rf "$1"; mkdir -p "$1"
quint run "$(dirname "$0")/spec/approval_replay.qnt" --main approval_replay --step traceStep \
  --seed "$2" --n-threads 1 --max-samples "$3" --n-traces "$3" --max-steps 40 \
  --out-itf "$1/{seq}.itf.json" --verbosity 0
