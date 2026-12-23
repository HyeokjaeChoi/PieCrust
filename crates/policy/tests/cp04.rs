//! CP-04 where names decide it: a commit of the session may name a file that the sandbox closes.
//!
//! Expected values are constants, never output of the crate.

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
