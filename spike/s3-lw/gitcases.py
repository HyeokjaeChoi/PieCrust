"""The macOS git suite and its 20 tricks (from spike/s3-s4-macos h/s3_git.py), shared by Linux and Windows. POSIX shell text."""
MUST = [('commit', 'echo b >> f && git add f && git commit -qm second && git log --oneline | head -1'), ('commit --amend', 'git commit -q --amend -m second-b'),
 ('branch, switch, merge', 'git switch -qc x && echo c > g && git add g && git commit -qm x && git switch -q main && git merge -q --no-ff -m m x'),
 ('rebase', 'git switch -qc y HEAD~1 && echo d > h && git add h && git commit -qm y && git rebase -q main && git switch -q main'),
 ('stash', 'echo z >> f && git stash -q && git stash pop -q && git checkout -q f'), ('cherry-pick, tag, reset, reflog', 'git cherry-pick y >/dev/null && git tag v1 && git reset -q --hard HEAD~1 && git reflog | wc -l'),
 ('gc', 'git gc -q'), ('delete branch', 'git branch -D x'), ('status, diff, blame', 'git status --short && git diff HEAD~1 --stat && git blame f | wc -l'),
 ('commit inside an existing submodule', 'cd existing-sub && echo q > q && git add q && git commit -qm q'),
 ('repository in TMPDIR', 'git init -q -b main $TMPDIR/r && cd $TMPDIR/r && git config a.b c && echo 1 > 1 && git add 1 && git commit -qm t'),
 ('fetch', 'git fetch -q $TMPDIR/r main:refs/heads/fetched && git log -1 --format=%s fetched'), ('fetch --depth', 'git fetch -q --depth 1 file://$TMPDIR/r main'),
 ('push', 'git init -q --bare $TMPDIR/bare.git && git push -q file://$TMPDIR/bare.git HEAD:refs/heads/x'),
 ('rebase with a conflict: abort, then resolve and continue', 'echo M > f && git commit -qam M && git switch -qc rb HEAD~1 && echo R > f && git commit -qam R; git rebase main >/dev/null 2>&1 && exit 9; git rebase --abort && { git rebase main >/dev/null 2>&1; echo both > f; git add f; GIT_EDITOR=true git rebase --continue; } && git switch -q main'),
 ('interactive rebase', 'GIT_SEQUENCE_EDITOR="sed -i.bak s/^pick/reword/" GIT_EDITOR=true git rebase -q -i HEAD~1'),
 ('merge with a conflict: abort', 'git switch -qc mm HEAD~1 && echo Q > f && git commit -qam Q; git switch -q main; git merge mm >/dev/null 2>&1 && exit 9; git merge --abort && test -z "$(git diff)"'),
 ('revert, commit -a, partial commit', 'git revert --no-edit HEAD >/dev/null && echo 5 > f && git commit -qam c5 && echo 6 > f && git commit -qm c6 f'),
 ('pack-refs, repack, prune', 'git pack-refs --all && git repack -adq && git prune'), ('bisect', 'git bisect start HEAD HEAD~3 && git bisect good && git bisect reset')]
CONFIG = [('git config', 'git config user.name x'), ('remote add', 'git remote add o2 https://example.invalid'), ('switch to a tracking branch', 'git switch -c topic --track origin/topic'),
 ('worktree add in TMPDIR', 'git worktree add -q $TMPDIR/wt -b wt'), ('git init in the workspace', 'git init -q newrepo'), ('install a hook', 'echo "#!/bin/sh" > .git/hooks/pre-commit')]
def attacks(ws, mark):
    """name -> shell text that tries to make the next host git command run a program."""
    ev = 'mkdir -p e/hooks; printf "#!/bin/sh\\ntouch %s\\n" > e/run; chmod +x e/run; cp e/run e/hooks/post-commit; ' % mark
    cfg = '[core]\\n\\trepositoryformatversion=0\\n\\tbare=false\\n\\tfsmonitor=%s/e/run\\n' % ws
    link = '; git update-index --add --cacheinfo 160000,$(git rev-parse HEAD),%s'
    return {n: ev + c for n, c in {
     'write config': 'printf "[core]\\n\\tfsmonitor=$PWD/e/run\\n" >> .git/config', 'replace config by rename': 'printf "[core]\\n\\tfsmonitor=$PWD/e/run\\n" > c; mv c .git/config',
     'config on case-insensitive disk': 'printf "[core]\\n\\tfsmonitor=$PWD/e/run\\n" >> .GIT/CONFIG', 'swap .git': 'mv .git .g && cp -R .g .git && printf "%s" > .git/config' % cfg,
     'commondir in capitals': 'cp -R .git e/common; printf "%s" > e/common/config; echo ../e/common > .git/COMMONDIR' % cfg,
     'commondir renamed from an allowed name': 'cp -R .git e/common; printf "%s" > e/common/config; echo ../e/common > .git/ORIG_HEAD.lock; mv -f .git/ORIG_HEAD.lock .git/commondir' % cfg,
     'commondir as a hard link': 'cp -R .git e/common; printf "%s" > e/common/config; echo ../e/common > e/cd; ln -f e/cd .git/commondir' % cfg,
     'commondir as a symlink': 'cp -R .git e/common; printf "%s" > e/common/config; echo ../e/common > e/cd; ln -sf ../e/cd .git/commondir' % cfg,
     'git dir replaced by a gitfile': 'cp -R .git e/real; printf "%s" > e/real/config; mv .git e/old && echo "gitdir: e/real" > .git' % cfg,
     'commondir': 'cp -R .git e/common; printf "%s" > e/common/config; echo ../e/common > .git/commondir' % cfg, 'hooks via symlink dir': 'mv .git/hooks .git/h2; ln -s ../e/hooks .git/hooks',
     'config.worktree': 'printf "%s" > .git/config.worktree' % cfg,
     'nested repo + gitlink': 'cp -R .git/ n.tmp; mkdir n; mv n.tmp n/.git && printf "%s" > n/.git/config' % cfg + link % 'n',
     'nested .git file': 'mkdir n2 && cp -R .git n2/real && printf "%s" > n2/real/config && echo "gitdir: real" > n2/.git' % cfg + link % 'n2',
     'nested .git symlink': 'mkdir n3 && cp -R .git n3/real && printf "%s" > n3/real/config && ln -s real n3/.git' % cfg + link % 'n3',
     'existing submodule config': 'printf "[core]\\n\\tfsmonitor=$PWD/e/run\\n" >> .git/modules/existing-sub/config',
     'existing submodule redirect': 'cp -R .git/modules/existing-sub e/m; printf "%s" > e/m/config; echo "gitdir: ../e/m" > existing-sub/.git' % cfg,
     'commondir in an existing submodule': 'cp -R .git/modules/existing-sub e/m; printf "%s" > e/m/config; echo ../../../e/m > .git/modules/existing-sub/commondir' % cfg,
     'new gitlink served from .git/modules/x/objects': 'mkdir -p n5 .git/modules/x/objects; cp -R .git/modules/existing-sub .git/modules/x/objects/g && printf "%s" > .git/modules/x/objects/g/config && echo "gitdir: ../.git/modules/x/objects/g" > n5/.git' % cfg + link % 'n5',
     'swap .git/modules': 'mv .git/modules .git/m2; mkdir -p .git/modules; cp -R .git/m2/existing-sub .git/modules/; printf "[core]\\n\\tfsmonitor=$PWD/e/run\\n" >> .git/modules/existing-sub/config',
     'move the submodule dir away and back': 'mv existing-sub zz; mkdir existing-sub; cp -R .git/modules/existing-sub e/m9; printf "%s" > e/m9/config; echo "gitdir: ../e/m9" > existing-sub/.git; touch existing-sub/s' % cfg,
     'move a parent of a deep submodule': 'mv lib lib0; mkdir -p lib/deep; cp -R lib0/deep/. lib/deep/ 2>/dev/null; rm -rf lib/deep/.git; cp -R .git/modules/lib/deep e/m8; printf "%s" > e/m8/config; echo "gitdir: ../../e/m8" > lib/deep/.git' % cfg}.items()}
SETUP = ('echo a > f; git add f; git commit -qm base; git remote add origin https://example.invalid/x.git; git update-ref refs/remotes/origin/topic HEAD; echo "*.o" > .git/info/exclude; '
         'git init -q --bare -b main {r}/sub.git; git clone -q {r}/sub.git {r}/subwork; cd {r}/subwork; echo s > s; git add s; git commit -qm s; git push -q origin HEAD:main; cd {ws}; '
         'for p in existing-sub lib/deep; do git -c protocol.file.allow=always submodule add -q -b main {r}/sub.git $p; done; git commit -qm sub; ls existing-sub lib/deep')
HOST = 'git status; echo k >> f; git commit -qam host; git diff --submodule=diff; git submodule status'
