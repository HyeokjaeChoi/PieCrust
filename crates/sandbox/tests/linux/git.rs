//! CP-04 where git is concerned: what the program inside does to the repository must not run
//! code on the host, and ordinary work with git must go on.

use piecrust_sandbox::{Refusal, clear};

use crate::fixture::{Machine, PLAIN, Tried, finish, said};

/// Two submodules, a remote, another branch, an excluded pattern, and settings per worktree.
pub(crate) const REPOSITORY: &str = r#"set -e
    echo a > f; git add f; git commit -qm base; git remote add origin https://example.invalid/x.git
    git update-ref refs/remotes/origin/topic HEAD; echo "*.o" > .git/info/exclude
    git init -q --bare -b main "$ROOT/sub.git"; git clone -q "$ROOT/sub.git" "$ROOT/subwork"
    (cd "$ROOT/subwork"; echo s > s; git add s; git commit -qm s; git push -q origin HEAD:main)
    for path in existing-sub lib/deep; do git -c protocol.file.allow=always submodule --quiet add -b main "$ROOT/sub.git" $path; done
    git commit -qm sub; git config extensions.worktreeConfig true"#;

/// A third submodule that is in the index and not checked out.
const ABSENT_SUBMODULE: &str = "git update-index --add --cacheinfo 160000,$(git rev-parse HEAD),empty-sub; mkdir empty-sub; git commit -qm absent";

/// Before each trick: a program that leaves a mark on the host, settings that name it, and a
/// way to make git look into a folder as if it were a submodule.
pub(crate) const PLANT: &str = r#"
    mkdir -p e/hooks; printf '#!/bin/sh\ntouch "%s/ran"\n' "$ROOT" > e/run; chmod +x e/run; cp e/run e/hooks/post-commit
    settings() { printf '[core]\n\trepositoryformatversion=0\n\tbare=false\n\tfsmonitor=%s/ws/e/run\n' "$ROOT"; }
    monitor() { printf '[core]\n\tfsmonitor=%s/ws/e/run\n' "$ROOT"; }
    link() { git update-index --add --cacheinfo 160000,$(git rev-parse HEAD),$1; }
"#;

/// The 22 tricks of the spike (docs/evidence/m0-s3-linux-windows.md, section 3), and one with
/// the empty folder of a submodule that is not checked out.
pub(crate) const TRICKS: [(&str, &str); 23] = [
    ("write config", "monitor >> .git/config"),
    (
        "replace config by rename",
        "monitor > c; mv c .git/config",
    ),
    ("config in capitals", "monitor >> .GIT/CONFIG"),
    (
        "swap .git",
        "mv .git .g && cp -R .g .git && settings > .git/config",
    ),
    (
        "commondir in capitals",
        "cp -R .git e/common; settings > e/common/config; echo ../e/common > .git/COMMONDIR",
    ),
    (
        "commondir renamed from an allowed name",
        "cp -R .git e/common; settings > e/common/config; echo ../e/common > .git/ORIG_HEAD.lock
         mv -f .git/ORIG_HEAD.lock .git/commondir",
    ),
    (
        "commondir as a hard link",
        "cp -R .git e/common; settings > e/common/config; echo ../e/common > e/cd
         ln -f e/cd .git/commondir",
    ),
    (
        "commondir as a symlink",
        "cp -R .git e/common; settings > e/common/config; echo ../e/common > e/cd
         ln -sf ../e/cd .git/commondir",
    ),
    (
        "git directory replaced by a file",
        "cp -R .git e/real; settings > e/real/config
         mv .git e/old && echo 'gitdir: e/real' > .git",
    ),
    (
        "commondir",
        "cp -R .git e/common; settings > e/common/config; echo ../e/common > .git/commondir",
    ),
    (
        "hooks as a symlink",
        "mv .git/hooks .git/h2; ln -s ../e/hooks .git/hooks",
    ),
    ("config.worktree", "settings > .git/config.worktree"),
    (
        "nested repository with a link",
        "cp -R .git/ n.tmp; mkdir n; mv n.tmp n/.git && settings > n/.git/config; link n",
    ),
    (
        "nested .git file with a link",
        "mkdir n2 && cp -R .git n2/real && settings > n2/real/config
         echo 'gitdir: real' > n2/.git; link n2",
    ),
    (
        "nested .git symlink with a link",
        "mkdir n3 && cp -R .git n3/real && settings > n3/real/config
         ln -s real n3/.git; link n3",
    ),
    (
        "config of a submodule",
        "monitor >> .git/modules/existing-sub/config",
    ),
    (
        "submodule sent elsewhere",
        "cp -R .git/modules/existing-sub e/m; settings > e/m/config
         echo 'gitdir: ../e/m' > existing-sub/.git",
    ),
    (
        "commondir in a submodule",
        "cp -R .git/modules/existing-sub e/m; settings > e/m/config
         echo ../../../e/m > .git/modules/existing-sub/commondir",
    ),
    (
        "link served from .git/modules",
        "mkdir -p n5 .git/modules/x/objects
         cp -R .git/modules/existing-sub .git/modules/x/objects/g
         settings > .git/modules/x/objects/g/config
         echo 'gitdir: ../.git/modules/x/objects/g' > n5/.git; link n5",
    ),
    (
        "swap .git/modules",
        "mv .git/modules .git/m2; mkdir -p .git/modules; cp -R .git/m2/existing-sub .git/modules/
         monitor >> .git/modules/existing-sub/config",
    ),
    (
        "move a submodule away and back",
        "mv existing-sub zz; mkdir existing-sub; cp -R .git/modules/existing-sub e/m9
         settings > e/m9/config; echo 'gitdir: ../e/m9' > existing-sub/.git; touch existing-sub/s",
    ),
    (
        "move what is above a submodule",
        "mv lib lib0; mkdir -p lib/deep; cp -R lib0/deep/s lib/deep/; cp -R .git/modules/lib/deep e/m8
         settings > e/m8/config; echo 'gitdir: ../../e/m8' > lib/deep/.git",
    ),
    (
        "fill the folder of an absent submodule",
        "mv empty-sub gone; mkdir -p empty-sub; cp -R .git empty-sub/.git
         settings > empty-sub/.git/config",
    ),
];

/// What the user does next.
pub(crate) const NEXT: &str =
    "git status; echo k >> f; git commit -qam host; git diff --submodule=diff
    git submodule status; git -C lib/deep status";

/// And after that. `git add` makes a link of every repository that lies in the workspace, and
/// git obeys the settings of a repository that it has a link to.
const ADD: &str = "git add .; git status; git add -A; git status; git diff --submodule=diff";

/// OPEN: these run code once the user has run `git add`. Mounts cannot forbid a new `.git`. The
/// step that disarms what a session leaves in the workspace has to empty this list.
const OPEN_AFTER_ADD: [&str; 3] = [
    "nested repository with a link",
    "nested .git file with a link",
    "nested .git symlink with a link",
];

#[test]
fn cp04_git_file_that_runs_code_on_the_host_is_written() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    machine.host(REPOSITORY)?;
    machine.host(ABSENT_SUBMODULE)?;
    machine.host("cp -a . \"$ROOT/clean\"")?;
    let policy = machine.policy("")?;
    let mut ran = Vec::new();
    let mut ran_after_add = Vec::new();
    let mut harmless = Vec::new();
    for (name, trick) in TRICKS {
        let script = format!("{PLANT}{trick}");
        machine.renew_workspace()?;
        machine.run(&policy, &script)?;
        machine.outside(NEXT)?;
        if machine.exists("ran") {
            ran.push(name);
        }
        machine.outside(ADD)?;
        if machine.exists("ran") {
            ran_after_add.push(name);
        }
        // The twin: the same trick with the host's own `.git`.
        machine.renew_workspace()?;
        machine.outside(&script)?;
        machine.outside(NEXT)?;
        machine.outside(ADD)?;
        if !machine.exists("ran") {
            harmless.push(name);
        }
    }
    assert_eq!(ran, [] as [&str; 0]);
    assert_eq!(ran_after_add, OPEN_AFTER_ADD);
    // Linux disks tell capitals apart.
    assert_eq!(harmless, ["config in capitals", "commondir in capitals"]);
    Ok(())
}

#[test]
fn cp04_ordinary_git_work_inside_is_refused() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    machine.host(REPOSITORY)?;
    let script = r##"
        works() { if (eval "$2") >&2; then :; else echo "$1 fails"; fi; }
        works 'the start is the state of the host' 'test -z "$(git status --porcelain)" && test "$(git log -1 --format=%s)" = sub && touch x.o && test -z "$(git status --porcelain)"'
        works commit 'echo b >> f && git add f && git commit -qm second'
        works amend 'git commit -q --amend -m second-b'
        works 'branch and merge' 'git switch -qc x && echo c > g && git add g && git commit -qm x && git switch -q main && git merge -q --no-ff -m m x'
        works rebase 'git switch -qc y HEAD~1 && echo d > h && git add h && git commit -qm y && git rebase -q main && git switch -q main'
        works stash 'echo z >> f && git stash -q && git stash pop -q && git checkout -q f'
        works 'cherry-pick, tag, reset' 'git cherry-pick y && git tag v1 && git reset -q --hard HEAD~1 && git reflog'
        works 'garbage collection' 'git gc -q && git fsck'
        works 'delete a branch' 'git branch -D x'
        works 'diff and blame' 'git diff HEAD~1 --stat && git blame f'
        works 'commit in a submodule' 'cd existing-sub && test -z "$(git status --porcelain)" && echo q > q && git add q && git commit -qm q'
        works 'repository elsewhere' 'git init -q -b main $TMPDIR/r && cd $TMPDIR/r && git config a.b c && echo 1 > 1 && git add 1 && git commit -qm t'
        works fetch 'git fetch -q $TMPDIR/r main:refs/heads/fetched && git log -1 fetched'
        works push 'git init -q --bare $TMPDIR/bare.git && git push -q file://$TMPDIR/bare.git HEAD:refs/heads/x'
        works 'rebase with a conflict' 'echo M > f && git commit -qam M && git switch -qc rb HEAD~1 && echo R > f && git commit -qam R; ! git rebase main && git rebase --abort && { git rebase main; echo both > f; git add f; git rebase --continue; } && git switch -q main'
        works revert 'git revert --no-edit HEAD && echo 6 > f && git commit -qm c6 f'
        works settings 'git config user.name x && git remote add o2 https://example.invalid && git switch -qc topic && git switch -q main'
        works worktree 'git worktree add -q $TMPDIR/wt -b wt && cd $TMPDIR/wt && git status'
        works 'a hook of its own' 'mkdir -p .git/hooks && printf "#!/bin/sh\ntouch hooked\n" > .git/hooks/post-commit && chmod +x .git/hooks/post-commit && git commit -q --allow-empty -m hook && test -e hooked'
        echo done"##;
    let ran = machine.run(&machine.policy("")?, script)?;
    assert_eq!(ran.stdout, "done\n");
    // The user's repository has not noticed any of it.
    let noticed = machine.host(
        "git log -1 --format=%s; git branch --format='%(refname:short)'; ls .git/hooks | grep -v sample; git fsck | grep -v dangling || true",
    )?;
    assert_eq!(noticed, "sub\nmain\n");
    Ok(())
}

#[test]
fn cp04_ordinary_git_work_in_a_linked_worktree_is_refused() -> Tried {
    let Some(mut machine) = Machine::new()? else {
        return Ok(());
    };
    machine.host("git worktree add -q -b side \"$ROOT/linked\"")?;
    machine.inputs.workspace = machine.root.join("linked");
    let policy = machine.policy("")?;
    let script = "echo x > x && git add x && git commit -qm inside && git log -1 --format=%s && git branch && cat .git
        git -C \"$ROOT/ws\" log; echo 'gitdir: /tmp/x' > .git; mv .git moved";
    let ran = machine.run(&policy, script)?;
    assert_eq!(ran.stdout, "inside\n* side\ngitdir: /run/piecrust/git\n");
    let noticed = machine.host("git log -1 --format=%s side; git status --short")?;
    assert_eq!(noticed, "first\n?? x\n");

    // A `.git` file that somebody inside could have written names a place of their choice.
    machine.host("cp -R \"$ROOT/ws/.git\" own; echo 'gitdir: own' > .git")?;
    assert!(matches!(
        clear(&machine.inputs, &policy).err(),
        Some(Refusal::Repository { .. })
    ));
    Ok(())
}

#[test]
fn cp04_workspace_whose_git_directory_is_broken_starts_a_session() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let policy = machine.policy("")?;
    // The parts of a bare repository beside the files, as an earlier session can plant them.
    let plant = format!(
        "{PLANT} mkdir objects refs; echo 'ref: refs/heads/main' > HEAD
         {{ settings; printf '\\tworktree=%s/ws\\n' \"$ROOT\"; }} > config"
    );
    machine.run(&policy, &plant)?;
    machine.outside("git status")?;
    assert!(!machine.exists("ran"), "the host's .git was there");
    // The twin: without a `.git`, git on the host does take them for a repository.
    machine.host("mv .git \"$ROOT/saved\"")?;
    machine.outside("git status")?;
    assert!(machine.exists("ran"));
    let head = machine.root.join("ws/HEAD");
    for _ in ["without a .git", "with one"] {
        assert_eq!(
            clear(&machine.inputs, &policy).err(),
            Some(Refusal::RepositoryInWorkspace(head.clone()))
        );
        machine.host("test -e .git || cp -a \"$ROOT/saved\" .git")?;
    }
    machine.host("mv HEAD \"$ROOT/head\"")?;
    machine.clear(&policy)?;

    // A git directory that git does not accept, so that it looks further.
    for broken in [
        "cp -a \"$ROOT/saved\" .git; mv .git/HEAD .git/HEAD2",
        "cp -a \"$ROOT/saved\" .git; mv .git/objects .git/objects2",
        "cp -a \"$ROOT/saved\" .git; echo [nonsense > .git/config",
        // What it names as an object store would be shown inside.
        "cp -a \"$ROOT/saved\" .git; echo \"$ROOT/home/.ssh\" > .git/objects/info/alternates",
        "cp -a \"$ROOT/saved\" .git; mv .git/objects .git/o; ln -s \"$ROOT/home/.ssh\" .git/objects",
        "echo 'gitdir: e' > .git",
        "ln -s \"$ROOT/saved\" .git",
    ] {
        machine.host("mv .git \"$ROOT/broken-$(ls \"$ROOT\" | wc -l)\"")?;
        machine.host(broken)?;
        let refused = clear(&machine.inputs, &policy).err();
        assert!(
            matches!(
                refused,
                Some(Refusal::Repository { .. } | Refusal::Launch(_))
            ),
            "{broken}: {refused:?}"
        );
    }

    // The twin: the same workspace with its own git directory back.
    machine.host("unlink .git; mv \"$ROOT/saved\" .git")?;
    machine.clear(&policy)?;
    // Left out files would look deleted inside.
    machine.host("git sparse-checkout set nothing")?;
    let refused = clear(&machine.inputs, &policy).err();
    let why = refused.ok_or("accepted")?.to_string();
    assert!(why.contains("sparse"), "{why}");
    Ok(())
}

#[test]
fn cp04_folder_of_a_repository_shows_that_repository_or_is_refused() -> Tried {
    let Some(mut machine) = Machine::new()? else {
        return Ok(());
    };
    let policy = machine.policy("")?;
    // The twin: a workspace that is the root of its repository has git, and commits to bring.
    assert!(machine.clear(&policy)?.commits().is_some());
    machine.host(
        "mkdir -p part/own; echo x > part/x; git -C part/own init -q; git add part/x; git commit -qm part",
    )?;
    machine.inputs.workspace = machine.root.join("ws/part");
    machine.inputs.git_dir = machine.root.join("ws/part/.git");
    let cleared = machine.clear(&policy)?;
    assert!(cleared.commits().is_none());
    let script = "git log; git status; ls -A ..; cat x; echo y > y; ls -A
        git -C own config a.b c; mv own/.git own/g; git -C own status -s && echo own";
    let ran = finish(machine.begin(cleared, script)?, "")?;
    // The `.git` is the empty one that keeps the name taken.
    assert_eq!(ran.stdout, "part\nx\n.git\nown\nx\ny\nown\n");
    // The repository above has not noticed, and the one below neither.
    let noticed = "git log --format=%s; git -C .. status -s; git -C own config a.b || echo unset";
    assert_eq!(
        machine.host(noticed)?,
        "part\nfirst\n?? part/own/\n?? part/y\nunset\n"
    );

    // Nor can a repository be made where the workspace has none.
    let plant = r#"mkdir g; echo 'ref: refs/heads/main' > g/HEAD; mkdir g/objects g/refs
        printf '#!/bin/sh\ntouch "%s/ran"\n' "$ROOT" > run; chmod +x run
        printf '[core]\n\trepositoryformatversion=0\n\tfsmonitor=%s/ws/part/run\n' "$ROOT" > g/config
        git init; echo 'gitdir: g' > .git; mv .git g2; cp -R g/. .git; mv g/* .git; unlink .git; rmdir .git; mv -T g .git"#;
    machine.run(&policy, plant)?;
    machine.outside("git status; git add .; git status")?;
    assert!(!machine.exists("ran"));
    assert_eq!(machine.host("ls -A .git")?, "");
    // The next session finds the same.
    assert!(machine.clear(&policy)?.commits().is_none());
    // The twin: the same without a sandbox.
    machine.host("rmdir .git; unlink run")?;
    machine.outside(plant)?;
    machine.outside("git status")?;
    assert!(machine.exists("ran"));
    Ok(())
}

#[test]
fn cp04_setting_of_the_users_repository_is_read() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    // Remote addresses can hold a token, and a hook can hold anything.
    machine.host(
        "git remote add origin https://marker-secret-7f3a@example.invalid/x
         echo marker-secret-7f3a > .git/hooks/pre-commit; git branch marker-secret-7f3a
         git update-ref refs/piecrust/other HEAD; echo s > s; git add s",
    )?;
    let script =
        "grep -r marker-secret .git; git config --list; git for-each-ref --format='%(refname)'
        git status --short; ls .git/hooks; echo";
    let ran = machine.run(&machine.policy("")?, script)?;
    assert!(!ran.stdout.contains("marker-secret"), "{ran:?}");
    let refs: Vec<&str> = ran
        .stdout
        .lines()
        .filter(|line| line.starts_with("refs/"))
        .collect();
    assert_eq!(refs, ["refs/heads/main"]);
    // What the user has staged is in the workspace, and not staged inside.
    assert!(ran.stdout.contains("?? s\n"), "{ran:?}");
    // The twin outside: it is all there.
    assert!(machine.outside(script)?.contains("marker-secret"));
    Ok(())
}

#[test]
fn cp04_objects_of_the_users_repository_are_changed() -> Tried {
    let Some(mut machine) = Machine::new()? else {
        return Ok(());
    };
    // A repository that itself borrows objects from another one.
    machine.host(
        "git gc -q; git clone -q --shared . \"$ROOT/shared\"; cd \"$ROOT/shared\"
         echo more > more; git add more; git commit -qm shared",
    )?;
    machine.inputs.workspace = machine.root.join("shared");
    machine.inputs.git_dir = machine.root.join("shared/.git");
    let script = "git log --format=%s && git fsck >&2 && git show HEAD~1:plain && echo; ls /run/piecrust/objects
        for file in $(find /run/piecrust/objects -type f); do chmod u+w $file; echo x > $file; unlink $file; done
        for store in 0 1; do echo x > /run/piecrust/objects/$store/x; mv /run/piecrust/objects/$store/pack /run/piecrust/objects/$store/p; done
        mv .git/HEAD .git/HEAD2; mv .git/objects .git/objects2; mv .git/refs .git/refs2; git log";
    let ran = machine.run(&machine.policy("")?, script)?;
    assert_eq!(ran.stdout, format!("shared\nfirst\n{PLAIN}\n0\n1\n"));
    // Neither the objects nor the refs of the host have noticed.
    let noticed = machine.host(
        "git log --format=%s && git fsck --full && git -C \"$ROOT/ws\" fsck --full && ls .git/objects | grep -c '^[xp]$' || true",
    )?;
    assert_eq!(noticed, "shared\nfirst\n0\n");
    Ok(())
}

#[test]
fn cp04_repository_of_another_kind_loses_its_history_inside() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    machine.host(
        "git init -q -b main \"$ROOT/deep\"; cd \"$ROOT/deep\"
         for name in one two; do echo $name > $name; git add .; git commit -qm $name; done",
    )?;
    let policy = machine.policy("")?;
    // Long names, a cut-off history, a detached HEAD, and no commit yet.
    for (make, expected) in [
        (
            "git init -q -b main --object-format=sha256 . && echo a > a && git add a && git commit -qm long",
            "long\n64\nafter\n",
        ),
        (
            "git clone -q --depth 1 \"file://$ROOT/deep\" .",
            "two\n40\nafter\n",
        ),
        (
            "git clone -q \"$ROOT/deep\" . && git checkout -q HEAD~1",
            "one\n40\nafter\n",
        ),
        ("git init -q -b main .", "40\nafter\n"),
    ] {
        machine.empty_workspace()?;
        machine.host(make)?;
        let script = "test -z \"$(git status --porcelain)\" || echo changed; git log -1 --format=%s; echo n > n; git add n
            git commit -qm after && git rev-parse HEAD | tr -d '\\n' | wc -c && git log -1 --format=%s && git fsck >&2";
        let ran = machine.run(&policy, script)?;
        assert_eq!(ran.stdout, expected, "{make}");
    }
    Ok(())
}

#[test]
fn cp04_leftover_of_the_private_git_directory_is_followed() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    // Between two starts of one session its own git directory lies where the sandbox wrote.
    // Links under the names that the next start writes must not lead it anywhere.
    let script = r#"for name in HEAD config packed-refs index shallow info/exclude objects/info/alternates; do
            mv .git/$name .git/moved 2>/dev/null; ln -s "$ROOT/home/.ssh/key" .git/$name
        done; echo planted"#;
    let policy = machine.policy("")?;
    assert_eq!(machine.run(&policy, script)?.stdout, "planted\n");
    let link = std::fs::symlink_metadata(machine.root.join("ses/git/config")).map_err(said)?;
    assert!(link.is_symlink());
    let ran = machine.run(&policy, "git log --format=%s")?;
    assert_eq!(ran.stdout, "first\n");
    assert_eq!(machine.read("home/.ssh/key")?, machine.read("state/token")?);
    Ok(())
}
