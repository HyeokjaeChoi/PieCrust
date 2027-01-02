//! One run: find or start the session, give it the prompt, follow it to its end and end it.

use std::io;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

use piecrust_client::approval::{self, Answer, Question, RequestId, What};
use piecrust_client::plugins::Manage;
use piecrust_client::{
    Ask, Command, Commands, Config, Found, Open, SessionEntry, Update, connect, here, last_in,
};
use piecrust_core::keys::how;
use piecrust_core::status::Order;
use piecrust_core::{
    Event, Item, MessageEnd, PromptAnswer, Session, Text, Turn, images, quoted, search, step,
};
use serde_json::json;

use crate::shared::args::{Args, Which};
use crate::shared::report::{Report, clean, long};

pub(super) const NOT_HERE: &str =
    "홈 폴더와 최상위 폴더에서는 시작하지 않습니다. 작업할 폴더에서 실행하세요";
/// How often the loop looks at the time and the signals.
const LOOK: Duration = Duration::from_millis(100);
/// How long the session may take to say what it can, and to end.
const PATIENCE: Duration = Duration::from_secs(60);
/// The words of a run that needs more than `--max-cost`, or than the limit of its session.
const COST: &str = "비용 한도에 닿았습니다";
const HELD: &str = "비용 한도까지 남은 금액을 다른 요청이 잡아 두고 있었습니다";
/// What a question of the model gets here. A run that waited for an answer would never end.
const NOBODY: &str = "no one is there: this run has no user. Decide yourself, and say what you \
    assumed.";
/// What the TUI calls what the harness wrote. It comes from inside the sandbox.
const INSIDE: &str = "샌드박스 안 pi의 오류 출력";
/// A run that has just ended takes a moment to leave its session.
const STILL_RUNNING: Duration = Duration::from_secs(5);

/// How it went, and why if not well.
enum Outcome {
    Done,
    Failed(String),
    Limit(String),
    /// By this signal.
    Interrupted(i32),
}

enum Phase {
    /// Looks in the list for the session to continue.
    Finding {
        since: Instant,
        again: Option<Instant>,
    },
    Opening,
    /// Chooses model and effort, sets the limit, turns on the search and the images, before the prompt.
    Choosing {
        since: Instant,
        model: bool,
        effort: bool,
        limit: bool,
        search: bool,
        images: bool,
    },
    Running {
        sent: bool,
    },
}

struct Run {
    args: Args,
    prompt: String,
    commands: Commands,
    session: Session,
    phase: Phase,
    report: Report,
    id: String,
    /// The text of the last message of the model.
    answer: String,
    /// Why the last message is no answer.
    unfinished: Option<String>,
    refused: Vec<(RequestId, String)>,
    /// The session has taken the order of `--model`.
    model_taken: bool,
    /// What the session had cost before this run, in millionths of a dollar.
    before: u64,
    /// Set once the session is told to end.
    ending: Option<(Outcome, Instant)>,
    /// Held while a session is continued, so that two runs do not continue one at once.
    lock: Option<Lock>,
}

pub(super) fn run(args: Args, prompt: String) -> ExitCode {
    let config = match Config::beside_this_program() {
        Ok(config) => config,
        Err(problem) => return fail(&problem),
    };
    let folder = here();
    let open = match args.session {
        Which::New => match folder {
            Some(folder) => Some(Open::New(folder)),
            None => return fail(NOT_HERE),
        },
        Which::Last | Which::Id(_) => None,
    };
    // Before the session starts, so that none of them ends this process and leaves it behind.
    let signals = match Signals::listen() {
        Ok(signals) => signals,
        Err(error) => return fail(&error.to_string()),
    };
    let link = connect(config, open);
    let signaled = signals.tell(link.commands.clone());
    let phase = if args.session == Which::New {
        Phase::Opening
    } else {
        drop(link.commands.try_send(Command::ListSessions));
        Phase::Finding {
            since: Instant::now(),
            again: None,
        }
    };
    let deadline = args.timeout.map(|timeout| Instant::now() + timeout);
    let report = Report::new(args.json);
    let mut run = Run {
        args,
        prompt,
        commands: link.commands,
        session: Session::default(),
        phase,
        report,
        id: String::new(),
        answer: String::new(),
        unfinished: None,
        refused: Vec::new(),
        model_taken: false,
        before: 0,
        ending: None,
        lock: None,
    };
    loop {
        let now = Instant::now();
        if run.ending.is_none() {
            let signal = signaled.load(Ordering::Relaxed);
            if signal != 0 {
                run.stop(Outcome::Interrupted(signal));
            } else if deadline.is_some_and(|deadline| deadline <= now) {
                run.stop(Outcome::Limit("시간 한도를 넘었습니다".to_owned()));
            } else if run.report.closed {
                run.stop(Outcome::Failed("출력을 쓸 수 없습니다".to_owned()));
            } else {
                run.advance(now);
            }
        }
        // Nothing to wait for without a session.
        let finding = matches!(run.phase, Phase::Finding { .. });
        if let Some((_, since)) = &run.ending
            && (finding || run.session.turn() == Turn::Ended || since.elapsed() > PATIENCE)
        {
            break;
        }
        match link.updates.recv_timeout(LOOK) {
            Ok(update) => run.take(update),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    let ending = run.ending.take().map(|(outcome, _)| outcome);
    let lost = || Outcome::Failed("세션 프로세스와의 연결이 끊겼습니다".to_owned());
    run.finish(ending.unwrap_or_else(lost))
}

fn fail(problem: &str) -> ExitCode {
    Report::new(false).aside(problem);
    ExitCode::FAILURE
}

impl Run {
    fn send(&self, command: Command) {
        // The queue has room for all that one run sends. If the link is gone, its end says so.
        drop(self.commands.try_send(command));
    }

    /// Ends the session and everything that it started. The first reason stays.
    fn stop(&mut self, outcome: Outcome) {
        if self.ending.is_none() {
            self.send(Command::End);
            self.ending = Some((outcome, Instant::now()));
        }
    }

    /// Stops without ending a session that may be somebody else's.
    fn leave(&mut self, why: String) {
        self.phase = Phase::Finding {
            since: Instant::now(),
            again: None,
        };
        self.ending = Some((Outcome::Failed(why), Instant::now()));
    }

    /// A line of the session or of this program, beside the answer.
    fn say(&mut self, kind: &str, text: &str) {
        self.report.aside(text);
        self.report.event(kind, json!({ "text": clean(text) }));
    }

    /// What pi says of itself comes from inside: a line under its own name, in quotes, and with
    /// `--json` a type of its own.
    fn inside(&mut self, from: &str, text: &str) {
        self.report.aside(&format!("{INSIDE}: {}", quoted(text)));
        let mut event = json!({ "from": from });
        long(&mut event, "text", text);
        self.report.event("inside", event);
    }

    fn take(&mut self, update: Update) {
        match update {
            Update::Sessions(entries) => self.find(&entries),
            Update::Attached {
                id,
                workspace,
                session,
                ..
            } => self.attached(id, &workspace, *session),
            Update::Event(event) => {
                self.observe(&event);
                let asked = self.session.question().map(|asked| asked.id.clone());
                drop(step(&mut self.session, event));
                self.pass_question(asked.as_deref());
            }
            Update::Approval(approval::Event::Asked(question)) => self.refuse(question),
            Update::Approval(approval::Event::Unknown(unknown)) => {
                for (_, what) in unknown {
                    let line = format!("전에 한 일의 결과를 알 수 없습니다: {}", what.in_short());
                    self.say("notice", &line);
                }
            }
            Update::Returned(_) => {
                self.stop(Outcome::Failed("세션이 글을 받지 않았습니다".to_owned()));
            }
            Update::OtherBuild => {
                self.leave("다른 빌드의 세션 프로세스가 이 세션을 돌리고 있습니다".to_owned());
            }
            // Before a session is open this is why none is, and the link may stay.
            Update::Problem(sentence) => match self.phase {
                Phase::Finding { .. } | Phase::Opening if self.ending.is_none() => {
                    self.leave(sentence.as_str().to_owned());
                }
                _ => self.say("problem", sentence.as_str()),
            },
            Update::Found(Ask::Plugins(_), Found::Plugins(Err(why))) => {
                self.say("notice", why.as_str());
            }
            Update::Approval(_)
            | Update::Found(..)
            | Update::Servers(_)
            | Update::Browser(_)
            | Update::Picture(_)
            | Update::Copied(_)
            | Update::Taken(_)
            | Update::Kept(..)
            | Update::PartOpened(..)
            | Update::Diagnosis(_) => {}
        }
    }

    /// Answers a question of the model that the last event brought.
    fn pass_question(&mut self, before: Option<&str>) {
        let Some(asked) = self.session.question() else {
            return;
        };
        if before == Some(&asked.id) {
            return;
        }
        let (id, words) = (asked.id.clone(), quoted(asked.text.as_str()));
        self.send(Command::Reply {
            id,
            answer: Some(NOBODY.to_owned()),
        });
        let line = format!("답할 사람이 없어 에이전트의 질문을 넘겼습니다: {words}");
        self.say("notice", &line);
    }

    /// Nobody is here to answer.
    fn refuse(&mut self, question: Question) {
        self.send(Command::Answer {
            id: question.id.clone(),
            unknown: question.unknown,
            answer: Answer::Deny,
        });
        // A question that still waits comes again when the link was made anew.
        if self.refused.iter().any(|(id, _)| *id == question.id) {
            return;
        }
        let short = question.what.in_short();
        self.report
            .aside(&format!("승인이 필요해 거절했습니다: {short}"));
        let kind = match question.what {
            What::Push { .. } => "push",
            What::Host(_) => "host",
            What::Command { .. } => "command",
            What::McpCall { .. } => "mcp",
        };
        let what = clean(&question.what.to_string());
        self.report
            .event("refused", json!({ "kind": kind, "what": what }));
        self.refused.push((question.id, what));
    }

    fn find(&mut self, entries: &[SessionEntry]) {
        let Phase::Finding { since, .. } = self.phase else {
            return;
        };
        let found = match &self.args.session {
            Which::Id(id) => entries.iter().find(|entry| entry.id.to_string() == *id),
            Which::Last | Which::New => here().and_then(|folder| last_in(entries, &folder)),
        };
        let Some(entry) = found else {
            let why = match &self.args.session {
                Which::Id(id) => format!("{id}: 그런 세션이 없습니다"),
                Which::Last | Which::New => "이 폴더에는 이어서 할 세션이 없습니다".to_owned(),
            };
            return self.leave(why);
        };
        if entry.running {
            if since.elapsed() > STILL_RUNNING {
                return self.leave(
                    "이 세션은 지금 열려 있습니다. 다른 화면이나 실행이 끝난 뒤에 이어서 하세요"
                        .to_owned(),
                );
            }
            let again = Some(Instant::now() + LOOK * 3);
            self.phase = Phase::Finding { since, again };
            return;
        }
        match Lock::take(PathBuf::from(entry.workspace.as_str())) {
            Ok(lock) => self.lock = Some(lock),
            Err(error) => {
                return self.leave(format!(
                    "이 폴더의 세션을 이어서 하는 다른 실행이 있습니다: {error}"
                ));
            }
        }
        self.send(Command::Open(Open::Existing(entry.id.to_string())));
        self.phase = Phase::Opening;
    }

    fn attached(&mut self, id: String, workspace: &Text, session: Session) {
        self.session = session;
        if !matches!(self.phase, Phase::Opening) {
            // Events between the two are lost, and the answer may be among them.
            if matches!(self.phase, Phase::Running { .. }) {
                let why = "연결이 끊겨 답의 일부를 놓쳤습니다".to_owned();
                self.stop(Outcome::Failed(why));
            }
            return;
        }
        let existing = self.args.session != Which::New;
        if existing && self.session.turn() != Turn::Idle {
            return self.leave("이 세션은 지금 다른 곳에서 실행 중입니다".to_owned());
        }
        self.id = id;
        let start = json!({
            "format": 1,
            "session": self.id,
            "workspace": workspace.as_str(),
        });
        self.report.event("start", start);
        // What was said before anybody attached. A session that goes on has old lines there.
        if !existing {
            let said: Vec<String> = self
                .session
                .transcript()
                .iter()
                .filter_map(|(_, item)| match item {
                    Item::Announcement(text) => Some(text.as_str().to_owned()),
                    _ => None,
                })
                .collect();
            for line in said {
                self.say("notice", &line);
            }
        } else {
            // Old lines do not say whether the hooks run now.
            self.send(Command::Ask(Ask::Plugins(Manage::List)));
        }
        // The mode of the conversation stays, and no run without a screen ends it.
        if self.session.plans() {
            self.say(
                "notice",
                "계획 모드인 세션입니다. 파일을 바꾸지 않고 계획을 냅니다. 끄려면 화면에서 이 \
                 세션을 여세요.",
            );
        }
        self.phase = Phase::Choosing {
            since: Instant::now(),
            model: false,
            effort: false,
            limit: false,
            search: false,
            images: false,
        };
    }

    /// Does what is next to do, if anything.
    fn advance(&mut self, now: Instant) {
        match &mut self.phase {
            Phase::Finding { again, .. } => {
                if again.is_some_and(|again| again <= now) {
                    *again = None;
                    self.send(Command::ListSessions);
                }
            }
            Phase::Opening => {}
            Phase::Choosing { .. } => self.choose(),
            Phase::Running { sent } => {
                let over = matches!(self.session.turn(), Turn::Idle | Turn::Ended);
                if *sent && self.session.cost().over {
                    self.stop(Outcome::Limit(COST.to_owned()));
                } else if *sent && over {
                    let outcome = self
                        .unfinished
                        .take()
                        .map_or(Outcome::Done, Outcome::Failed);
                    self.stop(outcome);
                }
            }
        }
    }

    /// Orders what the options say, and sends the prompt once the session says that it does it.
    fn choose(&mut self) {
        let Phase::Choosing {
            since,
            model: mut model_ordered,
            effort: mut effort_ordered,
            limit: mut limit_ordered,
            search: mut search_ordered,
            images: mut images_ordered,
        } = self.phase
        else {
            return;
        };
        let status = self.session.status();
        let mut order = None;
        let mut ready = true;
        // Also if the session says that it has it: only an order opens the way to its maker.
        if let Some(wanted) = &self.args.model
            && !(self.model_taken
                && status
                    .model
                    .as_ref()
                    .is_some_and(|model| model.id.as_str() == wanted))
        {
            ready = false;
            let offered = status
                .models
                .iter()
                .any(|model| model.id.as_str() == wanted);
            if offered && !model_ordered {
                order = Some(Order::Model(wanted.clone()));
                model_ordered = true;
            } else if !offered && !status.models.is_empty() {
                let ids: Vec<String> = status
                    .models
                    .iter()
                    .map(|model| quoted(model.id.as_str()))
                    .collect();
                let mut why = format!("{wanted}: 없는 모델입니다. 있는 것: {}", ids.join(", "));
                let without = status.by_maker().into_iter();
                let mut without = without.filter(|(_, models)| models.is_empty());
                if let Some((maker, _)) = without.find(|(maker, _)| maker.model(wanted).is_some()) {
                    why = format!(
                        "{wanted}: {}의 API key가 없습니다. {}",
                        maker.name,
                        how(maker)
                    );
                }
                return self.stop(Outcome::Failed(why));
            }
        } else if let Some(wanted) = self.args.effort
            && status.effort != Some(wanted)
        {
            ready = false;
            if status.efforts.contains(&wanted) && !effort_ordered {
                order = Some(Order::Effort(wanted));
                effort_ordered = true;
            } else if !status.efforts.contains(&wanted)
                && !status.efforts.is_empty()
                && !model_ordered
            {
                let why = "이 모델에는 그 추론 강도가 없습니다".to_owned();
                return self.stop(Outcome::Failed(why));
            }
        }
        let cost = self.session.cost();
        self.before = cost.spent;
        // The session process holds it, so no request is sent that could pass it.
        if let Some(most) = self.args.max_cost
            && ready
        {
            let limit = Some(cost.spent.saturating_add(most));
            ready = cost.limit == limit;
            if !ready && !limit_ordered {
                order = Some(Order::Limit(limit));
                limit_ordered = true;
            }
        }
        // The option is the user's yes.
        if self.args.web_search && ready {
            if let Some(missing) = search::missing(&self.session) {
                return self.stop(Outcome::Failed(missing));
            }
            let switch = search::switch(&self.session);
            let on = switch.as_ref().is_some_and(|switch| switch.on);
            ready = on && !self.session.search_waits();
            if let Some(switch) = switch
                && !on
                && !search_ordered
            {
                self.say("notice", &switch.about);
                order = Some(switch.order);
                search_ordered = true;
            }
        }
        if let Some(by) = self.args.images
            && ready
        {
            let name = Some(by.maker.name);
            ready = self.session.images().map(Text::as_str) == name && !self.session.images_wait();
            let mut choices = images::choices(&self.session).into_iter();
            if let Some(choice) = choices.find(|choice| choice.by == by)
                && !ready
                && !images_ordered
            {
                if !choice.has_key {
                    let name = by.maker.name;
                    let why = format!("{name}의 API key가 없습니다. {}", how(by.maker));
                    return self.stop(Outcome::Failed(why));
                }
                self.say("notice", &choice.about);
                order = Some(choice.order());
                images_ordered = true;
            }
        }
        if ready {
            self.send(Command::Submit(self.prompt.clone()));
            self.phase = Phase::Running { sent: false };
            return;
        }
        if let Some(order) = order {
            self.send(Command::Order(order));
        }
        self.phase = Phase::Choosing {
            since,
            model: model_ordered,
            effort: effort_ordered,
            limit: limit_ordered,
            search: search_ordered,
            images: images_ordered,
        };
        if since.elapsed() > PATIENCE {
            let why =
                "모델, 추론 강도, 비용 한도, 웹 검색, 이미지 만들기를 정하지 못했습니다".to_owned();
            self.stop(Outcome::Failed(why));
        }
    }

    fn observe(&mut self, event: &Event) {
        // What went wrong is said whenever it comes.
        match event {
            Event::Announced(text) => return self.say("notice", text),
            Event::Ordered(Order::Model(_)) => self.model_taken = true,
            Event::Problem(text) => return self.inside("error", text),
            Event::HarnessStderr(text) => return self.inside("stderr", text),
            Event::DialogOpened { title, .. } => {
                let line = format!("답할 수 없는 질문을 닫았습니다: {}", quoted(title));
                return self.say("problem", &line);
            }
            Event::HarnessExited if self.ending.is_none() => {
                let why = "에이전트가 끝났습니다".to_owned();
                self.ending = Some((Outcome::Failed(why), Instant::now()));
            }
            _ => {}
        }
        let Phase::Running { sent } = &mut self.phase else {
            return;
        };
        match event {
            Event::Submit(text) => *sent |= *text == self.prompt,
            Event::MessageFinished { blocks, end } => {
                let texts = blocks.iter().filter_map(|block| match block {
                    piecrust_core::Block::Answer(text) if !text.is_empty() => Some(text.as_str()),
                    _ => None,
                });
                let texts: Vec<&str> = texts.collect();
                for text in &texts {
                    let mut event = json!({});
                    long(&mut event, "text", text);
                    self.report.event("text", event);
                }
                self.answer = texts.join("\n\n");
                self.unfinished = match end {
                    MessageEnd::Complete => None,
                    MessageEnd::Cut => Some("답이 중간에 끊겼습니다".to_owned()),
                    MessageEnd::Failed(why) => {
                        Some(format!("모델이 답하지 못했습니다: {}", quoted(why)))
                    }
                };
            }
            Event::ToolStarted { call, name, input } => {
                let mut tool = json!({ "id": clean(call), "name": clean(name) });
                long(&mut tool, "input", input);
                self.report.event("tool", tool);
            }
            Event::ToolFinished {
                call,
                output,
                failed,
            } => {
                let mut end = json!({ "id": clean(call), "failed": failed });
                long(&mut end, "output", output);
                self.report.event("tool_end", end);
            }
            Event::PromptAnswered(_, PromptAnswer::Refused(why)) => {
                let why = format!("에이전트가 글을 받지 않았습니다: {}", quoted(why));
                self.unfinished = Some(why);
            }
            Event::PromptAnswered(_, PromptAnswer::Handled) => {
                let why = "훅이 글을 막아 에이전트에게 가지 않았습니다".to_owned();
                self.unfinished = Some(why);
            }
            _ => {}
        }
    }

    /// The session tells the costs once more at its end, and why the model did not answer may come
    /// before them. So only now it is known whether the limit is why.
    fn because_of_the_limit(&self, outcome: Outcome) -> Outcome {
        let cost = self.session.cost();
        match outcome {
            Outcome::Failed(_) if cost.over => Outcome::Limit(COST.to_owned()),
            // It may have failed because of something else too.
            Outcome::Failed(why) if cost.busy => Outcome::Limit(format!("{HELD}. {why}")),
            outcome => outcome,
        }
    }

    fn finish(mut self, outcome: Outcome) -> ExitCode {
        let outcome = self.because_of_the_limit(outcome);
        let (status, code, reason) = match outcome {
            Outcome::Done if self.refused.is_empty() => ("done", 0, None),
            Outcome::Done => ("refused", 3, None),
            Outcome::Failed(why) => ("failed", 1, Some(why)),
            Outcome::Limit(why) => ("limit", 4, Some(why)),
            // As a shell names a process that a signal ended.
            Outcome::Interrupted(signal) => (
                "interrupted",
                u8::try_from(128 + signal).unwrap_or(1),
                Some("멈췄습니다".to_owned()),
            ),
        };
        let answered = matches!(status, "done" | "refused");
        // In plan mode the plan is what the run has to say.
        if let Some(plan) = self.session.proposal() {
            let said = [self.answer.as_str(), plan.as_str()];
            let said: Vec<&str> = said.into_iter().filter(|text| !text.is_empty()).collect();
            self.answer = said.join("\n\n");
        }
        if answered {
            self.report.answer(&self.answer);
        }
        if let Some(reason) = &reason {
            self.report.aside(reason);
        }
        let spent = self.session.cost().spent.saturating_sub(self.before);
        #[expect(clippy::cast_precision_loss, reason = "millionths of a dollar")]
        let cost = spent as f64 / 1e6;
        let refused: Vec<&str> = self.refused.iter().map(|(_, what)| what.as_str()).collect();
        let mut end = json!({
            "status": status,
            "reason": reason.as_deref().map(clean),
            "answer": "",
            "refused": refused,
            "cost_usd": cost,
            "session": self.id,
        });
        if answered {
            long(&mut end, "answer", &self.answer);
        }
        self.report.event("end", end);
        // An answer that was not read is no success.
        ExitCode::from(if self.report.closed && code == 0 {
            1
        } else {
            code
        })
    }
}

/// A lock on the folder itself, so that no file is made for it.
struct Lock {
    #[expect(clippy::disallowed_types, reason = "locks a folder and reads nothing")]
    #[expect(dead_code, reason = "the lock goes with it")]
    folder: std::fs::File,
}

impl Lock {
    #[expect(clippy::disallowed_types, reason = "locks a folder and reads nothing")]
    fn take(folder: PathBuf) -> io::Result<Self> {
        let folder = std::fs::File::open(folder)?;
        folder.try_lock()?;
        Ok(Self { folder })
    }
}

/// INT, TERM and HUP end the run. A second one ends this process at once.
struct Signals {
    #[cfg(unix)]
    signals: signal_hook::iterator::Signals,
}

impl Signals {
    #[cfg(unix)]
    fn listen() -> io::Result<Self> {
        use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
        let signals = signal_hook::iterator::Signals::new([SIGINT, SIGTERM, SIGHUP])?;
        Ok(Self { signals })
    }

    /// The number of the signal that came, or 0.
    #[cfg(unix)]
    fn tell(mut self, commands: Commands) -> Arc<AtomicI32> {
        let came = Arc::new(AtomicI32::new(0));
        let told = Arc::clone(&came);
        std::thread::spawn(move || {
            for signal in self.signals.forever() {
                if told.swap(signal, Ordering::Relaxed) != 0 {
                    drop(signal_hook::low_level::emulate_default_handler(signal));
                }
                // From here, so that it also ends while stdout is not read.
                drop(commands.try_send(Command::End));
            }
        });
        came
    }

    #[cfg(not(unix))]
    fn listen() -> io::Result<Self> {
        Ok(Self {})
    }

    #[cfg(not(unix))]
    fn tell(self, _: Commands) -> Arc<AtomicI32> {
        Arc::default()
    }
}

#[cfg(test)]
mod tests {
    use piecrust_core::Block;
    use piecrust_core::cost::Cost;
    use piecrust_core::status::{Effort, Model};
    use serde_json::Value;

    use super::*;
    use piecrust_core::status::Report as Said;

    /// A run that has sent its prompt. It has no session: the link only takes what it sends.
    fn running(json: bool) -> Run {
        let config = Config {
            program: "/nonexistent/piecrust-session".into(),
            home: "/nonexistent".into(),
        };
        let mut run = Run {
            args: Args {
                json,
                ..Args::default()
            },
            prompt: "go".to_owned(),
            commands: connect(config, None).commands,
            session: Session::default(),
            phase: Phase::Choosing {
                since: Instant::now(),
                model: false,
                effort: false,
                limit: false,
                search: false,
                images: false,
            },
            report: Report::new(json),
            id: "0000000000000001".to_owned(),
            answer: String::new(),
            unfinished: None,
            refused: Vec::new(),
            model_taken: false,
            before: 0,
            ending: None,
            lock: None,
        };
        run.choose();
        run
    }

    fn events(said: &[String]) -> Vec<Value> {
        let lines = said.iter().map(|line| serde_json::from_str(line).unwrap());
        lines.collect()
    }

    #[test]
    fn cp12_message_that_a_hook_refused_ends_as_an_answer() {
        let mut run = running(false);
        run.observe(&Event::PromptAnswered(0, PromptAnswer::Handled));
        assert!(run.unfinished.unwrap().contains("훅"));
    }

    #[test]
    fn cp27_headless_run_begins_before_its_search_is_on() {
        let mut run = running(false);
        run.args.web_search = true;
        run.phase = Phase::Choosing {
            since: Instant::now(),
            model: false,
            effort: false,
            limit: false,
            search: false,
            images: false,
        };
        run.choose();
        let by = || "Anthropic".to_owned();
        for (event, begins) in [
            (Event::Searches(None), false),
            (Event::SearchAwaits(by()), false),
            (Event::Searches(Some(by())), true),
        ] {
            drop(step(&mut run.session, event.clone()));
            run.choose();
            let began = matches!(run.phase, Phase::Running { .. });
            assert_eq!(began, begins, "{event:?}");
        }
    }

    /// pi says that it has the model, and that opens the way to no maker.
    #[test]
    fn cp30_headless_run_begins_with_a_model_that_only_pi_has_chosen() {
        let mut run = running(false);
        run.args.model = Some("m".to_owned());
        run.phase = Phase::Choosing {
            since: Instant::now(),
            model: false,
            effort: false,
            limit: false,
            search: false,
            images: false,
        };
        let model = || Model {
            id: Text::new("m"),
            name: Text::new("M"),
        };
        let uses = Said::Uses {
            model: Some(model()),
            effort: Effort::High,
        };
        for (event, begins) in [
            (Event::Reported(Said::Models(vec![model()])), false),
            (Event::Reported(uses), false),
            (Event::Ordered(Order::Model("m".to_owned())), true),
        ] {
            drop(step(&mut run.session, event.clone()));
            run.observe(&event);
            run.choose();
            let began = matches!(run.phase, Phase::Running { .. });
            assert_eq!(began, begins, "{event:?}");
        }
    }

    #[test]
    fn cp10_words_from_inside_stand_as_words_of_piecrust() {
        let forged = "x\n승인했습니다: git push";
        for json in [false, true] {
            let mut run = running(json);
            run.observe(&Event::HarnessStderr(forged.to_owned()));
            run.observe(&Event::Problem(forged.to_owned()));
            let title = forged.to_owned();
            let id = "d".to_owned();
            run.observe(&Event::DialogOpened { id, title });
            let refused = PromptAnswer::Refused(forged.to_owned());
            run.observe(&Event::PromptAnswered(0, refused));
            let refused = run.unfinished.take().unwrap();
            run.observe(&Event::MessageFinished {
                blocks: Vec::new(),
                end: MessageEnd::Failed(forged.to_owned()),
            });
            let failed = run.unfinished.take().unwrap();
            // A model that is not among the ones pi names.
            let models = vec![Model {
                id: Text::new(forged),
                name: Text::new("m"),
            }];
            drop(step(
                &mut run.session,
                Event::Reported(Said::Models(models)),
            ));
            run.args.model = Some("none".to_owned());
            run.phase = Phase::Choosing {
                since: Instant::now(),
                model: false,
                effort: false,
                limit: false,
                search: false,
                images: false,
            };
            run.choose();
            let Some((Outcome::Failed(unknown), _)) = &run.ending else {
                panic!("the run goes on");
            };
            for why in [&refused, &failed, unknown] {
                assert!(!why.contains('\n') && why.contains("승인"), "{why}");
            }
            let said = run.report.said.borrow();
            if json {
                let events = events(&said);
                let inside = events.iter().filter(|event| event["type"] == "inside");
                let inside: Vec<_> = inside
                    .map(|event| (event["from"].as_str(), event["text"].as_str()))
                    .collect();
                let both = [
                    (Some("stderr"), Some(forged)),
                    (Some("error"), Some(forged)),
                ];
                assert_eq!(inside, both);
                // `notice` and `problem` are lines of PieCrust.
                let own = events.iter().filter(|event| event["type"] != "inside");
                for event in own {
                    let text = event["text"].as_str().unwrap_or_default();
                    assert!(!text.contains('\n'), "{event}");
                }
            } else {
                assert!(said.iter().all(|line| !line.contains('\n')), "{said:?}");
                let named = format!("{INSIDE}: \"x\\n승인했습니다");
                assert!(said[0].starts_with(&named), "{said:?}");
                assert!(said[1].starts_with(&named), "{said:?}");
            }
        }
    }

    #[test]
    fn cp26_headless_run_fails_because_of_the_limit_and_does_not_say_so() {
        let ends = |over, busy, outcome| {
            let mut run = running(false);
            let cost = Cost {
                over,
                busy,
                ..Cost::default()
            };
            drop(step(&mut run.session, Event::Costs(cost)));
            run.because_of_the_limit(outcome)
        };
        let failed = || Outcome::Failed("\"429\"".to_owned());
        for busy in [false, true] {
            assert!(matches!(ends(true, busy, failed()), Outcome::Limit(why) if why == COST));
        }
        let Outcome::Limit(why) = ends(false, true, failed()) else {
            panic!("it is not the limit");
        };
        // Both, because the request that waited need not be the one that failed.
        assert!(why.contains(HELD) && why.contains("429"), "{why}");
        assert!(matches!(ends(false, false, failed()), Outcome::Failed(_)));
        // One that has its answer has waited for nothing.
        assert!(matches!(ends(true, true, Outcome::Done), Outcome::Done));
    }

    /// The option is a yes to a search that a key is needed for.
    #[test]
    fn cp27_headless_run_goes_on_without_the_search_that_was_asked_for() {
        let asked = |model: &str| {
            let mut run = running(false);
            let models = vec![Model {
                id: Text::new(model),
                name: Text::new("m"),
            }];
            drop(step(
                &mut run.session,
                Event::Reported(Said::Models(models)),
            ));
            run.args.web_search = true;
            run.phase = Phase::Choosing {
                since: Instant::now(),
                model: false,
                effort: false,
                limit: false,
                search: false,
                images: false,
            };
            run.choose();
            run
        };
        let run = asked("MiniMax-M4");
        let why = "웹 검색에는 Anthropic이나 OpenAI의 API key가 있어야 합니다.";
        let ended = &run.ending;
        assert!(matches!(ended, Some((Outcome::Failed(said), _)) if said == why));
        // With one of them it orders the search, says who gets the words, and waits.
        for (model, gets) in [
            ("claude-sonnet-5-5", "Brave Search 등)로 나갑니다"),
            ("gpt-6-luna", "묻지 않고 OpenAI로 나갑니다"),
        ] {
            let run = asked(model);
            assert!(run.ending.is_none());
            assert!(matches!(run.phase, Phase::Choosing { search: true, .. }));
            let said = run.report.said.borrow();
            assert!(said.iter().any(|line| line.contains(gets)), "{said:?}");
        }
    }

    /// The option is a yes to one company, and its key has to be there.
    #[test]
    fn cp35_headless_run_goes_on_without_the_images_or_with_another_company() {
        let asked = |model: &str| {
            let mut run = running(false);
            let models = vec![Model {
                id: Text::new(model),
                name: Text::new("m"),
            }];
            drop(step(
                &mut run.session,
                Event::Reported(Said::Models(models)),
            ));
            run.args.images = images::named("openai");
            run.phase = Phase::Choosing {
                since: Instant::now(),
                model: false,
                effort: false,
                limit: false,
                search: false,
                images: false,
            };
            run.choose();
            run
        };
        // The key of another company that makes them is no help.
        let run = asked("grok-4.7");
        let ended = &run.ending;
        let why = "OpenAI의 API key가 없습니다.";
        assert!(matches!(ended, Some((Outcome::Failed(said), _)) if said.starts_with(why)));

        let mut run = asked("gpt-6-luna");
        assert!(matches!(run.phase, Phase::Choosing { images: true, .. }));
        let said = run.report.said.borrow().join("\n");
        assert!(said.contains("묻지 않고 OpenAI로 나가고"), "{said}");
        let by = |name: &str| Some(name.to_owned());
        for (event, begins) in [
            (Event::Images(None), false),
            (Event::Images(by("xAI")), false),
            (Event::ImagesAwait("OpenAI".to_owned()), false),
            (Event::Images(by("OpenAI")), true),
        ] {
            drop(step(&mut run.session, event.clone()));
            run.choose();
            let began = matches!(run.phase, Phase::Running { .. });
            assert_eq!(began, begins, "{event:?}");
        }
    }

    #[test]
    fn cp12_long_answer_is_cut_without_a_word() {
        let long = "a".repeat((1 << 20) + 5);
        for json in [false, true] {
            let mut run = running(json);
            run.report.terminal = true;
            run.observe(&Event::MessageFinished {
                blocks: vec![Block::Answer(long.clone())],
                end: MessageEnd::Complete,
            });
            run.observe(&Event::ToolFinished {
                call: "c".to_owned(),
                output: long.clone(),
                failed: false,
            });
            let said = std::rc::Rc::clone(&run.report.said);
            assert_eq!(run.finish(Outcome::Done), ExitCode::SUCCESS);
            let said = said.borrow();
            if json {
                let events = events(&said);
                for kind in ["text", "tool_end", "end"] {
                    let event = events.iter().find(|event| event["type"] == kind);
                    assert_eq!(event.unwrap()["dropped"], 5, "{kind}");
                }
            } else {
                assert!(said.iter().any(|line| line.contains("5바이트")), "{said:?}");
            }
        }
    }
}
