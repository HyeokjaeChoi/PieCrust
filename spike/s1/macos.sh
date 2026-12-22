#!/usr/bin/env bash
set -u
cd "$(dirname "$0")"
. ./lib.sh
SRC=$(pwd -P)
PY=$($(command -v python3) -c 'import os,sys;print(os.path.realpath(sys.executable))')
info "os=$(sw_vers -productVersion) build=$(sw_vers -buildVersion) kernel=$(uname -r) arch=$(uname -m) image=${ImageOS:-?}/${ImageVersion:-?}"
info "sandbox-exec=$(command -v sandbox-exec) python=$PY"

W=$(cd "$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/s1.XXXXXX")" && pwd -P)
WS=$W/ws; mkdir -p "$WS"; echo workspace-ok >"$WS/in.txt"
SECRET=$HOME/s1_secret; echo home-marker >"$SECRET"
OUT=$HOME/s1_outside
rm -f "$OUT"*

"$PY" probe.py serve-tcp 18111 "$W/tcp-a.log" & S1=$!
"$PY" probe.py serve-tcp 18222 "$W/tcp-b.log" & S2=$!
trap 'kill $S1 $S2 2>/dev/null' EXIT
sleep 1

cat >"$W/p.sb" <<SB
(version 1)
(deny default)
(allow process-exec* process-fork)
(allow signal (target same-sandbox))
(allow sysctl-read)
(allow file-read*)
(deny file-read* (subpath "$HOME"))
(allow file-read* (subpath "$WS") (subpath "$SRC"))
(allow file-write* (subpath "$WS") (literal "/dev/null"))
(allow network-outbound (remote ip "localhost:18111"))
SB
cat "$W/p.sb" | sed "s|$HOME|\$HOME|g"
SB=(sandbox-exec -f "$W/p.sb" "$PY" probe.py)

echo "::group::control: no sandbox"
"$PY" probe.py write "$W/control_write"; "$PY" probe.py read "$SECRET"
"$PY" probe.py tcp 127.0.0.1 18222 control
"$PY" probe.py tcp 1.1.1.1 443 x | tee "$W/ext.txt"
check "control: host can write, read home, reach both loopback ports" '[ -s "$W/control_write" ] && has "$W/tcp-b.log" control'
check "control: host reaches the internet" '! has "$W/ext.txt" DENIED'
echo "::endgroup::"

echo "::group::denials with paired allows"
"${SB[@]}" write "$WS/in_write"
"${SB[@]}" write "$OUT"
"${SB[@]}" read "$WS/in.txt" | tee "$W/allow.txt"
"${SB[@]}" read "$SECRET" | tee "$W/read.txt"
"${SB[@]}" tcp 127.0.0.1 18111 sb-allowed
"${SB[@]}" tcp 127.0.0.1 18222 sb-denied
"${SB[@]}" tcp 1.1.1.1 443 x | tee "$W/sb_ext.txt"
check "workspace write allowed" '[ -s "$WS/in_write" ]'
check "write outside workspace denied" '[ ! -e "$OUT" ]'
check "workspace read allowed" 'has "$W/allow.txt" workspace-ok'
check "home read denied" 'has "$W/read.txt" DENIED && ! has "$W/read.txt" home-marker'
check "allowed loopback port reachable" 'has "$W/tcp-a.log" sb-allowed'
check "other loopback port denied" '! has "$W/tcp-b.log" sb-denied'
check "internet denied" 'has "$W/sb_ext.txt" DENIED'
echo "::endgroup::"

persist_run() { # $1=label, rest = launcher prefix
  local label=$1; shift
  rm -f "$WS/hb" "$WS/who" "$OUT"; : >"$W/tcp-a.log"; : >"$W/tcp-b.log"
  "$@" "$PY" probe.py persist "$WS" "$OUT" 18111 18222 >"$W/persist-$label.log" 2>&1 & P=$!
  sleep 3
  kill -9 $P; wait $P 2>/dev/null
  info "$label: killed parent $P with SIGKILL"
  : >"$W/tcp-a.log"; : >"$W/tcp-b.log"; rm -f "$OUT"
  sleep 3
  read -r GPID GPPID <"$WS/who"
  info "$label: detached descendant pid=$GPID ppid=$GPPID; its last attempts:"
  tail -3 "$W/persist-$label.log"
}

echo "::group::control: detached descendant, no sandbox"
persist_run control env
check "control: detached descendant survives and writes outside" '[ -s "$OUT" ]'
check "control: detached descendant reaches the denied port" 'has "$W/tcp-b.log" denied'
kill -9 $GPID 2>/dev/null
echo "::endgroup::"

echo "::group::sandboxed: detached descendant after parent SIGKILL"
persist_run sandboxed sandbox-exec -f "$W/p.sb"
check "descendant survived the SIGKILL and was reparented (ppid=1)" '[ "$GPPID" = 1 ] && growing "$WS/hb"'
check "after kill: write outside still denied" '[ ! -e "$OUT" ]'
check "after kill: other port still denied" '! has "$W/tcp-b.log" denied'
check "after kill: allowed port still reachable" 'has "$W/tcp-a.log" allowed'
info "kill-on-close: none; the descendant is still alive"
kill -9 $GPID 2>/dev/null
echo "::endgroup::"
rm -f "$SECRET" "$OUT"
summary
