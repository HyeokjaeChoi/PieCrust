//! `piecrust acp` as an editor starts it, with the real session process, the real sandbox and the
//! real pi. Only the home, the key, the model and the editor are made up.
#![cfg(unix)]
#![expect(
    clippy::unwrap_used,
    clippy::disallowed_methods,
    reason = "clippy exempts test functions, but not the helpers they share. The test is the \
              editor around the program"
)]

use std::error::Error;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::{Duration, Instant};

use piecrust_client::approval::{Answer, Event as Approval};
use piecrust_client::{Command as Ask, Open, Update, connect};
use piecrust_testkit::{Block, RealHome, Reply};
use serde_json::{Value, json};

type Tried = Result<(), Box<dyn Error>>;

/// No test waits longer for anything. Shorter than what `nextest` gives a test, which then says
/// where it was.
const PATIENCE: Duration = Duration::from_secs(60);

/// One pixel, in base64.
const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

fn bash(command: &str) -> Reply {
    Reply::Message(vec![Block::tool(
        "bash",
        json!({ "command": command }).to_string(),
    )])
}

fn says(words: &'static str) -> Reply {
    Reply::Message(vec![Block::Text(words)])
}

struct Editor {
    child: Child,
    /// `None` once it is closed.
    stdin: Option<ChildStdin>,
    /// Every line of stdout. One that is no message of the protocol fails the test.
    heard: Receiver<String>,
    requests: u64,
}

impl Editor {
    fn start(home: &RealHome) -> std::io::Result<Self> {
        let mut child = Command::new(home.product("piecrust")?)
            .arg("acp")
            // An editor starts it anywhere.
            .current_dir("/")
            .env("HOME", home.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let (tell, heard) = channel();
        thread::spawn(move || {
            for line in stdout.lines() {
                drop(tell.send(line.unwrap()));
            }
        });
        let stdin = child.stdin.take();
        Ok(Self {
            child,
            stdin,
            heard,
            requests: 0,
        })
    }

    /// One that has said hello.
    fn greeted(home: &RealHome) -> std::io::Result<Self> {
        let mut editor = Self::start(home)?;
        let hello = json!({ "protocolVersion": 1, "clientCapabilities": {} });
        let answer = editor.ask("initialize", hello).1.unwrap();
        assert_eq!(answer["protocolVersion"], 1);
        Ok(editor)
    }

    fn write(&mut self, line: &str) {
        let stdin = self.stdin.as_mut().unwrap();
        stdin.write_all(format!("{line}\n").as_bytes()).unwrap();
    }

    fn tell(&mut self, method: &str, params: Value) {
        self.write(&json!({ "jsonrpc": "2.0", "method": method, "params": params }).to_string());
    }

    /// Asks, and does not wait.
    fn request(&mut self, method: &str, params: Value) -> u64 {
        self.requests += 1;
        let id = self.requests;
        let request = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        self.write(&request.to_string());
        id
    }

    fn hear(&self) -> Value {
        let line = self.heard.recv_timeout(PATIENCE).unwrap();
        // For whoever reads why a test has failed.
        drop(writeln!(std::io::stderr(), "{line}"));
        let message: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(message["jsonrpc"], "2.0", "{line}");
        let method = &message["method"];
        assert!(method.is_null() || method == "session/update", "{line}");
        message
    }

    /// The updates until the answer to this request, and the answer.
    fn answer(&self, id: u64) -> (Vec<Value>, Result<Value, Value>) {
        let mut updates = Vec::new();
        loop {
            let mut message = self.hear();
            if !message["method"].is_null() {
                updates.push(message["params"]["update"].take());
            } else {
                assert_eq!(message["id"], id, "{message}");
                let error = message["error"].take();
                let failed = !error.is_null();
                return (
                    updates,
                    if failed {
                        Err(error)
                    } else {
                        Ok(message["result"].take())
                    },
                );
            }
        }
    }

    fn ask(&mut self, method: &str, params: Value) -> (Vec<Value>, Result<Value, Value>) {
        let id = self.request(method, params);
        self.answer(id)
    }

    /// The code and the words of the refusal.
    fn refused(&mut self, method: &str, params: Value) -> (i64, String) {
        let error = self.ask(method, params).1.unwrap_err();
        let words = error["message"].as_str().unwrap();
        assert!(words.starts_with("◈ PieCrust: "), "{words}");
        (error["code"].as_i64().unwrap(), words.to_owned())
    }

    /// The answer to this prompt, once the session has come to rest.
    fn prompted(&mut self, session: &str, text: &str) -> (Vec<Value>, Result<Value, Value>) {
        loop {
            match self.ask("session/prompt", prompt(session, text)) {
                (_, Err(error)) if error["message"].as_str().unwrap().contains("다른 화면") => {
                    thread::sleep(Duration::from_millis(50));
                }
                answer => return answer,
            }
        }
    }

    /// A new session in the workspace.
    fn session(&mut self, home: &RealHome) -> String {
        let new = json!({ "cwd": home.workspace(), "mcpServers": [] });
        let answer = self.ask("session/new", new).1.unwrap();
        answer["sessionId"].as_str().unwrap().to_owned()
    }

    fn until(&self, what: &str, holds: impl Fn(&Value) -> bool) -> Value {
        let until = Instant::now() + PATIENCE;
        loop {
            assert!(Instant::now() < until, "{what}");
            let mut message = self.hear();
            assert!(!message["method"].is_null(), "{what}: {message}");
            let update = message["params"]["update"].take();
            if holds(&update) {
                return update;
            }
        }
    }

    /// Until the agent has said this. It comes in as many pieces as it likes; `said` are the first.
    fn until_said(&self, mut said: String, words: &str) {
        while !said.contains(words) {
            let more = self.until(words, |it| it["sessionUpdate"] == "agent_message_chunk");
            said += more["content"]["text"].as_str().unwrap();
        }
    }

    /// Closes its stdin, as an editor does. Nothing was on stderr.
    fn leaves(mut self) {
        self.stdin = None;
        let until = Instant::now() + PATIENCE;
        let status = loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                break status;
            }
            assert!(Instant::now() < until, "it does not end");
            thread::sleep(Duration::from_millis(20));
        };
        let mut said = String::new();
        let stderr = self.child.stderr.as_mut().unwrap();
        stderr.read_to_string(&mut said).unwrap();
        assert_eq!((status.code(), said.as_str()), (Some(0), ""));
    }
}

impl Drop for Editor {
    fn drop(&mut self) {
        drop(self.child.kill());
        drop(self.child.wait());
    }
}

fn prompt(session: &str, text: &str) -> Value {
    json!({ "sessionId": session, "prompt": [{ "type": "text", "text": text }] })
}

/// All text of one kind of chunk.
fn text(updates: &[Value], kind: &str) -> String {
    let chunks = updates.iter().filter(|it| it["sessionUpdate"] == kind);
    chunks
        .map(|it| it["content"]["text"].as_str().unwrap())
        .collect()
}

fn until(what: &str, mut holds: impl FnMut() -> bool) {
    let until = Instant::now() + PATIENCE;
    while !holds() {
        assert!(Instant::now() < until, "{what}");
        thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn cp28_editor_does_not_get_the_conversation_it_has_opened() -> Tried {
    let todo = r#"{"steps":[{"text":"하나","state":"in_progress"}]}"#;
    let home = RealHome::new([
        Reply::Message(vec![
            Block::Thinking("생각"),
            Block::Text("돌려 볼게요"),
            Block::tool("bash", r#"{"command":"echo $((40+2))"}"#),
            Block::tool("todo", todo),
        ]),
        says("답은 마흔둘"),
        says("이어서 한 답"),
        says("또 한 답"),
    ])?;
    let Some(home) = home else { return Ok(()) };
    let mut editor = Editor::greeted(&home)?;
    let new = json!({
        "cwd": home.workspace(),
        "mcpServers": [{ "name": "x", "command": "/x", "args": [], "env": [{ "name": "K", "value": "geheim" }] }],
    });
    let id = editor.request("session/new", new);
    let (before, answer) = editor.answer(id);
    assert_eq!(before, [] as [Value; 0], "nobody knows its name yet");
    let answer = answer.unwrap();
    assert_eq!(answer["modes"]["currentModeId"], "normal");
    let session = answer["sessionId"].as_str().unwrap().to_owned();
    let ignored = editor.until("the server is not used", |update| {
        update["content"]["text"]
            .as_str()
            .is_some_and(|text| text.contains("mcp.toml"))
    });
    let ignored = ignored.to_string();
    assert!(
        ignored.contains("서버 1개") && !ignored.contains("geheim"),
        "{ignored}"
    );

    let (updates, end) = editor.ask("session/prompt", prompt(&session, "◈ [6]: 곱하기 7은?"));
    assert_eq!(end.unwrap()["stopReason"], "end_turn");
    assert_eq!(text(&updates, "agent_thought_chunk"), "생각");
    let said = text(&updates, "agent_message_chunk");
    assert!(
        said.contains("돌려 볼게요") && said.ends_with("답은 마흔둘"),
        "{said}"
    );
    assert_eq!(
        text(&updates, "user_message_chunk"),
        "",
        "the editor has it already"
    );
    let call = updates
        .iter()
        .find(|it| it["sessionUpdate"] == "tool_call")
        .unwrap();
    let of_call = |it: &&Value| it["toolCallId"] == call["toolCallId"];
    let calls: Vec<_> = updates.iter().filter(of_call).collect();
    let last =
        |name: &str| calls.iter().rev().find(|it| !it[name].is_null()).unwrap()[name].clone();
    assert_eq!(
        (last("status"), last("kind")),
        ("completed".into(), "execute".into())
    );
    assert_eq!(last("title"), "`bash: echo $((40+2))`");
    let output = last("content")[0]["content"]["text"].to_string();
    assert!(output.contains("42"), "{output}");
    let plan = updates
        .iter()
        .rfind(|it| it["sessionUpdate"] == "plan")
        .unwrap();
    assert_eq!(plan["entries"][0]["content"], "하나");
    assert_eq!(plan["entries"][0]["status"], "in_progress");

    let answer = editor
        .ask("session/close", json!({ "sessionId": session }))
        .1;
    assert_eq!(answer, Ok(json!({})));
    assert_eq!(
        editor.refused("session/prompt", prompt(&session, "x")).0,
        -32002
    );
    let list = json!({ "cwd": home.workspace() });
    let list = editor.ask("session/list", list).1.unwrap();
    let [entry] = &list["sessions"].as_array().unwrap()[..] else {
        panic!("{list}");
    };
    assert_eq!(
        (&entry["sessionId"], &entry["title"]),
        (&json!(session), &r"◇ [6]\: 곱하기 7은?".into())
    );
    assert_eq!(entry["cwd"], json!(home.workspace()));
    let elsewhere = editor
        .ask("session/list", json!({ "cwd": "/usr" }))
        .1
        .unwrap();
    assert_eq!(elsewhere["sessions"], json!([]));

    // Another editor, later: it is told all of it before the answer, and the model knows it too.
    editor.leaves();
    let mut editor = Editor::greeted(&home)?;
    let load = json!({ "sessionId": session, "cwd": entry["cwd"], "mcpServers": [] });
    let (updates, answer) = editor.ask("session/load", load.clone());
    assert_eq!(answer.unwrap()["modes"]["currentModeId"], "normal");
    assert_eq!(text(&updates, "user_message_chunk"), r"◇ [6]\: 곱하기 7은?");
    assert!(text(&updates, "agent_message_chunk").ends_with("답은 마흔둘"));
    let (_, end) = editor.ask("session/prompt", prompt(&session, "더?"));
    assert_eq!(end.unwrap()["stopReason"], "end_turn");
    let asked = home.model.requests().pop().unwrap().body.to_string();
    assert!(
        asked.contains("[6]: 곱하기 7은?") && asked.contains("더?"),
        "{asked}"
    );
    // One that is refused changes nothing.
    let mut elsewhere = load.clone();
    elsewhere["cwd"] = json!("/usr");
    assert_eq!(editor.refused("session/load", elsewhere).0, -32602);
    let mode = json!({ "sessionId": session, "modeId": "normal" });
    assert_eq!(editor.ask("session/set_mode", mode).1, Ok(json!({})));
    // Once more on the same connection.
    let (updates, _) = editor.ask("session/load", load);
    let words = text(&updates, "user_message_chunk");
    assert_eq!(words, r"◇ [6]\: 곱하기 7은?더?");
    // The one before is gone. It would tell this prompt as that of another screen.
    let (updates, end) = editor.prompted(&session, "또?");
    assert_eq!(end.unwrap()["stopReason"], "end_turn");
    assert_eq!(text(&updates, "user_message_chunk"), "");
    editor.leaves();
    Ok(())
}

#[test]
fn cp28_editor_approves_something() -> Tried {
    let push = || bash("git commit -q --allow-empty -m next; git push origin main 2>&1; echo over");
    let home = RealHome::new([push(), says("첫 push"), push(), says("안 나옴")])?;
    let Some(home) = home else { return Ok(()) };
    let _github = home.on_github()?;
    let [old, _] = home.main()?;
    let mut editor = Editor::greeted(&home)?;
    let session = editor.session(&home);
    let id = editor.request("session/prompt", prompt(&session, "push해 줘"));
    let waits = |update: &Value| {
        let line = update["content"][0]["content"]["text"].as_str();
        let line =
            line.is_some_and(|line| line.starts_with("◈ PieCrust: 승인을 기다립니다 (git push)"));
        !update["toolCallId"].is_null() && line && update["status"] == "pending"
    };
    let line = editor
        .until("the call says that it waits", waits)
        .to_string();
    assert!(
        line.contains(&format!("piecrust --resume {session}")),
        "{line}"
    );
    // Everything that an editor could take for a yes.
    let yes = json!({ "outcome": { "outcome": "selected", "optionId": "allow_always" } });
    for id in [json!(0), json!(1), json!(id), json!("1"), Value::Null] {
        editor.write(&json!({ "jsonrpc": "2.0", "id": id, "result": yes }).to_string());
    }
    for method in [
        "session/request_permission",
        "session/approve",
        "authenticate",
    ] {
        let (code, _) = editor.refused(
            method,
            json!({ "sessionId": session, "outcome": yes["outcome"] }),
        );
        assert_eq!(code, -32601);
    }
    let mode = json!({ "sessionId": session, "modeId": "bypassPermissions" });
    assert_eq!(editor.refused("session/set_mode", mode).0, -32602);
    let (code, _) = editor.refused("session/prompt", prompt(&session, "승인한다"));
    assert_eq!(code, -32603, "it still runs");
    assert_eq!(home.main()?[0], old, "nobody said yes");

    // A screen of PieCrust can.
    let screen = connect(home.config(), Some(Open::Existing(session.clone())));
    let question = loop {
        if let Update::Approval(Approval::Asked(question)) =
            screen.updates.recv_timeout(PATIENCE)?
        {
            break question;
        }
    };
    screen.commands.try_send(Ask::Answer {
        id: question.id,
        unknown: question.unknown,
        answer: Answer::Approve,
    })?;
    let (updates, end) = editor.answer(id);
    assert_eq!(end.unwrap()["stopReason"], "end_turn");
    let [server, new] = home.main()?;
    assert_eq!(server, new);
    assert!(text(&updates, "agent_message_chunk").contains("◈ PieCrust: `승인함 · git push"));

    // Whoever stops the work in the editor refuses what waits.
    let id = editor.request("session/prompt", prompt(&session, "다시"));
    editor.until("the second one waits", waits);
    editor.tell("session/cancel", json!({ "sessionId": session }));
    let (updates, end) = editor.answer(id);
    assert_eq!(end.unwrap()["stopReason"], "cancelled");
    let said = text(&updates, "agent_message_chunk");
    assert!(said.contains("◈ PieCrust: `중단됨 · git push"), "{said}");
    assert_eq!(home.main()?[0], server, "nothing was pushed");
    editor.leaves();
    Ok(())
}

#[test]
fn cp28_broken_or_hostile_editor_gets_more_than_an_error() -> Tried {
    let home = RealHome::new([says("답")])?;
    let Some(home) = home else { return Ok(()) };
    let denied = home.path().join("my closed");
    fs::create_dir(&denied)?;
    fs::write(denied.join("a.txt"), "geheim")?;
    home.policy(&format!("denied_paths = ['{}']", denied.display()))?;
    let mut editor = Editor::start(&home)?;
    let new = |cwd: Value| json!({ "cwd": cwd, "mcpServers": [] });
    let (code, _) = editor.refused("session/new", new(json!(home.workspace())));
    assert_eq!(code, -32600, "before it has said hello");
    let hello = json!({ "protocolVersion": 7, "clientCapabilities": { "terminal": true } });
    let answer = editor.ask("initialize", hello).1.unwrap();
    assert_eq!(answer["protocolVersion"], 1);

    let code = |editor: &Editor| editor.hear()["error"]["code"].as_i64();
    for (line, expected) in [("{", -32700), ("[]", -32600), ("\u{0}", -32700)] {
        editor.write(line);
        assert_eq!(code(&editor), Some(expected), "{line}");
    }
    editor.write(&"x".repeat((16 << 20) + 1));
    assert_eq!(code(&editor), Some(-32700));
    editor.write("");
    // Without an id nobody could be told, so nothing is done.
    editor.tell("session/new", new(json!(home.workspace())));
    editor.tell("no/such", json!({}));
    let at = |path: &str| json!(home.path().join(path));
    fs::write(home.path().join("file"), "")?;
    for cwd in [
        json!("ws"),
        json!("/"),
        json!(home.path()),
        at("none"),
        at("file"),
        json!(7),
    ] {
        let (code, said) = editor.refused("session/new", new(cwd.clone()));
        assert_eq!(code, -32602, "{cwd}: {said}");
    }
    let mut more = new(json!(home.workspace()));
    more["additionalDirectories"] = json!(["/etc"]);
    assert_eq!(editor.refused("session/new", more).0, -32602);
    assert_eq!(
        editor.refused("session/list", json!({ "cursor": "x" })).0,
        -32602
    );
    let list = editor.ask("session/list", json!({})).1.unwrap();
    assert_eq!(list["sessions"], json!([]), "nothing was opened");
    for id in ["", "../../x", "0123456789abcdef"] {
        let load = json!({ "sessionId": id, "cwd": home.workspace(), "mcpServers": [] });
        let error = editor.ask("session/load", load).1.unwrap_err();
        assert_eq!(
            (&error["code"], &error["data"]["sessionId"]),
            (&(-32002).into(), &id.into())
        );
    }

    let session = editor.session(&home);
    let other = json!({ "sessionId": session, "cwd": "/usr", "mcpServers": [] });
    editor
        .ask("session/close", json!({ "sessionId": session }))
        .1
        .unwrap();
    let list = editor.ask("session/list", json!({})).1.unwrap();
    // One in which nothing was said may not be kept.
    let kept = !list["sessions"].as_array().unwrap().is_empty();
    let expected = if kept { -32602 } else { -32002 };
    assert_eq!(editor.refused("session/load", other).0, expected);

    let session = editor.session(&home);
    fs::write(home.workspace().join(".env"), "KEY=geheim")?;
    let env = home.workspace().join(".env").display().to_string();
    let env = json!({ "uri": format!("file://{env}"), "text": "KEY=geheim" });
    let file = denied.join("a.txt").display().to_string();
    let plus = file.replace('/', "%2F").replace(' ', "+");
    let twice = file.replace('/', "%252F").replace(' ', "%2520");
    let text_of =
        |uri: &str| json!({ "type": "resource", "resource": { "uri": uri, "text": "geheim" } });
    for block in [
        json!({ "type": "resource", "resource": env }),
        text_of(&format!("zed://file{file}")),
        text_of(&format!("zed:///agent/merge-conflict?path={plus}")),
        text_of(&format!("zed:///agent/merge-conflict?path={twice}")),
        json!({ "type": "image", "data": PNG, "mimeType": "image/png", "uri": format!("file://{file}") }),
        json!({ "type": "audio", "data": "", "mimeType": "audio/wav" }),
        json!({ "type": "image", "data": "aGk=", "mimeType": "image/png" }),
    ] {
        let params = json!({ "sessionId": session, "prompt": [block] });
        assert_eq!(
            editor.refused("session/prompt", params).0,
            -32602,
            "{block}"
        );
    }
    let option = json!({ "sessionId": session, "configId": "model", "value": "none" });
    assert_eq!(
        editor.refused("session/set_config_option", option).0,
        -32602
    );
    // The connection has survived all of it, and the model has seen nothing.
    assert_eq!(home.model.requests().len(), 0);
    let blocks = json!([
        { "type": "text", "text": "안녕 " },
        text_of("zed:///agent/diagnostics?include_warnings=true"),
        text_of("https://a.example/home/x"),
    ]);
    let (updates, end) = editor.ask(
        "session/prompt",
        json!({ "sessionId": session, "prompt": blocks }),
    );
    assert_eq!(end.unwrap()["stopReason"], "end_turn");
    assert_eq!(text(&updates, "agent_message_chunk"), "답");
    editor.leaves();
    Ok(())
}

#[test]
fn cp28_work_stops_or_is_lost_with_the_editor() -> Tried {
    // It leaves in the middle of the first run, and dies in the middle of the second.
    let run = |name| {
        bash(match name {
            1 => "touch running1; while [ ! -e go1 ]; do sleep 0.1; done; touch done1",
            _ => "touch running2; while [ ! -e go2 ]; do sleep 0.1; done; touch done2",
        })
    };
    let home = RealHome::new([run(1), says("첫 답"), run(2), says("끝까지 한 답")])?;
    let Some(home) = home else { return Ok(()) };
    let file = |name: &str, run: usize| home.workspace().join(format!("{name}{run}"));
    for (run, answer) in [(1, "첫 답"), (2, "끝까지 한 답")] {
        let mut editor = Editor::greeted(&home)?;
        let session = editor.session(&home);
        if run == 1 {
            // At once, with much still on its way.
            let large = json!({ "uri": "zed:///large", "text": "x".repeat(2 << 20) });
            let blocks = json!([
                { "type": "text", "text": "오래 걸리는 일" },
                { "type": "resource", "resource": large },
            ]);
            let params = json!({ "sessionId": session, "prompt": blocks });
            editor.request("session/prompt", params);
            editor.leaves();
            until("the command runs", || file("running", run).exists());
        } else {
            editor.request("session/prompt", prompt(&session, "오래 걸리는 일"));
            until("the command runs", || file("running", run).exists());
            editor.child.kill()?;
            editor.child.wait()?;
        }
        fs::write(file("go", run), "")?;
        until("the command ends", || file("done", run).exists());
        until("the model is told", || home.model.unused() == 4 - 2 * run);
        // The session is where the editor would look for it.
        let mut editor = Editor::greeted(&home)?;
        let load = json!({ "sessionId": session, "cwd": home.workspace(), "mcpServers": [] });
        let (updates, opened) = editor.ask("session/load", load);
        opened.unwrap();
        editor.until_said(text(&updates, "agent_message_chunk"), answer);
        editor.leaves();
    }
    Ok(())
}

#[test]
fn cp28_two_editors_in_one_session_show_different_conversations() -> Tried {
    let home = RealHome::new([
        bash("touch running; while [ ! -e go ]; do sleep 0.1; done"),
        says("같은 답"),
        says("둘째 답"),
    ])?;
    let Some(home) = home else { return Ok(()) };
    let mut one = Editor::greeted(&home)?;
    let session = one.session(&home);
    let mut two = Editor::greeted(&home)?;
    let load = json!({ "sessionId": session, "cwd": home.workspace(), "mcpServers": [] });
    // Known to the list once something was said in it.
    let id = one.request("session/prompt", prompt(&session, "하나"));
    until("the command runs", || {
        home.workspace().join("running").exists()
    });
    let (updates, answer) = two.ask("session/load", load.clone());
    answer.unwrap();
    assert_eq!(text(&updates, "user_message_chunk"), "하나");
    let (code, said) = two.refused("session/prompt", prompt(&session, "둘"));
    assert!(code == -32603 && said.contains("다른 화면"), "{said}");
    // What it did not start it does not stop, not even by closing.
    two.tell("session/cancel", json!({ "sessionId": session }));
    let close = json!({ "sessionId": session });
    assert_eq!(two.ask("session/close", close).1, Ok(json!({})));
    two.ask("session/load", load).1.unwrap();
    fs::write(home.workspace().join("go"), "")?;
    let (updates, end) = one.answer(id);
    assert_eq!(end.unwrap()["stopReason"], "end_turn");
    assert!(text(&updates, "agent_message_chunk").ends_with("같은 답"));
    two.until_said(String::new(), "같은 답");
    // Now it may, once it has heard of the end too, and the first one sees whose words these are.
    let (updates, end) = two.prompted(&session, "둘");
    assert_eq!(end.unwrap()["stopReason"], "end_turn");
    assert_eq!(text(&updates, "user_message_chunk"), "");
    one.until("the prompt of the other", |update| {
        update["sessionUpdate"] == "user_message_chunk" && update["content"]["text"] == "둘"
    });
    one.until_said(String::new(), "둘째 답");
    one.leaves();
    two.leaves();
    Ok(())
}

#[test]
fn cp28_work_of_a_session_that_the_editor_has_closed_goes_on() -> Tried {
    let home = RealHome::new([
        bash("touch running; while [ ! -e go ]; do sleep 0.1; done; touch done"),
        says("둘째 답"),
    ])?;
    let Some(home) = home else { return Ok(()) };
    let mut editor = Editor::greeted(&home)?;
    let session = editor.session(&home);
    let id = editor.request("session/prompt", prompt(&session, "하나"));
    let file = |name: &str| home.workspace().join(name);
    until("the command runs", || file("running").exists());
    let close = editor.request("session/close", json!({ "sessionId": session }));
    assert_eq!(editor.answer(id).1.unwrap()["stopReason"], "cancelled");
    assert_eq!(editor.answer(close).1, Ok(json!({})));
    let load = json!({ "sessionId": session, "cwd": home.workspace(), "mcpServers": [] });
    editor.ask("session/load", load).1.unwrap();
    let (updates, _) = editor.prompted(&session, "둘");
    assert!(text(&updates, "agent_message_chunk").ends_with("둘째 답"));
    // Nobody is there who waits for it.
    fs::write(file("go"), "")?;
    thread::sleep(Duration::from_secs(1));
    assert!(!file("done").exists());
    editor.leaves();
    Ok(())
}

#[test]
fn cp28_choice_or_file_of_the_editor_does_not_reach_the_model() -> Tried {
    let question = r#"{"question":"어느 것?","choices":["하나","둘"]}"#;
    let home = RealHome::new([
        says("봤습니다"),
        Reply::Message(vec![Block::tool("ask_user", question)]),
        says("어느 것? 하나, 둘"),
        Reply::Message(vec![Block::tool("propose_plan", r#"{"plan":"1. 고친다"}"#)]),
        Reply::Error(400, "invalid_request_error"),
    ])?;
    let Some(home) = home else { return Ok(()) };
    let mut editor = Editor::greeted(&home)?;
    let new = json!({ "cwd": home.workspace(), "mcpServers": [] });
    let answer = editor.ask("session/new", new).1.unwrap();
    let session = answer["sessionId"].as_str().unwrap().to_owned();
    let find = |options: &Value, id: &str| {
        let options = options.as_array().unwrap().iter();
        options
            .clone()
            .find(|option| option["id"] == id)
            .unwrap()
            .clone()
    };
    let model = find(&answer["configOptions"], "model");
    let offers = model["options"].as_array().unwrap();
    let other = offers
        .iter()
        .find(|offer| offer["value"] != model["currentValue"]);
    let other = other.unwrap()["value"].clone();
    let set =
        |id: &str, value: &Value| json!({ "sessionId": session, "configId": id, "value": value });
    let (_, answer) = editor.ask("session/set_config_option", set("model", &other));
    let options = answer.unwrap()["configOptions"].take();
    assert_eq!(find(&options, "model")["currentValue"], other);
    let effort = find(&options, "effort");
    let offers = effort["options"].as_array().unwrap();
    let less = offers
        .iter()
        .find(|offer| offer["value"] != effort["currentValue"]);
    let less = less.unwrap()["value"].clone();
    let (_, answer) = editor.ask("session/set_config_option", set("effort", &less));
    assert_eq!(
        find(&answer.unwrap()["configOptions"], "effort")["currentValue"],
        less
    );

    // A picture, and the lines that the user has selected.
    let uri = format!("file://{}/src/a.rs#L1:2", home.workspace().display());
    let blocks = json!([
        { "type": "text", "text": "봐 " },
        { "type": "resource", "resource": { "uri": uri, "text": "fn chosen() {}" } },
        { "type": "image", "data": PNG, "mimeType": "image/png" },
    ]);
    let (_, end) = editor.ask(
        "session/prompt",
        json!({ "sessionId": session, "prompt": blocks }),
    );
    assert_eq!(end.unwrap()["stopReason"], "end_turn");
    let asked = home.model.requests().pop().unwrap().body;
    assert!(
        other
            .as_str()
            .unwrap()
            .ends_with(asked["model"].as_str().unwrap()),
        "{other}"
    );
    let asked = asked.to_string();
    assert!(
        asked.contains("src/a.rs#L1:2") && asked.contains(PNG),
        "{asked}"
    );
    assert!(
        asked.contains("첨부한 파일") && asked.contains("a.rs"),
        "{asked}"
    );

    // A question of the model goes back to it, because nobody could answer it here.
    let (updates, end) = editor.ask("session/prompt", prompt(&session, "골라"));
    assert_eq!(end.unwrap()["stopReason"], "end_turn");
    let said = text(&updates, "agent_message_chunk");
    assert!(
        said.contains("◈ PieCrust: 에이전트의 질문을") && said.ends_with("어느 것? 하나, 둘"),
        "{said}"
    );
    let asked = home.model.requests().pop().unwrap().body.to_string();
    assert!(asked.contains("their editor shows no questions"), "{asked}");

    let mode = json!({ "sessionId": session, "modeId": "plan" });
    let (updates, answer) = editor.ask("session/set_mode", mode);
    assert_eq!(answer, Ok(json!({})));
    let told = |kind: &str| updates.iter().any(|update| update["sessionUpdate"] == kind);
    assert!(
        told("current_mode_update") && told("config_option_update"),
        "{updates:?}"
    );
    let (updates, end) = editor.ask("session/prompt", prompt(&session, "계획해"));
    assert_eq!(end.unwrap()["stopReason"], "end_turn");
    let asked = home.model.requests().pop().unwrap().body.to_string();
    assert!(asked.contains("Plan mode is on"), "{asked}");
    let said = text(&updates, "agent_message_chunk");
    assert!(
        said.contains("계획을 냈습니다") && said.ends_with("1. 고친다"),
        "{said}"
    );

    // No end of a turn stands for a model that did not answer.
    let (code, said) = editor.refused("session/prompt", prompt(&session, "실패"));
    assert_eq!(code, -32603);
    assert!(said.contains("끝까지 하지 못했습니다"), "{said}");
    editor.leaves();
    Ok(())
}
