"""Discovery: what starts inside an AppContainer at all."""
import os, subprocess, sys, shutil
role = sys.argv[1]; B = r'C:\s3\bin\winbox.exe'; PF = os.environ['ProgramFiles']; NODE = PF + r'\nodejs\node.exe'; GIT = PF + r'\Git'
AC = 'pcs3.' + role; sid = subprocess.check_output([B, 'ac', AC], text=True).strip()
def sh(c, **k):
    try: r = subprocess.run(c, capture_output=True, text=True, errors='replace', timeout=60, **k); return r.returncode, ' '.join((r.stdout + r.stderr).split())[:600]
    except subprocess.TimeoutExpired as e: return 'timeout', str(e.stdout)[:200]
print('null device:', sh([B, 'nullsddl'])); print('C:\\ :', sh([B, 'sddl', 'C:\\'])); print('C:\\Users:', sh([B, 'sddl', r'C:\Users'])); print('Git:', sh([B, 'sddl', GIT])); print('node:', sh([B, 'sddl', NODE]))
def env(ws):
    keep = ('SystemRoot', 'windir', 'ComSpec', 'PATHEXT', 'ProgramFiles', 'ProgramData', 'SystemDrive', 'NUMBER_OF_PROCESSORS', 'PROCESSOR_ARCHITECTURE')
    e = {k: os.environ[k] for k in keep if k in os.environ}; h = ws + r'\home'
    e.update(PATH=';'.join([PF + r'\nodejs', GIT + r'\cmd', os.environ['SystemRoot'] + r'\System32', PF + r'\PowerShell\7']), HOME=h, USERPROFILE=h, TEMP=ws + r'\tmp', TMP=ws + r'\tmp', LOCALAPPDATA=h, APPDATA=h, GIT_CONFIG_NOSYSTEM='1')
    return e
for root in (r'C:\s3\%s' % role, os.path.expanduser('~') + r'\s3'):
    ws = root + r'\ws'; shutil.rmtree(root, ignore_errors=True); [os.makedirs(ws + d) for d in (r'\home', r'\tmp')]
    open(ws + r'\f.txt', 'w').write('one\ntwo\n'); print('\n=====', role, 'root', root, 'acl', sh([B, 'acl', ws, sid, '1301bf', '3']))
    print(sh(['git', 'init', '-q', '-b', 'main', ws]))
    J = lambda s: 'try{%s}catch(e){console.log("ERR",e.code,e.syscall,e.path)}' % s
    T = {
     'nul probe': [B, 'p', 'nul'], 'mkpipe plain': [B, 'p', 'mkpipe', r'\\.\pipe\pcs3x'], 'mkpipe LOCAL': [B, 'p', 'mkpipe', r'\\.\pipe\LOCAL\pcs3x'], 'section': [B, 'p', 'section', 'pcs3sec'], 'section Global': [B, 'p', 'section', r'Global\pcs3sec'],
     'node version, env': [NODE, '-e', 'console.log(process.version, process.env.TEMP, process.env.LOCALAPPDATA, process.env.USERPROFILE, require("os").tmpdir())'],
     'node realpath': [NODE, '-e', J('console.log(require("fs").realpathSync("f.txt"))') + J('console.log(require("fs").realpathSync.native("f.txt"))') + ''.join(J('require("fs").lstatSync(%r);console.log("lstat ok")' % p) for p in ('C:\\', 'C:\\Users', os.path.expanduser('~'), root))],
     'node script file in ws': [NODE, 'x.js'], 'node spawn, stdin ignored': [NODE, '-e', J('const r=require("child_process").spawnSync("cmd.exe",["/c","echo child"],{stdio:["ignore","pipe","pipe"]});console.log(r.status,r.error&&r.error.code,String(r.stdout),String(r.stderr))')],
     'node spawn, stdin pipe': [NODE, '-e', J('const r=require("child_process").spawnSync("cmd.exe",["/c","echo child"],{stdio:["pipe","pipe","pipe"]});console.log(r.status,r.error&&r.error.code,String(r.stdout),String(r.stderr))')],
     'cmd > nul': ['cmd.exe', '/c', 'echo hi > nul && echo after'], 'git version': [GIT + r'\cmd\git.exe', '--version'], 'git mingw64 status': [GIT + r'\mingw64\bin\git.exe', 'status', '--short'],
     'Git bin\\bash': [GIT + r'\bin\bash.exe', '-c', 'echo hi; cat f.txt | wc -l; ls'], 'Git usr\\bin\\bash': [GIT + r'\usr\bin\bash.exe', '-c', 'echo hi'], 'usr\\bin\\true': [GIT + r'\usr\bin\true.exe'],
     'pwsh': [PF + r'\PowerShell\7\pwsh.exe', '-NoProfile', '-NonInteractive', '-Command', 'echo hi; $PSVersionTable.PSVersion.ToString(); Get-Content f.txt | Measure-Object -Line | % Lines'],
     'powershell 5': [os.environ['SystemRoot'] + r'\System32\WindowsPowerShell\v1.0\powershell.exe', '-NoProfile', '-NonInteractive', '-Command', 'echo hi; [IO.File]::ReadAllText("f.txt").Length; $ExecutionContext.SessionState.LanguageMode'],
     'pi version': [NODE, r'C:\s3\pi\node_modules\@earendil-works\pi-coding-agent\dist\bundle\cli.js', '--version'],
    }
    open(ws + r'\x.js', 'w').write('console.log("script ran", __filename)')
    for n, c in T.items():
        for mode in ('none', 'ac=' + AC): print('%-28s | %-5s |' % (n, mode[:4]), *sh([B, 'run', mode, 'job', ws, *c], env=env(ws)), flush=True)
