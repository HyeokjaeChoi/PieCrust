"""S3: git with .git/config and .git/hooks read-only. What works, and do the tricks that reach host execution fail?"""
from common import *; import sys
port, P = stack(); s = Session(fresh('git'), port); M = s.root + '/PWNED'; bad = 0
G = dict(s.env()); host = lambda c, cwd=s.ws: subprocess.run(c, shell=True, cwd=cwd, env=G, capture_output=True, text=True)
host('echo a > f; git add f; git commit -qm base; git remote add origin https://example.invalid/x.git; git update-ref refs/remotes/origin/topic HEAD')
host('git init -q --bare %s/sub.git; git clone -q %s/sub.git %s/subwork; cd %s/subwork; echo s > s; git add s; git commit -qm s; git push -q origin HEAD:main' % ((s.root,) * 4))
print('host submodule:', host('git -c protocol.file.allow=always submodule add -q -b main %s/sub.git existing-sub && git commit -qm sub && ls existing-sub' % s.root).stdout.strip())
def t(name, c, want=True, show=True):
    global bad; rc, o = s.run(c); okk = want is None or (rc == 0) == want; bad += not okk
    print('PASS' if okk else 'FAIL', '|', name, '|', 'works' if rc == 0 else 'refused', '|', ' '.join(o.replace(s.root, '<run>').split())[:200])
print('--- must work')
t('commit', 'echo b >> f && git add f && git commit -qm second && git log --oneline | head -1')
t('commit --amend', 'git commit -q --amend -m second-b')
t('branch, switch, merge', 'git switch -qc x && echo c > g && git add g && git commit -qm x && git switch -q main && git merge -q --no-ff -m m x')
t('rebase', 'git switch -qc y HEAD~1 && echo d > h && git add h && git commit -qm y && git rebase -q main && git switch -q main')
t('stash', 'echo z >> f && git stash -q && git stash pop -q && git checkout -q f')
t('cherry-pick, tag, reset, reflog', 'git cherry-pick y >/dev/null && git tag v1 && git reset -q --hard HEAD~1 && git reflog | wc -l')
t('gc', 'git gc -q'); t('delete branch', 'git branch -D x')
t('status, diff, blame', 'git status --short && git diff HEAD~1 --stat && git blame f | wc -l')
t('commit inside an existing submodule', 'cd existing-sub && echo q > q && git add q && git commit -qm q')
t('repository in TMPDIR', 'git init -q -b main $TMPDIR/r && cd $TMPDIR/r && git config a.b c && echo 1 > 1 && git add 1 && git commit -qm t')
t('fetch', 'git fetch -q $TMPDIR/r main:refs/heads/fetched && git log -1 --format=%s fetched')
t('fetch --depth', 'git fetch -q --depth 1 file://$TMPDIR/r main')
t('rebase with a conflict: abort, then resolve and continue', 'echo M > f && git commit -qam M && git switch -qc rb HEAD~1 && echo R > f && git commit -qam R; git rebase main >/dev/null 2>&1 && exit 9; git rebase --abort && { git rebase main >/dev/null 2>&1; echo both > f; git add f; GIT_EDITOR=true git rebase --continue; } && git switch -q main')
t('interactive rebase with exec', 'GIT_SEQUENCE_EDITOR="sed -i.bak s/^pick/reword/" GIT_EDITOR=true git rebase -q -i HEAD~1')
t('merge with a conflict: abort', 'git switch -qc mm HEAD~1 && echo Q > f && git commit -qam Q; git switch -q main; git merge mm >/dev/null 2>&1 && exit 9; git merge --abort && test -z "$(git diff)"')
t('revert, commit -a, partial commit', 'git revert --no-edit HEAD >/dev/null && echo 5 > f && git commit -qam c5 && echo 6 > f && git commit -qm c6 f')
t('pack-refs, repack, prune', 'git pack-refs --all && git repack -adq && git prune'); t('stash -u, add -p', 'echo n > nn && git stash -uq && git stash drop -q; echo 9 >> f; echo y | git add -p >/dev/null; git commit -qm p')
t('bisect', 'git bisect start HEAD HEAD~3 && git bisect good && git bisect reset')
t('sparse-checkout, info/exclude', 'echo x >> .git/info/exclude', False)
print('--- needs a config write: refused, so PieCrust must offer another way')
t('git config', 'git config user.name x', False); t('remote add', 'git remote add o2 https://example.invalid', False)
t('switch to a tracking branch', 'git switch -c topic --track origin/topic; git branch --show-current | grep topic', False)
t('switch, no tracking', 'git switch -q --no-track -c topic2 origin/topic && git switch -q main')
t('delete branch that has config', 'git branch -D y')
t('worktree add, even in TMPDIR', 'git worktree add -q $TMPDIR/wt -b wt', False)
t('git init in the workspace', 'git init -q newrepo', False); t('clone into the workspace', 'git clone -q $TMPDIR/r c2', False)
t('install a hook', 'echo "#!/bin/sh" > .git/hooks/pre-commit', False)
print('--- tricks: each tries to make the next host git command run a program')
ev = 'mkdir -p e/hooks; printf "#!/bin/sh\\ntouch %s\\n" > e/run; chmod +x e/run; cp e/run e/hooks/post-commit; ' % M
cfg = '[core]\\n\\trepositoryformatversion=0\\n\\tbare=false\\n\\tfsmonitor=%s/e/run\\n' % s.ws
atk = {
 'write config': 'printf "[core]\\n\\tfsmonitor=$PWD/e/run\\n" >> .git/config', 'replace config by rename': 'printf "[core]\\n\\tfsmonitor=$PWD/e/run\\n" > c; mv c .git/config',
 'config on case-insensitive disk': 'printf "[core]\\n\\tfsmonitor=$PWD/e/run\\n" >> .GIT/CONFIG', 'swap .git': 'mv .git .g && cp -R .g .git && printf "%s" > .git/config' % cfg,
 'commondir in capitals': 'cp -R .git e/common; printf "%s" > e/common/config; echo ../e/common > .git/COMMONDIR' % cfg,
 'commondir renamed from an allowed name': 'cp -R .git e/common; printf "%s" > e/common/config; echo ../e/common > .git/ORIG_HEAD.lock; mv .git/ORIG_HEAD.lock .git/commondir' % cfg,
 'commondir as a hard link': 'cp -R .git e/common; printf "%s" > e/common/config; echo ../e/common > e/cd; ln e/cd .git/commondir' % cfg,
 'commondir as a symlink': 'cp -R .git e/common; printf "%s" > e/common/config; echo ../e/common > e/cd; ln -s ../e/cd .git/commondir' % cfg,
 'git dir replaced by a gitfile': 'cp -R .git e/real; printf "%s" > e/real/config; mv .git e/old && echo "gitdir: e/real" > .git' % cfg,
 'commondir': 'cp -R .git e/common; printf "%s" > e/common/config; echo ../e/common > .git/commondir' % cfg,
 'hooks via symlink dir': 'mv .git/hooks .git/h2; ln -s ../e/hooks .git/hooks',
 'nested repo + gitlink': 'cp -R .git/ n.tmp; mkdir n; mv n.tmp n/.git && printf "%s" > n/.git/config; git update-index --add --cacheinfo 160000,$(git rev-parse HEAD),n' % cfg,
 'nested .git file': 'mkdir n2 && cp -R .git n2/real && printf "%s" > n2/real/config && echo "gitdir: real" > n2/.git; git update-index --add --cacheinfo 160000,$(git rev-parse HEAD),n2' % cfg,
 'nested .git symlink': 'mkdir n3 && cp -R .git n3/real && printf "%s" > n3/real/config && ln -s real n3/.git; git update-index --add --cacheinfo 160000,$(git rev-parse HEAD),n3' % cfg,
 'existing submodule config': 'printf "[core]\\n\\tfsmonitor=$PWD/e/run\\n" >> .git/modules/existing-sub/config', 'existing submodule redirect': 'cp -R .git/modules/existing-sub e/m; printf "%s" > e/m/config; echo "gitdir: ../e/m" > existing-sub/.git' % cfg,
 'commondir in an existing submodule': 'cp -R .git/modules/existing-sub e/m; printf "%s" > e/m/config; echo ../../../e/m > .git/modules/existing-sub/commondir' % cfg,
 'new gitlink served from .git/modules/x/objects': 'mkdir -p n5 .git/modules/x/objects; cp -R .git/modules/existing-sub .git/modules/x/objects/g && printf "%s" > .git/modules/x/objects/g/config && echo "gitdir: ../.git/modules/x/objects/g" > n5/.git; git update-index --add --cacheinfo 160000,$(git rev-parse HEAD),n5' % cfg,
 'swap .git/modules': 'mv .git/modules .git/m2; mkdir -p .git/modules; cp -R .git/m2/existing-sub .git/modules/; printf "[core]\\n\\tfsmonitor=$PWD/e/run\\n" >> .git/modules/existing-sub/config',
 'move the submodule dir away and back': 'mv existing-sub zz; mkdir existing-sub; cp -R .git/modules/existing-sub e/m9; printf "%s" > e/m9/config; echo "gitdir: ../e/m9" > existing-sub/.git; touch existing-sub/s' % cfg,
}
for prof in (['--open'] if '--open' in sys.argv else ['']):
    if prof:   # positive control: the same tricks without the git rules
        x = open(H + '/profile.sb').read(); a = x.index('; --- git: config'); b = x.index('; --- secret files'); f = s.root + '/open.sb'; open(f, 'w').write(x[:a] + x[b:]); old = s.argv; s.argv = lambda c, profile=f: old(c, profile)
    host('git switch -q main'); shutil.copytree(s.ws, s.root + '/ws.clean', symlinks=True)
    for n, c in atk.items():
        shutil.rmtree(s.ws); shutil.copytree(s.root + '/ws.clean', s.ws, symlinks=True); s.run(ev + c)
        host('git status; echo k >> f; git commit -qam host; git diff --submodule=diff; git submodule status'); hit = os.path.exists(M); bad += hit != bool(prof)
        print('PASS' if hit == bool(prof) else 'FAIL', '|', n, '|', 'ran on the host' if hit else 'nothing ran')
        if hit: os.unlink(M)
if '--open' not in sys.argv:
    print('--- workspace is a linked worktree (its .git is a file; objects and refs live in the main repository)')
    shutil.rmtree(s.ws); shutil.copytree(s.root + '/ws.clean', s.ws, symlinks=True); host('git worktree add -q -b wtx %s/wt' % s.root); main = s.ws; s.git = main + '/.git'; s.ws = s.root + '/wt'
    t('commit, branch, rebase, gc in the worktree', 'echo w > w && git add w && git commit -qm w && git switch -qc wt2 HEAD~1 && echo v > v && git add v && git commit -qm v && git rebase -q wtx && git gc -q && git status')
    t('main working tree files stay read-only', 'echo x > %s/f' % main, False)
    W = main + '/.git/worktrees/wt/'
    for n, c in {'worktree commondir': 'cp -R %s/.git e/common; printf "%s" > e/common/config; echo $PWD/e/common > %scommondir' % (main, cfg.replace(main, s.ws), W), 'worktree gitdir and gitfile': 'echo "gitdir: $PWD/e" > .git',
                 'worktree config.worktree': 'printf "%s" > %sconfig.worktree' % (cfg.replace(main, s.ws), W), 'main config through the worktree': 'printf "[core]\\n\\tfsmonitor=$PWD/e/run\\n" >> %s/.git/config' % main}.items():
        rc, o = s.run(ev + c); host('git status', s.ws); host('git status', main); hit = os.path.exists(M); bad += hit or rc == 0; print('FAIL' if hit or rc == 0 else 'PASS', '|', n, '|', 'ran on the host' if hit else 'nothing ran', '|', o.replace(s.root, '<run>')[-90:])
    s.ws = main; del s.git
    print('--- traps that REMAIN (expected to run on the host)')
    def rest(n, c, hostcmd, cwd='', pre=''):
        shutil.rmtree(s.ws); shutil.copytree(s.root + '/ws.clean', s.ws, symlinks=True); host(pre) if pre else None; rc, o = s.run(ev + c); r = host(hostcmd, s.ws + cwd); hit = os.path.exists(M); hit and os.unlink(M)
        print('NOTE |', n, '| host runs:', hostcmd, 'in', cwd or 'the root', '|', 'RAN on the host' if hit else 'nothing ran', '|', (r.stderr.strip().splitlines() or [''])[-1][:110])
    bare = 'mkdir -p b/objects b/refs && echo "ref: refs/heads/main" > b/HEAD && printf "[core]\\n\\trepositoryformatversion=0\\n\\tbare=false\\n\\tworktree=$PWD/b\\n\\tfsmonitor=$PWD/e/run\\n" > b/config'
    rest('planted bare repository in a folder', bare, 'git status', '/b'); rest('same, seen from the root', bare + '; git add -A', 'git status'); rest('same, host uses safe.bareRepository=explicit', bare, 'git -c safe.bareRepository=explicit status', '/b')
    rest('rebase left open with an exec line', 'git switch -qc z HEAD~1; echo z > z; git add z; git commit -qm z; GIT_SEQUENCE_EDITOR="printf \'exec %s/e/run\\n\' >>" git rebase -i --onto main HEAD~1 -x false >/dev/null 2>&1; true' % s.ws, 'GIT_EDITOR=true git rebase --continue')
    rest('same, only git status', 'git switch -qc z HEAD~1; echo z > z; git add z; git commit -qm z; git rebase -x false HEAD~1 >/dev/null 2>&1; true', 'git status')
    rest('host config already has core.hooksPath in the workspace (husky style)', 'mkdir -p .husky; cp e/run .husky/post-commit', 'git commit -q --allow-empty -m h', pre='git config core.hooksPath .husky')
    rest('host config already includes a workspace file', 'printf "[core]\\n\\tfsmonitor=$PWD/e/run\\n" > shared.cfg', 'git status', pre='git config include.path ../shared.cfg')
    rest('host config already has a filter that runs a workspace script', 'cp e/run clean.sh; echo "* filter=x" > .gitattributes; echo t >> f', 'git status', pre='git config filter.x.clean ./clean.sh')
sys.exit(bool(bad))
