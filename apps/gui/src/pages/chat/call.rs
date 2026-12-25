//! What a tool call says it does, in words instead of JSON.

use std::rc::Rc;

use piecrust_core::Text;
use serde_json::{Map, Value};

use crate::shared::kit::starts;

/// More would take long to read for each frame that shows the line.
const MOST_FOR_A_LINE: usize = 64 << 10;
/// Arguments with more parts than this are shown as they came.
const MOST_PARTS: usize = 64;

/// The arguments of pi's own tools and of `browser_open`, the telling ones first. The first four name
/// a call.
const KNOWN: [(&str, &str); 7] = [
    ("command", "명령"),
    ("pattern", "찾는 글"),
    ("path", "경로"),
    ("url", "주소"),
    ("oldText", "바꾸기 전"),
    ("newText", "바꾼 뒤"),
    ("content", "내용"),
];
const NAMING: usize = 4;

/// One argument of an unfolded call.
pub(super) struct Part {
    /// In Korean if the argument is known. Otherwise the model chose it.
    pub(super) name: Text,
    pub(super) known: bool,
    pub(super) text: Text,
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
    let mut lines = text.lines().filter(|line| !line.trim().is_empty());
    let first = lines.next()?.trim();
    // Reading JSON brings back what an escape like `\u001b` stands for, so convert it again.
    Some(if lines.next().is_some() {
        Text::new(&format!("{first} …"))
    } else {
        Text::new(first)
    })
}

/// Every argument, or all of them as they came if they are not understood.
pub(super) fn parts(input: &Text) -> Rc<[Part]> {
    let parts = read(input).and_then(|arguments| {
        let mut parts = Vec::new();
        collect(&arguments, &mut parts).then_some(parts)
    });
    let whole = || vec![part("", input.as_str())];
    parts.unwrap_or_else(whole).into()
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
        starts: starts(text.as_str()),
        text,
    }
}
