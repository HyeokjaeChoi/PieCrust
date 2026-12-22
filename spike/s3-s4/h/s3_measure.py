"""S3: spawn to first get_state response, and memory, inside and outside the sandbox."""
from common import *; import statistics as st
port, P = stack()
def foot(pid):
    o = subprocess.run(['footprint', '-p', str(pid)], capture_output=True, text=True).stdout
    l = [x for x in o.splitlines() if 'Footprint:' in x]; return l[0].split('Footprint:')[1].split('(')[0].strip() if l else '?'
rss = lambda pid: int(subprocess.run(['ps', '-o', 'rss=', '-p', str(pid)], capture_output=True, text=True).stdout) // 1024
for box in (True, False):
    for cache in ('cold compile cache', 'warm compile cache'):
        ts = []
        s = Session(fresh('m'), port)
        for i in range(11):
            if cache[0] == 'c': s = Session(fresh('m'), port)
            r = s.pi(sandbox=box); r.call(type='get_state'); ts.append((time.time() - r.t0) * 1000)
            if i < 10: r.close()
        ts = ts[1:]; idle = (rss(r.p.pid), foot(r.p.pid))
        for _ in range(10): r.prompt(tool('bash', command='seq 1 2000'))
        print('sandbox' if box else 'no sandbox', '|', cache, '| ready ms median %.0f min %.0f max %.0f' % (st.median(ts), min(ts), max(ts)), '| idle rss %d MB footprint %s' % idle, '| after 10 turns rss %d MB footprint %s' % (rss(r.p.pid), foot(r.p.pid)), flush=True); r.close()
b = []
for _ in range(20): t = time.time(); s.run('true'); b.append((time.time() - t) * 1000)
u = []
for _ in range(20): t = time.time(); s.run('true', sandbox=False); u.append((time.time() - t) * 1000)
print('bash -c true: sandboxed %.1f ms, plain %.1f ms' % (st.median(b), st.median(u)))
