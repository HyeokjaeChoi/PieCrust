#!/bin/zsh
# Usage: bound.sh <module of spec/bounds.qnt> [timeout]: states and time with TLC.
. ${0:a:h}/env.sh
cd ${0:a:h}; log=out/$1.log
timeout ${2:-500} quint verify --backend tlc spec/bounds.qnt --main $1 --verbosity 3 > $log 2>&1
echo "$1 exit=$? $(grep -E 'distinct states found, 0 states' $log) $(grep -oE 'graph search is [0-9]+' $log) $(grep -oE '(ok|violation)\].*' $log)"
[[ -z $(grep 'found, 0 states' $log) ]] && grep Progress $log | tail -1
