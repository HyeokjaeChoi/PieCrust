"""Which everyday commands work inside the profile? Informational."""
from common import *
port, P = stack(); s = Session(fresh('tools'), port)
for c in r'''nohup echo hi
mktemp
python3 -c "import tempfile;print(tempfile.mkdtemp())"
echo x > /tmp/q
echo "int main(){return 0;}">a.c && cc a.c -o a && ./a && echo cc-ok
df . | tail -1
date
ps
top -l 1
npm -v
make -v | head -1
git ls-remote http://127.0.0.1:PORT/x
curl -s -X POST http://127.0.0.1:PORT/v1/x -o /dev/null -w "%{http_code}"
/opt/homebrew/bin/pnpm -v
zsh -c "echo z"
perl -e "print 1"
swiftc --version 2>&1 | head -2
script -q /dev/null echo pty
python3 -c "import multiprocessing as m; m.Lock(); print(1)"
node -e "require('net').createServer().listen(0,'127.0.0.1').on('error',e=>{console.log(e.code);process.exit(1)}).on('listening',()=>process.exit(0))"
node -e "const {Worker}=require('worker_threads');new Worker('console.log(5)',{eval:true})"
node -e "require('fs').watch('.',()=>{console.log('event');process.exit()});setTimeout(()=>require('fs').writeFileSync('w','1'),200);setTimeout(()=>process.exit(1),3000)"
rg --version | head -1
fd --version
find / -maxdepth 1 | wc -l
python3 -c "import pty,os; print(pty.openpty())"'''.split('\n'):
    rc, o = s.run(c.replace('PORT', str(port))); print('ok ' if rc == 0 else 'NO ', '|', c[:90], '|', ' '.join(o.split())[:140].replace(s.root, '<run>'))

# found with real tools behind the domain proxy: these must keep working
s.w('ws/package.json', '{"name":"a","scripts":{"t":"echo ran"}}'); os.makedirs(s.root + '/node_modules/.bin'); s.w('node_modules/.bin/hostprog', '#!/bin/sh\necho HOST\n'); os.chmod(s.root + '/node_modules/.bin/hostprog', 0o755); bad = 0
for n, c, want in (('npm run', 'npm run -s t', True), ('pnpm run', '/opt/homebrew/bin/pnpm run t', True), ('TLS roots by the /etc path', 'head -c1 /etc/ssl/cert.pem', True), ('read a program in a parent node_modules', 'cat ../node_modules/.bin/hostprog', False), ('run it', '../node_modules/.bin/hostprog', False), ('list it', 'ls ../node_modules', False)):
    rc, o = s.run(c); g = (rc == 0) == want; bad += not g; print('PASS' if g else 'FAIL', '|', n, '|', ' '.join(o.split())[-90:].replace(s.root, '<run>'))
raise SystemExit(bool(bad))
