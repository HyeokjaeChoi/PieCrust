//! The user's own agents: files with a role that the harness can give a task to (ADR 0024).
//!
//! The format is that of Claude Code: `key: value` between two lines of `---`, and below them what
//! the agent is told. Only a value on one line is read, and a list of tools. What cannot be read
//! right refuses the file, because an agent with half of its rules is another agent. A tool or a
//! key that is not known is left out and said: that only takes something away.
//!
//! ```
//! let file = "---\nname: reviewer\ndescription: Reviews a change\ntools: Read, Bash\n---\nBe strict.";
//! let agent = piecrust_policy::agent::read("file-name", file)?;
//! assert_eq!((agent.name.as_str(), agent.prompt.as_str()), ("reviewer", "Be strict."));
//! assert_eq!(agent.tools, ["read", "bash"]);
//! assert!(agent.changes());
//! # Ok::<(), String>(())
//! ```

use crate::makers::{self, Maker};

/// What an agent can have: the name for the harness, another name for it, and whether files can
/// be changed with it. Nothing else can be given, so no agent starts another one, asks the user,
/// or calls something outside the sandbox that waits for an approval of its own.
const TOOLS: [(&str, &str, bool); 8] = [
    ("read", "Read", false),
    ("ls", "LS", false),
    ("grep", "Grep", false),
    ("find", "Glob", false),
    ("bash", "Bash", true),
    ("edit", "Edit", true),
    ("write", "Write", true),
    ("web_search", "WebSearch", false),
];
/// What one has that does not say it. All of them only read.
const READING: [&str; 4] = ["read", "ls", "grep", "find"];

/// Characters of a name, and of what the calling model reads about an agent in every request.
const MOST_NAME: usize = 64;
const MOST_ABOUT: usize = 2_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Agent {
    pub name: String,
    /// When to call it.
    pub about: String,
    /// `None` is that of whoever calls it.
    pub model: Option<(&'static Maker, String)>,
    pub tools: Vec<&'static str>,
    pub prompt: String,
    /// What is in the file and has no effect, one sentence each for the user.
    pub without: Vec<String>,
}

impl Agent {
    /// Whether it has a tool that can change files. Such a one runs alone.
    pub fn changes(&self) -> bool {
        let changes = |(tool, _, changes): &(&str, &str, bool)| {
            *changes && self.tools.iter().any(|own| own == tool)
        };
        TOOLS.iter().any(changes)
    }
}

/// Reads a file with this name, without its ending. An error is a sentence for the user.
pub fn read(file: &str, text: &str) -> Result<Agent, String> {
    let (head, prompt) = parts(text).ok_or("머리말(`---` 사이)이 없습니다")?;
    let (mut name, mut about, mut model) = (None, None, None);
    let (mut tools, mut closed) = (None, None);
    let mut unknown = Vec::new();
    let mut lines = head.lines().peekable();
    while let Some(line) = lines.next() {
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        let (key, written) = line
            .split_once(':')
            .filter(|(key, _)| !key.starts_with([' ', '\t', '-']))
            .ok_or_else(|| format!("머리말의 이 줄을 읽을 수 없습니다: {line}"))?;
        let mut items = Vec::new();
        while let Some(more) = lines.next_if(|next| next.starts_with([' ', '\t', '-'])) {
            items.push(more.trim());
        }
        let place = match key.trim_end() {
            "name" => &mut name,
            "description" => &mut about,
            "model" => &mut model,
            "tools" => &mut tools,
            "disallowedTools" => &mut closed,
            other => {
                unknown.push(other.to_owned());
                continue;
            }
        };
        // YAML takes this for the start of a comment. What stands behind it must not be read, and
        // cutting it off may not be what the writer meant either.
        let commented = |part: &&str| {
            let part = part.strip_prefix('-').unwrap_or(part).trim();
            !part.starts_with(['"', '\''])
                && (part.starts_with('#') || part.contains(" #") || part.contains("\t#"))
        };
        if std::iter::once(&written.trim())
            .chain(&items)
            .any(commented)
        {
            return Err(format!(
                "{key}의 값에 따옴표 밖의 `#`이 있습니다. 주석은 따로 한 줄에 쓰고, 값의 일부면 \
                 값을 따옴표로 묶어 주세요"
            ));
        }
        let list = matches!(key.trim_end(), "tools" | "disallowedTools");
        let value = match (written.trim(), &items[..]) {
            (written, []) => value(written),
            ("", items) if list => items
                .iter()
                .map(|item| item.strip_prefix('-').and_then(|item| value(item.trim())))
                .collect::<Option<Vec<_>>>()
                .map(|items| items.join(",")),
            _ => None,
        };
        let value = value.ok_or_else(|| format!("{key}의 값은 한 줄로 적어 주세요"))?;
        if place.replace(value).is_some() {
            return Err(format!("{key}이(가) 두 번 있습니다"));
        }
    }

    let name = name.filter(|name| !name.is_empty());
    let name = name.unwrap_or_else(|| file.to_owned());
    let plain = |letter: char| letter.is_alphanumeric() || matches!(letter, '-' | '_');
    if name.is_empty()
        || name.chars().count() > MOST_NAME
        || !name.chars().all(plain)
        || crate::display::DisplayText::verbatim(&name).is_none()
    {
        return Err(format!(
            "이름은 글자, 숫자, `-`, `_`로 {MOST_NAME}자까지 적어 주세요"
        ));
    }
    let about = about.unwrap_or_default();
    if about.is_empty() {
        return Err("언제 부를지 적은 description이 없습니다".to_owned());
    }
    if about.chars().count() > MOST_ABOUT {
        return Err(format!("description이 {MOST_ABOUT}자보다 깁니다"));
    }
    if prompt.is_empty() {
        return Err("머리말 아래에 지시가 없습니다".to_owned());
    }
    let mut without = Vec::new();
    let mut tools = tools.map_or_else(
        || READING.to_vec(),
        |tools| {
            let (known, others) = known(&tools);
            if !others.is_empty() {
                without.push(format!("없는 도구는 빼고 줍니다: {}", others.join(", ")));
            }
            known
        },
    );
    // A rule for a part of a tool cannot be kept, so all of the tool goes.
    let closed = closed.unwrap_or_default();
    let whole = |item: &str| item.split('(').next().unwrap_or_default().to_owned();
    let closed: Vec<_> = closed.split(',').map(whole).collect();
    let (closed, others) = known(&closed.join(","));
    tools.retain(|tool| !closed.contains(tool));
    if !others.is_empty() {
        // One that is misspelt closes nothing, and the user has to know.
        without.push(format!(
            "disallowedTools의 이 이름은 모릅니다: {}",
            others.join(", ")
        ));
    }
    if !unknown.is_empty() {
        without.push(format!("쓰지 않는 항목이 있습니다: {}", unknown.join(", ")));
    }
    Ok(Agent {
        name,
        about,
        model: maker_and_model(&model.unwrap_or_default())?,
        tools,
        prompt: prompt.to_owned(),
        without,
    })
}

/// What stands between the two lines, and what comes after them.
fn parts(text: &str) -> Option<(&str, &str)> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = text.split_inclusive('\n');
    let first = lines.next().filter(|line| line.trim_end() == "---")?;
    let mut end = first.len();
    for line in lines {
        if line.trim_end() == "---" {
            let prompt = text.get(end + line.len()..)?;
            return Some((text.get(first.len()..end)?, prompt.trim()));
        }
        end += line.len();
    }
    None
}

/// A value on one line, without its quotes. `None` if it goes on below, or is written in another way.
fn value(written: &str) -> Option<String> {
    // `None` if it does not start with this quote, `Some(None)` if that is not closed.
    let inside = |quote: char| Some(written.strip_prefix(quote)?.strip_suffix(quote));
    if let Some(inside) = inside('\'') {
        // A quote that is not doubled ends the value before the end of the line.
        let inside = inside.filter(|inside| !inside.replace("''", "").contains('\''));
        return Some(inside?.replace("''", "'"));
    }
    if !written.starts_with('"') {
        let other = written.starts_with(['|', '>', '&', '*', '!', '{', '%', '@', '`']);
        return (!other).then(|| written.to_owned());
    }
    let mut letters = inside('"')??.chars();
    let mut value = String::new();
    while let Some(letter) = letters.next() {
        value.push(match letter {
            '\\' => match letters.next()? {
                'n' => '\n',
                't' => '\t',
                same @ ('"' | '\\' | '/') => same,
                _ => return None,
            },
            '"' => return None,
            letter => letter,
        });
    }
    Some(value)
}

/// The tools of a list, each once, and what in it is none.
fn known(list: &str) -> (Vec<&'static str>, Vec<String>) {
    let (mut known, mut others) = (Vec::new(), Vec::new());
    let list = list.trim().trim_start_matches('[').trim_end_matches(']');
    for name in list.split(',') {
        let name = name.trim().trim_matches(['"', '\'']);
        let is = |(tool, other, _): &&(&str, &str, bool)| {
            tool.eq_ignore_ascii_case(name) || other.eq_ignore_ascii_case(name)
        };
        match TOOLS.iter().find(is) {
            Some((tool, ..)) if known.contains(tool) => {}
            Some((tool, ..)) => known.push(*tool),
            None if name.is_empty() => {}
            None => others.push(name.to_owned()),
        }
    }
    (known, others)
}

fn maker_and_model(written: &str) -> Result<Option<(&'static Maker, String)>, String> {
    if matches!(written, "" | "inherit") {
        return Ok(None);
    }
    let (maker, id) = match written.split_once('/') {
        Some((maker, id)) => (makers::named(maker), id),
        None => (makers::of(written), written),
    };
    let maker = maker.filter(|maker| maker.model(id).is_some());
    maker.map(|maker| Some((maker, id.to_owned()))).ok_or_else(|| {
        format!("모델 {written}이(가) 목록에 없습니다. `claude-haiku-4-5`처럼 전체 이름으로 적어 주세요")
    })
}
