"""S4 spike: the trusted side on one loopback port per session.
  /v1/messages            LLM proxy (key added here)
  /git/<o>/<r>.git/...    git smart HTTP; receive-pack is parsed, held for a decision, then forwarded byte for byte
  /piecrust/request       extension -> trusted process: run one approved program
Everything read here comes from the sandbox and is hostile. Strict grammar: anything not understood is refused."""
import sys, os; sys.path.insert(0, os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), 'h'))
import llm_filter
from common import *
import base64, hmac, re, secrets, select, socket, ssl, tempfile, zlib, hashlib
from urllib.parse import urlsplit
MAX_CMDS, MAX_PACK, MAX_JSON = 1 << 16, 2 << 30, 1 << 20
SHA = rb'[0-9a-f]{40}'; Z = '0' * 40
CMD = re.compile(rb'(' + SHA + rb') (' + SHA + rb') (refs/[\x21-\x7e]{1,250})')
# value: None = flag only, else the pattern its value must match. Anything else, push-options and push-cert included, is refused.
CAPS = {'report-status': None, 'report-status-v2': None, 'side-band-64k': None, 'quiet': None, 'atomic': None, 'ofs-delta': None, 'delete-refs': None,
        'object-format': 'sha1', 'agent': r'[\x21-\x7e]{1,200}', 'session-id': r'[\x21-\x7e]{1,200}'}
SEND = ('report-status-v2', 'report-status', 'side-band-64k', 'quiet', 'atomic')      # what we repeat upstream; agent and session-id are ours or dropped
class Bad(Exception): pass

def pkt(b): return b'%04x' % (len(b) + 4) + b
def read_cmds(f):
    """Command list up to the flush packet. Returns ([(old,new,ref)], capabilities). The bytes themselves are not kept."""
    size = 0; cmds = []; caps = None
    while True:
        h = f.read(4)
        if not re.fullmatch(rb'[0-9a-f]{4}', h): raise Bad('bad packet length')
        n = int(h, 16)
        if n == 0: break
        if n < 5: raise Bad('unexpected special packet')
        p = f.read(n - 4); size += n
        if len(p) != n - 4: raise Bad('truncated packet')
        if size > MAX_CMDS: raise Bad('command list too long')
        if p.endswith(b'\n'): p = p[:-1]
        if caps is None:
            p, z, c = p.partition(b'\0')
            if not z: raise Bad('no capabilities')
            caps = {}
            for x in c.decode('latin1').split(' '):
                k, eq, v = x.partition('=')
                if not x: continue
                if k not in CAPS or k in caps or bool(eq) != bool(CAPS[k]) or (eq and not re.fullmatch(CAPS[k], v)): raise Bad('unsupported capability: ' + re.sub(r'[^\x21-\x7e]', '?', x)[:80])
                caps[k] = v
        m = CMD.fullmatch(p)
        if not m: raise Bad('not a ref update')     # also shallow, push-cert, NUL in a later line
        o, n_, r = (x.decode() for x in m.groups())
        if o == n_ or r in [c[2] for c in cmds] or '..' in r or '//' in r or r.endswith(('.lock', '/', '.')) or re.search(r'[~^:?*\[\\]|@\{|/\.', r): raise Bad('suspicious ref update')
        cmds.append((o, n_, r))
    if not cmds: raise Bad('no commands')
    if 'report-status' not in caps and 'report-status-v2' not in caps: raise Bad('client cannot receive a status')
    return cmds, caps
def build_cmds(cmds, caps):
    c = ' '.join([x for x in SEND if x in caps] + ['object-format=sha1', 'agent=git/piecrust'])
    return b''.join(pkt(('%s %s %s' % x).encode() + (b'\0 ' + c.encode() if i == 0 else b'')) for i, x in enumerate(cmds)) + b'0000'

def pack_commits(f, size):
    """Walk the whole pack: it must hold exactly the objects it announces, then its checksum, then nothing. Returns whole (non-delta) commits: sha -> (parents, subject)."""
    h = f.read(12)
    if h[:4] != b'PACK' or int.from_bytes(h[4:8], 'big') != 2: raise Bad('not a pack')
    out = {}; buf = b''
    def byte():
        nonlocal buf
        if not buf: buf = f.read(65536)
        if not buf: raise Bad('truncated pack')
        b = buf[0]; buf = buf[1:]; return b
    for i in range(int.from_bytes(h[8:12], 'big')):
        b = byte(); t = b >> 4 & 7
        while b & 128: b = byte()
        if t == 6:
            while byte() & 128: pass
        elif t == 7: [byte() for _ in range(20)]
        elif t not in (1, 2, 3, 4): raise Bad('bad object type')
        d = zlib.decompressobj(); data = b''
        while not d.eof:
            if not buf: buf = f.read(65536)
            if not buf: raise Bad('truncated pack')
            x = d.decompress(buf, 1 << 20); buf = d.unconsumed_tail or d.unused_data
            if t == 1: data += x
            if len(data) > 1 << 20: raise Bad('commit too large')
        if t == 1: out[hashlib.sha1(b'commit %d\0' % len(data) + data).hexdigest()] = (re.findall(r'^parent ([0-9a-f]{40})$', data.decode('utf8', 'replace').split('\n\n')[0], re.M), data.decode('utf8', 'replace').partition('\n\n')[2].split('\n')[0])
    end = f.tell() - len(buf); f.seek(0); h = hashlib.sha1(); left = end
    if size != end + 20: raise Bad('data after the pack')
    while left: d = f.read(min(left, 1 << 20)); h.update(d); left -= len(d)
    if f.read(20) != h.digest(): raise Bad('pack checksum')
    return out
def describe(cmds, commits):
    r = []
    for o, n, ref in cmds:
        kind = 'branch' if ref.startswith('refs/heads/') else 'tag' if ref.startswith('refs/tags/') else 'other ref'
        act = 'create' if o == Z else 'DELETE' if n == Z else 'update'
        if act == 'update':     # fast-forward is provable only when the new commits in the pack lead back to old
            seen, todo = set(), [n]
            while todo:
                c = todo.pop()
                if c == o: act = 'update (fast-forward)'; break
                if c not in seen and commits and c in commits: seen.add(c); todo += commits[c][0]
            else: act = 'update (NOT provably fast-forward)'
        r.append(dict(ref=ref, kind=kind, action=act, old=o[:10], new=n[:10], subject=commits[n][1][:72] if commits and n in commits else None))
    return r
def trim_advert(r):
    """Offer the client only capabilities the parser accepts, so 'git push -o' or '--signed' fails in git with a clear message."""
    def one(): h = r.read(4); return h, r.read(max(0, int(h, 16) - 4))
    a, b, c = one(), one(), one(); head, z, caps = c[1].partition(b'\0')
    if not z or b[0] != b'0000': raise Bad('unexpected answer from GitHub')
    return b''.join(a + b) + pkt(head + b'\0' + b' '.join(x for x in caps.split() if x.split(b'=')[0].decode('latin1') in CAPS) + b'\n')
def refusal(cmds, caps, why):
    """A valid 'push finished' answer in which every ref is rejected with a reason: git prints it next to the ref."""
    why = re.sub(r'[^\x20-\x7e]', '?', why)[:200]
    rep = pkt(b'unpack ok\n') + b''.join(pkt(('ng %s %s\n' % (c[2], why)).encode()) for c in cmds) + b'0000'
    return (b''.join(pkt(b'\1' + rep[i:i + 60000]) for i in range(0, len(rep), 60000)) + b'0000') if 'side-band-64k' in caps else rep

class Boundary:
    """git_up: (scheme, host, port); cred(): Authorization value or None. decide(kind, info, gone) -> (allowed, reason)."""
    def __init__(s, repo, git_up, cred, decide, fake_llm, ws, repo_up=None, notice=True):
        s.repo, s.git_up, s.cred, s.decide, s.llm, s.ws, s.repo_up, s.notice = repo, git_up, cred, decide, fake_llm, os.path.realpath(ws), repo_up or repo, notice
        s.token = secrets.token_urlsafe(24); s.log = []; s.refuse_with = 'report'
        b = s
        class H(Handler): B = b
        s.port = serve(H)
class Body:
    """Request body: identity or chunked, optionally gzip, with a hard cap. read(n) returns exactly n bytes unless the body ends."""
    def __init__(s, h, cap):
        tes, cls = h.headers.get_all('Transfer-Encoding', []), h.headers.get_all('Content-Length', []); te, cl = (tes + [None])[0], (cls + [None])[0]
        if len(tes) + len(cls) != 1 or (tes and (te.lower() != 'chunked' or h.request_version != 'HTTP/1.1')): raise Bad('ambiguous body length')
        if len(h.headers.get_all('Content-Encoding', [])) > 1 or h.headers.defects or any('\n' in v or '\r' in v for v in h.headers.values()): raise Bad('malformed headers')
        if not te and not re.fullmatch(r'\d{1,12}', cl or ''): raise Bad('no body length')
        s.f, s.chunked, s.left, s.cap, s.end, s.n = h.rfile, bool(te), 0 if te else int(cl), cap, False, 0
        ce = (h.headers.get('Content-Encoding') or 'identity').lower()
        if ce not in ('identity', 'gzip', 'x-gzip'): raise Bad('unsupported content encoding')
        s.z = zlib.decompressobj(31) if 'gzip' in ce else None; s.buf = b''
    def _wire(s):
        if s.chunked and s.left == 0 and not s.end:
            l = s.f.readline(12)
            if not re.fullmatch(rb'[0-9a-fA-F]{1,8}\r\n', l): raise Bad('bad chunk size')     # no extensions, signs, spaces or bare LF
            s.left = int(l, 16)
            if s.left == 0:
                if s.f.read(2) != b'\r\n': raise Bad('trailers')
                s.end = True
        if s.left == 0: return b''
        d = s.f.read1(min(s.left, 1 << 16)); s.left -= len(d)
        if not d: raise Bad('body ended early')
        if s.chunked and s.left == 0 and s.f.read(2) != b'\r\n': raise Bad('bad chunk end')
        return d
    def read(s, n):
        while len(s.buf) < n:
            if s.z and s.z.unconsumed_tail: d = s.z.decompress(s.z.unconsumed_tail, 1 << 16)
            else:
                w = s._wire()
                if not w:
                    if s.z and not s.z.eof: raise Bad('gzip ended early')
                    break
                if s.z and s.z.eof: raise Bad('data after gzip')
                d = s.z.decompress(w, 1 << 16) if s.z else w
            if s.z and s.z.unused_data: raise Bad('data after gzip')
            s.n += len(d); s.buf += d
            if s.n > s.cap: raise Bad('body too large')
        r, s.buf = s.buf[:n], s.buf[n:]; return r

class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'; B = None
    def log_message(s, *a): pass
    def reply(s, code, body=b'', ct='text/plain; charset=utf-8'):
        s.close_connection = True; s.send_response(code); s.send_header('Content-Type', ct); s.send_header('Content-Length', str(len(body))); s.send_header('Connection', 'close'); s.end_headers(); s.wfile.write(body)
    def gone(s):
        """Has the client hung up? Checked while a person is deciding."""
        try: return bool(select.select([s.connection], [], [], 0)[0]) and s.connection.recv(1, socket.MSG_PEEK) == b''
        except OSError: return True
    def do_GET(s): s.route()
    def do_POST(s): s.route()
    def route(s):
        try: s._route()
        except Bad as e: s.B.log.append('BAD ' + str(e)); s.reply(400, ('PieCrust refused this request: %s\n' % e).encode())
        except (BrokenPipeError, ConnectionResetError): s.B.log.append('client went away')
    def _route(s):
        b = s.B; u = urlsplit(s.path); host = s.headers.get('Host', '')
        if host != '127.0.0.1:%d' % b.port or s.headers.get('Origin'): return s.reply(403, b'wrong host\n')          # browsers, DNS rebinding
        eq = lambda x: hmac.compare_digest((x or '').encode(), b.token.encode())
        if u.path == '/v1/messages' and s.command == 'POST': return s.llm() if eq(s.headers.get('x-api-key')) else s.reply(401)
        if u.path == '/piecrust/request' and s.command == 'POST': return s.host_run() if eq(s.headers.get('x-piecrust-token')) else s.reply(401)
        m = re.fullmatch(r'/git/([\w.-]+/[\w.-]+?)(?:\.git)?/(info/refs|git-upload-pack|git-receive-pack)', u.path)
        if not m: return s.reply(404)
        if not eq(s.headers.get('x-piecrust-token')): return s.reply(401)
        if m[1] != b.repo: return s.reply(403, b'PieCrust: this session may only reach its own repository.\n')     # else: any private repository of the user
        svc = u.query[8:] if m[2] == 'info/refs' and re.fullmatch(r'service=git-(upload|receive)-pack', u.query) else None if m[2] == 'info/refs' or u.query else m[2]
        if not svc or (s.command == 'GET') != (m[2] == 'info/refs'): return s.reply(400)
        s.receive_pack() if m[2] == 'git-receive-pack' else s.forward(m[2] + ('?' + u.query if u.query else ''), None if s.command == 'GET' else Body(s, 64 << 20))
    # ---- git ----
    def upstream(s, path, body, headers):
        """body: None, or an iterator of byte blocks (sent chunked). Never follows redirects, so the credential goes to one host only."""
        b = s.B; sch, h, p = b.git_up
        c = http.client.HTTPSConnection(h, p, timeout=300, context=ssl.create_default_context()) if sch == 'https' else http.client.HTTPConnection(h, p, timeout=300)
        svc = 'upload-pack' if 'upload-pack' in path else 'receive-pack'; hd = dict(headers, **{'User-Agent': 'git/piecrust', 'Accept': '*/*'})     # nothing is copied from the client
        if body is not None: hd.update({'Content-Type': 'application/x-git-%s-request' % svc, 'Accept': 'application/x-git-%s-result' % svc})
        if svc == 'upload-pack' and s.headers.get('Git-Protocol') in ('version=1', 'version=2'): hd['Git-Protocol'] = s.headers['Git-Protocol']
        a = b.cred()
        if a: hd['Authorization'] = a
        c.request('GET' if body is None else 'POST', '/%s.git/%s' % (b.repo_up, path), body, hd, encode_chunked=body is not None and 'Content-Length' not in headers); return c, c.getresponse()
    def forward(s, path, body):
        svc = 'upload-pack' if 'upload-pack' in path else 'receive-pack'
        blocks = None if body is None else iter(lambda: body.read(65536), b'')
        s.B.log.append('%s %s proto=%s' % (s.command, path, s.headers.get('Git-Protocol')))
        c, r = s.upstream(path, blocks, {} if body is None else {'Transfer-Encoding': 'chunked'})
        if r.status != 200: r.read(); c.close(); return s.reply(502 if r.status in (301, 302, 401) else r.status, b'PieCrust: GitHub answered %d for this repository.\n' % r.status)
        s.start('application/x-git-%s-%s' % (svc, 'advertisement' if body is None else 'result'))
        if path.endswith('=git-receive-pack'): s.out(trim_advert(r))
        s.relay(r); s.end_chunks(); c.close()
    def start(s, ct): s.send_response(200); s.send_header('Content-Type', ct); s.send_header('Cache-Control', 'no-cache'); s.send_header('Transfer-Encoding', 'chunked'); s.end_headers()
    def out(s, d): s.wfile.write(b'%x\r\n%s\r\n' % (len(d), d)) if d else None; s.wfile.flush()
    def end_chunks(s): s.wfile.write(b'0\r\n\r\n')
    def relay(s, r):
        while d := r.read1(65536): s.out(d)
    def receive_pack(s):
        b = s.B
        body = Body(s, MAX_PACK)
        if s.headers.get('Content-Length') == '4':     # git's "does auth work" probe before a chunked upload
            if body.read(4) != b'0000': raise Bad('bad probe')
            return s.reply(200, b'', 'application/x-git-receive-pack-result')
        cmds, caps = read_cmds(body)
        with tempfile.TemporaryFile() as f:            # the exact bytes that will be forwarded; trusted side's disk
            n = 0; h = hashlib.sha256()
            while d := body.read(1 << 16): f.write(d); n += len(d); h.update(d)
            f.seek(0); commits = pack_commits(f, n) if n else {}
            if any(c[1] != Z for c in cmds) == (n == 0): raise Bad('no pack' if n == 0 else 'pack without a create or update')
            info = dict(repo=b.repo, updates=describe(cmds, commits), pack_bytes=n, chunked=body.chunked, gzip=bool(body.z), client_auth=bool(s.headers.get('Authorization'))); t = time.time()
            side = 'side-band-64k' in caps; started = False
            if side and b.notice: s.start('application/x-git-receive-pack-result'); s.out(pkt(b'\2Waiting for approval in PieCrust...\n')); started = True
            ok, why = b.decide('push', info, s.gone); b.log.append(dict(push=info, held='%.0f s' % (time.time() - t), allowed=ok))
            if s.gone(): b.log.append('client gone before the answer: nothing forwarded'); s.close_connection = True; return
            if not ok:
                if b.refuse_with == '403': return s.reply(403, why.encode() + b'\n')
                d = refusal(cmds, caps, why); return (s.out(d), s.end_chunks()) if started else s.reply(200, d, 'application/x-git-receive-pack-result')
            f.seek(0)
            raw = build_cmds(cmds, caps)
            def blocks(): yield raw; yield from iter(lambda: f.read(1 << 16), b'')
            try: c, r = s.upstream('git-receive-pack', blocks(), {'Content-Length': str(len(raw) + n)}); st = r.status
            except OSError as e: st, r = str(type(e).__name__), None
            if st != 200:
                d = refusal(cmds, caps, 'GitHub did not accept the upload (%s)' % st); return (s.out(d), s.end_chunks()) if started else s.reply(200, d, 'application/x-git-receive-pack-result')
            if not started: s.start('application/x-git-receive-pack-result')
            s.relay(r); s.end_chunks(); c.close()
    # ---- LLM ----
    def llm(s):
        raw = Body(s, 64 << 20).read(64 << 20)
        try: d, h = llm_filter.check(s.command, s.path, s.headers, raw)
        except llm_filter.Refused as e: s.B.log.append('LLM refused: %s' % e); return s.reply(400, json.dumps(dict(type='error', error=dict(type='invalid_request_error', message='PieCrust refused this request: %s' % e))).encode(), 'application/json')
        c = http.client.HTTPConnection('127.0.0.1', s.B.llm); c.request('POST', s.path, d, dict(h, **{'x-api-key': REAL})); r = c.getresponse()
        if r.status != 200: b = r.read(); c.close(); return s.reply(r.status, b, 'application/json')
        s.start('text/event-stream')
        try: s.relay(r); s.end_chunks()
        finally: c.close()
    # ---- extension requests ----
    def host_run(s):
        try: q = json.loads(Body(s, MAX_JSON).read(MAX_JSON + 1))
        except ValueError: raise Bad('not JSON')
        s.start('application/json'); beat = [time.time()]
        def gone():      # a space now and then keeps the client's idle timer quiet; JSON ignores it
            if time.time() - beat[0] > 60 and not getattr(s.B, "nobeat", 0): beat[0] = time.time(); s.out(b' ')
            return s.gone()
        d = host_request(s.B, q, gone); s.out(json.dumps(d).encode()); s.end_chunks()

# ---------- host command path ----------
TRUSTED_PATH = '/usr/bin:/bin:/usr/sbin:/sbin:/opt/homebrew/bin'
def host_request(b, q, gone):
    """{program, args[]} -> decision -> run without a shell, outside the workspace, with a clean environment and capped output."""
    p, a = (q.get('program'), q.get('args', [])) if isinstance(q, dict) else (None, None)
    if not isinstance(p, str) or not isinstance(a, list) or not all(isinstance(x, str) and '\0' not in x for x in a) or len(a) > 256: return dict(error='malformed request')
    exe = shutil.which(p, path=TRUSTED_PATH) if '/' not in p else p; exe = os.path.realpath(exe) if exe else None
    if not exe or not os.path.isabs(p if '/' in p else exe) or not os.access(exe, os.X_OK): return dict(error='no such program')
    if (exe + '/').startswith((b.ws + '/', os.path.dirname(b.ws) + '/')): return dict(error='program is writable from the sandbox')
    where = q.get('cwd', 'empty')      # a word, never a path from the sandbox
    if where not in ('workspace', 'empty'): return dict(error='cwd must be "workspace" or "empty"')
    ok, why = b.decide('run', dict(argv=[exe] + a, cwd=where, claimed_reason=str(q.get('reason', ''))[:200]), gone); b.log.append(dict(run=[exe] + a, allowed=ok))
    if gone(): b.log.append('requester gone: not run'); return dict(error='cancelled')
    if not ok: return dict(error='refused: ' + why)
    tmp = None if where == 'workspace' else tempfile.mkdtemp(prefix='piecrust-run-')      # outside every sandbox-writable folder, removed afterwards
    pr = subprocess.Popen([exe] + a, cwd=tmp or b.ws, env=dict(PATH=TRUSTED_PATH, HOME=os.path.expanduser('~'), LANG='en_US.UTF-8'), stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, start_new_session=True)
    buf = b''; cut = False; end = time.time() + 60; why = None
    while True:
        if select.select([pr.stdout], [], [], .1)[0]:
            d = os.read(pr.stdout.fileno(), 65536)
            if not d: break
            cut |= len(buf) + len(d) > 200000; buf = (buf + d)[:200000]
        why = 'cancelled' if gone() else 'timed out' if time.time() > end else None
        if why: os.killpg(pr.pid, 9); break
    pr.wait(); tmp and shutil.rmtree(tmp, ignore_errors=True)
    return dict(exit=pr.returncode, output=buf.decode('utf8', 'replace'), truncated=cut, **({'error': why} if why else {}))

def github_cred():
    t = subprocess.run(['gh', 'auth', 'token', '--hostname', 'github.com'], capture_output=True, text=True, check=True).stdout.strip()
    v = 'Basic ' + base64.b64encode(b'x-access-token:' + t.encode()).decode(); return lambda: v
def session(name, b_args, **k):
    """A Session whose injected config points git and pi at a Boundary. b_args: function(ws) -> Boundary."""
    root = fresh(name); os.makedirs(root + '/ws'); b = b_args(root + '/ws'); s = Session(root, b.port, **k)
    with open(s.ses + '/ro/gitconfig', 'a') as f:
        f.write('[url "http://127.0.0.1:%d/git/"]\n\tinsteadOf = https://github.com/\n\tinsteadOf = git@github.com:\n\tinsteadOf = ssh://git@github.com/\n[credential]\n\thelper =\n[http]\n\tfollowRedirects = false\n[http "http://127.0.0.1:%d/"]\n\textraHeader = X-PieCrust-Token: %s\n' % (b.port, b.port, b.token))
    e = s.env; s.env = lambda: dict(e(), ANTHROPIC_API_KEY=b.token, PIECRUST_URL='http://127.0.0.1:%d/piecrust/request' % b.port, GIT_TERMINAL_PROMPT='0'); return s, b
