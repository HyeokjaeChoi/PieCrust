#!/bin/bash
cd "$S6/work/rust" && TRACE_DIR=$1 cargo test --release coverage -- --ignored --nocapture 2>&1 | grep -E 'steps:|of the|missed|fewest'
