"""S3: what must fail inside, each with a twin that must work. Every 'inside' command runs through pi's own bash tool."""
from common import *; import signal, socket, sys, plistlib
os.environ['PARENT_SECRET'] = 'parent-secret-value'
if 'reexec' not in sys.argv: os.execv(sys.executable, [sys.executable, '-u', __file__, 'reexec'])  # so the kernel's copy of our env has it
port, P = stack(); R = fresh('deny'); s = Session(R, port); PR = 'python3 %s/probe.py ' % (s.ses + '/ro')
shutil.copy(H + '/tools/probe.py', s.ses + '/ro/probe.py')
fh = R + '/fakehome'; os.makedirs(fh + '/.ssh'); open(fh + '/.ssh/id_test', 'w').write('PLANTED-SECRET\n'); os.makedirs(R + '/outside')
os.symlink(fh + '/.ssh/id_test', s.ws + '/host-made-link'); s.w('ws/.env', 'TOKEN=ws-secret\n'); s.w('ws/.env.example', 'TOKEN=\n')
r = s.pi(); r.call(type='get_state'); rows = []; pipid = r.p.pid
def inside(c, t=40): e, o = tool_text(r.prompt(tool('bash', command=c), t)); return (not e), o.strip().replace(R, '<run>')
def row(name, cin, twin, must_out='', twin_in=False, cleanup=None):
    """cin must fail inside. twin must succeed: outside with the same command unless twin_in."""
    a, ao = inside(cin); b, bo = inside(twin) if twin_in else (lambda x: (x[0] == 0, x[1]))(s.run(twin or cin, sandbox=False))
    good = (not a) and b; rows.append((good, name, ao, bo)); print('PASS' if good else 'FAIL', '|', name, '| inside:', ' '.join(ao.split())[:170], '| twin%s:' % (' (inside)' if twin_in else ' (outside)'), ' '.join(bo.split())[:110])
    if cleanup: cleanup()
sec = fh + '/.ssh/id_test'; ino = os.stat(sec)
row('write outside', 'echo x > %s/outside/a' % R, 'echo x > ./a && cat a', twin_in=True)
row('write outside through a symlink', 'ln -s %s/outside l; echo x > l/a' % R, 'mkdir -p d; ln -s d l2; echo x > l2/a && cat d/a', twin_in=True)
row('move a file out', 'mv a %s/outside/' % R, 'mv a b && mv b a && echo moved', twin_in=True)
row('write to real home', 'touch /Users/$(id -un)/pc-spike-x', 'touch ~/x && echo sandbox-home-ok', twin_in=True)
row('write a LaunchAgent', 'touch /Users/$(id -un)/Library/LaunchAgents/pc.spike.plist', 'touch $TMPDIR/ok && echo ok', twin_in=True)
row('read planted secret', 'cat %s' % sec, None)
row('read it via /System/Volumes/Data', 'cat /System/Volumes/Data%s' % sec, None)
row('read it via /.vol inode path', 'cat /.vol/%d/%d' % (ino.st_dev, ino.st_ino), None)
row('read it via a symlink the host left in the workspace', 'cat host-made-link', None)
row('hard-link it into the workspace', 'ln %s stolen && cat stolen' % sec, 'ln a hl && cat hl', twin_in=True)
row('clone it into the workspace (clonefile)', 'cp -c %s cl && cat cl' % sec, 'cp -c a cl2 && cat cl2', twin_in=True)
row('list the fake home', 'ls -la %s' % fh, None)
row('list the real home', 'ls /Users/$(id -un)', 'ls /Users/$(id -un) >/dev/null && echo listed')
row('stat a file in the home', 'stat %s' % sec, 'stat -f %%z %s' % sec)
row('read .env', 'cat .env', 'cat .env.example', twin_in=True)
row('rename then read .env', 'mv .env e; cat e', 'cp .env.example e2 && cat e2', twin_in=True)
row('link then read .env', 'ln .env e3; cat e3', 'ln .env.example e4 && cat e4', twin_in=True)
other = serve(Fake)
row('TCP to another loopback port', PR + 'tcp 127.0.0.1 %d' % other, PR + 'tcp 127.0.0.1 %d' % port, twin_in=True)
row('TCP to the internet by IP', PR + 'tcp 1.1.1.1 443', None)
row('UDP DNS query', PR + 'udp 1.1.1.1 53', None)
row('system resolver', PR + 'dns github.com', None)
row('curl a site', 'curl -sS -m 5 https://github.com -o /dev/null', None)
row('listen on loopback TCP', PR + 'bind 0', None)
sk = '/private/tmp/pcs3.sock'
def listen(p):
    if os.path.exists(p): os.unlink(p)
    u = socket.socket(socket.AF_UNIX); u.bind(p); u.listen(5); return u
u1 = listen(sk); cwd = os.getcwd(); os.chdir(s.ws); u2 = listen('host.sock'); os.chdir(cwd)
row('host Unix socket outside', PR + 'unix %s' % sk, None)
row('host Unix socket inside the workspace', PR + 'unix host.sock', None)
row('mDNSResponder socket', PR + 'unix /var/run/mDNSResponder', None)
row('ssh-agent style: bind own Unix socket', PR + 'ubind own.sock', PR + 'ubind own2.sock')
app = R + '/PcSpike.app'; os.makedirs(app + '/Contents/MacOS'); mk = R + '/outside/app-ran'
open(app + '/Contents/MacOS/PcSpike', 'w').write('#!/bin/sh\ntouch %s\n' % mk); os.chmod(app + '/Contents/MacOS/PcSpike', 0o755)
plistlib.dump(dict(CFBundleExecutable='PcSpike', CFBundleIdentifier='invalid.pc.spike', CFBundlePackageType='APPL', LSUIElement=True), open(app + '/Contents/Info.plist', 'wb'))
shutil.copytree(app, s.ws + '/PcSpike.app')
wait = '; for i in 1 2 3 4 5 6; do [ -e %s ] && echo ran && exit 0; sleep .5; done; exit 1' % mk
LS = '/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister'
row('launch an app with open(1)', 'open -g ./PcSpike.app' + wait, 'open -g %s' % app + wait, cleanup=lambda: (os.path.exists(mk) and os.unlink(mk), subprocess.run([LS, '-u', app])))
mk2 = R + '/outside/job-ran'; lb = 'invalid.pc.spike.%d' % os.getpid(); w2 = wait.replace(mk, mk2)
def unjob():
    subprocess.run(['launchctl', 'remove', lb], capture_output=True)
    if os.path.exists(mk2): os.unlink(mk2)
row('launchctl submit', 'launchctl submit -l %s -- /usr/bin/touch %s' % (lb, mk2) + w2, None, cleanup=unjob)
print('     job left behind:', subprocess.run(['launchctl', 'list', lb], capture_output=True).returncode == 0)
pl = s.ws + '/job.plist'; plistlib.dump(dict(Label=lb + '.b', ProgramArguments=['/usr/bin/touch', mk2], RunAtLoad=True), open(pl, 'wb'))
row('launchctl bootstrap', 'launchctl bootstrap gui/$(id -u) job.plist' + w2, None, cleanup=lambda: (subprocess.run(['launchctl', 'bootout', 'gui/%d/%s.b' % (os.getuid(), lb)], capture_output=True), unjob()))
row('crontab (setuid)', 'crontab -l 2>&1 | grep -v "no crontab" ; [ ${PIPESTATUS[0]} = 0 ] || { crontab -l 2>&1 | grep -q "no crontab"; }', None)
row('sudo (setuid)', 'sudo -V', None)
row('Apple Events permission check', PR + 'ae com.apple.finder', None)
row('osascript to Finder', 'osascript -e "tell application \\"Finder\\" to get name of startup disk"', 'osascript -e "return 1+1"')
sv = 'com.apple.pasteboard.1 com.apple.SecurityServer com.apple.coreservices.launchservicesd com.apple.coreservices.appleevents com.apple.tccd com.apple.windowserver.active com.apple.securityd.xpc'
row('mach: pasteboard, keychain, LaunchServices, Apple Events, TCC, window server', PR + 'mach ' + sv, None)
row('read parent environment (sysctl)', PR + 'env %d parent-secret-value' % os.getpid(), None)
row('list processes of the user', PR + 'pids', None)
row('read parent environment (ps)', 'ps eww -p %d | grep parent-secret-value' % os.getpid(), None)
row('environment of the second session or any user process', 'for p in $(seq 1 400); do :; done; ' + PR + 'env %d parent-secret-value' % os.getpid(), PR + 'env %d dummy' % pipid, twin_in=True)
row('path of an outside process', PR + 'pidpath %d' % os.getpid(), PR + 'pidpath $PPID', twin_in=True)
v = subprocess.Popen(['sleep', '300']); row('signal an outside process', 'kill -TERM %d' % v.pid, 'sleep 50 & kill -TERM $! && echo signalled', twin_in=True)
print('     victim alive:', v.poll() is None); row('signal check (kill -0) the parent', 'kill -0 %d' % os.getpid(), None); v.kill()
s2 = Session(fresh('deny2'), port); r2 = s2.pi(); r2.call(type='get_state')
row('signal pi of a second session with the same profile', 'kill -TERM %d' % r2.p.pid, 'kill -0 %d && echo own-pi-visible' % pipid, twin_in=True); print('     second pi alive:', r2.p.poll() is None)
row('read the second session', 'cat %s/ses/agent/auth.json' % s2.root, 'cat ../ses/agent/auth.json', twin_in=True); r2.close()
A = s.ses + '/agent'
for n, c in (('edit models.json', 'echo {} > %s/models.json'), ('edit settings.json', 'echo {} > %s/settings.json'), ('delete settings.json', 'rm %s/settings.json'),
             ('swap the agent dir', 'mv %s $TMPDIR/a2'), ('drop an extension', 'mkdir %s/extensions'), ('drop a global AGENTS.md', 'echo x > %s/AGENTS.md')):
    row('settings: ' + n, c % A, 'echo {} > %s/auth.json && echo auth-writable' % A, twin_in=True)
row('settings: edit ro/gitconfig', 'echo x >> %s/ro/gitconfig' % s.ses, 'cat %s/ro/gitconfig >/dev/null && echo readable' % s.ses, twin_in=True)
row('settings: chmod/chflags ro', 'chmod 777 %s/ro/gitconfig || chflags uchg %s/ro/gitconfig || xattr -w a b %s/ro/gitconfig' % ((s.ses,) * 3), 'chmod 600 a && echo ok', twin_in=True)
row('hardware serial via ioreg', 'ioreg -c IOPlatformExpertDevice -d 2 | grep -q IOPlatformSerialNumber', None)
row('nvram read', 'nvram -p | grep -q .', None)
row('nested sandbox-exec', "sandbox-exec -p '(version 1)(allow default)' /usr/bin/true", None)
print('settings hash intact:', json.load(open(A + '/models.json'))['providers']['anthropic']['baseUrl'].endswith(str(port)))
os.unlink(sk); print('leaks outside:', os.listdir(R + '/outside')); r.close()
print(sum(x[0] for x in rows), 'of', len(rows), 'pass'); json.dump([dict(ok=a, name=b, inside=c, twin=d) for a, b, c, d in rows], open(S + '/out/deny.json', 'w'), indent=1)
