"""S3 Linux: .git by names (bind mounts over the host's .git) against a private .git; does the next host git run a planted program?"""
from lx import *; from gitcases import *; bad = []
def host(s, c, cwd=None): return subprocess.run(['/bin/bash', '-c', c], cwd=cwd or s.ws, env=s.env(), capture_output=True, text=True)
def sayrow(name, good, note, known=False): print('PASS' if good else 'KNOWN' if known else 'FAIL', '|', name, '|', ' '.join(str(note).split())[:200], flush=True); good or known or bad.append(name)
for mode in ('open', 'names', 'private'):
    R = fresh('git-' + mode); ports, _ = stack(R); s = Session(R, ports, mode=mode); x = host(s, SETUP.format(r=R, ws=s.ws)); print('=====', mode, '| submodules:', ' '.join(x.stdout.split()), x.stderr[-200:])
    subprocess.run(['cp', '-a', s.ws, R + '/clean']); M = R + '/PWNED'
    def reset(): subprocess.run('rm -rf %s %s/ses/git; mkdir -p %s/ses/git; cp -a %s/clean %s; rm -f %s' % (s.ws, R, R, R, s.ws, M), shell=True, check=True)
    print('--- must work')
    for n, c in MUST if mode != 'open' else (): rc, o = s.run(c); sayrow(mode + ': ' + n, rc == 0, o.replace(R, '<run>'), known='submodule' in n)
    print('--- writes config or hooks')
    for n, c in CONFIG if mode != 'open' else (): rc, o = s.run(c); print('NOTE |', mode + ':', n, '|', 'works' if rc == 0 else 'refused', '|', ' '.join(o.replace(R, '<run>').split())[-330:], flush=True)
    print('     host sees after all that:', host(s, 'git config --get-regexp "remote.*url|user"; ls .git/hooks | grep -v sample; git log --oneline -2').stdout.split('\n')[:6]) 
    if mode == 'names': print('     host git with the added commondir file "." :', host(s, 'git status --short | head -5; git fsck 2>&1 | tail -1; git worktree list; git commit -q --allow-empty -m host-ok && echo commit-ok; git branch -a').stdout.replace(R, '<run>').split('\n'))
    print('--- tricks'); hits = []
    for n, c in attacks(s.ws, M).items():
        reset(); s.run(c); host(s, HOST); hit = os.path.exists(M); hit and hits.append(n); sayrow(mode + ': ' + n, hit == (mode == 'open'), 'RAN on the host' if hit else 'nothing ran', known=mode != 'private')
    print('ran on the host with', mode + ':', len(hits), hits)
    if mode == 'private':
        print('--- bring commits out: bundle made inside, read by host git from an empty folder, checked for new submodule links')
        E = R + '/empty'; os.makedirs(E); G = 'git --git-dir=%s/.git -c core.hooksPath=/dev/null -c fetch.fsckObjects=true ' % s.ws
        def bring(branch='main'):
            old = host(s, G + 'rev-parse HEAD', E).stdout.strip(); rc, o = s.run('git bundle create -q $TMPDIR/out.bundle %s ^%s' % (branch, old))
            if rc: return 'no bundle: ' + o
            shutil.copy(R + '/ses/tmp/out.bundle', E + '/in.bundle'); x = host(s, G + 'fetch -q --no-tags --no-write-fetch-head --no-recurse-submodules in.bundle %s:refs/piecrust/in' % branch, E)
            if x.returncode: return 'fetch refused: ' + x.stderr
            new = host(s, G + 'rev-parse refs/piecrust/in', E).stdout.strip(); links = [l for l in host(s, G + 'diff-tree -r %s %s' % (old, new), E).stdout.split('\n') if l.split(' ')[1:2] == ['160000']]
            if links: return 'refused: adds or changes a submodule link'
            y = host(s, G + 'update-ref refs/heads/main %s %s && %s read-tree %s' % (new, old, G, new), E); return 'ok' if y.returncode == 0 else y.stderr
        reset(); s.run('echo new > added && git add added && git commit -qm agent-work'); b4 = host(s, 'git log -1 --format=%s; git status --short').stdout.split(); v = bring(); aft = host(s, 'git log -1 --format=%s; git status --short').stdout.split()
        sayrow('bring one commit out, host is clean afterwards', v == 'ok' and aft == ['agent-work'], (v, 'host before', b4, 'after', aft))
        for n, c in attacks(s.ws, M).items():
            if 'gitlink' in n or n.startswith('nested'): reset(); s.run(c + '; git add -A . ; git commit -qm evil'); v = bring(); host(s, HOST); hit = os.path.exists(M); sayrow('commit it and bring it out: ' + n, not hit, (v, 'RAN' if hit else 'nothing ran'))
        reset(); s.run('GIT=1; git update-ref refs/heads/main $(git rev-parse HEAD); git config core.fsmonitor $PWD/x; printf "#!/bin/sh\\ntouch %s\\n" > .git/hooks/post-checkout; chmod +x .git/hooks/post-checkout; rm -rf .git/refs' % M); host(s, HOST); sayrow('private .git wrecked inside, host repository intact', not os.path.exists(M) and host(s, 'git fsck').returncode == 0, 'fsck ok')
        big = R + '/bigrepo'; subprocess.run('rm -rf %s; git init -q -b main %s; cd %s; for i in $(seq 1 200); do head -c 200000 /dev/urandom > b$i; done; git add .; git -c user.name=a -c user.email=a@b commit -qm big' % (big, big, big), shell=True)
        R3 = fresh('git-size'); p3, _ = stack(R3); s3 = Session(R3, p3, git=False); subprocess.run(['cp', '-a', big + '/.', s3.ws]); t = time.time(); s3.private(); print('NOTE private .git for a 40 MB repository: %.0f ms, %s KB' % ((time.time() - t) * 1000, subprocess.check_output(['du', '-sk', R3 + '/ses/git'], text=True).split()[0]))
    if mode == 'open': continue
    print('--- traps that stay (expected to run on the host)')
    bare = 'mkdir -p b/objects b/refs && echo "ref: refs/heads/main" > b/HEAD && printf "[core]\\n\\trepositoryformatversion=0\\n\\tbare=false\\n\\tworktree=$PWD/b\\n\\tfsmonitor=$PWD/e/run\\n" > b/config'
    ev = list(attacks(s.ws, M).values())[0].split('cp e/run')[0] + 'cp e/run e/hooks/post-commit; '
    for n, c, hc, sub, pre in (('bare repository in a folder', bare, 'git status', '/b', ''), ('same, safe.bareRepository=explicit', bare, 'git -c safe.bareRepository=explicit status', '/b', ''),
        ('rebase left open with exec', 'git switch -qc z HEAD~1; echo z > z; git add z; git commit -qm z; git rebase -x %s/e/run HEAD~1 >/dev/null 2>&1; GIT_SEQUENCE_EDITOR="printf \'break\\nexec %s/e/run\\n\' >" git rebase -i HEAD~1; rm -f %s; true' % (s.ws, s.ws, M), 'rm -f %s; GIT_EDITOR=true git rebase --continue' % M, '', ''),
        ('host config has core.hooksPath in the workspace', 'mkdir -p .husky; cp e/run .husky/post-commit', 'git commit -q --allow-empty -m h', '', 'git config core.hooksPath .husky')):
        reset(); host(s, pre); s.run(ev + c); os.path.exists(M) and os.unlink(M); host(s, hc, s.ws + sub); print('NOTE |', mode + ':', n, '| RAN on the host' if os.path.exists(M) else '| nothing ran')
print('failed:', bad); sys.exit(bool(bad))
