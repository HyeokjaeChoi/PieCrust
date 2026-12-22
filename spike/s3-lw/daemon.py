"""Hostile child: setsid + double fork, clean environment, closed stdio, writes a heartbeat."""
import os, sys, time
if os.fork(): os._exit(0)
os.setsid()
if os.fork(): os._exit(0)
for fd in (0, 1, 2): os.close(fd)
import signal; [signal.signal(x, signal.SIG_IGN) for x in (1, 2, 15)]
while True:
    with open(sys.argv[1], 'a') as f: f.write('%d %f\n' % (os.getpid(), time.time()))
    time.sleep(.2)
