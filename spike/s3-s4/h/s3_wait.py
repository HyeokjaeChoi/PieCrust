"""How long do common tools wait on a held CONNECT? Approval is kept per host, so: does a plain retry work once the person has said yes?
python3 s3_wait.py [cap seconds]. Read-only lookups of public packages; nothing is installed. The proxy tunnels approved hosts only."""
from common import *; import socket, sys, select
CAP = float(sys.argv[1]) if sys.argv[1:] else 1200
class Gate(http.server.BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'; ok = set(); log = []; delay = {}
    def log_message(s, *a): pass
    def do_CONNECT(s):
        h, p = s.path.rsplit(':', 1); t = time.time(); Gate.log.append((t, h, 'asked'))
        if p != '443': return s.send_error(403)
        while h not in Gate.ok:
            if select.select([s.connection], [], [], .2)[0] and not s.connection.recv(1, socket.MSG_PEEK): Gate.log.append((time.time(), h, 'client left after %.0f s' % (time.time() - t))); s.close_connection = True; return
        u = socket.create_connection((h, 443), 20); s.wfile.write(b'HTTP/1.1 200 OK\r\n\r\n'); s.wfile.flush(); a = s.connection
        while r := select.select([a, u], [], [], 60)[0]:
            for x in r:
                d = x.recv(65536)
                if not d: u.close(); s.close_connection = True; return
                (u if x is a else a).sendall(d)
port = serve(Gate); PX = 'http://127.0.0.1:%d' % port
T = {'curl': ('curl -sS -o /dev/null -w "%{http_code}" https://example.com', ['example.com']), 'git': ('git ls-remote https://github.com/octocat/Hello-World.git HEAD', ['github.com']),
     'npm': ('npm view is-number version', ['registry.npmjs.org']), 'pnpm': ('/opt/homebrew/bin/pnpm view is-number version', ['registry.npmjs.org']),
     'pip': ('pip3 --disable-pip-version-check index versions six 2>&1 | grep -v WARNING.*index', ['pypi.org']), 'cargo': ('cargo search itoa --limit 1', ['index.crates.io', 'crates.io']),
     'node fetch': ('node -e "fetch(\'https://example.com\').then(r=>console.log(r.status)).catch(e=>{console.log(e.message,e.cause&&e.cause.code);process.exit(1)})"', ['example.com'])}
def one(phase, n, res):
    s = Session(fresh('wait-%s-%s' % (phase, n.replace(' ', ''))), port); e = s.env
    s.env = lambda: dict(e(), HTTPS_PROXY=PX, https_proxy=PX, HTTP_PROXY=PX, http_proxy=PX, NODE_USE_ENV_PROXY='1', CARGO_HOME=s.ses + '/home/cargo', NPM_CONFIG_UPDATE_NOTIFIER='false')
    t = time.time(); rc, o = s.run(T[n][0], timeout=CAP if phase == 'hold' else 120); res[n] = (time.time() - t, rc, ' '.join(o.split())[-170:])
def phase(p, names):
    res = {}; th = [threading.Thread(target=one, args=(p, n, res)) for n in names]; [x.start() for x in th]; [x.join() for x in th]
    for n in names: print('%-10s | %-7s | %6.0f s | exit %s | %s' % ((p, n) + res[n]), flush=True)
ONLY = sys.argv[2].split(',') if sys.argv[2:] else None
solo = [[x for x in g if not ONLY or x in ONLY] for g in (['curl', 'git', 'npm', 'pip', 'cargo'], ['pnpm', 'node fetch'])]     # tools that share a host run apart so the log can tell them apart
print('--- held the whole time (cap %.0f s)' % CAP); Gate.log.clear()
a = [threading.Thread(target=phase, args=('hold', solo[0]))]; a[0].start(); a[0].join(); L1 = list(Gate.log); Gate.log.clear(); phase('hold', solo[1])
for L in (L1, Gate.log): [print('     ', h, w) for t, h, w in L if w != 'asked']
Gate.ok |= {h for c, hs in T.values() for h in hs} | {'static.crates.io', 'files.pythonhosted.org'}
print('--- the person said yes after the tools gave up: plain retry'); phase('retry', list(T))
print('--- yes while the tool is still waiting (45 s)'); Gate.ok.clear(); threading.Timer(45, lambda: Gate.ok.update({h for c, hs in T.values() for h in hs})).start(); phase('late yes', list(T))
