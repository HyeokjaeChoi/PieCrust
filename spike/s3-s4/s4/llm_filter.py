"""What pi 1.10.0 sends to Anthropic, as an allowlist. check() returns the body and headers to send upstream, built from the parsed request;
nothing is copied through. Everything Anthropic would run or fetch for the caller (server tools, MCP, containers, URL and file sources) is outside the list.
Matching is by structure, so a conversation that merely talks about mcp_servers passes."""
import json
class Refused(Exception): pass
BETAS = {'interleaved-thinking-2025-05-14', 'server-side-fallback-2026-07-01',      # fallback = another model answers, no tool or network
         'mid-conversation-output-config-2026-07-01', 'thinking-binding-controls-2026-08-01', 'inline-tools-2026-09-15'}
TOP = {'model', 'messages', 'max_tokens', 'stream', 'system', 'tools', 'thinking', 'output_config', 'fallbacks'}
TOOL = {'name', 'description', 'input_schema', 'strict', 'eager_input_streaming', 'cache_control', 'defer_loading'}     # no 'type': pi never sends one, and every server-side tool needs one
CC = {'cache_control'}
BLOCK = {'text': {'text'} | CC, 'image': {'source'} | CC, 'thinking': {'thinking', 'signature'}, 'redacted_thinking': {'data'},
         'tool_use': {'id', 'name', 'input'} | CC, 'tool_result': {'tool_use_id', 'content', 'is_error'} | CC, 'tool_addition': {'tool'} | CC, 'tool_removal': {'tool'} | CC}
def need(c, why):
    if not c: raise Refused(why)
def keys(d, allowed, where):
    need(isinstance(d, dict), where + ' is not an object'); x = set(d) - allowed; need(not x, '%s: field not allowed: %s' % (where, ', '.join(sorted(x))[:80]))
def unique(pairs):
    d = dict(pairs); need(len(d) == len(pairs), 'duplicate JSON key'); return d
def bad_number(x): raise Refused('not JSON: ' + x)
def tool(t):
    need(isinstance(t, dict) and 'type' not in t, 'server-side or built-in tool: %s' % str(t.get('type') if isinstance(t, dict) else t)[:40]); keys(t, TOOL, 'tool')
def blocks(c, where, allowed):
    if isinstance(c, str): return
    need(isinstance(c, list), where + ' is not a list')
    for b in c:
        t = b.get('type') if isinstance(b, dict) else None; need(isinstance(t, str) and t in allowed, '%s: block type not allowed: %s' % (where, str(t)[:40])); keys(b, BLOCK[t] | {'type'}, t)
        if t == 'image': keys(b['source'], {'type', 'media_type', 'data'}, 'image source'); need(b['source'].get('type') == 'base64', 'image source must be base64')     # url: Anthropic would fetch it
        if t == 'tool_result': blocks(b.get('content', ''), t, {'text', 'image'})
        if t == 'tool_addition': keys(b['tool'], {'type', 'definition'}, t); need(b['tool'].get('type') == 'tool_definition', t); tool(b['tool'].get('definition'))
        if t == 'tool_removal': keys(b['tool'], {'type', 'name'}, t); need(b['tool'].get('type') == 'tool_reference', t)
def check(method, target, headers, body, models=None):
    need((method, target) == ('POST', '/v1/messages?beta=true'), 'only POST /v1/messages?beta=true')
    need((headers.get('content-type') or '').lower() == 'application/json', 'content type'); need(headers.get('anthropic-version') == '2023-06-01', 'anthropic-version')
    betas = [x.strip() for v in (headers.get_all('anthropic-beta') or []) for x in v.split(',') if x.strip()]
    need(set(betas) <= BETAS, 'anthropic-beta not allowed: ' + ', '.join(sorted(set(betas) - BETAS))[:120])
    try: d = json.loads(body.decode('utf-8'), object_pairs_hook=unique, parse_constant=bad_number)
    except (ValueError, RecursionError) as e: raise Refused('body is not JSON')
    keys(d, TOP, 'request'); need(d.get('stream') is True, 'stream must be true')
    for m in [d.get('model')] + [f.get('model') for f in d.get('fallbacks', []) if keys(f, {'model'}, 'fallback') is None]: need(isinstance(m, str) and (models is None or m in models), 'model not allowed')
    blocks(d.get('system', ''), 'system', {'text'}); [tool(t) for t in d.get('tools', [])]
    for k, a in dict(thinking={'type', 'display', 'budget_tokens', 'block_binding'}, output_config={'effort'}).items():
        if k in d: keys(d[k], a, k)
    need(isinstance(d.get('messages'), list), 'messages')
    for m in d['messages']:
        keys(m, {'role', 'content', 'output_config'}, 'message'); need(m.get('role') in ('user', 'assistant', 'system'), 'role')
        if 'output_config' in m: keys(m['output_config'], {'effort'}, 'message output_config')
        blocks(m.get('content', ''), 'message', set(BLOCK))
    h = {'Content-Type': 'application/json', 'Accept': 'application/json', 'anthropic-version': '2023-06-01', 'User-Agent': 'piecrust'}
    if betas: h['anthropic-beta'] = ','.join(betas)
    return json.dumps(d, ensure_ascii=False).encode('utf-8', 'surrogatepass'), h
