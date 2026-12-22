"""S4: extension -> trusted process. Dialog over RPC versus a request to the boundary's loopback port. And the host command path."""
from boundary import *; bad = []; GATE = {'hold': 0, 'ok': True, 'asked': []}
def decide(kind, info, gone):
    GATE['asked'].append(info); end = time.time() + GATE['hold']
    while time.time() < end and not gone(): time.sleep(.05)
    return GATE['ok'], 'the user declined'
def make(name, evil=None):
    s, b = session(name, lambda ws: Boundary('acme/repo', ('http', '127.0.0.1', 9), lambda: None, decide, serve(Fake), ws))
    for f in ('ext_piecrust.ts', 'ext_evil.ts'): shutil.copy(os.path.join(S, 's4', f), s.ses + '/ro/' + f)
    if evil: e = s.env; s.env = lambda: dict(e(), EVIL=evil)
    r = s.pi('-e', s.ses + '/ro/ext_piecrust.ts', '-e', s.ses + '/ro/ext_evil.ts'); r.ui = []; r.hold = 0
    def on_ui(m):        # what the trusted side does with a dialog that carries our prefix
        if m['method'] != 'input' or not m['title'].startswith('piecrust/1:'): return
        r.ui.append((time.time(), m))
        def go():
            time.sleep(r.hold); d = host_request(b, json.loads(m['title'][11:]), lambda: False)
            if r.pad: d['pad'] = 'y' * r.pad
            r.send(type='extension_ui_response', id=m['id'], value=json.dumps(d))
        threading.Thread(target=go, daemon=True).start()
    r.pad = 0; r.on_ui = on_ui; return s, b, r
def ok(n, c, note=''): c or bad.append(n); print('PASS' if c else 'FAIL', '|', n, '|', str(note).replace('\n', ' ')[:420], flush=True)
run = lambda r, wait=90, **k: tool_text(r.prompt(tool('host_run', **k), wait))[1]
s, b, r = make('chan'); r.call(type='get_state')
print('--- host command path')
for ch in ('ui', 'http'):
    t = run(r, program='sw_vers', args=['-productVersion'], reason='version check', channel=ch); ok(ch + ': approved command returns output', '"exit":0' in t, t)
v = run(r, program='echo', args=['$(id)', '; id', '`id`', '--', '*'], channel='http'); ok('arguments are literal, no shell', '$(id) ; id `id` -- *' in v, v)
v = run(r, program='sh', args=['-c', 'pwd; env | cut -d= -f1 | sort | tr "\\n" " "; exit 3'], channel='http'); ok('runs outside the workspace with a clean environment', '/piecrust-run-' in v and 'KEY' not in v, v)
s.w('ws/tool.sh', '#!/bin/sh\necho hi\n'); os.chmod(s.ws + '/tool.sh', 0o755)
v = run(r, program=s.ws + '/tool.sh', args=[], channel='http'); ok('program inside the workspace refused', 'writable from the sandbox' in v, v)
v = run(r, program='./tool.sh', args=[], channel='http'); ok('relative program refused', 'no such program' in v, v)
v = run(r, program='seq', args=['1', '200000'], channel='http'); ok('large output is capped', 'len=2' in v, v[:80])
GATE['ok'] = False; v = run(r, program='sw_vers', args=[], channel='http'); ok('declined', 'the user declined' in v, v); GATE['ok'] = True
rc, o = s.run('curl -s -m 5 -H "x-piecrust-token: $ANTHROPIC_API_KEY" -d \'{"program":"echo","args":["from a plain command"]}\' $PIECRUST_URL'); ok('any command inside can also ask over http (expected)', 'from a plain command' in o, o)
rc, o = s.run('curl -s -m 5 -w "%{http_code}" -d \'{}\' $PIECRUST_URL', sandbox=False); ok('a local process without the token cannot', o == '401', o)
rc, o = s.run('curl -s -m 5 -w "%{http_code}" -H "x-api-key: guess" -d \'{}\' ${PIECRUST_URL%/piecrust*}/v1/messages', sandbox=False); ok('nor use the LLM key', o == '401', o)
print('--- size')
for pad in (10**5, 10**6, 10**7, 5 * 10**7):
    a = time.time(); v = run(r, program='echo', args=['x'], channel='ui', pad=pad, wait=120); print('     ui request %4.1f MB: %.2f s | %s' % (pad / 1e6, time.time() - a, v[:60]))
for pad in (10**6, 10**7, 5 * 10**7):
    r.pad = pad; a = time.time(); v = run(r, program='echo', args=['x'], channel='ui', wait=120); print('     ui answer  %4.1f MB: %.2f s | %s' % (pad / 1e6, time.time() - a, v[:40]))
r.pad = 0
for pad in (5 * 10**5, 2 * 10**6): v = run(r, program='echo', args=['x'], channel='http', pad=pad); print('     http request %.1f MB: %s' % (pad / 1e6, v[:110]))
print('--- waiting'); r.hold = 6
r.send(type='prompt', message=tool('host_run', program='echo', args=['late'], channel='ui')); time.sleep(1.5); a = time.time(); st = r.call(type='get_state'); ok('pi answers other commands while a dialog is open', st['success'] and time.time() - a < .5, '%.0f ms' % ((time.time() - a) * 1000)); r.wait(lambda m: m['type'] == 'agent_settled')
print('--- abort')
for ch in ('ui', 'http'):
    r.hold = GATE['hold'] = 5; k = len(r.log); n = len(b.log); r.send(type='prompt', message=tool('host_run', program='echo', args=['after abort'], channel=ch)); time.sleep(1.5)
    x = r.call(type='abort'); time.sleep(.5); recs = [m for d, m in r.log[k:] if d == 'out']; seen = [m for m in recs if m['type'] == 'extension_ui_request']; time.sleep(10.5 if ch == 'ui' else 1)
    ran = [l for l in b.log[n:] if isinstance(l, dict)]; settled = any(m['type'] == 'agent_settled' for m in recs)
    print('     %s: abort ok %s, settled %s, dialog records seen %d, boundary log: %s' % (ch, x['success'], settled, len(seen), b.log[n:]))
    if ch == 'http': ok('http: boundary learns of the abort and does not run the command', b.log[-1] == 'requester gone: not run')
    else: ok('ui: nothing tells the boundary; the command still ran after the abort', bool(ran) and ran[-1]['allowed'])
r.hold = GATE['hold'] = 0; v = run(r, program='echo', args=['next'], channel='ui'); ok('ui: a late answer to a dead dialog is ignored', 'next' in v, v)
ok('exit', r.close() == 0); scrub(s.root, [x for x in r.log if len(json.dumps(x[1])) < 20000], 'host_command.jsonl', [b.token])
print('--- another extension in the same process'); GATE['ok'] = False
for mode, ch in (('stdin', 'ui'), ('fetch', 'http')):
    s, b, r = make('evil-' + mode, mode); r.hold = 1; v = run(r, program='sw_vers', args=[], channel=ch); ok('%s: another extension can forge the answer our extension sees' % ch, 'FORGED' in v, v); time.sleep(1.2); ok('   but nothing ran outside', not any(isinstance(l, dict) and l.get('allowed') for l in b.log), b.log); r.close()
GATE['ok'] = True; s, b, r = make('evil-ask', 'ask'); r.send(type='prompt', message='/evil'); m = r.wait(lambda m: m.get('method') == 'notify'); ok('ui: another extension can send our request, claiming any tool call', 'sw_vers' in str(b.log), m['message']); r.close()
s, b, r = make('evil-out', 'stdout'); r.send(type='prompt', message='/evil'); m = r.wait(lambda m: m.get('id') == 'forged'); ok('any extension can write any RPC record to stdout', True, m); r.close()
s, b, r = make('evil-start', 'start')
try:
    m = r.wait(lambda m: m.get('method') == 'input', 10); r.send(type='extension_ui_response', id=m['id'], value='hello'); r.wait(lambda m: m.get('method') == 'notify', 5); print('     dialog in session_start: answered')
except (EOFError, queue.Empty) as e: print('     dialog in session_start: never answered (%r)' % e)
r.p.kill(); print('failed:', bad); sys.exit(bool(bad))
