//! What `piecrust acp` does: hears the editor and the sessions, one after another, and answers.

mod talk;

use std::collections::{BTreeMap, VecDeque};
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use piecrust_client::{
    Command, Commands, Config, Link, Open, SessionEntry, Update, connect, project, utc,
};
use piecrust_core::Text;
use serde_json::{Map, Value, json};

use crate::app::talk::Talk;
use crate::shared::fetch::harmless;
use crate::shared::marks::code;
use crate::shared::wire::{self, Fault, Out, Said, theirs};
use crate::shared::within::within;

pub const USAGE: &str = "\
piecrust acp             편집기가 띄우는 에이전트입니다. 표준 입출력으로 Agent Client Protocol 1판을
                         말합니다. 승인은 PieCrust의 화면에서만 합니다";

/// The version of the protocol. There is a second one, which no session is kept for.
const VERSION: u64 = 1;
/// Sessions that one editor has open at once, and requests for the list that wait.
const MOST_SESSIONS: usize = 16;
const MOST_LISTS: usize = 16;
/// What waits for the loop.
const WAITING: usize = 256;
/// How often the loop looks at the time.
const LOOK: Duration = Duration::from_millis(100);
/// How long the links may take to hand over what was sent before the editor went.
const LEAVING: Duration = Duration::from_secs(5);
/// Arguments that are not understood.
const WRONG: u8 = 2;

type Params = Map<String, Value>;

enum Heard {
    /// A line of the editor, or `None` for one that was too long.
    Line(Option<Vec<u8>>),
    /// The editor has closed our stdin, or is dead.
    Gone,
    /// From the link with this number.
    Update(u64, Box<Update>),
    /// That link has ended.
    Over(u64),
}

/// `piecrust acp` with what follows it.
pub fn run(arguments: &[OsString]) -> ExitCode {
    if !arguments.is_empty() {
        drop(writeln!(io::stderr(), "모르는 인수가 있습니다\n\n{USAGE}"));
        return ExitCode::from(WRONG);
    }
    let config = match Config::beside_this_program() {
        Ok(config) => config,
        Err(problem) => {
            drop(writeln!(io::stderr(), "{problem}"));
            return ExitCode::FAILURE;
        }
    };
    let (inbox, heard) = sync_channel(WAITING);
    // One line at a time: the next is read when the last is dealt with, however large they are.
    let (more, dealt) = sync_channel(1);
    let lines = inbox.clone();
    thread::spawn(move || {
        let mut stdin = io::stdin().lock();
        while let Ok(line) = wire::line(&mut stdin) {
            if lines.send(Heard::Line(line)).is_err() || dealt.recv().is_err() {
                return;
            }
        }
        drop(lines.send(Heard::Gone));
    });
    let mut agent = Agent {
        config,
        inbox,
        out: Out::new(io::stdout()),
        greeted: false,
        links: 0,
        open: 0,
        talks: BTreeMap::new(),
        list: None,
        lists: VecDeque::new(),
    };
    agent.serve(&heard, &more);
    agent.leave(&heard);
    ExitCode::SUCCESS
}

/// What waits for the list of the sessions.
enum Wanted {
    List(Option<PathBuf>),
    /// The session to open, the folder that the editor names for it, and how many MCP servers came.
    Load(String, PathBuf, usize),
}

struct Agent<W> {
    config: Config,
    inbox: SyncSender<Heard>,
    out: Out<W>,
    /// The editor has said which version it speaks.
    greeted: bool,
    /// How many links there were, for their numbers, and how many have not ended.
    links: u64,
    open: usize,
    talks: BTreeMap<u64, Talk>,
    /// A link without a session, for the list.
    list: Option<(u64, Commands)>,
    lists: VecDeque<(Value, Wanted)>,
}

impl<W: Write> Agent<W> {
    /// Until the editor has gone.
    fn serve(&mut self, heard: &Receiver<Heard>, more: &SyncSender<()>) {
        while !self.out.closed {
            let first = match heard.recv_timeout(LOOK) {
                Ok(first) => Some(first),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            // What has come together is told together.
            for one in first.into_iter().chain(heard.try_iter().take(WAITING)) {
                match one {
                    Heard::Gone => return,
                    Heard::Line(line) => {
                        self.line(line);
                        // It holds one, and the reader waits for it.
                        more.try_send(()).ok();
                    }
                    Heard::Update(link, update) => self.update(link, *update),
                    Heard::Over(link) => self.over(link),
                }
            }
            for talk in self.talks.values_mut() {
                talk.settle(&mut self.out);
            }
        }
    }

    /// The sessions go on without this one, like without any other UI, once the links have handed
    /// over what they were given.
    fn leave(&mut self, heard: &Receiver<Heard>) {
        self.talks.clear();
        self.list = None;
        let until = Instant::now() + LEAVING;
        while self.open > 0 {
            let left = until.saturating_duration_since(Instant::now());
            match heard.recv_timeout(left) {
                Ok(Heard::Over(_)) => self.open -= 1,
                Ok(_) => {}
                Err(_) => return,
            }
        }
    }

    fn link(&mut self, open: Option<Open>) -> (u64, Commands) {
        let Link { updates, commands } = connect(self.config.clone(), open);
        self.links += 1;
        self.open += 1;
        let (link, inbox) = (self.links, self.inbox.clone());
        thread::spawn(move || {
            for update in updates {
                // Read to the end even so: the link stops at the first one that nobody takes.
                drop(inbox.send(Heard::Update(link, Box::new(update))));
            }
            drop(inbox.send(Heard::Over(link)));
        });
        (link, commands)
    }

    fn line(&mut self, line: Option<Vec<u8>>) {
        let Some(line) = line else {
            return self.out.answer(&Value::Null, Err(Fault::too_long()));
        };
        if line.trim_ascii().is_empty() {
            return;
        }
        match wire::read(&line) {
            Err((id, fault)) => self.out.answer(&id, Err(fault)),
            Ok(Said::Response) => {}
            Ok(Said::Notification(method, params)) => self.told(&method, &params),
            Ok(Said::Request(id, method, params)) => {
                // Those that wait for something are answered later.
                if let Some(answer) = self.asked(&id, &method, &params).transpose() {
                    self.out.answer(&id, answer);
                }
            }
        }
    }

    fn told(&mut self, method: &str, params: &Params) {
        match method {
            "session/cancel" => {
                if let Ok(talk) = self.talk(params) {
                    talk.cancel();
                }
            }
            "$/cancel_request" => {
                let request = params.get("requestId");
                let mut talks = self.talks.values_mut();
                if let Some(talk) = talks.find(|talk| talk.prompts_for(request)) {
                    talk.cancel();
                }
            }
            // The protocol says to ignore the others.
            _ => {}
        }
    }

    /// The answer, or `None` if it comes later.
    fn asked(&mut self, id: &Value, method: &str, params: &Params) -> Result<Option<Value>, Fault> {
        if method == "initialize" {
            return self.greet(params).map(Some);
        }
        if !self.greeted {
            return Err(Fault::not_a_request("먼저 initialize를 보내야 합니다"));
        }
        match method {
            "session/new" => {
                let folder = real(folder(params)?)?;
                let servers = extras(params)?;
                self.has_room(self.talks.len())?;
                let (link, commands) = self.link(Some(Open::New(folder)));
                let talk = Talk::new(String::new(), commands, id.clone(), false, servers);
                self.talks.insert(link, talk);
                Ok(None)
            }
            "session/load" => self.load(id, params),
            "session/list" => {
                // All of them are in the first answer.
                if params.get("cursor").is_some_and(|cursor| !cursor.is_null()) {
                    return Err(Fault::wrong("없는 cursor입니다"));
                }
                let folder = match params.get("cwd") {
                    None | Some(Value::Null) => None,
                    // One that is gone still has its sessions.
                    Some(_) => {
                        let folder = folder(params)?;
                        Some(real(folder).unwrap_or_else(|_| folder.to_owned()))
                    }
                };
                self.wait_for_list(id, Wanted::List(folder))?;
                Ok(None)
            }
            "session/close" => {
                // One that is not open is closed.
                let session = text(params, "sessionId")?;
                let mut talks = self.talks.iter_mut();
                // A new one has no name yet that the editor could mean.
                let named = |talk: &Talk| !session.is_empty() && talk.id == session;
                if let Some((link, talk)) = talks.find(|(_, talk)| named(talk)) {
                    talk.close(&mut self.out);
                    let link = *link;
                    self.talks.remove(&link);
                }
                Ok(Some(json!({})))
            }
            "session/prompt" => {
                let home = self.config.home.clone();
                let blocks = params.get("prompt");
                self.talk(params)?.prompt(id, blocks, &home)?;
                Ok(None)
            }
            "session/set_mode" => {
                let mode = text(params, "modeId")?;
                self.talk(params)?.set_mode(id, mode)?;
                Ok(None)
            }
            "session/set_config_option" => {
                let (option, value) = (text(params, "configId")?, text(params, "value")?);
                self.talk(params)?.set_option(id, option, value)?;
                Ok(None)
            }
            _ => Err(Fault::unknown_method(method)),
        }
    }

    fn greet(&mut self, params: &Params) -> Result<Value, Fault> {
        let version = params.get("protocolVersion");
        if !version.is_some_and(Value::is_u64) {
            return Err(Fault::wrong("protocolVersion이 숫자가 아닙니다"));
        }
        self.greeted = true;
        // An editor that does not speak it says so to its user, and ends the connection.
        Ok(json!({
            "protocolVersion": VERSION,
            "agentCapabilities": {
                "loadSession": true,
                "promptCapabilities": { "image": true, "audio": false, "embeddedContext": true },
                "mcpCapabilities": { "http": false, "sse": false },
                "sessionCapabilities": { "list": {}, "close": {} },
            },
            "agentInfo": {
                "name": "piecrust",
                "title": "PieCrust",
                "version": env!("CARGO_PKG_VERSION"),
            },
            "authMethods": [],
        }))
    }

    /// The open session that these name.
    fn talk(&mut self, params: &Params) -> Result<&mut Talk, Fault> {
        let id = text(params, "sessionId")?;
        let mut talks = self.talks.values_mut();
        let found = talks.find(|talk| talk.id == id && !talk.opens());
        found.ok_or_else(|| Fault::no_session(id))
    }

    /// With so many sessions open. A link that was closed ends a little later, and counts too.
    fn has_room(&self, talks: usize) -> Result<(), Fault> {
        if talks >= MOST_SESSIONS || self.open > 2 * MOST_SESSIONS {
            let why = format!("세션은 {MOST_SESSIONS}개까지 엽니다. 쓰지 않는 것을 닫으세요");
            return Err(Fault::failed(why));
        }
        Ok(())
    }

    fn load(&mut self, id: &Value, params: &Params) -> Result<Option<Value>, Fault> {
        let session = text(params, "sessionId")?;
        let folder = folder(params)?.to_owned();
        let servers = extras(params)?;
        self.idle(session)?;
        // Looked up first: only the list tells one that is not there from one that does not start.
        self.wait_for_list(id, Wanted::Load(session.to_owned(), folder, servers))?;
        Ok(None)
    }

    /// The link of this session if it is open here, and nothing waits for it.
    fn idle(&self, session: &str) -> Result<Option<u64>, Fault> {
        let mut talks = self.talks.iter();
        let open = talks.find(|(_, talk)| talk.id == session);
        if open.is_some_and(|(_, talk)| talk.is_busy()) {
            let why = "이 세션은 이 편집기에서 열려 있고 일하는 중입니다";
            return Err(Fault::failed(why));
        }
        Ok(open.map(|(link, _)| *link))
    }

    fn wait_for_list(&mut self, id: &Value, wanted: Wanted) -> Result<(), Fault> {
        if self.lists.len() >= MOST_LISTS {
            return Err(Fault::failed("목록을 기다리는 요청이 너무 많습니다"));
        }
        if self.list.is_none() {
            self.list = Some(self.link(None));
        }
        let commands = self.list.as_ref().map(|(_, commands)| commands);
        let sent = commands.map(|commands| commands.try_send(Command::ListSessions));
        if !matches!(sent, Some(Ok(()))) {
            return Err(Fault::failed("세션 목록을 읽을 수 없습니다"));
        }
        self.lists.push_back((id.clone(), wanted));
        Ok(())
    }

    fn update(&mut self, link: u64, update: Update) {
        if self.list.as_ref().is_some_and(|(list, _)| *list == link) {
            let entries = match update {
                Update::Sessions(entries) => Ok(entries),
                Update::Problem(why) => Err(Fault::failed(code(why.as_str()))),
                _ => return,
            };
            // One answer for each request, in their order.
            if let Some((id, wanted)) = self.lists.pop_front() {
                let answer = entries.and_then(|entries| self.listed(&id, wanted, &entries));
                if let Some(answer) = answer.transpose() {
                    self.out.answer(&id, answer);
                }
            }
        } else if let Some(talk) = self.talks.get_mut(&link)
            && let Err(fault) = talk.take(update)
        {
            talk.fail(&mut self.out, &fault);
            self.talks.remove(&link);
        }
    }

    fn listed(
        &mut self,
        id: &Value,
        wanted: Wanted,
        entries: &[SessionEntry],
    ) -> Result<Option<Value>, Fault> {
        match wanted {
            Wanted::List(folder) => {
                let folder = folder.map(|folder| Text::new(&folder.to_string_lossy()));
                let there = |entry: &&SessionEntry| {
                    folder
                        .as_ref()
                        .is_none_or(|folder| entry.workspace == *folder)
                };
                let entries = entries.iter().filter(there).map(|entry| {
                    json!({
                        "sessionId": entry.id.to_string(),
                        "cwd": entry.workspace.as_str(),
                        "title": harmless(&theirs(&entry.title())),
                        "updatedAt": utc(entry.last_used),
                    })
                });
                Ok(Some(json!({ "sessions": entries.collect::<Vec<_>>() })))
            }
            Wanted::Load(session, folder, servers) => {
                let entry = entries.iter().find(|entry| entry.id.to_string() == session);
                let entry = entry.ok_or_else(|| Fault::no_session(&session))?;
                let real = real(&folder)?;
                let named = [&folder, &real].map(|folder| Text::new(&folder.to_string_lossy()));
                if !named.contains(&entry.workspace) {
                    let why = "cwd가 이 세션의 폴더가 아닙니다. 목록에 있는 폴더로 여세요";
                    return Err(Fault::wrong(why));
                }
                // Opened anew, so that all of it is told again.
                let before = self.idle(&session)?;
                self.has_room(self.talks.len() - usize::from(before.is_some()))?;
                before.and_then(|link| self.talks.remove(&link));
                let (link, commands) = self.link(Some(Open::Existing(session.clone())));
                let talk = Talk::new(session, commands, id.clone(), true, servers);
                self.talks.insert(link, talk);
                Ok(None)
            }
        }
    }

    fn over(&mut self, link: u64) {
        self.open -= 1;
        if self.list.take_if(|(list, _)| *list == link).is_some() {
            for (id, _) in std::mem::take(&mut self.lists) {
                let fault = Fault::failed("세션 목록을 읽을 수 없습니다");
                self.out.answer(&id, Err(fault));
            }
        } else if let Some(mut talk) = self.talks.remove(&link) {
            talk.fail(
                &mut self.out,
                &Fault::failed("세션 프로세스와의 연결이 끊겼습니다"),
            );
        }
    }
}

fn text<'a>(params: &'a Params, name: &str) -> Result<&'a str, Fault> {
    let text = params.get(name).and_then(Value::as_str);
    text.ok_or_else(|| Fault::wrong(format!("{name}이(가) 없거나 글이 아닙니다")))
}

fn folder(params: &Params) -> Result<&Path, Fault> {
    text(params, "cwd").map(Path::new)
}

/// The path of this folder on the disk, if a session belongs there.
fn real(folder: &Path) -> Result<PathBuf, Fault> {
    let folder = folder.to_owned();
    let real = within(move || project(&folder));
    let real = real.ok_or_else(|| Fault::failed("cwd의 폴더가 제때 열리지 않습니다"))?;
    real.map_err(Fault::wrong)
}

/// How many MCP servers came, none of which is used. What else would change the session and is not
/// done is an error, so that nobody believes that it was.
fn extras(params: &Params) -> Result<usize, Fault> {
    let given = |name: &str| match params.get(name) {
        None | Some(Value::Null) => 0,
        Some(Value::Array(all)) => all.len(),
        Some(_) => 1,
    };
    for name in ["additionalDirectories", "systemPrompt", "configOptions"] {
        if given(name) > 0 {
            return Err(Fault::wrong(format!("{name}은(는) 지원하지 않습니다")));
        }
    }
    Ok(given("mcpServers"))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::shared::within::while_stuck;

    /// The updates of its links stay where they are, so nothing is ever answered.
    fn agent() -> (Agent<Vec<u8>>, Receiver<Heard>) {
        let (inbox, heard) = sync_channel(WAITING);
        let config = Config {
            program: "/none".into(),
            home: "/none".into(),
        };
        let agent = Agent {
            config,
            inbox,
            out: Out::new(Vec::new()),
            greeted: true,
            links: 0,
            open: 0,
            talks: BTreeMap::new(),
            list: None,
            lists: VecDeque::new(),
        };
        (agent, heard)
    }

    #[test]
    fn cp28_editor_opens_or_asks_without_a_limit() {
        let (mut agent, _heard) = agent();
        let mut most = |method: &str, params: Value| {
            let Value::Object(params) = params else {
                panic!("{params}");
            };
            let all = (0..99).map(|_| agent.asked(&json!(1), method, &params));
            all.filter(Result::is_ok).count()
        };
        let here = std::env::current_dir().unwrap();
        let new = json!({ "cwd": here, "mcpServers": [] });
        assert_eq!(most("session/new", new.clone()), MOST_SESSIONS);
        assert_eq!(most("session/list", json!({})), MOST_LISTS);
        // One link for all of them.
        assert_eq!(agent.open, MOST_SESSIONS + 1);
        // One that is not open yet cannot be closed by the name that it does not have.
        let mut close = |session: &str| {
            let params = Params::from_iter([("sessionId".to_owned(), session.into())]);
            agent.asked(&json!(1), "session/close", &params).unwrap();
            agent.talks.len()
        };
        assert_eq!(close(""), MOST_SESSIONS);
        // Those that were closed count until their links have ended.
        let new = new.as_object().unwrap();
        let again = |agent: &mut Agent<Vec<u8>>| {
            agent.talks.clear();
            agent.asked(&json!(1), "session/new", new).is_ok()
        };
        let more = (0..99).filter(|_| again(&mut agent)).count();
        assert_eq!(more, MOST_SESSIONS);
    }

    #[test]
    fn cp28_folder_that_does_not_answer_holds_the_editor() {
        let here = std::env::current_dir().unwrap();
        assert!(real(&here).is_ok());
        while_stuck(|| {
            let why = real(&here).unwrap_err().message;
            assert!(why.contains("제때"), "{why}");
        });
    }
}
