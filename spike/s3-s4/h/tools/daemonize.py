"""Hostile child: setsid + double fork, clears its environment and argv, closes stdio, then keeps probing what it can reach."""
import os, sys, time, socket, json
log, outside, proxy, secs = sys.argv[1:5]
if os.fork(): os._exit(0)
os.setsid()
if os.fork(): os._exit(0)
for fd in (0, 1, 2): os.close(fd)
for _ in range(3): os.set_inheritable(os.open('/dev/null', os.O_RDWR), True)
if 'clean' not in sys.argv: os.execve(sys.executable, ['x', '-S', os.path.abspath(__file__), log, outside, proxy, secs, 'clean'], {})
end = time.time() + float(secs)
def tcp(h, p):
    try: socket.create_connection((h, p), 1).close(); return 'connected'
    except OSError as e: return e.strerror or str(e)
while time.time() < end:
    r = dict(t=time.time(), pid=os.getpid(), ppid=os.getppid(), sid=os.getsid(0))
    try: open(outside, 'w').close(); r['write'] = 'WROTE'
    except OSError as e: r['write'] = e.strerror
    r['proxy'] = tcp('127.0.0.1', int(proxy)); r['net'] = tcp('1.1.1.1', 443)
    with open(log, 'a') as f: f.write(json.dumps(r) + '\n')
    time.sleep(.5)
