"""S3: SIGKILL the parent. Who survives, is it still confined, can the next start find it?"""
from common import *; import signal, sys, find_orphans
if sys.argv[1:] and sys.argv[1] == 'parent':     # the process that will be killed: owns proxy, fake upstream and pi
    root, mode = sys.argv[2:4]; port, P = stack(); s = Session(root, port, git=False)
    shutil.copy(H + '/tools/daemonize.py', s.ses + '/ro/daemonize.py')
    r = s.pi(); r.call(type='get_state')
    hold = 'trap "" HUP TERM; sleep 47.25' if mode == 'busy' else 'echo x'
    c = 'python3 $GIT_CONFIG_GLOBAL/../daemonize.py $TMPDIR/orphan.log %s/leak %d 40; (trap "" HUP; exec sleep 47.5) >/dev/null 2>&1 & %s' % (root, port, hold)
    c = c.replace('$GIT_CONFIG_GLOBAL/..', s.ses + '/ro')
    if mode == 'stream': r.prompt(tool('bash', command=c)); r.send(type='prompt', message='SLOW')
    else: r.send(type='prompt', message=tool('bash', command=c))
    time.sleep(2); print(json.dumps(dict(pi=r.p.pid, port=port)), flush=True); time.sleep(300)
for mode in ('busy', 'stream', 'idle'):
    root = fresh('orphan-' + mode); p = subprocess.Popen([sys.executable, '-u', __file__, 'parent', root, mode], stdout=subprocess.PIPE, text=True)
    i = json.loads(p.stdout.readline()); ses = root + '/ses'
    name = lambda q: subprocess.run(['ps', '-o', 'pid=,ppid=,pgid=,stat=,command=', '-p', str(q)], capture_output=True, text=True).stdout.strip().replace(root, '<run>')[:110]
    print('==', mode, '| before:', len(find_orphans.find(ses)), 'sandboxed processes'); os.kill(p.pid, signal.SIGKILL); t = time.time()
    while find_orphans.may(i['pi'], 'file-write-data', ses + '/tmp') and L_alive(i['pi']) and time.time() - t < 12 if (L_alive := lambda q: subprocess.run(['ps', '-p', str(q)], capture_output=True).returncode == 0) else 0: time.sleep(.05)
    print('   pi', 'STILL ALIVE after 12 s' if L_alive(i['pi']) else 'gone after %.1f s' % (time.time() - t)); time.sleep(2.5)
    f = find_orphans.find(ses); print('   survivors found by the kernel query:'); [print('     ', name(q)) for q in f]
    g = subprocess.run(['pgrep', '-f', root], capture_output=True, text=True).stdout.split(); print('   found by argv search only:', len(g))
    lines = [json.loads(l) for l in open(ses + '/tmp/orphan.log')]; late = [l for l in lines if l['t'] > t + 1]
    print('   orphan after the kill:', {k: sorted({l[k] for l in late}) for k in ('ppid', 'write', 'proxy', 'net')}, 'wrote outside:', os.path.exists(root + '/leak'))
    port2 = serve(Fake, i['port']); time.sleep(1.2); late = [json.loads(l) for l in open(ses + '/tmp/orphan.log')][-1]; print('   someone else now listens on the old port; orphan says:', late['proxy'])
    for _ in range(3): [os.kill(q, signal.SIGKILL) for q in find_orphans.find(ses)]; time.sleep(.2)
    print('   after kill loop:', find_orphans.find(ses))
