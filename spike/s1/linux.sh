#!/usr/bin/env bash
set -u
cd "$(dirname "$0")"
. ./lib.sh
SRC=$PWD
PY=/usr/bin/python3

echo "::group::state of the unmodified image"
info "os=$(. /etc/os-release; echo "$PRETTY_NAME") kernel=$(uname -r) image=${ImageOS:-?}/${ImageVersion:-?}"
for k in kernel.apparmor_restrict_unprivileged_userns kernel.apparmor_restrict_unprivileged_unconfined kernel.unprivileged_userns_clone user.max_user_namespaces; do
  info "$k=$(sysctl -n $k 2>/dev/null || echo absent)"
done
info "lsm=$(cat /sys/kernel/security/lsm)"
info "apparmor_enabled=$(cat /sys/module/apparmor/parameters/enabled) self_label=$(cat /proc/self/attr/current)"
info "bwrap=$(command -v bwrap || echo absent) version=$(bwrap --version 2>/dev/null || echo none)"
info "packages=$(dpkg-query -W bubblewrap apparmor apparmor-profiles 2>/dev/null | tr '\t\n' ' ;')"
command -v bwrap >/dev/null && info "bwrap_mode=$(stat -c '%A %U' "$(command -v bwrap)")"
info "apparmor_loaded_bwrap_profiles=$(sudo grep -iE 'bwrap' /sys/kernel/security/apparmor/profiles | tr '\n' ';')"
info "etc_apparmor_d=$(ls /etc/apparmor.d | grep -iE 'bwrap' | tr '\n' ' ')"
info "extra_profiles=$(ls /usr/share/apparmor/extra-profiles 2>/dev/null | grep -i bwrap | tr '\n' ' ')"
info "unshare_userns_as_user: $(unshare -U -r true 2>&1 && echo ok)"
info "landlock_abi=$($PY -c 'import ctypes;l=ctypes.CDLL(None,use_errno=True);r=l.syscall(444,None,0,1);print(r if r>=0 else "errno %d"%ctypes.get_errno())')"
echo "::endgroup::"

W=$(mktemp -d "${RUNNER_TEMP:-/tmp}/s1.XXXXXX")
WS=$W/ws; mkdir -p "$WS"; echo workspace-ok >"$WS/in.txt"
SECRET=$HOME/s1_secret; echo home-marker >"$SECRET"
OUT=$HOME/s1_outside

$PY probe.py serve-tcp 18111 "$W/tcp-a.log" & S1=$!
$PY probe.py serve-unix "$W/proxy.sock" "$W/proxy.log" & S2=$!
$PY probe.py serve-udp 18333 "$W/udp.log" & S3=$!
trap 'kill $S1 $S2 $S3 2>/dev/null' EXIT
sleep 1

echo "::group::control: same probes with no sandbox"
$PY probe.py write "$W/control_write"; $PY probe.py read "$SECRET"
$PY probe.py tcp 127.0.0.1 18111 control; $PY probe.py tcp 1.1.1.1 443 x | tee "$W/ext.txt"
check "control: host can write, read home, reach loopback" '[ -s "$W/control_write" ] && has "$W/tcp-a.log" control'
check "control: host reaches the internet (1.1.1.1:443 connects)" '! has "$W/ext.txt" "errno=101"'
echo "::endgroup::"

echo "::group::Landlock, unprivileged, image unmodified"
LL="$PY $SRC/landlock.py $WS 18111 --"
$LL $PY probe.py write "$WS/ll_in"
$LL $PY probe.py write "$OUT.ll"
$LL $PY probe.py read "$WS/in.txt"
$LL $PY probe.py read "$SECRET" | tee "$W/ll_read.txt"
$PY probe.py serve-tcp 18222 "$W/tcp-b.log" & S4=$!; sleep 1
$LL $PY probe.py tcp 127.0.0.1 18111 ll-allowed
$LL $PY probe.py tcp 127.0.0.1 18222 ll-denied
$LL $PY probe.py udp 127.0.0.1 18333 ll-udp
sleep 1
check "landlock: workspace write allowed" '[ -s "$WS/ll_in" ]'
check "landlock: write outside workspace denied" '[ ! -e "$OUT.ll" ]'
check "landlock: home read denied" 'has "$W/ll_read.txt" DENIED && ! has "$W/ll_read.txt" home-marker'
check "landlock: allowed TCP port reachable" 'has "$W/tcp-a.log" ll-allowed'
check "landlock: other TCP port denied" '! has "$W/tcp-b.log" ll-denied'
info "landlock: UDP datagram got out: $(has "$W/udp.log" ll-udp && echo yes || echo no)"
kill $S4
echo "::endgroup::"

TRY=(bwrap --unshare-user --unshare-pid --unshare-net --ro-bind / / --proc /proc --dev /dev true)
try_bwrap() { local o; if o=$("${TRY[@]}" 2>&1); then info "bwrap[$1]: WORKS"; return 0; else info "bwrap[$1]: FAILS: $o"; return 1; fi; }
apt_quiet() { sudo apt-get install -y --no-install-recommends "$@" >/dev/null; }

echo "::group::bubblewrap, narrowest fix first"
if command -v bwrap >/dev/null; then
  try_bwrap unmodified && FIX=none || FIX=needed
else
  info "bwrap[unmodified]: binary not on image"
  sudo apt-get update -qq
  apt-cache policy bubblewrap apparmor apparmor-profiles
  apt_quiet bubblewrap
  info "installed $(bwrap --version) from the Ubuntu archive, $(dpkg-query -W bubblewrap | tr '\t' ' ')"
  try_bwrap "package installed, no profile change" && FIX=install || FIX=needed
fi
if [ "$FIX" = needed ]; then
  P=/usr/share/apparmor/extra-profiles/bwrap-userns-restrict
  [ -f $P ] || { sudo apt-get update -qq; apt-cache policy apparmor apparmor-profiles; apt_quiet apparmor-profiles; }
  info "profile_from=$(dpkg -S $P 2>&1)"
  grep -vE '^\s*(#|$)' $P
  sudo install -m 0644 $P /etc/apparmor.d/bwrap-userns-restrict
  sudo apparmor_parser -r /etc/apparmor.d/bwrap-userns-restrict
  try_bwrap "after loading bwrap-userns-restrict"
fi
check "bwrap: user+pid+net namespaces work" 'try_bwrap final'
info "sysctl restrict_unprivileged_userns after fix=$(sysctl -n kernel.apparmor_restrict_unprivileged_userns 2>/dev/null || echo absent)"
info "unshare_userns_as_user after fix: $(unshare -U -r true 2>&1 && echo ok)"
echo "::endgroup::"

# Private root: only system dirs, the workspace and the probe. No home, no host /run.
BW=(bwrap --unshare-user --unshare-pid --unshare-net --die-with-parent --new-session
  --ro-bind /usr /usr --ro-bind /etc /etc
  --symlink usr/bin /bin --symlink usr/sbin /sbin --symlink usr/lib /lib --symlink usr/lib64 /lib64
  --proc /proc --dev /dev --tmpfs /tmp
  --ro-bind "$SRC" /s1 --bind "$WS" "$WS")

echo "::group::bwrap denials with paired allows"
"${BW[@]}" $PY /s1/probe.py write "$WS/bw_in"
"${BW[@]}" $PY /s1/probe.py write "$OUT.bw"
"${BW[@]}" $PY /s1/probe.py write /etc/s1_outside
"${BW[@]}" $PY /s1/probe.py read "$WS/in.txt" | tee "$W/bw_allow.txt"
"${BW[@]}" $PY /s1/probe.py read "$SECRET" | tee "$W/bw_read.txt"
"${BW[@]}" $PY /s1/probe.py tcp 127.0.0.1 18111 bw-direct
"${BW[@]}" $PY /s1/probe.py tcp 1.1.1.1 443 x | tee "$W/bw_ext.txt"
check "bwrap: workspace write allowed" '[ -s "$WS/bw_in" ]'
check "bwrap: write outside workspace has no effect on host" '[ ! -e "$OUT.bw" ] && [ ! -e /etc/s1_outside ]'
check "bwrap: workspace read allowed" 'has "$W/bw_allow.txt" workspace-ok'
check "bwrap: home read denied" 'has "$W/bw_read.txt" DENIED && ! has "$W/bw_read.txt" home-marker'
check "bwrap: host loopback unreachable" '! has "$W/tcp-a.log" bw-direct'
check "bwrap: internet unreachable" 'has "$W/bw_ext.txt" DENIED'

# One way out: the host socket bound into the sandbox plus a forwarder inside the netns.
"${BW[@]}" --bind "$W/proxy.sock" /tmp/proxy.sock --setenv http_proxy http://127.0.0.1:18080 /usr/bin/sh -c \
  "$PY /s1/probe.py forward 18080 /tmp/proxy.sock & sleep 1; curl -sS -m 5 --noproxy '' http://origin.invalid/through-proxy" | tee "$W/curl.txt"
check "bwrap: curl in netns reaches the one host proxy" 'has "$W/proxy.log" "GET http://origin.invalid/through-proxy" && has "$W/curl.txt" pong'

# kill-on-close: kill the launcher's parent, a detached descendant must stop
bash -c '"$@" & wait' _ "${BW[@]}" $PY /s1/probe.py heartbeat "$WS/hb" & K=$!
sleep 2
check "bwrap: detached descendant is running" 'growing "$WS/hb"'
kill -9 $K
check "bwrap: detached descendant dies with the parent (pid ns + die-with-parent)" 'frozen "$WS/hb"'
echo "::endgroup::"

echo "::group::why --ro-bind / / is not enough"
if [ -S /run/docker.sock ]; then
  PING='import socket;s=socket.socket(socket.AF_UNIX);s.connect("/run/docker.sock");s.sendall(b"GET /_ping HTTP/1.0\r\n\r\n");print(s.recv(200).split(b"\r\n")[0].decode())'
  info "ro-bind / / + unshare-net, docker.sock: $(bwrap --unshare-user --unshare-pid --unshare-net --ro-bind / / --proc /proc --dev /dev $PY -c "$PING" 2>&1 | tail -1)"
  info "private root, docker.sock: $("${BW[@]}" $PY -c "$PING" 2>&1 | tail -1)"
else
  info "no docker.sock on this image"
fi
echo "::endgroup::"
rm -f "$SECRET"
summary
