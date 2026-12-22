#!/bin/sh
# Every S3 check, about 4 minutes. Needs ../pi installed (see m0_s3.md). Output in ../out.
cd "$(dirname "$0")" && for t in cycle deny git gitmin ports orphans optional tools measure; do echo "== $t"; python3 -u s3_$t.py > ../out/$t.txt 2>../out/$t.err; echo "exit $?"; done
python3 -u s3_git.py --open > ../out/git_open.txt; grep -h -E "^FAIL|of [0-9]+ pass" ../out/cycle.txt ../out/deny.txt ../out/git.txt ../out/git_open.txt
