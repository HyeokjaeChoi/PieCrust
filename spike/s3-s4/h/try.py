"""Scratch: does the profile start pi, and what does the kernel deny? python3 try.py [seconds of log]"""
from common import *; import collections, re
port, P = stack(); s = Session(fresh('try'), port); t = time.time()
print(s.run('id -un; git --version; node -v; echo hi > a; cat a; python3 -c "print(1)"'))
r = s.pi()
try:
    print(r.call(type='get_state')['success'], time.time() - r.t0)
    print([m['type'] for m in r.prompt('SAY')][-1:]); print(tool_text(r.prompt(tool('bash', command='git add a && git commit -qm x && git log --oneline')))); print('exit', r.close())
except Exception as e: print('ERR', repr(e))
print(r.err.decode()[:3000])
time.sleep(1); print('\n'.join('%4d %s' % (n, l) for l, n in collections.Counter(re.sub(r'\(\d+\)', '', x) for x in denials(t)).most_common(60)))
