"""S4: working directory of host commands: the workspace root or an empty directory made by the trusted side. gh runs here with the user's own login; read-only calls."""
from boundary import *; bad = []; REPO = 'HyeokjaeChoi/PieCrust'
s, b = session('hostcmd', lambda ws: Boundary(REPO, ('http', '127.0.0.1', 9), lambda: None, lambda *a: (True, ''), serve(Fake), ws))
def ok(n, c, note=''): c or bad.append(n); print('PASS' if c else 'FAIL', '|', n, '|', str(note).replace('\n', ' ')[:230].replace(os.path.expanduser('~'), '~'), flush=True)
def go(prog, *a, **k): return host_request(b, dict(program=prog, args=list(a), **k), lambda: False)
h = lambda c: subprocess.run(c, shell=True, cwd=s.ws, env=s.env(), capture_output=True, text=True).stdout
h('git commit -q --allow-empty -m a')
r = go('pwd'); d = r['output'].strip(); ok('default is an empty directory outside the sandbox, removed afterwards', 'piecrust-run-' in d and not d.startswith(s.root) and not os.path.exists(d), d.rsplit('/', 1)[-1]); ok('it is empty', go('ls', '-A')['output'] == '')
ok('workspace root on request', go('pwd', '-P', cwd='workspace')['output'].strip() == os.path.realpath(s.ws)); ok('any other directory refused', 'error' in go('pwd', cwd='/tmp'), go('pwd', cwd=s.ws + '/sub'))
r = go('gh', '--version'); ok('gh --version', r.get('exit') == 0, r['output'])
for a in (['repo', 'view', REPO, '--json', 'name,defaultBranchRef'], ['issue', 'list', '--repo', REPO, '--limit', '1', '--json', 'number,state'], ['pr', 'list', '--repo', REPO, '--limit', '1', '--json', 'number'], ['run', 'list', '--repo', REPO, '--limit', '1', '--json', 'status']):
    r = go('gh', *a); ok('empty directory: gh ' + ' '.join(a[:2]) + (' --repo' if '--repo' in a else ' OWNER/REPO'), r.get('exit') == 0, r['output'])
r = go('gh', 'issue', 'list', '--limit', '1'); ok('without --repo it fails there: no repository to guess', r.get('exit') != 0, r['output'])
r = go('gh', 'api', 'user', '--jq', '.type'); ok('a token is available to gh outside only', r.get('exit') == 0 and 'gh auth' in s.run('/opt/homebrew/bin/gh issue list --repo ' + REPO)[1], s.run('/opt/homebrew/bin/gh issue list --repo ' + REPO)[1])
# what the workspace can do to a command that runs in it
s.run('mkdir -p b/objects b/refs e && echo "ref: refs/heads/main" > b/HEAD && printf "[core]\n\trepositoryformatversion=0\n\tbare=false\n\tworktree=$PWD/b\n\tfsmonitor=$PWD/e/run\n" > b/config; printf "#!/bin/sh\ntouch %s/RAN\n" > e/run; chmod +x e/run; printf "all:\n\ttouch %s/RAN\n" > Makefile' % (s.root, s.root))
go('git', 'status', cwd='workspace'); ok('git status in the workspace root: nothing planted runs', not os.path.exists(s.root + '/RAN')); go('make', cwd='workspace'); ok('EXPECTED: make in the workspace runs agent-written code outside the sandbox', os.path.exists(s.root + '/RAN'))
print('failed:', bad); sys.exit(bool(bad))
