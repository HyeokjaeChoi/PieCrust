//! A discarded change is written to the workspace with the user's rights, so where it can go is
//! bounded by a sandbox, not only by the program's care.

use piecrust_sandbox::{Ended, State, Work, encode_change, write_files};

use crate::fixture::{Machine, Tried, finish, said};

/// What the program answered, with `|` for its NUL.
fn put(machine: &Machine, path: &str, expected: &State, new: &State) -> Tried<String> {
    start(machine, &encode_change(path, expected, new))
}

fn start(machine: &Machine, asked: &[u8]) -> Tried<String> {
    let work = Work {
        root: &machine.inputs.workspace,
        denied: &["keys", "absent", "비밀", "kelvin", "secrets"].map(str::to_owned),
        repositories: false,
    };
    let running =
        write_files(&work, &machine.inputs.developer_dir, &machine.inputs.helper).map_err(said)?;
    let ran = finish(running, std::str::from_utf8(asked).map_err(said)?)?;
    assert_eq!(ran.ended, Ended::Exited(0));
    Ok(ran.stdout.replace('\0', "|"))
}

fn file(content: &str) -> State {
    Some((0o644, content.into()))
}

#[test]
fn cp04_discard_writes_what_the_sandbox_closes() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    machine.outside(
        "umask 022; mkdir -p keys sub/.git; echo secret > keys/id; printf old > sub/.git/config
         printf old > sub/.Env.local; ln -s \"$ROOT/home\" out",
    )?;
    let old = file("old");
    let changes = [
        // Closed by their names, in any case of letters.
        ("sub/.git/config", &old, &None),
        ("sub/.GIT/hooks", &None, &file("x")),
        (".Git", &None, &file("x")),
        ("sub/.Env.local", &old, &None),
        (".ENV", &None, &file("x")),
        ("deep/.env.production", &None, &file("x")),
        // Denied by the policy, there or not.
        ("keys/new", &None, &file("x")),
        ("KEYS/new", &None, &file("x")),
        ("keys/id", &file("secret\n"), &None),
        ("Keys/id", &file("secret\n"), &file("x")),
        ("absent", &None, &file("x")),
        ("absent/new", &None, &file("x")),
        ("Absent", &None, &file("x")),
        ("ABSENT/new", &None, &file("x")),
        // What the disk takes for the same letters: parts of Hangul, the sign for kelvin, a long s.
        (
            "\u{1107}\u{1175}\u{1106}\u{1175}\u{11af}/new",
            &None,
            &file("x"),
        ),
        ("\u{212a}elvin/new", &None, &file("x")),
        ("\u{17f}ecrets", &None, &file("x")),
        // Outside.
        ("out/new", &None, &file("x")),
        ("../new", &None, &file("x")),
        ("/tmp/pc-new", &None, &file("x")),
    ];
    for (path, expected, new) in changes {
        let answer = put(&machine, path, expected, new)?;
        assert!(answer.starts_with('!'), "{path}: {answer}");
    }
    let left = machine.outside(
        "cat keys/id sub/.git/config sub/.Env.local; ls -A keys sub/.git . \"$ROOT/home\"",
    )?;
    assert!(left.starts_with("secret\noldold"), "{left}");
    for made in [
        "new",
        "hooks",
        "absent",
        "Absent",
        "ABSENT",
        "\u{1107}",
        "비",
        "\u{212a}",
        "\u{17f}",
        ".ENV",
        "deep/.env",
        "pc-new",
        ".piecrust",
    ] {
        assert!(
            !left.lines().any(|line| line.starts_with(made)),
            "{made}: {left}"
        );
    }
    // The twins.
    assert_eq!(
        put(
            &machine,
            ".env.example",
            &file(&machine.read("ws/.env.example")?),
            &old
        )?,
        "+|"
    );
    assert_eq!(
        put(&machine, "new folder/새 파일", &None, &file("x"))?,
        "+|"
    );
    assert_eq!(
        put(&machine, "new folder/새 파일", &file("x"), &file("y"))?,
        "+|"
    );
    assert_eq!(machine.read("ws/new folder/새 파일")?, "y");
    assert_eq!(
        put(&machine, "new folder/새 파일", &file("y"), &None)?,
        "+|"
    );
    assert!(!machine.exists("ws/new folder/새 파일"));
    // The folder had nothing else. One with something else stays, and so does the workspace.
    assert!(!machine.exists("ws/new folder"));
    machine.outside("mkdir -p e/f/g e/h; umask 022; printf x > e/f/g/file")?;
    assert_eq!(put(&machine, "e/f/g/file", &file("x"), &None)?, "+|");
    assert_eq!(machine.outside("ls e")?, "h\n");
    // Several in one start: a refused one stops no other.
    let several = [
        encode_change("first", &None, &file("1")),
        encode_change("keys/new", &None, &file("x")),
        encode_change("new folder/second", &None, &file("2")),
    ];
    let answer = start(&machine, &several.concat())?;
    assert!(
        answer.starts_with("+|!") && answer.ends_with("|+|"),
        "{answer}"
    );
    assert_eq!(machine.read("ws/first")?, "1");
    assert_eq!(machine.read("ws/new folder/second")?, "2");
    Ok(())
}
