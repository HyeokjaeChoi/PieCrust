"""S4 against real GitHub. Forwards updates of refs/heads/spike/s4-push-target only, whatever is asked."""
from boundary import *; bad = []; HOLD = float(sys.argv[1]) if sys.argv[1:] else 360
REF = 'refs/heads/spike/s4-push-target'; REPO = 'HyeokjaeChoi/PieCrust'; cred = github_cred(); plan = []
def decide(kind, info, gone):
    print('   asked:', json.dumps(info), flush=True)
    if [u['ref'] for u in info['updates']] != [REF]: return False, 'PieCrust: only the spike branch may be pushed from this session.'
    hold, ok = plan.pop(0); end = time.time() + hold
    while time.time() < end and not gone(): time.sleep(.2)
    return ok, 'PieCrust: you declined this push.'
s, b = session('s4gh', lambda ws: Boundary(REPO, ('https', 'github.com', 443), cred, decide, serve(Fake), ws))
C = 'git commit -q --allow-empty -m "%s" -m "Co-Authored-By: Claude Opus 5.6 <noreply@anthropic.com>"'
r = s.pi(); r.call(type='get_state')
def t(name, cmd, want=True, timeout=900):
    a = time.time(); e, o = tool_text(r.prompt(tool('bash', command=cmd), timeout)); g = e != want; g or bad.append(name)
    print('PASS' if g else 'FAIL', '|', name, '| %.1fs |' % (time.time() - a), ' / '.join(x.strip() for x in o.replace(str(b.port), 'PORT').splitlines() if x.strip()), flush=True); return o
remote = lambda: subprocess.run(['git', 'ls-remote', 'https://github.com/%s.git' % REPO], capture_output=True, text=True, env=dict(os.environ, GIT_TERMINAL_PROMPT='0', GIT_CONFIG_GLOBAL='/dev/null')).stdout
main0 = [l for l in remote().splitlines() if l.endswith('refs/heads/main')]; REF in remote() and sys.exit('spike branch already exists; not touching it')
t('setup', 'git switch -q --orphan w && echo "Throwaway spike branch. Safe to delete." > SPIKE.md && git add SPIKE.md && ' + C % 'Spike: push through the proxy')
print('remote configured by the host:', subprocess.run(['git', 'remote', 'add', 'origin', 'git@github.com:%s.git' % REPO], cwd=s.ws, env=s.env()).returncode == 0)
plan.append((0, True)); t('create the branch', 'git push origin HEAD:%s 2>&1' % REF); print('   on GitHub:', REF in remote())
plan.append((HOLD, True)); t('push held %.0f s, then allowed' % HOLD, C % 'Spike: held push' + ' && git push origin HEAD:%s 2>&1' % REF)
sha = s.run('git rev-parse HEAD')[1]; g = sha in remote(); g or bad.append('sha'); print('PASS' if g else 'FAIL', '| GitHub has the SHA the client committed')
plan.append((3, False)); t('declined by the user', C % 'Spike: declined' + ' && git push origin HEAD:%s 2>&1' % REF, False)
t('any other ref refused by the proxy, GitHub not asked', 'git push origin HEAD:refs/heads/spike/s4-not-allowed 2>&1', False); s.run('git reset -q --hard HEAD~1')
t('second clone', 'git clone -q -b spike/s4-push-target https://github.com/%s.git $TMPDIR/c2' % REPO)
plan += [(12, True), (0, True)]; q = []
th = threading.Thread(target=lambda: q.append(s.run(C % 'Spike: slow' + ' && git push origin HEAD:%s 2>&1' % REF, timeout=100))); th.start(); time.sleep(4)
q2 = s.run('cd $TMPDIR/c2 && ' + C % 'Spike: overtakes' + ' && git push origin HEAD:%s 2>&1' % REF); th.join(); g = q2[0] == 0 and q[0][0] != 0; g or bad.append('race')
print('PASS' if g else 'FAIL', '| branch moved while the push was held | GitHub:', ' / '.join(q[0][1].replace(str(b.port), 'PORT').splitlines()))
plan.append((0, True)); t('force push', 'git push --force origin HEAD:%s 2>&1' % REF)
plan.append((0, True)); t('delete the branch', 'git push origin --delete spike/s4-push-target 2>&1'); print('   still on GitHub:', REF in remote(), '| main unchanged:', main0 == [l for l in remote().splitlines() if l.endswith('refs/heads/main')])
r.close(); scrub(s.root, r.log, 'push_github.jsonl', [b.token])
raw = base64.b64decode(cred()[6:]).split(b':', 1)[1]; hits = []       # the credential in any form, in any file we leave
for d in (S, os.path.expanduser('~/Projects/PieCrust/research_notes')):
    for p, ds, fs in os.walk(d):
        ds[:] = [x for x in ds if x not in ('node_modules', '.store')]
        for f in fs:
            f = os.path.join(p, f)
            if os.path.isfile(f) and any(x in open(f, 'rb').read() for x in (raw, cred()[6:].encode())): hits.append(f)
hits and bad.append('CREDENTIAL ON DISK'); print('PASS' if not hits else 'FAIL', '| credential in no file:', len(hits)); print('failed:', bad); sys.exit(bool(bad))
