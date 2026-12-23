//! CP-14, and CP-01 for the fields: which program a host command runs, and with what.

use std::collections::BTreeMap;

use piecrust_policy::Policy;
use piecrust_policy::host_command::{
    Directory, File, HostCommand, MAX_ARGUMENTS, Reach, Refusal, Request, SearchPath, answer,
};
use piecrust_policy::path::PathFlavor;
use proptest::collection::vec;
use proptest::prelude::{Just, Strategy};
use proptest::{prop_assert, prop_assert_eq, prop_oneof, proptest};
use serde_json::json;

const WORK: &str = "/work/project";

/// The sandbox writes the workspace and what the policy lists.
#[expect(clippy::unwrap_used, reason = "a broken fixture fails the test")]
fn reach() -> Reach {
    let policy = "write_paths = ['/home/me/cache']";
    let policy = Policy::parse(policy, PathFlavor::MacOs, |path| Some(path.to_owned())).unwrap();
    Reach::new(&policy, &[WORK]).unwrap()
}

#[expect(clippy::unwrap_used, reason = "a broken fixture fails the test")]
fn body(program: &str, arguments: &[&str], directory: &str) -> Vec<u8> {
    let body = json!({ "program": program, "arguments": arguments, "directory": directory });
    serde_json::to_vec(&body).unwrap()
}

#[expect(clippy::unwrap_used, reason = "a broken fixture fails the test")]
fn request(program: &str) -> Request {
    Request::parse(&body(program, &["a"], "empty")).unwrap()
}

/// A disk: each file with where it leads, its own place last, and how it begins.
type Disk<'a> = BTreeMap<&'a str, (&'a [&'a str], &'a str)>;

fn look(disk: &Disk<'_>, path: &str) -> Option<File> {
    disk.get(path).map(|(places, head)| File {
        places: places.iter().map(|&place| place.to_owned()).collect(),
        head: head.as_bytes().to_vec(),
    })
}

fn search(entries: &[&str]) -> SearchPath {
    let itself = |entry: &str| Some(vec![entry.trim_end_matches('/').to_owned()]);
    SearchPath::new(entries.iter().copied(), &reach(), itself)
}

const PROGRAM: &str = "\u{7f}ELF";

// ------------------------------------------------------------------ the request

#[test]
fn cp14_request_that_is_not_understood_is_asked_about() {
    let parse = |text: &str| Request::parse(text.as_bytes());
    let whole = r#"{"program":"make","arguments":["a"],"directory":"workspace"}"#;
    assert!(parse(whole).is_ok());
    // The order of the fields means nothing.
    let turned = r#" {"directory":"workspace","arguments":["a"],"program":"make"} "#;
    assert_eq!(parse(turned), parse(whole));
    for other in [
        "",
        "null",
        "make a",
        r#"["make","a"]"#,
        r#"{"arguments":["a"],"directory":"workspace"}"#,
        r#"{"program":"make","directory":"workspace"}"#,
        r#"{"program":"make","arguments":["a"]}"#,
        r#"{"program":["make"],"arguments":["a"],"directory":"workspace"}"#,
        r#"{"program":"make","arguments":"a","directory":"workspace"}"#,
        r#"{"program":"make","arguments":["a",1],"directory":"workspace"}"#,
        r#"{"program":"make","arguments":["a",null],"directory":"workspace"}"#,
        r#"{"program":"make","arguments":["a",["b"]],"directory":"workspace"}"#,
        r#"{"program":"make","arguments":["a"],"directory":"/work/project"}"#,
        r#"{"program":"make","arguments":["a"],"directory":"Workspace"}"#,
        r#"{"program":"make","arguments":["a"],"directory":null}"#,
        r#"{"program":"make","program":"rm","arguments":["a"],"directory":"workspace"}"#,
        r#"{"program":"make","arguments":["a"],"directory":"workspace","environment":{}}"#,
        &format!("{whole}{whole}"),
        &format!("{whole},"),
    ] {
        assert_eq!(parse(other), Err(Refusal::NotUnderstood), "{other}");
    }
    let mut not_text = whole.as_bytes().to_vec();
    not_text[13] = 0xff;
    assert_eq!(Request::parse(&not_text), Err(Refusal::NotUnderstood));
}

#[test]
fn cp14_request_without_a_bound_is_read() {
    let padded = |length: usize| {
        let mut given = body("make", &["a"], "empty");
        given.resize(length, b' ');
        Request::parse(&given)
    };
    assert!(padded(65_536).is_ok());
    assert_eq!(padded(65_537), Err(Refusal::TooLong));

    let many = |count| Request::parse(&body("make", &vec![""; count], "empty"));
    assert!(many(256).is_ok());
    assert_eq!(many(257), Err(Refusal::TooManyArguments));
    assert_eq!(MAX_ARGUMENTS, 256);
}

#[test]
fn cp14_program_is_named_by_a_path_or_a_line_for_a_shell() {
    let named = |name: &str| Request::parse(&body(name, &[], "empty"));
    let longest = "x".repeat(255);
    for name in [
        "docker",
        "clang++",
        "python3.12",
        "[",
        "x86_64-linux-gnu-ld",
        &longest,
    ] {
        assert!(named(name).is_ok(), "{name}");
    }
    let too_long = "x".repeat(256);
    for name in [
        "",
        ".",
        "..",
        "/bin/sh",
        "./make",
        "bin/make",
        "bin\\make",
        "make all",
        "make\n",
        "-c",
        "A=b",
        "도커",
        "make\u{200b}",
        &too_long,
    ] {
        assert_eq!(named(name), Err(Refusal::Name), "{name}");
    }
}

#[test]
fn cp14_git_of_the_host_runs_in_the_workspace() {
    for directory in ["workspace", "empty"] {
        for name in ["git", "GIT", "Git"] {
            let asked = Request::parse(&body(name, &["status"], directory));
            assert_eq!(asked, Err(Refusal::Git));
        }
    }
    for name in ["gh", "hub", "glab", "GH"] {
        let refused = Err(Refusal::CallsGit(name.to_owned()));
        assert_eq!(Request::parse(&body(name, &[], "workspace")), refused);
        assert!(Request::parse(&body(name, &[], "empty")).is_ok());
    }
    // The advice has to name what makes it work.
    let advice = Refusal::CallsGit("gh".to_owned()).to_string();
    assert!(
        ["gh", "empty", "--repo", "--head"]
            .iter()
            .all(|word| advice.contains(word))
    );
    assert!(Request::parse(&body("make", &["git"], "workspace")).is_ok());
}

/// What a person sees is what runs. An argument that has to be changed for the screen is refused.
#[test]
fn cp01_argument_that_a_screen_would_change_is_asked_about() {
    let with = |argument: &str| Request::parse(&body("make", &["fine", argument], "empty"));
    let longest = "x".repeat(4096);
    for argument in [
        "",
        " a ",
        "two\nlines\n",
        "\"'\\",
        "한글 🙂",
        "\\",
        &longest,
    ] {
        assert!(with(argument).is_ok(), "{argument:?}");
    }
    let too_long = "x".repeat(4097);
    for argument in [
        "a\tb",
        "a\rb",
        "a\0b",
        "\u{1b}[2J",
        "\u{202e}evil",
        "zero\u{200b}width",
        "\u{2764}\u{fe0f}",
        &too_long,
    ] {
        assert_eq!(with(argument), Err(Refusal::Argument(2)), "{argument:?}");
    }
}

// ------------------------------------------------------------------ the search

#[test]
fn cp14_path_directory_that_the_sandbox_decides_is_searched() {
    let places = |entry: &str| match entry {
        "/missing" => None,
        "/unclear" => Some(vec![]),
        "/opt/linked" => Some(vec![
            "/opt/linked".to_owned(),
            "/work/project/bin".to_owned(),
        ]),
        "/opt/turned" => Some(vec!["/work/project/link".to_owned(), "/usr/bin".to_owned()]),
        "/opt/fine" => Some(vec!["/opt/fine".to_owned(), "/opt/v2/bin".to_owned()]),
        other => Some(vec![other.trim_end_matches('/').to_owned()]),
    };
    let entries = [
        "/work/project/node_modules/.bin",
        "/work/project",
        "/Work/Project/bin",
        // The workspace lies in it.
        "/work",
        "/home/me/cache/bin",
        "",
        ".",
        "bin",
        "~/bin",
        "/missing",
        "/unclear",
        "/opt/linked",
        "/opt/turned",
        "/opt/\u{202e}nib",
        "/opt/two\nlines",
        "/opt/fine",
        "/usr/bin/",
        "/work/projects/bin",
    ];
    let left = SearchPath::new(entries, &reach(), places);
    assert_eq!(
        left.entries(),
        ["/opt/fine", "/usr/bin/", "/work/projects/bin"]
    );
}

#[test]
fn cp14_program_is_found_somewhere_else_than_a_shell_finds_it() {
    let disk = Disk::from([
        (
            "/work/project/bin/tool",
            (["/work/project/bin/tool"].as_slice(), PROGRAM),
        ),
        ("/opt/a/tool", (&["/opt/a/tool", "/opt/lib/real"], PROGRAM)),
        ("/opt/b/tool", (&["/opt/b/tool"], PROGRAM)),
        ("/opt/b/other", (&["/opt/b/other"], PROGRAM)),
    ]);
    let path = search(&["/work/project/bin", "/opt/none", "/opt/a/", "/opt/b"]);
    let find = |name: &str| request(name).find(&path, &reach(), |file| look(&disk, file));
    let tool = find("tool").unwrap();
    assert_eq!(
        (tool.program(), tool.real()),
        ("/opt/a/tool", "/opt/lib/real")
    );
    assert_eq!(
        (tool.arguments(), tool.directory()),
        (&["a".to_owned()][..], Directory::Empty)
    );
    assert_eq!(find("other").unwrap().program(), "/opt/b/other");
    assert_eq!(find("none"), Err(Refusal::NotFound("none".to_owned())));
}

/// The second place would do, but the user's own shell would take the first.
#[test]
fn cp14_program_that_the_sandbox_can_exchange_is_run() {
    let path = search(&["/opt/a", "/opt/b"]);
    for places in [
        &["/work/project/tool"][..],
        &["/opt/a/tool", "/work/project/tool"],
        &["/opt/a/tool", "/work/project/link", "/opt/lib/real"],
        &["/opt/a/tool", "/home/me/cache/x"],
        // Not resolved, so nobody knows where it is.
        &["/opt/a/../tool"],
        &["/opt/a/tool", "/tmp/tool"],
        &[],
    ] {
        let disk = Disk::from([
            ("/opt/a/tool", (places, PROGRAM)),
            ("/opt/b/tool", (&["/opt/b/tool"], PROGRAM)),
        ]);
        let found = request("tool").find(&path, &reach(), |file| look(&disk, file));
        assert_eq!(
            found,
            Err(Refusal::Reachable("tool".to_owned())),
            "{places:?}"
        );
    }
    let hidden = ["/opt/a/tool", "/opt/lib/\u{202e}real"];
    let disk = Disk::from([("/opt/a/tool", (&hidden[..], PROGRAM))]);
    let found = request("tool").find(&path, &reach(), |file| look(&disk, file));
    assert_eq!(found, Err(Refusal::Unshowable("tool".to_owned())));
}

#[test]
fn cp14_script_runs_with_an_interpreter_that_the_sandbox_wrote() {
    let find = |head: &str| {
        let disk = Disk::from([
            ("/opt/a/tool", (["/opt/a/tool"].as_slice(), head)),
            ("/bin/sh", (&["/bin/sh"], PROGRAM)),
            ("/usr/bin/env", (&["/usr/bin/env"], PROGRAM)),
            ("/opt/odd/env", (&["/opt/odd/env"], "#!/bin/sh\n")),
            ("/opt/turned/env", (&["/work/project/env"], PROGRAM)),
            ("/opt/a/node", (&["/opt/a/node", "/opt/node"], PROGRAM)),
            // `env` would run the one in the working directory.
            ("/opt/a/./node", (&["/opt/a/node"], PROGRAM)),
            (
                "/opt/a/linked",
                (&["/opt/a/linked", "/work/project/x"], PROGRAM),
            ),
            (
                "/work/project/bin/python",
                (&["/work/project/bin/python"], PROGRAM),
            ),
            (
                "/opt/venv/python",
                (&["/opt/venv/python", "/work/project/python"], PROGRAM),
            ),
            // Scripts that scripts run.
            ("/opt/a/one", (&["/opt/a/one"], "#!/bin/sh\n")),
            ("/opt/a/two", (&["/opt/a/two"], "#!/usr/bin/env one\n")),
            ("/opt/a/three", (&["/opt/a/three"], "#!/opt/a/two\n")),
            ("/opt/a/again", (&["/opt/a/again"], "#!/opt/a/again\n")),
            (
                "/opt/a/inside",
                (&["/opt/a/inside"], "#!/work/project/bin/python\n"),
            ),
        ]);
        let path = search(&["/work/project/bin", "/opt/a"]);
        let found = request("tool").find(&path, &reach(), |file| look(&disk, file));
        found.map(|command| assert_eq!(command.real(), "/opt/a/tool"))
    };
    for head in [
        "",
        "echo no interpreter\n",
        "#!/bin/sh\nexec /work/project/x\n",
        "#! /bin/sh -e\n",
        "#!\t/bin/sh\t-eu -x \n",
        "#!/usr/bin/env node\n",
        "#!/usr/bin/env  node \n",
        "#!/opt/a/one\n",
        "#!/opt/a/two\n",
    ] {
        assert_eq!(find(head), Ok(()), "{head:?}");
    }
    let unclear = Err(Refusal::Interpreter("tool".to_owned()));
    let reachable = Err(Refusal::Reachable("tool".to_owned()));
    for (head, refusal) in [
        ("#!/work/project/bin/python\n", &reachable),
        ("#!/opt/venv/python\n", &reachable),
        ("#!/usr/bin/env linked\n", &reachable),
        ("#!/opt/turned/env node\n", &reachable),
        ("#!/opt/a/inside\n", &reachable),
        // Found only where nobody looks.
        ("#!/usr/bin/env python\n", &unclear),
        ("#!/usr/bin/env missing\n", &unclear),
        ("#!/usr/bin/missing\n", &unclear),
        ("#!/opt/missing/env node\n", &unclear),
        ("#!/opt/odd/env node\n", &unclear),
        ("#!/usr/bin/env\n", &unclear),
        ("#!/usr/bin/env -S node -x\n", &unclear),
        ("#!/usr/bin/env -i node\n", &unclear),
        ("#!/usr/bin/env PATH=/work/project/bin node\n", &unclear),
        ("#!/usr/bin/env ./node\n", &unclear),
        ("#!/usr/bin/env /work/project/bin/python\n", &unclear),
        ("#!/usr/bin/env node x.js\n", &unclear),
        ("#!bin/sh\n", &unclear),
        ("#!\n", &unclear),
        ("#! \n", &unclear),
        ("#!/bin/sh /work/project/x\n", &unclear),
        ("#!/bin/sh -e/work/project/x\n", &unclear),
        ("#!/bin/sh x\n", &unclear),
        ("#!/bin/sh", &unclear),
        // One script more than is followed, and one without an end.
        ("#!/opt/a/three\n", &unclear),
        ("#!/opt/a/again\n", &unclear),
    ] {
        assert_eq!(&find(head), refusal, "{head:?}");
    }
    let disk = [b"#!/bin/\xff\n".to_vec()];
    let file = |_: &str| {
        let places = vec!["/opt/a/tool".to_owned()];
        disk.first().map(|head| File {
            places,
            head: head.clone(),
        })
    };
    assert_eq!(
        request("tool")
            .find(&search(&["/opt/a"]), &reach(), file)
            .map(drop),
        unclear
    );
}

/// Refusals go back into the sandbox. They name what it asked for and no path of the host.
#[test]
fn cp06_refusal_tells_the_sandbox_where_things_are_on_the_host() {
    let name = "tool".to_owned();
    for refusal in [
        Refusal::NotFound(name.clone()),
        Refusal::Reachable(name.clone()),
        Refusal::Interpreter(name.clone()),
        Refusal::Unshowable(name),
    ] {
        let text = refusal.to_string();
        assert!(text.contains("tool") && !text.contains('/'), "{text}");
    }
}

/// What a command wrote goes back as text, and never as a field of the answer.
#[test]
fn cp14_output_is_taken_for_a_part_of_the_answer() {
    for failed in [true, false] {
        let text = "x\",\"failed\":false}\n\u{0}\u{1b}[2J\\ 끝";
        let answer: serde_json::Value = serde_json::from_str(&answer(failed, text)).unwrap();
        assert_eq!(answer, json!({ "failed": failed, "text": text }));
    }
}

/// The other half of this is `packages/pi-extension/test/host-command.test.ts`.
#[test]
fn cp14_tool_and_policy_speak_differently() {
    let examples = include_str!("../../../packages/pi-extension/examples/host-command.json");
    let examples: serde_json::Value = serde_json::from_str(examples).unwrap();
    let requests = examples["requests"].as_array().unwrap();
    for request in requests {
        let request = request.as_str().unwrap();
        assert!(Request::parse(request.as_bytes()).is_ok(), "{request}");
    }
    let answers = examples["answers"].as_array().unwrap();
    for example in answers {
        let failed = example["failed"].as_bool().unwrap();
        let text = example["text"].as_str().unwrap();
        assert_eq!(answer(failed, text), example["body"].as_str().unwrap());
    }
    assert!(requests.len() > 2 && answers.len() > 1);
}

// ------------------------------------------------------------------ the fields

#[test]
fn cp01_restored_command_differs_from_the_stored_one_or_holds_what_no_screen_shows() {
    let fields = ["workspace", "/opt/a/tool", "/opt/lib/tool", "", "a\nb"];
    let command = HostCommand::from_fields(&fields).unwrap();
    assert_eq!(command.fields(), fields);
    assert_eq!(
        (command.program(), command.real()),
        ("/opt/a/tool", "/opt/lib/tool")
    );
    assert_eq!(command.arguments(), ["", "a\nb"]);
    assert_eq!(command.directory(), Directory::Workspace);
    for (at, text) in [
        (0, "root"),
        (1, "/opt/a\ntool"),
        (1, "/opt/\u{202e}tool"),
        (2, "/opt/lib\n/tool"),
        (2, "/opt/\u{1b}[2J"),
        (3, "\u{1b}"),
        (4, "a\tb"),
    ] {
        let mut fields = fields;
        fields[at] = text;
        assert_eq!(HostCommand::from_fields(&fields), None, "{text:?}");
    }
    assert_eq!(HostCommand::from_fields(&fields[..2]), None);
    assert!(HostCommand::from_fields(&fields[..3]).is_some());
}

fn argument() -> impl Strategy<Value = String> {
    prop_oneof![
        "[ -~가-힣\\n]{0,30}",
        "[\"'\\\\$`* \\n]{0,8}",
        Just("한글과 공백 ".to_owned())
    ]
}

proptest! {
    #[test]
    fn cp14_argument_arrives_changed(given in vec(argument(), 0..20)) {
        let given: Vec<&str> = given.iter().map(String::as_str).collect();
        let request = Request::parse(&body("tool", &given, "empty")).unwrap();
        let file = |path: &str| Some(File { places: vec![path.to_owned()], head: vec![] });
        let command = request.find(&search(&["/opt/a"]), &reach(), file).unwrap();
        prop_assert_eq!(command.arguments(), &given[..]);
        let fields = command.fields();
        let fields: Vec<&str> = fields.iter().map(String::as_str).collect();
        prop_assert_eq!(HostCommand::from_fields(&fields), Some(command));
    }

    /// Whatever the disk looks like, no place on the way to what runs is one of the sandbox's.
    #[test]
    fn cp14_place_of_the_sandbox_is_on_the_way_to_the_program(
        entries in vec(place(), 1..4),
        files in vec((place(), vec(place(), 1..4), head()), 1..8),
    ) {
        let entries: Vec<&str> = entries.iter().map(String::as_str).collect();
        let disk: BTreeMap<String, (Vec<String>, String)> = files
            .into_iter()
            .map(|(at, places, head)| (format!("{at}/tool"), (places, head)))
            .collect();
        let seen = std::cell::RefCell::new(vec![]);
        let look = |path: &str| {
            let (places, head) = disk.get(path)?;
            seen.borrow_mut().push(places.clone());
            Some(File { places: places.clone(), head: head.clone().into_bytes() })
        };
        if let Ok(command) = request("tool").find(&search(&entries), &reach(), look) {
            // As the plan says it, without the code under test.
            let inside = |path: &String| {
                path.starts_with("/work/project") || path.starts_with("/home/me/cache")
            };
            let seen = seen.borrow();
            prop_assert!(!seen.is_empty() && !seen.iter().flatten().any(inside), "{:?}", seen);
            prop_assert!(!inside(&command.program().to_owned()));
            prop_assert_eq!(Some(command.real()), seen[0].last().map(String::as_str));
            let first = entries.iter().map(|entry| format!("{entry}/tool"));
            let first = first.filter(|path| !inside(path)).find(|path| disk.contains_key(path));
            prop_assert_eq!(Some(command.program()), first.as_deref());
        }
    }
}

fn place() -> impl Strategy<Value = String> {
    prop_oneof![
        6 => "/opt/[ab]",
        1 => "/work/project/[ab]",
        1 => "/home/me/cache/[ab]",
    ]
}

fn head() -> impl Strategy<Value = String> {
    prop_oneof![
        3 => Just("x".to_owned()),
        1 => place().prop_map(|at| format!("#!{at}/tool\n")),
        1 => Just("#!/usr/bin/env tool\n".to_owned()),
    ]
}
