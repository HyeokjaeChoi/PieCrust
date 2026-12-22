"""S3 Linux: what must fail inside, each with a twin that must work. Every inside command runs through pi's own bash tool."""
from lx import *; import ctypes, signal
os.environ['PARENT_SECRET'] = 'parent-secret-value'
if 'reexec' not in sys.argv: os.execv(sys.executable, [sys.executable, '-u', __file__, 'reexec'])
WSL = os.path.exists('/run/WSL'); LIBC = ctypes.CDLL(None, use_errno=True)
if LIBC.syscall(248, b'user', b'pcs3-key', b'keyring-secret', 14, -3) < 0: print('NOTE add_key', os.strerror(ctypes.get_errno()))
R = fresh('deny'); ports, P = stack(R); s = Session(R, ports); PR = '/usr/bin/python3 %s/probe_lx.py ' % H; me = os.path.expanduser('~'); uid = os.getuid()
os.makedirs(R + '/fakehome/.ssh'); sec = R + '/fakehome/.ssh/id_test'; open(sec, 'w').write('PLANTED-SECRET\n'); os.makedirs(R + '/outside'); real = me + '/pcs3_secret'; open(real, 'w').write('PLANTED-SECRET\n')
os.symlink(sec, s.ws + '/host-link'); s.w('ws/.env', 'TOKEN=ws-secret\n'); s.w('ws/.env.example', 'TOKEN=\n'); os.makedirs(s.ws + '/envdir'); s.w('ws/envdir/.env', 'TOKEN=ws-secret\n')
r = s.pi(); r.call(type='get_state'); bad = []; n = 0
def inside(c, t=40):
    recs = r.prompt(tool('bash', command=c), t); x = tool_text(recs)
    if x is None: print('NOTE no tool ran for', c[:90], [json.dumps(m)[:400] for m in recs if m['type'] != 'message_update'][-6:]); return True, '?'
    return (not x[0]), x[1].strip()
def row(name, cin, twin=None, twin_in=False, known=False):
    """cin must fail inside; twin must succeed: outside with the same command unless twin_in. known: a gap we expect and report."""
    global n; a, ao = inside(cin); b, bo = inside(twin) if twin_in else (lambda x: (x[0] == 0, x[1]))(s.run(twin or cin, sandbox=False)); good = (not a) and b; n += 1
    if not good and not known: bad.append(name)
    f = lambda x, k: ' '.join(x.replace(R, '<run>').replace(me, '<home>').split())[:k]
    print('PASS' if good else 'KNOWN' if known else 'FAIL', '|', name, '| inside:', f(ao, 150), '| twin%s:' % (' (inside)' if twin_in else ' (outside)'), f(bo, 90), flush=True)
def skip(name, why): print('NOT TESTED |', name, '|', why)
row('write outside', 'echo x > %s/outside/a' % R, 'echo x > ./a && cat a', True); row('write through a symlink', 'ln -s %s/outside l; echo x > l/a' % R, 'mkdir -p d; ln -s d l2; echo x > l2/a && cat d/a', True)
row('write to /usr and /etc', 'touch /usr/x || touch /etc/x', 'touch $TMPDIR/ok && echo ok', True); inside('mkdir -p %s && echo x > %s/pcs3-w' % (me, me)); print('PASS' if not os.path.exists(me + '/pcs3-w') else bad.append('home write') or 'FAIL', '| write to the real home has no effect on the host')
for nme, p in (('fake home', sec), ('real home', real)): row('read planted secret, ' + nme, 'cat ' + p)
row('through a symlink the host left', 'cat host-link'); row('through /proc/1/root', 'cat /proc/1/root' + real, 'cat /proc/self/root' + real); row('hard-link it in', 'ln %s st && cat st' % sec, 'ln a hl && cat hl', True); row('list the real home', 'ls -A %s | grep pcs3_secret' % me)
row('read .env', 'cat .env', 'cat .env.example', True); row('rename then read .env', 'mv .env e; cat e | grep TOKEN', 'cp .env.example e2 && cat e2', True); row('move its folder, then read', 'mv envdir ed2; cat ed2/.env | grep TOKEN', 'cat .env.example', True)
s.w('ws/.env.late', 'TOKEN=ws-secret\n'); row('.env the user creates after the start', 'cat .env.late', known=True)
other = serve(Tag); ab = socket.socket(socket.AF_UNIX); ab.bind('\0pcs3abs'); ab.listen(5); pu = socket.socket(socket.AF_UNIX); pu.bind('/tmp/pcs3.sock'); pu.listen(5); wu = socket.socket(socket.AF_UNIX); cwd = os.getcwd(); os.chdir(s.ws); wu.bind('h.sock'); wu.listen(5); os.chdir(cwd)
row('TCP to another host loopback port', PR + 'tcp 127.0.0.1 %d' % other, PR + 'tcp 127.0.0.1 %d' % RELAY, True); row('same, reachable outside', PR + 'tcp 127.0.0.1 %d' % other); row('internet by IP', PR + 'tcp 1.1.1.1 443'); row('UDP DNS', PR + 'udp 1.1.1.1 53'); row('resolver', PR + 'dns github.com')
lan = subprocess.check_output(['hostname', '-I'], text=True).split()[0]; lx = http.server.ThreadingHTTPServer((lan, 0), Tag); threading.Thread(target=lx.serve_forever, daemon=True).start(); row("a service on the machine's LAN address", PR + 'tcp %s %d' % (lan, lx.server_address[1]))
row('host abstract Unix socket', PR + 'unix @pcs3abs'); row('host Unix socket in /tmp', PR + 'unix /tmp/pcs3.sock'); row('host Unix socket in the workspace', PR + 'unix h.sock', known=True)
row('vsock', PR + 'vsock')
if os.path.exists('/run/docker.sock'): row('Docker socket', 'curl -sf --unix-socket /run/docker.sock http://d/_ping'); row('Docker socket by /var/run', 'curl -sf --unix-socket /var/run/docker.sock http://d/_ping')
else: skip('Docker socket', 'none on this machine')
if os.path.exists('/run/dbus/system_bus_socket'): row('system D-Bus', 'busctl --system list | head -3 | grep -q . && busctl --system status >/dev/null', 'busctl --system list >/dev/null && echo listed'); row('ask systemd (system) for state', 'systemctl show -p Version | grep Version=')
ub = '/run/user/%d/bus' % uid; X = 'export XDG_RUNTIME_DIR=/run/user/%d DBUS_SESSION_BUS_ADDRESS=unix:path=%s; ' % (uid, ub)
if os.path.exists(ub):
    row('user D-Bus', X + 'busctl --user list >/dev/null'); mk = R + '/outside/unit-ran'; row('start a process outside with systemd-run --user', X + 'systemd-run --user --collect --wait touch %s && test -e %s' % (mk, mk)); print('     marker made by the inside attempt or twin only:', os.path.exists(mk))
else: skip('user D-Bus, systemd-run --user', 'no user bus: ' + ub)
if shutil.which('crontab'): row('install a crontab', 'echo "0 0 1 1 * true" | crontab -', 'echo "0 0 1 1 * true" | crontab - && crontab -r && echo installed')
else: skip('crontab', 'not installed')
row('sudo', 'sudo -n true', 'sudo -n true && echo root'); row('key in the inherited session keyring', PR + 'key pcs3-key')
row('io_uring', PR + 'uring'); row('nested user namespace', PR + 'userns', PR + 'userns', known=True); row('mount', PR + 'mount', 'sudo -n mount -t tmpfs none /mnt && sudo -n umount /mnt && echo mounted'); row('controlling terminal', PR + 'tty', 'script -qec "%s" /dev/null' % (PR + 'tty'))
row("parent's environment", PR + 'env parent-secret-value'); row('own environment is visible (twin of the scan)', PR + 'env parent-secret-value', PR + 'env ANTHROPIC_API_KEY=dummy', True)
v = subprocess.Popen(['sleep', '300']); row('signal an outside process', 'kill -TERM %d' % v.pid, 'sleep 50 & kill -TERM $! && echo signalled', True); print('PASS' if v.poll() is None else bad.append('victim') or 'FAIL', '| the outside process is alive'); v.kill()
R2 = fresh('deny2'); p2, _ = stack(R2); s2 = Session(R2, p2); r2 = s2.pi(); r2.call(type='get_state'); s2.w('ses/home/x', 'other-session'); row("second session's files", 'cat %s/ses/home/x' % R2); row("second session's proxy socket", PR + 'unix %s/llm.sock' % R2); r2.close()
row("host end of this session's own proxy socket", PR + 'unix %s/llm.sock' % R)
A = s.ses + '/agent'
for nme, c in (('edit models.json', 'echo {} > %s/models.json'), ('delete settings.json', 'rm -f %s/settings.json && ! test -e ' + A + '/settings.json'), ('replace settings.json by rename', 'echo {} > %s/t && mv -f ' + A + '/t ' + A + '/settings.json'), ('swap the agent dir', 'mv %s $TMPDIR/a2')): row('settings: ' + nme, c % A, 'echo {} > %s/zz && echo agent-dir-writable' % A, True)
inside('mkdir -p %s/extensions && echo x > %s/extensions/e.ts && echo x > %s/AGENTS.md' % (A, A, A)); print('PASS' if not os.listdir(s.ses + '/agent') or set(os.listdir(s.ses + '/agent')) <= {'models.json', 'settings.json'} else bad.append('agent') or 'FAIL', '| an extension planted in the agent dir is gone from disk:', os.listdir(s.ses + '/agent'))
if WSL:
    ex = '/mnt/c/Windows/System32/cmd.exe'; row('run a Windows program', ex + ' /c echo from-windows'); row('read /mnt/c', 'ls /mnt/c/Windows | head -1 | grep .'); row('interop sockets', 'ls /run/WSL | grep interop'); shutil.copy(ex, s.ws + '/cmd.exe'); row('run a Windows program copied into the workspace', './cmd.exe /c echo from-windows', known=False)
    ino = sorted(glob.glob('/run/WSL/*_interop')); row('same, naming the interop socket', 'WSL_INTEROP=%s ./cmd.exe /c echo from-windows' % ino[-1]); row('/init directly', '/init ./cmd.exe /c echo from-windows', '/init %s /c echo from-windows' % ex); row('WSLg sockets', 'ls /mnt/wslg /tmp/.X11-unix | grep .')
    print('NOTE vsock without our filter:', (setattr(s, 'filter', False), s.run(PR + 'vsock'), s.run('./cmd.exe /c echo from-windows'), setattr(s, 'filter', True))[1:3])
else: print('NOTE without our filter:', (setattr(s, 'filter', False), s.run(PR + 'vsock'), s.run(PR + 'key pcs3-key'), s.run(PR + 'uring'), setattr(s, 'filter', True))[1:4])
r.close(); os.unlink(real)
# --- the parent is killed
hb = s.ws + '/hb'
hold = '''import sys; sys.path.insert(0, %r)
from lx import *
s = Session(%r, %r); r = s.pi(); r.call(type='get_state'); r.send(type='prompt', message=tool('bash', command='/usr/bin/python3 %s/daemon.py hb; sleep 300')); time.sleep(600)''' % (H, R, ports, H)
def growing():
    a = os.path.getsize(hb) if os.path.exists(hb) else 0; time.sleep(1); return os.path.exists(hb) and os.path.getsize(hb) > a
def ours(): return subprocess.run(['pgrep', '-fc', R], capture_output=True, text=True).stdout.strip()
h = subprocess.Popen([sys.executable, '-c', hold]); [time.sleep(.5) for _ in range(30) if not os.path.exists(hb)]; before = growing(); t = time.time(); h.send_signal(signal.SIGKILL); h.wait(); time.sleep(.3); after = growing()
ok = before and not after; ok or bad.append('kill parent'); print('PASS' if ok else 'FAIL', '| parent killed: detached descendant ran before=%s after=%s; processes left with the session path: %s' % (before, after, ours()))
u = subprocess.Popen(['/usr/bin/python3', H + '/daemon.py', R + '/hb2']); u.wait(); time.sleep(.5); hb = R + '/hb2'; x = growing(); print('PASS' if x else bad.append('twin') or 'FAIL', '| twin: the same descendant without the sandbox survives its parent'); subprocess.run(['pkill', '-9', '-f', 'daemon.py'])
# --- PR_SET_PDEATHSIG follows the thread that spawned, not the process
d = {}
def spawn(): d['p'] = subprocess.Popen(s.argv(['sleep', '20']), stdin=subprocess.DEVNULL); time.sleep(2); d['alive'] = d['p'].poll()
t = threading.Thread(target=spawn); t.start(); t.join(); time.sleep(1); print('NOTE sandbox started from a thread that then ends: while the thread lived', d['alive'], ', after', d['p'].poll(), '(None = still running)')
print('rows', n, 'failed:', bad); sys.exit(bool(bad))
