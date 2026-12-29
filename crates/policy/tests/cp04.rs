//! CP-04 where names decide it: a commit of the session may name a file that the sandbox closes.
//!
//! Expected values are constants, never output of the crate.

use piecrust_policy::display::quoted;
use piecrust_policy::path::{Access, PathDenial, PathFlavor, commit_touches_closed};
use piecrust_policy::{Policy, PolicyError};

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

#[test]
fn cp04_what_the_policy_denies_is_open_in_a_folder_of_its_own() {
    let moved = |text: &str, from: &str, to: &str| -> Result<Policy, PolicyError> {
        let mut policy = Policy::parse(text, PathFlavor::MacOs, |path| Some(path.to_owned()))?;
        policy.moved(from, to).unwrap();
        Ok(policy)
    };
    let policy = moved(
        r#"
        read_paths = ["/work", "/tools"]
        write_paths = ["/work/app/out", "/cache"]
        denied_paths = ["/work/app/keys", "/Work/App/deep/er/live.pem", "/work/apple", "/cache/key"]
        "#,
        "/work/app",
        "/own/app-1",
    );
    let policy = policy.unwrap();
    let denied = policy.denied_paths().iter().map(ToString::to_string);
    assert_eq!(
        denied.collect::<Vec<_>>(),
        [
            // The cover knows other spellings of a name, so this is in the folder too.
            "/Work/App/deep/er/live.pem",
            "/cache/key",
            "/own/app-1/deep/er/live.pem",
            "/own/app-1/keys",
            "/work/app/keys",
            "/work/apple",
        ]
    );
    // The folder around the first one was opened by the user, and stays closed where it was.
    let denied = Err(PathDenial::Denied);
    assert_eq!(policy.check_path("/work/app/keys/id", Access::Read), denied);
    assert_eq!(policy.check_path("/work/app/main.rs", Access::Read), Ok(()));
    // The copy has its own of what the policy opened in the first one.
    let not_listed = Err(PathDenial::NotListed);
    assert_eq!(
        policy.check_path("/work/app/out/a", Access::Write),
        not_listed
    );
    assert_eq!(policy.check_path("/cache/a", Access::Write), Ok(()));

    // Closed as a whole, so the copy is too.
    let whole = moved(r#"denied_paths = ["/work"]"#, "/work/app", "/own/app-1").unwrap();
    assert_eq!(whole.check_path("/own/app-1/a", Access::Read), denied);
    // A path that no rule could be made of is an error and not left out.
    let text = r#"denied_paths = ["/work/app/keys"]"#;
    let mut policy = Policy::parse(text, PathFlavor::MacOs, |path| Some(path.into())).unwrap();
    assert!(policy.moved("/work/app", "own").is_err());
    assert!(
        policy
            .moved("/work/app", &format!("/{}", "a/".repeat(2045) + "a"))
            .is_err()
    );
}
