"""S4: how long will the git client wait? Local upstream. python3 s4_hold.py <seconds> <notice 0|1>. Client giving up: s4_abortpush.py"""
from local_git import *; hold = float(sys.argv[1]); R = fresh('hold-up' + sys.argv[2]); up, U = backend(R); T = [hold]
def decide(kind, info, gone):
    end = time.time() + T[0]
    while time.time() < end:
        if gone(): return True, ''
        time.sleep(.2)
    return True, ''
s, b = session('hold' + sys.argv[2], lambda ws: Boundary('acme/repo', ('http', '127.0.0.1', up), lambda: CRED, decide, serve(Fake), ws, notice=sys.argv[2] == '1'))
subprocess.run('git remote add origin git@github.com:acme/repo.git', shell=True, cwd=s.ws, env=s.env())
a = time.time(); print('hold %.0f s, notice %s:' % (hold, sys.argv[2]), s.run('echo 1 > a && git add a && git commit -qm one && git push origin HEAD:refs/heads/f', timeout=hold + 60)[0], '%.0f s' % (time.time() - a), flush=True)
