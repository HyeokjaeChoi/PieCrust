//! One session that the editor has open: what waits for it, and what it is told.

use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant};

use piecrust_client::approval::RequestId;
use piecrust_client::attach::{Folders, written};
use piecrust_client::{Asking, Command, Commands, Update};
use piecrust_core::status::{Effort, Order};
use piecrust_core::{
    Effect, Event, Item, ItemId, MessageEnd, Progress, PromptAnswer, Session, Text, Turn, quoted,
    step,
};
use serde_json::{Value, json};

use crate::shared::marks::code;
use crate::shared::prompt::{self, Place, Prompt};
use crate::shared::shown::{EFFORT, MODE, MODEL, NORMAL, PLAN, Shown, options, setup};
use crate::shared::wire::{Fault, Out, put, repeated};

/// How long the session may take to say which models it has, and to use another one.
const PATIENCE: Duration = Duration::from_secs(10);
/// Choices of the editor that have not come back.
const MOST_CHOICES: usize = 8;
/// What a question of the model gets. The editor has no place for it, and its user is there.
const ASK_IN_WORDS: &str = "the user cannot answer here: their editor shows no questions. Write \
    the question and its choices as your answer and end your turn. They answer with their next \
    message.";

pub(super) struct Talk {
    /// Empty before a new session is open.
    pub(super) id: String,
    commands: Commands,
    /// Where it works on the disk.
    folders: Folders,
    session: Session,
    shown: Shown,
    asking: Asking,
    /// The approval that the editor has been told of.
    told: Option<RequestId>,
    /// The question of the model that was seen last, and whether it got an answer here.
    asked: Option<(String, bool)>,
    opening: Option<Opening>,
    running: Option<Running>,
    choices: Vec<Choice>,
}

/// The request that opens it.
struct Opening {
    request: Value,
    /// The editor wants all that was said.
    replays: bool,
    /// MCP servers that the editor has brought.
    servers: usize,
    /// When the session came.
    since: Option<Instant>,
}

/// The prompt of the editor.
struct Running {
    request: Value,
    text: String,
    /// The session has taken it.
    sent: bool,
    /// The number that the answer of the harness to it carries.
    number: Option<u64>,
    stopped: bool,
    end: End,
}

enum End {
    Whole,
    /// The last message stopped early.
    Cut,
    /// Why, in the words of the harness.
    Failed(String),
    /// Nobody knows whether the session has read the prompt.
    Lost,
}

impl End {
    /// How the last run ended, as its conversation tells it.
    fn of(session: &Session) -> Self {
        let mut problem = None;
        for (_, item) in session.transcript().iter().rev() {
            let failed = |why: &Text| Self::Failed(why.as_str().to_owned());
            match item {
                Item::Problem(why) => problem = problem.or(Some(why)),
                Item::Answer(_, Progress::Cut) | Item::Thinking(_, Progress::Cut) => {
                    return problem.map_or(Self::Cut, failed);
                }
                // What an extension said behind it is no end.
                Item::Answer(..) | Item::Thinking(..) => return Self::Whole,
                Item::User(_) | Item::Tool(_) => return problem.map_or(Self::Whole, failed),
                _ => {}
            }
        }
        Self::Whole
    }
}

fn newest(session: &Session) -> Option<ItemId> {
    let newest = session.transcript().iter().next_back();
    newest.map(|(id, _)| id)
}

/// Another mode, model or effort.
struct Choice {
    request: Value,
    order: Order,
    /// The editor wants all options back.
    lists: bool,
    since: Instant,
    done: bool,
}

impl Choice {
    fn holds(&self, session: &Session) -> bool {
        let status = session.status();
        match &self.order {
            Order::Plan(plans) => session.plans() == *plans,
            Order::Model(id) => status.model.as_ref().is_some_and(|it| it.id.as_str() == id),
            Order::Effort(effort) => status.effort == Some(*effort),
            _ => false,
        }
    }
}

impl Talk {
    pub(super) fn new(
        id: String,
        commands: Commands,
        request: Value,
        replays: bool,
        servers: usize,
    ) -> Self {
        Self {
            id,
            commands,
            folders: Folders::default(),
            session: Session::default(),
            shown: Shown::default(),
            asking: Asking::default(),
            told: None,
            asked: None,
            opening: Some(Opening {
                request,
                replays,
                servers,
                since: None,
            }),
            running: None,
            choices: Vec::new(),
        }
    }

    pub(super) fn opens(&self) -> bool {
        self.opening.is_some()
    }

    /// Whether the editor waits for something here.
    pub(super) fn is_busy(&self) -> bool {
        self.opens() || self.running.is_some() || !self.choices.is_empty()
    }

    pub(super) fn prompts_for(&self, request: Option<&Value>) -> bool {
        let running = self.running.as_ref();
        running.is_some_and(|running| Some(&running.request) == request)
    }

    pub(super) fn prompt(
        &mut self,
        request: &Value,
        blocks: Option<&Value>,
        home: &Path,
    ) -> Result<(), Fault> {
        if self.running.is_some() {
            return Err(Fault::failed("앞의 프롬프트가 아직 돕니다"));
        }
        if self.session.turn() == Turn::Ended {
            return Err(Fault::failed("이 세션은 끝났습니다. 다시 열면 이어집니다"));
        }
        // Nothing is queued: the editor would show two turns that end as one.
        if self.session.turn() != Turn::Idle || !self.session.takes_prompts() {
            let why = "이 세션은 다른 화면에서 시킨 일을 하고 있습니다. 끝난 뒤에 보내세요";
            return Err(Fault::failed(why));
        }
        let place = Place {
            home,
            folders: &self.folders,
        };
        let Prompt { text, files } = prompt::read(blocks, &place)?;
        let command = match files.is_empty() {
            true => Command::Submit(text.clone()),
            false => Command::Attach {
                text: text.clone(),
                steers: false,
                files,
            },
        };
        self.send(command)?;
        self.running = Some(Running {
            request: request.clone(),
            text,
            sent: false,
            number: None,
            stopped: false,
            end: End::Whole,
        });
        Ok(())
    }

    /// Stops the prompt of the editor, and with it each approval that it waits for. What another UI
    /// has started goes on.
    pub(super) fn cancel(&mut self) {
        if let Some(running) = &mut self.running {
            running.stopped = true;
            drop(self.commands.try_send(Command::Abort(self.session.run())));
        }
    }

    pub(super) fn set_mode(&mut self, request: &Value, mode: &str) -> Result<(), Fault> {
        self.choose(request, false, MODE, mode)
    }

    pub(super) fn set_option(
        &mut self,
        request: &Value,
        option: &str,
        value: &str,
    ) -> Result<(), Fault> {
        self.choose(request, true, option, value)
    }

    fn choose(
        &mut self,
        request: &Value,
        lists: bool,
        option: &str,
        value: &str,
    ) -> Result<(), Fault> {
        let order = match (option, value) {
            (MODE, PLAN) => Order::Plan(true),
            (MODE, NORMAL) => Order::Plan(false),
            (MODEL, model) => Order::Model(model.to_owned()),
            (EFFORT, effort) => {
                let effort = serde_json::from_value::<Effort>(effort.into());
                Order::Effort(effort.map_err(|_| unknown(value))?)
            }
            (MODE, _) => return Err(unknown(value)),
            _ => return Err(unknown(option)),
        };
        if self.choices.len() >= MOST_CHOICES {
            return Err(Fault::failed("앞에서 바꾼 것이 아직 적용되지 않았습니다"));
        }
        let mut choice = Choice {
            request: request.clone(),
            order,
            lists,
            since: Instant::now(),
            done: false,
        };
        choice.done = choice.holds(&self.session) && self.choices.is_empty();
        if !choice.done {
            // Only what the session offers, as in every UI.
            let known = matches!(choice.order, Order::Plan(_)) || choice.holds(&self.session);
            if !known && !self.session.takes(&choice.order) {
                return Err(unknown(value));
            }
            self.send(Command::Order(choice.order.clone()))?;
        }
        self.choices.push(choice);
        Ok(())
    }

    fn send(&self, command: Command) -> Result<(), Fault> {
        let sent = self.commands.try_send(command);
        sent.map_err(|_| Fault::failed("세션이 따라오지 못하거나 끝났습니다"))
    }

    /// An error is the end of it.
    pub(super) fn take(&mut self, update: Update) -> Result<(), Fault> {
        match update {
            Update::Attached {
                id,
                folder,
                session,
                ..
            } => {
                let news = newest(&self.session) != newest(&session);
                (self.id, self.folders, self.session) = (id, folder, *session);
                // What ended meanwhile is not told as an event.
                if let Some(running) = &mut self.running
                    && running.sent
                    && news
                    && !matches!(running.end, End::Lost)
                {
                    running.end = End::of(&self.session);
                }
                // The answer may have been lost with the connection.
                self.asked.take_if(|(_, answered)| *answered);
                self.question();
                // What still waits comes again.
                self.asking = Asking::default();
                if let Some(opening) = &mut self.opening {
                    opening.since = opening.since.or(Some(Instant::now()));
                }
            }
            Update::Event(event) => self.event(event),
            Update::Approval(event) => {
                self.asking.take(event);
            }
            Update::Returned(_) => {
                if let Some(running) = &mut self.running {
                    (running.sent, running.end) = (true, End::Lost);
                }
            }
            Update::OtherBuild => {
                let why =
                    "다른 빌드의 PieCrust가 이 세션을 돌리고 있습니다. 거기서 끝낸 뒤에 여세요";
                return Err(Fault::failed(why));
            }
            Update::Problem(why) if self.opens() => return Err(Fault::failed(code(why.as_str()))),
            Update::Problem(why) => self.say(&code(why.as_str())),
            Update::Found(..)
            | Update::Servers(_)
            // Nothing here watches a page or takes from one.
            | Update::Browser(_)
            | Update::Picture(_)
            | Update::Copied(_)
            | Update::Taken(_)
            | Update::Sessions(_)
            | Update::Kept(..)
            | Update::PartOpened(..)
            | Update::Diagnosis(_) => {}
        }
        let waits = self.asking.card("").map(|card| {
            format!(
                "승인을 기다립니다 ({}). 여기서는 답할 수 없습니다. 터미널에서 piecrust --resume {} \
                 를 실행하거나 PieCrust 앱에서 이 세션을 여세요. {}",
                card.kind, self.id, card.until
            )
        });
        if let Some(line) = &waits
            && let Some(question) = self.asking.question()
            && self.told.as_ref() != Some(&question.id)
        {
            self.told = Some(question.id.clone());
            self.say(line);
        }
        self.shown.waits = waits;
        Ok(())
    }

    fn event(&mut self, event: Event) {
        let mut is_ours = false;
        if let Some(running) = &mut self.running {
            match &event {
                Event::Submit(text) if !running.sent && written(text) == written(&running.text) => {
                    (running.sent, is_ours) = (true, true);
                    self.shown.own = 1;
                }
                Event::Abort => running.stopped = true,
                Event::MessageFinished { end, .. } => {
                    running.end = match end {
                        MessageEnd::Complete => End::Whole,
                        MessageEnd::Cut => End::Cut,
                        MessageEnd::Failed(why) => End::Failed(why.clone()),
                    };
                }
                Event::PromptAnswered(number, PromptAnswer::Refused(why))
                    if running.number == Some(*number) =>
                {
                    running.end = End::Failed(why.clone());
                }
                _ => {}
            }
        }
        let effects = step(&mut self.session, event);
        if let Some(running) = self.running.as_mut().filter(|_| is_ours) {
            running.number = effects.iter().find_map(|effect| match effect {
                Effect::SendPrompt(number, _) | Effect::SendSteer(number, _) => Some(*number),
                _ => None,
            });
        }
        for choice in &mut self.choices {
            choice.done |= choice.holds(&self.session);
        }
        self.question();
    }

    /// Answers the question of the model if it is new. In a run that another UI has started, that
    /// UI answers.
    fn question(&mut self) {
        let asked = self.session.question();
        let new = asked.map(|asked| (asked.id.clone(), code(&quoted(asked.text.as_str()))));
        let seen = self.asked.as_ref().map(|(id, _)| id);
        if new.as_ref().map(|(id, _)| id) == seen {
            return;
        }
        let answers = self.running.as_ref().is_some_and(|running| running.sent);
        self.asked = new.as_ref().map(|(id, _)| (id.clone(), answers));
        if let Some((id, words)) = new.filter(|_| answers) {
            let answer = Some(ASK_IN_WORDS.to_owned());
            // If it does not fit, the question waits, and a screen of PieCrust can answer.
            drop(self.commands.try_send(Command::Reply { id, answer }));
            self.say(&format!(
                "에이전트의 질문을 답에 적으라고 돌려주었습니다: {words}"
            ));
        }
    }

    /// Behind all that the session has said until now.
    fn say(&mut self, line: &str) {
        self.shown.look(&self.session, &self.folders.workspace);
        self.shown.say(line);
    }

    /// Tells the editor what is new, and answers what is done.
    pub(super) fn settle<W: Write>(&mut self, out: &mut Out<W>) {
        if let Some(opening) = &self.opening {
            let Some(since) = opening.since else { return };
            let status = self.session.status();
            let knows = status.model.is_some() && !status.models.is_empty();
            if !knows && self.session.turn() != Turn::Ended && since.elapsed() < PATIENCE {
                return;
            }
        }
        if let Some(opening) = self.opening.take() {
            let mut answer = setup(&self.session, &mut self.shown);
            if opening.replays {
                self.tell(out);
            } else {
                // The editor learns the name here, so nothing can come before it.
                put(&mut answer, "sessionId", self.id.as_str().into());
            }
            out.answer(&opening.request, Ok(answer));
            if opening.servers > 0 {
                self.say(&format!(
                    "편집기가 준 MCP 서버 {}개는 쓰지 않습니다. 쓰려면 mcp.toml에 적으세요",
                    opening.servers
                ));
            }
        }
        self.tell(out);
        let all = options(&self.session);
        self.choices.retain(|choice| {
            let late = choice.since.elapsed() > PATIENCE;
            if choice.done || late && choice.holds(&self.session) {
                let answer = match choice.lists {
                    true => json!({ "configOptions": all }),
                    false => json!({}),
                };
                out.answer(&choice.request, Ok(answer));
            } else if late {
                out.answer(
                    &choice.request,
                    Err(Fault::failed("세션이 바꾸지 않았습니다")),
                );
            }
            !choice.done && !late
        });
        let over = matches!(self.session.turn(), Turn::Idle | Turn::Ended);
        if let Some(running) = self.running.take_if(|running| running.sent && over) {
            self.shown.own = 0;
            out.answer(&running.request, self.outcome(&running));
        }
    }

    fn tell<W: Write>(&mut self, out: &mut Out<W>) {
        self.shown.look(&self.session, &self.folders.workspace);
        for update in self.shown.take() {
            out.update(&self.id, update);
        }
    }

    fn outcome(&self, running: &Running) -> Result<Value, Fault> {
        let stopped = |reason: &str| Ok(json!({ "stopReason": reason }));
        if running.stopped {
            return stopped("cancelled");
        }
        if self.session.turn() == Turn::Ended {
            return Err(Fault::failed("세션이 끝났습니다. 다시 열면 이어집니다"));
        }
        match &running.end {
            End::Whole => stopped("end_turn"),
            End::Cut => stopped("max_tokens"),
            End::Failed(why) => {
                let mut why = format!(
                    "끝까지 하지 못했습니다: {}",
                    code(&quoted(Text::new(why).as_str()))
                );
                // It may be why.
                if let Some(problem) = self.session.cost().problem() {
                    why += &format!(". {problem} 한도는 PieCrust의 화면에서 바꿉니다");
                }
                Err(Fault::failed(why))
            }
            End::Lost => {
                let why = "세션이 이 프롬프트를 받지 않았거나, 받았는지 알 수 없습니다";
                Err(Fault::failed(why))
            }
        }
    }

    /// The editor wants no more of it.
    pub(super) fn close<W: Write>(&mut self, out: &mut Out<W>) {
        self.cancel();
        if let Some(running) = self.running.take() {
            let answer = json!({ "stopReason": "cancelled" });
            out.answer(&running.request, Ok(answer));
        }
        self.fail(out, &Fault::failed("세션을 닫았습니다"));
    }

    /// Nothing more comes from the session, so nothing may wait for it.
    pub(super) fn fail<W: Write>(&mut self, out: &mut Out<W>, fault: &Fault) {
        if !self.opens() {
            self.tell(out);
        }
        let opening = self.opening.take().map(|opening| opening.request);
        let running = self.running.take().map(|running| running.request);
        let choices = self.choices.drain(..).map(|choice| choice.request);
        for request in opening.into_iter().chain(running).chain(choices) {
            out.answer(&request, Err(fault.clone()));
        }
    }
}

fn unknown(value: &str) -> Fault {
    Fault::wrong(format!("고를 수 없는 값입니다: {}", repeated(value)))
}

#[cfg(all(test, unix))]
#[expect(
    clippy::unwrap_used,
    reason = "clippy exempts test functions, but not the helpers they share"
)]
mod tests {
    use piecrust_client::approval::{self, Ending, Question, What};
    use piecrust_client::{Config, SessionId, connect};
    use piecrust_core::Block;
    use piecrust_core::cost::Cost;
    use piecrust_core::status::{Model, Report};

    use super::*;

    const ID: &str = "0000000000000001";

    /// A link that leads nowhere, and an open session.
    fn talk() -> Talk {
        let config = Config {
            program: "/none".into(),
            home: "/none".into(),
        };
        let commands = connect(config, None).commands;
        let mut talk = Talk::new(ID.to_owned(), commands, json!(1), false, 0);
        let model = Model {
            id: Text::new("a"),
            name: Text::new("a"),
        };
        let mut session = Session::default();
        for report in [
            Report::Models(vec![model.clone()]),
            Report::Uses {
                model: Some(model),
                effort: Effort::Low,
            },
        ] {
            drop(step(&mut session, Event::Reported(report)));
        }
        talk.take(attached(session)).unwrap();
        talk
    }

    fn attached(session: Session) -> Update {
        Update::Attached {
            id: ID.to_owned(),
            workspace: Text::new("/ws"),
            folder: "/ws".into(),
            session: Box::new(session),
        }
    }

    /// What the editor reads now.
    fn told(talk: &mut Talk) -> Vec<Value> {
        let mut out = Out::new(Vec::new());
        talk.settle(&mut out);
        let written = String::from_utf8(out.into_inner()).unwrap();
        let lines = written.lines().map(serde_json::from_str);
        lines.map(Result::unwrap).collect()
    }

    fn runs(talk: &mut Talk, text: &str) {
        let blocks = json!([{ "type": "text", "text": text }]);
        let request = json!(2);
        talk.prompt(&request, Some(&blocks), Path::new("/none"))
            .unwrap();
        let input = "{}".to_owned();
        for event in [
            Event::Submit(text.to_owned()),
            Event::RunStarted,
            Event::ToolStarted {
                call: "1".to_owned(),
                name: "bash".to_owned(),
                input,
            },
        ] {
            talk.take(Update::Event(event)).unwrap();
        }
    }

    #[test]
    fn cp28_editor_does_not_hear_that_nobody_answered() {
        let mut talk = talk();
        let opened = told(&mut talk);
        assert_eq!(opened[0]["result"]["sessionId"], ID);
        runs(&mut talk, "push");
        told(&mut talk);
        let id = RequestId {
            session: SessionId::new(1),
            process: 1,
            number: 1,
        };
        let question = Question {
            id: id.clone(),
            what: What::Host("new.example".to_owned()),
            warnings: Vec::new(),
            unknown: 0,
            unanswered: None,
            expires: 0,
            hold: Duration::ZERO,
        };
        let asked = || Update::Approval(approval::Event::Asked(question.clone()));
        talk.take(asked()).unwrap();
        let waits = told(&mut talk);
        let text = |update: &Value| update["params"]["update"]["content"]["text"].to_string();
        let lines = |all: &[Value]| all.iter().filter(|it| text(it).contains("승인을")).count();
        assert_eq!(lines(&waits), 1, "{waits:?}");
        let status = |all: &[Value]| {
            let calls = all
                .iter()
                .map(|it| it["params"]["update"]["status"].clone());
            calls.filter(|status| !status.is_null()).collect::<Vec<_>>()
        };
        assert_eq!(status(&waits), ["pending"]);
        assert!(
            !waits
                .iter()
                .any(|it| it.to_string().contains("new.example"))
        );
        // The same one again, over a connection that was made anew, is said once.
        let session = talk.session.clone();
        talk.take(attached(session)).unwrap();
        talk.take(asked()).unwrap();
        assert_eq!(told(&mut talk), [] as [Value; 0]);
        // Half an hour later. The session says it in the conversation.
        let ending = Ending::Expired;
        talk.take(Update::Approval(approval::Event::Ended { id, ending }))
            .unwrap();
        let line = "만료됨 · 도메인 · new.example. 제때 답이 없어 열지 않았습니다.";
        talk.take(Update::Event(Event::Announced(line.to_owned())))
            .unwrap();
        let over = told(&mut talk);
        assert_eq!(status(&over), ["in_progress"]);
        assert!(
            over.iter()
                .any(|it| text(it).contains(&format!("◈ PieCrust: `{line}`")))
        );
    }

    #[test]
    fn cp28_prompt_ends_in_another_way_than_its_run() {
        let failed = |why: &str| MessageEnd::Failed(why.to_owned());
        let message = |end| Event::MessageFinished {
            blocks: Vec::new(),
            end,
        };
        let refused =
            |number| Event::PromptAnswered(number, PromptAnswer::Refused("no".to_owned()));
        for (events, reason) in [
            (vec![message(MessageEnd::Complete)], Some("end_turn")),
            (vec![message(MessageEnd::Cut)], Some("max_tokens")),
            (
                vec![message(failed("529")), message(MessageEnd::Complete)],
                Some("end_turn"),
            ),
            (vec![message(failed("529"))], None),
            // Of a prompt of another screen.
            (
                vec![message(MessageEnd::Complete), refused(1)],
                Some("end_turn"),
            ),
            (vec![refused(0)], None),
            (vec![Event::HarnessExited], None),
            // By another UI.
            (vec![Event::Abort, Event::AbortConfirmed], Some("cancelled")),
        ] {
            let mut talk = talk();
            told(&mut talk);
            runs(&mut talk, "x");
            assert!(told(&mut talk).iter().all(|it| it["id"].is_null()));
            let answered = Event::PromptAnswered(0, PromptAnswer::Started);
            for event in [answered]
                .into_iter()
                .chain(events)
                .chain([Event::RunSettled])
            {
                talk.take(Update::Event(event)).unwrap();
            }
            let end = told(&mut talk).pop().unwrap();
            assert_eq!(end["id"], 2, "{end}");
            assert_eq!(end["result"]["stopReason"].as_str(), reason, "{end}");
            assert_eq!(end["error"].is_null(), reason.is_some());
            assert!(talk.running.is_none());
        }
        // The limit is named where it may be why, and only there.
        for (end, named) in [(failed("429"), true), (MessageEnd::Complete, false)] {
            let mut talk = talk();
            told(&mut talk);
            runs(&mut talk, "x");
            let cost = Cost {
                over: true,
                ..Cost::default()
            };
            let answered = Event::PromptAnswered(0, PromptAnswer::Started);
            for event in [
                answered,
                message(end),
                Event::Costs(cost),
                Event::RunSettled,
            ] {
                talk.take(Update::Event(event)).unwrap();
            }
            let end = told(&mut talk).pop().unwrap().to_string();
            assert_eq!(end.contains("한도를 올리거나"), named, "{end}");
            assert_eq!(end.contains("end_turn"), !named, "{end}");
        }
        // One that the session has not taken.
        let mut talk = talk();
        told(&mut talk);
        let blocks = json!([{ "type": "text", "text": "x" }]);
        let sent = talk.prompt(&json!(2), Some(&blocks), Path::new("/none"));
        assert_eq!(sent, Ok(()));
        assert_eq!(told(&mut talk), [] as [Value; 0], "it has not begun");
        talk.take(Update::Returned("x".to_owned())).unwrap();
        assert_eq!(told(&mut talk)[0]["error"]["code"], -32603);
    }

    /// The session as it is after these events, which this link did not hear.
    fn meanwhile(talk: &mut Talk, events: impl IntoIterator<Item = Event>) {
        let mut session = talk.session.clone();
        for event in events {
            drop(step(&mut session, event));
        }
        talk.take(attached(session)).unwrap();
    }

    #[test]
    fn cp28_run_that_failed_without_a_connection_looks_whole() {
        let message = |text: &str, end| Event::MessageFinished {
            blocks: match text {
                "" => Vec::new(),
                text => vec![Block::Answer(text.to_owned())],
            },
            end,
        };
        let whole = || message("a", MessageEnd::Complete);
        let failed = || MessageEnd::Failed("529".to_owned());
        for (events, said) in [
            (vec![message("", failed())], "529"),
            (vec![message("a", failed())], "529"),
            (vec![message("a", failed()), whole()], "end_turn"),
            (vec![message("a", MessageEnd::Cut)], "max_tokens"),
            // An extension has said more than the run.
            (vec![whole(), Event::Problem("x".to_owned())], "end_turn"),
            (vec![], "end_turn"),
        ] {
            let mut talk = talk();
            told(&mut talk);
            runs(&mut talk, "x");
            let answered = Event::PromptAnswered(0, PromptAnswer::Started);
            talk.take(Update::Event(answered)).unwrap();
            told(&mut talk);
            let names = format!("{events:?}");
            meanwhile(&mut talk, events.into_iter().chain([Event::RunSettled]));
            let end = told(&mut talk).pop().unwrap();
            assert_eq!(end["id"], 2, "{names}: {end}");
            assert!(end.to_string().contains(said), "{names}: {end}");
        }
    }

    #[test]
    fn cp28_question_of_the_model_waits_or_is_answered_for_another_screen() {
        let asked = |id: &str| Event::Asked {
            id: id.to_owned(),
            question: "어느 것?".to_owned(),
            choices: vec!["a".to_owned()],
        };
        let answers = |talk: &mut Talk| {
            let told = json!(told(talk)).to_string();
            told.matches("에이전트의 질문을").count()
        };
        let mut talk = talk();
        told(&mut talk);
        // In a run that the editor has not started.
        for event in [
            Event::Submit("x".to_owned()),
            Event::RunStarted,
            asked("1"),
            Event::Notice("x".to_owned()),
        ] {
            talk.take(Update::Event(event)).unwrap();
        }
        assert!(talk.session.question().is_some());
        assert_eq!(answers(&mut talk), 0);
        meanwhile(&mut talk, []);
        assert_eq!(answers(&mut talk), 0);

        let mut talk = self::talk();
        told(&mut talk);
        runs(&mut talk, "x");
        talk.take(Update::Event(asked("1"))).unwrap();
        assert_eq!(answers(&mut talk), 1);
        talk.take(Update::Event(Event::Notice("x".to_owned())))
            .unwrap();
        assert_eq!(answers(&mut talk), 0, "once");
        // The answer may have been lost with the connection.
        meanwhile(&mut talk, []);
        assert_eq!(answers(&mut talk), 1);
        let reply = Event::Reply {
            id: "1".to_owned(),
            answer: None,
        };
        meanwhile(&mut talk, [reply.clone()]);
        assert_eq!(answers(&mut talk), 0);
        // One that came without a connection.
        meanwhile(&mut talk, [asked("2")]);
        assert_eq!(answers(&mut talk), 1);
    }
}
