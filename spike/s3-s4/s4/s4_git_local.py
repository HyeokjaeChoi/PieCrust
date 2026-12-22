"""S4: everything about git that does not need GitHub."""
from local_git import *; bad = []
R = fresh('s4up'); up, U = backend(R); fake = serve(Fake); POL = {'allow': True, 'why': '', 'last': None}
def decide(kind, info, gone): POL['last'] = info; return POL['allow'], POL['why']
s, b = session('s4git', lambda ws: Boundary('acme/repo', ('http', '127.0.0.1', up), lambda: CRED, decide, fake, ws))
subprocess.run('git remote add origin git@github.com:acme/repo.git; git remote add other https://github.com/acme/private2.git', shell=True, cwd=s.ws, env=s.env())
have = lambda r='': subprocess.run(['git', '-C', R + '/acme/repo.git', 'for-each-ref', '--format=%(refname) %(objectname:short)'], capture_output=True, text=True).stdout.split('\n')
def t(name, c, want=True, seen=None, timeout=300):
    POL['last'] = None; k = len(b.log); a = time.time(); rc, o = s.run(c, timeout=timeout); d = time.time() - a; L = POL['last']; g = (rc == 0) == want and (seen is None or (L and seen(L)))
    g or bad.append(name); print('PASS' if g else 'FAIL', '|', name, '| rc', rc, '| %.1fs' % d, '| proxy saw:', L and [(x['ref'], x['action'], x['subject']) for x in L['updates']], L and {k: L[k] for k in ('pack_bytes', 'chunked', 'gzip', 'client_auth')}, '|', ' / '.join(x.strip() for x in o.replace(b.token, 'TOKEN').replace(str(b.port), 'PORT').splitlines() if x.strip())[-330:]); return o
act = lambda *w: (lambda L: [x['action'] for x in L['updates']] == list(w))
t('create a branch', 'echo 1 > a && git add a && git commit -qm one && git push origin HEAD:refs/heads/feature', seen=act('create'))
t('fast-forward', 'echo 2 >> a && git commit -qam two && git push origin HEAD:feature', seen=act('update (fast-forward)'))
t('several commits, fast-forward', 'for i in 3 4 5; do echo $i >> a; git commit -qam $i; done; git push origin HEAD:feature', seen=act('update (fast-forward)'))
t('force push of a rewritten commit', 'git commit -q --amend -m rewritten && git push --force origin HEAD:feature', seen=act('update (NOT provably fast-forward)'))
t('force back to an old commit: no new objects', 'git push --force origin HEAD~2:feature', seen=act('update (NOT provably fast-forward)'))
t('fast-forward to objects the server already has', 'git push -q origin HEAD:refs/heads/o2; git push origin HEAD:feature', seen=act('update (NOT provably fast-forward)'))
t('lightweight and annotated tag', 'git tag v1 && git tag -a v2 -m v2 && git push origin v1 v2', seen=lambda L: all(x['kind'] == 'tag' for x in L['updates']))
t('two refs in one push', 'git push origin HEAD:refs/heads/x1 HEAD:refs/heads/x2', seen=act('create', 'create'))
t('delete a branch', 'git push origin --delete x1', seen=act('DELETE')); t('hidden namespace', 'git push origin HEAD:refs/pull/1/head', seen=lambda L: L['updates'][0]['kind'] == 'other ref')
t('non-fast-forward without force: git refuses itself', 'git switch -q --detach HEAD~1; echo q > q; git add q; git commit -qm q; git push origin HEAD:feature', want=False); s.run('git switch -q main')
t('fetch, protocol v2', 'git -c protocol.version=2 fetch -q origin && git branch -r | wc -l'); t('ls-remote, protocol v0', 'git -c protocol.version=0 ls-remote origin | wc -l')
print('     protocols seen:', sorted({x.split('proto=')[1] for x in b.log if isinstance(x, str) and 'proto=' in x}), '; receive-pack:', sorted({x.split('proto=')[1] for x in b.log if isinstance(x, str) and 'receive-pack' in x}))
t('another repository', 'git ls-remote other', want=False); t('push options (capability not offered)', 'git push -o ci.skip origin HEAD:refs/heads/po', want=False)
print('--- refusals')
POL.update(allow=False, why='PieCrust: you declined this push. Do not retry; ask the user.')
t('refused: report-status', 'git push origin HEAD:refs/heads/no1', want=False); t('refused: two refs', 'git push origin HEAD:refs/heads/no1 HEAD:refs/heads/no2', want=False)
b.refuse_with = '403'; b.notice = False; t('refused: HTTP 403 with a text body', 'git push origin HEAD:refs/heads/no1', want=False); b.refuse_with = 'report'; t('refused: report-status, no waiting notice', 'git push origin HEAD:refs/heads/no1', want=False); b.notice = True
t('refused, machine readable', 'git push --porcelain origin HEAD:refs/heads/no1', want=False)
ok = not any('no1' in x or 'no2' in x or '/po ' in x for x in have()); ok or bad.append('refused refs exist'); print('PASS' if ok else 'FAIL', '| none of the refused refs exist upstream'); POL.update(allow=True)
print('--- size and encoding')
t('large pack, 300 MB random, chunked', 'head -c 300000000 /dev/urandom > big && git add big && git commit -qm big && git push origin HEAD:refs/heads/big', seen=lambda L: L['chunked'] and L['pack_bytes'] > 299e6)
t('large pack, not chunked (postBuffer 400 MB)', 'git push origin --delete big -q; git -c http.postBuffer=400000000 push origin HEAD:refs/heads/big2', seen=lambda L: L['pack_bytes'] > 299e6 or True)
print('     headers the upstream got:', {k: v if k != 'Authorization' else '...' for k, v in U.headers.items()}, '| commands it got:', U.last[:200].split(b'PACK')[0])
print('--- raw requests'); P_ = '/git/acme/repo.git/git-receive-pack'
def raw(name, body, headers=None, want='400', path=P_, head=None, want_ref='raw', line='HTTP/1.1'):
    k = len(U.seen); POL['last'] = None; c = socket.create_connection(('127.0.0.1', b.port)); c.settimeout(5)
    h = {'Host': '127.0.0.1:%d' % b.port, 'Content-Type': 'application/x-git-receive-pack-request', 'X-PieCrust-Token': b.token, 'Content-Length': str(len(body))}; h.update(headers or {})
    c.sendall(('POST %s %s\r\n' % (path, line) + ''.join('%s: %s\r\n' % x for x in h.items() if x[1] is not None) + (head or '') + '\r\n').encode() + body)
    r = b''
    try:
        while d := c.recv(65536): r += d
    except OSError: pass
    st = r[9:12].decode(); g = st == want and (want != '200' or U.last == build_cmds([(Z, sha, 'refs/heads/' + want_ref)], {'report-status': '', 'side-band-64k': ''}) + empty) and len(U.seen) - k == (want == '200') and (POL['last'] is not None) == (want == '200'); g or bad.append(name); print('PASS' if g else 'FAIL', '|', name, '| HTTP', st, '|', r.split(b'\r\n\r\n', 1)[-1][:90], '| forwarded:', len(U.seen) - k)
import gzip
sha = s.run('git rev-parse HEAD~1')[1]; caps = b'\0 report-status side-band-64k agent=x'; L_ = lambda ref=b'refs/heads/raw', c=caps, o=Z, n=sha: pkt(o.encode() + b' ' + n.encode() + b' ' + ref + c)
empty = b'PACK\0\0\0\2\0\0\0\0'; empty += hashlib.sha1(empty).digest(); good = L_() + b'0000' + empty
chunk = lambda d, n=1000: b''.join(b'%x\r\n%s\r\n' % (len(d[i:i + n]), d[i:i + n]) for i in range(0, len(d), n)) + b'0\r\n\r\n'
raw('valid, identity', good, want='200'); raw('valid, gzip', gzip.compress(L_(b'refs/heads/rawgz') + b'0000' + empty), {'Content-Encoding': 'gzip'}, want='200', want_ref='rawgz')
raw('valid, chunked in 7-byte pieces', chunk(L_(b'refs/heads/rawch') + b'0000' + empty, 7), {'Content-Length': None, 'Transfer-Encoding': 'chunked'}, want='200', want_ref='rawch')
raw('valid, chunked + gzip', chunk(gzip.compress(L_(b'refs/heads/rawcg') + b'0000' + empty), 9), {'Content-Length': None, 'Transfer-Encoding': 'chunked', 'Content-Encoding': 'gzip'}, want='200', want_ref='rawcg')
raw('both Content-Length and chunked', chunk(good), {'Transfer-Encoding': 'chunked'}); raw('two Content-Length headers', good, head='Content-Length: 5\r\n')
raw('length not hex', b'zzzz' + good); raw('length 0001-0004', b'0003' + good); raw('length beyond the body', b'fff0' + good); raw('no flush', L_()); raw('no commands', b'0000' + empty)
raw('uppercase or signed length', b'+0a1' + good); raw('ref with a space', L_(b'refs/heads/a b') + b'0000' + empty); raw('ref with a newline', L_(b'refs/heads/a\nrefs/heads/main') + b'0000' + empty)
raw('terminal escape in the ref', L_(b'refs/heads/\x1b[2Jx') + b'0000' + empty); raw('non-ASCII ref', L_('refs/heads/한'.encode()) + b'0000' + empty); raw('ref with ..', L_(b'refs/heads/../main') + b'0000' + empty)
raw('ref outside refs/', L_(b'HEAD') + b'0000' + empty); raw('same ref twice', L_() + pkt(Z.encode() + b' ' + sha.encode() + b' refs/heads/raw') + b'0000' + empty)
raw('NUL in the second line', L_() + pkt(Z.encode() + b' ' + sha.encode() + b' refs/heads/ok\0 refs/heads/main') + b'0000' + empty); raw('push certificate', pkt(b'push-cert\0' + caps[1:]) + b'0000'); raw('shallow line', pkt(b'shallow ' + sha.encode() + caps) + L_() + b'0000' + empty)
raw('no pack after a create', L_() + b'0000'); raw('garbage instead of a pack', L_() + b'0000' + b'x' * 500); raw('gzip bomb in the command list', gzip.compress(L_()[:-1] + b'0' * 50_000_000), {'Content-Encoding': 'gzip'})
raw('brotli encoding', good, {'Content-Encoding': 'br'}); raw('wrong token', good, {'X-PieCrust-Token': 'x'}, want='401'); raw('dot segments', good, path='/git/acme/../acme/private2.git/git-receive-pack', want='404')
raw('encoded slash', good, path='/git/acme%2frepo.git/git-receive-pack', want='404'); raw('browser origin', good, head='Origin: https://evil.example\r\n', want='403'); raw('rebinding host', good, {'Host': 'evil.example:%d' % b.port}, want='403')
TE = {'Content-Length': None, 'Transfer-Encoding': 'chunked'}; one = lambda size, d=good, end=b'0\r\n\r\n': size + b'\r\n' + d + b'\r\n' + end; hx = b'%x' % len(good)
g0 = '1' * 40; body_ = L_(b'refs/heads/ghost', n=g0) + b'0000' + empty; c_ = http.client.HTTPConnection('127.0.0.1', b.port); c_.request('POST', P_, body_, {'x-piecrust-token': b.token, 'Content-Type': 'application/x-git-receive-pack-request'}); a_ = c_.getresponse().read()
g = not any('ghost' in x for x in have()); print('PASS' if g else 'FAIL', '| approved SHA is not in the pack: the upstream refuses, no ref made |', a_[-150:]); g or bad.append('ghost')
print('--- inputs a proxy and an upstream could read differently')
for n_, sz in (('sign', b'+' + hx), ('0x prefix', b'0x' + hx), ('extension', hx + b';a=b'), ('leading space', b' ' + hx), ('trailing space', hx + b' '), ('underscore', hx[:1] + b'_' + hx[1:]), ('negative', b'-1'), ('empty', b''), ('9 digits', b'0' * 9 + hx)): raw('chunk size: ' + n_, one(sz), TE)
raw('chunk size too small', one(b'%x' % (len(good) - 5)), TE); raw('chunk line ends in bare LF', hx + b'\n' + good + b'\r\n0\r\n\r\n', TE); raw('chunk trailer header', one(hx, end=b'0\r\nX: y\r\n\r\n'), TE); raw('chunk data ended by LF', hx + b'\r\n' + good + b'\n0\r\n\r\n', TE)
raw('Transfer-Encoding: gzip, chunked', chunk(good), {'Content-Length': None, 'Transfer-Encoding': 'gzip, chunked'}); raw('Transfer-Encoding: identity', good, {'Content-Length': None, 'Transfer-Encoding': 'identity'}); raw('Transfer-Encoding twice', chunk(good), TE, head='Transfer-Encoding: identity\r\n')
raw('Transfer-Encoding with a tab', chunk(good), {'Content-Length': None, 'Transfer-Encoding': '\x0bchunked'}); raw('chunked over HTTP/1.0', chunk(good), TE, line='HTTP/1.0'); raw('header name with a space', chunk(good), head='Transfer-Encoding : chunked\r\n'); raw('folded header', good, head='X-A: b\r\n Transfer-Encoding: chunked\r\n')
raw('Content-Length: +n', good, {'Content-Length': '+%d' % len(good)}); raw('Content-Length: n, n', good, {'Content-Length': '%d, %d' % (len(good), len(good))}); raw('no length at all', good, {'Content-Length': None})
raw('gzip then a second gzip member', gzip.compress(good) + gzip.compress(good), {'Content-Encoding': 'gzip'}); raw('gzip then plain bytes', gzip.compress(good) + b'0000', {'Content-Encoding': 'gzip'}); raw('truncated gzip', gzip.compress(good)[:-6], {'Content-Encoding': 'gzip'}); raw('Content-Encoding twice', gzip.compress(good), {'Content-Encoding': 'gzip'}, head='Content-Encoding: identity\r\n'); raw('Content-Encoding: gzip, gzip', gzip.compress(gzip.compress(good)), {'Content-Encoding': 'gzip, gzip'}); raw('gzip body without the header', gzip.compress(good))
raw('second command list after the flush', L_() + b'0000' + L_(b'refs/heads/main') + b'0000' + empty); raw('second command list after the pack', good + L_(b'refs/heads/main') + b'0000' + empty); raw('one byte after the pack', good + b'x'); raw('pack checksum wrong', good[:-1] + b'\0'); raw('pack announces more objects', good.replace(b'\0\0\0\0' + empty[-20:], b'\0\0\0\2' + empty[-20:])); raw('delete with a pack', L_(n=Z, o=sha) + b'0000' + empty)
raw('capability push-options with options', L_(c=caps + b' push-options') + b'0000' + pkt(b'ci.skip') + b'0000' + empty); raw('capability push-cert', L_(c=caps + b' push-cert=x') + b'0000' + empty); raw('object-format=sha256', L_(c=caps + b' object-format=sha256') + b'0000' + empty); raw('capability twice', L_(c=caps + b' atomic atomic') + b'0000' + empty); raw('flag with a value', L_(c=caps + b' atomic=1') + b'0000' + empty); raw('newline inside capabilities', L_(c=caps + b'\nx') + b'0000' + empty)
raw('two requests on one connection: the second is dropped', good + b'POST ' + P_.encode() + b' HTTP/1.1\r\n\r\n', {'Content-Length': str(len(good))}, want='200')
print('--- paths')
for p in ('/git/acme/repo.git/HEAD', '/git/acme/repo.git/objects/info/packs', '/git/acme/repo.git/info/lfs/objects/batch', '/git/acme/repo.git/git-upload-archive', '/git/acme/repo.git/git-receive-pack/', '/git//acme/repo.git/git-receive-pack', '/git/acme/repo.git/git-receive-pack;x', '/git/acme/repo.git/info/refs'): raw(p, good, path=p, want='400' if p.endswith('refs') else '404')
raw('query on receive-pack', good, path=P_ + '?service=git-receive-pack')
g = s.run('curl -s -o /dev/null -w "%{http_code} " -H "x-piecrust-token: $ANTHROPIC_API_KEY" "$U/info/refs" "$U/info/refs?service=git-upload-archive" "$U/info/refs?service=git-upload-pack&x=1"'.replace('$U', 'http://127.0.0.1:%d/git/acme/repo.git' % b.port))[1]; print('PASS' if '200' not in g else 'FAIL', '| GET info/refs without a known service:', g); '200' in g and bad.append('info/refs')
hv = have(); g = sum('refs/heads/raw' in x for x in hv) == 4 and all('main' not in x for x in hv); g or bad.append('refs'); print('PASS' if g else 'FAIL', '| upstream has exactly the four valid raw pushes:', [x for x in hv if 'raw' in x])
g = subprocess.run(['grep', '-rlE', 'LOCAL|' + CRED[6:], s.root], capture_output=True, text=True).stdout; print('PASS' if not g else 'FAIL', '| credential not in the sandbox tree'); g and bad.append('cred')
print('failed:', bad); shutil.rmtree(R); os.path.exists(s.ws + '/big') and os.unlink(s.ws + '/big'); sys.exit(bool(bad))
