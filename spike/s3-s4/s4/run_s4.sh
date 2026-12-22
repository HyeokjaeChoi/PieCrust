#!/bin/sh
# Every S4 check that stays on this machine, about 4 minutes. Output in ../out. Real GitHub: python3 -u s4_github.py 420 (spike branch only).
cd "$(dirname "$0")" && for t in git_local abortpush channel llm hostcmd; do echo "== $t"; python3 -u s4_$t.py > ../out/s4_$t.txt 2>../out/s4_$t.err; echo "exit $?"; done; grep -h -E "^FAIL|^failed" ../out/s4_*.txt
