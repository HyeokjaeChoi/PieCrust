//! Host commands from the request of a tool to the start. What runs then is in the tests of
//! `piecrust-sandbox` and `piecrust-session`: here a program stands in the watcher's place that
//! only leaves a mark.

use piecrust_policy::host_command::Request;

use super::*;

const BODY: &str = r#"{"program":"tool","arguments":["one two","","a\nb"],"directory":"empty"}"#;

impl Outer {
    fn host(&self, path: &str) -> PathBuf {
        fs::canonicalize(self.directory()).unwrap().join(path)
    }

    /// The arguments of the watcher, if it was started.
    fn ran(&self) -> String {
        fs::read_to_string(self.host("state/ran")).unwrap_or_default()
    }

    /// What `state` holds beside the watcher and its mark.
    fn left(&self) -> usize {
        let entries = fs::read_dir(self.host("state")).unwrap();
        let entries = entries.map(|entry| entry.unwrap().file_name());
        entries
            .filter(|name| name != "ran" && name != "helper")
            .count()
    }
}

/// A tool in the sandbox that wants a command. Its answer is the text for the model.
fn wants(session: &Session, body: &str) -> JoinHandle<(bool, String)> {
    let port = session.proxy.port();
    let token = session.proxy.token().expose_secret().to_owned();
    let length = body.len();
    let request = format!(
        "POST /host-command HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nx-api-key: {token}\r\n\
         Content-Length: {length}\r\nConnection: close\r\n\r\n{body}"
    );
    spawn_blocking(move || {
        let mut tool = TcpStream::connect(("127.0.0.1", port)).unwrap();
        tool.write_all(request.as_bytes()).unwrap();
        let mut answer = String::new();
        tool.read_to_string(&mut answer).unwrap();
        let (_, answer) = answer.split_once(r#"{"failed":"#).unwrap();
        let (failed, text) = answer.split_once(r#","text":""#).unwrap();
        (failed.parse().unwrap(), text.to_owned())
    })
}

async fn told(tool: JoinHandle<(bool, String)>) -> (bool, String) {
    timeout(PATIENCE, tool)
        .await
        .expect("nobody tells")
        .unwrap()
}

/// `tool` on the host is a link to another file, as with every package manager.
fn install(outer: &Outer) {
    commands(&outer.directory());
    program(&outer.host("bin/tool-1.2"), "exit 0");
    std::os::unix::fs::symlink("tool-1.2", outer.host("bin/tool")).unwrap();
}

#[tokio::test]
async fn cp14_question_does_not_show_what_would_run() {
    let outer = Outer::new("command-shown", at_once);
    install(&outer);
    // The sandbox put one of the same name first.
    let session = outer.session().await;
    program(&outer.host("ws/bin/tool"), "exit 0");
    let mut ui = session.approvals.attach().await;
    let first = wants(&session, BODY);
    let question = asked(&mut ui).await;
    let what = What::Command {
        program: outer.host("bin/tool").to_str().unwrap().to_owned(),
        real: Some(outer.host("bin/tool-1.2").to_str().unwrap().to_owned()),
        arguments: ["one two", "", "a\nb"].map(str::to_owned).to_vec(),
        directory: Directory::Empty,
    };
    let warnings = [OUTSIDE, ENDS_ALL, NO_LIMIT].map(str::to_owned).to_vec();
    assert_eq!((&question.what, &question.warnings), (&what, &warnings));
    ui.answer(question.id, 0, Answer::Deny).await;
    assert_eq!(ended(&mut ui).await, Ending::Refused);
    let (failed, text) = told(first).await;
    assert!(
        failed && text.contains("was not run") && text.contains(REFUSED),
        "{text}"
    );

    // A no counts for that one alone, and so does every other answer.
    let second = wants(&session, BODY);
    let question = asked(&mut ui).await;
    assert_eq!(question.what, what);
    session.approvals.abort().await;
    assert_eq!(ended(&mut ui).await, Ending::Aborted);
    assert!(told(second).await.1.contains(STOPPED));
    assert_eq!((outer.ran(), outer.left()), (String::new(), 0));
}

#[tokio::test]
async fn cp14_command_that_cannot_run_is_asked_about() {
    let outer = Outer::new("command-refused", at_once);
    let session = outer.session().await;
    let mut ui = session.approvals.attach().await;
    program(&outer.host("ws/bin/tool"), "exit 0");
    let (failed, text) = told(wants(&session, BODY)).await;
    let reason = "was not run: there is no tool";
    assert!(failed && text.contains(reason), "{text}");
    assert_eq!(heard(&mut ui, &session.approvals).await, []);
    assert_eq!(outer.ran(), "");
}

/// What the disk says, link by link.
#[test]
fn cp14_program_that_a_shell_would_not_run_is_found() {
    let outer = Outer::new("command-looked-up", at_once);
    let commands = commands(&outer.directory());
    let request = |name: &str| Request::parse(BODY.replace("tool", name).as_bytes()).unwrap();
    let link = |to: &str, name: &str| {
        std::os::unix::fs::symlink(to, outer.host(&format!("bin/{name}"))).unwrap();
    };
    let mode = |name: &str, mode| {
        fs::set_permissions(outer.host(name), fs::Permissions::from_mode(mode)).unwrap();
    };
    let inside = outer.host("ws/bin/tool");
    program(&inside, "exit 0");
    let script = format!("#!{}\n", inside.display());
    fs::write(outer.host("bin/script"), script).unwrap();
    mode("bin/script", 0o755);
    link("../ws/bin/tool", "into");
    // It leads out again, but the sandbox decides where to.
    std::os::unix::fs::symlink("/bin/echo", outer.host("ws/bin/out")).unwrap();
    link("../ws/bin/out", "through");
    link("circle", "circle");
    link("nothing", "dangling");
    fs::write(outer.host("bin/data"), "").unwrap();
    fs::create_dir(outer.host("bin/directory")).unwrap();
    // One that this user may start and not read could be a script for anything.
    program(&outer.host("bin/unread"), "exit 0");
    mode("bin/unread", 0o111);
    for name in ["tool", "circle", "dangling", "data", "directory"] {
        let refused = Err(Refusal::NotFound(name.to_owned()));
        assert_eq!(commands.find(&request(name)), refused);
    }
    for name in ["script", "into", "through"] {
        let refused = Err(Refusal::Reachable(name.to_owned()));
        assert_eq!(commands.find(&request(name)), refused);
    }
    let refused = Err(Refusal::Interpreter("unread".to_owned()));
    assert_eq!(commands.find(&request("unread")), refused);

    // Three links, one of them to a directory, and a way up from where that leads.
    fs::create_dir_all(outer.host("cellar/tool/bin")).unwrap();
    program(&outer.host("cellar/tool/real"), "exit 0");
    std::os::unix::fs::symlink("cellar/tool/bin", outer.host("opt")).unwrap();
    std::os::unix::fs::symlink(outer.host("opt/../real"), outer.host("absolute")).unwrap();
    link("../absolute", "good");
    let found = commands.find(&request("good")).unwrap();
    let paths = ["bin/good", "cellar/tool/real"].map(|path| outer.host(path));
    let paths = paths.each_ref().map(|path| path.to_str().unwrap());
    assert_eq!([found.program(), found.real()], paths);
}

/// Minutes can pass until the user has read it.
#[tokio::test]
async fn cp01_command_that_changed_after_the_question_runs() {
    let outer = Outer::new("command-changed", at_once);
    install(&outer);
    let session = outer.session().await;
    let mut ui = session.approvals.attach().await;
    let in_the_workspace = BODY.replace("empty", "workspace");
    let link = outer.host("bin/tool");
    let exchange_link = || {
        fs::remove_file(&link).unwrap();
        program(&outer.host("bin/other"), "exit 0");
        std::os::unix::fs::symlink("other", &link).unwrap();
    };
    let workspace = outer.host("ws");
    let exchange_workspace = || {
        fs::rename(&workspace, outer.host("moved")).unwrap();
        fs::create_dir_all(workspace.join("bin")).unwrap();
    };
    let link_workspace = || {
        fs::remove_dir_all(&workspace).unwrap();
        std::os::unix::fs::symlink("moved", &workspace).unwrap();
    };
    let changes: [(&str, &str, &dyn Fn()); 4] = [
        (BODY, "no longer what the user approved", &exchange_link),
        (
            &in_the_workspace,
            "no longer the directory",
            &exchange_workspace,
        ),
        (
            &in_the_workspace,
            "no longer the directory",
            &link_workspace,
        ),
        (BODY, "no longer what the user approved", &|| {
            fs::remove_file(&link).unwrap();
        }),
    ];
    for (body, reason, change) in changes {
        let tool = wants(&session, body);
        let question = asked(&mut ui).await;
        change();
        ui.answer(question.id, 0, Answer::Approve).await;
        let Ending::Failed(failure) = ended(&mut ui).await else {
            panic!("it did not fail");
        };
        assert!(
            failure.contains("not started") && failure.contains(reason),
            "{failure}"
        );
        let (failed, text) = told(tool).await;
        assert!(
            failed && text.contains("was not run") && text.contains(reason),
            "{text}"
        );
        assert_eq!((outer.ran(), outer.left()), (String::new(), 0));
    }
}

/// The watcher in this test ends without a word, like one that was killed.
#[tokio::test]
async fn cp03_command_without_a_known_end_is_told_as_done_or_failed() {
    let outer = Outer::new("command-unknown", at_once);
    install(&outer);
    let session = outer.session().await;
    let mut ui = session.approvals.attach().await;
    let tool = wants(&session, BODY);
    let question = asked(&mut ui).await;
    ui.answer(question.id.clone(), 0, Answer::Approve).await;
    assert_eq!(ended(&mut ui).await, Ending::Unknown);
    let (failed, text) = told(tool).await;
    assert!(failed && text.contains("nobody knows") && text.contains("Do not run it again"));
    let arguments = outer.host("bin/tool-1.2").display().to_string()
        + &format!(" {} one two  a\nb\n", outer.host("bin/tool").display());
    let ran = outer.ran();
    // On Linux the number of a descriptor stands between the two.
    assert!(
        ran.starts_with("host ") && ran.ends_with(&arguments),
        "{ran}"
    );
    // The next question says that one is open, and the next process knows which.
    let next_one = wants(&session, BODY);
    assert_eq!(asked(&mut ui).await.unknown, 1);
    session.approvals.abort().await;
    told(next_one).await;
    over(session, ui).await;
    let session = outer.session().await;
    let mut ui = session.approvals.attach().await;
    let Event::Unknown(unknown) = next(&mut ui).await else {
        panic!("it did not say so");
    };
    assert!(matches!(&unknown[..], [(id, What::Command { .. })] if *id == question.id));
    assert_eq!(outer.left(), 0);
}

/// An abort reaches a command that was asked for and is still being looked up.
#[tokio::test]
async fn cp02_command_is_asked_about_after_the_abort() {
    let outer = Outer::new("command-late", at_once);
    install(&outer);
    let (session, mut relay) = Relay::session(&outer).await;
    let mut ui = session.approvals.attach().await;
    let tool = wants(&session, BODY);
    relay.pass(1).await;
    session.approvals.abort().await;
    let (failed, text) = told(tool).await;
    assert!(failed && text.contains(STOPPED), "{text}");
    // It may have been asked in the last moment before.
    let heard = heard(&mut ui, &session.approvals).await;
    let asked = heard
        .iter()
        .filter(|event| matches!(event, Event::Asked(_)));
    let ended = heard
        .iter()
        .filter(|event| matches!(event, Event::Ended { .. }));
    assert_eq!(asked.count(), ended.count(), "{heard:?}");
}
