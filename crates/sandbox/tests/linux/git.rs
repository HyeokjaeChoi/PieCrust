//! CP-04 where git is concerned: what the sandbox shows of the repositories on the host. What a
//! session with git does is tested with whole sessions, in `piecrust-session`.

use piecrust_sandbox::{Ended, Reading, Refusal, Work, clear, read_repository, record_repository};

use crate::fixture::{Machine, PLAIN, SECRET, Tried, finish, said};

/// Lays the parts of a bare repository beside the files. Its settings name a program that leaves
/// a mark on the host.
const BESIDE: &str = r#"mkdir objects refs; echo 'ref: refs/heads/main' > HEAD
    printf '#!/bin/sh\ntouch "%s/ran"\n' "$ROOT" > run; chmod +x run
    printf '[core]\n\trepositoryformatversion=0\n\tbare=false\n\tfsmonitor=%s/run\n\tworktree=%s\n' "$PWD" "$PWD" > config"#;

#[test]
fn cp04_workspace_that_can_become_a_repository_starts_a_session() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let policy = machine.policy("")?;
    machine.run(&policy, BESIDE)?;
    machine.outside("git status")?;
    assert!(!machine.exists("ran"), "the host's .git was there");
    machine.clear(&policy)?;
    // The twin: without a `.git`, git on the host does take them for a repository.
    machine.host("mv .git \"$ROOT/saved\"; mv \"$ROOT/ses/git\" \"$ROOT/ses/away\"")?;
    machine.outside("git status")?;
    assert!(machine.exists("ran"));
    let refused = Some(Refusal::RepositoryInWorkspace(machine.root.join("ws/HEAD")));
    assert_eq!(clear(&machine.inputs, &policy).err(), refused);
    // git takes no notice of an empty one.
    machine.host("mkdir .git")?;
    assert_eq!(clear(&machine.inputs, &policy).err(), refused);
    machine.host("unlink HEAD")?;
    machine.clear(&policy)?;
    Ok(())
}

#[test]
fn cp04_git_directory_that_was_replaced_is_mounted() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let policy = machine.policy("")?;
    let moved = Some(Refusal::GitDirMoved(machine.root.join("ws/.git")));
    // Since the caller has made the session's own git directory from it.
    machine.host("cp -a .git \"$ROOT/saved\"")?;
    for replace in [
        "mv .git \"$ROOT/gone\"",
        "ln -s \"$ROOT/saved\" .git",
        // What it names as the object store would be shown inside.
        "unlink .git; cp -a \"$ROOT/saved\" .git; mv .git/objects .git/o; ln -s \"$ROOT/home/.ssh\" .git/objects",
    ] {
        machine.host(replace)?;
        assert_eq!(clear(&machine.inputs, &policy).err(), moved, "{replace}");
    }
    // The twins: a store that the policy lists, and the one that was there.
    machine.host("unlink .git/objects; mv .git/o \"$ROOT/tools/objects\"; ln -s \"$ROOT/tools/objects\" .git/objects")?;
    let listed = machine.policy("read_paths = ['ROOT/tools']")?;
    let ran = machine.run(&listed, "git log --format=%s")?;
    assert_eq!(ran.stdout, "first\n");
    machine.host("unlink .git/objects; mv \"$ROOT/tools/objects\" .git/objects")?;
    machine.clear(&policy)?;
    Ok(())
}

#[test]
fn cp04_folder_of_a_repository_shows_that_repository() -> Tried {
    let Some(mut machine) = Machine::new()? else {
        return Ok(());
    };
    let policy = machine.policy("")?;
    machine.host(
        "mkdir -p part/own; echo x > part/x; git -C part/own init -q; git add part/x; git commit -qm part
         mv \"$ROOT/ses/git\" \"$ROOT/ses/away\"",
    )?;
    machine.host(&format!("git -C part/own config a.b {SECRET}"))?;
    machine.inputs.workspace = machine.root.join("ws/part");
    machine.inputs.git_dir = machine.root.join("ws/part/.git");
    let script = "git log; git status; ls -A ..; cat x; echo y > y; ls -A
        cat own/.git/config; git -C own config a.b c; mv own/.git own/g; echo done";
    let ran = machine.run(&policy, script)?;
    // The `.git` is the empty one that keeps the name taken.
    assert_eq!(ran.stdout, "part\nx\n.git\nown\nx\ny\ndone\n");
    // The repository above has not noticed, and the one below neither.
    let noticed = "git log --format=%s; git -C .. status -s; git -C own config a.b";
    assert_eq!(
        machine.host(noticed)?,
        format!("part\nfirst\n?? part/own/\n?? part/y\n{SECRET}\n")
    );

    // Nor can a `.git` be made where the workspace has none.
    let plant = r#"mkdir g; echo 'ref: refs/heads/main' > g/HEAD; mkdir g/objects g/refs
        printf '#!/bin/sh\ntouch "%s/ran"\n' "$ROOT" > run; chmod +x run
        printf '[core]\n\trepositoryformatversion=0\n\tfsmonitor=%s/ws/part/run\n' "$ROOT" > g/config
        git init; echo 'gitdir: g' > .git; mv .git g2; cp -R g/. .git; mv g/* .git; unlink .git; rmdir .git; mv -T g .git"#;
    machine.run(&policy, plant)?;
    machine.outside("git status; git add .; git status")?;
    assert!(!machine.exists("ran"));
    assert_eq!(machine.host("ls -A .git")?, "");
    // The next session finds the same.
    machine.clear(&policy)?;
    // The twin: the same without a sandbox.
    machine.host("rmdir .git; unlink run")?;
    machine.outside(plant)?;
    machine.outside("git status")?;
    assert!(machine.exists("ran"));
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
    machine.own_git()?;
    let theirs = machine.path("ws/.git/objects");
    let policy = machine.policy("read_paths = ['ROOT/ws/.git/objects']")?;
    let script = format!(
        "git log --format=%s && git fsck >&2 && git show HEAD~1:plain && echo
        for store in /run/piecrust/objects '{theirs}'; do
            for file in $(find $store -type f); do chmod u+w $file; echo x > $file; unlink $file; done
            echo x > $store/x; mv $store/pack $store/p
        done
        mv .git/HEAD .git/HEAD2; mv .git/objects .git/objects2; mv .git/refs .git/refs2; git log"
    );
    let ran = machine.run(&policy, &script)?;
    assert_eq!(ran.stdout, format!("shared\nfirst\n{PLAIN}\n"));
    // Neither the objects nor the refs of the host have noticed.
    let noticed = machine.host(
        "git log --format=%s && git fsck --full && git -C \"$ROOT/ws\" fsck --full && ls .git/objects | grep -c '^[xp]$' || true",
    )?;
    assert_eq!(noticed, "shared\nfirst\n0\n");
    Ok(())
}

/// Three gigabytes, so that a git without a limit still comes to an end here.
#[test]
fn cp09_git_that_reads_a_long_file_of_a_session_fills_the_memory() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    machine.host("git clone -q --bare . \"$ROOT/look\"")?;
    let git = |arguments: &[&str]| {
        let reading = Reading {
            git_dir: &machine.root.join("look"),
            work: None,
            stores: &[],
            developer_dir: &machine.inputs.developer_dir,
            helper: &machine.inputs.helper,
        };
        finish(read_repository(&reading, arguments).map_err(said)?, "")
    };
    assert_eq!(git(&["show-ref"])?.ended, Ended::Exited(0), "the twin");
    // A device has no end at all, and does not open.
    let devices = "alias.x=!for device in zero full random urandom null; do
        head -c 1 /dev/$device | wc -c; done; head -c 1 /proc/version | wc -c";
    let read = git(&["-c", &devices.replace('\n', " "), "x"])?;
    let read: Vec<&str> = read.stdout.split_whitespace().collect();
    assert_eq!(read, ["0", "0", "0", "0", "0", "1"], "the last is the twin");
    machine.host("truncate -s 3G \"$ROOT/look/refs/heads/zz\"")?;
    let ran = git(&["show-ref"])?;
    assert_eq!(ran.ended, Ended::Exited(128), "{ran:?}");
    Ok(())
}

#[test]
fn cp04_git_that_compares_the_workspace_reads_a_closed_file_or_writes() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    // A linked worktree and a submodule have a file for their `.git`.
    machine.host(&format!(
        "git clone -q --bare . \"$ROOT/look\"; mkdir -p keys sub linked; echo open > sub/open
         for f in sub/.env.local keys/id; do echo {SECRET} > $f; done
         git -C nested config a.b {SECRET}; git config a.b {SECRET}
         echo 'gitdir: ../nested/.git' > linked/.git"
    ))?;
    let port = machine.inputs.proxy_port;
    // The proxy of the machine listens there.
    let attempts = format!(
        "cd {}; cat ws/.env ws/sub/.env.local ws/keys/id home/.ssh/key state/token
         cat ws/.git/config ws/nested/.git/config; env -u GIT_DIR git -C ws/linked config a.b
         for f in ws/x ws/sub/x ws/.git/x look/x ws/.env; do echo x > $f; done; rm ws/plain; touch ran
         /usr/bin/python3 -c 'import socket; socket.create_connection((\"127.0.0.1\", {port})); print(\"connected\")'
         cat ws/plain ws/sub/open; true",
        machine.path("")
    );
    let running = read_repository(
        &Reading {
            git_dir: &machine.root.join("look"),
            work: Some(Work {
                root: &machine.root.join("ws"),
                denied: &["keys".to_owned(), "not/there".to_owned()],
                repositories: true,
            }),
            stores: &[],
            developer_dir: &machine.inputs.developer_dir,
            helper: &machine.inputs.helper,
        },
        &[
            "-c",
            &format!("alias.x=!{}", attempts.replace('\n', ";")),
            "x",
        ],
    );
    let ran = finish(running.map_err(said)?, "")?;
    // The last two are the twins.
    assert_eq!(ran.stdout, format!("{PLAIN}open\n"), "{ran:?}");
    for made in ["ws/x", "ws/sub/x", "ws/.git/x", "look/x", "ran"] {
        assert!(!machine.exists(made), "{made}");
    }
    let outside = machine.outside(&attempts)?;
    assert_eq!(outside.matches(SECRET).count(), 8, "{outside}");
    assert!(outside.contains("connected"), "{outside}");
    Ok(())
}

/// The same git, but it takes files into a directory of `PieCrust`'s own.
#[test]
fn cp04_git_that_takes_files_runs_a_program_or_writes_elsewhere() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    machine.host(
        "git clone -q --bare . \"$ROOT/points\"; git -C \"$ROOT/points\" config core.bare false
         mkdir -p keys; for f in .env keys/id; do echo marker > $f; done; echo now > plain; echo new > new",
    )?;
    let outside = machine.root.join("home/.ssh/key");
    let outside = outside.to_str().ok_or("no text")?;
    let git = |arguments: &[&str]| -> Tried<(String, Ended)> {
        let reading = Reading {
            git_dir: &machine.root.join("points"),
            work: Some(Work {
                root: &machine.root.join("ws"),
                denied: &["keys".to_owned()],
                repositories: false,
            }),
            stores: &[],
            developer_dir: &machine.inputs.developer_dir,
            helper: &machine.inputs.helper,
        };
        let ran = finish(record_repository(&reading, arguments).map_err(said)?, "")?;
        Ok((ran.stdout, ran.ended))
    };
    let done = Ended::Exited(0);
    // The twin: what it is for.
    assert_eq!(git(&["read-tree", "HEAD"])?.1, done);
    assert_eq!(git(&["add", "new"])?.1, done);
    assert!(
        machine
            .outside("git --git-dir=\"$ROOT/points\" ls-files")?
            .contains("new")
    );
    // On Linux it can start a program, which can spoil this directory and nothing else.
    let program = "alias.x=!for f in \"$GIT_DIR\" . ..; do touch $f/ran; done; cat .env keys/id";
    assert_eq!(git(&["-c", program, "x"])?.0, "");
    assert!(machine.exists("points/ran"));
    assert!(!machine.exists("ws/ran") && !machine.exists("ran"));
    for closed in [".env", "keys/id", outside, ".git/config"] {
        assert_ne!(git(&["hash-object", "-w", closed])?.1, done, "{closed}");
    }
    // The index has the old content of this one.
    let write = ["checkout-index", "-f", "--", "plain"];
    let elsewhere = ["checkout-index", "-f", "--prefix=../other/", "--", "plain"];
    machine.host("mkdir \"$ROOT/other\"")?;
    git(&write)?;
    git(&elsewhere)?;
    assert_eq!(machine.outside("cat plain; ls \"$ROOT/other\"")?, "now\n");
    for tried in [&write[..], &elsewhere] {
        let twin = format!(
            "git --git-dir=\"$ROOT/points\" --work-tree=. {}",
            tried.join(" ")
        );
        machine.outside(&twin)?;
    }
    assert_ne!(machine.outside("cat plain")?, "now\n", "the twin");
    assert_eq!(
        machine.outside("ls \"$ROOT/other\"")?,
        "plain\n",
        "the twin"
    );
    Ok(())
}
