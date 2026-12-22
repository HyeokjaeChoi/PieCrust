#!/bin/zsh
# Usage: tlc.sh <spec.qnt> <outdir> [extra TLC args]. Runs TLC directly, to see counts and coverage.
set -e
. ${0:a:h}/env.sh
spec=${1:a}; out=$2; shift 2
rm -rf $out; mkdir -p $out; cd $out
name=${spec:t:r}
# To a file, not a pipe: quint 0.35.0 cuts piped output at 64 KiB.
quint compile --target tlaplus $spec > all.txt 2>compile.err
sed -n '/^---.*MODULE/,$p' all.txt > $name.tla
{ echo "INIT q_init"; echo "NEXT q_step"; grep -oE '^ *invariant [A-Za-z]+' $spec | sed -E 's/^ *invariant /INVARIANT /'; } > $name.cfg
java -XX:+UseParallelGC -Xmx8G -Xss515m -cp $QUINT_HOME/apalache-dist-0.62.4/apalache/lib/apalache.jar \
  tlc2.TLC -deadlock -workers auto -noGenerateSpecTE -metadir ./states "$@" $name.tla > tlc.log 2>&1
