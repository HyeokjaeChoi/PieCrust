//! CP-09 against the installed pi 1.10.0: real process, real HTTP, a scripted model.
//!
//! No sandbox, so pi gets an empty home, a dummy key and a proxy address where nobody listens. Only
//! the fake model on loopback can be reached. Windows follows in M4 with its own process handling.
#![cfg(unix)]
#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "clippy exempts test functions, but not the helpers they share"
)]

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, sync_channel};
use std::time::Duration;
use std::{fs, thread};

use piecrust_core::status::{Order, Question};
use piecrust_core::{Effect, Event, Item, Session, Turn, step};
use piecrust_pi::{Decoder, encode};
use piecrust_policy::cost::Rules;
use piecrust_policy::llm;
use piecrust_policy::makers::{self, FOR_PI, MAKERS, Way};
use piecrust_testkit::{Block, FakeAnthropic, Reply};
use serde_json::{Value, json};

const PATIENCE: Duration = Duration::from_secs(30);

/// An extension that uses everything pi forwards from one, and writes to stdout by itself.
const EXTENSION: &str = r#"
import { writeSync } from "node:fs";
export default function (pi) {
  pi.registerCommand("ask", { description: "", handler: async (_args, ctx) => {
    const answers = [
      await ctx.ui.confirm("Sure?", "really"),
      await ctx.ui.input("Name?"),
      await ctx.ui.select("Which?", ["a", "b"]),
    ];
    ctx.ui.setStatus("key", "status");
    ctx.ui.notify("answers: " + JSON.stringify(answers));
  } });
  pi.registerCommand("break", { description: "", handler: async () => {
    writeSync(1, "not a record\n");
    throw new Error("boom");
  } });
  pi.registerCommand("tools", { description: "", handler: async () => {
    pi.registerTool({
      name: "late", label: "Late", description: "comes later",
      parameters: { type: "object", properties: {} },
      execute: async () => ({ content: [{ type: "text", text: "done" }], details: {} }),
    });
    pi.setActiveTools(["read", "bash", "late"]);
  } });
  pi.on("before_agent_start", async ({ prompt }) => {
    if (prompt === "slow") await new Promise((done) => setTimeout(done, 500));
  });
}
"#;

struct Pi {
    child: Child,
    stdin: ChildStdin,
    output: Receiver<Vec<u8>>,
    decoder: Decoder,
    session: Session,
    rejected: Vec<String>,
}

impl Pi {
    fn start(name: &str, model: &FakeAnthropic) -> Self {
        let root = Self::prepare(name, model);
        Self::run(&root, "claude-sonnet-4-6", &["--thinking", "low"])
    }

    /// The directories and settings of a pi that has not run yet.
    fn prepare(name: &str, model: &FakeAnthropic) -> PathBuf {
        let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
        if root.exists() {
            fs::remove_dir_all(&root).unwrap();
        }
        for dir in ["home", "tmp", "work", "agent/prompts"] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        // As the session writes it.
        let mut providers: Value = serde_json::from_str(FOR_PI).unwrap();
        for maker in MAKERS {
            providers[maker.id]["baseUrl"] = json!(model.base_url());
            providers[maker.id]["apiKey"] = json!("dummy");
        }
        let models = json!({ "providers": providers }).to_string();
        fs::write(root.join("agent/models.json"), models).unwrap();
        fs::write(
            root.join("agent/settings.json"),
            r#"{"retry":{"enabled":true,"maxRetries":1,"baseDelayMs":1},"compaction":{"keepRecentTokens":1}}"#,
        )
        .unwrap();
        let prompt = "---\ndescription: says hello\n---\nSay hello to $1.";
        fs::write(root.join("agent/prompts/greet.md"), prompt).unwrap();
        fs::write(root.join("extension.ts"), EXTENSION).unwrap();
        root
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "the test itself starts pi, with a cleared environment"
    )]
    fn run(root: &Path, model: &str, arguments: &[&str]) -> Self {
        let cli = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/pi-extension/node_modules")
            .join("@earendil-works/pi-coding-agent/dist/bundle/cli.js");
        assert!(
            cli.exists(),
            "pi is not installed. Run: corepack enable; pnpm install --frozen-lockfile --prod"
        );
        let mut child = Command::new("node")
            .arg(cli)
            .args([
                "--mode",
                "rpc",
                "--offline",
                "--no-approve",
                "--no-extensions",
            ])
            .args(["--provider", makers::of(model).unwrap().id])
            .args(["--model", model])
            .args(arguments)
            .arg("--extension")
            .arg(root.join("extension.ts"))
            .arg("--agent-dir")
            .arg(root.join("agent"))
            .arg("--session-dir")
            .arg(root.join("sessions"))
            .current_dir(root.join("work"))
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("HOME", root.join("home"))
            .env("TMPDIR", root.join("tmp"))
            .env("PI_OFFLINE", "1")
            .env("HTTPS_PROXY", "http://127.0.0.1:9")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("Node 22.19 or newer must be on PATH");
        let stdin = child.stdin.take().unwrap();
        let mut stdout = child.stdout.take().unwrap();
        let (sender, output) = sync_channel(64);
        thread::spawn(move || {
            let mut buffer = vec![0; 8192];
            while let Ok(count @ 1..) = stdout.read(&mut buffer) {
                if sender.send(buffer[..count].to_vec()).is_err() {
                    break;
                }
            }
        });
        Self {
            child,
            stdin,
            output,
            decoder: Decoder::default(),
            session: Session::default(),
            rejected: Vec::new(),
        }
    }

    /// What the session process will do: apply the event and send what follows from it.
    fn apply(&mut self, event: Event) {
        for effect in step(&mut self.session, event) {
            self.stdin.write_all(&encode(&effect)).unwrap();
        }
    }

    fn submit(&mut self, text: &str) {
        self.apply(Event::Submit(text.into()));
    }

    fn until(&mut self, what: &str, done: impl Fn(&Session) -> bool) {
        while !done(&self.session) {
            let Ok(bytes) = self.output.recv_timeout(PATIENCE) else {
                panic!("{what} never came: {:#?}", self.session);
            };
            for record in self.decoder.feed(&bytes) {
                match record {
                    Ok(event) => self.apply(event),
                    Err(rejected) => self.rejected.push(rejected.to_string()),
                }
            }
        }
    }

    fn until_idle(&mut self) {
        self.until("idle", |session| session.turn() == Turn::Idle);
    }

    fn lines(&self) -> Vec<String> {
        let line = |item: &Item| match item {
            Item::User(text) => format!("> {}", text.as_str()),
            Item::Answer(text, progress) => format!("{progress:?}: {}", text.as_str()),
            Item::Thinking(text, progress) => format!("{progress:?} thought: {}", text.as_str()),
            Item::Tool(tool) => format!(
                "{} {} {:?}: {}",
                tool.name.as_str(),
                tool.input.as_str(),
                tool.state,
                tool.output.as_str()
            ),
            Item::Dismissed(text) => format!("dismissed: {}", text.as_str()),
            Item::Notice(text) => format!("notice: {}", text.as_str()),
            Item::Problem(text) => format!("problem: {}", text.as_str()),
            Item::HarnessStderr(text) => format!("stderr: {}", text.as_str()),
            Item::Announcement(text) => format!("announcement: {}", text.as_str()),
        };
        self.session
            .transcript()
            .iter()
            .map(|(_, item)| line(item))
            .collect()
    }
}

impl Drop for Pi {
    fn drop(&mut self) {
        // Already gone is fine.
        drop(self.child.kill());
        drop(self.child.wait());
    }
}

#[test]
fn cp09_real_pi_says_something_we_do_not_understand() {
    let model = FakeAnthropic::start([
        Reply::Message(vec![
            Block::Thinking("let me see"),
            Block::Text("I will look. "),
            Block::tool("bash", r#"{"command":"printf 'a\nb'"}"#),
        ]),
        Reply::Message(vec![Block::Text("It says a and b.")]),
        // pi tries once more by itself.
        Reply::Error(529, "overloaded_error"),
        Reply::Message(vec![Block::Text("Back again.")]),
    ])
    .unwrap();
    let mut pi = Pi::start("conversation", &model);
    pi.apply(Event::Ordered(Order::Compact));
    pi.until("refusal", |session| session.status().compacting.is_none());
    let refusal = "problem: 아직 압축할 만큼 대화가 길지 않습니다";
    assert_eq!(pi.lines(), [refusal]);
    pi.submit("look");
    pi.until_idle();
    assert_eq!(
        pi.lines().split_off(1),
        [
            "> look",
            "Complete thought: let me see",
            "Complete: I will look. ",
            "bash {\"command\":\"printf 'a\\nb'\"} Succeeded: a\nb",
            "Complete: It says a and b.",
        ]
    );
    pi.submit("again");
    pi.until_idle();
    let lines = pi.lines().split_off(1);
    assert_eq!(lines[5], "> again");
    assert!(
        lines[6].starts_with("problem: ") && lines[6].contains("overloaded_error"),
        "{lines:?}"
    );
    assert_eq!(lines[7..], ["Complete: Back again."]);
    assert_eq!(pi.rejected, [""; 0]);

    assert_eq!(model.unused(), 0);
    let requests = model.requests();
    assert_eq!(requests.len(), 4);
    assert!(
        requests
            .iter()
            .all(|request| request.header("x-api-key") == Some("dummy"))
    );
    // The result went back to the model.
    assert!(
        requests[1].body["messages"]
            .to_string()
            .contains("tool_result")
    );
}

#[test]
fn cp09_real_pi_works_on_after_an_abort() {
    let model = FakeAnthropic::start([
        Reply::Hang(vec![Block::Text("half an ")]),
        Reply::Message(vec![Block::Text("next")]),
    ])
    .unwrap();
    let mut pi = Pi::start("abort", &model);
    pi.submit("hang");
    pi.until("the first words", |session| {
        session
            .transcript()
            .iter()
            .any(|(_, item)| matches!(item, Item::Answer(text, _) if text.as_str() == "half an "))
    });
    // Queued, so the abort must take it away as well.
    pi.submit("queued");
    pi.apply(Event::Abort);
    pi.until_idle();
    assert!(model.client_left(), "pi kept the request open");
    assert_eq!(pi.lines(), ["> hang", "Cut: half an "]);

    // It also confirms an abort when nothing runs.
    pi.apply(Event::Abort);
    pi.until_idle();
    pi.submit("go on");
    pi.until_idle();
    assert_eq!(pi.lines()[2..], ["> go on", "Complete: next"]);
    assert_eq!(pi.rejected, [""; 0]);
    assert_eq!(model.requests().len(), 2);
}

#[test]
fn issue_127_waiting_words_are_lost_when_pi_answers_a_later_prompt_first() {
    let model = FakeAnthropic::start([Reply::Hang(vec![Block::Text("half an ")])]).unwrap();
    let mut pi = Pi::start("order", &model);
    pi.submit("slow");
    pi.submit("second");
    pi.until("the first words", |session| {
        let last = session.transcript().iter().last();
        matches!(last, Some((_, Item::Answer(text, _))) if text.as_str() == "half an ")
    });
    let back = pi.session.queue().returned_by(&Event::Abort);
    assert_eq!(back, ["second"]);
    pi.apply(Event::Abort);
    pi.until_idle();
    assert_eq!(pi.rejected, [""; 0]);
}

#[test]
fn cp09_real_pi_starts_a_prompt_that_was_aborted_before() {
    // pi may or may not get as far as asking the model.
    let model = FakeAnthropic::start([Reply::Hang(vec![])]).unwrap();
    let mut pi = Pi::start("early-abort", &model);
    pi.submit("never mind");
    pi.apply(Event::Abort);
    pi.until_idle();
    assert!(
        pi.session
            .transcript()
            .iter()
            .all(|(_, item)| !item.is_open())
    );
    // Nothing is left running: the next prompt is answered at once instead of being queued.
    pi.submit("/ask");
    pi.until_idle();
    assert!(
        pi.lines().iter().any(|line| line.starts_with("notice: ")),
        "{:?}",
        pi.lines()
    );
    assert_eq!(pi.rejected, [""; 0]);
}

#[test]
fn cp09_real_pi_waits_for_an_answer_from_nobody() {
    let model = FakeAnthropic::start([]).unwrap();
    let mut pi = Pi::start("extension", &model);
    pi.submit("/ask");
    pi.until_idle();
    assert_eq!(
        pi.lines(),
        [
            "dismissed: Sure?",
            "dismissed: Name?",
            "dismissed: Which?",
            "notice: answers: [false,null,null]",
        ]
    );
    assert_eq!(pi.rejected, [""; 0]);

    // A line of an extension's own is refused, and what pi says after it still arrives.
    pi.submit("/break");
    pi.until_idle();
    let lines = pi.lines();
    assert!(
        lines[4].starts_with("problem: ") && lines[4].ends_with(": boom"),
        "{lines:?}"
    );
    assert_eq!(pi.rejected, ["a line that is not a JSON object"]);
    assert!(model.requests().is_empty());
}

#[test]
fn cp09_real_pi_has_a_command_that_the_menu_does_not_know() {
    let model = FakeAnthropic::start([Reply::Message(vec![Block::Text("Hello.")])]).unwrap();
    let mut pi = Pi::start("commands", &model);
    let question = encode(&Effect::Ask(Question::Commands));
    pi.stdin.write_all(&question).unwrap();
    pi.until("commands", |session| !session.status().commands.is_empty());
    let commands = pi.session.status().commands.iter();
    let mut commands: Vec<_> = commands
        .map(|command| (command.name.as_str(), command.about.as_str()))
        .collect();
    commands.sort_unstable();
    assert_eq!(
        commands,
        [
            ("ask", ""),
            ("break", ""),
            ("greet", "says hello"),
            ("tools", "")
        ]
    );

    // It is sent as it is written, and the model gets what stands for it.
    pi.submit("/greet Ada");
    pi.until_idle();
    let asked = model.requests().pop().unwrap().body.to_string();
    assert!(asked.contains("Say hello to Ada."), "{asked}");
    assert_eq!(pi.rejected, [""; 0]);
}

/// One pixel.
const IMAGE: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

/// A conversation with everything that changes the form of a request, as in
/// `docs/evidence/m0-s4-approvals-push-llm.md`. At its end it goes on with the model `next`.
fn everything(id: &str, next: &str) -> FakeAnthropic {
    let said = || vec![Block::Thinking("Let me see."), Block::Text("Fine.")];
    let calls = |name, input: Value| {
        Reply::Message(vec![
            Block::Thinking("A tool."),
            Block::Redacted,
            Block::tool(name, input.to_string()),
        ])
    };
    let replies = [
        calls(
            "bash",
            json!({"command": format!("echo {IMAGE} | base64 -d > dot.png")}),
        ),
        calls("read", json!({"path": "dot.png"})),
        calls("read", json!({"path": "missing"})),
        Reply::Message(said()),
        Reply::Hang(vec![
            Block::Thinking("Let me see."),
            Block::Text("Halfway."),
        ]),
    ];
    let more = std::iter::repeat_with(|| Reply::Message(said())).take(20);
    let model = FakeAnthropic::start(replies.into_iter().chain(more)).unwrap();
    let root = Pi::prepare(&format!("everything-{id}"), &model);

    let mut pi = Pi::run(&root, id, &[]);
    pi.submit("Use the tools.");
    pi.until_idle();
    pi.submit("Say something.");
    pi.until("answer", |session| {
        let last = session.transcript().iter().last();
        matches!(last, Some((_, Item::Answer(text, _))) if text.as_str() == "Halfway.")
    });
    pi.apply(Event::Abort);
    pi.until_idle();
    pi.stdin
        .write_all(&encode(&Effect::Ask(Question::Uses)))
        .unwrap();
    pi.until("efforts", |session| !session.status().efforts.is_empty());
    for effort in pi.session.status().efforts.clone() {
        pi.apply(Event::Ordered(Order::Effort(effort)));
        pi.until("effort", |session| session.status().effort == Some(effort));
        pi.submit("Go on.");
        pi.until_idle();
    }
    pi.submit("/tools");
    pi.submit("Go on with other tools.");
    pi.until_idle();
    for effect in step(&mut pi.session, Event::Submit("What is this?".into())) {
        let mut prompt: Value = serde_json::from_slice(&encode(&effect)).unwrap();
        prompt["images"] = json!([{"type": "image", "data": IMAGE, "mimeType": "image/png"}]);
        writeln!(pi.stdin, "{prompt}").unwrap();
    }
    pi.until_idle();
    let before = model.requests().len();
    pi.apply(Event::Ordered(Order::Compact));
    pi.until("summary", |_| model.requests().len() > before);
    pi.until("compaction", |session| {
        session.status().compacting.is_none()
    });
    pi.submit("Go on.");
    pi.until_idle();
    assert_eq!(pi.rejected, [""; 0], "{id}");
    drop(pi);

    let mut pi = Pi::run(&root, id, &["--continue"]);
    pi.submit("Go on after a restart.");
    pi.until_idle();
    pi.stdin
        .write_all(&encode(&Effect::Ask(Question::Models)))
        .unwrap();
    pi.until("models", |session| !session.status().models.is_empty());
    pi.apply(Event::Ordered(Order::Model(next.to_owned())));
    pi.submit("Go on with another model.");
    pi.until_idle();
    model
}

/// The menu offers what pi offers. So this fails if an upgrade of pi brings a model that the
/// proxy does not let through.
#[test]
fn cp16_model_in_the_menu_sends_what_the_proxy_refuses() {
    let model = FakeAnthropic::start([]).unwrap();
    let mut pi = Pi::start("models", &model);
    let question = encode(&Effect::Ask(Question::Models));
    pi.stdin.write_all(&question).unwrap();
    pi.until("models", |session| !session.status().models.is_empty());
    let models = pi.session.status().models.iter();
    let models: Vec<String> = models.map(|model| model.id.as_str().to_owned()).collect();
    drop(pi);
    for maker in MAKERS {
        let offered = |id: &str| models.iter().any(|offered| offered == id);
        match maker.way {
            // Those that pi does not offer may answer.
            Way::Messages { .. } => assert!(maker.models.iter().any(|model| offered(model.id))),
            Way::Chat { .. } | Way::Mistral { .. } | Way::Responses | Way::Google => {
                assert!(
                    maker.models.iter().all(|model| offered(model.id)),
                    "{}",
                    maker.id
                );
            }
        }
    }

    let next = models.iter().cycle().skip(1);
    let pairs: Vec<_> = models.iter().zip(next).collect();
    for some in pairs.chunks(4) {
        thread::scope(|scope| {
            for (id, next) in some {
                scope.spawn(move || {
                    let requests = everything(id, next).requests();
                    let mut sent = String::new();
                    for request in &requests {
                        let asked = request.model();
                        let maker = makers::of(asked);
                        let headers = request.headers.iter();
                        let headers: Vec<_> = headers
                            .map(|(name, value)| (name.as_str(), value.as_bytes()))
                            .collect();
                        let body = request.body.to_string();
                        let request = llm::Request {
                            method: &request.method,
                            target: &request.path,
                            headers: &headers,
                            body: body.as_bytes(),
                        };
                        let decided = llm::check(maker.unwrap(), &request, &Rules::default());
                        assert_eq!(decided.err(), None, "{id}");
                        if asked == id.as_str() {
                            sent += &body;
                        }
                    }
                    let maker = makers::of(id).unwrap();
                    let parts: &[&str] = match maker.way {
                        Way::Messages { .. } => &["redacted_thinking", "image", "is_error", "late"],
                        // One without images must not be sent any: the proxy would refuse it.
                        Way::Chat { .. } | Way::Mistral { .. } | Way::Responses => {
                            let pictures = maker.model(id).unwrap().image != Some(0);
                            assert_eq!(sent.contains("\"data:image/png;base64,"), pictures, "{id}");
                            match maker.way {
                                // What the model has thought goes back as it came.
                                Way::Responses => {
                                    &["function_call_output", "encrypted_content", "late"]
                                }
                                _ if maker == &makers::OPENROUTER => {
                                    &["tool_call_id", "reasoning_details", "late"]
                                }
                                _ => &["tool_call_id", "late"],
                            }
                        }
                        // Each takes images. What the model has thought goes back signed.
                        Way::Google => {
                            &["functionResponse", "thoughtSignature", "late", "inlineData"]
                        }
                    };
                    for part in parts {
                        assert!(sent.contains(&format!("\"{part}\"")), "{id}: {part}");
                    }
                });
            }
        });
    }
}
