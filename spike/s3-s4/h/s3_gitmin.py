"""Which .git names does git really need? Take one name out of the allowed list, run the suite, see what breaks. ~2 min."""
from common import *; import re, sys
from concurrent.futures import ThreadPoolExecutor
P = open(H + '/profile.sb').read(); a = P.index('(define git-state'); b = P.index('\n(deny file-write*', a); G = P[a:b]
dirs = re.search(r'\((objects\|[^)]*)\)', G)[1].split('|'); files = re.search(r'\((HEAD\|[^)]*)\)', G)[1].split('|')
more = {r'next-index-[0-9]+(\.lock)?|': 'next-index-*', r'index\.stash\.[0-9]+(\.lock)?|': 'index.stash.*', r'shallow_[A-Za-z0-9]+|': 'shallow_*', r'info/refs(_[A-Za-z0-9]+)?(\.lock)?|': 'info/refs', 'BISECT_(START': 'BISECT_*'}
CORE = {'commit': 'echo 2 >> f && git commit -qam two && git commit -q --amend -m two2', 'branch': 'git switch -qc b1 && git switch -q main && git branch -m b1 b2 2>/dev/null; git branch -D b2 >/dev/null 2>&1; git switch -qc b3 && git switch -q main',
        'fetch': 'git fetch -q origin && git fetch -q origin', 'push': 'git push -q origin HEAD:refs/heads/x 2>&1', 'merge': 'git switch -qc m1 && echo m > m && git add m && git commit -qm m && git switch -q main && echo n > n && git add n && git commit -qm n && git merge -q m1 -m mm',
        'merge conflict': 'git switch -qc c1 && echo A > f && git commit -qam A && git switch -q main && echo B > f && git commit -qam B && { git merge c1 >/dev/null 2>&1; test -f .git/MERGE_HEAD; } && git merge --abort && test -z "$(git status --porcelain)"',
        'rebase': 'git switch -qc r1 HEAD~1 && echo r > r && git add r && git commit -qm r && git rebase -q main && git switch -q main', 'rebase conflict': 'git switch -qc r2 c1 && { git rebase main >/dev/null 2>&1; test -d .git/rebase-merge; } && echo AB > f && git add f && GIT_EDITOR=true git rebase --continue >/dev/null 2>&1 && git switch -q main'}
EXTRA = {'apply-backend rebase': 'git switch -qc r3 HEAD~1 && echo q > q && git add q && git commit -qm q && git rebase -q --apply main && git switch -q main', 'stash': 'echo s >> f && git stash -q && git stash pop -q && git checkout -q f', 'cherry-pick': 'git switch -qc p1 && echo p > p && git add p && git commit -qm p && git switch -q main && echo z > z && git add z && git commit -qm z && git cherry-pick p1 >/dev/null',
         'cherry-pick conflict': '{ git cherry-pick c1 >/dev/null 2>&1; test -f .git/CHERRY_PICK_HEAD; } && git cherry-pick --abort', 'cherry-pick range conflict': '{ git cherry-pick m1 c1 >/dev/null 2>&1; true; } ; git cherry-pick --abort 2>/dev/null || git cherry-pick --quit', 'revert conflict': '{ git revert --no-edit HEAD~3 >/dev/null 2>&1; true; }; git revert --abort 2>/dev/null; git status >/dev/null',
         'squash': 'git merge --squash -q p1 >/dev/null 2>&1; git reset -q --hard', 'annotated tag': 'GIT_EDITOR="echo t >" git tag -a t1', 'reset, reflog': 'git reset -q --hard HEAD~1 && git reset -q --hard ORIG_HEAD && git reflog >/dev/null', 'autostash merge': 'echo u >> z; git merge -q --autostash m1 && git checkout -q z', 'pack-refs, gc, repack': 'git pack-refs --all && git gc -q && git repack -adq', 'gc noise': 'test -z "$(git repack -adq 2>&1)"', 'partial commit': 'echo k > k && git add k && echo y >> z && git commit -qm pc z', 'stash -u -p': 'echo l > l && git stash -uq && git stash drop -q',
         'shallow fetch': 'git fetch -q --depth 1 origin 2>&1', 'rerere': 'git -c rerere.enabled=true merge c1 >/dev/null 2>&1; test ! -d .git/rr-cache || test -s .git/MERGE_RR || true; git merge --abort 2>/dev/null; true', 'bisect': 'git bisect start HEAD HEAD~2 >/dev/null && git bisect good >/dev/null && git bisect reset -q 2>/dev/null || git bisect reset >/dev/null'}
def suite(name, prof):
    s = Session(fresh('gm-' + re.sub(r'\W', '_', name)), 9); pf = s.root + '/p.sb'; open(pf, 'w').write(prof); o = s.argv; s.argv = lambda c: o(c, pf); env = s.env()
    subprocess.run('for i in 1 2 3; do echo $i > f; git add f; git commit -qm $i; done; git clone -q --bare . %s/ses/tmp/o.git; git remote add origin file://%s/ses/tmp/o.git; git --git-dir %s/ses/tmp/o.git branch other main' % ((s.root,) * 3), shell=True, cwd=s.ws, env=env, check=True)
    out = [], []
    for i, d in enumerate((CORE, EXTRA)):
        for n, c in d.items():
            rc, t = s.run(c)
            if rc != 0: out[i].append(n)
            if rc != 0 and name == 'full': print('   full list fails:', n, t[-200:])
    shutil.rmtree(s.root); return name, out
V = {'full': P}
for n in dirs: V[n + '/'] = P[:a] + G.replace(re.search(r'\((objects\|[^)]*)\)', G)[1], '|'.join(x for x in dirs if x != n)) + P[b:]
for n in files: V[n] = P[:a] + G.replace(re.search(r'\((HEAD\|[^)]*)\)', G)[1], '|'.join(x for x in files if x != n)) + P[b:]
for k, n in more.items(): assert k in G, k; V[n] = P[:a] + G.replace(k, 'NO_(START' if n == 'BISECT_*' else '') + P[b:]
with ThreadPoolExecutor(5) as ex: R = dict(ex.map(lambda kv: suite(*kv), V.items()))
base = R.pop('full'); print('full list, failures:', base)
for n, (c, e) in R.items(): print('%-18s | %-9s | %s' % (n, 'core' if set(c) - set(base[0]) else 'extra' if set(e) - set(base[1]) else 'UNUSED', ', '.join([x for x in c if x not in base[0]] + [x for x in e if x not in base[1]])))
