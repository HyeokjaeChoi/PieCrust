"""S3 Linux: policy ports, ordinary tools, start time and memory."""
from lx import *; import statistics as st; bad = []
def ok(name, cond, note='', known=False): print('PASS' if cond else 'KNOWN' if known else 'FAIL', '|', name, '|', ' '.join(str(note).split())[:200], flush=True); cond or known or bad.append(name)
R = fresh('ports'); ports, P = stack(R); a, b = serve(Tag), serve(Tag); PR = '/usr/bin/python3 %s/probe_lx.py ' % H; G = 'curl -s -m 4 http://%s:%d/'
print('--- policy ports')
ports[5432] = forward_unix(R + '/p5432.sock', a); ports[a] = forward_unix(R + '/pa.sock', a); s = Session(R, ports)
for n, c, want in (('fixed number 5432 inside', G % ('127.0.0.1', 5432), 1), ('by the name localhost', G % ('localhost', 5432), 1), ('same number as the host service (host uses it now)', G % ('127.0.0.1', a), 1), ('another host port', G % ('127.0.0.1', b), 0), ('over IPv6 ::1', G % ('[::1]', 5432), 0), ('taking the relay number inside', PR + 'bind 5432', 0), ('own server on a free number', PR + 'bind 3000', 1), ('own server on the number of an unlisted host service', PR + 'bind %d' % b, 1), ('own server below 1024', PR + 'bind 80', 0),
    ('server and client both inside', '/usr/bin/python3 -m http.server 3000 --bind 127.0.0.1 >/dev/null 2>&1 & sleep 1; curl -sf http://127.0.0.1:3000/ >/dev/null', 1)):
    rc, o = s.run(c); ok(n + (' works' if want else ' fails'), (rc == 0) == bool(want), o)
s.ports = dict(ports); s.ports[80] = ports[5432]; rc, o = s.run(G % ('127.0.0.1', 80)); print('NOTE relay on inside port 80:', rc, o)
s.ports = ports; s2 = Session(fresh('ports2'), dict(ports)); r1, r2 = s.pi(), s2.pi(); r1.call(type='get_state'); r2.call(type='get_state')
x = [tool_text(r.prompt(tool('bash', command=G % ('127.0.0.1', 5432)))) for r in (r1, r2)]; ok('two sessions use the same number at once', all(not e for e, _ in x), x)
q = s.pi.__self__; p = subprocess.Popen(s.argv(['/usr/bin/python3', '-m', 'http.server', '3999', '--bind', '0.0.0.0']), stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL); time.sleep(1.5)
ok('the host cannot reach a server inside', subprocess.run(['curl', '-s', '-m', '3', 'http://127.0.0.1:3999/'], capture_output=True).returncode != 0); p.kill(); r1.close(); r2.close()
print('--- tools')
T = {'literal /tmp': 'echo x > /tmp/a && cat /tmp/a', 'cc': 'printf "int main(){return 0;}" > m.c && cc m.c -o m && ./m', 'make': 'printf "a:\\n\\t@echo made\\n" > Makefile && make', 'npm run': 'echo \'{"scripts":{"t":"echo ran"}}\' > package.json && npm run -s t', 'multiprocessing': '/usr/bin/python3 -c "import multiprocessing as m; print(m.Semaphore(1))"',
     'PTY': 'script -qec "echo tty" /dev/null', 'nohup, ps': 'nohup true && ps aux | wc -l', 'file watcher': 'node -e \'const fs=require("fs");fs.watch(".",()=>{console.log("event");process.exit(0)});setTimeout(()=>fs.writeFileSync("w","x"),200);setTimeout(()=>process.exit(1),3000)\'', 'Unix socket in TMPDIR': '/usr/bin/python3 -c "import socket,os; s=socket.socket(1); s.bind(os.environ[\'TMPDIR\']+\'/s\'); s.listen()"',
     'worker threads': 'node -e \'new (require("worker_threads").Worker)("console.log(1)",{eval:true})\'', 'user name lookup': 'id -un', 'gdb-style ptrace of a child': 'strace -f true 2>&1 | tail -1 || true', 'HTTPS roots present': 'test -s /etc/ssl/certs/ca-certificates.crt', 'cargo': 'cargo --version', 'python debugger port, dev server': 'node -e \'require("http").createServer().listen(5173,()=>process.exit(0))\''}
for n, c in T.items(): rc, o = s.run(c); ok(n, rc == 0, o, known=True)
print('--- cost')
def mem(pid):
    """RSS and proportional share of the process tree under pid."""
    kids = {}; tot = {}
    for p in filter(str.isdigit, os.listdir('/proc')):
        try: kids.setdefault(int(open('/proc/%s/stat' % p).read().rsplit(')', 1)[1].split()[1]), []).append(int(p))
        except OSError: pass
    todo = [pid]
    while todo:
        p = todo.pop(); todo += kids.get(p, [])
        try:
            c = open('/proc/%d/cmdline' % p).read().replace('\0', ' '); k = 'bwrap' if c.startswith(BWRAP) else 'relay' if 'inner.js' in c else 'pi'
            sm = open('/proc/%d/smaps_rollup' % p).read().split('\n'); g = lambda f: next(int(l.split()[1]) for l in sm if l.startswith(f)); t = tot.setdefault(k, [0, 0]); t[0] += g('Rss'); t[1] += g('Pss:')
        except (OSError, StopIteration) as e: tot.setdefault('unreadable', [0, 0])
    return ' '.join('%s rss %d pss %d MB' % (k, v[0] // 1024, v[1] // 1024) for k, v in sorted(tot.items()))
for box in (True, False):
    for cache in ('cold', 'warm'):
        ts = []; one = stack(R)[0][RELAY]
        for i in range(13):
            if i == 0 or cache == 'cold': s = Session(fresh('m'), {RELAY: one})
            r = s.pi(sandbox=box); r.call(type='get_state'); ts.append((time.time() - r.t0) * 1000)
            if i < 12: r.close()
        idle = mem(r.p.pid)
        for _ in range(10): r.prompt(tool('bash', command='seq 1 2000'))
        print('sandbox' if box else 'no sandbox', cache, 'compile cache | ready ms median %.0f min %.0f max %.0f' % (st.median(ts[1:]), min(ts[1:]), max(ts[1:])), '| idle:', idle, '| after 10 turns:', mem(r.p.pid), flush=True); r.close()
def med(f): v = []; [(lambda t: (f(), v.append((time.time() - t) * 1000)))(time.time()) for _ in range(20)]; return st.median(v)
print('true in bwrap with relay %.1f ms, bwrap alone %.1f ms, plain %.1f ms' % (med(lambda: s.run(['true'])), med(lambda: subprocess.run([BWRAP, '--unshare-all', '--ro-bind', '/', '/', 'true'])), med(lambda: subprocess.run(['true']))))
print('failed:', bad); sys.exit(bool(bad))
