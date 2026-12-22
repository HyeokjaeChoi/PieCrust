"""S4: every method, path and header pi 1.10.0 sends to Anthropic; then the same conversation through a proxy that allows exactly that."""
from boundary import *; import base64, struct, zlib, collections, email.message; bad = []; SEEN = []
def ok(n, c, note=''): c or bad.append(n); print('PASS' if c else 'FAIL', '|', n, '|', str(note).replace('\n', ' ')[:300], flush=True)
_llm = Boundary.H.llm if hasattr(Boundary, 'H') else None
real_check = llm_filter.check
def spy(method, target, headers, body, models=None): SEEN.append((method, target, list(headers.items()), json.loads(body))); return real_check(method, target, headers, body, models)
llm_filter.check = spy
png = b'\x89PNG\r\n\x1a\n' + b''.join(struct.pack('>I', len(d)) + t + d + struct.pack('>I', zlib.crc32(t + d)) for t, d in ((b'IHDR', struct.pack('>IIBBBBB', 8, 8, 8, 2, 0, 0, 0)), (b'IDAT', zlib.compress((b'\0' + b'\1\2\3' * 8) * 8)), (b'IEND', b'')))
hdr = collections.defaultdict(set); betas = {}; fields = collections.defaultdict(set); lens = {}
SHAPE = collections.defaultdict(set)
def put(p, v): SHAPE[p].add(v)
def shapes(mdl):
    def obj(p, d, values=()):
        for k, v in d.items(): put(p + '.' + k, json.dumps(v) if k in values else {str: 'string', bool: 'boolean', int: 'number', float: 'number', dict: 'object', list: 'array', type(None): 'null'}[type(v)])
    def content(p, c):
        for b in c if isinstance(c, list) else []:
            q = '%s[%s]' % (p, b['type']); obj(q, b, ('type', 'cache_control'))
            if b['type'] == 'image': obj(q + '.source', b['source'], ('type', 'media_type'))
            if b['type'] == 'tool_result': content(q + '.content', b['content'])
            if 'tool' in b: obj(q + '.tool', b['tool'], ('type',)); 'definition' in b['tool'] and obj(q + '.tool.definition', b['tool']['definition'], ('strict', 'eager_input_streaming', 'defer_loading', 'cache_control'))
    for m, tgt, h, d in SEEN:
        obj('body', d, ('stream', 'thinking', 'output_config', 'fallbacks')); content('body.system', d.get('system')); [obj('body.tools[]', t, ('strict', 'eager_input_streaming', 'defer_loading', 'cache_control')) for t in d.get('tools', [])]
        for x in d['messages']: obj('body.messages[]', x, ('role', 'output_config')); content('body.messages[].content', x['content'])
print('--- one scripted conversation per model, through the allowlist')
for mdl in ('claude-sonnet-4-6', 'claude-haiku-4-5', 'claude-opus-4-8', 'claude-opus-5-5', 'claude-fable-5', 'claude-fable-5-2'):
    del SEEN[:]; s, b = session('llm-' + mdl, lambda ws: Boundary('acme/repo', ('http', '127.0.0.1', 9), lambda: None, lambda *a: (False, ''), serve(Fake), ws))
    shutil.copy(S + '/s4/ext_tools.ts', s.ses + '/ro/'); open(s.ws + '/i.png', 'wb').write(png); s.w('ws/a.txt', 'one\n')
    s.w('ses/agent/settings.json', json.dumps(dict(retry=dict(enabled=False), compaction=dict(enabled=True, reserveTokens=1000, keepRecentTokens=50))))
    r = s.pi('-e', s.ses + '/ro/ext_tools.ts', '--model', mdl); out = []
    def last(): return (r.call(type='get_last_assistant_text')['data']['text'] or '').strip()
    r.prompt('SAY hi about mcp_servers and web_fetch'); out.append(last()); r.call(type='set_thinking_level', level='high'); r.prompt('THINK'); out.append(last()); r.prompt('SAY again')
    e, t = tool_text(r.prompt(tool('bash', command='echo in; exit 3'))); out.append('in' in t)
    e, t = tool_text(r.prompt(tool('edit', path='a.txt', edits=[dict(oldText='one', newText='two')]))); out.append(open(s.ws + '/a.txt').read() == 'two\n')
    r.prompt(tool('read', path='i.png')); k = len(r.log); r.send(type='prompt', message='SAY what is this', images=[dict(type='image', data=base64.b64encode(png).decode(), mimeType='image/png')]); r.wait(lambda m: m['type'] == 'agent_settled')
    for lv in ('minimal', 'low', 'medium', 'xhigh', 'max', 'high'): r.call(type='set_thinking_level', level=lv); r.prompt('SAY level')
    r.prompt('SAY after image'); r.call(type='prompt', message='/tools read bash'); time.sleep(.3); r.prompt('SAY fewer tools'); r.call(type='prompt', message='/tools read bash edit write'); time.sleep(.3); r.prompt('SAY more tools')
    k = len(r.log); r.send(type='prompt', message='SLOW'); r.wait(lambda m: m['type'] == 'message_update' and 'word3' in json.dumps(m)); r.call(type='abort'); time.sleep(.3)
    r.call(type='set_thinking_level', level='off'); r.prompt('SAY no thinking'); c = r.call(type='compact', timeout=60); r.prompt('SAY after compaction'); out.append(last())
    f = r.call(type='get_state')['data']['sessionFile']; r.close(); r = s.pi('-e', s.ses + '/ro/ext_tools.ts', '--model', mdl, '--session', f); r.prompt('SAY resumed'); out.append(last()); r.close()
    ref = [x for x in b.log if 'LLM refused' in str(x)]; n = len(SEEN); img = sum(json.dumps(x[3]['messages']).count('"base64"') > 0 for x in SEEN)
    ok(mdl, not ref and c['success'] and img and out == ['hello from the fake model', 'thought', True, True, 'hello from the fake model', 'hello from the fake model'], '%d requests, refused %s, with an image %d, compact %s %s' % (n, ref[:2], img, c['success'], '' if c['success'] else c.get('error')))
    bs = collections.Counter()
    for m, tgt, h, d in SEEN:
        fields['request line'].add(m + ' ' + tgt)
        for x, v in h: hdr[x.lower()].add('<session token>' if v == b.token else re.sub(r':\d+$', ':PORT', v) if x.lower() == 'host' else '<n>' if x.lower() == 'content-length' else v) if x.lower() != 'anthropic-beta' else bs.update([v])
        if 'anthropic-beta' not in [x.lower() for x, _ in h]: bs.update(['(none)'])
        fields['top level'] |= set(d); fields['tool'] |= {x for t in d.get('tools', []) for x in t}
        for x in d['messages']:
            fields['message'] |= set(x)
            for y in x['content'] if isinstance(x['content'], list) else []: fields['block ' + y['type']] |= set(y)
        for x in ('thinking', 'output_config'): x in d and fields[x].add(json.dumps(d[x]))
    shapes(mdl); betas[mdl] = dict(bs); lens[mdl] = max(len(json.dumps(x[3])) for x in SEEN)
print('--- what pi sent'); [print('  ', k, ':', ' | '.join(sorted(v))) for k, v in fields.items()]
print('--- headers'); [print('  ', k, ':', ' | '.join(sorted(v))[:200]) for k, v in sorted(hdr.items())]
print('--- anthropic-beta per model'); [print('  ', k, v) for k, v in betas.items()]
print('--- every field, by path'); [print('  ', k, ':', ' | '.join(sorted(v))[:300]) for k, v in sorted(SHAPE.items())]
json.dump(dict(client='@earendil-works/pi-coding-agent 1.10.0', provider='anthropic', covered='text prompt, thinking levels off to max, thinking and redacted_thinking replay, bash/edit/read tools, failing tool, image from a tool, image prompt, tool list change, abort, compaction, resume',
    request=sorted(fields['request line']), headers={k: sorted(v) for k, v in sorted(hdr.items())}, anthropic_beta=sorted({x for m in betas.values() for v in m for x in v.split(',') if x != '(none)'}), anthropic_beta_by_model={m: sorted(v) for m, v in betas.items()},
    fields={k: sorted(v) for k, v in sorted(SHAPE.items())}), open(S + '/fixtures/llm_requests_pi_1.10.0.json', 'w'), indent=1)
ok('the filter allows no beta, body field, block type or tool field that pi did not send', llm_filter.BETAS == {x for m in betas.values() for v in m for x in v.split(',') if x != '(none)'} and llm_filter.TOP == fields['top level'] and llm_filter.TOOL == fields['tool'] and set(llm_filter.BLOCK) == {b for p in SHAPE for b in re.findall(r'\[(\w+)\]', p)}, [llm_filter.BETAS ^ {x for m in betas.values() for v in m for x in v.split(',') if x != '(none)'}, llm_filter.TOP ^ fields['top level'], llm_filter.TOOL ^ fields['tool'], set(llm_filter.BLOCK) ^ {b for p in SHAPE for b in re.findall(r'\[(\w+)\]', p)}])
print('--- must be refused')
base = dict(model=MODEL, max_tokens=10, stream=True, messages=[dict(role='user', content='hi')], tools=[dict(name='x', input_schema=dict(type='object'))])
def go(body, target='/v1/messages?beta=true', method='POST', headers=()):
    h = email.message.Message(); [h.add_header(k, v) for k, v in dict({'content-type': 'application/json', 'anthropic-version': '2023-06-01'}, **dict(headers)).items()]
    try: return real_check(method, target, h, body if isinstance(body, bytes) else json.dumps(body).encode())[0]
    except llm_filter.Refused as e: return 'refused: %s' % e
def no(n, *a, **k): v = go(*a, **k); ok(n, isinstance(v, str), v)
ok('twin: the plain request passes', isinstance(go(base), bytes)); add = lambda **k: dict(base, **k); blk = lambda *b: add(messages=[dict(role='user', content=list(b))]); sysm = lambda *b: add(messages=[dict(role='user', content='hi'), dict(role='system', content=list(b))])
no('mcp_servers', add(mcp_servers=[dict(type='url', url='https://example.invalid', name='x')])); no('container', add(container='x')); no('PDF by URL', blk(dict(type='document', source=dict(type='url', url='https://example.invalid/?secret')))); no('PDF as base64: pi never sends one', blk(dict(type='document', source=dict(type='base64', media_type='application/pdf', data='')))); no('search_result', blk(dict(type='search_result', source='https://example.invalid', title='x', content=[]))); no('unknown field', add(context_management={}))
for t in ('web_search_20250305', 'web_search_20260318', 'web_fetch_20250910', 'web_fetch_20260318', 'code_execution_20250825', 'mcp_toolset', 'bash_20250124', 'tool_search_tool_regex_20251119', None, ['web_fetch_20260318']): no('tool type %s' % t, add(tools=base['tools'] + [dict(type=t, name='web_fetch')]))
no('server tool added mid-conversation', sysm(dict(type='tool_addition', tool=dict(type='tool_definition', definition=dict(type='web_fetch_20260318', name='web_fetch'))))); no('MCP toolset added mid-conversation', sysm(dict(type='tool_addition', tool=dict(type='mcp_toolset', mcp_server_name='x'))))
ok('twin: an ordinary tool added mid-conversation passes', isinstance(go(sysm(dict(type='tool_addition', tool=dict(type='tool_definition', definition=dict(name='y', input_schema=dict(type='object')))))), bytes))
no('image by URL (Anthropic would fetch it: a way out)', blk(dict(type='image', source=dict(type='url', url='https://example.invalid/?secret')))); no('image by URL inside a tool result', blk(dict(type='tool_result', tool_use_id='x', content=[dict(type='image', source=dict(type='url', url='https://example.invalid'))])))
no('image by file id', blk(dict(type='image', source=dict(type='file', file_id='f')))); no('document', blk(dict(type='document', source=dict(type='url', url='https://example.invalid')))); no('container_upload', blk(dict(type='container_upload', file_id='f'))); no('mcp_tool_use', blk(dict(type='mcp_tool_use', id='x', name='y', server_name='z', input={})))
raw_ = json.dumps(base)[:-1]; no('duplicate key hides mcp_servers', (raw_ + ', "metadata": {}, "metadata": {"user_id": "x"}}').encode()); no('duplicate tools key', (raw_ + ', "tools": [{"type":"web_fetch_20260318","name":"w"}]}').encode()); no('escaped key', (raw_ + ', "mcp\\u005fservers": []}').encode()); no('NaN', (raw_ + ', "temperature": NaN}').encode()); no('trailing data', json.dumps(base).encode() + b'{}'); no('UTF-16', json.dumps(base).encode('utf-16')); no('deep nesting', b'[' * 200000)
for v in ('mcp-client-2025-11-20', 'files-api-2025-04-14', 'code-execution-2025-08-25', 'inline-tools-2026-09-15, mcp-client-2025-11-20', 'oauth-2025-04-20'): no('beta ' + v, base, headers={'anthropic-beta': v})
for m, t in (('GET', '/v1/models'), ('POST', '/v1/files'), ('POST', '/v1/messages/batches'), ('POST', '/v1/messages/count_tokens'), ('POST', '/v1/messages'), ('POST', '/v1/messages?beta=true&x=1'), ('GET', '/v1/messages?beta=true')): no('%s %s' % (m, t), base, target=t, method=m)
print('failed:', bad); sys.exit(bool(bad))
