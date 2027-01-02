//! What the harness says about itself, and what the user orders it to do beside prompts.
//!
//! All of it comes from inside the sandbox. It arrives as [`Report`]s, which is the one way for a
//! state of the harness or of an extension to reach a UI, and is kept in a [`Status`] of limited
//! size.

use piecrust_policy::cost::{FAST, all_stand_ins};
use piecrust_policy::makers::{self, Maker};
use serde::{Deserialize, Serialize};

use crate::source::{Source, Sourced};
use crate::transcript::Text;
use crate::{images, search};

/// Models that can be offered, and bytes of the name or the id of one.
const MAX_MODELS: usize = 96;
const MAX_NAME: usize = 200;
const MAX_EFFORTS: usize = 7;
const MAX_COMMANDS: usize = 128;
/// Notes that are kept at once, bytes of a key, and bytes of a note. One for each of 16 MCP
/// servers, and room for what else the extension says.
const MAX_NOTES: usize = 32;
const MAX_KEY: usize = 64;
const MAX_NOTE: usize = 16 << 10;
/// The notes of PieCrust's own extension: the plan that it proposes, and what is to do, a line for
/// each step that begins with `- `, or with `> ` while it is worked on, or `x ` when it is done.
pub(crate) const PLAN: &str = "plan";
const TODO: &str = "todo";
const MAX_STEPS: usize = 50;

/// Nothing in it before the harness has said it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    pub model: Option<Model>,
    pub effort: Option<Effort>,
    /// What can be chosen. The proxy lets each of them through.
    pub models: Vec<Model>,
    /// What can be chosen with this model.
    pub efforts: Vec<Effort>,
    pub usage: Option<Usage>,
    pub compacting: Option<Compacting>,
    pub retry: Option<Retry>,
    /// What a prompt can begin with, after a `/`.
    pub commands: Vec<Command>,
    notes: Vec<(Text, Text)>,
}

impl Sourced for Status {
    const SOURCE: Source = Source::Inside;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Model {
    pub id: Text,
    pub name: Text,
}

/// How much the model thinks before it answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    Off,
    Minimal,
    Low,
    Medium,
    High,
    XHigh,
    Max,
}

impl Effort {
    pub fn words(self) -> &'static str {
        match self {
            Self::Off => "끔",
            Self::Minimal => "최소",
            Self::Low => "낮음",
            Self::Medium => "중간",
            Self::High => "높음",
            Self::XHigh => "매우 높음",
            Self::Max => "최대",
        }
    }
}

/// Of the whole conversation, as the harness counts it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub context: Option<Context>,
}

/// How full the memory of the model is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Context {
    /// Unknown after a compaction, until the model has answered again.
    pub tokens: Option<u64>,
    pub window: u64,
}

impl Usage {
    /// For both UIs, one fact on each line.
    pub fn lines(&self) -> Vec<String> {
        let context = self.context.as_ref().map(|context| {
            let window = tokens(context.window);
            match (context.percent(), context.tokens) {
                (Some(percent), Some(used)) => {
                    format!("컨텍스트 {percent}%, {window} 토큰 중 {}", tokens(used))
                }
                _ => format!("컨텍스트 {window} 토큰, 쓴 양은 다음 답이 오면 압니다"),
            }
        });
        let sent = format!("입력 {}, 출력 {}", tokens(self.input), tokens(self.output));
        let cache = format!(
            "캐시 읽기 {}, 쓰기 {}",
            tokens(self.cache_read),
            tokens(self.cache_write)
        );
        context.into_iter().chain([sent, cache]).collect()
    }
}

impl Context {
    pub fn percent(&self) -> Option<u64> {
        let percent = self.tokens?.saturating_mul(100).checked_div(self.window)?;
        Some(percent)
    }
}

/// `950`, `12.3k` or `1.2M`.
pub fn tokens(count: u64) -> String {
    let (unit, name) = match count {
        ..1_000 => return count.to_string(),
        1_000..1_000_000 => (1_000, "k"),
        1_000_000.. => (1_000_000, "M"),
    };
    format!("{}.{}{name}", count / unit, count % unit * 10 / unit)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Compacting {
    /// The user ordered it. The harness takes no prompt until it is done.
    Ordered,
    /// The memory of the model was nearly full. It belongs to a run.
    Full,
}

/// A skill, a template of a prompt or a command of an extension.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Command {
    pub name: Text,
    pub about: Text,
    pub origin: CommandOrigin,
}

/// Who wrote a command of the harness, as the harness says it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CommandOrigin {
    /// Came with pi or with what `PieCrust` adds to it.
    #[default]
    Harness,
    /// A file of the user's own.
    MyCommand,
    MySkill,
    /// A skill of the workspace that the user has confirmed.
    FolderSkill,
    /// A skill or a command of a plugin that the user has turned on.
    Plugin,
}

impl CommandOrigin {
    /// Beside the command in a menu.
    pub fn label(self) -> &'static str {
        match self {
            Self::Harness => "pi의 명령",
            Self::MyCommand => "내 명령",
            Self::MySkill => "내 스킬",
            Self::FolderSkill => "이 폴더의 스킬",
            Self::Plugin => "플러그인",
        }
    }
}

impl Command {
    /// One word, so that it can be told from what follows it and from a path.
    fn can_be_written(&self) -> bool {
        let name = self.name.as_str();
        let breaks = |c: char| c == '/' || c.is_whitespace();
        (1..=MAX_NAME).contains(&name.len()) && !name.contains(breaks)
    }
}

/// How far a step of the list is that the model keeps of its task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Open,
    Doing,
    Done,
}

/// The model did not answer, and the harness asks again after a while.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Retry {
    pub attempt: u32,
    pub most: u32,
    pub reason: Text,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Report {
    Uses {
        model: Option<Model>,
        effort: Effort,
    },
    Effort(Effort),
    Models(Vec<Model>),
    Efforts(Vec<Effort>),
    /// The model is the one that was ordered.
    Switched,
    Usage(Usage),
    Compacting(Compacting),
    Compacted(Compacted),
    Retrying(Retry),
    /// It worked, or was given up.
    Retried,
    Commands(Vec<Command>),
    /// What an extension wants to be seen as its state, by the name that it gave it. `None` takes
    /// it away. A line longer than 4,096 characters arrives broken, so an extension that writes
    /// JSON puts it on many lines.
    Note {
        key: String,
        text: Option<String>,
    },
}

/// How a compaction went.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Compacted {
    /// Tokens before, and about how many after.
    Done {
        before: u64,
        after: Option<u64>,
    },
    Stopped,
    Failed(String),
}

/// From the user to the harness, beside prompts and aborts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Order {
    /// Use the model with this id from now on.
    Model(String),
    Effort(Effort),
    /// Replace the older part of what the model remembers by a summary.
    Compact,
    /// Plan and change nothing, or no longer. The session process sees to it, and the harness is
    /// told nothing.
    Plan(bool),
    /// Take away the plan that was proposed. The session goes on planning.
    RefusePlan,
    /// Run this model in fast mode from now on, or no longer. The session process sees to it, as
    /// for the next two, and the harness is told nothing.
    Fast {
        model: String,
        on: bool,
    },
    /// Let this model answer when another one refuses, or no longer.
    Fallback {
        model: String,
        on: bool,
    },
    /// Let the agent ask a stronger model of the same maker for advice, or no longer.
    Advice(bool),
    /// The session may cost so much, in millionths of a dollar. `None` is no limit.
    Limit(Option<u64>),
    /// Let the maker with this name search the web for the agent from now on, or nobody. The user
    /// has confirmed [`search::switch`](crate::search::switch).
    Search(Option<String>),
    /// Let the maker with this name make images for the agent from now on, or nobody. The user has
    /// confirmed what [`images::choices`](crate::images::choices) says of it.
    Images(Option<String>),
    /// Go on by itself for this until the agent says that it is reached, for so many runs at most.
    /// The session process sees to it, and the harness is told nothing.
    Goal {
        text: String,
        runs: u32,
    },
    /// No longer go on for the goal. The run that goes on is not stopped. One that is over goes
    /// out of sight.
    EndGoal,
}

/// What the harness tells only when it is asked. The answer is a [`Report`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Question {
    Models,
    /// Which model and effort it uses, and what can be chosen with that model.
    Uses,
    Usage,
    Commands,
}

impl Status {
    /// What the extension put there by this name.
    pub fn note(&self, key: &str) -> Option<&Text> {
        let found = self.notes().find(|(name, _)| name.as_str() == key);
        found.map(|(_, text)| text)
    }

    pub fn notes(&self) -> impl Iterator<Item = (&Text, &Text)> {
        self.notes.iter().map(|(key, text)| (key, text))
    }

    /// What the model says that is to do for its task.
    pub fn todo(&self) -> Vec<(Step, &str)> {
        let lines = self.note(TODO).map_or("", Text::as_str).lines();
        let step = |line: &'_ str| {
            let step = match line.get(..2)? {
                "- " => Step::Open,
                "> " => Step::Doing,
                "x " => Step::Done,
                _ => return None,
            };
            Some(step)
        };
        let steps = lines.filter_map(|line| Some((step(line)?, line.get(2..)?)));
        steps.take(MAX_STEPS).collect()
    }

    /// The same in one line, while something of it is left.
    pub fn todo_line(&self) -> Option<String> {
        let steps = self.todo();
        let doing = steps.iter().find(|(step, _)| *step == Step::Doing);
        let doing = doing.map_or_else(String::new, |(_, text)| format!(" · 지금: {text}"));
        Some(format!("{}{doing}", self.todo_count()?))
    }

    /// How many of them are done, while something is left.
    pub fn todo_count(&self) -> Option<String> {
        let steps = self.todo();
        let done = steps.iter().filter(|(step, _)| *step == Step::Done).count();
        (done < steps.len()).then(|| format!("에이전트의 할 일 {done}/{}", steps.len()))
    }

    /// What it does beside answering, for the line that says what goes on.
    pub fn work(&self) -> Option<String> {
        if self.compacting.is_some() {
            return Some("앞의 대화를 요약하는 중".into());
        }
        let retry = self.retry.as_ref()?;
        Some(format!(
            "모델에 다시 묻는 중 {}/{}",
            retry.attempt, retry.most
        ))
    }

    /// Who gets the conversation, as the harness says.
    pub(crate) fn maker(&self) -> Option<&'static Maker> {
        makers::of(self.model.as_ref()?.id.as_str())
    }

    /// What can be chosen, by the company that gets the conversation then. The harness is told only
    /// of makers whose key is there, so one without models has none. If code inside says something
    /// else, a choice still opens nothing without the key.
    pub fn by_maker(&self) -> Vec<(&'static Maker, Vec<&Model>)> {
        let of = |maker: &'static Maker| {
            let is_its = |model: &&Model| makers::of(model.id.as_str()) == Some(maker);
            (maker, self.models.iter().filter(is_its).collect())
        };
        makers::all().map(of).collect()
    }

    /// Whether the harness can be told this.
    pub(crate) fn offers(&self, order: &Order) -> bool {
        match order {
            Order::Model(id) => self.models.iter().any(|model| model.id.as_str() == id),
            Order::Effort(effort) => self.efforts.contains(effort),
            Order::Compact => self.compacting.is_none(),
            Order::Plan(_) => true,
            Order::RefusePlan => self.note(PLAN).is_some(),
            Order::Fast { model, .. } => FAST.contains(&model.as_str()),
            Order::Fallback { model, .. } => all_stand_ins().contains(model.as_str()),
            Order::Advice(_) | Order::Limit(_) | Order::Goal { .. } | Order::EndGoal => true,
            // The company that the user has read. It may be another one by now.
            Order::Search(by) => by.as_deref().is_none_or(|by| {
                let now = search::by(self, self.maker());
                now.is_some_and(|now| now.maker.id == by)
            }),
            Order::Images(by) => by.as_deref().is_none_or(|by| {
                let by = images::named(by);
                by.is_some_and(|by| images::has_key(self, by.maker))
            }),
        }
    }

    pub(crate) fn take(&mut self, report: Report) {
        let fits = |model: &Model| {
            let fits = |text: &Text| (1..=MAX_NAME).contains(&text.as_str().len());
            fits(&model.id) && fits(&model.name)
        };
        match report {
            Report::Uses { model, effort } => {
                (self.model, self.effort) = (model.filter(fits), Some(effort));
            }
            Report::Effort(effort) => self.effort = Some(effort),
            Report::Models(models) => {
                self.models = models.into_iter().filter(fits).take(MAX_MODELS).collect();
            }
            Report::Efforts(efforts) => {
                // There are not more, so this keeps all that are named once.
                self.efforts = efforts.into_iter().take(MAX_EFFORTS).collect();
            }
            Report::Switched => {}
            Report::Usage(usage) => self.usage = Some(usage),
            Report::Compacting(why) => self.compacting = Some(why),
            Report::Compacted(_) => self.compacting = None,
            Report::Retrying(retry) => {
                let reason = cut(retry.reason.as_str(), MAX_NOTE);
                self.retry = Some(Retry { reason, ..retry });
            }
            Report::Retried => self.retry = None,
            Report::Commands(commands) => {
                let commands = commands.into_iter().filter(Command::can_be_written);
                let commands = commands.map(|command| Command {
                    about: cut(command.about.as_str(), MAX_NAME),
                    ..command
                });
                self.commands = commands.take(MAX_COMMANDS).collect();
            }
            Report::Note { key, text } => self.put(&key, text.as_deref()),
        }
    }

    pub(crate) fn put(&mut self, key: &str, text: Option<&str>) {
        if key.len() > MAX_KEY {
            return;
        }
        let key = Text::new(key);
        let at = self.notes.iter().position(|(name, _)| *name == key);
        match (text.map(|text| cut(text, MAX_NOTE)), at) {
            (Some(text), Some(at)) => {
                if let Some((_, shown)) = self.notes.get_mut(at) {
                    *shown = text;
                }
            }
            (Some(text), None) if self.notes.len() < MAX_NOTES => self.notes.push((key, text)),
            (None, Some(at)) => drop(self.notes.remove(at)),
            (Some(_) | None, None) => {}
        }
    }

    /// Nothing goes on any more.
    pub(crate) fn rest(&mut self) {
        (self.compacting, self.retry) = (None, None);
    }
}

fn cut(text: &str, most: usize) -> Text {
    let kept = text.get(..text.floor_char_boundary(most));
    Text::new(kept.unwrap_or_default())
}
