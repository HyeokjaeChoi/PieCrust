//! What a tool call says it does, in words instead of JSON.

use std::ops::Range;
use std::rc::Rc;

use piecrust_client::{one_line, tool_row};
use piecrust_core::Text;
use piecrust_core::status::Step;
use serde_json::{Map, Value};

use crate::shared::kit::{starts, unmarked};

/// More would take long to read for each frame that shows the line.
const MOST_FOR_A_LINE: usize = 64 << 10;
/// Arguments with more parts than this are shown as they came.
const MOST_PARTS: usize = 64;

/// The arguments of pi's own tools and of `browser_open`, the telling ones first. The first three
/// name a call.
const KNOWN: [(&str, &str); 7] = [
    ("command", "명령"),
    ("pattern", "찾는 글"),
    ("path", "경로"),
    ("url", "주소"),
    ("oldText", "바꾸기 전"),
    ("newText", "바꾼 뒤"),
    ("content", "내용"),
];
const NAMING: usize = 3;

/// How an argument of an unfolded call is drawn.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Drawn {
    /// In the box for code, under its name.
    Code,
    /// A sentence or a few, which need no name.
    Words,
    /// One step of the list of what is to do.
    Step(Step),
}

/// One argument of an unfolded call.
pub(super) struct Part {
    /// In Korean if the argument is known. Otherwise the model chose it.
    pub(super) name: Text,
    pub(super) known: bool,
    pub(super) drawn: Drawn,
    pub(super) text: Text,
    /// Where inline code is in words, whose marks are gone.
    pub(super) code: Vec<Range<usize>>,
    /// The lines of `text`.
    pub(super) starts: Rc<[usize]>,
}

/// The one argument that names the call, as one line. Nothing if the arguments are not
/// understood, or not all there yet.
pub(super) fn about(input: &Text) -> Option<Text> {
    let arguments = Some(input)
        .filter(|input| input.as_str().len() <= MOST_FOR_A_LINE)
        .and_then(read)?;
    let named = KNOWN.iter().take(NAMING);
    let text = named
        .into_iter()
        .find_map(|(name, _)| arguments.get(*name)?.as_str())?;
    Some(one_line(text)).filter(|line| !line.as_str().is_empty())
}

/// Every argument, or all of them as they came if they are not understood. Of a tool whose
/// arguments are what the model says, only what it says.
pub(super) fn parts(name: &Text, input: &Text) -> Rc<[Part]> {
    let parts = read(input).and_then(|arguments| {
        if let Some(said) = said(name.as_str(), input, &arguments) {
            return Some(said);
        }
        let mut parts = Vec::new();
        collect(&arguments, &mut parts).then_some(parts)
    });
    let whole = || vec![part("", input.as_str())];
    parts.unwrap_or_else(whole).into()
}

fn said(name: &str, input: &Text, arguments: &Map<String, Value>) -> Option<Vec<Part>> {
    // Only where they have the shape of the tool.
    tool_row(name, input, false)?;
    let words = |drawn: Drawn, text: &str| {
        let (text, code) = unmarked(text);
        Part {
            drawn,
            code,
            ..part("", &text)
        }
    };
    let text = |name: &str| arguments.get(name).and_then(Value::as_str);
    Some(match name {
        "remember" => vec![words(Drawn::Words, text("text")?)],
        "propose_plan" => vec![words(Drawn::Words, text("plan")?)],
        "ask_user" => {
            let choices = arguments.get("choices").and_then(Value::as_array);
            let choices = choices.into_iter().flatten().filter_map(Value::as_str);
            let choices: Vec<_> = choices.map(|choice| format!("· {choice}")).collect();
            let question = words(Drawn::Words, text("question")?);
            let choices = (!choices.is_empty()).then(|| words(Drawn::Words, &choices.join("\n")));
            std::iter::once(question).chain(choices).collect()
        }
        "todo" => {
            let steps = arguments.get("steps").and_then(Value::as_array)?.iter();
            let steps = steps.filter_map(|step| {
                let state = match step.get("state")?.as_str()? {
                    "done" => Step::Done,
                    "in_progress" => Step::Doing,
                    _ => Step::Open,
                };
                Some(words(Drawn::Step(state), step.get("text")?.as_str()?))
            });
            steps.collect()
        }
        _ => return None,
    })
}

fn read(input: &Text) -> Option<Map<String, Value>> {
    let input = input.as_str().trim();
    // While the model still writes them, most of the text need not be read to know.
    if !input.ends_with('}') {
        return None;
    }
    serde_json::from_str(input).ok()
}

/// Whether everything found its place.
fn collect(arguments: &Map<String, Value>, parts: &mut Vec<Part>) -> bool {
    let rank = |name: &str| KNOWN.iter().position(|(known, _)| *known == name);
    let mut sorted: Vec<_> = arguments.iter().collect();
    sorted.sort_by_key(|(name, _)| rank(name).unwrap_or(KNOWN.len()));
    sorted.into_iter().all(|(name, value)| {
        match value {
            Value::String(text) => parts.push(part(name, text)),
            // Such as the edits of one file.
            Value::Array(items) if !items.is_empty() && items.iter().all(Value::is_object) => {
                let mut items = items.iter().filter_map(Value::as_object);
                return items.all(|item| collect(item, parts));
            }
            other => parts.push(part(name, &other.to_string())),
        }
        parts.len() <= MOST_PARTS
    })
}

fn part(name: &str, text: &str) -> Part {
    let korean = KNOWN.iter().find(|(known, _)| *known == name);
    let text = Text::new(text);
    Part {
        name: Text::new(korean.map_or(name, |(_, korean)| korean)),
        known: korean.is_some(),
        drawn: Drawn::Code,
        code: Vec::new(),
        starts: starts(text.as_str()),
        text,
    }
}
