//! Turn state and how each event changes the transcript.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::status::{Compacted, Compacting, Order, PLAN, Question, Report, Status, tokens};
use crate::transcript::{Item, ItemId, Progress, Text, Tool, ToolState, Transcript};

/// Blocks or tool calls that may be open at once. More are left out.
const MAX_OPEN: usize = 1024;
/// Bytes of a name that a tool call may have. It is kept while the call is open.
const MAX_CALL: usize = 1 << 10;

/// What the prompt that ends one job inside begins with.
pub const STOP_JOB: &str = "/piecrust-job-stop ";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Event {
    // From a person.
    /// Send a prompt. During a run it waits for the end of that run. It does nothing unless
    /// [`Session::takes_prompts`], so check first and keep the input.
    Submit(String),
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
    /// The end of what the harness wrote on its stderr.
    HarnessStderr(String),

    // From the harness, and so from anything inside the sandbox.
    PromptAnswered(PromptAnswer),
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
    SendPrompt(String),
    /// Also empties the harness's queue.
    SendAbort,
    DismissDialog {
        id: String,
    },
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
    /// Prompts sent and not answered. One of them can still start a run after an abort.
    prompts: u32,
    /// Aborts sent and not confirmed.
    aborts: u32,
    transcript: Transcript,
    /// The blocks of the message that is being streamed.
    blocks: BTreeMap<u32, ItemId>,
    /// Tool calls without a result.
    tools: BTreeMap<String, ItemId>,
    #[serde(default)]
    status: Status,
    /// The user wants a plan and no change. Only the user says so.
    #[serde(default)]
    plans: bool,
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

    /// Whether the session only plans.
    pub fn plans(&self) -> bool {
        self.plans
    }

    /// The plan that waits for the user. It comes from inside.
    pub fn proposal(&self) -> Option<&Text> {
        self.status.note(PLAN).filter(|_| self.plans)
    }

    /// Whether it plans and what is to do, in one line. Nothing if there is neither.
    pub fn aim(&self) -> Option<String> {
        let plans = match self.proposal() {
            Some(_) => Some("계획 모드 · 제안한 계획이 기다립니다"),
            None => self.plans.then_some("계획 모드"),
        };
        let parts = plans.map(str::to_owned).into_iter();
        let parts: Vec<String> = parts.chain(self.status.todo_line()).collect();
        (!parts.is_empty()).then(|| parts.join(" · "))
    }

    /// Whether something goes on that an abort stops: a run, or a compaction that the user
    /// ordered.
    pub fn works(&self) -> bool {
        match self.turn {
            Turn::Waiting | Turn::Running => true,
            Turn::Idle => self.status.compacting.is_some(),
            Turn::Stopping | Turn::Ended => false,
        }
    }

    /// Whether [`Event::Submit`] does anything now.
    pub fn takes_prompts(&self) -> bool {
        let compacts = self.status.compacting == Some(Compacting::Ordered);
        !compacts && !matches!(self.turn, Turn::Stopping | Turn::Ended)
    }

    /// Whether [`Event::Ordered`] does anything now with this order. A compaction would end a run.
    pub fn takes(&self, order: &Order) -> bool {
        let fits = match order {
            Order::Compact => self.turn == Turn::Idle,
            Order::Model(_) | Order::Effort(_) => self.turn != Turn::Ended,
            Order::Plan(plans) => self.turn != Turn::Ended && *plans != self.plans,
            Order::RefusePlan => self.turn != Turn::Ended && self.plans,
        };
        fits && self.status.offers(order)
    }

    /// The same conversation for a harness that has just started. Nothing is open any more. It
    /// goes on planning, and the plan still waits.
    #[must_use]
    pub fn resumed(mut self) -> Self {
        self.cut_open_items();
        let mut status = Status::default();
        status.put(PLAN, self.proposal().map(Text::as_str));
        Self {
            transcript: self.transcript,
            plans: self.plans,
            status,
            ..Self::default()
        }
    }
}

pub fn step(session: &mut Session, event: Event) -> Vec<Effect> {
    match event {
        Event::Submit(text) => return session.submit(text),
        Event::Abort => return session.abort(),
        Event::Ordered(order) => return session.order(order),
        Event::HarnessExited => {
            session.turn = Turn::Ended;
            session.cut_open_items();
            session.status.rest();
        }
        Event::Announced(text) => session.say(Item::Announcement(Text::new(&text))),
        Event::HarnessStderr(text) => session.say(Item::HarnessStderr(Text::new(&text))),
        Event::PromptAnswered(answer) => return session.prompt_answered(answer),
        Event::AbortConfirmed => {
            session.aborts = session.aborts.saturating_sub(1);
            session.come_to_rest();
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
        Event::UserMessage(text) => session.say(Item::User(Text::new(&text))),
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
        // Nobody can answer before M3, and an unanswered dialog would hold the harness forever.
        Event::DialogOpened { id, title } => {
            session.say(Item::Dismissed(Text::new(&title)));
            return vec![Effect::DismissDialog { id }];
        }
        Event::Notice(text) => session.say(Item::Notice(Text::new(&text))),
        Event::Problem(text) => session.say(Item::Problem(Text::new(&text))),
        Event::Reported(report) => return session.reported(report),
    }
    Vec::new()
}

impl Session {
    fn submit(&mut self, text: String) -> Vec<Effect> {
        if !self.takes_prompts() {
            return Vec::new();
        }
        if self.turn == Turn::Idle {
            self.turn = Turn::Waiting;
        }
        self.prompts = self.prompts.saturating_add(1);
        // This is the answer to it. The stop of a job is none: the extension takes it.
        if !text.starts_with(STOP_JOB) {
            self.status.put(PLAN, None);
        }
        vec![Effect::SendPrompt(text)]
    }

    fn abort(&mut self) -> Vec<Effect> {
        match self.turn {
            Turn::Stopping | Turn::Ended => Vec::new(),
            Turn::Idle | Turn::Waiting | Turn::Running => {
                self.turn = Turn::Stopping;
                self.send_abort()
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
                self.status.put(PLAN, None);
                return Vec::new();
            }
            Order::RefusePlan => {
                self.status.put(PLAN, None);
                return Vec::new();
            }
            Order::Model(_) | Order::Effort(_) => {}
        }
        vec![Effect::Order(order)]
    }

    fn reported(&mut self, report: Report) -> Vec<Effect> {
        let mut follows = Vec::new();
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
            Report::Compacted(Compacted::Failed(why)) => self.say(Item::Problem(Text::new(why))),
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

    fn prompt_answered(&mut self, answer: PromptAnswer) -> Vec<Effect> {
        self.prompts = self.prompts.saturating_sub(1);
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
            PromptAnswer::Queued | PromptAnswer::Handled => {}
            PromptAnswer::Refused(reason) => self.say(Item::Problem(Text::new(&reason))),
        }
        self.come_to_rest();
        Vec::new()
    }

    /// Idle, once nothing that was sent can still start or stop a run.
    fn come_to_rest(&mut self) {
        let rests = match self.turn {
            Turn::Waiting => self.prompts == 0,
            Turn::Stopping => self.prompts == 0 && self.aborts == 0,
            Turn::Idle | Turn::Running | Turn::Ended => false,
        };
        if rests {
            self.turn = Turn::Idle;
            self.run += 1;
            self.status.rest();
        }
    }

    fn say(&mut self, item: Item) {
        self.transcript.add(item);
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
        if let MessageEnd::Failed(reason) = end {
            self.say(Item::Problem(Text::new(&reason)));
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
