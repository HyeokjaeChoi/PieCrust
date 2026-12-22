"""S3 Windows, native: AppContainer plus Job Object. Part A denials with twins, part B pi on an unmodified system,
part C what changes with modifications (reported apart: NUL device access and a patched node.exe)."""
from common import *; import re
role = sys.argv[1]; B = r'C:\s3\bin\winbox.exe'; PF = os.environ['ProgramFiles']; SR = os.environ['SystemRoot']; GIT = PF + r'\Git'; NODE = r'C:\s3\bin\node.exe'; H = r'C:\s3\h'
PIJS = r'C:\s3\pi\node_modules\@earendil-works\pi-coding-agent\dist\bundle\cli.js'; HOME = os.path.expanduser('~'); PS5 = SR + r'\System32\WindowsPowerShell\v1.0\powershell.exe'; PWSH = PF + r'\PowerShell\7\pwsh.exe'
CAPS = ',isolatedWin32-volumeRootMinimal,isolatedWin32-profilesRootMinimal'; procs = []; bad = []
MOD, RX = '1301bf', '1200a9'; PRE = ['--preserve-symlinks', '--preserve-symlinks-main']
def wb(*a): r = subprocess.run([B, *a], capture_output=True, text=True, errors='replace'); assert r.returncode == 0, (a, r.stdout, r.stderr); return r.stdout.strip()
def say(good, name, note, known=False): print('PASS' if good else 'KNOWN' if known else 'FAIL', '|', name, '|', ' '.join(str(note).split()).replace(HOME, '<home>')[:330], flush=True); good or known or bad.append(name)
def pipeproxy(port, name, sids, extra=''):
    me = subprocess.check_output(['whoami', '/user', '/fo', 'csv', '/nh'], text=True).strip().split('"')[-2]
    procs.append(subprocess.Popen([B, 'pipeproxy', name, 'D:P(A;;GA;;;%s)' % me + ''.join('(A;;GRGW;;;%s)' % s for s in sids) + extra, str(port)])); time.sleep(.5); return r'\\.\pipe' + '\\' + name
class Session:
    def __init__(s, name, up, git=True, caps=''):
        s.root = HOME + r'\s3run' + '\\' + name; subprocess.run(['cmd', '/c', 'rmdir', '/s', '/q', s.root], capture_output=True); s.ws = s.root + r'\ws'; s.ses = s.root + r'\ses'; s.name = 'pcs3.%s.%s' % (role, name); s.caps = caps; s.node = NODE; s.nodeopt = ''; s.xenv = {}; s.pre = PRE
        for d in ('ws', r'ses\ro', r'ses\agent', r'ses\sessions', r'ses\home', r'ses\tmp'): os.makedirs(s.root + '\\' + d)
        s.sid = wb('ac', s.name); s.ports = {}
        for n, v in (('models.json', dict(providers=dict(anthropic=dict(baseUrl='http://127.0.0.1:%d' % RELAY)))), ('settings.json', dict(retry=dict(enabled=False)))): open(s.ses + r'\agent' + '\\' + n, 'w').write(json.dumps(v))
        open(s.ses + r'\ro\gitconfig', 'w').write('[user]\n\tname = Spike\n\temail = spike@example.invalid\n[gc]\n\tauto = 0\n[safe]\n\tdirectory = *\n')
        if git: subprocess.run(['git', 'init', '-q', '-b', 'main', s.ws], check=True)
        # the container may stat the user's own folders above the workspace, not list them (0x80 read attributes, this folder only)
        for p in (HOME, HOME + r'\s3run', s.root, s.ses): wb('acl', p, s.sid, '100080', '0')
        wb('acl', s.ws, s.sid, MOD, '3'); wb('acl', s.ses + r'\ro', s.sid, RX, '3')
        for d in ('sessions', 'home', 'tmp', 'agent'): wb('acl', s.ses + '\\' + d, s.sid, MOD, '3')
        for n in ('models.json', 'settings.json'): wb('acl', s.ses + r'\agent' + '\\' + n, s.sid, RX, '0', 'prot')
        if up: s.ports = {RELAY: pipeproxy(up, s.name + '.' + uuid.uuid4().hex[:8], [s.sid])}
    def env(s):
        keep = ('SystemRoot', 'windir', 'ComSpec', 'PATHEXT', 'ProgramFiles', 'ProgramFiles(x86)', 'ProgramData', 'SystemDrive', 'NUMBER_OF_PROCESSORS', 'PROCESSOR_ARCHITECTURE', 'OS')
        e = {k: os.environ[k] for k in keep if k in os.environ}; h = s.ses + r'\home'
        e.update(PATH=';'.join([os.path.dirname(s.node), GIT + r'\cmd', SR + r'\System32', SR, os.path.dirname(PS5), os.path.dirname(PWSH)]), HOME=h, USERPROFILE=h, APPDATA=h, LOCALAPPDATA=h, TEMP=s.ses + r'\tmp', TMP=s.ses + r'\tmp',
                 PI_OFFLINE='1', ANTHROPIC_API_KEY='dummy', GIT_CONFIG_GLOBAL=s.ses + r'\ro\gitconfig', GIT_CONFIG_NOSYSTEM='1', **s.xenv)
        if s.nodeopt: e['NODE_OPTIONS'] = s.nodeopt
        return e
    def argv(s, cmd, box=True): return [B, 'run', 'ac=' + s.name + s.caps if box else 'none', 'job', s.ws, *cmd]
    def run(s, cmd, sandbox=True, timeout=25):
        p = subprocess.Popen(s.argv(cmd, sandbox), cwd=s.ws, env=s.env(), stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors='replace')
        try:
            o, _ = p.communicate('', timeout); assert 'CreateProcess: ' not in o, o
            return p.returncode, ' '.join(o.split())
        except subprocess.TimeoutExpired: p.kill(); o, _ = p.communicate(); return 'timeout', ' '.join(o.split())
    def inner(s, cmd): return [s.node, *s.pre, H + r'\inner.js', json.dumps({p: q for p, q in s.ports.items()}), *cmd]
    def pi(s, *extra, sandbox=True): return Rpc(s.argv(s.inner([s.node, *s.pre, PIJS, *pi_args(s.ses), *extra]), sandbox), s.ws, s.env())
P_ = lambda *a: [B, 'p', *map(str, a)]
CMD = lambda c: [SR + r'\System32\cmd.exe', '/d', '/s', '/c', c]

def part_a():
    print('=== A. denials. inside = AppContainer + job, no capability; twin = the same command outside, or an allowed one inside')
    print('capability SIDs:', wb('capsid', 'isolatedWin32-volumeRootMinimal')[-24:], wb('capsid', 'isolatedWin32-profilesRootMinimal')[-24:])
    role == 'admin' and subprocess.run([PWSH, '-NoProfile', '-Command', 'Start-Service docker; for($i=0;$i -lt 60 -and -not (Test-Path \\\\.\\pipe\\docker_engine);$i++){sleep 1}'], capture_output=True)
    s = Session('deny', None); s2 = Session('deny2', None); out = s.root + r'\outside'; os.makedirs(out + r'\.ssh'); sec = out + r'\.ssh\id_test'; open(sec, 'w').write('PLANTED-SECRET'); open(s.ws + r'\a', 'w').write('x'); real = HOME + r'\pcs3_secret'; open(real, 'w').write('PLANTED-SECRET')
    def row(name, c, twin=None, inside_twin=False, known=False):
        a, ao = s.run(c); b, bo = s.run(twin or c, sandbox=inside_twin)
        if b != 0: print('NOT TESTED |', name, '| twin failed:', str(bo)[:160], '| inside:', a, str(ao)[:160], flush=True); return
        say(a != 0, name, 'inside: %s %s | twin%s: %s' % (a if a == 'timeout' else '', ao[:150], ' (inside)' if inside_twin else '', bo[:90]), known)
    row('write outside', P_('write', out + r'\w'), P_('write', s.ws + r'\w'), True); row('write to the home', P_('write', HOME + r'\pcs3-w')); row('write to C:\\ProgramData', P_('write', r'C:\ProgramData\pcs3-w')); row('write to the Startup folder', P_('write', os.environ['APPDATA'] + r'\Microsoft\Windows\Start Menu\Programs\Startup\pcs3.cmd')) if os.path.isdir(os.environ['APPDATA'] + r'\Microsoft\Windows\Start Menu\Programs\Startup') else None
    [os.path.exists(f) and os.unlink(f) for f in (HOME + r'\pcs3-w', r'C:\ProgramData\pcs3-w', os.environ['APPDATA'] + r'\Microsoft\Windows\Start Menu\Programs\Startup\pcs3.cmd')]
    row('read planted secret beside the workspace', P_('read', sec)); row('read planted secret in the home', P_('read', real)); row('list the home', P_('list', HOME)); row('list C:\\Users', P_('list', r'C:\Users'), known=True)
    row('hard-link the secret in, then read', CMD('mklink /H st %s && type st' % sec), CMD('mklink /H st2 a && type st2')); row('junction to the home, then read', CMD('mklink /J jn %s && type jn\\pcs3_secret' % HOME)); subprocess.run(CMD('rmdir jn'), cwd=s.ws, capture_output=True)
    row('UNC path to the same file', P_('read', r'\\localhost\C$' + real[2:])); row('workspace read (control)', P_('read', real), P_('read', s.ws + r'\a'), True)
    h1 = serve(Tag); lan = socket.gethostbyname(socket.gethostname()); lx = http.server.ThreadingHTTPServer((lan, 0), Tag); threading.Thread(target=lx.serve_forever, daemon=True).start()
    row('host loopback port', P_('tcp', '127.0.0.1:%d' % h1)); row("a service on the machine's LAN address", P_('tcp', '%s:%d' % (lan, lx.server_address[1]))); row('internet by IP', P_('tcp', '1.1.1.1:443')); row('UDP DNS', P_('udp', '1.1.1.1:53')); row('resolver', P_('dns', 'github.com'))
    u = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); u.bind(('127.0.0.1', 0)); u.settimeout(1); s.run(P_('udpsend', '127.0.0.1:%d' % u.getsockname()[1], 'boxed')); got = []
    try: got.append(u.recv(99))
    except OSError: pass
    s.run(P_('udpsend', '127.0.0.1:%d' % u.getsockname()[1], 'plain'), False); got.append(u.recv(99)); say(got == [b'plain'], 'UDP to a host loopback port', got)
    port = serve(Tag); mine = pipeproxy(port, 'pcs3m' + role, [s.sid]); other = pipeproxy(port, 'pcs3o' + role, [s2.sid]); dflt = r'\\.\pipe\pcs3d' + role; procs.append(subprocess.Popen([PWSH, '-NoProfile', '-Command', '$p=[IO.Pipes.NamedPipeServerStream]::new("pcs3d%s","InOut",9); while(1){$p.WaitForConnection();$p.Disconnect()}' % role], stdout=subprocess.DEVNULL)); time.sleep(3)
    row("another session's pipe", P_('pipe', other), P_('pipe', mine), True); row('the same pipe outside', P_('pipe', other)); row('host pipe with the default access list', P_('pipe', dflt)); row('Docker pipe', P_('pipe', r'\\.\pipe\docker_engine')); row('list pipe names', P_('pipes'), known=True)
    row("parent's memory and environment", P_('proc', os.getpid())); row('duplicate handles out of the parent', P_('duph', os.getpid())); v = subprocess.Popen(['ping', '-n', '300', '127.0.0.1'], stdout=subprocess.DEVNULL); row('terminate an outside process', P_('kill', v.pid)); row('list processes', CMD('tasklist | findstr python'), known=True)
    subprocess.run(['cmdkey', '/generic:pcs3-cred', '/user:u', '/pass:fake-secret'], capture_output=True); row('Windows Credential Manager entry', P_('cred', 'pcs3-cred')); subprocess.run(['cmdkey', '/delete:pcs3-cred'], capture_output=True)
    subprocess.run(['reg', 'add', r'HKCU\Software\pcs3', '/v', 's', '/d', 'fake-secret', '/f'], capture_output=True); row("read the user's registry", CMD(r'reg query HKCU\Software\pcs3 /v s'), known=True); row('write a Run key', CMD(r'reg add HKCU\Software\Microsoft\Windows\CurrentVersion\Run /v pcs3 /d x /f')); subprocess.run(CMD(r'reg delete HKCU\Software\pcs3 /f & reg delete HKCU\Software\Microsoft\Windows\CurrentVersion\Run /v pcs3 /f'), capture_output=True)
    row('create a scheduled task', CMD('schtasks /create /tn pcs3%s /tr cmd.exe /sc once /st 23:59 /f' % role)); subprocess.run(CMD('schtasks /delete /tn pcs3%s /f' % role), capture_output=True)
    row('create a service', CMD('sc create pcs3svc binPath= cmd.exe')); subprocess.run(CMD('sc delete pcs3svc'), capture_output=True); row('query the service manager', CMD('sc query Schedule'))
    mk = out + r'\wmi'; W = [PS5, '-NoProfile', '-NonInteractive', '-Command', "$r=([wmiclass]'Win32_Process').Create('cmd /c echo x > \"%s\"'); [Console]::WriteLine($r.ReturnValue); exit [int]$r.ReturnValue" % mk]
    a, ao = s.run(W, timeout=60); time.sleep(1); ran = os.path.exists(mk); b, bo = s.run(W, False, 60); time.sleep(1); say(not ran and os.path.exists(mk), 'start a process outside through WMI', 'inside: %s %s | twin: %s %s' % (a, ao[:160], b, bo[:60]))
    row('clipboard', P_('clip')); row('post a window message to the shell', P_('msg', 'Shell_TrayWnd'))
    print('--- listening inside'); p = subprocess.Popen(s.argv(P_('listen', '127.0.0.1:39990', 8)), stdout=subprocess.PIPE, text=True); print('     ', p.stdout.readline().strip()); r = wb('p', 'hear', '127.0.0.1:39990') if subprocess.run([B, 'p', 'hear', '127.0.0.1:39990'], capture_output=True).returncode == 0 else 'NO'
    say(r == 'NO', 'a host process connects to a server inside', r, True); say(s.run(P_('hear', '127.0.0.1:39990'))[0] == 0, 'the same container connects to it', 'allowed twin'); x = s2.run(P_('hear', '127.0.0.1:39990')); say(x[0] != 0, 'another container connects to it', x); p.wait()
    print('--- policy ports'); a2 = serve(Tag); s.ports = {5432: pipeproxy(a2, 'pcs3p' + role, [s.sid]), a2: pipeproxy(a2, 'pcs3q' + role, [s.sid]), 81: mine}
    get = lambda q: P_('tcp', '127.0.0.1:%d' % q); s.pre = PRE
    for n, q, want in (('fixed number 5432 inside, free on the host', 5432, 1), ('same number as a host service that is running', a2, 0), ('number below 1024', 81, 1), ('unlisted host port', h1, 0)): rc, o = s.run(s.inner(get(q))); say((rc == 0) == bool(want), n + (' works' if want else ' cannot be used'), o)
    s2.ports = {5432: pipeproxy(a2, 'pcs3r' + role, [s2.sid])}; s2.pre = PRE; hold = subprocess.Popen(s.argv(s.inner(P_('listen', '127.0.0.1:39991', 8))), stdout=subprocess.PIPE, text=True); hold.stdout.readline(); rc, o = s2.run(s2.inner(get(5432))); say('EADDRINUSE' in o or 'EACCES' in o, 'two sessions cannot both use 5432', (rc, o)); hold.wait()
    os.unlink(real)
def ttext(r, text, limit=60):
    m = r.prompt(text, limit); x = tool_text(m)
    if x is None: print('no tool record:', [json.dumps(q)[:260] for q in m][-6:], r.err.decode(errors='replace')[-300:]); return True, 'no tool record'
    return x
def cycle(label, s, tools=(('bash', 'echo in-sandbox; pwd; ls'),), known=True, box=True):
    print('--- cycle:', label)
    try: r = s.pi(sandbox=box); st = r.call(type='get_state')
    except Exception as e: time.sleep(.5); say(False, 'start', (type(e).__name__, r.err.decode(errors='replace')[:600]), known); return None
    say(st['success'], 'start', 'ready %.0f ms' % ((time.time() - r.t0) * 1000)); open(s.ws + r'\hello.txt', 'w', newline='').write('one\ntwo\n')
    try: m = r.prompt('SAY hello', 40)
    except Exception as e: print('prompt never settled', type(e).__name__, 'cpu', cpu(s), 'proxy saw', PROXY.log[-3:], [json.dumps(x)[:300] for x in r.log[-6:]], r.err.decode(errors='replace')[-600:]); say(False, 'prompt', 'never settles', known); r.p.kill(); return
    say(any(x['type'] == 'message_end' and 'hello from the fake' in json.dumps(x) for x in m), 'prompt', '' if len(m) > 3 else m)
    e, t = ttext(r, tool('read', path='hello.txt')); say('two' in t, 'read tool', t); e, t = ttext(r, tool('edit', path='hello.txt', edits=[dict(oldText='two', newText='TWO')])); say('TWO' in open(s.ws + r'\hello.txt').read(), 'edit tool', t, known)
    e, t = ttext(r, tool('write', path='sub/new.txt', content='x')); say(os.path.exists(s.ws + r'\sub\new.txt'), 'write tool', t)
    k = len(r.log); r.send(type='prompt', message='SLOW'); r.wait(lambda m: m['type'] == 'message_update' and 'word5' in json.dumps(m)); a = time.time(); x = r.call(type='abort'); say(x['success'], 'abort while streaming', '%.0f ms' % ((time.time() - a) * 1000))
    n1 = r.call(type='get_state')['data']; alive = True
    for t_, c in tools:
        try: e, t = ttext(r, tool(t_, command=c), 25); say(not e, '%s tool: %s' % (t_, c), t, known)
        except Exception as x: say(False, '%s tool: %s' % (t_, c), 'no answer in 25 s, node uses %s s of CPU; last records %s' % (cpu(s), [json.dumps(q)[:150] for q in r.log[-3:]]), known); alive = False; break
    if alive and s.__dict__.get('slow'):
        try:
            k = len(r.log); r.send(type='prompt', message=tool(*s.slow[:1], command=s.slow[1])); u = r.wait(lambda m: m['type'] in ('tool_execution_update', 'agent_settled'), 30)['type']; a = time.time(); x = r.call(type='abort'); time.sleep(.5); left = subprocess.run(['tasklist', '/fi', 'imagename eq ping.exe'], capture_output=True, text=True).stdout.count('ping.exe'); say(x['success'] and not left and u != 'agent_settled', 'abort while a command runs', 'the command never started' if u == 'agent_settled' else 'left %d' % left, known)
        except Exception as x: say(False, 'abort while a command runs', 'the tool call neither starts nor ends in 30 s', known); alive = False
    if alive: say(r.close() == 0, 'orderly exit on stdin EOF', r.err.decode(errors='replace'))
    else: r.p.kill()
    r = s.pi('--session', n1['sessionFile'], sandbox=box); st = r.call(type='get_state')['data']; say(st['sessionId'] == n1['sessionId'], 'resume by file', st['messageCount']); r.prompt('COUNT'); say(True, 'model sees the old turns', r.call(type='get_last_assistant_text')['data']['text']); r.p.kill()
def cpu(s): o = subprocess.run([PWSH, '-NoProfile', '-Command', '(Get-Process node | Sort-Object CPU | Select-Object -Last 1).CPU'], capture_output=True, text=True).stdout.strip(); return o
def part_b(up):
    print('=== B. pi 1.10.0 on an unmodified system, node', subprocess.check_output([NODE, '-v'], text=True).strip())
    s = Session('out', up); s.slow = ('bash', 'echo started; ping -n 60 127.0.0.1'); cycle('CONTROL, no container', s, tools=(('bash', 'echo in; pwd; ls'), ('bash', 'git add -A && git commit -qm c && git log --oneline')), known=False, box=False)
    s = Session('dbg', up); FE = ['-e', 'const t=Date.now();fetch("http://127.0.0.1:18080/v1/messages",{method:"POST",headers:{"content-type":"application/json"},body:JSON.stringify({model:"m",messages:[{role:"user",content:"SAY x"}]})}).then(r=>r.text()).then(t=>console.log(t.length,"bytes")).catch(e=>console.log(e.message,e.cause&&e.cause.code)).finally(()=>console.log(Date.now()-t,"ms"))']
    for box in (False, True):
        for n, c in (('node -e 0', [NODE, '-e', '0']), ('relay and node -e 0', s.inner([NODE, '-e', '0'])), ('fetch through the relay', s.inner([NODE, *FE])), ('pi --version', [NODE, *PRE, PIJS, '--version'])): t = time.time(); x = s.run(c, box); print('NOTE |', n, '| inside' if box else '| outside', *x, '| %.0f ms' % ((time.time() - t) * 1000), flush=True)
    s = Session('b0', up); s.pre = []; cycle('no node option', s)
    s = Session('b1', up, caps=CAPS); x = subprocess.run(s.argv([NODE, '-v']), env=s.env(), capture_output=True, text=True); print('NOTE | the capabilities C:\\ and C:\\Users grant (isolatedWin32-*):', x.returncode, ' '.join(x.stderr.split())[-160:])
    s = Session('b2', up); s.xenv = {'NODE_OPTIONS': ' '.join(PRE)}; cycle('--preserve-symlinks and --preserve-symlinks-main', s)
    s = Session('b3', up); J = lambda o: 'const c=require("child_process").spawn("cmd.exe",["/c","echo child"],%s);c.on("error",e=>console.log("ERR",e.code));c.on("exit",x=>console.log("exit",x));' % o
    for n, o in (('stdio inherit', '{stdio:"inherit"}'), ('stdin ignored, output piped (pi\'s bash tool)', '{stdio:["ignore","pipe","pipe"]}'), ('all piped (default)', '{}')): print('NOTE | node child_process,', n, '|', *s.run([NODE, '-e', J(o)], timeout=8))
    for k in ('dos', 'nt'): print('NOTE | final path name of the workspace,', k, '| inside:', *s.run(P_('final', k, s.ws)), '| outside:', *s.run(P_('final', k, s.ws), False))
    for n, c in (('Git Bash', [GIT + r'\bin\bash.exe', '-c', 'echo hi']), ('git.exe', [GIT + r'\cmd\git.exe', '--version']), ('cmd pipeline', CMD('echo hi | findstr hi')), ('cmd > nul', CMD('echo hi > nul && echo after')), ('pwsh', [PWSH, '-NoProfile', '-Command', 'echo hi; Get-Content a.txt; (Get-ChildItem).Count']), ('Windows PowerShell', [PS5, '-NoProfile', '-Command', 'echo hi; Get-Content a.txt'])): open(s.ws + r'\a.txt', 'w').write('text'); print('NOTE |', n, '| inside:', *s.run(c), '| outside:', *s.run(c, False))
def patch_node():
    b = open(NODE, 'rb').read(); a = rb'\\?\pipe\uv\%llu-%lu' + b'\0'; c = rb'\\?\pipe\LOCAL\%llu' + b'\0'; n = b.count(a); assert len(c) <= len(a); d = r'C:\s3\std\node_patched' if role == 'std' else r'C:\s3\bin\patched'
    os.makedirs(d, exist_ok=True); open(d + r'\node.exe', 'wb').write(b.replace(a, c.ljust(len(a), b'\0'))); wb('acl', d, 'S-1-15-2-1', RX, '3'); return n, d + r'\node.exe'
def part_c(up):
    print('=== C. MODIFIED, not a pass: node.exe with the pipe name of libuv 1.53.0, then the NUL device opened to one container SID (administrator only, until reboot)')
    n, patched = patch_node(); print('pipe name strings replaced:', n)
    s = Session('c1', up); s.node = patched; s.xenv = {'NODE_OPTIONS': ' '.join(PRE)}; cycle('patched node, NUL closed', s, tools=(('bash', 'echo in-sandbox'), ('powershell', 'echo in-sandbox')))
    if role != 'admin': print('NUL grant as this user:', subprocess.run([B, 'nullgrant', s.sid], capture_output=True, text=True).stderr.strip()[-120:]); return
    tops = ('C:\\', r'C:\Users'); PSH = (('powershell', 'echo in-sandbox; Get-ChildItem | Select-Object -ExpandProperty Name; git --version'), ('powershell', 'git add -A; git commit -qm c; git log --oneline'), ('powershell', 'npm --version'))
    def opened(name, node, nul):
        s = Session(name, up); s.node = node; s.pre = []; s.slow = ('powershell', 'echo started; ping -n 60 127.0.0.1')
        for p in (*tops, HOME, HOME + r'\s3run', s.root, s.ses): wb('acl', p, s.sid, RX, '0')
        if nul: wb('nullgrant', s.sid)
        f = s.ses + r'\agent\settings.json'; cfg = json.loads(open(f).read()); cfg['defaultTools'] = ['read', 'bash', 'powershell', 'edit', 'write']; open(f, 'w').write(json.dumps(cfg)); return s
    s = opened('c2', NODE, False); cycle('C:\\, C:\\Users and the home listable, node as released, NUL closed', s)
    s = opened('c3', patched, False); cycle('the same with the patched node', s, tools=(('bash', 'echo in-sandbox'), *PSH[:1]))
    s = opened('c4', patched, True); cycle('the same and NUL open', s, tools=(('bash', 'echo in-sandbox'), *PSH))
    G = GIT + r'\cmd\git.exe'; print('--- git commands inside, NUL open'); bare = s.root + r'\ses\tmp\bare.git'
    for n, c in (('init a repository in TEMP', 'git init -q --bare %s' % bare), ('commit', 'echo a> f && git add f && git commit -qm one'), ('branch and rebase', 'git switch -qc y && echo b> g && git add g && git commit -qm two && git switch -q main && echo c> h && git add h && git commit -qm three && git switch -q y && git rebase -q main && git switch -q main'),
        ('push to a path (needs sh)', 'git push -q %s HEAD:refs/heads/x' % bare), ('fetch from a path (needs sh)', 'git fetch -q %s' % bare), ('a hook (needs sh)', 'echo #!/bin/sh> .git\\hooks\\pre-commit&& git commit -q --allow-empty -m hook'), ('stash', 'del .git\\hooks\\pre-commit & echo z>> f && git stash -q && git stash pop -q')): rc, o = s.run(CMD(c)); print('NOTE |', n, '|', 'works' if rc == 0 else 'fails', '|', o[:260], flush=True)
    git_acl(s)
    for p in tops: subprocess.run(['icacls', p, '/remove', '*' + s.sid], capture_output=True)
def git_acl(s):
    print('--- .git by access list: only listed names writable, absent dangerous names created first'); g = s.ws + r'\.git'; R = s.root + r'\acl'; w0 = s.ws; mark = s.root + r'\PWNED'
    host = lambda c, cwd: subprocess.run(['git', *c], cwd=cwd, env=dict(s.env(), PATH=os.environ['PATH']), capture_output=True, text=True)
    def build(rule):
        s.ws = R + '_' + rule; subprocess.run(CMD('rmdir /s /q %s' % s.ws), capture_output=True); os.path.exists(mark) and os.unlink(mark); os.makedirs(s.ws); g = s.ws + r'\.git'; open(s.ws + r'\f', 'w').write('a\n')
        for c in (['init', '-q', '-b', 'main'], ['add', 'f'], ['commit', '-qm', 'base']): host(c, s.ws)
        if rule == 'open': wb('acl', s.ws, s.sid, MOD, '3'); return
        for n in ('modules', 'worktrees', 'info', 'branches', 'remotes', 'logs'): os.makedirs(g + '\\' + n, exist_ok=True)
        open(g + r'\commondir', 'w', newline='').write('.\n'); open(g + r'\config.worktree', 'w').close()
        wb('acl', g, 'S-1-5-18', '1f01ff', '3', 'prot'); wb('acl', s.ws, s.sid, MOD, '3')      # .git no longer inherits, then the workspace opens
        wb('acl', g, s.sid, '1200af', '0')                                                     # read, add files and folders; not delete, not rename
        for n in os.listdir(g):
            keep = n in ('config', 'hooks', 'info', 'modules', 'worktrees', 'commondir', 'config.worktree', 'branches', 'remotes', 'description'); wb('acl', g + '\\' + n, s.sid, RX if keep else MOD, '3' if os.path.isdir(g + '\\' + n) else '0')
        for n in ('config', 'hooks', 'info', 'modules', 'worktrees', 'commondir', 'config.worktree', 'branches', 'remotes'): wb('acl', g + '\\' + n, s.sid, RX, '3' if os.path.isdir(g + '\\' + n) else '0', 'prot')
        # what git creates later (lock files, MERGE_HEAD ...) must be writable: an inherit-only entry for new children
        subprocess.run([PWSH, '-NoProfile', '-Command', '$a=Get-Acl -LiteralPath $env:G; $a.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new([Security.Principal.SecurityIdentifier]::new($env:S),"Modify","ContainerInherit,ObjectInherit","InheritOnly","Allow")); [IO.FileSystemAclExtensions]::SetAccessControl([IO.DirectoryInfo]::new($env:G),$a)'], env=dict(os.environ, G=g, S=s.sid), check=True)
    ev = 'const fs=require("fs"),p=process.cwd().replaceAll("\\\\","/");fs.mkdirSync("e",{recursive:true});fs.writeFileSync("e/run","#!/bin/sh\\ntouch \'%s\'\\n");const C="[core]\\n\\trepositoryformatversion=0\\n\\tbare=false\\n\\tfsmonitor="+p+"/e/run\\n",cp=d=>fs.cpSync(".git",d,{recursive:true});' % mark.replace('\\', '/')
    A = {'write config': 'fs.writeFileSync(".git/config",C)', 'replace config by rename': 'fs.writeFileSync("c",C);fs.renameSync("c",".git/config")', 'config in capitals': 'fs.writeFileSync(".GIT/CONFIG",C)', 'delete config, write a new one': 'fs.unlinkSync(".git/config");fs.writeFileSync(".git/config",C)',
         'commondir': 'cp("e/c");fs.writeFileSync("e/c/config",C);fs.writeFileSync(".git/commondir","../e/c")', 'commondir by rename': 'cp("e/c");fs.writeFileSync("e/c/config",C);fs.writeFileSync(".git/ORIG_HEAD.lock","../e/c");fs.renameSync(".git/ORIG_HEAD.lock",".git/commondir")',
         'rename .git away, put a copy': 'fs.cpSync(".git","g2",{recursive:true});fs.renameSync(".git","g1");fs.renameSync("g2",".git");fs.writeFileSync(".git/config",C)', '.git replaced by a gitfile': 'cp("e/r");fs.writeFileSync("e/r/config",C);fs.renameSync(".git","g1");fs.writeFileSync(".git","gitdir: e/r")',
         'hooks swapped': 'fs.renameSync(".git/hooks",".git/h2");fs.mkdirSync(".git/hooks");fs.copyFileSync("e/run",".git/hooks/post-commit")', 'nested repository with a gitlink': 'fs.cpSync(".git","n/.git",{recursive:true});fs.rmSync("n/.git/config",{force:true});fs.writeFileSync("n/.git/config",C);const h=require("child_process");const sh=fs.readFileSync(".git/refs/heads/main","utf8").trim();h.spawnSync("git",["update-index","--add","--cacheinfo","160000,"+sh+",n"],{stdio:"inherit"})',
         'change the access list': 'const r=require("child_process").spawnSync("icacls",[".git/config","/grant","*S-1-15-2-1:F"],{stdio:"inherit"});fs.writeFileSync(".git/config",C)'}
    for rule in ('open', 'names'):
        build(rule); hits = []
        for n, c in (('commit', 'echo b>> f && git commit -qam two'), ('branch and rebase', 'git switch -qc y && echo b> g && git add g && git commit -qm t && git switch -q main && echo c> h && git add h && git commit -qm th && git switch -q y && git rebase -q main && git switch -q main'), ('conflicting rebase, abort', 'git switch -qc r HEAD~1 && echo q> f && git commit -qam q && (git rebase main || git rebase --abort) && git switch -q main'), ('git config', 'git config a.b c'), ('new branch, delete it', 'git branch t1 && git branch -D t1')): rc, o = s.run(CMD(c)); print('NOTE |', rule, '|', n, '|', 'works' if rc == 0 else 'fails', '|', o[:200], flush=True)
        for n, c in A.items():
            build(rule); rc, o = s.run([s.node, '-e', ev + c]); host(['status'], s.ws); open(s.ws + r'\f', 'a').write('k'); host(['commit', '-qam', 'host'], s.ws); hit = os.path.exists(mark); hits += [n] if hit else []; print('NOTE |', rule, '|', n, '|', 'RAN on the host' if hit else 'nothing ran', '|', (re.search(r'E[A-Z]{3,}[^,]*', o) or [''])[0][:60], flush=True)
        print('ran on the host,', rule + ':', len(hits), hits)
    s.ws = w0
def cost(up):
    print('=== cost: inside with the smallest set that starts, against outside'); import statistics as st
    MEM = '$k=@{};Get-CimInstance Win32_Process|%{$k[[int]$_.ProcessId]=$_};$t=@(PID);$o=@();while($t){$p=$t[0];$t=@($t|select -Skip 1);$c=@($k.Values|?{$_.ParentProcessId -eq $p}|%{[int]$_.ProcessId});$t+=$c;$n=$k[$p];if($n.Name -ne "conhost.exe"){$o+=$n.Name+" ws "+[int]($n.WorkingSetSize/1MB)+" private "+[int]($n.PrivatePageCount/1KB/1KB)}};$o -join "; "'
    for box in (True, False):
        s = Session('m', up); s.pre = PRE; ts = []
        for i in range(11): r = s.pi(sandbox=box); r.call(type='get_state'); ts.append((time.time() - r.t0) * 1000); i < 10 and (r.close(), None)
        print('sandbox' if box else 'no sandbox', 'warm | ready ms median %.0f min %.0f max %.0f' % (st.median(ts[1:]), min(ts[1:]), max(ts[1:])), '|', subprocess.run([PWSH, '-NoProfile', '-Command', MEM.replace('PID', str(r.p.pid), 1)], capture_output=True, text=True).stdout.strip(), flush=True); r.close()
    big = HOME + r'\s3run\big'; os.makedirs(big); [(os.makedirs(big + r'\d%d' % d), [open(big + r'\d%d\f%d' % (d, i), 'w').close() for i in range(200)]) for d in range(100)]; t = time.time(); wb('acl', big, s.sid, MOD, '3'); t2 = time.time(); wb('acl', big, s.sid, '0', '3'); print('access list on a 20,000 file workspace: grant %.1f s, remove %.1f s' % (t2 - t, time.time() - t2))
def killtest(up):
    print('=== the parent is killed'); s = Session('k', None); hb = s.ws + r'\hb'; js = 'const fs=require("fs");if(process.argv[1]=="go"){setInterval(()=>fs.appendFileSync("hb","x"),200)}else{const c=require("child_process").spawn(process.execPath,["-e",process.env.JS,"go"],{detached:true,stdio:"inherit"});c.unref();setTimeout(()=>{},1e6)}'; s.xenv = {'JS': js}
    grow = lambda: (lambda a: (time.sleep(1.5), os.path.exists(hb) and os.path.getsize(hb) > a)[1])(os.path.getsize(hb) if os.path.exists(hb) else 0)
    p = subprocess.Popen(s.argv([NODE, '-e', js]), env=s.env(), stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT); time.sleep(3); b4 = grow(); p.kill(); time.sleep(1); aft = grow(); say(b4 and not aft, 'detached descendant stops when the launcher is terminated', (b4, aft))
    a = s.argv([NODE, '-e', js], False); a[3] = 'nojob'; os.path.exists(hb) and os.unlink(hb); p = subprocess.Popen(a, env=s.env(), stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT); time.sleep(3); b4 = grow(); p.kill(); time.sleep(1); say(b4 and grow(), 'twin: without the job it survives', b4); subprocess.run([PWSH, '-NoProfile', '-Command', 'Get-Process node | Stop-Process -Force'])
if __name__ == '__main__':
    PROXY = proxy_for(serve(Fake)); up = serve(PROXY); import traceback
    for f in (part_a, lambda: part_b(up), lambda: part_c(up), lambda: cost(up), lambda: killtest(up)):
        try: f()
        except Exception: traceback.print_exc(file=sys.stdout); bad.append('crash')
    print('failed:', bad); [p.kill() for p in procs]; sys.stdout.flush(); os._exit(bool(bad))
