#!/bin/bash
# Every seeded bug must be found by TLC.
cd "$(dirname "$0")"; out=$(mktemp -d); missed=0
for bug in $(python3 seed_spec_bugs.py spec "$out"); do
  for size in approval_small; do
    quint verify --backend tlc "$out/$bug/approval_check.qnt" --main $size --verbosity 3 > "$out/log" 2>&1
    code=$?
    names=$(for i in $(grep -oE '^  invariant \w+' spec/approval.qnt | cut -d' ' -f4); do
      quint verify --backend tlc "$out/$bug/approval_check.qnt" --main $size --invariant "$i" --verbosity 0 >/dev/null 2>&1 || echo -n "$i "; done)
    echo "$bug exit=$code steps=$(($(grep -c '^State ' "$out/log") - 1)) $(grep -oE 'issue \(.*\)' "$out/log") violates: $names"
    [ $code -eq 1 ] || missed=1
  done
done
exit $missed
