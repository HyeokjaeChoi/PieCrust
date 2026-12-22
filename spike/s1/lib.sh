# shared by linux.sh and macos.sh
FAILS=0
info() { echo "INFO $*"; }
check() { # check "name" 'condition evaluated outside the sandbox'
  if eval "$2"; then echo "RESULT PASS $1"; else echo "RESULT FAIL $1"; FAILS=$((FAILS + 1)); fi
}
has() { grep -q -- "$2" "$1" 2>/dev/null; }
lines() { if [ -f "$1" ]; then wc -l <"$1" | tr -d ' '; else echo 0; fi; }
growing() { local a; a=$(lines "$1"); sleep 2; [ "$(lines "$1")" -gt "$a" ]; }
frozen() { local a; sleep 1; a=$(lines "$1"); sleep 2; [ "$(lines "$1")" -eq "$a" ]; }
summary() { echo "SUMMARY failed=$FAILS"; [ "$FAILS" -eq 0 ]; }
