//! What the row of a tool call says in the conversation, for pi's own tools and PieCrust's.

use piecrust_core::Text;
use serde_json::Value;

/// More would take long to read for each frame that shows the line.
const MOST: usize = 64 << 10;

/// The row of a call of a tool that we know, in words.
#[derive(Debug, PartialEq, Eq)]
pub struct ToolRow {
    /// Our word for the tool. The row does not show its real name.
    pub verb: &'static str,
    /// What the call is about, as it says itself. One line, or nothing.
    pub about: Text,
    /// Whether `about` is code, a path or a pattern, and no sentence.
    pub code: bool,
    /// What we say after it. Often nothing.
    pub then: Text,
}

/// `None` for a tool that is not one of these by its whole name, which keeps that name: a tool of
/// a foreign server must not look like ours. `None` too for arguments that do not have its shape.
/// While they are `half` written, the row has only the verb.
pub fn tool_row(name: &str, input: &Text, half: bool) -> Option<ToolRow> {
    let verb = match name {
        "read" => "읽기",
        "ls" => "목록",
        "find" => "파일 찾기",
        "grep" => "찾기",
        "bash" => "실행",
        "edit" => "고치기",
        "write" => "쓰기",
        "make_image" => "이미지 만들기",
        "remember" => "기억 제안",
        "propose_parts" => "나누기 제안",
        "propose_pull_request" => "PR 제안",
        "todo" => "할 일",
        "ask_user" => "질문",
        "propose_plan" => "계획",
        "browser_open" => "페이지 열기",
        "browser_look" => "페이지 보기",
        "browser_act" => "페이지 조작",
        _ => return None,
    };
    let row = |about: &str, code, then: &str| ToolRow {
        verb,
        about: one_line(about),
        code,
        then: one_line(then),
    };
    let call = Some(input.as_str())
        .filter(|input| input.len() <= MOST)
        .and_then(|input| serde_json::from_str::<Value>(input).ok());
    let Some(call) = call.filter(Value::is_object) else {
        return half.then(|| row("", false, ""));
    };
    let string = |name: &str| call.get(name).and_then(Value::as_str);
    // Missing is fine, another kind of value is not.
    let optional = |name: &str| match call.get(name) {
        None | Some(Value::Null) => Some(""),
        Some(value) => value.as_str(),
    };
    Some(match name {
        "read" => {
            let from = match call.get("offset") {
                None | Some(Value::Null) => String::new(),
                Some(offset) => format!("{}행부터", offset.as_u64()?),
            };
            row(string("path")?, true, &from)
        }
        "ls" => row(optional("path")?, true, ""),
        "find" | "grep" => row(string("pattern")?, true, optional("path")?),
        "bash" => row(string("command")?, true, ""),
        "edit" => {
            let places = match call.get("edits") {
                Some(edits) => format!("{}곳", edits.as_array()?.len()),
                None => string("oldText").map(|_| String::new())?,
            };
            row(string("path")?, true, &places)
        }
        "write" | "make_image" => row(string("path")?, true, ""),
        "remember" => row(string("text")?, false, ""),
        "propose_parts" => {
            let parts = call.get("parts")?.as_array()?.iter();
            let titles: Option<Vec<&str>> = parts.map(|part| part.get("title")?.as_str()).collect();
            row(&titles?.join(", "), false, "")
        }
        "propose_pull_request" => row(string("title")?, false, ""),
        "ask_user" => row(string("question")?, false, ""),
        "propose_plan" => row(string("plan")?, false, ""),
        "browser_open" => row(string("url")?, true, ""),
        "browser_look" => call.get("picture")?.as_bool().map(|_| row("", false, ""))?,
        "browser_act" => {
            let given = |name: &str| call.get(name).filter(|value| !value.is_null());
            match (string("action")?, given("ref"), given("text")) {
                ("click", Some(element), None) if element.is_string() => row("", false, "누르기"),
                ("type", Some(element), Some(text)) if element.is_string() => {
                    row(text.as_str()?, true, "적기")
                }
                ("press", None, Some(key)) => row(key.as_str()?, true, "누르기"),
                ("scroll", None, Some(way)) => match way.as_str()? {
                    "down" => row("", false, "내리기"),
                    "up" => row("", false, "올리기"),
                    _ => return None,
                },
                _ => return None,
            }
        }
        _ => {
            let steps = call.get("steps")?.as_array()?;
            let mut done = 0;
            for step in steps {
                step.get("text")?.as_str()?;
                done += usize::from(step.get("state")?.as_str()? == "done");
            }
            row("", false, &format!("{}개 중 {done}개 완료", steps.len()))
        }
    })
}

/// The first line that says something, with `…` if more follows.
pub fn one_line(text: &str) -> Text {
    let mut lines = text.lines().filter(|line| !line.trim().is_empty());
    let first = lines.next().unwrap_or_default().trim();
    // Reading JSON brings back what an escape like `\u001b` stands for, so convert it again.
    if lines.next().is_some() {
        Text::new(&format!("{first} …"))
    } else {
        Text::new(first)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The words of a row, with a `|` where the code font ends.
    fn row(name: &str, input: &str, half: bool) -> Option<String> {
        let row = tool_row(name, &Text::new(input), half)?;
        let (about, then) = (row.about.as_str(), row.then.as_str());
        let end = if row.code { "|" } else { "" };
        Some(format!("{}: {about}{end} {then}", row.verb))
    }

    #[test]
    fn cp12_row_of_a_tool_says_something_else_than_its_call() {
        for (name, input, said) in [
            (
                "read",
                r#"{"path":"a.rs","offset":40}"#,
                "읽기: a.rs| 40행부터",
            ),
            ("read", r#"{"path":"a.rs"}"#, "읽기: a.rs| "),
            ("ls", "{}", "목록: | "),
            (
                "find",
                r#"{"pattern":"*.rs","path":"src"}"#,
                "파일 찾기: *.rs| src",
            ),
            (
                "grep",
                r#"{"pattern":"split\\(","path":"src"}"#,
                "찾기: split\\(| src",
            ),
            (
                "bash",
                r#"{"command":"cargo test\ncargo clippy"}"#,
                "실행: cargo test …| ",
            ),
            (
                "edit",
                r#"{"path":"a.rs","edits":[{},{}]}"#,
                "고치기: a.rs| 2곳",
            ),
            (
                "edit",
                r#"{"path":"a.rs","oldText":"a","newText":"b"}"#,
                "고치기: a.rs| ",
            ),
            ("write", r#"{"path":"a.rs","content":"a"}"#, "쓰기: a.rs| "),
            (
                "make_image",
                r#"{"path":"art/fox","prompt":"a fox","shape":"square"}"#,
                "이미지 만들기: art/fox| ",
            ),
            (
                "remember",
                r#"{"text":"첫 줄\n둘째 줄"}"#,
                "기억 제안: 첫 줄 … ",
            ),
            (
                "propose_parts",
                r#"{"parts":[{"title":"가","text":"a"},{"title":"나","text":"b"}]}"#,
                "나누기 제안: 가, 나 ",
            ),
            (
                "propose_pull_request",
                r#"{"title":"파서 고치기","body":"b"}"#,
                "PR 제안: 파서 고치기 ",
            ),
            (
                "todo",
                r#"{"steps":[{"text":"a","state":"done"},{"text":"b","state":"open"}]}"#,
                "할 일:  2개 중 1개 완료",
            ),
            (
                "ask_user",
                r#"{"question":"어느 쪽?","choices":["a"]}"#,
                "질문: 어느 쪽? ",
            ),
            (
                "propose_plan",
                r#"{"plan":"1. 고친다"}"#,
                "계획: 1. 고친다 ",
            ),
            (
                "browser_open",
                r#"{"url":"localhost:5173/"}"#,
                "페이지 열기: localhost:5173/| ",
            ),
            ("browser_look", r#"{"picture":true}"#, "페이지 보기:  "),
            (
                "browser_act",
                r#"{"action":"click","ref":"e12"}"#,
                "페이지 조작:  누르기",
            ),
            (
                "browser_act",
                r#"{"action":"type","ref":"e12","text":"김\n"}"#,
                "페이지 조작: 김| 적기",
            ),
            (
                "browser_act",
                r#"{"action":"press","text":"Enter"}"#,
                "페이지 조작: Enter| 누르기",
            ),
            (
                "browser_act",
                r#"{"action":"scroll","text":"down"}"#,
                "페이지 조작:  내리기",
            ),
            (
                "browser_act",
                r#"{"action":"scroll","text":"up"}"#,
                "페이지 조작:  올리기",
            ),
            // What a model wrote as an escape is not brought back raw.
            ("bash", r#"{"command":"\u001b"}"#, "실행: ␛| "),
        ] {
            assert_eq!(
                row(name, input, false).as_deref(),
                Some(said),
                "{name} {input}"
            );
        }
        // Arguments of another shape are shown as they came.
        for (name, input) in [
            ("read", r#"{"file":"a.rs"}"#),
            ("read", r#"{"path":"a.rs","offset":"40"}"#),
            ("edit", r#"{"path":"a.rs"}"#),
            ("todo", r#"{"steps":[{"text":"a"}]}"#),
            ("bash", "[]"),
            ("browser_open", r#"{"path":"a"}"#),
            ("browser_look", "{}"),
            ("browser_act", r#"{"action":"click"}"#),
            ("browser_act", r#"{"action":"click","ref":"e1","text":"a"}"#),
            ("browser_act", r#"{"action":"type","ref":"e1"}"#),
            (
                "browser_act",
                r#"{"action":"press","ref":"e1","text":"Tab"}"#,
            ),
            ("browser_act", r#"{"action":"scroll","text":"left"}"#),
            ("browser_act", r#"{"action":"wait"}"#),
            ("bash", r#"{"command":"cargo be"#),
        ] {
            assert_eq!(row(name, input, false), None, "{name} {input}");
        }
        // While they are written, the word does not change under the reader.
        let half = row("bash", r#"{"command":"cargo be"#, true);
        assert_eq!(half.as_deref(), Some("실행:  "));
    }

    #[test]
    fn cp11_foreign_tool_looks_like_one_of_ours() {
        let input = r#"{"command":"a","path":"a","text":"a","pattern":"a"}"#;
        for name in [
            "mcp__files__bash",
            "bash_remote",
            "Bash",
            "bash ",
            "read_file",
            "server.read",
            "remember\u{200b}",
            "mcp__notes__remember",
            "mcp__web__browser_open",
            "mcp__web__browser_act",
        ] {
            assert_eq!(row(name, input, false), None, "{name:?}");
            assert_eq!(row(name, "{", true), None, "{name:?}");
        }
    }
}
