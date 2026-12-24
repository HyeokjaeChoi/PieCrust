//! What a page says, in lines for a model. All of it is the page's own word.

use std::collections::VecDeque;
use std::fmt::Write as _;

use serde_json::Value;

/// The bytes of all lines about the elements of a page.
const PAGE: usize = 32 << 10;
/// The characters of a name or a value in one of them.
const NAME: usize = 200;
/// The characters of a line about something that went wrong.
const LINE: usize = 500;
/// Such lines that are kept, from the end.
const LINES: usize = 50;

/// What holds nothing that is worth a line.
const EMPTY: [&str; 5] = [
    "none",
    "generic",
    "InlineTextBox",
    "LineBreak",
    "RootWebArea",
];
/// What an element can be. The others are for programs.
const STATES: [&str; 6] = [
    "checked", "disabled", "expanded", "pressed", "selected", "invalid",
];

/// Things that happened since the last look. A page can make them up without end.
#[derive(Debug, Default)]
pub(super) struct Lines {
    kept: VecDeque<String>,
    left_out: usize,
}

impl Lines {
    pub(super) fn add(&mut self, line: &str) {
        if self
            .kept
            .back()
            .is_some_and(|last| *last == cut(line, LINE))
        {
            return;
        }
        self.kept.push_back(cut(line, LINE));
        if self.kept.len() > LINES {
            self.kept.pop_front();
            self.left_out += 1;
        }
    }

    /// Writes them below a heading and forgets them.
    pub(super) fn take(&mut self, heading: &str, text: &mut String) {
        if self.kept.is_empty() {
            return;
        }
        text.push_str(heading);
        if self.left_out > 0 {
            let _written = write!(text, " ({} earlier ones are left out)", self.left_out);
        }
        text.push('\n');
        for line in std::mem::take(self).kept {
            let _written = writeln!(text, "- {line}");
        }
    }
}

/// One line, without what a terminal or a reader of lines would take for more, and not longer
/// than this many characters.
pub(super) fn cut(text: &str, most: usize) -> String {
    let line = text.chars().map(|c| if c.is_control() { ' ' } else { c });
    let mut line: String = line.take(most + 1).collect();
    if line.chars().count() > most {
        line.pop();
        line.push('…');
    }
    line
}

/// The elements of a page in the order in which a screen reader meets them, one in each line:
/// what it is, its name, its value and its states. `tree` is what Chrome says of its
/// accessibility. The value of a field for passwords is dots in there.
pub(super) fn elements(tree: &Value) -> String {
    let mut text = String::new();
    let mut last = String::new();
    let nodes = tree.get("nodes").and_then(Value::as_array);
    for node in nodes.into_iter().flatten() {
        let (name, line) = element(node, &last);
        last = name;
        if text.len() + line.len() > PAGE {
            text.push_str("(The rest is left out: the page is too long.)\n");
            break;
        }
        text.push_str(&line);
    }
    text
}

/// The name of an element and its line, which is empty if there is nothing to say. The text in a
/// button or a heading comes right after it with the same name, and once is enough.
fn element(node: &Value, last: &str) -> (String, String) {
    let of = |name: &str| node.get(name).and_then(|value| value.get("value"));
    let role = of("role").and_then(Value::as_str).unwrap_or_default();
    let name = of("name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    let value = of("value").map(|value| match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    });
    let value = value.filter(|value| !value.is_empty());
    let ignored = node.get("ignored").and_then(Value::as_bool) == Some(true);
    let says_nothing = role == "StaticText" && (name.is_empty() || name == last);
    if ignored || role.is_empty() || EMPTY.contains(&role) || says_nothing {
        return (last.to_owned(), String::new());
    }
    let mut line = match role {
        "StaticText" => "text".to_owned(),
        role => cut(role, NAME),
    };
    if !name.is_empty() {
        let _written = write!(line, " {:?}", cut(name, NAME));
    }
    if let Some(value) = value {
        let _written = write!(line, " value {:?}", cut(&value, NAME));
    }
    let states = node.get("properties").and_then(Value::as_array);
    for state in states.into_iter().flatten() {
        let name = state
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let value = state.pointer("/value/value");
        let word = match value {
            Some(Value::Bool(yes)) => yes.to_string(),
            Some(Value::String(word)) => cut(word, NAME),
            _ => continue,
        };
        if !STATES.contains(&name) || (word == "false" && name != "checked") {
            continue;
        }
        let _written = match word.as_str() {
            "true" => write!(line, " {name}"),
            _ => write!(line, " {name}={word}"),
        };
    }
    line.push('\n');
    (name.to_owned(), line)
}
