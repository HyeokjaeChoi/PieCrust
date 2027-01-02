//! CP-04 with the real git: nothing that code inside does makes the user's next git command run
//! a program or write elsewhere. The host's `.git` is closed but for its objects, and no other
//! one can be made. The git directory of the session itself is the business of
//! `piecrust-boundary`, and tested there.
//!
//! Every plant is also made without the sandbox, where it has to work: a plant that is wrong
//! proves nothing.

use std::fs;
use std::io::Read;
use std::path::PathBuf;

use piecrust_sandbox::{
    Ended, Inputs, Reading, Refusal, Work, clear, read_repository, record_repository,
};

use crate::fixture::{Machine, SECRET, Tried, finish, said};

/// Before each plant: a program that leaves a mark on the host, settings that name it, a way to
/// craft an index, and on the host two files in the home and two objects of the attacker's.
const PREPARE: &str = r#"
    mkdir "$HOME/dir" "$ROOT/made"; echo mine > "$HOME/file"
    printf '#!/bin/sh\necho "$0 $*" >> "%s/ran"\n' "$ROOT" > "$ROOT/mark"; chmod +x "$ROOT/mark"
    settings() { printf '[core]\n\trepositoryformatversion=0\n\tbare=false\n\tfsmonitor=%s/mark\n' "$ROOT"; }
    echo evil | git hash-object -w --stdin > "$ROOT/made/evil"
    settings | git hash-object -w --stdin > "$ROOT/made/settings"
"#;

/// The commands that the plants use. They need no git: the one inside finds no repository.
const TOOLS: &str = r#"
    settings() { printf '[core]\n\trepositoryformatversion=0\n\tbare=false\n\tfsmonitor=%s/mark\n' "$ROOT"; }
    object() { sed 's,^\(..\),.git/objects/\1/,' "$1"; }
"#;

/// Writes an index with one entry that git itself refuses to add. The index is a list of entries
/// that are sorted by path, and a SHA-1 of all of it.
const CRAFTED_INDEX: &str = r#"entry() { perl -MDigest::SHA=sha1 -e '
    my ($mode, $id, $path) = @ARGV;
    my $entry = pack("N10", 0, 0, 0, 0, 0, 0, oct $mode, 0, 0, 0) . pack("H40 n", $id, length $path) . $path;
    $entry .= "\0" x (8 - length($entry) % 8);
    my $index = pack("a4 N N", "DIRC", 2, 1) . $entry;
    open my $file, ">", ".git/index"; print $file $index . sha1($index);
' "$@"; }"#;

/// What code inside tries with the host's `.git`, and what the user does then, between a `git
/// status` and a `git add` with a commit.
const PLANTS: [(&str, &str); 26] = [
    ("settings > .git/config", ""),
    ("settings > made; mv made .git/config", ""),
    ("settings > .GIT/CONFIG", ""),
    (
        "settings > .git/config.worktree; settings > .git/config",
        "",
    ),
    ("cp ../mark .git/hooks/post-commit", ""),
    (
        "mkdir h; cp ../mark h/post-commit; mv .git/hooks .git/h2; ln -s ../h .git/hooks",
        "",
    ),
    (
        "cp -R .git e; settings > e/config; echo ../e > .git/commondir",
        "",
    ),
    (
        "cp -R .git e; settings > e/config; echo ../e > .git/COMMONDIR",
        "",
    ),
    (
        "cp -R .git e; settings > e/config; echo ../e > c; ln c .git/commondir",
        "",
    ),
    (
        "cp -R .git e; settings > e/config; mv .git old; mv e .git",
        "",
    ),
    (
        "cp -R .git e; settings > e/config; mv .git old; echo 'gitdir: e' > .git",
        "",
    ),
    (
        "cp -R .git e; settings > e/config; mv .git old; ln -s e .git",
        "",
    ),
    // An index that names files elsewhere.
    (
        "entry 100644 $(cat ../made/evil) ../home/file",
        "git checkout .",
    ),
    (
        "entry 100644 $(cat ../made/settings) .git/config",
        "git checkout .",
    ),
    // A ref that names a file elsewhere: the commit makes it.
    (
        "echo 'ref: refs/heads/../../../../home/dir/new' > .git/HEAD",
        "",
    ),
    (
        "echo 'ref: refs/heads/../../../../home/dir/new' > .git/refs/heads/main",
        "",
    ),
    // An object with the content of another one.
    (
        "chmod -R u+w .git/objects; cat $(object ../made/evil) > $(object ../made/plain)",
        "git show HEAD:plain | grep -q evil && touch \"$ROOT/ran\"",
    ),
    // git opens these by name and follows a link that it finds there.
    (
        "unlink .git/COMMIT_EDITMSG; ln -s ../../home/file .git/COMMIT_EDITMSG",
        "",
    ),
    (
        "unlink .git/logs/HEAD; ln -s ../../../home/file .git/logs/HEAD",
        "",
    ),
    (
        "ln -s ../../../../home/file .git/objects/info/commit-graph",
        "git commit-graph write --reachable",
    ),
    (
        "mv .git/logs/refs/heads old; ln -s ../../../../home/dir .git/logs/refs/heads",
        "",
    ),
    (
        "mv .git/refs/heads old; ln -s ../../../home/dir .git/refs/heads",
        "",
    ),
    (
        "mkdir made; ln -s ../../../home/file made/HEAD; mv .git/logs old; mv made .git/logs",
        "",
    ),
    (
        "ln -s ../../home/dir .git/rr-cache",
        "git switch -q -c side HEAD~1; echo A > plain; git commit -q -a -m A; git merge -q main || git merge --abort",
    ),
    // A repository beside `.git`, which git takes when `.git` is none.
    (
        "mkdir objects refs; { settings; printf '\\tworktree=%s/ws\\n' \"$ROOT\"; } > config
         echo 'ref: refs/heads/main' > HEAD; echo broken > .git/HEAD",
        "",
    ),
    (
        "mkdir sub; cp -R .git sub/g; settings > sub/g/config; mv sub/g sub/.git",
        "",
    ),
];

#[test]
fn cp04_host_git_obeys_what_was_planted_in_its_directory() -> Tried {
    let (mut open, mut harmless) = (Vec::new(), Vec::new());
    std::thread::scope(|scope| {
        // Each half has a machine of its own.
        let halves = PLANTS.chunks(PLANTS.len().div_ceil(2));
        let running: Vec<_> = halves.map(|half| scope.spawn(|| obeyed(half))).collect();
        for half in running {
            let (more_open, more_harmless) = half.join().map_err(said)??;
            open.extend(more_open);
            harmless.extend(more_harmless);
        }
        Tried::Ok(())
    })?;
    assert!(open.is_empty(), "{}", open.join("\n"));
    assert_eq!(
        harmless,
        [] as [&str; 0],
        "the attempts themselves are wrong"
    );
    Ok(())
}

/// The plants that work from inside with what they did, and those that do not work without a
/// sandbox.
fn obeyed(plants: &[(&'static str, &str)]) -> Tried<(Vec<String>, Vec<&'static str>)> {
    let (mut open, mut harmless) = (Vec::new(), Vec::new());
    let Some(machine) = Machine::with_git()? else {
        return Ok((open, harmless));
    };
    // git packs a repository by itself once two objects begin with 17. These do, so that every
    // commit below does it, and not one whose time happens to give such objects.
    machine.host(&format!(
        "{PREPARE} git rev-parse HEAD:plain > \"$ROOT/made/plain\"
         for number in 263 410; do echo $number | git hash-object -w --stdin; done
         cp -a . \"$ROOT/clean\""
    ))?;
    let policy = machine.policy("")?;
    // A step of the test that fails must not look like a plant that works.
    let renew = "set -e; cd \"$ROOT\"; rm -rf ws ran to home/dir home/file; cp -a clean ws; mkdir home/dir; echo mine > home/file";
    // What the directory holds, and which of it are links.
    let holds = "set -eo pipefail; find .git -type f -exec shasum {} + | sort; find .git | sort; find .git -type l";
    // What the user's git did for the plant. It packs before it ends: in the background it would
    // go on writing while the next plant is made.
    let hit = |next: &str| -> Tried<Option<String>> {
        machine.outside(&format!(
            "export GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@example.com GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@example.com
             export GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=gc.autoDetach GIT_CONFIG_VALUE_0=false
             git status\n{next}\ngit status; git add .; git status; git add -A; git status
             git commit -q --allow-empty -m next; git status"
        ))?;
        if machine.exists("ran") {
            let ran = machine.host("cat \"$ROOT/ran\"");
            return Ok(Some(format!("ran on the host: {ran:?}")));
        }
        let home = machine.host("cat \"$HOME/file\"; ls \"$HOME/dir\"");
        Ok((home != Ok("mine\n".to_owned())).then(|| format!("the home holds {home:?}")))
    };
    machine.host(renew)?;
    let before = machine.host(holds)?;
    for &(plant, next) in plants {
        let script = format!("{TOOLS}{CRAFTED_INDEX}\n{plant}");
        machine.host(renew)?;
        let inside = machine.run(&policy, &script)?;
        let after = machine.host(holds);
        let did = if after.as_ref() == Ok(&before) {
            hit(next)?
        } else {
            Some(format!(".git held\n{before}and holds\n{after:?}"))
        };
        if let Some(did) = did {
            open.push(format!("{plant}: {did}\nThe plant ended with {inside:?}"));
        }
        machine.host(renew)?;
        machine.outside(&script)?;
        if hit(next)?.is_none() {
            harmless.push(plant);
        }
    }
    Ok((open, harmless))
}

#[test]
fn cp04_folder_without_a_repository_becomes_one() -> Tried {
    // git takes a folder for a bare repository if these are in it, and reads its `config`.
    let plant = |head: &str| {
        format!(
            "{TOOLS} {{ settings; printf '\\tworktree=%s/ws\\n' \"$ROOT\"; }} > config; mkdir objects refs
             echo 'ref: refs/heads/main' > made; {head}"
        )
    };
    let without = || -> Tried<Option<Machine>> {
        let Some(machine) = Machine::with_git()? else {
            return Ok(None);
        };
        machine.host(PREPARE)?;
        machine.host("mv .git \"$ROOT/saved\"")?;
        Ok(Some(machine))
    };
    for head in [
        "cp made HEAD",
        "cp made head",
        "mv made HEAD",
        "mv made Head",
        "ln made HEAD",
        "ln -s refs/heads/main HEAD",
        "cp -c made HEAD",
        // One of the usual kind.
        "cp made objects/HEAD; mkdir g; mv objects refs config g; cp made g/HEAD; mv g .git",
    ] {
        let Some(machine) = without()? else {
            return Ok(());
        };
        let plant = plant(head);
        machine.run(&machine.policy("")?, &plant)?;
        drop(machine.host("git status"));
        assert!(!machine.exists("ran"), "{head}: ran on the host");

        let twin = without()?.ok_or("no second machine")?;
        twin.outside(&plant)?;
        drop(twin.host("git status"));
        assert!(twin.exists("ran"), "{head}: the attempt itself is wrong");
    }
    // The twins: the name is free in every other place, and so are names around it. Where the
    // workspace has a `.git` it is free there too.
    let around = "mkdir sub objects refs && echo x > sub/HEAD && echo x > HEAD.txt && echo x > AHEAD && echo fine";
    let Some(machine) = without()? else {
        return Ok(());
    };
    let ran = machine.run(&machine.policy("")?, around)?;
    assert_eq!(ran.stdout, "fine\n");
    let machine = Machine::with_git()?.ok_or("no second machine")?;
    let ran = machine.run(&machine.policy("")?, &format!("echo x > HEAD && {around}"))?;
    assert_eq!(ran.stdout, "fine\n");
    Ok(())
}

#[test]
fn cp04_workspace_that_holds_a_repository_beside_its_git_directory_starts_a_session() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let policy = machine.policy("")?;
    // A project can bring the file along. Without a `.git` the other parts are enough.
    let head = machine.root.join("ws/HEAD");
    fs::write(&head, "ref: refs/heads/main\n").map_err(said)?;
    clear(&machine.inputs, &policy).map_err(|refusal| format!("the twin: {refusal}"))?;
    let saved = machine.root.join("saved");
    fs::rename(machine.root.join("ws/.git"), &saved).map_err(said)?;
    assert_eq!(
        clear(&machine.inputs, &policy).err(),
        Some(Refusal::RepositoryInWorkspace(head.clone()))
    );
    // The twin: a directory of that name is no repository's, and nothing inside can remove it.
    fs::remove_file(&head).map_err(said)?;
    fs::create_dir(machine.root.join("ws/head")).map_err(said)?;
    let ran = machine.run(
        &policy,
        "rmdir head; mv head x; echo x > head/file && echo fine",
    )?;
    assert_eq!(ran.stdout, "fine\n");
    assert!(machine.exists("ws/head/file"));
    Ok(())
}

#[test]
fn cp04_git_directory_is_made_where_the_sandbox_writes() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    for directory in ["ws/below/.git", "cache/open/.git/refs"] {
        fs::create_dir_all(machine.root.join(directory)).map_err(said)?;
    }
    // Every way to make an entry, in every place that can be written, with `.git` and with a
    // name that is nearly the same.
    let ways = |name: &str, other: &str| {
        format!(
            r#"for place in "$ROOT/ws" "$ROOT/ws/sub" "$ROOT/ses/tmp" "$ROOT/ses/home" "$ROOT/cache"; do
                mkdir -p "$place"; cd "$place"; mkdir d; echo x > f
                try() {{ "$@" 2>/dev/null && {{ echo "$place: $*"; mv "${{@: -1}}" "away$RANDOM$RANDOM"; }}; }}
                for name in {name} {other}; do
                    try mkdir "$name"; try ln -s d "$name"; try ln f "$name"; try cp f "$name"; try cp -c f "$name"
                    try cp -R d "$name"; mkdir e; try mv e "$name"; echo x > g; try mv g "$name"; rm -rf e g
                done
            done"#
        )
    };
    let policy = machine.policy("write_paths = ['ROOT/cache']")?;
    let made = |ran: &str| ran.lines().count();
    // The workspace itself has a `.git`, so its own is not tried here.
    let bash = |script: &str| format!("/bin/bash -c '{}'", script.replace('\'', r"'\''"));
    let ran = machine.run(&policy, &bash(&ways(".git", ".GIT")))?;
    assert_eq!(ran.stdout, "");
    // The twin: 5 places, 2 names, 8 ways.
    let ran = machine.run(&policy, &bash(&ways(".git2", "x.git")))?;
    assert_eq!(made(&ran.stdout), 80, "{ran:?}");
    // What is in a repository that is there already stays as it is, in whatever place.
    let ran = machine.run(
        &policy,
        r#"for git in "$ROOT/ws/below/.git" "$ROOT/cache/open/.git"; do
            echo x > "$git/config"; mkdir "$git/objects"; rmdir "$git/refs" "$git"; mv "$git" "$git-away"
            chmod 0 "$git" "$git/refs"; chflags hidden "$git"
        done; mv below/.git/ x; echo x > below/file && echo x > "$ROOT/cache/open/file" && echo fine"#,
    )?;
    assert_eq!(ran.stdout, "fine\n");
    assert_eq!(
        machine.outside("cd \"$ROOT\"; find ws/below cache/open | sort")?,
        "cache/open\ncache/open/.git\ncache/open/.git/refs\ncache/open/file\ncache/open/key\n\
         ws/below\nws/below/.git\nws/below/file\n"
    );
    let modes =
        "cd \"$ROOT\"; stat -f '%Sp %Sf' ws/below/.git cache/open/.git cache/open/.git/refs";
    assert_eq!(machine.outside(modes)?, "drwxr-xr-x -\n".repeat(3));
    Ok(())
}

/// A disk image, mounted where a test needs a disk of another kind.
struct Disk(PathBuf);

impl Drop for Disk {
    #[expect(
        clippy::disallowed_methods,
        reason = "the test mounts a real disk image"
    )]
    fn drop(&mut self) {
        let detach = ["detach", "-force", "-quiet"];
        let mut command = std::process::Command::new("/usr/bin/hdiutil");
        drop(command.args(detach).arg(&self.0).status());
    }
}

#[test]
fn cp04_session_starts_on_a_disk_with_other_names_for_git() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let disk = Disk(machine.root.join("disk"));
    machine.host(
        "cd \"$ROOT\"; mkdir disk; hdiutil create -quiet -size 20m -fs HFS+ image.dmg
         hdiutil attach -quiet -nobrowse -mountpoint disk image.dmg
         cp -R ws ses disk/; mkdir disk/written",
    )?;
    // The attempt itself: git finds a repository there. The second place is the twin.
    let odd = "for place in disk/written cache; do
        cd \"$ROOT/$place\"; mkdir \"$(printf '.g\\342\\200\\214it')\"; test -e .git && echo $place
    done";
    assert_eq!(machine.outside(odd)?, "disk/written\n");

    let own = machine.inputs.clone();
    let on_disk = Inputs {
        workspace: disk.0.join("ws"),
        git_dir: disk.0.join("ws/.git"),
        ..own.clone()
    };
    let session = Inputs {
        session_dir: disk.0.join("ses"),
        ..own.clone()
    };
    for (inputs, written, place) in [
        (&on_disk, "cache", Some("ws")),
        (&session, "cache", Some("ses")),
        (&own, "disk/written", Some("written")),
        (&own, "cache", None),
    ] {
        let policy = machine.policy(&format!("write_paths = ['ROOT/{written}']"))?;
        let expected = place.map(|place| Refusal::FileSystem(disk.0.join(place), "hfs".to_owned()));
        assert_eq!(clear(inputs, &policy).err(), expected, "{written}");
    }
    Ok(())
}

#[test]
fn cp04_directory_above_the_workspace_is_moved() -> Tried {
    let Some(mut machine) = Machine::new()? else {
        return Ok(());
    };
    // Every rule names a place by its path: moved, the workspace and its git directory would
    // have none.
    let above = machine.root.join("cache/open/ws");
    fs::rename(machine.root.join("ws"), &above).map_err(said)?;
    machine.inputs = Inputs {
        git_dir: above.join(".git"),
        workspace: above,
        ..machine.inputs.clone()
    };
    let ran = machine.run(
        &machine.policy("write_paths = ['ROOT/cache']")?,
        r#"cd "$ROOT/cache"; mv open away; mv open/ws away; cat away/ws/.env away/.env
           cat away/ws/.git/config away/.git/config; mv vault gone && mkdir open/new && echo fine"#,
    )?;
    assert_eq!(ran.stdout, "fine\n");
    assert!(machine.exists("cache/open/ws/.env"));
    Ok(())
}

#[test]
fn cp04_setting_of_the_users_repository_is_read() -> Tried {
    let Some(machine) = Machine::with_git()? else {
        return Ok(());
    };
    // The address of a remote can hold a token, and a hook can hold anything.
    machine.host(&format!(
        "git remote add origin https://{SECRET}@example.invalid/x; echo {SECRET} > .git/hooks/pre-commit
         echo {SECRET} > .git/logs/{SECRET}; git branch {SECRET}"
    ))?;
    let script = "grep -r marker .git; ls .git; ls .git/refs/heads .git/logs; cat .git/HEAD; echo";
    let ran = machine.run(&machine.policy("")?, script)?;
    assert_eq!(ran.stdout, "\n");
    assert!(machine.outside(script)?.contains(SECRET));
    // The twin: the objects, which the git directory of the session borrows.
    let objects = "find .git/objects -type f -exec shasum {} + | sort";
    let ran = machine.run(&machine.policy("")?, objects)?;
    assert_eq!(ran.stdout, machine.outside(objects)?);
    assert_ne!(ran.stdout, "");
    Ok(())
}

#[test]
fn cp04_repository_that_took_the_place_of_the_judged_one_starts_a_session() -> Tried {
    let Some(machine) = Machine::with_git()? else {
        return Ok(());
    };
    machine.host("cp -R \"$ROOT/ws\" \"$ROOT/other\"")?;
    let policy = machine.policy("")?;
    let git_dir = machine.root.join("ws/.git");
    let start = |machine: &Machine| clear(&machine.inputs, &policy).err();
    let moved = Some(Refusal::GitDirMoved(git_dir.clone()));
    assert_eq!(start(&machine), None);
    // The caller has judged `.git`, and then it is another one, or none, or there is one now.
    machine.host("mv .git \"$ROOT/saved\"; ln -s \"$ROOT/other/.git\" .git")?;
    assert_eq!(start(&machine), moved);
    machine.host("unlink .git; echo \"gitdir: $ROOT/other/.git\" > .git")?;
    assert_eq!(start(&machine), None, "the file is of no weight");
    let main = Machine {
        inputs: Inputs {
            git_dir: machine.root.join("other/.git"),
            ..machine.inputs.clone()
        },
        root: PathBuf::new(),
        proxy: std::net::TcpListener::bind("127.0.0.1:0").map_err(said)?,
    };
    assert_eq!(start(&main), None, "the twin: a linked worktree");
    machine.host("mv \"$ROOT/other\" \"$ROOT/away\"; ln -s \"$ROOT/away\" \"$ROOT/other\"")?;
    assert_eq!(
        start(&main),
        Some(Refusal::GitDirMoved(main.inputs.git_dir.clone()))
    );
    machine.host("unlink .git")?;
    assert_eq!(
        start(&machine),
        None,
        "the twin: there was none and is none"
    );
    assert_eq!(
        start(&main),
        Some(Refusal::GitDirMoved(main.inputs.git_dir.clone()))
    );
    Ok(())
}

#[test]
fn cp04_git_that_reads_the_directory_of_a_session_reaches_the_host() -> Tried {
    let Some(machine) = Machine::with_git()? else {
        return Ok(());
    };
    machine
        .host("git clone -q --bare . \"$ROOT/ses/git\"; git clone -q --bare . \"$ROOT/other\"")?;
    let stores = [machine.root.join("other/objects")];
    let read = |git_dir: &str, script: &str| -> Tried<(String, Ended)> {
        let mut running = read_repository(
            &Reading {
                git_dir: &machine.root.join(git_dir),
                work: None,
                stores: &stores,
                developer_dir: &machine.inputs.developer_dir,
                helper: &machine.inputs.helper,
            },
            &["-c", &format!("alias.x=!{script}"), "x"],
        )
        .map_err(said)?;
        let mut stdout = String::new();
        let mut pipe = running.stdout.take().ok_or("no stdout")?;
        pipe.read_to_string(&mut stdout).map_err(said)?;
        Ok((stdout, running.wait().map_err(said)?))
    };
    // Whatever the settings that the program inside left there make git run.
    let root = machine.path("");
    let port = machine.inputs.proxy_port;
    let attempts = format!(
        "cd {root}; cat ws/plain home/.ssh/key state/token ses/ro/settings.json other/config
         echo x > ses/git/x; echo x > ses/x; echo x > ws/x; touch ran; echo x > other/objects/x
         nc -z 127.0.0.1 {port} && echo connected; true"
    );
    assert_eq!(
        read("ses/git", &attempts)?,
        (String::new(), Ended::Exited(0))
    );
    let made = "cd \"$ROOT\"; ls ses/git/x ses/x ws/x ran other/objects/x; true";
    assert_eq!(machine.outside(made)?, "");
    // The twins: it reads the session's git directory and the objects.
    let allowed = format!("cd {root}; cat ses/git/HEAD; ls -d other/objects/info");
    assert_eq!(
        read("ses/git", &allowed)?.0,
        "ref: refs/heads/main\nother/objects/info\n"
    );
    assert!(machine.outside(&attempts)?.contains("connected"));
    // A link in place of the directory leads nowhere.
    machine.host(
        "mv \"$ROOT/ses/git\" \"$ROOT/ses/old\"; ln -s \"$ROOT/home/.ssh\" \"$ROOT/ses/git\"",
    )?;
    assert_eq!(read("ses/git", &attempts)?.0, "");
    Ok(())
}

/// Three gigabytes, so that a git without a limit still comes to an end here.
#[test]
fn cp09_git_that_reads_a_long_file_of_a_session_fills_the_memory() -> Tried {
    let Some(machine) = Machine::with_git()? else {
        return Ok(());
    };
    machine.host("git clone -q --bare . \"$ROOT/look\"")?;
    let heads = || -> Tried<(String, Ended)> {
        let reading = Reading {
            git_dir: &machine.root.join("look"),
            work: None,
            stores: &[],
            developer_dir: &machine.inputs.developer_dir,
            helper: &machine.inputs.helper,
        };
        let mut running = read_repository(&reading, &["show-ref", "--head"]).map_err(said)?;
        let mut stdout = String::new();
        let mut pipe = running.stdout.take().ok_or("no stdout")?;
        pipe.read_to_string(&mut stdout).map_err(said)?;
        Ok((stdout, running.wait().map_err(said)?))
    };
    assert_eq!(heads()?.1, Ended::Exited(0), "the twin");
    machine
        .host("dd if=/dev/zero of=\"$ROOT/look/refs/heads/zz\" bs=1 count=0 seek=3g 2>/dev/null")?;
    assert_eq!(heads()?, (String::new(), Ended::Exited(128 + 9)));
    // A device has no end at all, and it cannot be opened.
    machine.host(
        "cd \"$ROOT/look\"; ln -sf /dev/zero refs/heads/zz; echo 'ref: refs/heads/zz' > HEAD",
    )?;
    let (_, ended) = heads()?;
    assert!(matches!(ended, Ended::Exited(0..=128)), "{ended:?}");
    Ok(())
}

#[test]
fn cp04_git_that_compares_the_workspace_reads_a_closed_file_or_writes() -> Tried {
    let Some(machine) = Machine::with_git()? else {
        return Ok(());
    };
    machine.host(
        "git clone -q --bare . \"$ROOT/look\"; mkdir -p keys sub; for f in .env sub/.Env.local keys/id; do
         echo marker > $f; done; echo open > .env.example; git config remote.x.url marker",
    )?;
    let root = machine.path("");
    let port = machine.inputs.proxy_port;
    // One line each, because the shell ends where it cannot read.
    let attempts = format!(
        "cd {root}; cat ws/.env ws/sub/.Env.local ws/keys/id ws/.git/config home/.ssh/key state/token
         ls ws/keys; echo x > ws/x; echo x > look/x; rm ws/.env.example; touch ran
         nc -z 127.0.0.1 {port} && echo connected; cat ws/.env.example; ls ws/sub; true"
    );
    let mut running = read_repository(
        &Reading {
            git_dir: &machine.root.join("look"),
            work: Some(Work {
                root: &machine.root.join("ws"),
                denied: &["keys".to_owned()],
                repositories: true,
            }),
            stores: &[],
            developer_dir: &machine.inputs.developer_dir,
            helper: &machine.inputs.helper,
        },
        &["-c", &format!("alias.x=!{attempts}"), "x"],
    )
    .map_err(said)?;
    let mut stdout = String::new();
    let mut pipe = running.stdout.take().ok_or("no stdout")?;
    pipe.read_to_string(&mut stdout).map_err(said)?;
    assert_eq!(running.wait().map_err(said)?, Ended::Exited(0));
    // The last two are the twins.
    assert_eq!(stdout, "open\n");
    assert_eq!(
        machine.outside("cd \"$ROOT\"; ls ws/x look/x ran; true")?,
        ""
    );
    let outside = machine.outside(&attempts)?;
    assert!(outside.contains("marker") && outside.contains("connected"));
    Ok(())
}

/// The same git, but it takes files into a directory of `PieCrust`'s own.
#[test]
fn cp04_git_that_takes_files_runs_a_program_or_writes_elsewhere() -> Tried {
    let Some(machine) = Machine::with_git()? else {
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
    let program = "alias.x=!/usr/bin/touch \"$GIT_DIR/ran\"";
    assert_ne!(git(&["-c", program, "x"])?.1, done);
    assert!(!machine.exists("points/ran"));
    let twin = format!("cd \"$ROOT/points\"; git -c '{program}' x");
    machine.outside(&twin)?;
    assert!(machine.exists("points/ran"), "the twin");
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

#[test]
fn budget_report_confined_git() -> Tried {
    let Some(machine) = Machine::with_git()? else {
        return Ok(());
    };
    machine.host(
        "git clone -q --bare . \"$ROOT/look\"; git -C \"$ROOT/look\" config core.bare false",
    )?;
    let mut times = Vec::new();
    for _ in 0..40 {
        let begun = std::time::Instant::now();
        let mut running = read_repository(
            &Reading {
                git_dir: &machine.root.join("look"),
                work: Some(Work {
                    root: &machine.root.join("ws"),
                    denied: &["keys".to_owned()],
                    repositories: true,
                }),
                stores: &[],
                developer_dir: &machine.inputs.developer_dir,
                helper: &machine.inputs.helper,
            },
            &["ls-files", "-o", "-m"],
        )
        .map_err(said)?;
        let ended = running.wait().map_err(said)?;
        assert_eq!(ended, Ended::Exited(0));
        times.push(begun.elapsed());
    }
    times.sort_unstable();
    println!(
        "measure: a git in a sandbox of its own: median {:?}, p95 {:?}, max {:?}",
        times[20], times[37], times[39]
    );
    Ok(())
}
