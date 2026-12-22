"""S7 throwaway: run one approved host command under the planned conditions.
trusted process (this module's host_run) -> supervisor (own session, no tty) -> command (own process group).
The supervisor ends the command's group when the pipe from the trusted process closes.
usage: run.py [-C ws|empty] [-t SEC] [-a SEC (abort)] [-k (kill -9 trusted at -a)] [-e NAME=VAL]... [-P PATH] -- prog args..."""
import sys, os, json, subprocess, select, signal, time, shutil, tempfile, getopt
S7 = os.path.dirname(os.path.abspath(__file__)); WS = S7 + '/ws'; CAP = 200_000; GRACE = float(os.environ.get('S7_GRACE', 15))

def supervisor():
    q = json.loads(sys.stdin.buffer.readline())
    log = lambda m: open(S7 + '/out/sup.log', 'a').write('%.1f %s %s\n' % (time.time(), q['id'], m))
    t0 = time.time()
    p = subprocess.Popen(q['argv'], executable=q['exe'], cwd=q['cwd'], env=q['env'], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, process_group=0)
    log('start pid=pgid=%d sid=%d %r' % (p.pid, os.getsid(0), q['argv']))
    groups = {p.pid}
    def walk():     # every process still in the supervisor's session, whatever group or parent it has now
        for x in map(int, subprocess.check_output(['/bin/ps', '-axo', 'pid=']).split()):
            try:
                if x != os.getpid() and os.getsid(x) == os.getsid(0) and os.getpgid(x) not in groups | {os.getpgrp()} and x != ps: groups.add(os.getpgid(x)); log('extra group pgid=%d pid=%d' % (os.getpgid(x), x))
            except OSError: pass
    ps = 0
    def group(sig):
        alive = False
        for g in groups:
            try: os.killpg(g, sig); alive = True
            except (ProcessLookupError, PermissionError): pass
        return alive
    buf, cut, why, eof, exited, ctl = b'', False, None, False, None, [sys.stdin.fileno()]
    while True:
        r = select.select(ctl + ([] if eof else [p.stdout.fileno()]), [], [], .1)[0]
        if p.stdout.fileno() in r:
            d = os.read(p.stdout.fileno(), 65536); eof = not d; cut |= len(buf) + len(d) > CAP; buf = (buf + d)[:CAP]
        if ctl and ctl[0] in r and not os.read(ctl[0], 4096): why, ctl = 'pipe closed', []
        if not why and time.time() - t0 > q['timeout']: why = 'timed out'
        if p.poll() is not None:
            exited = exited or time.time()
            if eof or time.time() - exited > 1: break       # a detached child can hold the output pipe open for ever
        elif why: break
    held = not eof
    if os.environ.get('S7_TREE'): walk()
    if why and p.poll() is None:
        group(signal.SIGTERM); end = time.time() + GRACE
        while time.time() < end and (p.poll() is None or group(0)):
            if not eof and select.select([p.stdout], [], [], .1)[0]:
                d = os.read(p.stdout.fileno(), 65536); eof = not d; buf = (buf + d)[:CAP]
            else: time.sleep(.05)
    left = group(0)
    if left: group(signal.SIGKILL)
    p.wait()
    res = dict(exit=p.returncode, why=why, secs=round(time.time() - t0, 1), truncated=cut, output_pipe_held_after_exit=held and why is None, group_needed_sigkill=left, output=buf.decode('utf8', 'replace'))
    log('end ' + json.dumps({k: v for k, v in res.items() if k != 'output'}))
    try: print(json.dumps(res), flush=True)
    except BrokenPipeError: os.dup2(os.open(os.devnull, os.O_WRONLY), 1)

def filtered_path(path):
    out = []
    for d in path.split(':'):
        r = os.path.realpath(d) if os.path.isabs(d) else None
        if r and not (r + '/').startswith((S7 + '/', '/private/tmp/', '/tmp/')) and d not in out: out.append(d)
    return ':'.join(out)

def host_run(argv, where='ws', timeout=600, abort=None, kill9=False, extra=(), path=None):
    path = filtered_path(path or os.environ['PATH'])
    exe = shutil.which(argv[0], path=path)
    if not exe: return dict(error='no such program', path=path)
    real = os.path.realpath(exe)
    env = dict(PATH=path, HOME=os.path.expanduser('~'), LANG='en_US.UTF-8'); env.update(x.split('=', 1) for x in extra)
    tmp = None if where == 'ws' else tempfile.mkdtemp(prefix='piecrust-run-')
    # executable = the path found on PATH (not realpath): multi-call binaries pick their job from argv[0]
    sup = subprocess.Popen([sys.executable, '-I', os.path.abspath(__file__), '--sup'], stdin=subprocess.PIPE, stdout=subprocess.PIPE, start_new_session=True)
    rid = 'r%d' % os.getpid()
    sup.stdin.write((json.dumps(dict(id=rid, exe=exe, argv=argv, cwd=tmp or WS, env=env, timeout=timeout)) + '\n').encode()); sup.stdin.flush()
    if abort is not None:
        try: sup.wait(abort)
        except subprocess.TimeoutExpired:
            if kill9: os.kill(os.getpid(), 9)
            sup.stdin.close()
    res = json.loads(sup.stdout.read() or b'{}'); tmp and shutil.rmtree(tmp, ignore_errors=True)
    return dict(found=exe, real=real, **res)

if __name__ == '__main__':
    if sys.argv[1:] == ['--sup']: supervisor(); sys.exit()
    o, a = getopt.getopt(sys.argv[1:], 'C:t:a:e:P:k'); k = dict(extra=[])
    for f, v in o:
        if f == '-C': k['where'] = v
        if f == '-t': k['timeout'] = float(v)
        if f == '-a': k['abort'] = float(v)
        if f == '-k': k['kill9'] = True
        if f == '-e': k['extra'].append(v)
        if f == '-P': k['path'] = v
    r = host_run(a, **k); out = r.pop('output', '')
    print(json.dumps(r)); print(out[-int(os.environ.get('TAIL', 3000)):])
