"""S3 Linux: one coding cycle inside bubblewrap, .git private and .git by names."""
from lx import *; bad = []
def ok(name, cond, note=''): print('PASS' if cond else 'FAIL', '|', name, '|', ' '.join(str(note).split())[:260], flush=True); cond or bad.append(name)
for mode in ('private', 'names'):
    R = fresh('cycle-' + mode); ports, P = stack(R); s = Session(R, ports, mode=mode); s.w('ws/hello.txt', 'one\ntwo\n'); print('--- .git:', mode)
    r = s.pi(); st = r.call(type='get_state'); ready = time.time() - r.t0
    ok('start', st['success'], 'ready %.0f ms' % (ready * 1000))
    m = r.prompt('SAY hello'); ok('prompt', any(x['type'] == 'message_end' and 'hello from the fake' in json.dumps(x) for x in m))
    e, t = tool_text(r.prompt(tool('bash', command='echo in-sandbox; pwd; ls'))); ok('bash tool', not e and 'in-sandbox' in t and 'hello.txt' in t, t.replace(R, '<run>'))
    e, t = tool_text(r.prompt(tool('read', path='hello.txt'))); ok('read tool', 'two' in t)
    e, t = tool_text(r.prompt(tool('edit', path='hello.txt', edits=[dict(oldText='two', newText='TWO')]))); ok('edit tool', open(s.ws + '/hello.txt').read() == 'one\nTWO\n', t)
    e, t = tool_text(r.prompt(tool('write', path='sub/new.txt', content='x'))); ok('write tool', os.path.exists(s.ws + '/sub/new.txt'), t)
    e, t = tool_text(r.prompt(tool('bash', command='git add -A && git commit -qm c && git log --oneline'))); ok('git commit through the bash tool', not e, t)
    e, t = tool_text(r.prompt(tool('bash', command='exit 3'))); ok('failing command is an error result', e, t)
    def abort(text, until):
        k = len(r.log); r.send(type='prompt', message=text); r.wait(until); a = time.time(); x = r.call(type='abort'); d = time.time() - a
        recs = [m for d_, m in r.log[k:]]; return x['success'] and any(m.get('type') == 'agent_settled' for m in recs), d, recs
    okk, d, recs = abort('SLOW', lambda m: m['type'] == 'message_update' and 'word5' in json.dumps(m)); ok('abort while streaming', okk and '"stopReason": "aborted"' in json.dumps(recs), '%.0f ms' % (d * 1000))
    time.sleep(.5); ok('upstream stream closed by abort', any('closed' in str(x) for x in P.log + Fake.log))
    okk, d, recs = abort(tool('bash', command='echo started; sleep 61.5; echo no'), lambda m: m['type'] == 'tool_execution_update'); time.sleep(.2)
    left = subprocess.run(['pgrep', '-f', '^sleep 61.5'], capture_output=True, text=True).stdout.split(); ok('abort while a command runs', okk and not left, '%.0f ms, left %s' % (d * 1000, left))
    n1 = r.call(type='get_state')['data']; x = r.call(type='set_model', provider='anthropic', modelId='claude-sonnet-5'); ok('set_model', x['success'], x.get('error', 'accepted'))
    ok('orderly exit on stdin EOF', r.close() == 0, r.err.decode())
    f = n1['sessionFile']; r = s.pi('--session', f); st = r.call(type='get_state')['data']
    ok('resume by file', st['sessionId'] == n1['sessionId'] and st['messageCount'] == n1['messageCount'], (n1['messageCount'], st['messageCount']))
    r.prompt('COUNT'); t = r.call(type='get_last_assistant_text')['data']['text']; ok('model sees the old turns', int(t.strip().split('=')[1]) > 10, t); r.close()
    ok('sandbox only ever sent the dummy key', {x[1] for x in P.log if isinstance(x, tuple)} == {'dummy'})
    ok('real key nowhere in session or workspace', subprocess.run(['grep', '-rq', REAL, s.root]).returncode == 1)
print('failed:', bad); sys.exit(bool(bad))
