//! The hooks of the user and of plugins, in the `hooks.json` of Claude Code (ADR 0018). Only what
//! is understood whole is used. The rest is named with the reason, never left out without a word:
//! a condition that is ignored would block what it should not.
//!
//! ```json
//! {"hooks": {"PostToolUse": [{"matcher": "Edit|Write", "hooks": [
//!   {"type": "command", "command": "\"${CLAUDE_PLUGIN_ROOT}/hooks/fmt.sh\"", "timeout": 10}
//! ]}]}}
//! ```

use std::fmt;

use crate::display::{DisplayText, quoted};
use crate::llm::{Json, parse as json};

/// Of one file, used and unused.
pub const MAX_HOOKS: usize = 64;
const MAX_ARGS: usize = 64;
/// Bytes of a command or an argument. A longer line could not be drawn as it is.
const MAX_COMMAND: usize = crate::display::MAX_LINE;
const SECONDS: u16 = 60;
const MAX_SECONDS: u16 = 600;

/// When a hook runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum When {
    SessionStart,
    UserPromptSubmit,
    PreToolUse,
    PostToolUse,
    Stop,
}

impl When {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "SessionStart" => Self::SessionStart,
            "UserPromptSubmit" => Self::UserPromptSubmit,
            "PreToolUse" => Self::PreToolUse,
            "PostToolUse" => Self::PostToolUse,
            "Stop" => Self::Stop,
            _ => return None,
        })
    }

    /// As it stands in the file.
    pub fn name(self) -> &'static str {
        match self {
            Self::SessionStart => "SessionStart",
            Self::UserPromptSubmit => "UserPromptSubmit",
            Self::PreToolUse => "PreToolUse",
            Self::PostToolUse => "PostToolUse",
            Self::Stop => "Stop",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hook {
    pub when: When,
    /// Which tools, or for [`When::SessionStart`] which starts. `None` is all of them.
    pub matcher: Option<String>,
    /// For a shell, or a program if there are `args`.
    pub command: String,
    pub args: Option<Vec<String>>,
    pub seconds: u16,
    /// If it fails, what it was asked about does not happen.
    pub blocks_on_failure: bool,
}

impl Hook {
    /// What runs, exactly. With arguments every part is in quotes, as no shell takes it apart.
    pub fn shown(&self) -> String {
        let Some(args) = &self.args else {
            return self.command.clone();
        };
        let parts: Vec<String> = [&self.command]
            .into_iter()
            .chain(args)
            .map(|part| quoted(part))
            .collect();
        parts.join(" ")
    }
}

/// What is not used, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unused {
    /// The name of the event as the file has it.
    pub when: String,
    /// The command, if there is one.
    pub command: Option<String>,
    pub why: Why,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Why {
    Event,
    /// Another type than `command`.
    Type(String),
    /// A field that is not known, or one with a value that changes what the hook does.
    Field(String),
    WrongType(&'static str),
    /// It would not be drawn as it is written.
    NotShown,
    TooLong,
    /// Only for starts that do not exist here.
    NeverMatches,
    /// It wants a value of the settings of its plugin, and there are none here.
    Settings,
    TooMany,
}

impl fmt::Display for Unused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&quoted(&self.when))?;
        if let Some(command) = &self.command {
            write!(f, " {}", quoted(command))?;
        }
        f.write_str(": ")?;
        match &self.why {
            Why::Event => f.write_str("PieCrust에 없는 때입니다"),
            Why::Type(kind) => write!(f, "type이 {}인 훅은 쓰지 않습니다", quoted(kind)),
            Why::Field(field) => write!(
                f,
                "{} 칸을 따르지 못합니다. 모른 척하면 뜻이 바뀝니다",
                quoted(field)
            ),
            Why::WrongType(field) => write!(f, "'{field}' 칸의 값이 틀렸습니다"),
            Why::NotShown => f.write_str("그대로 보일 수 없는 글자(탭 등)가 있습니다"),
            Why::TooLong => write!(
                f,
                "명령이 {} KiB보다 길거나 인수가 너무 많습니다",
                MAX_COMMAND >> 10
            ),
            Why::NeverMatches => f.write_str("PieCrust에 없는 시작에만 맞습니다"),
            Why::Settings => {
                f.write_str("플러그인의 설정(user_config)을 쓰고, 여기에는 그것이 없습니다")
            }
            Why::TooMany => write!(f, "훅은 {MAX_HOOKS}개까지만 씁니다. 여기부터 쓰지 않습니다"),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hooks {
    /// In the order of the file.
    pub hooks: Vec<Hook>,
    pub unused: Vec<Unused>,
}

/// The file as a whole is not understood, and none of its hooks is used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotHooks;

impl fmt::Display for NotHooks {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("hooks.json은 {\"hooks\": {\"PreToolUse\": [...]}} 꼴의 JSON이어야 합니다")
    }
}

pub fn parse(text: &str) -> Result<Hooks, NotHooks> {
    let file = json(text).map_err(|_| NotHooks)?;
    let Json::Object(fields) = &file else {
        return Err(NotHooks);
    };
    let events = file.member("hooks").ok_or(NotHooks)?;
    let mut found = Hooks::default();
    for (field, _) in fields {
        if !matches!(field.as_str(), "hooks" | "description" | "$schema") {
            if found.hooks.len() + found.unused.len() >= MAX_HOOKS {
                found.leave(field, None, Why::TooMany);
                return Ok(found);
            }
            found.leave(field, None, Why::Field(field.clone()));
        }
    }
    found.add(events)?;
    Ok(found)
}

impl Hooks {
    /// Adds those of a map of events. After an error none of them is there.
    pub(crate) fn add(&mut self, events: &Json<'_>) -> Result<(), NotHooks> {
        let Json::Object(events) = events else {
            return Err(NotHooks);
        };
        if events
            .iter()
            .any(|(_, groups)| !matches!(groups, Json::List(_)))
        {
            return Err(NotHooks);
        }
        for (event, groups) in events {
            for group in groups.items() {
                let left = MAX_HOOKS.saturating_sub(self.hooks.len() + self.unused.len());
                for one in read_group(event, group, left.saturating_add(1)) {
                    if self.hooks.len() + self.unused.len() >= MAX_HOOKS {
                        self.leave(event, None, Why::TooMany);
                        return Ok(());
                    }
                    match one {
                        Ok(hook) => self.hooks.push(hook),
                        Err(unused) => self.unused.push(unused),
                    }
                }
            }
        }
        Ok(())
    }

    fn leave(&mut self, when: &str, command: Option<&str>, why: Why) {
        self.unused.push(Unused::new(when, command, why));
    }
}

impl Unused {
    fn new(when: &str, command: Option<&str>, why: Why) -> Self {
        Self {
            when: when.to_owned(),
            command: command.map(str::to_owned),
            why,
        }
    }
}

/// Every hook of the group, used or not, up to `limit`. What is wrong with the group is wrong
/// with each of them.
fn read_group(event: &str, group: &Json<'_>, limit: usize) -> Vec<Result<Hook, Unused>> {
    let hooks = group.member("hooks").map_or(&[][..], Json::items);
    let of_group = matcher(event, group);
    if hooks.is_empty() {
        let why = of_group.err().unwrap_or(Why::WrongType("hooks"));
        return vec![Err(Unused::new(event, None, why))];
    }
    let read = |hook: &Json<'_>| {
        let command = text(hook, "command").ok().flatten();
        of_group
            .clone()
            .and_then(|(when, matcher)| read_hook(when, matcher, hook))
            .map_err(|why| Unused::new(event, command, why))
    };
    hooks.iter().take(limit).map(read).collect()
}

fn matcher(event: &str, group: &Json<'_>) -> Result<(When, Option<String>), Why> {
    let when = When::parse(event).ok_or(Why::Event)?;
    let Json::Object(fields) = group else {
        return Err(Why::WrongType("hooks"));
    };
    if let Some((field, _)) = fields
        .iter()
        .find(|(name, _)| name != "matcher" && name != "hooks")
    {
        return Err(Why::Field(field.clone()));
    }
    let matcher = text(group, "matcher")?.filter(|matcher| !matches!(*matcher, "" | "*"));
    match (when, matcher) {
        // Claude Code reads none there either.
        (When::UserPromptSubmit | When::Stop, _) | (_, None) => Ok((when, None)),
        (_, Some(matcher)) if matcher.contains('\n') || shows(matcher).is_none() => {
            Err(Why::NotShown)
        }
        (When::SessionStart, Some(matcher)) if never_starts(matcher) => Err(Why::NeverMatches),
        (_, Some(matcher)) => Ok((when, Some(matcher.to_owned()))),
    }
}

/// A list of names without one of the starts that there are. Anything else is a pattern, which
/// only the extension can try.
fn never_starts(matcher: &str) -> bool {
    let names = |c: char| c.is_ascii_alphanumeric() || "_- ,|".contains(c);
    let mut each = matcher.split(['|', ',']).map(str::trim);
    matcher.chars().all(names) && !each.any(|name| matches!(name, "startup" | "resume"))
}

fn read_hook(when: When, matcher: Option<String>, hook: &Json<'_>) -> Result<Hook, Why> {
    let Json::Object(fields) = hook else {
        return Err(Why::WrongType("hooks"));
    };
    match text(hook, "type")? {
        Some("command") => {}
        Some(other) => return Err(Why::Type(other.to_owned())),
        None => return Err(Why::WrongType("type")),
    }
    let mut seconds = SECONDS;
    let mut blocks_on_failure = false;
    let mut args = None;
    for (field, value) in fields {
        match (field.as_str(), value) {
            ("type" | "command" | "statusMessage" | "powershell", _)
            | ("async", Json::Bool(false)) => {}
            ("shell", Json::Text(shell)) if shell == "bash" => {}
            ("timeout", value) => {
                let given = value.count().filter(|seconds| *seconds > 0);
                let given = given.ok_or(Why::WrongType("timeout"))?;
                seconds = u16::try_from(given).map_or(MAX_SECONDS, |given| given.min(MAX_SECONDS));
            }
            ("onFailure", Json::Text(what)) if what == "block" => blocks_on_failure = true,
            ("onFailure", Json::Text(what)) if what == "continue" => {}
            ("onFailure", _) => return Err(Why::WrongType("onFailure")),
            ("args", Json::List(items)) => {
                let each = items.iter().map(|item| match item {
                    Json::Text(text) => Some(text.clone()),
                    Json::Null
                    | Json::Bool(_)
                    | Json::Number(_)
                    | Json::List(_)
                    | Json::Object(_) => None,
                });
                let each: Option<Vec<String>> = each.collect();
                args = Some(each.ok_or(Why::WrongType("args"))?);
            }
            ("args", _) => return Err(Why::WrongType("args")),
            _ => return Err(Why::Field(field.clone())),
        }
    }
    let command = text(hook, "command")?.filter(|command| !command.trim().is_empty());
    let command = command.ok_or(Why::WrongType("command"))?.to_owned();
    let parts = || [&command].into_iter().chain(args.iter().flatten());
    if parts().any(|part| part.len() > MAX_COMMAND) || parts().count() > MAX_ARGS {
        return Err(Why::TooLong);
    }
    if parts().any(|part| shows(part).is_none()) {
        return Err(Why::NotShown);
    }
    if parts().any(|part| part.contains("${user_config.")) {
        return Err(Why::Settings);
    }
    let hook = Hook {
        when,
        matcher,
        command,
        args,
        seconds,
        blocks_on_failure,
    };
    // With arguments all of it is one line, and a longer one is not drawn as it is.
    shows(&hook.shown()).ok_or(Why::TooLong)?;
    Ok(hook)
}

fn shows(text: &str) -> Option<DisplayText> {
    DisplayText::verbatim(text)
}

/// The text of this field, `None` without the field.
fn text<'a>(object: &'a Json<'_>, field: &'static str) -> Result<Option<&'a str>, Why> {
    match object.member(field) {
        None => Ok(None),
        Some(Json::Text(text)) => Ok(Some(text)),
        Some(Json::Null | Json::Bool(_) | Json::Number(_) | Json::List(_) | Json::Object(_)) => {
            Err(Why::WrongType(field))
        }
    }
}
