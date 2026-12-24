//! One run: find or start the session, give it the prompt, follow it to its end and end it.

use std::io;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

use piecrust_client::approval::{self, Answer, Question, RequestId, What};
use piecrust_client::{Command, Commands, Config, Open, SessionEntry, Update, connect, here};
use piecrust_core::status::{Order, Report as Said};
use piecrust_core::{Event, Item, MessageEnd, PromptAnswer, Session, Text, Turn, step};
use serde_json::json;

use crate::shared::args::{Args, Which};
use crate::shared::report::{Report, clean};

pub(super) const NOT_HERE: &str =
    "홈 폴더와 최상위 폴더에서는 시작하지 않습니다. 작업할 폴더에서 실행하세요";
/// How often the loop looks at the time and the signals.
const LOOK: Duration = Duration::from_millis(100);
/// How long the session may take to say what it can, and to end.
const PATIENCE: Duration = Duration::from_secs(60);
/// How long the cost of the last request may take to arrive.
const LAST_COST: Duration = Duration::from_secs(3);
/// What a question of the model gets here. A run that waited for an answer would never end.
const NOBODY: &str = "no one is there: this run has no user. Decide yourself, and say what you \
    assumed.";
/// A run that has just ended takes a moment to leave its session.
const STILL_RUNNING: Duration = Duration::from_secs(5);

/// How it went, and why if not well.
enum Outcome {
    Done,
    Failed(String),
    Limit(&'static str),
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
    /// Chooses model and effort before the prompt.
    Choosing {
        since: Instant,
        model: bool,
        effort: bool,
    },
    Running {
        sent: bool,
        rested: Option<Instant>,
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
    /// What the conversation had cost before this run, in millionths of a dollar.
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
                run.stop(Outcome::Limit("시간 한도를 넘었습니다"));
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

    fn take(&mut self, update: Update) {
        match update {
            Update::Sessions(entries) => self.find(&entries),
            Update::Attached {
                id,
                workspace,
                session,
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
            Update::Approval(_) | Update::Found(..) | Update::Kept(..) | Update::Diagnosis(_) => {}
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
        let (id, words) = (asked.id.clone(), clean(asked.text.as_str()));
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
        let folder = here().map(|folder| Text::new(&folder.to_string_lossy()));
        let found = match &self.args.session {
            Which::Id(id) => entries.iter().find(|entry| entry.id.to_string() == *id),
            Which::Last | Which::New => entries
                .iter()
                .find(|entry| Some(&entry.workspace) == folder.as_ref()),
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
            return self.leave("이 세션은 지금 다른 곳에서 돌고 있습니다".to_owned());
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
            Phase::Running { sent, rested } => {
                let spent = self.session.status().usage.as_ref();
                let spent = spent.map_or(0, |usage| usage.cost.saturating_sub(self.before));
                // Settled, but the cost of the last request is still to come.
                let waits = rested.is_some_and(|since| since.elapsed() < LAST_COST);
                let over = matches!(self.session.turn(), Turn::Idle | Turn::Ended);
                if *sent && over && !waits {
                    let outcome = self
                        .unfinished
                        .take()
                        .map_or(Outcome::Done, Outcome::Failed);
                    self.stop(outcome);
                } else if !over && self.args.max_cost.is_some_and(|most| spent > most) {
                    self.stop(Outcome::Limit("비용 한도를 넘었습니다"));
                }
            }
        }
    }

    /// Orders model and effort, and sends the prompt once the session says that it uses them.
    fn choose(&mut self) {
        let Phase::Choosing {
            since,
            model: mut model_ordered,
            effort: mut effort_ordered,
        } = self.phase
        else {
            return;
        };
        let status = self.session.status();
        let mut order = None;
        let mut ready = true;
        if let Some(wanted) = &self.args.model
            && status
                .model
                .as_ref()
                .is_none_or(|model| model.id.as_str() != wanted)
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
                let ids: Vec<&str> = status
                    .models
                    .iter()
                    .map(|model| model.id.as_str())
                    .collect();
                let why = format!("{wanted}: 없는 모델입니다. 있는 것: {}", ids.join(", "));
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
        // What a conversation that goes on has cost so far.
        if self.args.session != Which::New {
            ready &= status.usage.is_some();
        }
        if ready {
            self.before = match (&self.args.session, &status.usage) {
                (Which::New, _) | (_, None) => 0,
                (_, Some(usage)) => usage.cost,
            };
            self.send(Command::Submit(self.prompt.clone()));
            self.phase = Phase::Running {
                sent: false,
                rested: None,
            };
            return;
        }
        if let Some(order) = order {
            self.send(Command::Order(order));
        }
        self.phase = Phase::Choosing {
            since,
            model: model_ordered,
            effort: effort_ordered,
        };
        if since.elapsed() > PATIENCE {
            let why = "모델이나 추론 강도를 바꾸지 못했습니다".to_owned();
            self.stop(Outcome::Failed(why));
        }
    }

    fn observe(&mut self, event: &Event) {
        // What went wrong is said whenever it comes.
        match event {
            Event::Announced(text) => return self.say("notice", text),
            Event::Problem(text) | Event::HarnessStderr(text) => return self.say("problem", text),
            Event::DialogOpened { title, .. } => {
                let line = format!("답할 수 없는 질문을 닫았습니다: {title}");
                return self.say("problem", &line);
            }
            Event::HarnessExited if self.ending.is_none() => {
                let why = "에이전트가 끝났습니다".to_owned();
                self.ending = Some((Outcome::Failed(why), Instant::now()));
            }
            _ => {}
        }
        let Phase::Running { sent, rested } = &mut self.phase else {
            return;
        };
        match event {
            Event::Submit(text) => *sent |= *text == self.prompt,
            Event::RunSettled => *rested = Some(Instant::now()),
            Event::RunStarted => *rested = None,
            Event::Reported(Said::Usage(_)) => *rested = None,
            Event::MessageFinished { blocks, end } => {
                let texts = blocks.iter().filter_map(|block| match block {
                    piecrust_core::Block::Answer(text) if !text.is_empty() => Some(text.as_str()),
                    _ => None,
                });
                let texts: Vec<&str> = texts.collect();
                for text in &texts {
                    self.report.event("text", json!({ "text": clean(text) }));
                }
                self.answer = texts.join("\n\n");
                self.unfinished = match end {
                    MessageEnd::Complete => None,
                    MessageEnd::Cut => Some("답이 중간에 끊겼습니다".to_owned()),
                    MessageEnd::Failed(why) => {
                        Some(format!("모델이 답하지 못했습니다: {}", clean(why)))
                    }
                };
            }
            Event::ToolStarted { call, name, input } => {
                let tool = json!({ "id": clean(call), "name": clean(name), "input": clean(input) });
                self.report.event("tool", tool);
            }
            Event::ToolFinished {
                call,
                output,
                failed,
            } => {
                let end = json!({ "id": clean(call), "failed": failed, "output": clean(output) });
                self.report.event("tool_end", end);
            }
            Event::PromptAnswered(PromptAnswer::Refused(why)) => self.unfinished = Some(clean(why)),
            _ => {}
        }
    }

    fn finish(mut self, outcome: Outcome) -> ExitCode {
        let (status, code, reason) = match outcome {
            Outcome::Done if self.refused.is_empty() => ("done", 0, None),
            Outcome::Done => ("refused", 3, None),
            Outcome::Failed(why) => ("failed", 1, Some(why)),
            Outcome::Limit(why) => ("limit", 4, Some(why.to_owned())),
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
        let usage = self.session.status().usage.as_ref();
        let spent = usage.map_or(0, |usage| usage.cost.saturating_sub(self.before));
        #[expect(clippy::cast_precision_loss, reason = "millionths of a dollar")]
        let cost = spent as f64 / 1e6;
        let refused: Vec<&str> = self.refused.iter().map(|(_, what)| what.as_str()).collect();
        let end = json!({
            "status": status,
            "reason": reason.as_deref().map(clean),
            "answer": if answered { clean(&self.answer) } else { String::new() },
            "refused": refused,
            "cost_usd": cost,
            "session": self.id,
        });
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
