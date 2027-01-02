//! Turn state and how each event changes the transcript.

use std::collections::BTreeMap;

use piecrust_policy::makers::NOT_CHOSEN;
use serde::{Deserialize, Serialize};

use crate::cost::Cost;
use crate::goal::{self, Goal, Next, Over};
use crate::images;
use crate::question::Asked;
use crate::queue::Queue;
use crate::status::{Compacted, Compacting, Order, PLAN, Question, Report, Status, tokens};
use crate::transcript::{Item, ItemId, Progress, Text, Tool, ToolState, Transcript};

/// Blocks or tool calls that may be open at once. More are left out.
const MAX_OPEN: usize = 1024;
/// Bytes of a name that a tool call may have. It is kept while the call is open.
const MAX_CALL: usize = 1 << 10;

/// Said while [`Session::waits_for_money`].
const MONEY_WAITS: &str = "다른 요청이 남은 금액을 잡고 있어 끝나기를 기다립니다";

/// What the prompt that ends one job inside begins with.
pub const STOP_JOB: &str = "/piecrust-job-stop ";
/// Stands before words that did not come into the conversation.
const UNTAKEN: &str = "에이전트가 이 메시지를 받았는지 알 수 없습니다. 다시 보내지 않았습니다.";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Event {
    // From a person.
    /// Send a prompt. During a run it waits for the end of that run. It does nothing unless
    /// [`Session::takes_prompts`], so check first and keep the input.
    Submit(String),
    /// Like [`Event::Submit`], but during a run the harness gets it before its next step.
    Steer(String),
    /// Takes back all that waits in the queue. [`Session::queue`] still has the words.
    Unqueue,
    /// The user runs a command inside the sandbox with `!`.
    Shell(String),
    /// What came of it. The harness keeps it for the model.
    ShellDone {
        output: String,
        failed: bool,
        cancelled: bool,
    },
    /// The user's answer to the question with this id, or none.
    Reply {
        id: String,
        answer: Option<String>,
    },
    /// The model asks the user, through a tool of our extension.
    Asked {
        id: String,
        question: String,
        choices: Vec<String>,
    },
    /// Stop the run and everything queued. It counts while the session is [`Turn::Idle`] too: that
    /// the harness rests is only what the harness says.
    Abort,
    /// Tell the harness something else. It does nothing unless [`Session::takes`].
    Ordered(Order),

    // From the process that runs the harness.
    HarnessExited,
    /// PieCrust's own words to the user. Nothing that comes from inside becomes this event, and
    /// nothing that was said inside belongs in its text.
    Announced(String),
    /// What the session costs, as it is counted outside the sandbox.
    Costs(Cost),
    /// Who searches the web for the agent from now on, by its name for the user, or nobody.
    Searches(Option<String>),
    /// The same, but its key is still being read. No search leaves before that.
    SearchAwaits(String),
    /// Who makes images for the agent from now on, by its name for the user, or nobody.
    Images(Option<String>),
    /// The same, but its key is still being read. No description leaves before that.
    ImagesAwait(String),
    /// The session rests, and somebody watches: the goal of the user ends or gets its next run, as
    /// [`Session::goal_next`] says.
    GoalNext,
    /// The end of what the harness wrote on its stderr.
    HarnessStderr(String),

    // From the harness, and so from anything inside the sandbox.
    /// With the number of the prompt, as [`Effect::SendPrompt`] gave it.
    PromptAnswered(u64, PromptAnswer),
    /// The harness says how many messages wait in it.
    QueueHeld {
        steering: u32,
        follow_up: u32,
    },
    /// The harness says that it is idle after an abort.
    AbortConfirmed,
    RunStarted,
    /// Nothing more will happen without a new prompt.
    RunSettled,
    UserMessage(String),
    /// The model begins a message. Its blocks are numbered from 0.
    MessageStarted,
    BlockStarted {
        block: u32,
        content: Block,
    },
    /// More of an answer, of a thought, or of the JSON text of a tool call.
    BlockGrew {
        block: u32,
        text: String,
    },
    /// The block in full. It replaces what was streamed.
    BlockFinished {
        block: u32,
        content: Block,
    },
    /// The message in full. It replaces what was streamed.
    MessageFinished {
        blocks: Vec<Block>,
        end: MessageEnd,
    },
    ToolStarted {
        call: String,
        name: String,
        input: String,
    },
    /// All output so far. It replaces the earlier output.
    ToolOutput {
        call: String,
        output: String,
    },
    ToolFinished {
        call: String,
        output: String,
        failed: bool,
    },
    /// An extension asks the user something and waits for the answer.
    DialogOpened {
        id: String,
        title: String,
    },
    Notice(String),
    Problem(String),
    /// Something about the harness or an extension that stays true until the next report.
    Reported(Report),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Block {
    Answer(String),
    Thinking(String),
    Tool {
        call: String,
        name: String,
        input: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PromptAnswer {
    Started,
    /// It waits for the current run.
    Queued,
    /// An extension dealt with it. No run follows.
    Handled,
    Refused(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MessageEnd {
    Complete,
    /// Aborted, or the length limit.
    Cut,
    Failed(String),
}

/// What to tell the harness.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// With the number that its answer has to carry.
    SendPrompt(u64, String),
    SendSteer(u64, String),
    /// Empties the harness's queue.
    SendUnqueue,
    /// Also empties the harness's queue.
    SendAbort,
    DismissDialog {
        id: String,
    },
    AnswerDialog {
        id: String,
        value: String,
    },
    SendShell(String),
    SendAbortShell,
    Order(Order),
    Ask(Question),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Turn {
    #[default]
    Idle,
    /// A prompt was sent and no run has started.
    Waiting,
    Running,
    /// Aborted, but the harness has not confirmed it. It may never do so: the session process
    /// sets the time limit.
    Stopping,
    /// The harness is gone.
    Ended,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    turn: Turn,
    /// How often it has come to rest since the harness started.
    #[serde(default)]
    run: u64,
    /// Aborts sent and not confirmed.
    aborts: u32,
    transcript: Transcript,
    /// The blocks of the message that is being streamed.
    blocks: BTreeMap<u32, ItemId>,
    /// Tool calls without a result.
    tools: BTreeMap<String, ItemId>,
    #[serde(default)]
    status: Status,
    #[serde(default)]
    cost: Cost,
    /// The user wants a plan and no change. Only the user says so.
    #[serde(default)]
    plans: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    searches: Option<Text>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    search_waits: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    images: Option<Text>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    images_wait: bool,
    #[serde(default)]
    queue: Queue,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    question: Option<Asked>,
    /// The item of the command of the user that runs. There is one at a time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    shell: Option<ItemId>,
    /// It stays when it is over, until the user takes it away or sets another one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    goal: Option<Goal>,
    /// The prompt that is to begin a run, with its number, until the conversation has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    begins: Option<(u64, String)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    untaken: Vec<String>,
}

impl Session {
    pub fn turn(&self) -> Turn {
        self.turn
    }

    /// Names the run that goes on, or the next one. Whoever sees the same events has the same
    /// number, so an abort can say which run it means.
    pub fn run(&self) -> u64 {
        self.run
    }

    pub fn transcript(&self) -> &Transcript {
        &self.transcript
    }

    pub fn status(&self) -> &Status {
        &self.status
    }

    pub fn cost(&self) -> &Cost {
        &self.cost
    }

    /// Whether the model that is chosen runs in fast mode, which costs more.
    pub fn is_fast(&self) -> bool {
        let model = self.status.model.as_ref();
        model.is_some_and(|model| self.cost.fast.contains(&model.id))
    }

    /// Whether the session only plans.
    pub fn plans(&self) -> bool {
        self.plans
    }

    /// Who searches the web for the agent, while the user lets it. It is known outside.
    pub fn searches(&self) -> Option<&Text> {
        self.searches.as_ref()
    }

    /// Whether the key of who searches is still being read. The user can turn it off already.
    pub fn search_waits(&self) -> bool {
        self.search_waits
    }

    /// Who makes images for the agent, while the user lets it. It is known outside.
    pub fn images(&self) -> Option<&Text> {
        self.images.as_ref()
    }

    /// Whether the key of who makes them is still being read. The user can turn it off already.
    pub fn images_wait(&self) -> bool {
        self.images_wait
    }

    /// The plan that waits for the user. It comes from inside.
    pub fn proposal(&self) -> Option<&Text> {
        self.status.note(PLAN).filter(|_| self.plans)
    }

    /// Its goal, whether it plans, whether it searches the web and has images made, and what is to do, in one
    /// line. Nothing if there is none of it.
    pub fn aim(&self) -> Option<String> {
        let mut parts = self.ways();
        // Nothing moves while it waits, so that is said where a long line is not cut.
        let first = usize::from(self.waits_for_money());
        parts.splice(first..first, self.goal.as_ref().map(Goal::line));
        parts.extend(self.status.todo_line());
        (!parts.is_empty()).then(|| parts.join(" · "))
    }

    /// The same without the goal and what is to do, each part alone. What it waits for is the first.
    pub fn ways(&self) -> Vec<String> {
        let plans = match self.proposal() {
            Some(_) => Some("계획 모드 · 제안한 계획이 기다립니다"),
            None => self.plans.then_some("계획 모드"),
        };
        let switched = |name: &str, by: &Option<Text>, waits: bool| {
            let state = if waits { "켜는 중" } else { "켜짐" };
            let by = by.as_ref()?;
            Some(format!("{name} {state} ({})", by.as_str()))
        };
        let searches = switched("웹 검색", &self.searches, self.search_waits);
        let images = switched(images::NAME, &self.images, self.images_wait);
        let waits = self.waits_for_money().then(|| MONEY_WAITS.to_owned());
        let parts = waits.into_iter().chain(plans.map(str::to_owned));
        parts.chain(searches).chain(images).collect()
    }

    pub fn queue(&self) -> &Queue {
        &self.queue
    }

    /// The words that had not come into the conversation when the harness stopped or ended, until
    /// the user sends something else. They stand there too, marked. Nobody sends them again by
    /// itself: the harness may have taken them, and only its word for it was lost.
    pub fn untaken(&self) -> &[String] {
        &self.untaken
    }

    /// Whether a prompt is to begin a run and is not in the conversation yet.
    pub fn is_unsure(&self) -> bool {
        self.begins.is_some()
    }

    /// The question that waits for the user. There is one only while a run waits for it.
    pub fn question(&self) -> Option<&Asked> {
        self.question.as_ref()
    }

    /// Whether something goes on that an abort stops: a run, a goal between two runs, or a
    /// compaction that the user ordered.
    pub fn works(&self) -> bool {
        match self.turn {
            Turn::Waiting | Turn::Running => true,
            Turn::Idle => {
                let goes = self.goal.as_ref().is_some_and(Goal::goes);
                goes || self.status.compacting.is_some() || self.shell.is_some()
            }
            Turn::Stopping | Turn::Ended => false,
        }
    }

    /// What the user wants the agent to go on for by itself, also when that is over.
    pub fn goal(&self) -> Option<&Goal> {
        self.goal.as_ref()
    }

    /// What [`Event::GoalNext`] does now. `None` while anything else goes on or waits: that comes
    /// first.
    pub fn goal_next(&self) -> Option<Next> {
        self.resting_goal()?.next(&self.cost)
    }

    /// Whether its next run waits only for another request, which holds what is left of the limit.
    pub fn goal_waits(&self) -> bool {
        let goal = self.resting_goal();
        goal.is_some_and(|goal| goal.goes() && goal.next(&self.cost).is_none())
    }

    /// Whether a request or the next run of the goal waits until another request no longer holds
    /// what is left of the limit. It goes on by itself.
    pub fn waits_for_money(&self) -> bool {
        self.cost.busy || self.goal_waits()
    }

    fn resting_goal(&self) -> Option<&Goal> {
        let rests = self.turn == Turn::Idle && self.takes_prompts() && self.shell.is_none();
        let waits = self.status.compacting.is_some() || self.queue.waiting().next().is_some();
        self.goal.as_ref().filter(|_| rests && !waits)
    }

    /// Whether a command of the user runs.
    pub fn shell_runs(&self) -> bool {
        self.shell.is_some()
    }

    /// Whether [`Event::Shell`] does anything now.
    pub fn takes_shell(&self) -> bool {
        self.shell.is_none() && self.takes_prompts()
    }

    /// Whether [`Event::Submit`] does anything now.
    pub fn takes_prompts(&self) -> bool {
        let compacts = self.status.compacting == Some(Compacting::Ordered);
        !compacts && self.queue.takes_more() && !matches!(self.turn, Turn::Stopping | Turn::Ended)
    }

    /// Whether [`Event::Ordered`] does anything now with this order. A compaction would end a run.
    pub fn takes(&self, order: &Order) -> bool {
        let fits = match order {
            Order::Compact => self.turn == Turn::Idle,
            Order::Model(_)
            | Order::Effort(_)
            | Order::Fast { .. }
            | Order::Fallback { .. }
            | Order::Advice(_)
            | Order::Limit(_)
            | Order::Search(_)
            | Order::Images(_) => self.turn != Turn::Ended,
            Order::Plan(plans) => self.turn != Turn::Ended && *plans != self.plans,
            Order::RefusePlan => self.turn != Turn::Ended && self.plans,
            Order::Goal { text, runs } => {
                let goes = self.goal.as_ref().is_some_and(Goal::goes);
                let free = self.turn != Turn::Ended && !self.plans && !goes;
                free && Goal::new(text, *runs).is_some()
            }
            Order::EndGoal => self.goal.is_some(),
        };
        fits && self.status.offers(order)
    }

    /// The same conversation for a harness that has just started. Nothing is open any more. It
    /// goes on planning, and the plan still waits.
    #[must_use]
    pub fn resumed(mut self) -> Self {
        self.cut_open_items();
        self.cut_shell();
        self.give_back();
        let mut status = Status::default();
        status.put(PLAN, self.proposal().map(Text::as_str));
        // Only the user makes it go on.
        self.end_goal(Over::Closed);
        Self {
            transcript: self.transcript,
            plans: self.plans,
            status,
            goal: self.goal,
            untaken: self.untaken,
            ..Self::default()
        }
    }

    /// The session as [`resumed`](Self::resumed) gives it, with only what came before this
    /// message of the user. A plan that waits came after it, so none does, and the goal stays with
    /// this session. `None` if the item is no message of the user.
    pub fn before(&self, message: ItemId) -> Option<Self> {
        let Some(Item::User(_)) = self.transcript.get(message) else {
            return None;
        };
        let mut before = self.clone();
        before.transcript.cut_from(message);
        (before.queue, before.begins) = Default::default();
        before.untaken.clear();
        let mut before = before.resumed();
        before.status = Status::default();
        before.goal = None;
        Some(before)
    }
}

/// The name of the item of a command that the user ran. No tool of the model has it.
pub const USER_SHELL: &str = "!";

pub fn step(session: &mut Session, event: Event) -> Vec<Effect> {
    let effects = take(session, event);
    // A run that ends or stops waits for nothing.
    if session.turn != Turn::Running {
        session.question = None;
    }
    effects
}

fn take(session: &mut Session, event: Event) -> Vec<Effect> {
    match event {
        Event::Submit(text) => return session.submit(text, false),
        Event::Steer(text) => return session.submit(text, true),
        Event::Unqueue => {
            session.queue.clear();
            return vec![Effect::SendUnqueue];
        }
        Event::QueueHeld {
            steering,
            follow_up,
        } => session.queue.held(steering, follow_up),
        Event::Abort => return session.abort(),
        Event::Ordered(order) => return session.order(order),
        Event::HarnessExited => {
            session.turn = Turn::Ended;
            (session.searches, session.search_waits) = (None, false);
            (session.images, session.images_wait) = (None, false);
            session.cut_open_items();
            session.cut_shell();
            session.status.rest();
            session.give_back();
            session.end_goal(Over::Closed);
        }
        Event::GoalNext => return session.go_on(),
        Event::Announced(text) => session.say(Item::Announcement(Text::new(&text))),
        Event::Costs(cost) => {
            if let Some(goal) = session.goal.as_mut().filter(|_| cost.busy) {
                goal.crowded(true);
            }
            session.cost = cost;
        }
        Event::Searches(by) => {
            (session.searches, session.search_waits) = (by.as_deref().map(Text::new), false);
        }
        Event::SearchAwaits(by) => {
            (session.searches, session.search_waits) = (Some(Text::new(&by)), true);
        }
        Event::Images(by) => {
            (session.images, session.images_wait) = (by.as_deref().map(Text::new), false);
        }
        Event::ImagesAwait(by) => {
            (session.images, session.images_wait) = (Some(Text::new(&by)), true);
        }
        Event::HarnessStderr(text) => session.say(Item::HarnessStderr(Text::new(&text))),
        Event::PromptAnswered(number, answer) => {
            return session.prompt_answered(number, answer);
        }
        Event::AbortConfirmed => {
            session.aborts = session.aborts.saturating_sub(1);
            session.come_to_rest();
            // pi may read the first one before it has started the command, and then drops it.
            if session.shell.is_some() {
                return vec![Effect::SendAbortShell];
            }
        }
        Event::RunStarted => match session.turn {
            Turn::Idle | Turn::Waiting => session.turn = Turn::Running,
            Turn::Running | Turn::Stopping | Turn::Ended => {}
        },
        Event::RunSettled => {
            session.cut_open_items();
            if session.turn == Turn::Running {
                session.turn = Turn::Waiting;
            }
            session.come_to_rest();
            return vec![Effect::Ask(Question::Usage)];
        }
        Event::UserMessage(text) => {
            // The harness reports it before the model gets it, and the one that begins a run first.
            session.begins = None;
            match goal::read(&text) {
                // The user set it at that moment, and a line of ours stands for the later ones.
                Some((1, words)) => session.say(Item::User(Text::new(words))),
                Some(_) => {}
                None => session.say(Item::User(Text::new(&text))),
            }
        }
        Event::MessageStarted => session.cut_blocks(),
        Event::BlockStarted { block, content } => session.open_block(block, content),
        Event::BlockGrew { block, text } => session.edit_block(block, |item| match item {
            Item::Answer(shown, _) | Item::Thinking(shown, _) => shown.push(&text),
            Item::Tool(tool) => tool.input.push(&text),
            Item::User(_)
            | Item::Dismissed(_)
            | Item::Notice(_)
            | Item::Problem(_)
            | Item::HarnessStderr(_)
            | Item::Announcement(_) => {}
        }),
        Event::BlockFinished { block, content } => {
            session.edit_block(block, |item| fill(item, content, Progress::Streaming));
        }
        Event::MessageFinished { blocks, end } => {
            session.message_finished(blocks, end);
            return vec![Effect::Ask(Question::Usage)];
        }
        Event::ToolStarted { call, name, input } => session.tool_started(call, &name, &input),
        Event::ToolOutput { call, output } => {
            session.edit_tool(&call, |tool| tool.output = Text::new(&output));
        }
        Event::ToolFinished {
            call,
            output,
            failed,
        } => {
            session.edit_tool(&call, |tool| {
                tool.output = Text::new(&output);
                tool.state = if failed {
                    ToolState::Failed
                } else {
                    ToolState::Succeeded
                };
            });
            session.tools.remove(&call);
        }
        // Only a question of the model can be answered, and an unanswered dialog would hold the
        // harness forever.
        Event::DialogOpened { id, title } => return session.dismiss(id, &title),
        Event::Asked {
            id,
            question,
            choices,
        } => {
            // Only a tool of a run asks. One at a time, so that no answer goes to a question
            // that the user did not see.
            if session.turn != Turn::Running || session.question.is_some() {
                return session.dismiss(id, &question);
            }
            session.question = Some(Asked::new(id, &question, &choices));
        }
        Event::Shell(command) => return session.shell(command),
        Event::ShellDone {
            output,
            failed,
            cancelled,
        } => session.shell_done(&output, failed, cancelled),
        Event::Reply { id, answer } => {
            if session
                .question
                .take_if(|question| question.id == id)
                .is_some()
            {
                return vec![match answer {
                    Some(value) => Effect::AnswerDialog { id, value },
                    None => Effect::DismissDialog { id },
                }];
            }
        }
        Event::Notice(text) => session.say(Item::Notice(Text::new(&text))),
        Event::Problem(text) => session.say(Item::Problem(Text::new(&text))),
        Event::Reported(report) => return session.reported(report),
    }
    Vec::new()
}

impl Session {
    fn dismiss(&mut self, id: String, title: &str) -> Vec<Effect> {
        self.say(Item::Dismissed(Text::new(title)));
        vec![Effect::DismissDialog { id }]
    }

    fn submit(&mut self, text: String, steers: bool) -> Vec<Effect> {
        if !self.takes_prompts() {
            return Vec::new();
        }
        let text = goal::not_ours(text);
        let number = self.queue.sent(&text, steers, self.turn != Turn::Idle);
        let begins = self.turn == Turn::Idle;
        if begins {
            self.turn = Turn::Waiting;
        }
        // This is the answer to it. The stop of a job is none: the extension takes it.
        if !text.starts_with(STOP_JOB) {
            self.status.put(PLAN, None);
            if let Some(goal) = &mut self.goal {
                goal.spoken_to();
            }
            self.untaken.clear();
            if begins {
                self.begins = Some((number, text.clone()));
            }
        }
        vec![if steers {
            Effect::SendSteer(number, text)
        } else {
            Effect::SendPrompt(number, text)
        }]
    }

    fn abort(&mut self) -> Vec<Effect> {
        self.end_goal(Over::Stopped);
        match self.turn {
            Turn::Stopping | Turn::Ended => Vec::new(),
            Turn::Idle | Turn::Waiting | Turn::Running => {
                self.turn = Turn::Stopping;
                self.queue.clear();
                let mut effects = self.send_abort();
                if self.shell.is_some() {
                    effects.push(Effect::SendAbortShell);
                }
                effects
            }
        }
    }

    fn order(&mut self, order: Order) -> Vec<Effect> {
        if !self.takes(&order) {
            return Vec::new();
        }
        match order {
            // Now, so that no prompt slips in before the harness says it.
            Order::Compact => self.status.compacting = Some(Compacting::Ordered),
            Order::Plan(plans) => {
                self.plans = plans;
                if plans {
                    self.end_goal(Over::Plans);
                }
                self.status.put(PLAN, None);
                return Vec::new();
            }
            Order::RefusePlan => {
                self.status.put(PLAN, None);
                return Vec::new();
            }
            Order::Goal { text, runs } => {
                self.goal = Goal::new(&text, runs);
                return Vec::new();
            }
            Order::EndGoal => {
                if self.goal.take_if(|goal| !goal.goes()).is_none() {
                    self.end_goal(Over::Ended);
                }
                return Vec::new();
            }
            // The session process does it, and says so with an event of its own.
            Order::Fast { .. }
            | Order::Fallback { .. }
            | Order::Advice(_)
            | Order::Limit(_)
            | Order::Search(_)
            | Order::Images(_) => return Vec::new(),
            Order::Model(_) | Order::Effort(_) => {}
        }
        vec![Effect::Order(order)]
    }

    fn reported(&mut self, report: Report) -> Vec<Effect> {
        let mut follows = Vec::new();
        if let Report::Note { key, text } = &report
            && key == goal::CLAIM
        {
            if let (Some(goal), Some(said)) = (&mut self.goal, text) {
                goal.claimed(said);
            }
            return follows;
        }
        match &report {
            Report::Compacted(Compacted::Done { before, after }) => {
                let after =
                    after.map_or_else(String::new, |after| format!(", 지금 약 {}", tokens(after)));
                let line = format!(
                    "앞의 대화를 요약해 줄였습니다. 전 {} 토큰{after}",
                    tokens(*before)
                );
                self.say(Item::Notice(Text::new(&line)));
                follows.push(Effect::Ask(Question::Usage));
            }
            Report::Compacted(Compacted::Failed(why)) => self.failed(why),
            Report::Switched => {
                follows.extend([Effect::Ask(Question::Uses), Effect::Ask(Question::Usage)])
            }
            Report::Uses { .. }
            | Report::Effort(_)
            | Report::Models(_)
            | Report::Efforts(_)
            | Report::Usage(_)
            | Report::Compacting(_)
            | Report::Compacted(Compacted::Stopped)
            | Report::Retrying(_)
            | Report::Retried
            | Report::Commands(_)
            | Report::Note { .. } => {}
        }
        self.status.take(report);
        follows
    }

    fn send_abort(&mut self) -> Vec<Effect> {
        self.aborts = self.aborts.saturating_add(1);
        vec![Effect::SendAbort]
    }

    fn prompt_answered(&mut self, number: u64, answer: PromptAnswer) -> Vec<Effect> {
        // The next abort empties the harness's queue.
        let holds = answer == PromptAnswer::Queued && self.turn != Turn::Stopping;
        if !self.queue.answered(number, holds) {
            return Vec::new();
        }
        let to_goal = self.goal.as_mut();
        if let Some(goal) = to_goal.filter(|goal| goal.sent == Some(number)) {
            goal.sent = None;
            // Without a run nothing would hold back the next one.
            match &answer {
                PromptAnswer::Handled => goal.answered(Some("메시지가 모델에 가지 않았습니다")),
                PromptAnswer::Refused(why) => goal.answered(Some(why)),
                PromptAnswer::Started | PromptAnswer::Queued => {}
            }
        }
        match answer {
            // The harness confirms an abort while it is still preparing an earlier prompt, and
            // then runs that prompt. So abort again.
            PromptAnswer::Started | PromptAnswer::Queued if self.turn == Turn::Stopping => {
                return self.send_abort();
            }
            PromptAnswer::Started => {
                if matches!(self.turn, Turn::Idle | Turn::Waiting) {
                    self.turn = Turn::Running;
                }
            }
            // It is in the queue from now on, or was a command that is done.
            PromptAnswer::Queued | PromptAnswer::Handled => {
                self.begins.take_if(|(begins, _)| *begins == number);
            }
            PromptAnswer::Refused(reason) => self.say(Item::Problem(Text::new(&reason))),
        }
        self.come_to_rest();
        Vec::new()
    }

    /// Idle, once nothing that was sent can still start or stop a run.
    fn come_to_rest(&mut self) {
        let rests = match self.turn {
            Turn::Waiting => self.queue.all_answered(),
            Turn::Stopping => self.queue.all_answered() && self.aborts == 0,
            Turn::Idle | Turn::Running | Turn::Ended => false,
        };
        if rests {
            self.turn = Turn::Idle;
            self.run += 1;
            self.status.rest();
            let begins = self.begins.take();
            self.say_untaken(begins.map(|(_, words)| words));
        }
    }

    /// The harness is gone, and with it what it held.
    fn give_back(&mut self) {
        let begins = self.begins.take().map(|(_, words)| words);
        let waiting: Vec<String> = self.queue.waiting().map(|one| one.text.clone()).collect();
        self.queue = Queue::default();
        self.say_untaken(begins.into_iter().chain(waiting));
    }

    fn say_untaken(&mut self, words: impl IntoIterator<Item = String>) {
        for words in words {
            let line = format!("{UNTAKEN}\n{words}");
            self.say(Item::Announcement(Text::new(&line)));
            self.untaken.push(words);
        }
    }

    fn end_goal(&mut self, why: Over) {
        if let Some(goal) = &mut self.goal {
            goal.end(why);
        }
    }

    fn go_on(&mut self) -> Vec<Effect> {
        let (Some(next), Some(goal)) = (self.goal_next(), &mut self.goal) else {
            return Vec::new();
        };
        if let Next::End(why) = next {
            goal.end(why);
            let line = format!("목표: {}.", goal.state());
            self.say(Item::Announcement(Text::new(&line)));
            return Vec::new();
        }
        let text = goal.begin();
        let number = self.queue.sent(&text, false, false);
        goal.sent = Some(number);
        self.turn = Turn::Waiting;
        if goal.runs() > 1 {
            let line = format!(
                "목표를 향해 이어 갑니다. 실행 {}/{}",
                goal.runs(),
                goal.most()
            );
            self.say(Item::Announcement(Text::new(&line)));
        }
        vec![Effect::SendPrompt(number, text)]
    }

    fn say(&mut self, item: Item) {
        self.transcript.add(item);
    }

    fn shell(&mut self, command: String) -> Vec<Effect> {
        if !self.takes_shell() {
            return Vec::new();
        }
        self.shell = Some(self.transcript.add(Item::Tool(Tool {
            name: Text::new(USER_SHELL),
            input: Text::new(&command),
            output: Text::default(),
            state: ToolState::Running,
        })));
        vec![Effect::SendShell(command)]
    }

    fn shell_done(&mut self, output: &str, failed: bool, cancelled: bool) {
        let Some(id) = self.shell.take() else {
            return;
        };
        self.transcript.edit(id, |item| {
            if let Item::Tool(tool) = item {
                tool.output = Text::new(output);
                tool.state = match () {
                    () if cancelled => ToolState::Cut,
                    () if failed => ToolState::Failed,
                    () => ToolState::Succeeded,
                };
            }
        });
    }

    fn cut_shell(&mut self) {
        if let Some(id) = self.shell.take() {
            self.transcript.edit(id, Item::cut);
        }
    }

    fn open_block(&mut self, block: u32, content: Block) {
        if self.blocks.len() >= MAX_OPEN {
            return;
        }
        let id = self.add_block(content, Progress::Streaming);
        if let Some(replaced) = self.blocks.insert(block, id) {
            self.transcript.edit(replaced, Item::cut);
        }
    }

    fn add_block(&mut self, content: Block, progress: Progress) -> ItemId {
        match content {
            Block::Answer(text) => self
                .transcript
                .add(Item::Answer(Text::new(&text), progress)),
            Block::Thinking(text) => self
                .transcript
                .add(Item::Thinking(Text::new(&text), progress)),
            Block::Tool { call, name, input } => {
                self.add_tool(call, &name, &input, ToolState::Requested)
            }
        }
    }

    fn add_tool(&mut self, call: String, name: &str, input: &str, state: ToolState) -> ItemId {
        let id = self.transcript.add(Item::Tool(Tool {
            name: Text::new(name),
            input: Text::new(input),
            output: Text::default(),
            state,
        }));
        let room = self.tools.len() < MAX_OPEN || self.tools.contains_key(&call);
        if room && call.len() <= MAX_CALL {
            if let Some(replaced) = self.tools.insert(call, id) {
                self.transcript.edit(replaced, Item::cut);
            }
        } else {
            self.transcript.edit(id, Item::cut);
        }
        id
    }

    fn edit_block(&mut self, block: u32, change: impl FnOnce(&mut Item)) {
        if let Some(id) = self.blocks.get(&block) {
            self.transcript.edit(*id, change);
        }
    }

    fn message_finished(&mut self, blocks: Vec<Block>, end: MessageEnd) {
        let last = blocks.len().saturating_sub(1);
        for (at, content) in blocks.into_iter().enumerate() {
            let progress = if at == last && end != MessageEnd::Complete {
                Progress::Cut
            } else {
                Progress::Complete
            };
            let block = u32::try_from(at).unwrap_or(u32::MAX);
            if self.blocks.contains_key(&block) {
                self.edit_block(block, |item| fill(item, content, progress));
                self.blocks.remove(&block);
            } else if !matches!(&content, Block::Answer(text) | Block::Thinking(text) if text.is_empty())
            {
                self.add_block(content, progress);
            }
        }
        self.cut_blocks();
        if let Some(goal) = &mut self.goal {
            // One that has waited and went out came to nothing for another reason.
            goal.crowded(self.cost.busy);
            goal.answered(match &end {
                MessageEnd::Failed(reason) => Some(reason),
                MessageEnd::Complete | MessageEnd::Cut => None,
            });
        }
        if let MessageEnd::Failed(reason) = end {
            self.failed(&reason);
        }
    }

    /// A request brought no answer. What the proxy says of another maker is for the agent, and the
    /// user has a line about it already.
    fn failed(&mut self, why: &str) {
        if !why.contains(NOT_CHOSEN) {
            self.say(Item::Problem(Text::new(why)));
        }
    }

    fn tool_started(&mut self, call: String, name: &str, input: &str) {
        if self.tools.contains_key(&call) {
            self.edit_tool(&call, |tool| {
                tool.input = Text::new(input);
                tool.state = ToolState::Running;
            });
        } else {
            self.add_tool(call, name, input, ToolState::Running);
        }
    }

    fn edit_tool(&mut self, call: &str, change: impl FnOnce(&mut Tool)) {
        if let Some(id) = self.tools.get(call) {
            self.transcript.edit(*id, |item| {
                if let Item::Tool(tool) = item {
                    change(tool);
                }
            });
        }
    }

    /// The streamed blocks that the message did not finish. Tool calls still wait for a result.
    fn cut_blocks(&mut self) {
        for (_, id) in std::mem::take(&mut self.blocks) {
            self.transcript.edit(id, |item| {
                if !matches!(item, Item::Tool(_)) {
                    item.cut();
                }
            });
        }
    }

    fn cut_open_items(&mut self) {
        self.cut_blocks();
        for (_, id) in std::mem::take(&mut self.tools) {
            self.transcript.edit(id, Item::cut);
        }
    }
}

/// Puts the full content into the item that was streamed for it.
fn fill(item: &mut Item, content: Block, finished: Progress) {
    match (item, content) {
        (Item::Answer(shown, progress), Block::Answer(text))
        | (Item::Thinking(shown, progress), Block::Thinking(text)) => {
            *shown = Text::new(&text);
            *progress = finished;
        }
        (Item::Tool(tool), Block::Tool { input, .. }) => tool.input = Text::new(&input),
        // The content is of another kind than the block that was started. Keep what was shown.
        (item, _) => item.cut(),
    }
}
