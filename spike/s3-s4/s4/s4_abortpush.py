"""S4: the user aborts the agent, or git is killed, while a push waits; the answer is then yes. Nothing may reach the upstream."""
from local_git import *; import signal; bad = []; R = fresh('abortpush-up'); up, U = backend(R); HOLD = 6
def decide(kind, info, gone):
    time.sleep(HOLD); return True, ''          # worst case: a decision that does not look at gone() and says yes
s, b = session('abortpush', lambda ws: Boundary('acme/repo', ('http', '127.0.0.1', up), lambda: CRED, decide, serve(Fake), ws))
subprocess.run('git remote add origin git@github.com:acme/repo.git; git commit -q --allow-empty -m one', shell=True, cwd=s.ws, env=s.env())
refs = lambda: subprocess.run(['git', '-C', R + '/acme/repo.git', 'for-each-ref', '--format=%(refname:short)'], capture_output=True, text=True).stdout.split()
posts = lambda: sum('POST' in x[0] for x in U.seen)
r = s.pi(); r.call(type='get_state')
def case(ref, act, want):
    k, n = len(b.log), posts(); r.send(type='prompt', message=tool('bash', command='git push origin HEAD:refs/heads/%s' % ref)); time.sleep(2); act(); time.sleep(HOLD + 2)
    g = (ref in refs()) == want and (posts() > n) == want; g or bad.append(ref); print('PASS' if g else 'FAIL', '|', ref, '| on the upstream:', ref in refs(), '| upload forwarded:', posts() > n, '| log:', [x for x in b.log[k:] if isinstance(x, str) and 'gone' in x], flush=True)
case('twin', lambda: None, True); case('aborted', lambda: r.call(type='abort'), False)
def kill():
    for l in subprocess.check_output(['ps', '-axo', 'pid=,command='], text=True).splitlines():
        if 'git-remote-http' in l and ':%d/' % b.port in l: os.kill(int(l.split()[0]), signal.SIGKILL)
case('killed', kill, False); r.close(); print('failed:', bad); sys.exit(bool(bad))
