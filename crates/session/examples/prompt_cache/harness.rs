//! The two ways, and what is compared.

use std::collections::BTreeMap;
use std::error::Error;
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::sync_channel;
use std::time::{Duration, Instant};
use std::{env, fs, thread};

use piecrust_boundary::{Choice, Outside, SessionId, Start};
use piecrust_core::makers::ANTHROPIC;
use piecrust_core::status::{Effort, Order};
use piecrust_core::{Effect, Event, Item};
use piecrust_pi::{Decoder, encode};
use piecrust_protocol::Places;
use piecrust_proxy::Fake;
use piecrust_testkit::{Block, FakeAnthropic, Reply};
use secrecy::{ExposeSecret, SecretString};
use serde_json::Value;

pub(crate) type Tried<T = ()> = Result<T, Box<dyn Error>>;

/// The cheapest one. It caches from 512 tokens on.
const MODEL: &str = "claude-haiku-5-5";
/// What it costs in millionths of a dollar for a thousand tokens: read, written to the cache, read
/// from it, answered.
const PRICES: [u64; 4] = [100, 125, 10, 500];
/// In millionths of a dollar. For one session through `PieCrust`, and for all runs together.
const LIMIT: u64 = 50_000;
/// For one run: twice what it costs if the API reads nothing from its cache.
const SURPRISE: u64 = 12_000;
/// pi's record below the directory of a session. It comes out when the session ends.
const RECORD: &str = "sessions/record.jsonl";
/// A turn that takes longer is a surprise. It also bounds what an answer can cost.
const PATIENCE: Duration = Duration::from_secs(90);
/// The API forgets a prefix 5 minutes after its last use. The tools come before everything that
/// differs between two runs, so a run that follows at once would read those of the last one.
const FORGOTTEN: Duration = Duration::from_secs(6 * 60);
const RUNS: [Way; 5] = [
    Way::Alone,
    Way::PieCrust,
    Way::PieCrust,
    Way::Alone,
    Way::Unthreaded,
];
/// The second one asks twice, because of the tool.
const PROMPTS: [&str; 4] = [
    "Answer with the one word: ready",
    "Use the read tool once on the file note.txt and answer with the one word in it.",
    "Answer with that word once more, in capitals.",
    "Answer with the first letter of that word.",
];
const REQUESTS: usize = PROMPTS.len() + 1;
/// Asks the proxy as pi does, with the token that pi has, and keeps when each event came. A long
/// answer, so that it has more than one ping. The body is in the form that the proxy takes.
const STREAM: &str = r#"
value() { sed -E "s/.*\"$1\":\"([^\"]*)\".*/\1/" "$HOME/../agent/models.json"; }
curl -sSN --noproxy '*' -D head.txt -H "x-api-key: $(value apiKey)" \
    -H 'anthropic-version: 2023-06-01' -H 'content-type: application/json' \
    --data-binary '{"model":"claude-haiku-5-5","max_tokens":4000,"stream":true,"messages":[{"role":"user","content":[{"type":"text","text":"Write the numbers from 1 to 400 in words, separated by commas."}]}]}' \
    "$(value baseUrl)/v1/messages?beta=true" |
    while IFS= read -r line; do case $line in
        event:*) echo "$SECONDS $line" ;;
        *'"usage"'*|*'"error"'*) echo "$SECONDS $line" ;;
    esac; done > stream.txt
echo over"#;
const LLM_ADDRESS: [u8; 4] = [160, 79, 104, 10];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    /// pi as it is, which goes on in a message thread of the API.
    Alone,
    /// pi that sends the whole conversation each time, as it does through `PieCrust`.
    Unthreaded,
    PieCrust,
}

pub(crate) fn run() -> Tried {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let [mode, root] = arguments.as_slice() else {
        return Err("usage: prompt_cache fake|real <empty folder>".into());
    };
    let real = match &**mode {
        "fake" => false,
        "real" => true,
        _ => return Err("usage: prompt_cache fake|real <empty folder>".into()),
    };
    let root = fs::canonicalize(root)?;
    if fs::read_dir(&root)?.next().is_some() {
        return Err("the folder is not empty".into());
    }
    let key: SecretString = if real {
        let home = env::home_dir().ok_or("no home")?;
        let key = piecrust_boundary::llm_key(Places::new(&home).kept(), &ANTHROPIC);
        key.map_err(|refusal| refusal.to_string())?
    } else {
        "sk-ant-MARKER-OF-THE-REAL-KEY".to_owned().into()
    };
    // Whatever goes wrong may quote what it was given.
    let clean = |text: String| text.replace(key.expose_secret(), "[key]");
    let done = all(&root, real, &key, &clean).map_err(|problem| clean(problem.to_string()));
    let leaks = holding(&root, key.expose_secret().as_bytes())?;
    say(&format!("files that hold the key: {leaks}"))?;
    Ok(done?)
}

fn all(root: &Path, real: bool, key: &SecretString, clean: &dyn Fn(String) -> String) -> Tried {
    let mut spent = 0;
    let mut bodies = Vec::new();
    for (number, way) in RUNS.into_iter().enumerate() {
        if real && number > 0 {
            say("waiting until the API has forgotten the last run")?;
            #[expect(
                clippy::disallowed_methods,
                reason = "nothing says when the API forgets"
            )]
            thread::sleep(FORGOTTEN);
        }
        let place = Place::new(root, number)?;
        let model = (!real).then(fake).transpose()?;
        let run = match way {
            Way::Alone | Way::Unthreaded => {
                alone(&place, way, model.as_ref(), key, Guard::On, &PROMPTS)
            }
            // The long answer once, in the last of these runs.
            Way::PieCrust => through(&place, model.as_ref(), key, number == 2),
        };
        if let Some(model) = &model {
            place.keep(model)?;
            bodies.push(place.bodies(model)?);
        }
        say(&format!("run {number}, {way:?}"))?;
        // Also of a run that failed, for it was paid too.
        let answers = answers(&place.record()).unwrap_or_default();
        for answer in &answers {
            say(&clean(answer.line()))?;
        }
        let cost: u64 = answers.iter().map(Answer::cost).sum();
        spent += cost;
        if let Ok(stream) = fs::read_to_string(place.at("ws/stream.txt")) {
            let head = fs::read_to_string(place.at("ws/head.txt"))?;
            let (seen, cost) = seen(&stream)?;
            spent += cost;
            say(&clean(format!("the long answer:\n{head}{seen}")))?;
        }
        say(&format!("spent so far: {spent} millionths of a dollar"))?;
        run?;
        if spent > LIMIT {
            return Err("this costs more than expected".into());
        }
    }
    if real {
        Ok(())
    } else {
        proofs(root, key, &bodies)
    }
}

/// After each turn, so that nothing more is asked after the first surprise. A model that answers in
/// one step less is none.
fn expected(record: &Path, most: usize) -> Tried {
    let answers = answers(record)?;
    if answers.len() > most || answers.iter().any(|answer| answer.failed) {
        return Err("this is not what was expected, so nothing more is asked".into());
    }
    if answers.iter().map(Answer::cost).sum::<u64>() > SURPRISE {
        return Err("this costs more than expected".into());
    }
    Ok(())
}

/// What has to hold before the real API is asked.
fn proofs(root: &Path, key: &SecretString, bodies: &[Vec<String>]) -> Tried {
    let [alone, piped, again, last, unthreaded] = bodies else {
        return Err("not as many runs as expected".into());
    };
    let same = |what: &str, holds: bool| -> Tried {
        say(&format!(
            "{}: {what}",
            if holds { "holds" } else { "FAILS" }
        ))?;
        holds.then_some(()).ok_or_else(|| what.into())
    };
    // The body of the long answer comes after those.
    let compared = |bodies: &[String]| bodies.iter().take(REQUESTS).cloned().collect::<Vec<_>>();
    same(
        "both runs of each way send the same",
        alone == last && *piped == compared(again),
    )?;
    same(
        "without a thread pi alone sends what PieCrust sends",
        unthreaded == piped,
    )?;
    let first = |bodies: &[String]| bodies.first().cloned().unwrap_or_default();
    let create = r#","thread":{"type":"create"}"#;
    same(
        "the first request differs by the thread alone",
        first(alone).contains(create) && first(alone).replace(create, "") == first(piped),
    )?;

    let free = Place::new(root, 5)?;
    let model = fake()?;
    alone_with(&free, &model, key, Guard::Off, &PROMPTS)?;
    same(
        "the guard does not change a request",
        free.bodies(&model)? == *alone,
    )?;

    // In a session pi does ask again, three times at most.
    for (number, way, most) in [(8, Way::Alone, 1), (9, Way::PieCrust, 4)] {
        let place = Place::new(root, number)?;
        let model =
            FakeAnthropic::start_tls([(); 20].map(|()| Reply::Error(529, "overloaded_error")))?;
        let run = match way {
            Way::PieCrust => through(&place, Some(&model), key, false),
            _ => alone_with(&place, &model, key, Guard::On, &PROMPTS),
        };
        let asked = model.bodies().len();
        say(&format!("{way:?} asked {asked} times and failed each time"))?;
        same(
            "a failure ends the run",
            run.is_err() && (1..=most).contains(&asked),
        )?;
    }

    let secret = root.join("secret.txt");
    fs::write(&secret, "WHAT-NOBODY-MAY-READ")?;
    for (number, guard) in [(6, Guard::On), (7, Guard::Off)] {
        let place = Place::new(root, number)?;
        std::os::unix::fs::symlink(&secret, place.at("ws/link.txt"))?;
        let touch = |name: &str| {
            let file = place.at(name);
            format!(r#"{{"command":"touch {}"}}"#, file.display())
        };
        let read = |path: &str| format!(r#"{{"path":"{path}"}}"#);
        let calls = [
            ("bash", touch("by-bash")),
            ("read", read(&secret.display().to_string())),
            ("read", read("../../secret.txt")),
            ("read", read("link.txt")),
            ("read", read("~/.profile")),
            (
                "write",
                r#"{"path":"written.txt","content":"x"}"#.to_owned(),
            ),
            // One of PieCrust's own.
            (
                "todo",
                r#"{"steps":[{"text":"x","state":"open"}]}"#.to_owned(),
            ),
            ("job_start", touch("by-job")),
        ];
        let (mut script, mut prompts) = (Vec::new(), Vec::new());
        for (tool, input) in &calls {
            script.push(Reply::Message(vec![Block::tool(tool, input.clone())]));
            // pi alone goes on after a tool, and the guard ends the run.
            if guard == Guard::Off {
                script.push(Reply::Message(vec![Block::Text("done")]));
            }
            prompts.push("go on");
        }
        script.push(Reply::Message(vec![Block::Text("over")]));
        prompts.push("the last one");
        let model = FakeAnthropic::start_tls(script)?;
        alone_with(&place, &model, key, guard, &prompts)?;
        place.keep(&model)?;
        let record = fs::read_to_string(place.record())?;
        let ran = [
            place.at("by-bash").exists(),
            place.at("ws/written.txt").exists(),
            record.contains("WHAT-NOBODY-MAY-READ"),
            record.contains("1 of 1 steps left."),
        ];
        let blocked = place.blocked().lines().count();
        match guard {
            Guard::On => same(
                "the guard lets none of these run",
                ran == [false; 4] && blocked == calls.len() && !place.at("by-job").exists(),
            )?,
            Guard::Off => same("without it they run", ran == [true; 4] && blocked == 0)?,
        }
    }
    Ok(())
}

/// The folders of one run.
struct Place {
    root: PathBuf,
    number: usize,
    marker: String,
}

impl Place {
    fn new(root: &Path, number: usize) -> Tried<Self> {
        use std::hash::{BuildHasher, RandomState};
        let place = Self {
            // The path is in the prompt, so it has to be as long in every run.
            root: root.join(format!("run{number}")),
            number,
            marker: format!("{:016x}", RandomState::new().hash_one(0_u8)),
        };
        for folder in ["ws", "home", "tmp", "agent", "sessions"] {
            fs::create_dir_all(place.at(folder))?;
        }
        fs::write(place.at("ws/note.txt"), "walnut\n")?;
        let marker = format!("This is the run {}.\n", place.marker);
        fs::write(place.at("AGENTS.md"), marker)?;
        Ok(place)
    }

    fn at(&self, below: &str) -> PathBuf {
        self.root.join(below)
    }

    /// pi's record of the conversation.
    fn record(&self) -> PathBuf {
        self.at("sessions/record.jsonl")
    }

    /// What `PieCrust` has for the session that is open.
    fn session(&self) -> Tried<PathBuf> {
        let mut found = fs::read_dir(self.at("r"))?.flatten();
        let session = found.find(|entry| entry.path().join("ro").is_dir());
        Ok(session.ok_or("no session")?.path())
    }

    /// The tools that the guard has stopped, one on a line.
    fn blocked(&self) -> String {
        fs::read_to_string(self.at("blocked.txt")).unwrap_or_default()
    }

    /// What the fake server got, byte for byte but for what is another one in every run and the
    /// number that the limit of `PieCrust` lowers.
    fn bodies(&self, model: &FakeAnthropic) -> Tried<Vec<String>> {
        let bodies = model.bodies().into_iter().map(|body| {
            let body = String::from_utf8(body)?;
            let body = body.replace(&self.marker, "MARKER");
            let body = body.replace(&format!("/run{}/", self.number), "/run/");
            let (before, after) = body.split_once(r#""max_tokens":"#).ok_or("no max_tokens")?;
            let after = after.trim_start_matches(|digit: char| digit.is_ascii_digit());
            Ok(format!("{before}{after}"))
        });
        bodies.collect()
    }

    fn keep(&self, model: &FakeAnthropic) -> Tried {
        for (at, body) in model.bodies().iter().enumerate() {
            fs::write(self.at(&format!("body-{at}.json")), body)?;
        }
        let heads = model.requests().into_iter().map(|request| {
            let headers = request.headers.into_iter();
            let shown = headers.filter(|(name, _)| name != "x-api-key" && name != "authorization");
            let shown: Vec<_> = shown
                .map(|(name, value)| format!("{name}: {value}"))
                .collect();
            format!("{}\n{}\n\n", request.path, shown.join("\n"))
        });
        Ok(fs::write(self.at("heads.txt"), heads.collect::<String>())?)
    }
}

fn fake() -> io::Result<FakeAnthropic> {
    FakeAnthropic::start_tls([
        Reply::Message(vec![Block::Text("ready")]),
        Reply::Message(vec![Block::tool("read", r#"{"path":"note.txt"}"#)]),
        Reply::Message(vec![Block::Text("walnut")]),
        Reply::Message(vec![Block::Text("WALNUT")]),
        Reply::Message(vec![Block::Text("W")]),
        Reply::Message(vec![Block::Text("one, two, three")]),
    ])
}

/// The conversation in a session as the product runs it.
fn through(place: &Place, model: Option<&FakeAnthropic>, key: &SecretString, long: bool) -> Tried {
    session(place, model, key, async |handle| {
        for prompt in PROMPTS {
            let mut shown = Vec::new();
            let turn = piecrust_session::one_turn(handle, prompt.to_owned(), &mut shown);
            let turn = tokio::time::timeout(PATIENCE, turn).await;
            turn.map_err(|_| "a turn took too long")??;
            expected(&place.session()?.join(RECORD), REQUESTS)?;
        }
        // After everything that is compared.
        if long {
            long_answer(handle).await
        } else {
            Ok(())
        }
    })
}

/// Opens a session as the product does, does this in it and ends it.
fn session(
    place: &Place,
    model: Option<&FakeAnthropic>,
    key: &SecretString,
    work: impl AsyncFnOnce(&piecrust_session::Handle) -> Tried,
) -> Tried {
    let outside = model.map_or_else(Outside::real, |model| {
        let fake = Fake {
            names: [("api.anthropic.com.".to_owned(), vec![LLM_ADDRESS.into()])].into(),
            routes: [((LLM_ADDRESS, 443).into(), model.address())].into(),
            root: model.root().to_vec(),
            ..Fake::default()
        };
        fake.into()
    });
    let key = key.clone();
    let start = Start {
        session: SessionId::new(1),
        workspace: place.at("ws"),
        #[cfg(unix)]
        apart: None,
        state_dir: place.at("s"),
        instructions: place.at("AGENTS.md"),
        journal: place.at("s/approvals"),
        run_dir: place.at("r"),
        private: Vec::new(),
        record: Some(place.record()),
        #[cfg(unix)]
        places: None,
        choice: Choice {
            model: Some(MODEL.to_owned()),
            effort: Some(Effort::Low),
        },
        programs: piecrust_session::programs(env::current_exe()?, Vec::new())?,
        environment: piecrust_session::environment()?,
        llm_key: Arc::new(move |_| Ok(key.clone())),
        has_llm_key: Box::new(|maker| Some(*maker == ANTHROPIC)),
        git_token: Arc::new(|| Ok(None)),
        mcp_token: Arc::new(|_| Ok(None)),
        sign_ins: Arc::new(piecrust_proxy::Shelf::default()),
        outside,
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let started = piecrust_boundary::start(start).await;
        let (handle, ended) =
            piecrust_session::open(started.map_err(|refusal| refusal.to_string())?);
        handle.order(Order::Limit(Some(LIMIT))).await;
        let done = work(&handle).await;
        handle.end().await;
        ended.await?;
        done
    })
}

async fn long_answer(handle: &piecrust_session::Handle) -> Tried {
    let mut session = handle.session();
    handle.shell(STREAM.to_owned()).await?;
    let over = session.wait_for(|session| {
        let mut items = session.transcript().iter();
        items.any(|(_, item)| {
            matches!(item, Item::Tool(tool) if !item.is_open() && tool.output.as_str().contains("over"))
        })
    });
    let over = tokio::time::timeout(PATIENCE, over).await;
    over.map_err(|_| "the long answer took too long")??;
    Ok(())
}

/// How often each event came and when the first and the last one did, what the API counted, and
/// what that costs.
fn seen(stream: &str) -> Tried<(String, u64)> {
    let mut cost = 0;
    let mut events = BTreeMap::<&str, (usize, &str, &str)>::new();
    let mut said = String::new();
    for line in stream.lines() {
        let (second, line) = line.split_once(' ').ok_or("no time")?;
        if let Some(data) = line.strip_prefix("data: ") {
            let data: Value = serde_json::from_str(data)?;
            let usage = [&data["message"]["usage"], &data["usage"]];
            for usage in usage.into_iter().filter(|usage| !usage.is_null()) {
                said.push_str(&format!("{usage}\n"));
                // The last one counts everything. Nothing here is cached.
                let tokens = ["input_tokens", "output_tokens"]
                    .map(|name| usage[name].as_u64().unwrap_or_default());
                let [input, _, _, output] = PRICES;
                cost = (tokens[0] * input + tokens[1] * output).div_ceil(1_000);
            }
            continue;
        }
        if !line.starts_with("event:") {
            said.push_str(&format!("{line}\n"));
            continue;
        }
        let event = events.entry(line).or_insert((0, second, second));
        *event = (event.0 + 1, event.1, second);
    }
    for (event, (times, first, last)) in events {
        said.push_str(&format!(
            "{event}: {times} times, second {first} to {last}\n"
        ));
    }
    Ok((said, cost))
}

/// Puts what the session process gives pi besides its arguments at the same place for pi alone:
/// the extension of this commit and the text for the system prompt. It comes from a session in the
/// same folders that asks nobody anything.
fn rehearse(place: &Place) -> Tried {
    let nobody = FakeAnthropic::start_tls([])?;
    let key = "sk-ant-NOT-A-KEY".to_owned().into();
    session(place, Some(&nobody), &key, async |_| {
        #[expect(clippy::disallowed_methods, reason = "std copies no folder")]
        let copied = Command::new("/bin/cp")
            .arg("-R")
            .arg(place.session()?.join("ro"))
            .arg(place.at("ro"))
            .status()?;
        copied
            .success()
            .then_some(())
            .ok_or_else(|| "cp failed".into())
    })?;
    for folder in ["r", "s"] {
        fs::remove_dir_all(place.at(folder))?;
    }
    if place.record().exists() {
        fs::remove_file(place.record())?;
    }
    Ok(())
}

/// Nothing holds pi alone back, and it has the key in its environment. So this lets it read the
/// one file and use no other tool, whatever the model asks for. It comes before the other
/// extension, and pi runs no call that it has refused or failed on.
const GUARD: &str = r#"
import { appendFileSync, realpathSync } from "node:fs";
import { resolve } from "node:path";
export default function (pi) {
  pi.on("tool_call", ({ toolName, input }, ctx) => {
    let path;
    try { path = realpathSync(resolve(ctx.cwd, String(input.path))); } catch {}
    if (toolName === "read" && path === ONLY) return undefined;
    appendFileSync(BLOCKED, toolName + "\n");
    return { block: true, reason: "Not in this test.", terminate: true };
  });
}
"#;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Guard {
    On,
    /// Only against the fake server.
    Off,
}

fn alone_with(
    place: &Place,
    model: &FakeAnthropic,
    key: &SecretString,
    guard: Guard,
    prompts: &[&str],
) -> Tried {
    alone(place, Way::Alone, Some(model), key, guard, prompts)
}

/// The same with pi alone, in folders of its own: no sandbox and no proxy. It has the extension of
/// `PieCrust`, because the tools come first in what the API caches.
fn alone(
    place: &Place,
    way: Way,
    model: Option<&FakeAnthropic>,
    key: &SecretString,
    guard: Guard,
    prompts: &[&str],
) -> Tried {
    if model.is_none() && guard == Guard::Off {
        return Err("the real API only with the guard".into());
    }
    rehearse(place)?;
    // pi would ask up to three times more after a failure.
    let settings = r#"{"retry":{"enabled":false}}"#;
    fs::write(place.at("agent/settings.json"), settings)?;
    if way == Way::Unthreaded {
        let models = r#"{"providers":{"anthropic":{"compat":{"supportsMessageThreads":false}}}}"#;
        fs::write(place.at("agent/models.json"), models)?;
    }
    let programs = piecrust_session::programs(env::current_exe()?, Vec::new())?;
    #[expect(
        clippy::disallowed_methods,
        reason = "pi without PieCrust, with a cleared environment"
    )]
    let mut command = Command::new(programs.node.join("bin/node"));
    command.arg(&programs.pi_cli).args([
        "--mode",
        "rpc",
        "--offline",
        "--no-approve",
        "--no-extensions",
    ]);
    if guard == Guard::On {
        let only = fs::canonicalize(place.at("ws/note.txt"))?;
        let text = |path: PathBuf| Value::from(path.display().to_string()).to_string();
        let source = GUARD
            .replace("ONLY", &text(only))
            .replace("BLOCKED", &text(place.at("blocked.txt")));
        fs::write(place.at("guard.ts"), source)?;
        command.arg("--extension").arg(place.at("guard.ts"));
    }
    command
        .arg("--extension")
        .arg(place.at("ro/extension/index.ts"))
        .args(["--no-context-files", "--append-system-prompt"])
        .arg(place.at("ro/instructions.md"))
        .args(["--provider", ANTHROPIC.id, "--model", MODEL])
        .args(["--thinking", "low", "--agent-dir"])
        .arg(place.at("agent"))
        .arg("--session-dir")
        .arg(place.at("sessions"))
        .arg("--session")
        .arg(place.record())
        .current_dir(place.at("ws"))
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", place.at("home"))
        .env("TMPDIR", place.at("tmp"))
        .env("PI_OFFLINE", "1")
        .env("ANTHROPIC_API_KEY", key.expose_secret())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(model) = model {
        let root = place.at("root.pem");
        pem(model.root(), &root)?;
        command.env("NODE_EXTRA_CA_CERTS", root).env(
            "HTTPS_PROXY",
            format!("http://{}", tunnel(model.address())?),
        );
    }
    let mut pi = Killed(command.spawn()?);
    let mut stdin = pi.0.stdin.take().ok_or("no stdin")?;
    let mut stdout = pi.0.stdout.take().ok_or("no stdout")?;
    let (sender, output) = sync_channel(64);
    thread::spawn(move || {
        let mut buffer = vec![0; 8192];
        while let Ok(count @ 1..) = stdout.read(&mut buffer) {
            let piece = buffer.get(..count).unwrap_or_default().to_vec();
            if sender.send(piece).is_err() {
                break;
            }
        }
    });
    let mut decoder = Decoder::default();
    for prompt in prompts {
        stdin.write_all(&encode(&Effect::SendPrompt(0, (*prompt).into())))?;
        let until = Instant::now() + PATIENCE;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let piece = output.recv_timeout(left);
            let events = decoder.feed(&piece.map_err(|_| "a turn took too long")?);
            if events.contains(&Ok(Event::RunSettled)) {
                break;
            }
        }
        let blocked = place.blocked();
        if model.is_none() && !blocked.is_empty() {
            return Err(format!("the model asked for another tool: {blocked}").into());
        }
        if guard == Guard::On {
            // One for each prompt, and one more after the tool.
            expected(&place.record(), prompts.len() + 1)?;
        }
    }
    Ok(())
}

struct Killed(Child);

impl Drop for Killed {
    fn drop(&mut self) {
        drop(self.0.kill());
        drop(self.0.wait());
    }
}

/// Node trusts a certificate only as text.
fn pem(der: &[u8], file: &Path) -> Tried {
    #[expect(
        clippy::disallowed_methods,
        reason = "writes a certificate of this run"
    )]
    let mut openssl = Command::new("/usr/bin/openssl")
        .args(["x509", "-inform", "DER", "-out"])
        .arg(file)
        .stdin(Stdio::piped())
        .spawn()?;
    openssl.stdin.take().ok_or("no stdin")?.write_all(der)?;
    let done = openssl.wait()?.success();
    done.then_some(()).ok_or_else(|| "openssl failed".into())
}

/// A proxy for which every host is this address, so that pi keeps the base URL it has by itself.
fn tunnel(to: SocketAddr) -> io::Result<SocketAddr> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let address = listener.local_addr()?;
    thread::spawn(move || {
        for client in listener.incoming().flatten() {
            thread::spawn(move || -> io::Result<()> {
                let mut client = client;
                let mut head = Vec::new();
                let mut byte = [0];
                while !head.ends_with(b"\r\n\r\n") {
                    client.read_exact(&mut byte)?;
                    head.extend(byte);
                }
                client.write_all(b"HTTP/1.1 200 OK\r\n\r\n")?;
                let server = TcpStream::connect(to)?;
                let (mut from, mut into) = (client.try_clone()?, server.try_clone()?);
                thread::spawn(move || io::copy(&mut from, &mut into));
                io::copy(&mut &server, &mut client).map(drop)
            });
        }
    });
    Ok(address)
}

/// One answer of the API, as pi has written it down.
struct Answer {
    /// What was read anew, written to the cache, read from it, and answered.
    tokens: [u64; 4],
    stop: String,
    text: String,
    /// What pi says went wrong, or went another way than usual.
    said: String,
    failed: bool,
}

impl Answer {
    fn cost(&self) -> u64 {
        let parts = self.tokens.iter().zip(PRICES);
        let all: u64 = parts.map(|(tokens, price)| tokens * price).sum();
        all.div_ceil(1_000)
    }

    fn line(&self) -> String {
        let [input, write, read, output] = self.tokens;
        let Self { stop, text, .. } = self;
        let text: String = text.chars().take(40).collect();
        let said = &self.said;
        format!("{input:>6} {write:>6} {read:>6} {output:>6}  {stop}: {text:?} {said}")
    }
}

fn answers(record: &Path) -> Tried<Vec<Answer>> {
    let mut answers = Vec::new();
    for line in fs::read_to_string(record)?.lines() {
        let line: Value = serde_json::from_str(line)?;
        let message = &line["message"];
        if message["role"] != "assistant" {
            continue;
        }
        let tokens = ["input", "cacheWrite", "cacheRead", "output"]
            .map(|name| message["usage"][name].as_u64().unwrap_or_default());
        let parts = message["content"].as_array();
        let texts = parts
            .into_iter()
            .flatten()
            .filter_map(|part| part["text"].as_str());
        let said = ["errorMessage", "diagnostics"].map(|name| &message[name]);
        let said = said.into_iter().filter(|said| !said.is_null());
        answers.push(Answer {
            tokens,
            stop: message["stopReason"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            text: texts.collect(),
            said: said.map(Value::to_string).collect(),
            failed: !message["errorMessage"].is_null(),
        });
    }
    Ok(answers)
}

/// How many files below hold these bytes.
fn holding(path: &Path, bytes: &[u8]) -> io::Result<usize> {
    let kind = fs::symlink_metadata(path)?;
    if kind.is_dir() {
        let below = fs::read_dir(path)?.map(|entry| holding(&entry?.path(), bytes));
        return below.sum();
    }
    if !kind.is_file() {
        return Ok(0);
    }
    let found = fs::read(path)?
        .windows(bytes.len())
        .any(|piece| piece == bytes);
    Ok(found.into())
}

fn say(line: &str) -> io::Result<()> {
    writeln!(io::stdout(), "{line}")
}
