#!/bin/bash
# Writes the named runs, and the ten of 1000 random traces that add the most arms
# of `step`, to rust/traces. The same Quint writes the same files again.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
pool=$(mktemp -d)
"$here/gen_traces.sh" "$pool/random" 1 1000
(cd "$here/rust" && TRACE_DIR=$pool/random CHOSEN=$pool/chosen \
  cargo test --release coverage -- --ignored --nocapture)
mkdir "$pool/named"
quint test "$here/spec/approval_replay.qnt" --main approval_replay --seed 1 --max-samples 1 \
  --out-itf "$pool/named/{test}.itf.json" --verbosity 0
rm -f "$here"/rust/traces/*.itf.json
python3 "$here/pick_traces.py" "$here/rust/traces" "$pool"/named/* $(head -10 "$pool/chosen")
rm -r "$pool"
