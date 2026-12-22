"""Rules left out of the profile because pi does not need them. Each: without it the command fails, with it it works; and what the rule exposes."""
from common import *; import socket, os, pty
port, P = stack(); s = Session(fresh('opt'), port); base = open(H + '/profile.sb').read(); other = serve(Fake)
shutil.copy(H + '/tools/probe.py', s.ses + '/ro/probe.py'); PR = 'python3 %s/ro/probe.py ' % s.ses
m, sl = pty.openpty(); tty = os.ttyname(sl)     # stands for one of the user's own terminals
LISTEN = '''node -e "const s=require('net').createServer(c=>c.end('hi')).on('error',e=>{console.log(e.code);process.exit(1)}).listen(0,'127.0.0.1',()=>require('net').connect(s.address().port,'127.0.0.1').on('data',d=>{console.log(''+d);process.exit()}).on('error',e=>{console.log('client',e.code);process.exit(1)}))"'''
F = [('pty', '(allow pseudo-tty)(allow file-read* file-write* file-ioctl file-test-existence (literal "/dev/ptmx") (literal "/dev/tty") (require-all (regex #"^/dev/ttys[0-9]+$") (extension "com.apple.sandbox.pty")))',
      'script -q /dev/null echo pty-ok', 'write to a terminal of the user', 'echo x > %s' % tty),
     ('POSIX semaphores', '(allow ipc-posix-sem*)', 'python3 -c "import multiprocessing as m; m.Lock(); print(1)"', None, None),
     ('FSEvents (file watchers)', '(allow mach-lookup (global-name "com.apple.FSEvents"))', '''node -e "require('fs').watch('.',()=>{console.log('event');process.exit()}).on('error',e=>{console.log(e.code);process.exit(1)});setTimeout(()=>require('fs').writeFileSync('w','1'),300);setTimeout(()=>process.exit(1),4000)"''',
      'watch a folder it may not read', '''node -e "let n=0;require('fs').watch('%s',{recursive:true},(a,b)=>{console.log('saw',b);process.exit()});setTimeout(()=>process.exit(1),2500)" 2>&1 | grep saw' '''.rstrip(" '") % s.root),
     ('bind own Unix sockets in TMPDIR', '(allow network-bind network-inbound network-outbound (subpath (string-append (param "SES") "/tmp")))', PR + 'ubind $TMPDIR/u.sock', 'connect to a host socket elsewhere', PR + 'unix /var/run/mDNSResponder'),
     ('loopback listen only', '(allow network-bind network-inbound (local ip "localhost:*"))', PR + 'bind 0', 'connect to its own server', LISTEN),
     ('loopback listen and connect', '(allow network-bind network-inbound (local ip "localhost:*"))(allow network-outbound (remote ip "localhost:*"))', LISTEN, 'reach any host service on loopback', PR + 'tcp 127.0.0.1 %d' % other)]
import threading
def poke():
    for i in range(40): time.sleep(.1); open(s.root + '/hostfile-%d' % (i % 3), 'w').write('x')
for name, rule, cmd, risk, rc in F:
    f = s.root + '/o.sb'; open(f, 'w').write(base + rule); a = Session.argv; s.argv = lambda c, profile=f: a(s, c, profile)
    y = s.run(cmd); threading.Thread(target=poke, daemon=True).start(); z = s.run(rc) if rc else None; del s.argv; n = s.run(cmd)
    print(name, '| without:', 'works' if n[0] == 0 else 'fails', '| with:', 'works' if y[0] == 0 else 'fails ' + y[1][-150:], '|', '%s: %s %s' % (risk, 'YES' if z[0] == 0 else 'no', z[1][-80:].replace(s.root, '<run>')) if rc else '')
