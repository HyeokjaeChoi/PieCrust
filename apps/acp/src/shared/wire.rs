//! JSON-RPC 2.0, one message in each line. Nothing else ever goes to stdout.

use std::io::{self, BufRead, Read, Write};

use piecrust_core::quoted;
use serde_json::{Map, Value, json};

use crate::shared::fetch::harmless;
use crate::shared::marks::code;

/// Before each line of PieCrust's own, wherever the editor shows it. What comes from inside the
/// sandbox stands behind it in quotes and in code, on one line.
pub(crate) const OURS: &str = "◈ PieCrust: ";
/// Its sign, which text from inside does not get: see [`theirs`]. That helps to tell the lines apart
/// and proves nothing: other characters look much like it.
pub(crate) const SIGN: &str = "◈";

/// Text that is not PieCrust's own.
pub(crate) fn theirs(text: &str) -> String {
    text.replace(SIGN, "◇")
}

/// Bytes of one message. The files of a prompt fit, in base64 and with room for the rest.
pub(crate) const MAX_LINE: usize = 16 << 20;
/// Characters of the editor's own that an error repeats.
const REPEATED: usize = 80;

/// Why a request is refused, with the code of the protocol.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Fault {
    pub(crate) code: i64,
    pub(crate) message: String,
    data: Value,
}

impl Fault {
    fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: Value::Null,
        }
    }

    pub(crate) fn not_json() -> Self {
        Self::new(-32700, "JSON이 아닌 줄입니다")
    }

    pub(crate) fn too_long() -> Self {
        let most = MAX_LINE >> 20;
        Self::new(
            -32700,
            format!("한 줄은 {most}MiB까지입니다. 그 줄은 버렸습니다"),
        )
    }

    pub(crate) fn not_a_request(why: &str) -> Self {
        Self::new(-32600, why)
    }

    pub(crate) fn unknown_method(method: &str) -> Self {
        Self::new(
            -32601,
            format!("지원하지 않는 요청입니다: {}", repeated(method)),
        )
    }

    pub(crate) fn wrong(why: impl Into<String>) -> Self {
        Self::new(-32602, why)
    }

    pub(crate) fn failed(why: impl Into<String>) -> Self {
        Self::new(-32603, why)
    }

    pub(crate) fn no_session(id: &str) -> Self {
        let message = format!("열려 있지 않거나 없는 세션입니다: {}", repeated(id));
        let data = json!({ "sessionId": id });
        Self {
            data,
            ..Self::new(-32002, message)
        }
    }
}

/// Words of the editor, on one line and short.
pub(crate) fn repeated(words: &str) -> String {
    let short: String = words.chars().take(REPEATED).collect();
    code(&quoted(&short))
}

/// What one line of the editor is.
#[derive(Debug, PartialEq)]
pub(crate) enum Said {
    /// With its id.
    Request(Value, String, Map<String, Value>),
    Notification(String, Map<String, Value>),
    /// We ask the editor nothing, so nothing waits for one. It changes nothing, whatever it says.
    Response,
}

/// The error goes back with the id, if there is one.
pub(crate) fn read(line: &[u8]) -> Result<Said, (Value, Fault)> {
    let refused = |why| (Value::Null, Fault::not_a_request(why));
    let said = serde_json::from_slice(line).map_err(|_| (Value::Null, Fault::not_json()))?;
    let Value::Object(mut said) = said else {
        return Err(refused("요청 하나가 한 줄의 JSON object여야 합니다"));
    };
    let id = said.remove("id");
    let known = |id: &Value| id.is_string() || id.is_number() || id.is_null();
    if id.as_ref().is_some_and(|id| !known(id)) {
        return Err(refused("id가 글이나 숫자가 아닙니다"));
    }
    let to = id.clone().unwrap_or_default();
    if said.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Err((to, Fault::not_a_request("jsonrpc가 \"2.0\"이 아닙니다")));
    }
    let method = match said.remove("method") {
        Some(Value::String(method)) => method,
        None if said.contains_key("result") || said.contains_key("error") => {
            return Ok(Said::Response);
        }
        _ => return Err((to, Fault::not_a_request("method가 없습니다"))),
    };
    let params = match said.remove("params") {
        Some(Value::Object(params)) => params,
        None | Some(Value::Null) => Map::new(),
        Some(_) => return Err((to, Fault::wrong("params가 object가 아닙니다"))),
    };
    Ok(match id {
        Some(id) => Said::Request(id, method, params),
        None => Said::Notification(method, params),
    })
}

/// The next whole line, without its end. `Ok(None)` for one that was too long and is gone, and an
/// error at the end: a line that the editor did not finish is no message.
pub(crate) fn line(from: &mut impl BufRead) -> io::Result<Option<Vec<u8>>> {
    let mut line = Vec::new();
    let mut whole = true;
    loop {
        let room = MAX_LINE as u64 + 1;
        from.by_ref().take(room).read_until(b'\n', &mut line)?;
        if line.pop_if(|last| *last == b'\n').is_some() {
            return Ok(whole.then_some(line));
        }
        if line.len() <= MAX_LINE {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        whole = false;
        line.clear();
    }
}

/// Where the editor reads.
pub(crate) struct Out<W> {
    to: W,
    /// The editor has gone.
    pub(crate) closed: bool,
}

impl<W: Write> Out<W> {
    pub(crate) fn new(to: W) -> Self {
        Self { to, closed: false }
    }

    #[cfg(test)]
    pub(crate) fn into_inner(self) -> W {
        self.to
    }

    pub(crate) fn answer(&mut self, id: &Value, result: Result<Value, Fault>) {
        self.message(match result {
            Ok(result) => json!({ "id": id, "result": result }),
            Err(Fault {
                code,
                message,
                data,
            }) => {
                let mut error =
                    json!({ "code": code, "message": harmless(&format!("{OURS}{}", theirs(&message))) });
                if !data.is_null() {
                    put(&mut error, "data", data);
                }
                json!({ "id": id, "error": error })
            }
        });
    }

    pub(crate) fn update(&mut self, session: &str, update: Value) {
        let params = json!({ "sessionId": session, "update": update });
        self.message(json!({ "method": "session/update", "params": params }));
    }

    fn message(&mut self, mut message: Value) {
        put(&mut message, "jsonrpc", "2.0".into());
        // JSON has a line break only between its parts, and none is written there.
        let written = writeln!(self.to, "{message}").and_then(|()| self.to.flush());
        self.closed |= written.is_err();
    }
}

/// Sets this in an object. Of anything else it makes nothing.
pub(crate) fn put(object: &mut Value, name: &str, value: Value) {
    if let Value::Object(object) = object {
        object.insert(name.to_owned(), value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cp28_broken_line_is_taken_for_a_request_or_ends_the_connection() {
        let code = |line: &str| read(line.as_bytes()).map_err(|(id, fault)| (id, fault.code));
        for (line, id, fault) in [
            ("", json!(null), -32700),
            ("{", json!(null), -32700),
            ("{\"jsonrpc\":\"2.0\"", json!(null), -32700),
            ("[]", json!(null), -32600),
            ("7", json!(null), -32600),
            (
                r#"[{"jsonrpc":"2.0","id":1,"method":"x"}]"#,
                json!(null),
                -32600,
            ),
            (
                r#"{"jsonrpc":"2.0","id":{},"method":"x"}"#,
                json!(null),
                -32600,
            ),
            (r#"{"jsonrpc":"1.0","id":1,"method":"x"}"#, json!(1), -32600),
            (r#"{"id":"a","method":"x"}"#, json!("a"), -32600),
            (r#"{"jsonrpc":"2.0","id":1}"#, json!(1), -32600),
            (r#"{"jsonrpc":"2.0","id":1,"method":7}"#, json!(1), -32600),
            (
                r#"{"jsonrpc":"2.0","id":1,"method":"x","params":[1]}"#,
                json!(1),
                -32602,
            ),
        ] {
            assert_eq!(code(line), Err((id, fault)), "{line}");
        }
        assert!(read(b"\xff{}").is_err());
        let deep = "[".repeat(1 << 20);
        assert_eq!(code(&deep), Err((json!(null), -32700)));
        let request = Said::Request(json!(1), "x".to_owned(), Map::new());
        assert_eq!(
            code(r#"{"jsonrpc":"2.0","id":1,"method":"x"}"#),
            Ok(request)
        );
        let notification = Said::Notification("x".to_owned(), Map::new());
        assert_eq!(code(r#"{"jsonrpc":"2.0","method":"x"}"#), Ok(notification));
        // Whatever it allows.
        let allowed = r#"{"jsonrpc":"2.0","id":1,"result":{"outcome":{"outcome":"selected"}}}"#;
        assert_eq!(code(allowed), Ok(Said::Response));
    }

    #[test]
    fn cp28_line_without_an_end_fills_the_memory_or_hides_the_next_one() {
        let long = [vec![b'x'; 2 * MAX_LINE + 9], b"\nnext\n".to_vec()].concat();
        let mut from = io::Cursor::new(long);
        assert_eq!(line(&mut from).unwrap(), None);
        assert_eq!(line(&mut from).unwrap(), Some(b"next".to_vec()));
        assert!(line(&mut from).is_err());
        let longest = [vec![b'x'; MAX_LINE], b"\n".to_vec()].concat();
        let read = line(&mut io::Cursor::new(longest)).unwrap();
        assert_eq!(read.map(|line| line.len()), Some(MAX_LINE));
        // One that was cut off, by an editor that died.
        assert!(line(&mut io::Cursor::new(b"{}")).is_err());
    }

    #[test]
    fn cp28_message_takes_more_than_one_line() {
        let mut out = Out::new(Vec::new());
        out.update("s", json!({ "text": "a\nb\r\n\u{2028}" }));
        out.answer(&json!(1), Err(Fault::no_session("a\nPieCrust: b")));
        out.answer(&json!(2), Err(Fault::failed(format!("{SIGN} <img src=x>"))));
        let written = String::from_utf8(out.into_inner()).unwrap();
        let lines: Vec<Value> = written
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let [update, refused, failed] = &lines[..] else {
            panic!("{written}");
        };
        assert_eq!(update["params"]["update"]["text"], "a\nb\r\n\u{2028}");
        assert_eq!(refused["error"]["data"]["sessionId"], "a\nPieCrust: b");
        let message = refused["error"]["message"].as_str().unwrap();
        assert!(
            message.starts_with(OURS) && !message.contains('\n'),
            "{message}"
        );
        assert_eq!(failed["error"]["message"], r"◈ PieCrust: ◇ <\img src=x>");
    }
}
