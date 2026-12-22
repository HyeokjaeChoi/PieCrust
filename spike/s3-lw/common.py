"""Shared spike code (from spike/s3-s4-macos): RPC client, fake Anthropic upstream, key-adding LLM proxy; plus per-OS sessions."""
import http.server, json, os, queue, shutil, subprocess, threading, time, http.client, uuid, socket, socketserver, struct, sys, tempfile
H = os.path.dirname(os.path.abspath(__file__)); WIN = os.name == 'nt'
REAL = 'sk-ant-FAKE-REAL-KEY'      # what the proxy adds; the fake upstream demands it
MODEL = 'claude-sonnet-4-6'; RELAY = 18080

# ---------- fake Anthropic Messages upstream ----------
class Fake(http.server.BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'; log = []
    def log_message(s, *a): pass
    def do_POST(s):
        body = json.loads(s.rfile.read(int(s.headers['Content-Length'])))
        Fake.log.append(dict(path=s.path, key=s.headers.get('x-api-key'), auth=s.headers.get('authorization'),
                             n=len(body['messages']), stream=body.get('stream'), tools=[t['name'] for t in body.get('tools', [])]))
        if s.headers.get('x-api-key') != REAL:
            b = b'{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}'
            s.send_response(401); s.send_header('Content-Type', 'application/json'); s.send_header('Content-Length', str(len(b))); s.end_headers(); s.wfile.write(b); return
        blocks, slow = script(body['messages'])
        s.send_response(200); s.send_header('Content-Type', 'text/event-stream'); s.send_header('Transfer-Encoding', 'chunked'); s.send_header('Connection', 'close'); s.end_headers()
        def ev(t, **k):
            d = ('event: %s\ndata: %s\n\n' % (t, json.dumps(dict(type=t, **k)))).encode()
            s.wfile.write(b'%x\r\n%s\r\n' % (len(d), d)); s.wfile.flush()
        try:
            ev('message_start', message=dict(id='msg_fake', type='message', role='assistant', model=body['model'], content=[], stop_reason=None, stop_sequence=None, usage=dict(input_tokens=10, output_tokens=1)))
            for i, b in enumerate(blocks):
                if b['type'] == 'text':
                    ev('content_block_start', index=i, content_block=dict(type='text', text=''))
                    for w in b['text'].split(' '):
                        ev('content_block_delta', index=i, delta=dict(type='text_delta', text=w + ' ')); time.sleep(slow)
                elif b['type'] == 'thinking':
                    ev('content_block_start', index=i, content_block=dict(type='thinking', thinking='', signature='')); ev('content_block_delta', index=i, delta=dict(type='thinking_delta', thinking=b['thinking'])); ev('content_block_delta', index=i, delta=dict(type='signature_delta', signature=b['signature']))
                elif b['type'] == 'redacted_thinking': ev('content_block_start', index=i, content_block=b)
                else:
                    ev('content_block_start', index=i, content_block=dict(type='tool_use', id=b['id'], name=b['name'], input={}))
                    j = json.dumps(b['input'])
                    for k in range(0, len(j), 20): ev('content_block_delta', index=i, delta=dict(type='input_json_delta', partial_json=j[k:k+20]))
                ev('content_block_stop', index=i)
            ev('message_delta', delta=dict(stop_reason='tool_use' if blocks[-1]['type'] == 'tool_use' else 'end_turn', stop_sequence=None), usage=dict(output_tokens=20))
            ev('message_stop'); s.wfile.write(b'0\r\n\r\n')
        except OSError: Fake.log.append('client closed the stream')

def text_of(m):
    c = m['content']
    return c if isinstance(c, str) else ' '.join(b.get('text', '') for b in c if b['type'] == 'text')
def script(msgs):
    """The prompt itself says what the model does: SAY words | SLOW | TOOL {json: name,input}. After a tool result: 'done'."""
    last = [m for m in msgs if m['role'] != 'system'][-1]
    if 'THINK' in text_of(last) and last['role'] == 'user': return [dict(type='thinking', thinking='hm', signature='c2ln'), dict(type='redacted_thinking', data='cmVk'), dict(type='text', text='thought')], 0
    if not isinstance(last['content'], str) and any(b['type'] == 'tool_result' for b in last['content']):
        return [dict(type='text', text='tool finished')], 0
    t = text_of(last)
    if 'TOOL ' in t:
        c = json.loads(t[t.index('TOOL ') + 5:])
        return [dict(type='tool_use', id='toolu_' + uuid.uuid4().hex[:12], **c)], 0
    if 'SLOW' in t: return [dict(type='text', text=' '.join('word%d' % i for i in range(600)))], .05
    if 'COUNT' in t: return [dict(type='text', text='messages=%d' % len(msgs))], 0
    return [dict(type='text', text='hello from the fake model')], 0

# ---------- LLM proxy: strips the client's credential, adds the real one, streams ----------
def proxy_for(up_port):
    class P(http.server.BaseHTTPRequestHandler):
        protocol_version = 'HTTP/1.1'; log = []
        def log_message(s, *a): pass
        def do_POST(s):
            b = s.rfile.read(int(s.headers.get('Content-Length') or 0))
            P.log.append((s.path, s.headers.get('x-api-key')))
            if s.path.split('?')[0] != '/v1/messages':
                s.send_response(403); s.send_header('Content-Length', '0'); s.end_headers(); return
            c = http.client.HTTPConnection('127.0.0.1', up_port)
            h = {k: v for k, v in s.headers.items() if k.lower() in ('content-type', 'accept', 'anthropic-version', 'anthropic-beta')}
            c.request('POST', s.path, b, dict(h, **{'x-api-key': REAL})); r = c.getresponse()
            s.send_response(r.status); s.send_header('Content-Type', r.headers.get('Content-Type', '')); s.send_header('Transfer-Encoding', 'chunked'); s.send_header('Connection', 'close'); s.end_headers()
            try:
                while d := r.read1(65536): s.wfile.write(b'%x\r\n%s\r\n' % (len(d), d)); s.wfile.flush()
                s.wfile.write(b'0\r\n\r\n')
            except OSError: P.log.append('sandbox closed the stream')
            finally: c.close(); s.close_connection = True
        do_GET = do_POST
    return P
def serve(handler, port=0):
    x = http.server.ThreadingHTTPServer(('127.0.0.1', port), handler); x.daemon_threads = True
    threading.Thread(target=x.serve_forever, daemon=True).start(); return x.server_address[1]

class Rpc:
    def __init__(s, argv, cwd, env):
        s.t0 = time.time(); s.log = []; s.q = queue.Queue(); s.on_ui = None; s.n = 0; s.lock = threading.Lock()
        s.p = subprocess.Popen(argv, cwd=cwd, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, start_new_session=not WIN)
        s.err = b''  # a pipe, not a file: node aborts when it may not fstat() its stdio
        threading.Thread(target=s._err, daemon=True).start()
        threading.Thread(target=s._read, daemon=True).start()
    def _err(s):
        while b := os.read(s.p.stderr.fileno(), 65536): s.err += b
    def _read(s):
        for line in s.p.stdout:
            try: m = json.loads(line)
            except ValueError: m = dict(type='NOT_JSON', raw=repr(line[:200]))
            s.log.append(('out', m))
            if m['type'] == 'extension_ui_request' and s.on_ui: s.on_ui(m)
            s.q.put(m)
        s.q.put(dict(type='EOF'))
    def send(s, **m):
        with s.lock:
            if m['type'] != 'extension_ui_response': s.n += 1; m = dict(id='r%d' % s.n, **m)
            s.log.append(('in', m)); s.p.stdin.write(json.dumps(m).encode() + b'\n'); s.p.stdin.flush(); return m.get('id')
    def wait(s, pred, timeout=30):
        end = time.time() + timeout
        while True:
            m = s.q.get(timeout=max(.01, end - time.time()))
            if pred(m): return m
            if m['type'] == 'EOF': raise EOFError('pi exited %s' % s.p.wait())
    def call(s, timeout=30, **m):
        i = s.send(**m); return s.wait(lambda r: r['type'] == 'response' and r.get('id') == i, timeout)
    def prompt(s, text, timeout=60):
        """Send a prompt, wait until settled, return the records in between."""
        k = len(s.log); s.send(type='prompt', message=text); s.wait(lambda r: r['type'] == 'agent_settled', timeout)
        return [m for d, m in s.log[k:] if d == 'out']
    def close(s, timeout=15):
        s.p.stdin.close(); return s.p.wait(timeout)
def tool(name, **inp): return 'TOOL ' + json.dumps(dict(name=name, input=inp))
def tool_text(recs):
    for m in recs:
        if m['type'] == 'tool_execution_end': return m['isError'], ''.join(c.get('text', '') for c in m['result']['content'])
def serve_unix(handler, path):
    class U(socketserver.ThreadingMixIn, socketserver.UnixStreamServer): daemon_threads = True; request_queue_size = 64
    class Hd(handler):
        def address_string(s): return 'unix'
    if os.path.exists(path): os.unlink(path)
    x = U(path, Hd); os.chmod(path, 0o600); threading.Thread(target=x.serve_forever, daemon=True).start(); return path
def forward_unix(path, port):
    """Host end of one policy port: Unix socket to 127.0.0.1:port."""
    class F(socketserver.BaseRequestHandler):
        def handle(s):
            u = socket.create_connection(('127.0.0.1', port))
            def pump(a, b):
                try:
                    while d := a.recv(65536): b.sendall(d)
                except OSError: pass
                try: b.shutdown(socket.SHUT_WR)
                except OSError: pass
            t = threading.Thread(target=pump, args=(u, s.request)); t.start(); pump(s.request, u); t.join(); u.close()
    class U(socketserver.ThreadingMixIn, socketserver.UnixStreamServer): daemon_threads = True
    x = U(path, F); threading.Thread(target=x.serve_forever, daemon=True).start(); return path
class Tag(http.server.BaseHTTPRequestHandler):
    def log_message(s, *a): pass
    def do_GET(s): s.send_response(200); s.send_header('Content-Length', '2'); s.end_headers(); s.wfile.write(b'ok')
def pi_args(ses): return ['--mode', 'rpc', '--offline', '-ne', '-na', '--agent-dir', os.path.join(ses, 'agent'), '--session-dir', os.path.join(ses, 'sessions'), '--provider', 'anthropic', '--model', MODEL]
