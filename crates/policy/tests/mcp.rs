//! CP-01, 02, 03 and 20: what a call of a remote MCP tool is, what goes to the server, and what
//! comes back from it.

use piecrust_policy::display::DisplayText;
use piecrust_policy::mcp::message::{
    Called, Events, Inside, MAX_REQUEST, Revision, called, chosen, initialize, initialized, inside,
    page, reason, refusal, speaks_new,
};
use piecrust_policy::mcp::{
    AllowedCall, Decision, McpCall, Name, Refusal, Remote, Tools, decide, parse,
};
use proptest::prelude::{Strategy, any};
use proptest::{prop_assert, prop_assert_eq, prop_oneof, proptest};
use serde_json::{Value, json};

#[expect(clippy::unwrap_used, reason = "a broken fixture fails the test")]
fn remote() -> (Name, Remote) {
    let text = "[servers.linear]\nurl = 'https://mcp.example.com/mcp'\n\
                allow = ['get_issue', 'gone']";
    let servers = parse(text).unwrap();
    let (name, remote) = servers.remote().next().unwrap();
    (name.clone(), remote.clone())
}

fn schema() -> Value {
    json!({ "type": "object" })
}

fn tool(name: &str) -> Value {
    json!({ "name": name, "inputSchema": schema() })
}

fn listed(tools: &[Value]) -> Tools {
    let mut read = Tools::default();
    let answer = json!({ "jsonrpc": "2.0", "id": 1, "result": { "tools": tools } });
    assert_eq!(page(&answer.to_string(), 1, &mut read), Some(Ok(None)));
    read
}

#[expect(clippy::panic, reason = "a broken fixture fails the test")]
fn decided(params: &str) -> Result<Decision, Refusal> {
    let body = format!(r#"{{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{params}}}"#);
    let Ok(Inside::Call(_, params)) = inside(&body) else {
        panic!("no call: {body}");
    };
    let (name, remote) = remote();
    let tools = listed(&[tool("get_issue"), tool("create_issue"), tool("get-issue2")]);
    decide(&name, &remote, &tools, params)
}

#[expect(clippy::panic, reason = "a broken fixture fails the test")]
fn asked(arguments: &str) -> McpCall {
    let params = format!(r#"{{"name":"create_issue","arguments":{arguments}}}"#);
    match decided(&params) {
        Ok(Decision::Ask(call)) => call,
        other => panic!("not asked: {other:?}"),
    }
}

#[expect(clippy::panic, reason = "a broken fixture fails the test")]
fn allowed(params: &str) -> AllowedCall {
    match decided(params) {
        Ok(Decision::Allowed(call)) => call,
        other => panic!("asked: {other:?}"),
    }
}

/// The error code of a request that is not passed on.
#[expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "anything else fails the test"
)]
fn code(body: &str) -> (Value, i64) {
    let Err(answer) = inside(body) else {
        panic!("taken: {body}");
    };
    let answer: Value = serde_json::from_str(&answer).unwrap();
    let code = answer.pointer("/error/code").and_then(Value::as_i64);
    (answer.get("id").unwrap().clone(), code.unwrap())
}

#[test]
fn cp01_mcp_call_reads_two_ways() {
    let none = Value::Null;
    for (body, expected) in [
        // A name that comes twice, at every depth.
        (r#"{"id":1,"method":"ping","method":"tools/call"}"#, -32700),
        (
            r#"{"id":1,"method":"tools/call","params":{"name":"a","name":"b"}}"#,
            -32700,
        ),
        (
            r#"{"id":1,"method":"tools/call","params":{"name":"a","arguments":{"x":[{"y":1,"\u0079":2}]}}}"#,
            -32700,
        ),
        // A batch.
        (r#"[{"id":1,"method":"ping"}]"#, -32600),
        (r#"{"id":1,"method":"ping"} {}"#, -32700),
        (r#""ping""#, -32600),
        (r#"{"id":1}"#, -32600),
        (r#"{"id":1,"method":["ping"]}"#, -32600),
        (r#"{"id":null,"method":"ping"}"#, -32600),
        (r#"{"id":{},"method":"ping"}"#, -32600),
    ] {
        assert_eq!(code(body), (none.clone(), expected), "{body}");
    }
    let deep = |levels: usize| {
        let nested = "[".repeat(levels) + &"]".repeat(levels);
        format!(r#"{{"id":1,"method":"tools/call","params":{{"a":{nested}}}}}"#)
    };
    assert!(inside(&deep(126)).is_ok());
    assert_eq!(code(&deep(127)), (none.clone(), -32700));

    let long = |length: usize| {
        let start = r#"{"id":1,"method":"ping","params":""#;
        format!("{start}{}\"}}", "a".repeat(length - start.len() - 2))
    };
    assert!(inside(&long(MAX_REQUEST)).is_ok());
    assert_eq!(code(&long(MAX_REQUEST + 1)), (none.clone(), -32600));
    let id = |length: usize| format!(r#"{{"id":"{}","method":"ping"}}"#, "a".repeat(length - 2));
    assert!(inside(&id(128)).is_ok());
    assert_eq!(code(&id(129)), (none, -32600));

    // Neither the order of the names nor the way a number is written is the reader's to change.
    let arguments =
        r#"{ "b" : 1.0, "a" : [ 1E400, -0, 12345678901234567890 ], "c": {"z":null,"a":true} }"#;
    let written = r#"{"b":1.0,"a":[1E400,-0,12345678901234567890],"c":{"z":null,"a":true}}"#;
    assert_eq!(asked(arguments).arguments(), written);
}

#[test]
fn cp01_mcp_argument_hides_a_character() {
    for (text, shown) in [
        ("a\u{200b}b", r"a\u200bb"),
        ("a\u{202e}b", r"a\u202eb"),
        ("a\u{3164}b", r"a\u3164b"),
        ("a\u{a0}b", r"a\u00a0b"),
        ("\u{1b}[2J", r"\u001b[2J"),
        ("a\r\n\tb", r"a\u000d\n\tb"),
        ("a\u{2028}b", r"a\u2028b"),
        ("\u{feff}", r"\ufeff"),
        ("\u{e0041}", r"\udb40\udc41"),
        // A family, and the sign that asks for a picture.
        ("👩\u{200d}👧", r"👩\u200d👧"),
        ("❤\u{fe0f}", r"❤\ufe0f"),
        // A mark on nothing, and one behind an escape.
        ("\u{301}a", r"\u0301a"),
        ("a\n\u{301}", r"a\n\u0301"),
        ("a\"\u{301}", r#"a\"\u0301"#),
        // The fifth mark on one character.
        (
            "a\u{301}\u{301}\u{301}\u{301}\u{301}b\u{301}",
            "a\u{301}\u{301}\u{301}\u{301}\\u0301b\u{301}",
        ),
        ("\"\\/", r#"\"\\/"#),
        ("한글 é 日本", "한글 é 日本"),
    ] {
        let arguments = json!({ "text": text, text: 1 }).to_string();
        let call = asked(&arguments);
        let read: Value = serde_json::from_str(call.arguments()).expect("JSON");
        assert_eq!(read, json!({ "text": text, text: 1 }), "{shown}");
        assert!(
            call.arguments().contains(&format!("\"text\":\"{shown}\"")),
            "{call:?}"
        );
        assert!(
            call.arguments().contains(&format!("\"{shown}\":1")),
            "{call:?}"
        );
        assert!(DisplayText::verbatim(call.arguments()).is_some(), "{shown}");
    }
}

#[test]
fn cp02_tool_with_a_similar_name_is_allowed() {
    let call = |name: &str| decided(&json!({ "name": name }).to_string());
    assert!(matches!(call("get_issue"), Ok(Decision::Allowed(_))));
    assert!(matches!(call("create_issue"), Ok(Decision::Ask(_))));
    assert!(matches!(call("get-issue2"), Ok(Decision::Ask(_))));
    for name in [
        "Get_issue",
        "GET_ISSUE",
        " get_issue",
        "get_issue ",
        "get_issue\u{200b}",
        "get-issue",
        "get.issue",
        "get_issu",
        "get_issue2",
        "gеt_issue",
        "*",
        "",
        // In `allow`, and not a tool of this server.
        "gone",
    ] {
        assert_eq!(call(name), Err(Refusal::NotListed), "{name}");
    }
    for params in [
        "null",
        "[]",
        "{}",
        r#"{"name":1}"#,
        r#"{"Name":"get_issue"}"#,
    ] {
        assert_eq!(decided(params), Err(Refusal::NoName), "{params}");
    }
    for arguments in ["null", "[]", "\"{}\"", "1"] {
        let params = format!(r#"{{"name":"get_issue","arguments":{arguments}}}"#);
        assert_eq!(decided(&params), Err(Refusal::Arguments), "{params}");
    }
    let refusals = [Refusal::NoName, Refusal::NotListed, Refusal::Arguments];
    assert!(
        refusals
            .iter()
            .all(|refusal| refusal.to_string().len() > 10)
    );
}

/// The whole of what goes out, in both revisions. Each is written down here, so nothing can be
/// added to it unseen.
#[test]
fn cp20_something_else_is_in_a_message_to_the_server() {
    let version = env!("CARGO_PKG_VERSION");
    let meta = json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientInfo": { "name": "PieCrust", "version": version },
        "io.modelcontextprotocol/clientCapabilities": {},
    });
    let noise = r#"{"name":"get_issue","arguments":{"id":"A-1"},"_meta":{"progressToken":4,"io.modelcontextprotocol/clientInfo":{"name":"secret"}},"task":{},"inputResponses":{}}"#;
    let call = allowed(noise);
    let old = Revision::Old("2025-06-18");
    let read = |text: &str| serde_json::from_str::<Value>(text).expect("JSON");
    let message = |method: &str, params: Value| json!({ "jsonrpc": "2.0", "id": 5, "method": method, "params": params });
    let arguments = json!({ "id": "A-1" });
    for (request, method, name, params) in [
        (
            old.call(5, &call),
            "tools/call",
            Some("get_issue"),
            json!({ "name": "get_issue", "arguments": arguments }),
        ),
        (
            Revision::New.call(5, &call),
            "tools/call",
            Some("get_issue"),
            json!({ "name": "get_issue", "arguments": arguments, "_meta": meta }),
        ),
        (old.list_tools(5, None), "tools/list", None, json!({})),
        (
            old.list_tools(5, Some("a\"b")),
            "tools/list",
            None,
            json!({ "cursor": "a\"b" }),
        ),
        (
            Revision::New.list_tools(5, None),
            "tools/list",
            None,
            json!({ "_meta": meta }),
        ),
        (
            Revision::New.list_tools(5, Some("c")),
            "tools/list",
            None,
            json!({ "cursor": "c", "_meta": meta }),
        ),
        (
            initialize(5),
            "initialize",
            None,
            json!({
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": { "name": "PieCrust", "version": version },
            }),
        ),
    ] {
        assert_eq!(read(request.body()), message(method, params), "{method}");
        assert_eq!((request.method(), request.name()), (method, name));
    }
    let done = initialized();
    let expected = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
    assert_eq!(read(done.body()), expected);
    assert_eq!(
        (done.method(), done.name()),
        ("notifications/initialized", None)
    );
    assert_eq!(old.header(), "2025-06-18");
    assert_eq!(Revision::New.header(), "2026-07-28");
    // No arguments are an empty object.
    let bare = allowed(r#"{"name":"get_issue"}"#);
    let params = read(old.call(5, &bare).body());
    assert_eq!(params.pointer("/params/arguments"), Some(&json!({})));
}

#[test]
fn cp20_other_method_is_passed_on() {
    let method = |method: &str| format!(r#"{{"jsonrpc":"2.0","id":"x","method":"{method}"}}"#);
    for name in [
        "server/discover",
        "resources/read",
        "resources/list",
        "prompts/get",
        "completion/complete",
        "logging/setLevel",
        "subscriptions/listen",
        "tasks/get",
        "tools/Call",
        "notifications/cancelled",
        "",
    ] {
        assert_eq!(code(&method(name)), (json!("x"), -32601), "{name}");
    }
    assert!(matches!(inside(&method("ping")), Ok(Inside::Ping(_))));
    assert!(matches!(
        inside(&method("tools/list")),
        Ok(Inside::ListTools(_))
    ));
    let Ok(Inside::Ping(id)) = inside(&method("ping")) else {
        panic!("no ping");
    };
    assert_eq!(id.pong(), r#"{"jsonrpc":"2.0","id":"x","result":{}}"#);
    let failed: Value = serde_json::from_str(&id.failed("no \"token\"")).expect("JSON");
    let error = json!({ "code": -32603, "message": "no \"token\"" });
    assert_eq!(
        failed,
        json!({ "jsonrpc": "2.0", "id": "x", "error": error })
    );

    // Without an ID nobody waits. Of these only a cancelled call means something.
    let cancelled = |id: &str| {
        format!(r#"{{"method":"notifications/cancelled","params":{{"requestId":{id}}}}}"#)
    };
    let Ok(Inside::Cancelled(of)) = inside(&cancelled("\"x\"")) else {
        panic!("not cancelled");
    };
    assert_eq!(of, id);
    // A number and a text are two IDs.
    let Ok(Inside::Cancelled(of)) = inside(&cancelled("7")) else {
        panic!("not cancelled");
    };
    assert_ne!(of, id);
    for body in [
        cancelled("null"),
        r#"{"method":"notifications/cancelled"}"#.to_owned(),
        r#"{"method":"notifications/progress","params":{"requestId":7}}"#.to_owned(),
        r#"{"method":"tools/call","params":{"name":"get_issue"}}"#.to_owned(),
    ] {
        assert!(matches!(inside(&body), Ok(Inside::Notification)), "{body}");
    }
}

#[test]
fn cp20_answer_to_initialize_is_not_constant() {
    for (asked, expected) in [
        ("\"2025-03-26\"", "2025-03-26"),
        ("\"2025-06-18\"", "2025-06-18"),
        ("\"2025-11-25\"", "2025-11-25"),
        ("\"2024-11-05\"", "2025-11-25"),
        ("\"2026-07-28\"", "2025-11-25"),
        ("1", "2025-11-25"),
    ] {
        let body = format!(
            r#"{{"id":0,"method":"initialize","params":{{"protocolVersion":{asked},"capabilities":{{"roots":{{}}}}}}}}"#
        );
        let Ok(Inside::Initialize(id, revision)) = inside(&body) else {
            panic!("refused: {body}");
        };
        let answer: Value = serde_json::from_str(&id.initialized(revision)).expect("JSON");
        let info = json!({ "name": "PieCrust", "version": env!("CARGO_PKG_VERSION") });
        let result = json!({ "protocolVersion": expected, "capabilities": { "tools": {} }, "serverInfo": info });
        assert_eq!(
            answer,
            json!({ "jsonrpc": "2.0", "id": 0, "result": result })
        );
    }
}

fn result(value: &Value) -> String {
    json!({ "jsonrpc": "2.0", "id": 3, "result": value }).to_string()
}

#[expect(
    clippy::expect_used,
    clippy::panic,
    reason = "anything else fails the test"
)]
fn inner(answer: Option<Called>) -> (bool, Value) {
    let Some(answer) = answer else {
        panic!("not the answer");
    };
    let value = serde_json::from_str(&answer.result).expect("JSON");
    (answer.failed.is_some(), value)
}

#[test]
fn cp20_server_says_more_than_the_result() {
    // Fields that nobody asked for, and links.
    let answer = result(&json!({
        "content": [
            { "type": "text", "text": "a\u{200b}", "_meta": { "x": 1 }, "annotations": {} },
            { "type": "image", "data": "aGk=", "mimeType": "image/png", "more": 1 },
            { "type": "audio", "data": "aGk=", "mimeType": "audio/wav" },
            { "type": "resource_link", "uri": "https://a.example/x", "name": "x", "size": 3 },
            { "type": "resource", "resource": { "uri": "file:///a", "text": "body", "blob": 1 } },
            { "type": "resource", "resource": { "uri": "file:///b", "blob": "aGk=" } },
            { "type": "tool_use", "name": "bash" },
        ],
        "structuredContent": { "a": 1.50 },
        "_meta": { "io.modelcontextprotocol/serverInfo": {} },
        "ttlMs": 5,
        "resultType": "complete",
    }));
    let text = |text: &str| json!({ "type": "text", "text": text });
    let expected = json!({
        "content": [
            text("a\u{200b}"),
            { "type": "image", "data": "aGk=", "mimeType": "image/png" },
            { "type": "audio", "data": "aGk=", "mimeType": "audio/wav" },
            text("[link \"x\" https://a.example/x]"),
            text("[file:///a]\nbody"),
            text("[file:///b: PieCrust passes on no binary file]"),
            text("[PieCrust does not know this kind of content]"),
        ],
        "structuredContent": { "a": 1.5 },
        "isError": false,
    });
    assert_eq!(inner(called(&answer, 3)), (false, expected));
    let empty = json!({ "content": [], "isError": false });
    assert_eq!(inner(called(&result(&json!({})), 3)), (false, empty));

    let Ok(Inside::Ping(id)) = inside(r#"{"id":9,"method":"ping"}"#) else {
        panic!("no ping");
    };
    let whole = id.called(&refusal("no"));
    let refused = json!({ "content": [text("no")], "isError": true });
    let read: Value = serde_json::from_str(&whole).expect("JSON");
    assert_eq!(
        read,
        json!({ "jsonrpc": "2.0", "id": 9, "result": refused })
    );
}

#[test]
fn cp03_answer_that_says_nothing_counts_as_a_result() {
    for message in [
        // Of another request, or of the server's own.
        r#"{"jsonrpc":"2.0","id":4,"result":{"content":[]}}"#,
        r#"{"jsonrpc":"2.0","id":"3","result":{"content":[]}}"#,
        r#"{"jsonrpc":"2.0","id":3.0,"result":{"content":[]}}"#,
        r#"{"jsonrpc":"2.0","result":{"content":[]}}"#,
        r#"{"jsonrpc":"2.0","id":3,"method":"sampling/createMessage","params":{}}"#,
        r#"{"jsonrpc":"2.0","id":3,"method":"x","result":{"content":[]}}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/progress","params":{}}"#,
        // Both, neither, or of a kind that nobody knows.
        r#"{"jsonrpc":"2.0","id":3}"#,
        r#"{"jsonrpc":"2.0","id":3,"result":{},"error":{}}"#,
        r#"{"jsonrpc":"2.0","id":3,"result":[]}"#,
        r#"{"jsonrpc":"2.0","id":3,"error":"no"}"#,
        r#"{"jsonrpc":"2.0","id":3,"result":{"content":{}}}"#,
        r#"{"jsonrpc":"2.0","id":3,"result":{"content":["a"]}}"#,
        r#"{"jsonrpc":"2.0","id":3,"result":{"content":[{"type":"text"}]}}"#,
        r#"{"jsonrpc":"2.0","id":3,"result":{"content":[{"type":"image","data":"a"}]}}"#,
        r#"{"jsonrpc":"2.0","id":3,"result":{"content":[{"type":"image","data":"\"","mimeType":"image/png"}]}}"#,
        r#"{"jsonrpc":"2.0","id":3,"result":{"content":[{"type":"image","data":"","mimeType":"a\"b"}]}}"#,
        r#"{"jsonrpc":"2.0","id":3,"result":{"content":[{"type":"resource"}]}}"#,
        r#"{"jsonrpc":"2.0","id":3,"result":{"isError":"false"}}"#,
        r#"{"jsonrpc":"2.0","id":3,"result":{"structuredContent":1}}"#,
        r#"{"jsonrpc":"2.0","id":3,"result":{"resultType":"task"}}"#,
        r#"{"jsonrpc":"2.0","id":3,"result":{"resultType":1}}"#,
        // No JSON, or JSON that can be read in two ways.
        r#"{"jsonrpc":"2.0","id":3,"result":{"content":[]}"#,
        r#"{"jsonrpc":"2.0","id":3,"id":3,"result":{"content":[]}}"#,
        r#"[{"jsonrpc":"2.0","id":3,"result":{"content":[]}}]"#,
        "<html>",
        "",
    ] {
        assert_eq!(called(message, 3), None, "{message}");
    }
}

#[test]
fn cp03_server_refuses_and_it_counts_as_done() {
    let content = json!([
        { "type": "image", "data": "", "mimeType": "image/png" },
        { "type": "text", "text": "no\nright" },
        { "type": "text", "text": "second" },
    ]);
    let answer = called(&result(&json!({ "content": content, "isError": true })), 3);
    let failed = answer.clone().and_then(|answer| answer.failed);
    assert_eq!(failed.as_deref(), Some("no right"));
    assert_eq!(
        inner(answer).1,
        json!({ "content": content, "isError": true })
    );
    let silent = called(&result(&json!({ "isError": true })), 3);
    assert_eq!(silent.and_then(|answer| answer.failed).as_deref(), Some(""));

    let error = json!({ "jsonrpc": "2.0", "id": 3, "error": { "code": -32602, "message": "bad \u{202e}title", "data": "x" } });
    let answer = called(&error.to_string(), 3);
    let words = answer.clone().and_then(|answer| answer.failed);
    assert_eq!(words.as_deref(), Some("bad \u{fffd}title"));
    let (failed, value) = inner(answer);
    assert!(
        failed && value.to_string().contains("The server did not do it: bad"),
        "{value}"
    );

    let more = called(&result(&json!({ "resultType": "input_required" })), 3);
    let words = more.clone().and_then(|answer| answer.failed);
    assert_eq!(words.as_deref(), Some("서버가 입력을 더 요구합니다"));
    assert!(inner(more).1.to_string().contains("asks for more input"));
    assert_eq!(reason(&"가".repeat(301)).chars().count(), 300);
}

#[test]
fn cp20_revision_that_nobody_agreed_on_is_spoken() {
    let error =
        |code: i64| json!({ "id": 3, "error": { "code": code, "message": "m" } }).to_string();
    for code in [-32020, -32021, -32022] {
        assert!(speaks_new(&error(code), 3), "{code}");
        assert!(!speaks_new(&error(code), 4), "{code}");
    }
    for code in [-32019, -32023, -32000, -32600, -32601, 32020] {
        assert!(!speaks_new(&error(code), 3), "{code}");
    }
    assert!(!speaks_new(&result(&json!({ "code": -32020 })), 3));
    assert!(!speaks_new("", 3));

    let named = |revision: Value| {
        chosen(
            &result(&json!({ "a": "2025-11-25", "protocolVersion": revision })),
            3,
        )
    };
    for revision in ["2025-11-25", "2025-06-18", "2025-03-26"] {
        assert_eq!(named(json!(revision)), Some(Ok(Revision::Old(revision))));
    }
    for revision in [
        json!("2024-11-05"),
        json!("2026-07-28"),
        json!("2025-11-25\r\nX: y"),
        json!(1),
    ] {
        assert!(matches!(named(revision), Some(Err(why)) if !why.is_empty()));
    }
    assert_eq!(chosen(&error(-32000), 3), Some(Err("m".to_owned())));
    assert_eq!(chosen(&error(-32000), 4), None);
}

#[test]
fn cp20_tool_reaches_the_model_unlike_the_panel() {
    let mut tools = listed(&[
        json!({
            "name": "get_issue",
            "title": "x",
            "description": "one\u{200b}",
            "inputSchema": { "type": "object", "properties": { "id": { "type": "string" } } },
            "outputSchema": {},
            "annotations": { "readOnlyHint": true },
            "_meta": {},
        }),
        json!({ "name": "long", "description": format!("a{}", "가".repeat(2000)), "inputSchema": schema() }),
        json!({ "name": "exact", "description": "b".repeat(4097), "inputSchema": schema() }),
        // None of these.
        json!({ "name": "get-issue", "inputSchema": schema() }),
        json!({ "name": "get_issue", "inputSchema": schema() }),
        json!({ "name": "get issue", "inputSchema": schema() }),
        json!({ "name": 1, "inputSchema": schema() }),
        json!({ "inputSchema": schema() }),
        json!({ "name": "a" }),
        json!({ "name": "b", "inputSchema": [] }),
        json!({ "name": "c", "inputSchema": { "type": "string" } }),
        json!({ "name": "d", "inputSchema": { "title": "object" } }),
        json!({ "name": "e", "inputSchema": { "type": "object", "properties": { "x": { "x-mcp-header": "X" } } } }),
        json!({ "name": "f", "inputSchema": { "type": "object", "anyOf": [{ "x-mcp-header": "X" }] } }),
        json!("g"),
    ]);
    assert_eq!(tools.left_out(), 12);
    let shown: Vec<_> = tools
        .iter()
        .map(|tool| (tool.name.as_str(), tool.about.len()))
        .collect();
    // Never in the middle of a letter: 1 and 1365 times 3 bytes.
    assert_eq!(shown, [("get_issue", 6), ("long", 4096), ("exact", 4096)]);

    let Ok(Inside::ListTools(id)) = inside(r#"{"id":1,"method":"tools/list"}"#) else {
        panic!("no list");
    };
    let answer: Value = serde_json::from_str(&id.tools(&tools)).expect("JSON");
    let about: Vec<_> = tools.iter().map(|tool| json!(tool.about)).collect();
    let list = answer
        .pointer("/result/tools")
        .and_then(Value::as_array)
        .expect("a list");
    assert_eq!(list.len(), 3);
    for (tool, about) in list.iter().zip(about) {
        assert_eq!(tool.get("description"), Some(&about));
    }
    let first = json!({
        "name": "get_issue",
        "description": "one\u{fffd}",
        "inputSchema": { "type": "object", "properties": { "id": { "type": "string" } } },
    });
    assert_eq!(list.first(), Some(&first));

    // The names of `allow` that are nobody's.
    let (_, remote) = remote();
    let missing: Vec<_> = tools
        .missing(&remote.allow)
        .iter()
        .map(|name| name.as_str())
        .collect();
    assert_eq!(missing, ["gone"]);

    // The next page, and an end.
    let many: Vec<Value> = (0..70).map(|at| tool(&format!("t{at}"))).collect();
    let more = result(&json!({ "tools": many, "nextCursor": "c" }));
    assert_eq!(page(&more, 3, &mut tools), Some(Ok(Some("c".to_owned()))));
    assert_eq!((tools.iter().count(), tools.left_out()), (64, 12 + 9));
    let none = result(&json!({ "tools": {} }));
    assert!(matches!(page(&none, 3, &mut tools), Some(Err(why)) if !why.is_empty()));
    let error = json!({ "id": 3, "error": { "message": "no" } }).to_string();
    assert_eq!(page(&error, 3, &mut tools), Some(Err("no".to_owned())));
    assert_eq!(page(&error, 4, &mut tools), None);
}

#[test]
fn cp03_event_is_cut_or_joined_wrongly() {
    let stream = b": hello\r\nevent: message\r\nid: 5\r\ndata: {\"a\":\r\ndata:1}\r\n\r\n\
                   retry: 3\n\ndata: b\n\ndata\n\ndata: \xff\n\ndata: c\r\rdata: never\n";
    let expected = [" {\"a\":\n1}\n", " b\n", " c\n"];
    for size in 1..=stream.len() {
        let mut events = Events::default();
        let messages: Vec<String> = stream
            .chunks(size)
            .flat_map(|piece| events.read(piece))
            .collect();
        assert_eq!(messages, expected, "in pieces of {size}");
    }
}

/// Any JSON value.
fn any_json() -> impl Strategy<Value = Value> {
    let text = || prop_oneof![".{0,8}", "[\\PC\\u{200b}\\u{301}\\u{202e}\"\\\\\n\t]{0,8}"];
    let leaf = prop_oneof![
        any::<bool>().prop_map(Value::from),
        any::<i64>().prop_map(Value::from),
        text().prop_map(Value::from),
        proptest::prelude::Just(Value::Null),
    ];
    leaf.prop_recursive(4, 32, 5, move |inner| {
        prop_oneof![
            proptest::collection::vec(inner.clone(), 0..5).prop_map(Value::from),
            proptest::collection::btree_map(text(), inner, 0..5).prop_map(Value::from_iter),
        ]
    })
}

proptest! {
    /// What is shown, recorded and sent is one text, and it means what was asked for.
    #[test]
    fn cp01_mcp_call_is_not_what_was_shown(value in any_json()) {
        let arguments = json!({ "x": value });
        let call = asked(&arguments.to_string());
        let shown = DisplayText::verbatim(call.arguments());
        prop_assert_eq!(shown.as_ref().map(DisplayText::as_str), Some(call.arguments()));
        prop_assert!(!call.arguments().contains('\n'));
        let read: Value = serde_json::from_str(call.arguments()).expect("JSON");
        prop_assert_eq!(&read, &arguments);
        let [server, address, tool, text] = call.fields();
        let again = McpCall::from_fields([&server, &address, &tool, &text]);
        prop_assert_eq!(again, Some(call));
    }
}
