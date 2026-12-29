//! What of a session the editor has been told, and what it has to be told now.
//!
//! It compares the session with what was said before and follows no single event, so nothing is
//! missing after a connection that had to be made anew.

use std::collections::BTreeMap;
use std::path::Path;

use piecrust_client::attach::{listed, stays_in, written};
use piecrust_core::status::{Effort, Step};
use piecrust_core::{FilePath, Item, ItemId, Session, Text, Tool, ToolState, USER_SHELL, quoted};
use serde_json::{Map, Value, json};

use crate::shared::fetch::harmless;
use crate::shared::marks::{Marks, code, drawn, fenced};
use crate::shared::wire::{OURS, put, theirs};
use crate::shared::within::within;

/// The names of the two modes, and of the options, in the protocol.
pub(crate) const PLAN: &str = "plan";
pub(crate) const NORMAL: &str = "normal";
pub(crate) const MODE: &str = "mode";
pub(crate) const MODEL: &str = "model";
pub(crate) const EFFORT: &str = "effort";
/// What the agent and PieCrust say.
const ANSWER: &str = "agent_message_chunk";
const NORMAL_NAME: &str = "기본";
const NORMAL_ABOUT: &str = "샌드박스 안에서 파일을 고치고 명령을 실행합니다";
const PLAN_NAME: &str = "계획";
const PLAN_ABOUT: &str = "파일을 바꾸지 않고 계획을 냅니다";
/// Arguments that say what a call is about, in one line of its title.
const NAMING: [&str; 6] = ["command", "pattern", "path", "query", "url", "name"];
/// Characters of that line.
const TITLE: usize = 160;

#[derive(Default)]
pub(crate) struct Shown {
    /// What is to be sent, in order.
    updates: Vec<Value>,
    behind: Option<Behind>,
    /// The last item that was looked at.
    last: Option<ItemId>,
    /// Items that were told and may still change.
    open: BTreeMap<ItemId, Told>,
    /// How many messages and tool calls there were, for their names.
    count: u64,
    /// The last of each kind of update that replaces the one before.
    states: BTreeMap<&'static str, Value>,
    /// Prompts of the editor that come back as messages of the user. It shows them itself.
    pub(crate) own: usize,
    /// What a tool that runs may be waiting for.
    pub(crate) waits: Option<String>,
}

enum Told {
    Text {
        id: u64,
        text: String,
        marks: Marks,
    },
    Call {
        id: u64,
        fields: Map<String, Value>,
        file: Named,
    },
}

/// A path that the model has named, and where that is if the editor may be told.
type Named = Option<(String, Option<String>)>;

/// What an editor that does not tell messages apart puts the next one behind.
struct Behind {
    kind: &'static str,
    id: u64,
    /// It may have left a fence open.
    open: bool,
}

impl Shown {
    /// What has to be sent now, in order.
    pub(crate) fn take(&mut self) -> Vec<Value> {
        std::mem::take(&mut self.updates)
    }

    /// A line of PieCrust's own.
    pub(crate) fn say(&mut self, line: &str) {
        let id = self.next();
        // Editors that do not tell messages apart put all of them behind one another.
        let lines = line
            .lines()
            .map(|line| harmless(&format!("{OURS}{}", theirs(line))));
        let lines = lines.collect::<Vec<_>>().join("\n\n");
        let open = self.stands_open(ANSWER);
        self.chunk(ANSWER, id, &format!("\n\n{lines}\n\n"), open);
    }

    /// Follows the session. `workspace` is its folder on the disk.
    pub(crate) fn look(&mut self, session: &Session, workspace: &Path) {
        let transcript = session.transcript();
        self.open.retain(|id, _| transcript.get(*id).is_some());
        let first = self.open.keys().next().copied().or(self.last);
        let items = transcript.iter().rev();
        let items = items.take_while(|(id, _)| first.is_none_or(|first| *id >= first));
        let mut items: Vec<_> = items.collect();
        items.reverse();
        let newest = items.last().map(|(id, _)| *id);
        for (id, item) in items {
            let told = self.open.remove(&id);
            if told.is_none() && self.last.is_some_and(|last| id <= last) {
                continue;
            }
            self.last = self.last.max(Some(id));
            let grows = item.is_open() && newest == Some(id);
            let told = self.item(item, told, grows, workspace);
            if let Some(told) = told.filter(|_| item.is_open()) {
                self.open.insert(id, told);
            }
        }
        self.states(session);
    }

    fn next(&mut self) -> u64 {
        self.count += 1;
        self.count
    }

    fn message(&mut self, kind: &'static str, text: &str) {
        let (id, mut marks) = self.begin(kind);
        let words = marks.push(text) + &marks.end();
        self.chunk(kind, id, &words, marks.is_open());
    }

    fn begin(&mut self, kind: &'static str) -> (u64, Marks) {
        let mut marks = Marks::default();
        if self.stands_open(kind) {
            marks.lose();
        }
        (self.next(), marks)
    }

    fn stands_open(&self, kind: &str) -> bool {
        let behind = self.behind.as_ref();
        behind.is_some_and(|behind| behind.kind == kind && behind.open)
    }

    fn chunk(&mut self, kind: &'static str, id: u64, text: &str, open: bool) {
        if text.is_empty() {
            return;
        }
        let behind = self.behind.replace(Behind { kind, id, open });
        let joins = behind.is_some_and(|behind| behind.kind == kind && behind.id < id);
        // Whole, so that no image begins in one message and ends in the next.
        let apart = if joins && !text.starts_with("\n\n") {
            "\n\n"
        } else {
            ""
        };
        self.updates.push(json!({
            "sessionUpdate": kind,
            "messageId": format!("m{id}"),
            "content": { "type": "text", "text": format!("{apart}{text}") },
        }));
    }

    /// `grows` if more of it may come before anything else.
    fn item(
        &mut self,
        item: &Item,
        told: Option<Told>,
        grows: bool,
        workspace: &Path,
    ) -> Option<Told> {
        match item {
            Item::Answer(text, _) => return Some(self.text(ANSWER, item, text, told, grows)),
            Item::Thinking(text, _) => {
                return Some(self.text("agent_thought_chunk", item, text, told, grows));
            }
            Item::Tool(tool) => return Some(self.call(tool, told, workspace)),
            Item::User(_) if self.own > 0 => {
                self.own -= 1;
                self.behind = None;
            }
            Item::User(text) => {
                let files = listed(text.as_str()).filter_map(|path| path.rsplit('/').next());
                let files = files.map(|name| format!("\n[첨부 {}]", quoted(name)));
                let words = written(text.as_str()).to_owned() + &files.collect::<String>();
                self.message("user_message_chunk", &words);
                self.cut(text);
            }
            Item::Announcement(text) => {
                // It names hosts and commands.
                let lines = text.as_str().lines().filter(|line| !line.trim().is_empty());
                self.say(&lines.map(code).collect::<Vec<_>>().join("\n"));
            }
            Item::Notice(text) => self.inside("샌드박스 안에서 온 알림", text),
            Item::Problem(text) => self.inside("샌드박스 안에서 온 오류", text),
            Item::HarnessStderr(text) => self.inside("샌드박스 안 pi의 오류 출력", text),
            Item::Dismissed(text) => self.inside("답할 수 없어 닫은 질문", text),
        }
        None
    }

    fn inside(&mut self, from: &str, text: &Text) {
        self.say(&format!("{from}: {}", code(&quoted(text.as_str()))));
        self.cut(text);
    }

    fn cut(&mut self, text: &Text) {
        if let Some(line) = dropped(text) {
            self.say(&line);
        }
    }

    fn text(
        &mut self,
        kind: &'static str,
        item: &Item,
        text: &Text,
        told: Option<Told>,
        grows: bool,
    ) -> Told {
        let last = self.behind.as_ref().map(|behind| behind.id);
        let (id, before, mut marks) = match told {
            Some(Told::Text {
                id,
                text: before,
                mut marks,
            }) if marks.has_said() && text.as_str().starts_with(&before) => {
                if text.as_str().len() > before.len() && last != Some(id) {
                    marks.lose();
                }
                (id, before.len(), marks)
            }
            told => {
                // The model has replaced what it had written, which only another message can say.
                // One of which nothing was said begins here.
                if let Some(Told::Text { id, mut marks, .. }) = told
                    && marks.has_said()
                {
                    let rest = marks.end();
                    self.chunk(kind, id, &rest, marks.is_open());
                }
                let (id, marks) = self.begin(kind);
                (id, 0, marks)
            }
        };
        let mut words = marks.push(text.as_str().get(before..).unwrap_or_default());
        if !grows {
            words += &marks.end();
        }
        self.chunk(kind, id, &words, marks.is_open());
        if !item.is_open() {
            self.cut(text);
        }
        let text = text.as_str().to_owned();
        Told::Text { id, text, marks }
    }

    fn call(&mut self, tool: &Tool, told: Option<Told>, workspace: &Path) -> Told {
        let (told, mut file) = match told {
            Some(Told::Call { id, fields, file }) => (Some((id, fields)), file),
            _ => (None, None),
        };
        let fields = fields(tool, self.waits.as_deref(), &mut file, workspace);
        let (kind, id, mut update) = match told {
            Some((id, before)) => {
                let mut news = fields.clone();
                news.retain(|name, value| before.get(name) != Some(value));
                ("tool_call_update", id, news)
            }
            None => {
                let (kind, id, open) = ("tool_call", self.next(), false);
                self.behind = Some(Behind { kind, id, open });
                (kind, id, fields.clone())
            }
        };
        if !update.is_empty() {
            update.insert("sessionUpdate".to_owned(), kind.into());
            update.insert("toolCallId".to_owned(), format!("t{id}").into());
            self.updates.push(Value::Object(update));
        }
        Told::Call { id, fields, file }
    }

    fn states(&mut self, session: &Session) {
        let status = session.status();
        self.state("current_mode_update", "currentModeId", mode(session).into());
        self.state("config_option_update", "configOptions", options(session));
        let commands = status.commands.iter().map(|command| {
            let about = format!("{} · {}", command.origin.label(), command.about.as_str());
            json!({ "name": command.name.as_str(), "description": about })
        });
        let commands = commands.collect();
        self.state("available_commands_update", "availableCommands", commands);
        let steps = status.todo().into_iter().map(|(step, text)| {
            let status = match step {
                Step::Open => "pending",
                Step::Doing => "in_progress",
                Step::Done => "completed",
            };
            // The model gives no priority.
            let text = drawn(text);
            json!({ "content": text, "priority": "medium", "status": status })
        });
        self.state("plan", "entries", steps.collect());
        let context = status
            .usage
            .as_ref()
            .and_then(|usage| usage.context.as_ref());
        if let Some((used, size)) = context.and_then(|it| Some((it.tokens?, it.window))) {
            let spent = session.cost().spent as f64 / 1e6;
            let cost = json!({ "amount": spent, "currency": "USD" });
            let usage = json!({ "sessionUpdate": "usage_update", "used": used, "size": size, "cost": cost });
            if self.news("usage_update", usage.clone()) {
                self.updates.push(usage);
            }
        }
        let proposal = session.proposal().map(Text::as_str).unwrap_or_default();
        if self.news("proposal", proposal.into()) && !proposal.is_empty() {
            self.say(
                "에이전트가 계획을 냈습니다. 그대로 하려면 모드를 \"기본\"으로 바꾸고 진행하라고 \
                 쓰세요. 고칠 것이 있으면 그냥 쓰세요.",
            );
            self.message(ANSWER, proposal);
        }
    }

    /// One update that replaces the one before. A list that was always empty is no news.
    fn state(&mut self, kind: &'static str, name: &str, value: Value) {
        let value = cleaned(value);
        let empty = value.as_array().is_some_and(Vec::is_empty);
        if (!empty || self.states.contains_key(kind)) && self.news(kind, value.clone()) {
            let mut update = json!({ "sessionUpdate": kind });
            put(&mut update, name, value);
            self.updates.push(update);
        }
    }

    fn news(&mut self, kind: &'static str, value: Value) -> bool {
        self.states.insert(kind, value.clone()) != Some(value)
    }
}

/// The mode and the options, for the answer that opens a session. They are no news then.
pub(crate) fn setup(session: &Session, shown: &mut Shown) -> Value {
    shown.news("current_mode_update", mode(session).into());
    shown.news("config_option_update", options(session));
    let modes = json!([
        { "id": NORMAL, "name": NORMAL_NAME, "description": NORMAL_ABOUT },
        { "id": PLAN, "name": PLAN_NAME, "description": PLAN_ABOUT },
    ]);
    json!({
        "modes": { "currentModeId": mode(session), "availableModes": modes },
        "configOptions": options(session),
    })
}

fn mode(session: &Session) -> &'static str {
    if session.plans() { PLAN } else { NORMAL }
}

/// What can be chosen: the mode, and what the session itself offers as model and effort.
pub(crate) fn options(session: &Session) -> Value {
    let option = |value: &str, name: &str| json!({ "value": value, "name": name });
    let select = |id: &str, category: &str, name: &str, now: &str, mut offers: Vec<Value>| {
        // Whatever is in use is in the list, or the editor could not show it.
        if !offers
            .iter()
            .any(|offer| offer.get("value").and_then(Value::as_str) == Some(now))
        {
            offers.push(option(now, now));
        }
        json!({
            "id": id,
            "name": name,
            "category": category,
            "type": "select",
            "currentValue": now,
            "options": offers,
        })
    };
    let modes = vec![option(NORMAL, NORMAL_NAME), option(PLAN, PLAN_NAME)];
    let mut all = vec![select(MODE, "mode", "모드", mode(session), modes)];
    let status = session.status();
    if let Some(model) = &status.model {
        let models = status.models.iter();
        let models = models.map(|model| option(model.id.as_str(), model.name.as_str()));
        let now = model.id.as_str();
        all.push(select(MODEL, "model", "모델", now, models.collect()));
    }
    if let Some(effort) = status.effort.filter(|_| !status.efforts.is_empty()) {
        let name = |effort: Effort| json!(effort).as_str().unwrap_or_default().to_owned();
        let efforts = status.efforts.iter();
        let efforts = efforts.map(|effort| option(&name(*effort), effort.words()));
        let now = name(effort);
        all.push(select(
            EFFORT,
            "thought_level",
            "추론 강도",
            &now,
            efforts.collect(),
        ));
    }
    cleaned(all.into())
}

/// A tool call as the editor shows it, but for its id.
fn fields(
    tool: &Tool,
    waits: Option<&str>,
    file: &mut Named,
    workspace: &Path,
) -> Map<String, Value> {
    let name = tool.name.as_str();
    let is_shell = name == USER_SHELL;
    // While the model still writes it, it is no JSON.
    let whole = tool.input.as_str().trim_end().ends_with('}') && !is_shell;
    let input = whole.then(|| serde_json::from_str(tool.input.as_str()).ok());
    let input: Map<String, Value> = input.flatten().unwrap_or_default();
    let waits = waits.filter(|_| tool.state == ToolState::Running);
    let string = |name: &str| input.get(name).and_then(Value::as_str);
    let about = if is_shell {
        Some(tool.input.as_str())
    } else {
        NAMING.iter().find_map(|name| string(name))
    };
    let title = about.map_or_else(
        || name.to_owned(),
        |about| format!("{name}: {}", short(about)),
    );
    let kind = match name {
        "read" => "read",
        "edit" | "write" => "edit",
        "grep" | "find" | "ls" => "search",
        "bash" | "host_command" | "job_start" | USER_SHELL => "execute",
        "todo" | "propose_plan" => "think",
        _ => "other",
    };
    let status = match tool.state {
        ToolState::Requested => "pending",
        ToolState::Running if waits.is_some() => "pending",
        ToolState::Running => "in_progress",
        ToolState::Succeeded => "completed",
        ToolState::Failed | ToolState::Cut => "failed",
    };
    let ours = |line: &str| said(&format!("{OURS}{}", theirs(line)));
    let place = string("path").and_then(|path| {
        // Looked up once for each call.
        if file.as_ref().is_none_or(|(before, _)| before != path) {
            *file = Some((path.to_owned(), place(path, workspace)));
        }
        file.as_ref()?.1.clone()
    });
    let mut content: Vec<Value> = waits.map(ours).into_iter().collect();
    if let (Some(path), "edit") = (&place, name) {
        let edits = input.get("edits").and_then(Value::as_array);
        let edits = edits.into_iter().flatten();
        content.extend(edits.filter_map(|edit| {
            let text = |name| Some(clean(edit.get(name)?.as_str()?));
            let (old, new) = (text("oldText")?, text("newText")?);
            Some(json!({ "type": "diff", "path": path, "oldText": old, "newText": new }))
        }));
    }
    if !tool.output.as_str().is_empty() {
        content.push(said(&fenced(tool.output.as_str())));
    }
    content.extend(dropped(&tool.output).as_deref().map(ours));
    if tool.state == ToolState::Cut {
        content.push(ours("실행이 끝나 결과가 없습니다"));
    }
    let mut fields = Map::new();
    let mut field = |name: &str, value: Value| fields.insert(name.to_owned(), value);
    field("title", code(&title).into());
    field("kind", kind.into());
    field("status", status.into());
    field("content", content.into());
    if let Some(path) = place {
        field("locations", json!([{ "path": path }]));
    }
    if !input.is_empty() {
        field("rawInput", cleaned(Value::Object(input)));
    }
    fields
}

fn said(text: &str) -> Value {
    let text = harmless(text);
    json!({ "type": "content", "content": { "type": "text", "text": text } })
}

fn dropped(text: &Text) -> Option<String> {
    let bytes = text.dropped();
    (bytes > 0).then(|| format!("너무 길어 뒤의 {bytes}바이트를 뺐습니다"))
}

/// Reading JSON brings back what an escape like `\u001b` stands for.
fn clean(text: &str) -> String {
    theirs(Text::new(text).as_str())
}

fn cleaned(value: Value) -> Value {
    match value {
        Value::String(text) => harmless(&clean(&text)).into(),
        Value::Array(values) => values.into_iter().map(cleaned).collect(),
        Value::Object(fields) => {
            let fields = fields.into_iter();
            let fields = fields.map(|(name, value)| (harmless(&clean(&name)), cleaned(value)));
            Value::Object(fields.collect())
        }
        other => other,
    }
}

/// The first line that has words, not too long.
fn short(text: &str) -> String {
    let mut lines = text.lines().filter(|line| !line.trim().is_empty());
    let first = clean(lines.next().unwrap_or_default().trim());
    let line: String = first.chars().take(TITLE).collect();
    let more = lines.next().is_some() || line.len() < first.len();
    line + if more { " …" } else { "" }
}

/// Where a file of the workspace is on the disk. The model wrote the path, and an editor may open
/// what it is told, so nothing outside is named, and no link that leads there now.
fn place(path: &str, workspace: &Path) -> Option<String> {
    let inside = Path::new(path).strip_prefix(workspace);
    let inside = inside.map_or(Some(path), Path::to_str)?;
    let file = workspace.join(FilePath::new(inside)?.as_str());
    let named = file.to_str().filter(|file| clean(file) == **file)?;
    let (named, workspace) = (named.to_owned(), workspace.to_owned());
    within(move || stays_in(&file, &workspace))?.then_some(named)
}

// No session runs elsewhere, and the paths are of these.
#[cfg(all(test, unix))]
#[expect(
    clippy::unwrap_used,
    reason = "clippy exempts test functions, but not the helpers they share"
)]
mod tests {
    use piecrust_core::status::{Command, CommandOrigin, Context, Model, Order, Report, Usage};
    use piecrust_core::{Block, Event, MessageEnd, step};

    use super::*;
    use crate::shared::wire::SIGN;

    #[derive(Default)]
    struct Editor {
        session: Session,
        shown: Shown,
    }

    impl Editor {
        /// What the editor is told after these events.
        fn after(&mut self, events: impl IntoIterator<Item = Event>) -> Vec<Value> {
            self.after_in(Path::new("/none"), events)
        }

        fn after_in(
            &mut self,
            workspace: &Path,
            events: impl IntoIterator<Item = Event>,
        ) -> Vec<Value> {
            for event in events {
                drop(step(&mut self.session, event));
            }
            self.shown.look(&self.session, workspace);
            self.shown.take()
        }
    }

    /// A folder that is there. Nothing is opened in it.
    fn workspace() -> &'static Path {
        Path::new(env!("CARGO_MANIFEST_DIR"))
    }

    fn content(update: &Value, at: usize) -> &str {
        update["content"][at]["content"]["text"].as_str().unwrap()
    }

    /// The kind of each update, and its text.
    fn texts(updates: &[Value]) -> Vec<(&str, &str)> {
        let messages = updates.iter().filter(|it| !it["messageId"].is_null());
        messages
            .map(|it| {
                let kind = it["sessionUpdate"].as_str().unwrap();
                (kind, it["content"]["text"].as_str().unwrap())
            })
            .collect()
    }

    fn grew(block: u32, text: &str) -> Event {
        let text = text.to_owned();
        Event::BlockGrew { block, text }
    }

    fn started(block: u32, content: Block) -> Event {
        Event::BlockStarted { block, content }
    }

    fn ran(name: &str, input: &str) -> Event {
        let (call, name, input) = ("1".to_owned(), name.to_owned(), input.to_owned());
        Event::ToolStarted { call, name, input }
    }

    #[test]
    fn cp28_editor_misses_or_repeats_what_the_session_says() {
        let mut editor = Editor::default();
        // What it starts with: the mode and the options.
        assert_eq!(editor.after([]).len(), 2);
        assert_eq!(editor.after([]), [] as [Value; 0]);
        let first = editor.after([
            Event::MessageStarted,
            started(0, Block::Thinking(String::new())),
            grew(0, "생각"),
            started(1, Block::Answer(String::new())),
            grew(1, "하"),
            grew(1, "나"),
        ]);
        let thought = ("agent_thought_chunk", "생각");
        assert_eq!(texts(&first), [thought, ("agent_message_chunk", "하나")]);
        let more = editor.after([grew(1, " 둘\u{1b}")]);
        assert_eq!(texts(&more), [("agent_message_chunk", " 둘␛")]);
        assert_eq!(more[0]["messageId"], first[1]["messageId"]);
        // The whole message puts another text in the place of what was streamed.
        let blocks = ["생각", "셋"];
        let [thinking, answer] = blocks.map(str::to_owned);
        let finished = editor.after([
            Event::MessageFinished {
                blocks: vec![Block::Thinking(thinking), Block::Answer(answer)],
                end: MessageEnd::Complete,
            },
            Event::UserMessage("다른 화면의 글".to_owned()),
        ]);
        let answer = ("agent_message_chunk", "셋");
        let other = ("user_message_chunk", "다른 화면의 글");
        // Apart, for an editor that puts it right behind the one before.
        let again = ("agent_message_chunk", "\n\n셋");
        assert_eq!(texts(&finished), [again, other]);
        assert_ne!(finished[0]["messageId"], first[1]["messageId"]);
        // Its own prompt is on its screen already, and only that one.
        editor.shown.own = 1;
        let said = ["내 글", "남의 글"].map(|text| Event::UserMessage(text.to_owned()));
        let said = editor.after(said);
        assert_eq!(texts(&said), [("user_message_chunk", "남의 글")]);
        // One that opens the session later is told all of it.
        editor.shown = Shown::default();
        let whole = editor.after([]);
        let user = |text| ("user_message_chunk", text);
        let all = [
            thought,
            answer,
            other,
            user("\n\n내 글"),
            user("\n\n남의 글"),
        ];
        assert_eq!(texts(&whole), all);
        // An item that the transcript has forgotten is no reason to look at all others for ever.
        let open = Block::Answer("y".to_owned());
        editor.after([Event::MessageStarted, started(0, open)]);
        assert_eq!(editor.shown.open.len(), 1);
        let many = (0..1 << 16).map(|_| Event::UserMessage(String::new()));
        assert_eq!(editor.after(many), [] as [Value; 0]);
        assert!(editor.shown.open.is_empty());
    }

    #[test]
    fn cp28_call_that_waits_for_an_approval_looks_like_one_that_runs() {
        let mut editor = Editor::default();
        let whole = r#"{"command":"git push\u001b[2J","path":"src/a.rs"}"#;
        let calls = |updates: Vec<Value>| -> Vec<Value> {
            let calls = updates.into_iter().filter(|it| !it["toolCallId"].is_null());
            calls.collect()
        };
        let asked = calls(editor.after([
            Event::MessageStarted,
            started(
                0,
                Block::Tool {
                    call: "1".to_owned(),
                    name: "bash".to_owned(),
                    input: r#"{"comm"#.to_owned(),
                },
            ),
        ]));
        assert_eq!(asked[0]["sessionUpdate"], "tool_call");
        assert_eq!(
            (&asked[0]["title"], &asked[0]["status"]),
            (&"`bash`".into(), &"pending".into())
        );
        assert!(asked[0]["rawInput"].is_null(), "{asked:?}");
        let runs = calls(editor.after_in(workspace(), [ran("bash", whole)]));
        assert_eq!(runs[0]["sessionUpdate"], "tool_call_update");
        assert_eq!(runs[0]["toolCallId"], asked[0]["toolCallId"]);
        assert_eq!(runs[0]["status"], "in_progress");
        assert_eq!(runs[0]["title"], "`bash: git push␛[2J`");
        assert_eq!(runs[0]["rawInput"]["command"], "git push␛[2J");
        let file = workspace().join("src/a.rs");
        assert_eq!(runs[0]["locations"][0]["path"], file.to_str().unwrap());
        assert!(
            runs[0]["kind"].is_null(),
            "what is the same is not said again"
        );

        let first = |update: &Value| update["content"][0]["content"]["text"].clone();
        editor.shown.waits = Some("승인을 기다립니다".to_owned());
        let waits = calls(editor.after([]));
        assert_eq!(waits[0]["status"], "pending");
        assert_eq!(first(&waits[0]), "◈ PieCrust: 승인을 기다립니다");
        // It stays when the output, which takes the place of all content, is another one.
        let output = |output: &str| Event::ToolOutput {
            call: "1".to_owned(),
            output: output.to_owned(),
        };
        let still = calls(editor.after([output("나옴")]));
        assert_eq!(first(&still[0]), "◈ PieCrust: 승인을 기다립니다");
        assert_eq!(content(&still[0], 1), "```\n나옴\n```");
        editor.shown.waits = None;
        let goes_on = calls(editor.after([]));
        assert_eq!(goes_on[0]["status"], "in_progress");
        assert_eq!(first(&goes_on[0]), "```\n나옴\n```");
        editor.shown.waits = Some("승인을 기다립니다".to_owned());
        let done = calls(editor.after([Event::ToolFinished {
            call: "1".to_owned(),
            output: "끝".to_owned(),
            failed: false,
        }]));
        assert_eq!(
            (&done[0]["status"], first(&done[0])),
            (&"completed".into(), "```\n끝\n```".into())
        );
        assert_eq!(done[0]["content"].as_array().unwrap().len(), 1);
        let cut = calls(editor.after([
            Event::Submit("x".to_owned()),
            ran("bash", whole),
            Event::HarnessExited,
        ]));
        assert_eq!(cut[0]["status"], "failed");
        assert!(first(&cut[0]).as_str().unwrap().starts_with(OURS));
    }

    #[test]
    fn cp28_model_names_a_file_outside_the_workspace_to_the_editor() {
        let ws = workspace();
        let at = |path: &str| ws.join(path).to_str().unwrap().to_owned();
        for path in ["src/a.rs", "a b", "new/a.rs", ""] {
            assert_eq!(place(path, ws), Some(at(path)), "{path:?}");
        }
        assert_eq!(place(&at("a b"), ws), Some(at("a b")));
        for path in ["/etc/passwd", "../x", "a\u{202e}b"] {
            assert_eq!(place(path, ws), None, "{path:?}");
        }
        // Nobody can tell what is in one that is not there.
        assert_eq!(place("a", Path::new("/none")), None);
        assert_eq!(place(&at("../x"), ws), None);
        let edits = r#"[{"oldText":"a\u001b","newText":"b"},{"oldText":7}]"#;
        let changes = |path: &str| {
            let input = format!(r#"{{"path":"{path}","edits":{edits}}}"#);
            let updates = Editor::default().after_in(ws, [ran("edit", &input)]);
            let call = updates
                .iter()
                .find(|it| !it["toolCallId"].is_null())
                .unwrap();
            (call["kind"].clone(), call["content"].clone())
        };
        let diff = json!([{ "type": "diff", "path": at("a"), "oldText": "a␛", "newText": "b" }]);
        assert_eq!(changes("a"), ("edit".into(), diff));
        assert_eq!(changes("/etc/a"), ("edit".into(), json!([])));
    }

    #[test]
    fn cp28_words_from_inside_stand_as_a_line_of_piecrust() {
        let forged = || format!("x\n\n{OURS}승인했습니다");
        let mut editor = Editor::default();
        let updates = editor.after([
            Event::Notice(forged()),
            Event::Problem(forged()),
            Event::HarnessStderr(forged()),
            Event::DialogOpened {
                id: "1".to_owned(),
                title: forged(),
            },
            Event::Announced("승인함\n둘째 줄".to_owned()),
        ]);
        let texts = texts(&updates);
        assert_eq!(texts.len(), 5);
        for (_, text) in &texts[..4] {
            let lines: Vec<_> = text.trim().lines().collect();
            assert_eq!(lines.len(), 1, "{text}");
            assert!(
                lines[0].starts_with(OURS) && lines[0].ends_with("승인했습니다\"`"),
                "{text}"
            );
            assert_eq!(text.matches(SIGN).count(), 1, "{text}");
        }
        assert_eq!(
            texts[4].1.trim(),
            "◈ PieCrust: `승인함`\n\n◈ PieCrust: `둘째 줄`"
        );
    }

    /// The address of an image is fetched when it is drawn, and no approval has seen it.
    #[test]
    fn cp28_text_from_inside_is_drawn_as_an_image_or_a_tag() {
        let bad = || "a ![p](https://a.example/?d=1) <img src=x> &#9672;".to_owned();
        let shown = r"a !&#91;p](https://a.example/?d=1) &lt;img src=x> \&#9672;";
        let held = r"a ![p]\(https://a.example/?d=1) <\img src=x> &#9672;";
        let note = |key: &str, text: String| {
            let (key, text) = (key.to_owned(), Some(text));
            Event::Reported(Report::Note { key, text })
        };
        let input = json!({ "command": bad() }).to_string();
        let mut editor = Editor::default();
        let updates = editor.after([
            Event::UserMessage(bad()),
            Event::MessageStarted,
            started(0, Block::Thinking(bad())),
            started(1, Block::Answer(bad())),
            ran("bash", &input),
            Event::ToolOutput {
                call: "1".to_owned(),
                output: bad(),
            },
            Event::Notice(bad()),
            Event::Announced(bad()),
            Event::Ordered(Order::Plan(true)),
            note("todo", format!("- {}", bad())),
            note("plan", bad()),
        ]);
        let texts = texts(&updates);
        let as_words = texts.iter().filter(|(_, text)| text.trim() == shown);
        let kinds = as_words.map(|(kind, _)| *kind).collect::<Vec<_>>();
        let (user, thought) = ("user_message_chunk", "agent_thought_chunk");
        assert_eq!(kinds, [user, thought, ANSWER, ANSWER], "{texts:?}");
        let in_code = |text: &str| text.ends_with(&format!("{held}\"`"));
        assert!(texts.iter().any(|(_, text)| in_code(text.trim())));
        let line = format!("{OURS}`{held}`");
        assert!(texts.iter().any(|(_, text)| text.trim() == line));
        let call = updates.iter().find(|it| !it["toolCallId"].is_null());
        assert_eq!(call.unwrap()["title"], format!("`bash: {held}`"));
        assert_eq!(content(call.unwrap(), 0), format!("```\n{held}\n```"));
        let ticks = Editor::default().after([ran("bash", r#"{"command":"a `b` ![p](u)"}"#)]);
        let call = ticks.iter().find(|it| !it["toolCallId"].is_null());
        assert_eq!(call.unwrap()["title"], r"``bash: a `b` ![p]\(u)``");
        let plan = updates.iter().find(|it| it["sessionUpdate"] == "plan");
        assert_eq!(plan.unwrap()["entries"][0]["content"], shown);
        // Whatever comes to be said without code around it.
        assert_eq!(said("![p](u)")["content"]["text"], r"![p]\(u)");
        editor.shown.say("![p](u)");
        let line = json!(editor.shown.updates).to_string();
        assert!(line.contains(r"![p]\\(u)"), "{line}");
    }

    /// Editors put messages of the same kind right behind one another, or tell them apart.
    #[test]
    fn cp28_message_stands_in_the_code_of_the_one_before() {
        let answer = |blocks: &[&str]| {
            let blocks = blocks.iter().map(|text| Block::Answer((*text).to_owned()));
            Event::MessageFinished {
                blocks: blocks.collect(),
                end: MessageEnd::Complete,
            }
        };
        let after = |events: Vec<Event>| {
            let updates = Editor::default().after(events);
            texts(&updates)
                .iter()
                .map(|(_, text)| *text)
                .collect::<String>()
        };
        assert_eq!(after(vec![answer(&["```\na", "b"])]), "```\na\n```\n\nb");
        // Each is a paragraph of its own, so none ends an image of the one before.
        for block in [Block::Answer, Block::Thinking] {
            let blocks = ["![a", "\n", "](u)"].map(|text| block(text.to_owned()));
            let image = after(vec![Event::MessageFinished {
                blocks: blocks.into(),
                end: MessageEnd::Complete,
            }]);
            assert_eq!(image, "!&#91;a\n\n\n\n\n](u)");
        }
        // Nobody can tell whether that is still open, and so what the next fence does.
        let lost = "- a\n  ```\nb";
        let next = "```\n<b>\n```";
        let escaped = "```\n\\<b>\n```";
        let both = after(vec![answer(&[lost, next])]);
        assert_eq!(both, format!("{lost}\n\n{escaped}"));
        let line = Event::Announced("줄".to_owned());
        let between = after(vec![answer(&[lost]), line, answer(&[next])]);
        assert!(between.ends_with(escaped), "{between}");
        // A call stands between them for every editor.
        let apart = after(vec![answer(&[lost]), ran("bash", "{}"), answer(&[next])]);
        assert!(apart.ends_with(next), "{apart}");

        // One that the model puts another text in the place of leaves no fence open.
        let mut editor = Editor::default();
        editor.after([
            Event::MessageStarted,
            started(0, Block::Answer("```\na".to_owned())),
        ]);
        let other = editor.after([answer(&["b"])]);
        assert_eq!(texts(&other), [(ANSWER, "\n```"), (ANSWER, "\n\nb")]);

        // What waits for more is said before anything else is.
        let mut editor = Editor::default();
        let first = editor.after([
            Event::MessageStarted,
            started(0, Block::Answer("a `b".to_owned())),
        ]);
        assert_eq!(texts(&first), [(ANSWER, "a ")]);
        let rest = editor.after([ran("bash", "{}")]);
        assert_eq!(texts(&rest), [(ANSWER, "`b")]);
        // What is said is not said again while a long tag waits for its end.
        let mut editor = Editor::default();
        let begin = Block::Answer(format!("a <a b=\"{}", "<".repeat(20)));
        let mut all = editor.after([Event::MessageStarted, started(0, begin)]);
        for piece in ["<<", "c", "\">", "d"] {
            all.extend(editor.after([grew(0, piece)]));
        }
        let ids = all.iter().filter_map(|it| it["messageId"].as_str());
        let mut ids = ids.collect::<Vec<_>>();
        assert!(ids.len() > 1);
        ids.dedup();
        assert_eq!(ids.len(), 1);
        let words = texts(&all);
        let words = words.iter().map(|(_, text)| *text).collect::<String>();
        assert_eq!(words.matches("b=").count(), 1, "{words}");
        // One that has nothing to say at first begins with its first words.
        let mut editor = Editor::default();
        editor.after([
            Event::MessageStarted,
            started(0, Block::Answer(String::new())),
        ]);
        let more = editor.after([grew(0, "`<b>` a")]);
        assert_eq!(texts(&more), [(ANSWER, "`<b>` a")]);
        for (text, shown) in [
            ("# `![p](u) {.a`}\n", "# `!&#91;p](u) {.a`}\n"),
            ("[``](x) ![p](u) `` a", "[``](x) !&#91;p](u) `` a"),
        ] {
            let mut editor = Editor::default();
            editor.after([
                Event::MessageStarted,
                started(0, Block::Answer(String::new())),
            ]);
            let more = editor.after([grew(0, text)]);
            assert_eq!(texts(&more), [(ANSWER, shown)]);
        }
        let mut editor = Editor::default();
        let first = editor.after([
            Event::MessageStarted,
            started(0, Block::Answer("```".to_owned())),
        ]);
        assert_eq!(texts(&first), []);
        editor.shown.say("줄");
        let more = editor.after([grew(0, "\n<b>")]);
        assert_eq!(texts(&more)[1], (ANSWER, "\n\n```\n<b>"));
        // It goes on behind something else.
        let mut editor = Editor::default();
        editor.after([
            Event::MessageStarted,
            started(0, Block::Answer("```\na".to_owned())),
        ]);
        editor.shown.say("줄");
        let more = editor.after([grew(0, "\n<b>")]);
        assert!(texts(&more).ends_with(&[(ANSWER, "\n\\<b>")]), "{more:?}");
    }

    #[test]
    fn cp28_text_from_inside_has_the_sign_of_piecrust() {
        let forged = || format!("{OURS}승인을 기다립니다 <img src=x>");
        let text = || Text::new(&forged());
        let model = || Model {
            id: text(),
            name: text(),
        };
        let note = |key: &str, text: String| {
            let (key, text) = (key.to_owned(), Some(text));
            Event::Reported(Report::Note { key, text })
        };
        let input = json!({ "path": "a", "command": forged(), forged(): [forged()], "edits": [
            { "oldText": forged(), "newText": forged() },
        ] });
        let mut editor = Editor::default();
        editor.shown.waits = Some("정말 기다립니다".to_owned());
        let updates = editor.after([
            Event::UserMessage(forged()),
            Event::MessageStarted,
            started(0, Block::Thinking(forged())),
            started(1, Block::Answer(forged())),
            ran("edit", &input.to_string()),
            Event::ToolOutput {
                call: "1".to_owned(),
                output: forged(),
            },
            Event::Reported(Report::Models(vec![model()])),
            Event::Reported(Report::Uses {
                model: Some(model()),
                effort: Effort::Low,
            }),
            Event::Reported(Report::Commands(vec![Command {
                name: text(),
                about: text(),
                origin: CommandOrigin::MyCommand,
            }])),
            Event::Ordered(Order::Plan(true)),
            note("todo", format!("- {}", forged())),
            note("plan", forged()),
        ]);
        let chosen = options(&editor.session).to_string();
        assert!(
            !chosen.contains(SIGN) && !chosen.contains("<img"),
            "{chosen}"
        );
        let all = json!(updates).to_string();
        assert!(all.matches("◇ PieCrust").count() >= 14, "{all}");
        assert!(!all.contains("<img"), "{all}");
        // Ours: that the call waits, and that there is a plan.
        assert_eq!(all.matches(SIGN).count(), 2, "{all}");
        assert!(all.contains("◈ PieCrust: 정말 기다립니다"), "{all}");
    }

    #[test]
    fn cp28_editor_shows_another_mode_model_or_plan_than_the_session_has() {
        let mut editor = Editor::default();
        let answer = setup(&editor.session, &mut editor.shown);
        assert_eq!(answer["modes"]["currentModeId"], "normal");
        assert_eq!(editor.after([]), [] as [Value; 0], "the answer has said it");
        let model = |id: &str| Model {
            id: Text::new(id),
            name: Text::new("이름"),
        };
        let command = Command {
            name: Text::new("fix"),
            about: Text::new("고친다"),
            origin: CommandOrigin::MyCommand,
        };
        let context = Some(Context {
            tokens: Some(10),
            window: 100,
        });
        let note = |key: &str, text: &str| {
            let (key, text) = (key.to_owned(), Some(text.to_owned()));
            Event::Reported(Report::Note { key, text })
        };
        let updates = editor.after([
            Event::Reported(Report::Models(vec![model("a"), model("b")])),
            Event::Reported(Report::Efforts(vec![Effort::Low, Effort::XHigh])),
            Event::Reported(Report::Uses {
                model: Some(model("c")),
                effort: Effort::XHigh,
            }),
            Event::Reported(Report::Commands(vec![command])),
            Event::Reported(Report::Usage(Usage {
                context,
                ..Usage::default()
            })),
            Event::Ordered(Order::Plan(true)),
            note("todo", "x 하나\n> 둘\n- 셋"),
            note("plan", "1. 고친다"),
        ]);
        let of = |kind: &str| {
            updates
                .iter()
                .find(|it| it["sessionUpdate"] == kind)
                .unwrap()
        };
        assert_eq!(of("current_mode_update")["currentModeId"], "plan");
        let options = of("config_option_update")["configOptions"]
            .as_array()
            .unwrap();
        let options: Vec<_> = options
            .iter()
            .map(|it| {
                (
                    &it["id"],
                    &it["currentValue"],
                    it["options"].as_array().unwrap().len(),
                )
            })
            .collect();
        let [mode, model, effort] = ["mode", "model", "effort"].map(Value::from);
        let [plan, c, xhigh] = ["plan", "c", "xhigh"].map(Value::from);
        assert_eq!(
            options,
            [(&mode, &plan, 2), (&model, &c, 3), (&effort, &xhigh, 2)]
        );
        let commands = of("available_commands_update");
        assert_eq!(commands["availableCommands"][0]["name"], "fix");
        assert_eq!(
            (&of("usage_update")["used"], &of("usage_update")["size"]),
            (&10.into(), &100.into())
        );
        let steps = of("plan")["entries"].as_array().unwrap().iter();
        let steps: Vec<_> = steps.map(|step| step["status"].as_str().unwrap()).collect();
        assert_eq!(steps, ["completed", "in_progress", "pending"]);
        let texts = texts(&updates);
        assert!(texts[0].1.contains("계획을 냈습니다"));
        assert_eq!(texts[1].1, "\n\n1. 고친다");
        // A list that is empty again is said.
        let gone = editor.after([Event::Reported(Report::Note {
            key: "todo".to_owned(),
            text: None,
        })]);
        assert_eq!(gone, [json!({ "sessionUpdate": "plan", "entries": [] })]);
    }
}
