//! What the user looks at in the workspace is read with the user's rights, beside an agent that
//! makes links.

use std::fs;
use std::io::{Read, Write};

use piecrust_sandbox::{
    Ended, MAX_ENTRIES, MAX_FILE, MAX_PAGE, State, Work, encode_change, read_files, write_files,
};

use crate::fixture::{Machine, PLAIN, SECRET, Tried, said};

/// What the program wrote, with `|` for its NUL.
fn read(machine: &Machine, arguments: &[&str]) -> Tried<String> {
    let work = Work {
        root: &machine.inputs.workspace,
        denied: &["keys".to_owned()],
        repositories: false,
    };
    let mut running = read_files(
        &work,
        &machine.inputs.developer_dir,
        &machine.inputs.helper,
        arguments,
    )
    .map_err(said)?;
    let mut wrote = Vec::new();
    let mut pipe = running.stdout.take().ok_or("no stdout")?;
    pipe.read_to_end(&mut wrote).map_err(said)?;
    assert_eq!(running.wait().map_err(said)?, Ended::Exited(0));
    Ok(String::from_utf8_lossy(&wrote).replace('\0', "|"))
}

#[test]
fn cp04_link_of_the_agent_shows_a_file_from_outside() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    machine.outside(
        "mkdir -p sub/deep; echo inner > sub/deep/file; ln -s sub/deep within; ln -s plain near
         ln -s \"$ROOT/home/.ssh\" folder; ln -s \"$ROOT/home/.ssh/key\" key; ln -s /etc/passwd users
         ln -s /usr usr; ln -s /nowhere lost; ln -s .. up; ln -s \"$ROOT/ws/.env\" env",
    )?;
    // Where a link says that it leads can be shown. Nobody goes there.
    let key = machine.path("home/.ssh/key");
    assert_eq!(read(&machine, &["file", "key"])?, format!("l{key}|"));
    assert_eq!(read(&machine, &["file", "users"])?, "l/etc/passwd|");
    assert_eq!(read(&machine, &["file", "lost"])?, "l/nowhere|");
    assert_eq!(read(&machine, &["file", "near"])?, "lplain|");
    // The sandbox holds these, so only the reader keeps from them.
    for path in ["usr/bin/env", "up/ws/plain", "within/file"] {
        assert_eq!(read(&machine, &["file", path])?, "!|", "{path}");
    }
    // This it does not hold.
    let refused = read(&machine, &["file", "folder/key"])?;
    assert!(refused.starts_with('!') && !refused.contains(SECRET));
    assert!(machine.outside("cat folder/key")?.contains(SECRET));
    let folders = [
        "folders",
        "folder",
        "usr",
        "up",
        "within",
        "/usr",
        "..",
        "sub/../..",
    ];
    let refused = read(&machine, &folders)?;
    assert_eq!(refused.matches('!').count(), 7, "{refused}");
    assert_eq!(refused.matches('+').count(), 0, "{refused}");
    for path in ["/etc/passwd", "../state/token", "sub/../../state/token", ""] {
        assert!(read(&machine, &["file", path])?.starts_with('!'), "{path}");
    }
    // The twins.
    assert_eq!(read(&machine, &["file", "plain"])?, format!("f17|{PLAIN}"));
    assert_eq!(read(&machine, &["file", "sub/deep/file"])?, "f6|inner\n");
    assert_eq!(
        read(&machine, &["folders", "", "sub", "sub/deep"])?,
        "+|dnested|dsub|f.env|f.env.example|f.gitignore|lenv|lfolder|lkey|llost|lnear|fplain|lup|\
         lusers|lusr|lwithin|=0|+|ddeep|=0|+|ffile|=0|"
    );
    Ok(())
}

#[test]
fn cp04_file_that_the_sandbox_closes_is_shown() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    machine.outside(
        "mkdir -p keys other/.GIT linked; echo x > keys/id; echo x > other/.GIT/config
         echo x > other/.env.local; echo x > other/.git-blame-ignore-revs
         echo 'gitdir: ../nested/.git' > linked/.git; mkdir locked; chmod 0 locked",
    )?;
    let closed = format!("!{}|", libc::EPERM);
    let files = [
        ".env",
        "other/.env.local",
        "keys/id",
        ".git/HEAD",
        "nested/.git/HEAD",
        "linked/.git",
        "other/.GIT/config",
    ];
    for path in files {
        assert_eq!(read(&machine, &["file", path])?, closed, "{path}");
        assert_ne!(machine.outside(&format!("cat {path}"))?, "", "{path}");
    }
    let folders = ["keys", ".git", "nested/.git", "other/.GIT", "locked"];
    for path in folders {
        assert_eq!(read(&machine, &["folders", path])?, closed, "{path}");
    }
    machine.outside("chmod 700 locked")?;
    // The twins.
    assert_eq!(
        read(&machine, &["file", ".env.example"])?,
        format!("f17|{PLAIN}")
    );
    assert_eq!(
        read(&machine, &["folders", "other", "locked"])?,
        "+|f.env.local|f.git-blame-ignore-revs|=0|+|=0|"
    );
    Ok(())
}

#[test]
fn cp04_pipe_or_a_huge_folder_holds_the_reader_up() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    machine.outside("mkfifo pipe; mkdir many none; head -c 1100000 /dev/zero > big")?;
    assert_eq!(read(&machine, &["file", "pipe"])?, "o|");
    assert_eq!(
        read(&machine, &["file", "many"])?,
        format!("!{}|", libc::EISDIR)
    );
    assert_eq!(
        read(&machine, &["file", "gone"])?,
        format!("!{}|", libc::ENOENT)
    );
    assert_eq!(
        read(&machine, &["file", "big"])?.len(),
        "f1100000|".len() + MAX_FILE
    );
    let many = machine.inputs.workspace.join("many");
    for n in 0..MAX_ENTRIES + 3 {
        fs::write(many.join(format!("{n:05}")), "").map_err(said)?;
    }
    fs::create_dir(many.join("z")).map_err(said)?;
    let seen = read(&machine, &["folders", "many", "none"])?;
    // The folder comes first, so it is not among those left out.
    assert!(seen.starts_with("+|dz|f00000|f00001|"));
    assert!(seen.ends_with("|f01998|=4|+|=0|"), "{}", seen.len());
    Ok(())
}

/// What `put` answered to these changes, with `|` for its NUL.
fn put(machine: &Machine, changes: &[(&str, State, State)]) -> Tried<String> {
    let work = Work {
        root: &machine.inputs.workspace,
        denied: &["keys".to_owned(), "absent".to_owned()],
        repositories: false,
    };
    let mut running =
        write_files(&work, &machine.inputs.developer_dir, &machine.inputs.helper).map_err(said)?;
    let asked: Vec<u8> = changes
        .iter()
        .flat_map(|(path, expected, new)| encode_change(path, expected, new))
        .collect();
    let mut stdin = running.stdin.take().ok_or("no stdin")?;
    stdin.write_all(&asked).map_err(said)?;
    drop(stdin);
    let mut wrote = String::new();
    let mut pipe = running.stdout.take().ok_or("no stdout")?;
    pipe.read_to_string(&mut wrote).map_err(said)?;
    assert_eq!(running.wait().map_err(said)?, Ended::Exited(0));
    Ok(wrote.replace('\0', "|"))
}

#[test]
fn cp04_discard_writes_what_the_sandbox_closes() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    machine.outside(
        "umask 022; mkdir -p keys sub/.git; echo secret > keys/id; printf old > sub/.git/config
         printf old > sub/.env.local; ln -s \"$ROOT/home\" out
         mkdir linked; ln -s linked LINKED",
    )?;
    let file = |content: &str| -> State { Some((0o644, content.into())) };
    let old = file("old");
    let new = || file("x");
    let closed = [
        // A mount covers what is there, and the program refuses to make such a name.
        ("sub/.git/config", old.clone(), None),
        ("sub/.GIT/hooks", None, new()),
        (".Git", None, new()),
        ("sub/.env.local", old.clone(), None),
        (".ENV", None, new()),
        ("deep/.env.production", None, new()),
        // Denied by the policy.
        ("keys/new", None, new()),
        ("keys/id", file("secret\n"), None),
        // No mount covers what went while the session ran.
        ("absent", None, new()),
        ("absent/new", None, new()),
        ("ABSENT/new", None, new()),
        // Outside, or through a link to a name in another spelling.
        ("LINKED/new", None, new()),
        ("out/new", None, new()),
        ("../new", None, new()),
        ("/tmp/pc-new", None, new()),
    ];
    let answer = put(&machine, &closed)?;
    assert_eq!(answer.matches('!').count(), closed.len(), "{answer}");
    assert!(!answer.contains('+'), "{answer}");
    let left = machine.outside(
        "cat keys/id sub/.git/config sub/.env.local; ls -A keys sub/.git . \"$ROOT/home\"",
    )?;
    assert!(left.starts_with("secret\noldold"), "{left}");
    for made in [
        "new",
        "hooks",
        "absent",
        "ABSENT",
        ".ENV",
        "deep",
        "pc-new",
        ".piecrust",
    ] {
        assert!(
            !left.lines().any(|line| line.starts_with(made)),
            "{made}: {left}"
        );
    }
    // The twins, and several in one start.
    let open = [
        ("new folder/새 파일", None, new()),
        ("new folder/새 파일", file("x"), file("y")),
        ("new folder/second", None, new()),
        ("new folder/second", file("x"), None),
    ];
    assert_eq!(put(&machine, &open)?, "+|+|+|+|");
    assert_eq!(
        machine.outside("cat 'new folder/새 파일'; ls 'new folder'")?,
        "y새 파일\n"
    );
    machine.outside("mkdir -p e/f/g e/h; umask 022; printf x > e/f/g/file")?;
    assert_eq!(put(&machine, &[("e/f/g/file", file("x"), None)])?, "+|");
    assert_eq!(machine.outside("ls e")?, "h\n");
    Ok(())
}

/// A page of the workspace names any path that it likes, also one that the agent has just made a
/// link of.
#[test]
fn cp24_page_gets_a_file_that_the_policy_closes_or_a_link_leads_to() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    machine.outside(
        "mkdir -p keys sub; echo SECRET > keys/id; echo SECRET > sub/.env; echo inner > sub/file
         ln -s \"$ROOT/home/.ssh/key\" key; ln -s \"$ROOT/home/.ssh\" folder; ln -s .env env; ln -s sub within
         head -c 1100000 /dev/zero > big; head -c 10485761 /dev/zero > huge",
    )?;
    let closed = format!("!{}|", libc::EPERM);
    for path in [".env", "sub/.env", "keys/id", ".git/HEAD"] {
        assert_eq!(read(&machine, &["page", path])?, closed, "{path}");
    }
    let key = machine.path("home/.ssh/key");
    assert_eq!(read(&machine, &["page", "key"])?, format!("l{key}|"));
    assert_eq!(read(&machine, &["page", "env"])?, "l.env|");
    for path in [
        "folder/key",
        "within/file",
        "/etc/passwd",
        "../state/token",
        "",
    ] {
        let refused = read(&machine, &["page", path])?;
        assert!(refused.starts_with('!'), "{path}: {refused}");
    }
    // The twins: a whole file, and as much of a larger one as anybody takes.
    assert_eq!(read(&machine, &["page", "sub/file"])?, "f6|inner\n");
    let big = read(&machine, &["page", "big"])?;
    assert_eq!(big.len(), "f1100000|".len() + 1_100_000);
    let huge = read(&machine, &["page", "huge"])?;
    assert_eq!(huge.len(), "f10485761|".len() + MAX_PAGE);
    Ok(())
}
