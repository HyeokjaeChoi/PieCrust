#!/bin/bash
# Usage: mutants.sh <absolute trace dir>
export PATH=$S6/tools/cargo/bin:$PATH TRACE_DIR=$1
cd "$S6/work/rust" && cargo mutants --no-shuffle -f src/approval.rs -o "$S6/work/out/mutants" 2>&1 | grep -E 'MISSED|tested|TIMEOUT|rror|FAILED'
