#!/usr/bin/env bash
# Runs every Linux check. Also used inside WSL2.
cd "$(dirname "$0")"; . /etc/os-release; echo "$PRETTY_NAME $(uname -r) ${ImageOS:-}/${ImageVersion:-} node $(node -v) $(bwrap --version) $(git --version) user=$(id -un)"
echo "apparmor userns restriction: $(cat /proc/sys/kernel/apparmor_restrict_unprivileged_userns 2>/dev/null || echo none)"
[ -d node_modules ] || npm ci --ignore-scripts --no-audit --no-fund | tail -1
f=0; for t in ${*:-cycle deny git rest}; do echo "##### $t"; timeout 900 python3 -u lx_$t.py 2>&1 || { f=1; echo "##### $t FAILED"; }; done; exit $f
