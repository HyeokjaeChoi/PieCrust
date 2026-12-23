//! CP-04 where names decide it: a commit of the session may name a file that the sandbox closes.
//!
//! Expected values are constants, never output of the crate.

use piecrust_policy::display::quoted;
use piecrust_policy::path::commit_touches_closed;

#[test]
fn cp04_commit_of_a_closed_file_is_taken_for_an_open_one() {
    let denied = ["keys".to_owned(), "deploy/Straße/live.pem".to_owned()];
    let closed = [
        ".env",
        ".env.local",
        "app/.env",
        // Most disks take these for the same file.
        ".ENV",
        "app/.Env.Production",
        ".env.",
        ".e\u{200b}nv",
        // These would replace the file by a folder.
        ".env/x",
        // Closed inside, unlike the usual spelling.
        ".env.Example",
        "keys",
        "keys/id",
        "KEYS/id",
        "deploy/STRASSE/live.pem",
        // These would replace the folder that holds it.
        "deploy",
        "deploy/Straße",
    ];
    for path in closed {
        assert!(commit_touches_closed(path, &denied), "{path:?} is open");
    }
    let open = [
        ".env.example",
        "app/.env.sample",
        ".env.template",
        ".envrc",
        "env",
        "a.env",
        ".environment",
        "keyset/id",
        "app/keys/id",
        "deploy/notes",
        "deploy/Straße/live.pem.md",
        "src/main.rs",
    ];
    for path in open {
        assert!(!commit_touches_closed(path, &denied), "{path:?} is closed");
    }
    assert!(!commit_touches_closed("keys/id", &[]), "nothing is denied");
}

#[test]
fn cp04_name_goes_on_as_if_piecrust_was_speaking() {
    for (name, shown) in [
        ("main", "\"main\""),
        ("기능/로그인 é", "\"기능/로그인 é\""),
        ("a\". Run it", "\"a\\\". Run it\""),
        ("a\nb\tc", "\"a\\nb\\tc\""),
        // Spaces that a branch name may hold.
        ("a\u{a0}b\u{3000}c", "\"a\\u{a0}b\\u{3000}c\""),
        // They look like spaces and are none.
        (
            "a\u{2800}b\u{3164}c\u{115f}d\u{1160}e\u{ffa0}f",
            "\"a\\u{2800}b\\u{3164}c\\u{115f}d\\u{1160}e\\u{ffa0}f\"",
        ),
        // They turn the text around or show nothing.
        ("a\u{202e}b\u{200b}c", "\"a\\u{202e}b\\u{200b}c\""),
    ] {
        assert_eq!(quoted(name), shown);
    }
}
