//! Host commands from the request of a tool to the start. What runs then is in the tests of
//! `piecrust-sandbox` and `piecrust-session`: here a program stands in the watcher's place that
//! only leaves a mark.

use std::os::unix::fs::symlink;

use piecrust_policy::host_command::Request;

use super::*;

pub(super) const BODY: &str =
    r#"{"program":"tool","arguments":["one two","","a\nb"],"directory":"empty"}"#;

impl Outer {
    fn host(&self, path: &str) -> PathBuf {
        fs::canonicalize(self.directory()).unwrap().join(path)
    }

    /// The arguments of the watcher, if it was started.
    pub(super) fn ran(&self) -> String {
        fs::read_to_string(self.host("state/ran")).unwrap_or_default()
    }

    /// How many empty directories are left.
    fn left(&self) -> usize {
        fs::read_dir(self.host("state/commands")).map_or(0, Iterator::count)
    }
}

/// A tool in the sandbox that wants a command. Its answer is the text for the model.
pub(super) fn wants(session: &Session, body: &str) -> JoinHandle<(bool, String)> {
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

pub(super) async fn told(tool: JoinHandle<(bool, String)>) -> (bool, String) {
    timeout(PATIENCE, tool)
        .await
        .expect("nobody tells")
        .unwrap()
}

/// `tool` on the host is a link to another file, as with every package manager.
pub(super) fn install(outer: &Outer) {
    commands(&outer.directory());
    program(&outer.host("bin/tool-1.2"), "exit 0");
    symlink("tool-1.2", outer.host("bin/tool")).unwrap();
}

/// Asked, shown, approved and recorded: there is no other way to a value that may run.
fn granted(command: HostCommand) -> rules::Approved<HostCommand> {
    let policy = Policy::parse("", HERE, |_| None).unwrap();
    let past = piecrust_policy::recovery::read(b"").unwrap();
    let mut state = piecrust_policy::recovery::recover(past, &policy);
    let ui = UiId(1);
    rules::step(&mut state, rules::Event::UiAttached(ui)).for_each(drop);
    let submitted = rules::Event::Submitted(Action::HostCommand(command));
    let Some(Effect::Show { id, unknown, .. }) = rules::step(&mut state, submitted).last() else {
        panic!("it is not shown");
    };
    let answer = rules::Answer::Approve;
    let answered = rules::Event::Answered {
        ui,
        id,
        unknown,
        answer,
    };
    rules::step(&mut state, answered).for_each(drop);
    match rules::step(&mut state, rules::Event::IntentRecorded(id)).last() {
        Some(Effect::StartHostCommand(approved)) => approved,
        other => panic!("it does not start: {other:?}"),
    }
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
    let warnings = [OUTSIDE, FILES, ENDS].map(str::to_owned).to_vec();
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

/// `cat notes.txt` looks harmless, and so does `make`.
#[tokio::test]
async fn cp14_question_does_not_say_where_an_argument_leads_or_that_code_runs() {
    let outer = Outer::new("command-leads", at_once);
    let session = outer.session().await;
    for name in ["cat", "make"] {
        program(&outer.host(&format!("bin/{name}")), "exit 0");
    }
    symlink(outer.host("home/key"), outer.host("ws/notes.txt")).unwrap();
    let mut ui = session.approvals.attach().await;
    let leads = format!(
        "2번째 인수는 워크스페이스 밖으로 이어집니다: {}",
        outer.host("home/key").display()
    );
    let always = [OUTSIDE, FILES, ENDS];
    let cases = [
        ("cat", [&[&*leads][..], &always].concat()),
        ("make", [&[RUNS_CODE, &*leads][..], &always].concat()),
    ];
    for (name, expected) in cases {
        let body = format!(
            r#"{{"program":"{name}","arguments":["-n","notes.txt"],"directory":"workspace"}}"#
        );
        let tool = wants(&session, &body);
        let question = asked(&mut ui).await;
        assert_eq!(question.warnings, expected);
        ui.answer(question.id, 0, Answer::Deny).await;
        assert_eq!(ended(&mut ui).await, Ending::Refused);
        told(tool).await;
    }
}

/// A directory that goes when the test is over.
struct Laid(PathBuf);

impl Drop for Laid {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

/// A command follows links as the system does, from the directory in which it runs.
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "a program lays the long path, and shows that it can read it"
)]
fn cp14_link_in_an_argument_is_followed_to_another_end() {
    let outer = Outer::new("command-followed", at_once);
    install(&outer);
    let commands = commands(&outer.directory());
    let (ws, home) = (outer.host("ws"), outer.host("home"));
    fs::create_dir_all(home.join("dir")).unwrap();
    fs::write(home.join("key"), "the key").unwrap();
    fs::write(ws.join("plain"), "").unwrap();
    for (to, name) in [
        (&*home.join("key"), "notes.txt"),
        ("../home/dir".as_ref(), "dir"),
        ("notes.txt".as_ref(), "chain"),
        // Nothing is there yet.
        (&home.join("new"), "new"),
        ("plain".as_ref(), "inside"),
        ("../ws/bin".as_ref(), "back"),
        ("circle".as_ref(), "circle"),
    ] {
        symlink(to, ws.join(name)).unwrap();
    }
    // Shorter than the longest path, but not with the path of the workspace before it.
    let longest = if cfg!(target_os = "macos") {
        1022
    } else {
        4094
    };
    let steep = format!("{}/", "d".repeat(199)).repeat(longest / 200) + &"l".repeat(longest % 200);
    let (above, last) = steep.rsplit_once('/').unwrap();
    // Before the next build cargo empties the directory in which this lies, and it cannot follow
    // a path of this length. So it goes, also when the test fails.
    let _laid = Laid(ws.join("d".repeat(199)));
    // Without `-P` some shells go there by the whole path.
    let script = format!(
        "(for step in {}; do mkdir $step && cd -P $step || exit; done; ln -s '{}' {last}); cat {steep}",
        above.replace('/', " "),
        home.join("key").display(),
    );
    let mut shell = Program::new("/bin/sh");
    let read = shell.args(["-c", &script]).current_dir(&ws).output();
    assert_eq!(read.unwrap().stdout, b"the key");

    let find = |argument: &str, directory: &str| {
        let body = format!(
            r#"{{"program":"tool","arguments":["x","{argument}"],"directory":"{directory}"}}"#
        );
        let request = Request::parse(body.as_bytes()).unwrap();
        let ways_out = commands.find(&request)?.ways_out().to_vec();
        let ways_out = ways_out.into_iter().map(|way| {
            assert_eq!(way.argument, 2);
            PathBuf::from(way.real)
        });
        Ok(ways_out.collect::<Vec<_>>())
    };
    let too_long = find(&steep, "workspace");
    assert_eq!(too_long, Err(Refusal::WayOut(2)));
    let absolute = |name: &str| ws.join(name).to_str().unwrap().to_owned();
    for (argument, end) in [
        ("notes.txt", "key"),
        ("./notes.txt", "key"),
        ("chain", "key"),
        ("dir/", "dir"),
        // Up from where the link leads.
        ("dir/../key", "key"),
        ("back/../notes.txt", "key"),
        ("new", "new"),
        ("dir/new/new", "dir/new/new"),
        // Many programs tidy a path up before they use it.
        ("missing/../notes.txt", "key"),
    ] {
        let end = Ok(vec![home.join(end)]);
        assert_eq!(find(argument, "workspace"), end, "{argument}");
        assert_eq!(find(&absolute(argument), "empty"), end, "{argument}");
        assert_eq!(find(&format!("-f={argument}"), "workspace"), end);
        // Nothing of that name lies there.
        assert_eq!(find(argument, "empty"), Ok(vec![]), "{argument}");
        // Two names above an empty directory lies the directory in which all are made.
        let up = format!("../../../../ws/{argument}");
        assert_eq!(find(&up, "empty"), end, "{argument}");
    }
    let text = "x".repeat(4096);
    let path = "x/".repeat(2048);
    for argument in [
        "",
        ".",
        "/",
        "plain",
        "missing",
        "inside",
        "back/tool",
        "/etc/hosts",
        &text,
        &path,
    ] {
        assert_eq!(find(argument, "workspace"), Ok(vec![]), "{argument}");
    }
    let mut refused = vec!["circle"];
    if cfg!(target_os = "linux") {
        // This process has another working directory than the command.
        symlink("/proc/self/cwd/../home/key", ws.join("own")).unwrap();
        refused.extend(["/proc/self/cwd/notes.txt", "own"]);
    }
    for argument in refused {
        let refused = Err(Refusal::WayOut(2));
        assert_eq!(find(argument, "workspace"), refused, "{argument}");
    }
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
        symlink(to, outer.host(&format!("bin/{name}"))).unwrap();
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
    symlink("/bin/echo", outer.host("ws/bin/out")).unwrap();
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
    symlink("cellar/tool/bin", outer.host("opt")).unwrap();
    symlink(outer.host("opt/../real"), outer.host("absolute")).unwrap();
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
        symlink("other", &link).unwrap();
    };
    let workspace = outer.host("ws");
    let exchange_workspace = || {
        fs::rename(&workspace, outer.host("moved")).unwrap();
        fs::create_dir_all(workspace.join("bin")).unwrap();
    };
    let link_workspace = || {
        fs::remove_dir_all(&workspace).unwrap();
        symlink("moved", &workspace).unwrap();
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

/// What the user read about `one two` is no longer so.
#[tokio::test]
async fn cp01_argument_that_leads_elsewhere_than_the_question_said_is_used() {
    let outer = Outer::new("command-led", at_once);
    install(&outer);
    let commands = Arc::new(commands(&outer.directory()));
    let body = BODY.replace("empty", "workspace");
    let request = Request::parse(body.as_bytes()).unwrap();
    let argument = outer.host("ws/one two");
    for to in [Some("home/a"), Some("home/b"), None] {
        let approved = granted(commands.find(&request).unwrap());
        drop(fs::remove_file(&argument));
        if let Some(to) = to {
            symlink(outer.host(to), &argument).unwrap();
        }
        let (_stop, stopped) = oneshot::channel();
        let run = Arc::clone(&commands).carry_out(approved, request.clone(), stopped);
        let ended = run.await;
        assert_eq!(ended.outcome, Some(rules::Outcome::Failed));
        let reason = "no longer what the user approved";
        assert!(ended.report.contains(reason), "{to:?}: {}", ended.report);
    }
    assert_eq!((outer.ran(), outer.left()), (String::new(), 0));
}

/// Whoever stops the work hears at once that nothing starts any more.
#[tokio::test]
async fn cp08_command_starts_after_it_was_stopped() {
    let outer = Outer::new("command-stopped", at_once);
    let commands = Arc::new(commands(&outer.directory()));
    program(&outer.host("bin/tool"), "exit 0");
    let request = Request::parse(BODY.as_bytes()).unwrap();
    let approved = granted(commands.find(&request).unwrap());
    let (stop, stopped) = oneshot::channel();
    stop.send(Stop::Aborted).unwrap();
    let first = Arc::clone(&commands).carry_out(approved, request.clone(), stopped);
    let ended = first.await;
    assert_eq!(ended.outcome, Some(rules::Outcome::Failed));
    assert!(ended.report.contains("was not run"), "{}", ended.report);
    // Nobody is there any more who could stop it.
    let approved = granted(commands.find(&request).unwrap());
    let (stop, stopped) = oneshot::channel();
    drop(stop);
    let ended = commands.carry_out(approved, request, stopped).await;
    assert_eq!(ended.outcome, Some(rules::Outcome::Failed));
    assert_eq!((outer.ran(), outer.left()), (String::new(), 0));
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
