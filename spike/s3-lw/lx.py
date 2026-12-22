"""Linux session: bubblewrap with a private root, one Unix socket per way out, a relay inside, a small seccomp filter."""
from common import *; import glob
PI = os.environ.get('PI_DIR', os.path.join(H, 'node_modules')); PIJS = PI + '/@earendil-works/pi-coding-agent/dist/bundle/cli.js'
NODE = os.path.realpath(shutil.which('node')); NODEDIR = os.path.dirname(os.path.dirname(NODE)); BWRAP = '/usr/bin/bwrap'
RUN = os.environ.get('S3_RUN', os.path.expanduser('~/s3run'))
def seccomp():
    """Allow by default. x86-64 only: refuse other ABIs, sockets outside unix/inet/inet6/netlink (vsock!), kernel keyrings, io_uring, bpf, perf, userfaultfd, TIOCSTI/TIOCLINUX."""
    ins = []; ld = lambda k: ins.append((0x20, 0, 0, k)); ret = lambda v: ins.append((0x06, 0, 0, v)); EPERM, ENOSYS, EAF = 0x50001, 0x50026, 0x50061
    def eq(k, *body): ins.append((0x15, 0, len(body), k)); ins.extend(body)
    R = lambda v: (0x06, 0, 0, v)
    ld(4); ins.append((0x15, 1, 0, 0xC000003E)); ret(0x80000000)          # AUDIT_ARCH_X86_64 or kill
    ld(0); ins.append((0x35, 0, 1, 0x40000000)); ret(ENOSYS)              # x32
    for n in (248, 249, 250, 321, 298, 323): eq(n, R(EPERM))
    for n in (425, 426, 427): eq(n, R(ENOSYS))
    eq(41, (0x20, 0, 0, 16), (0x15, 3, 0, 1), (0x15, 2, 0, 2), (0x15, 1, 0, 10), (0x15, 0, 1, 16), R(0x7FFF0000), R(EAF))
    eq(16, (0x20, 0, 0, 24), (0x15, 1, 0, 0x5412), (0x15, 0, 1, 0x541C), R(EPERM), R(0x7FFF0000))
    ret(0x7FFF0000); return b''.join(struct.pack('=HBBI', *i) for i in ins)
def fresh(name): d = os.path.join(RUN, name); subprocess.run(['rm', '-rf', d]); os.makedirs(d); return os.path.realpath(d)
class Session:
    def __init__(s, root, ports, git=True, mode='private'):
        """ports: {inside port: host Unix socket}. mode: how .git is shown inside: 'names' (binds over the host's .git) or 'private' (a private git directory in its place)."""
        s.root = root; s.ws = root + '/ws'; s.ses = root + '/ses'; s.ports = ports; s.mode = mode; s.extra = []; s.filter = True
        for d in ('ws', 'ses/ro', 'ses/agent', 'ses/sessions', 'ses/home', 'ses/tmp', 'ses/git'): os.makedirs(root + '/' + d, exist_ok=True)
        s.w('ses/ro/models.json', json.dumps(dict(providers=dict(anthropic=dict(baseUrl='http://127.0.0.1:%d' % RELAY)))))
        s.w('ses/ro/settings.json', json.dumps(dict(retry=dict(enabled=False))))
        s.w('ses/ro/gitconfig', '[user]\n\tname = Spike\n\temail = spike@example.invalid\n[gc]\n\tauto = 0\n')
        if git and not os.path.exists(s.ws + '/.git'): subprocess.run(['git', 'init', '-q', '-b', 'main', s.ws], check=True)
    def w(s, rel, txt):
        with open(s.root + '/' + rel, 'w') as f: f.write(txt)
    def env(s):
        return dict(HOME=s.ses + '/home', TMPDIR=s.ses + '/tmp', PATH=os.path.dirname(NODE) + ':/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin', LANG='C.UTF-8', SHELL='/bin/bash', PI_OFFLINE='1',
                    ANTHROPIC_API_KEY='dummy', GIT_CONFIG_GLOBAL=s.ses + '/ro/gitconfig', GIT_CONFIG_NOSYSTEM='1', GIT_ATTR_NOSYSTEM='1')
    def git_binds(s):
        g = s.ws + '/.git'; b = []
        if not os.path.exists(g) or s.mode == 'open': return b
        # every existing nested .git (submodules) and every folder above it becomes a mount point: read-only file, folders that cannot be renamed away
        for p in subprocess.run(['find', s.ws, '-mindepth', '2', '-name', '.git', '-not', '-path', g + '/*', '-prune'], capture_output=True, text=True).stdout.split('\n'):
            if not p: continue
            d = os.path.dirname(p); up = []
            while d != s.ws: up.insert(0, d); d = os.path.dirname(d)
            for d in up: b += ['--bind', d, d]
            b += ['--ro-bind', p, p]
        if s.mode == 'names':
            b += ['--bind', g, g]
            for n, make in (('config', None), ('hooks', None), ('info', None), ('modules', None), ('worktrees', None), ('commondir', '.\n'), ('config.worktree', ''), ('branches', None), ('remotes', None)):
                if not os.path.exists(g + '/' + n):
                    if make is None: os.makedirs(g + '/' + n)   # an absent name could be created inside, so it must exist first
                    else: open(g + '/' + n, 'w').write(make)
                b += ['--ro-bind', g + '/' + n, g + '/' + n]
        else:
            s.private(); b += ['--bind', s.ses + '/git', g, '--ro-bind', g + '/objects', '/run/pc/objects']
        return b
    def private(s):
        """A small private git directory: refs, HEAD, index copied; objects borrowed read-only from the host's; own config and hooks."""
        g, p = s.ws + '/.git', s.ses + '/git'
        if os.path.exists(p + '/HEAD'): return
        for n in ('HEAD', 'index', 'packed-refs', 'refs', 'logs', 'modules', 'info', 'shallow'):
            if os.path.isdir(g + '/' + n): shutil.copytree(g + '/' + n, p + '/' + n, dirs_exist_ok=True)
            elif os.path.exists(g + '/' + n): shutil.copy2(g + '/' + n, p + '/' + n)
        os.makedirs(p + '/objects/info', exist_ok=True); open(p + '/objects/info/alternates', 'w').write('/run/pc/objects\n')
        open(p + '/config', 'w').write('[core]\n\trepositoryformatversion = 0\n\tfilemode = true\n\tbare = false\n\tlogallrefupdates = true\n')
    def argv(s, cmd, fd=None):
        a = [BWRAP, '--unshare-all', '--unshare-user', '--disable-userns', '--die-with-parent', '--new-session', '--hostname', 'sandbox', '--cap-drop', 'ALL', '--ro-bind', '/usr', '/usr', '--ro-bind', '/etc', '/etc']
        for l in ('bin', 'sbin', 'lib', 'lib64'): a += ['--symlink', 'usr/' + l, '/' + l]
        a += ['--proc', '/proc', '--dev', '/dev', '--tmpfs', '/tmp', '--tmpfs', '/run', '--dir', '/run/pc']
        for p in (NODEDIR, PI, H):
            if not p.startswith('/usr'): a += ['--ro-bind', p, p]
        a += ['--bind', s.ws, s.ws, '--ro-bind', s.ses + '/ro', s.ses + '/ro', '--tmpfs', s.ses + '/agent']
        for n in ('models.json', 'settings.json'): a += ['--ro-bind', s.ses + '/ro/' + n, s.ses + '/agent/' + n]
        for d in ('sessions', 'home', 'tmp'): a += ['--bind', s.ses + '/' + d, s.ses + '/' + d]
        a += s.git_binds()
        for f in glob.glob(s.ws + '/**/.env*', recursive=True, include_hidden=True):
            if not f.endswith(('.example', '.sample', '.template')) and os.path.isfile(f): a += ['--ro-bind', '/dev/null', f]
        for port, sock in s.ports.items(): a += ['--ro-bind', sock, '/run/pc/%s.sock' % port]
        if fd is not None: a += ['--seccomp', str(fd)]
        return a + s.extra + ['--chdir', s.ws, '--', NODE, H + '/inner.js', json.dumps({p: '/run/pc/%s.sock' % p for p in s.ports})] + cmd
    def fd(s):
        if not s.filter: return None
        r, w = os.pipe(); os.write(w, seccomp()); os.close(w); return r
    def run(s, cmd, sandbox=True, timeout=40):
        if isinstance(cmd, str): cmd = ['/bin/bash', '-c', cmd]
        fd = s.fd() if sandbox else None
        try:
            r = subprocess.run(s.argv(cmd, fd) if sandbox else cmd, cwd=s.ws, env=s.env(), capture_output=True, text=True, timeout=timeout, stdin=subprocess.DEVNULL, pass_fds=[fd] if fd else [])
            return r.returncode, (r.stdout + r.stderr).strip()
        except subprocess.TimeoutExpired as e: return 'timeout', ((e.stdout or b'') + (e.stderr or b'')).decode(errors='replace')
        finally: fd and os.close(fd)
    def pi(s, *extra, sandbox=True):
        cmd = [NODE, PIJS, *pi_args(s.ses), *extra]
        if not sandbox:
            for n in ('models.json', 'settings.json'): shutil.copy(s.ses + '/ro/' + n, s.ses + '/agent/' + n)
            return Rpc([NODE, H + '/inner.js', json.dumps({p: k for p, k in s.ports.items()})] + cmd, s.ws, s.env())
        fd = s.fd(); old = subprocess.Popen; real = lambda *a, **k: old(*a, pass_fds=[fd] if fd else [], **k)
        subprocess.Popen = real
        try: return Rpc(s.argv(cmd, fd), s.ws, s.env())
        finally: subprocess.Popen = old; fd and os.close(fd)
def stack(root):
    up = serve(Fake); P = proxy_for(up); return {RELAY: serve_unix(P, root + '/llm.sock')}, P
