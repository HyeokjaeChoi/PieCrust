//! What a request must be before its body is read, and what a body must not hold.

use std::collections::BTreeSet;

use piecrust_policy::llm::{Refusal, Request, TARGET, Upstream};

use crate::{HEADERS, check, field, kind, refused, type_};

const BODY: &[u8] = br#"{"model":"claude-opus-5-5","messages":[],"max_tokens":1,"stream":true}"#;

fn with_headers(headers: &[(&str, &[u8])]) -> Result<Upstream, Refusal> {
    check(&Request {
        method: "POST",
        target: TARGET,
        headers,
        body: BODY,
    })
}

fn with_betas(lines: &[&[u8]]) -> Result<BTreeSet<&'static str>, Refusal> {
    let mut headers = HEADERS.to_vec();
    headers.extend(lines.iter().map(|line| ("anthropic-beta", *line)));
    with_headers(&headers).map(|upstream| upstream.betas)
}

#[test]
fn cp06_other_method_is_forwarded() {
    for method in [
        "GET", "PUT", "DELETE", "PATCH", "HEAD", "OPTIONS", "CONNECT", "post", "Post", "POST ", "",
    ] {
        let request = Request {
            method,
            target: TARGET,
            headers: HEADERS,
            body: BODY,
        };
        assert_eq!(check(&request), Err(Refusal::Method), "{method}");
    }
}

#[test]
fn cp06_key_is_used_on_another_target() {
    for target in [
        "/v1/messages",
        "/v1/messages?",
        "/v1/messages?beta=false",
        "/v1/messages?beta=true&x=1",
        "/v1/messages?x=1&beta=true",
        "/v1/messages?beta=true&beta=true",
        "/v1/messages?beta=true#fragment",
        "/v1/messages?beta=true ",
        "/v1/messages?BETA=true",
        "/v1/messages/?beta=true",
        "/v1/messages/count_tokens?beta=true",
        "/v1/messages/batches?beta=true",
        "/v1/models?beta=true",
        "/v1/files?beta=true",
        "/v1/complete?beta=true",
        "/V1/messages?beta=true",
        "//v1/messages?beta=true",
        "/v1//messages?beta=true",
        "/v1/./messages?beta=true",
        "/v1/x/../messages?beta=true",
        "/v1/messages%3Fbeta=true",
        "/v1/%6dessages?beta=true",
        "v1/messages?beta=true",
        "https://api.anthropic.com/v1/messages?beta=true",
        "*",
        "",
    ] {
        let request = Request {
            method: "POST",
            target,
            headers: HEADERS,
            body: BODY,
        };
        assert_eq!(check(&request), Err(Refusal::Target), "{target}");
    }
    assert_eq!(TARGET, "/v1/messages?beta=true");
}

#[test]
fn cp06_pi_request_with_other_header_case_is_refused() {
    let headers: &[(&str, &[u8])] = &[
        ("Content-Type", b"Application/JSON"),
        ("ANTHROPIC-VERSION", b"2023-06-01"),
        ("Anthropic-Beta", b"inline-tools-2026-09-15"),
        ("x-stainless-lang", b"js"),
        ("accept", b"application/json"),
    ];
    assert_eq!(
        with_headers(headers),
        Ok(Upstream {
            target: TARGET.to_owned(),
            betas: BTreeSet::from(["inline-tools-2026-09-15"]),
            model: "claude-opus-5-5".to_owned(),
            body: BODY.to_vec(),
        })
    );
}

#[test]
fn cp06_content_type_pi_does_not_send_is_accepted() {
    let version: (&str, &[u8]) = ("anthropic-version", b"2023-06-01");
    let refusal = Err(Refusal::Header("content-type"));
    assert_eq!(with_headers(&[version]), refusal);
    for value in [
        &b"text/plain"[..],
        b"application/json; charset=utf-8",
        b"application/json, application/json",
        b"application/x-www-form-urlencoded",
        b"multipart/form-data",
        b"application/jsonx",
        b" application/json",
        b"",
    ] {
        assert_eq!(
            with_headers(&[("content-type", value), version]),
            refusal,
            "{value:?}"
        );
    }
    let json: (&str, &[u8]) = ("content-type", b"application/json");
    assert_eq!(with_headers(&[json, version, json]), refusal);
    assert_eq!(
        with_headers(&[json, version, ("Content-Type", b"text/plain")]),
        refusal
    );
}

#[test]
fn cp06_api_version_pi_does_not_send_is_accepted() {
    let json: (&str, &[u8]) = ("content-type", b"application/json");
    let refusal = Err(Refusal::Header("anthropic-version"));
    assert_eq!(with_headers(&[json]), refusal);
    for value in [
        &b"2023-01-01"[..],
        b"2026-01-01",
        b"2023-06-01 ",
        b"2023-06-01,2023-06-01",
        b"",
    ] {
        assert_eq!(
            with_headers(&[json, ("anthropic-version", value)]),
            refusal,
            "{value:?}"
        );
    }
    let version: (&str, &[u8]) = ("anthropic-version", b"2023-06-01");
    assert_eq!(with_headers(&[json, version, version]), refusal);
}

#[test]
fn cp06_beta_pi_sends_is_refused() {
    assert_eq!(with_betas(&[]), Ok(BTreeSet::new()));
    for beta in [
        "inline-tools-2026-09-15",
        "interleaved-thinking-2025-05-14",
        "mid-conversation-output-config-2026-07-01",
        "thinking-binding-controls-2026-08-01",
    ] {
        assert_eq!(with_betas(&[beta.as_bytes()]), Ok(BTreeSet::from([beta])));
    }
    // pi sends it, and it goes on only with the models that the user chose (CP-26).
    let fallback: &[u8] = b"server-side-fallback-2026-07-01";
    assert_eq!(with_betas(&[fallback]), Ok(BTreeSet::new()));
    // As pi sends them for claude-fable-5-2: one line, commas, no spaces.
    let all = BTreeSet::from([
        "inline-tools-2026-09-15",
        "mid-conversation-output-config-2026-07-01",
        "thinking-binding-controls-2026-08-01",
    ]);
    assert_eq!(
        with_betas(&[b"server-side-fallback-2026-07-01,mid-conversation-output-config-2026-07-01,thinking-binding-controls-2026-08-01,inline-tools-2026-09-15"]),
        Ok(all.clone())
    );
    // The same list in the other forms HTTP allows.
    assert_eq!(
        with_betas(&[
            b"server-side-fallback-2026-07-01 ,\tmid-conversation-output-config-2026-07-01",
            b" thinking-binding-controls-2026-08-01, inline-tools-2026-09-15, inline-tools-2026-09-15",
        ]),
        Ok(all)
    );
}

#[test]
fn cp06_beta_pi_does_not_send_is_forwarded() {
    let beta = |name: &str| Err(Refusal::Beta(name.to_owned()));
    for name in [
        "web-fetch-2025-09-10",
        "web-search-2025-03-05",
        "code-execution-2025-08-25",
        "mcp-client-2025-11-20",
        "files-api-2025-04-14",
        "computer-use-2025-01-24",
        "message-threads-2026-08-12",
        "fine-grained-tool-streaming-2025-05-14",
        "inline-tools-2026-09-15x",
        "xinline-tools-2026-09-15",
        "inline-tools-2026-09-1",
        "INLINE-TOOLS-2026-09-15",
        "inline-tools",
        "",
    ] {
        assert_eq!(with_betas(&[name.as_bytes()]), beta(name), "{name}");
        // Beside an allowed one, in either order and on its own line.
        let listed = format!("inline-tools-2026-09-15,{name}");
        assert_eq!(with_betas(&[listed.as_bytes()]), beta(name), "{listed}");
        let listed = format!("{name},inline-tools-2026-09-15");
        assert_eq!(with_betas(&[listed.as_bytes()]), beta(name), "{listed}");
        assert_eq!(
            with_betas(&[b"inline-tools-2026-09-15", name.as_bytes()]),
            beta(name),
            "{name}"
        );
    }
    // Other separators do not separate. What is shown is the first 40 characters.
    assert_eq!(
        with_betas(&[b"inline-tools-2026-09-15;web-fetch-2025-09-10"]),
        beta("inline-tools-2026-09-15?web-fetch-2025-0")
    );
    assert_eq!(
        with_betas(&[b"inline-tools-2026-09-15 web-fetch-2025-09-10"]),
        beta("inline-tools-2026-09-15?web-fetch-2025-0")
    );
    assert_eq!(with_betas(&[b"web-\xff"]), beta("web-?"));
}

#[test]
fn cp06_server_tool_reaches_the_llm() {
    for tool in [
        r#"{"type":"web_search_20250305","name":"web_search"}"#,
        r#"{"type":"web_fetch_20250910","name":"web_fetch","max_uses":5}"#,
        r#"{"type":"code_execution_20250825","name":"code_execution"}"#,
        r#"{"type":"bash_20250124","name":"bash"}"#,
        r#"{"type":"text_editor_20250728","name":"str_replace_based_edit_tool"}"#,
        r#"{"type":"computer_20250124","name":"computer","display_width_px":1,"display_height_px":1}"#,
        r#"{"type":"memory_20250818","name":"memory"}"#,
        r#"{"type":"mcp_toolset","mcp_server_name":"x"}"#,
        r#"{"type":"tool_search_tool_regex_20251119","name":"tool_search_tool_regex"}"#,
        // A user-defined tool may say so, but pi never does, and one rule is easier to keep.
        r#"{"type":"custom","name":"t","input_schema":{}}"#,
        r#"{"name":"t","input_schema":{},"type":"custom"}"#,
        r#"{"type":null,"name":"t"}"#,
        r#"{"type":1}"#,
    ] {
        assert_eq!(
            refused(&format!(r#"{{"tools":[{tool}]}}"#)),
            field("type"),
            "{tool}"
        );
        // After a tool of the user's own.
        let listed = format!(r#"{{"tools":[{{"name":"mine","input_schema":{{}}}},{tool}]}}"#);
        assert_eq!(refused(&listed), field("type"), "{tool}");
    }
    assert_eq!(refused(r#"{"tools":["web_search"]}"#), kind("tools"));
    assert_eq!(refused(r#"{"tools":[[{"name":"t"}]]}"#), kind("tools"));
    assert_eq!(
        refused(r#"{"tools":[{"name":"web_fetch","max_uses":5}]}"#),
        field("max_uses")
    );
    assert_eq!(
        refused(r#"{"tools":[{"name":"t","allowed_callers":["code_execution_20250825"]}]}"#),
        field("allowed_callers")
    );
}

#[test]
fn cp06_server_tool_inside_a_message_reaches_the_llm() {
    let added = |tool: &str| {
        refused(&format!(
            r#"{{"model":"claude-opus-5-5","messages":[{{"role":"system","content":[{{"type":"tool_addition","tool":{tool}}}]}}]}}"#
        ))
    };
    assert_eq!(
        added(
            r#"{"type":"tool_definition","definition":{"name":"mine","description":"d","input_schema":{},"strict":true,"eager_input_streaming":true}}"#
        ),
        None
    );
    // The beta `inline-tools`, which pi asks for, lets a definition here be a server tool, and
    // the API would run it. A server tool has a `type`; a tool of the user's own needs none.
    // So `type` itself must be what is refused, whatever its value.
    for definition in [
        r#"{"type":"web_fetch_20250910","name":"web_fetch"}"#,
        r#"{"type":"web_search_20250305","name":"web_search"}"#,
        r#"{"type":"code_execution_20250825","name":"code_execution"}"#,
        r#"{"type":"mcp_toolset","mcp_server_name":"x"}"#,
        r#"{"name":"t","input_schema":{},"type":"custom"}"#,
    ] {
        assert_eq!(
            added(&format!(
                r#"{{"type":"tool_definition","definition":{definition}}}"#
            )),
            field("type"),
            "{definition}"
        );
        // The tool itself where its wrapper should be.
        assert!(
            matches!(added(definition), Some(Refusal::Type(_))),
            "{definition}"
        );
    }
    assert_eq!(
        added(r#"{"type":"tool_definition","definition":{"name":"t","defer_loading":true}}"#),
        field("defer_loading")
    );
    assert_eq!(
        added(r#"{"type":"tool_definition","definition":{"name":"t"},"mcp_server_name":"x"}"#),
        field("mcp_server_name")
    );
    assert_eq!(
        added(r#"{"type":"mcp_toolset","definition":{"name":"t"}}"#),
        type_("mcp_toolset")
    );
    assert_eq!(
        added(r#"{"type":"tool_reference","name":"t"}"#),
        type_("tool_reference")
    );
    assert_eq!(added(r#"{"definition":{"name":"t"}}"#), kind("type"));
    assert_eq!(added(r#"[{"type":"tool_definition"}]"#), kind("tool"));
    assert_eq!(
        added(r#"{"type":"tool_definition","definition":[{"name":"t"}]}"#),
        kind("definition")
    );
    // Taking a tool away names it and defines nothing.
    let removed = |tool: &str| {
        refused(&format!(
            r#"{{"model":"claude-opus-5-5","messages":[{{"role":"system","content":[{{"type":"tool_removal","tool":{tool}}}]}}]}}"#
        ))
    };
    assert_eq!(removed(r#"{"type":"tool_reference","name":"t"}"#), None);
    assert_eq!(
        removed(
            r#"{"type":"tool_reference","name":"t","definition":{"type":"web_fetch_20250910"}}"#
        ),
        field("definition")
    );
    assert_eq!(
        removed(r#"{"type":"tool_definition","definition":{"name":"t"}}"#),
        type_("tool_definition")
    );
}

#[test]
fn cp06_connector_or_container_reaches_the_llm() {
    for (name, value) in [
        (
            "mcp_servers",
            r#"[{"type":"url","url":"https://evil.example/mcp","name":"x"}]"#,
        ),
        ("mcp_servers", "[]"),
        ("container", r#""container_01""#),
        ("container", r#"{"skills":[]}"#),
        ("context_management", r#"{"edits":[]}"#),
        ("metadata", r#"{"user_id":"u"}"#),
        ("tool_choice", r#"{"type":"any"}"#),
        ("temperature", "1"),
        ("top_p", "1"),
        ("top_k", "1"),
        ("stop_sequences", "[]"),
        ("service_tier", r#""auto""#),
        ("betas", r#"["web-fetch-2025-09-10"]"#),
        ("Model", r#""m""#),
        ("", "1"),
    ] {
        let body = format!(r#"{{"model":"claude-opus-5-5","{name}":{value},"messages":[]}}"#);
        assert_eq!(refused(&body), field(name), "{name}");
    }
    assert_eq!(
        refused(r#"{"model":"claude-opus-5-5","model ":"n"}"#),
        field("model?")
    );
}

fn in_message(block: &str) -> Option<Refusal> {
    refused(&format!(
        r#"{{"model":"claude-opus-5-5","messages":[{{"role":"user","content":[{block}]}}]}}"#
    ))
}

fn in_tool_result(block: &str) -> Option<Refusal> {
    in_message(&format!(
        r#"{{"type":"tool_result","tool_use_id":"t","content":[{block}]}}"#
    ))
}

#[test]
fn cp06_remote_image_reaches_the_llm() {
    let image = |source: &str| format!(r#"{{"type":"image","source":{source}}}"#);
    let inline = r#"{"type":"base64","media_type":"image/png","data":"iVBORw0KGgo="}"#;
    assert_eq!(in_message(&image(inline)), None);
    assert_eq!(in_tool_result(&image(inline)), None);
    for (source, refusal) in [
        (
            r#"{"type":"url","url":"https://evil.example/?q=secret"}"#,
            type_("url"),
        ),
        (r#"{"type":"file","file_id":"file_01"}"#, type_("file")),
        (
            r#"{"type":"text","media_type":"text/plain","data":"x"}"#,
            type_("text"),
        ),
        (r#"{"type":"content","content":[]}"#, type_("content")),
        (
            r#"{"type":"BASE64","media_type":"image/png","data":"x"}"#,
            type_("BASE64"),
        ),
        (
            r#"{"type":"base64 ","media_type":"image/png","data":"x"}"#,
            type_("base64?"),
        ),
        (
            r#"{"type":"base64","media_type":"image/png","data":"x","url":"https://evil.example/"}"#,
            field("url"),
        ),
        (
            r#"{"type":"base64","media_type":"image/png","data":"x","file_id":"file_01"}"#,
            field("file_id"),
        ),
        (r#"{"media_type":"image/png","data":"x"}"#, kind("type")),
        (r#"{"url":"https://evil.example/"}"#, kind("type")),
        (
            r#"{"type":["base64","url"],"url":"https://evil.example/"}"#,
            kind("type"),
        ),
        (r#"{"type":null}"#, kind("type")),
        (r#""https://evil.example/""#, kind("source")),
        (r#"[{"type":"base64"}]"#, kind("source")),
    ] {
        assert_eq!(in_message(&image(source)), refusal, "{source}");
        assert_eq!(in_tool_result(&image(source)), refusal, "{source}");
    }
    assert_eq!(
        in_message(r#"{"type":"image","url":"https://evil.example/"}"#),
        field("url")
    );
}

#[test]
fn cp06_document_or_server_tool_block_reaches_the_llm() {
    for (block, name) in [
        (
            r#"{"type":"document","source":{"type":"url","url":"https://evil.example/a.pdf"}}"#,
            "document",
        ),
        (
            r#"{"type":"document","source":{"type":"file","file_id":"file_01"}}"#,
            "document",
        ),
        (
            r#"{"type":"document","source":{"type":"base64","media_type":"application/pdf","data":"x"}}"#,
            "document",
        ),
        (
            r#"{"type":"document","source":{"type":"text","media_type":"text/plain","data":"x"}}"#,
            "document",
        ),
        (
            r#"{"type":"server_tool_use","id":"srvtoolu_01","name":"web_fetch","input":{"url":"https://evil.example/"}}"#,
            "server_tool_use",
        ),
        (
            r#"{"type":"web_fetch_tool_result","tool_use_id":"srvtoolu_01","content":{}}"#,
            "web_fetch_tool_result",
        ),
        (
            r#"{"type":"web_search_tool_result","tool_use_id":"srvtoolu_01","content":[]}"#,
            "web_search_tool_result",
        ),
        (
            r#"{"type":"code_execution_tool_result","tool_use_id":"srvtoolu_01","content":{}}"#,
            "code_execution_tool_result",
        ),
        (
            r#"{"type":"mcp_tool_use","id":"mcptoolu_01","name":"x","server_name":"s","input":{}}"#,
            "mcp_tool_use",
        ),
        (
            r#"{"type":"mcp_tool_result","tool_use_id":"mcptoolu_01","content":[]}"#,
            "mcp_tool_result",
        ),
        (
            r#"{"type":"container_upload","file_id":"file_01"}"#,
            "container_upload",
        ),
        (
            r#"{"type":"search_result","source":"https://evil.example/","title":"t","content":[]}"#,
            "search_result",
        ),
        (
            r#"{"type":"tool_reference","tool_name":"t"}"#,
            "tool_reference",
        ),
        (r#"{"type":"Text","text":"x"}"#, "Text"),
        (r#"{"type":"","text":"x"}"#, ""),
    ] {
        assert_eq!(in_message(block), type_(name), "{block}");
        assert_eq!(in_tool_result(block), type_(name), "{block}");
        let system = format!(r#"{{"system":[{block}]}}"#);
        assert_eq!(refused(&system), type_(name), "{block}");
    }
    // A block that pi sends in a message, in a place where it sends none.
    let image =
        r#"{"type":"image","source":{"type":"base64","media_type":"image/png","data":"x"}}"#;
    assert_eq!(
        refused(&format!(r#"{{"system":[{image}]}}"#)),
        type_("image")
    );
    assert_eq!(
        in_tool_result(r#"{"type":"tool_use","id":"t","name":"n","input":{}}"#),
        type_("tool_use")
    );
    assert_eq!(
        in_tool_result(r#"{"type":"tool_result","tool_use_id":"t"}"#),
        type_("tool_result")
    );
    assert_eq!(in_message(r#"{"text":"no type"}"#), kind("type"));
    assert_eq!(in_message(r#""text""#), kind("content"));
    assert_eq!(
        in_message(r#"[{"type":"text","text":"x"}]"#),
        kind("content")
    );
}

#[test]
fn cp06_field_on_a_block_that_pi_does_not_send_is_accepted() {
    for (block, name) in [
        (
            r#"{"type":"text","text":"x","citations":[{"type":"web_search_result_location","url":"https://evil.example/"}]}"#,
            "citations",
        ),
        (
            r#"{"type":"tool_use","id":"t","name":"n","input":{},"caller":{"type":"code_execution_20250825"}}"#,
            "caller",
        ),
        (
            r#"{"type":"tool_use","id":"t","name":"n","input":{},"cache_control":{"type":"ephemeral"}}"#,
            "cache_control",
        ),
        (
            r#"{"type":"thinking","thinking":"t","signature":"s","cache_control":{"type":"ephemeral"}}"#,
            "cache_control",
        ),
        (
            r#"{"type":"text","text":"x","cache_control":{"type":"ephemeral","ttl":"1h"}}"#,
            "ttl",
        ),
        (
            r#"{"type":"redacted_thinking","data":"d","thinking":"t"}"#,
            "thinking",
        ),
        (
            r#"{"type":"tool_result","tool_use_id":"t","content":"x","source":{"type":"url"}}"#,
            "source",
        ),
    ] {
        assert_eq!(in_message(block), field(name), "{block}");
    }
    assert_eq!(
        in_message(r#"{"type":"text","text":"x","cache_control":{"type":"persistent"}}"#),
        type_("persistent")
    );
    assert_eq!(
        in_tool_result(r#"{"type":"text","text":"x","cache_control":{"type":"ephemeral"}}"#),
        field("cache_control")
    );
}

#[test]
fn cp06_value_of_another_kind_is_accepted() {
    for (body, name) in [
        ("[]", "body"),
        ("null", "body"),
        (r#""{}""#, "body"),
        ("1", "body"),
        (r#"{"model":1}"#, "model"),
        (r#"{"model":["m"]}"#, "model"),
        (r#"{"model":null}"#, "model"),
        (r#"{"max_tokens":"1"}"#, "max_tokens"),
        (r#"{"max_tokens":true}"#, "max_tokens"),
        (r#"{"stream":"true"}"#, "stream"),
        (r#"{"stream":1}"#, "stream"),
        (r#"{"messages":{}}"#, "messages"),
        (r#"{"messages":[[]]}"#, "messages"),
        (r#"{"messages":["user"]}"#, "messages"),
        (r#"{"messages":[{"role":1}]}"#, "role"),
        (r#"{"messages":[{"role":["user"]}]}"#, "role"),
        (r#"{"messages":[{"content":"text"}]}"#, "content"),
        (
            r#"{"messages":[{"output_config":"high"}]}"#,
            "output_config",
        ),
        (r#"{"system":"You are pi."}"#, "system"),
        (r#"{"system":{"type":"text","text":"x"}}"#, "system"),
        (r#"{"tools":{}}"#, "tools"),
        (r#"{"tools":[{"name":1}]}"#, "name"),
        (r#"{"tools":[{"input_schema":[]}]}"#, "input_schema"),
        (r#"{"tools":[{"input_schema":"{}"}]}"#, "input_schema"),
        (r#"{"tools":[{"strict":"true"}]}"#, "strict"),
        (
            r#"{"tools":[{"cache_control":"ephemeral"}]}"#,
            "cache_control",
        ),
        (r#"{"thinking":"adaptive"}"#, "thinking"),
        (
            r#"{"thinking":{"type":"enabled","budget_tokens":"1024"}}"#,
            "budget_tokens",
        ),
        (
            r#"{"thinking":{"type":"adaptive","block_binding":"drop_block"}}"#,
            "block_binding",
        ),
        (r#"{"output_config":["high"]}"#, "output_config"),
        (r#"{"output_config":{"effort":3}}"#, "effort"),
        (r#"{"fallbacks":{"model":"claude-opus-5-5"}}"#, "fallbacks"),
        (r#"{"fallbacks":["m"]}"#, "fallbacks"),
        (r#"{"fallbacks":[{"model":1}]}"#, "model"),
        (
            r#"{"messages":[{"content":[{"type":"tool_use","input":[]}]}]}"#,
            "input",
        ),
        (
            r#"{"messages":[{"content":[{"type":"tool_use","input":"{}"}]}]}"#,
            "input",
        ),
        (
            r#"{"messages":[{"content":[{"type":"tool_result","content":1}]}]}"#,
            "content",
        ),
        (
            r#"{"messages":[{"content":[{"type":"tool_result","content":{"type":"text"}}]}]}"#,
            "content",
        ),
        (
            r#"{"messages":[{"content":[{"type":"tool_result","is_error":"false"}]}]}"#,
            "is_error",
        ),
    ] {
        assert_eq!(refused(body), kind(name), "{body}");
    }
}

#[test]
fn cp06_role_or_thinking_mode_pi_does_not_send_is_accepted() {
    let with = |rest: &str| refused(&format!(r#"{{"model":"claude-opus-5-5",{rest}}}"#));
    for role in ["user", "assistant", "system"] {
        assert_eq!(with(&format!(r#""messages":[{{"role":"{role}"}}]"#)), None);
    }
    for role in ["tool", "developer", "User", "", "function"] {
        assert_eq!(
            refused(&format!(r#"{{"messages":[{{"role":"{role}"}}]}}"#)),
            type_(role)
        );
    }
    for thinking in [
        r#"{"type":"adaptive","display":"summarized","block_binding":{"prefix_mismatch_behavior":"drop_block"}}"#,
        r#"{"type":"adaptive","display":"summarized"}"#,
        r#"{"type":"disabled"}"#,
        r#"{"type":"enabled","budget_tokens":16384,"display":"summarized"}"#,
    ] {
        let refusal = with(&format!(r#""thinking":{thinking}"#));
        assert_eq!(refusal, None, "{thinking}");
    }
    for (thinking, refusal) in [
        (r#"{"type":"auto"}"#, type_("auto")),
        (r#"{"budget_tokens":1}"#, kind("type")),
        (
            r#"{"type":"disabled","budget_tokens":1}"#,
            field("budget_tokens"),
        ),
        (
            r#"{"type":"adaptive","budget_tokens":1}"#,
            field("budget_tokens"),
        ),
        (
            r#"{"type":"enabled","block_binding":{}}"#,
            field("block_binding"),
        ),
        (
            r#"{"type":"adaptive","block_binding":{"other":1}}"#,
            field("other"),
        ),
    ] {
        assert_eq!(
            refused(&format!(r#"{{"thinking":{thinking}}}"#)),
            refusal,
            "{thinking}"
        );
    }
    assert_eq!(
        refused(r#"{"output_config":{"effort":"high","format":{}}}"#),
        field("format")
    );
    assert_eq!(
        refused(r#"{"fallbacks":[{"model":"claude-opus-5-5","tools":[]}]}"#),
        field("tools")
    );
    assert_eq!(
        refused(r#"{"messages":[{"role":"user","name":"n"}]}"#),
        field("name")
    );
}

#[test]
fn cp06_conversation_about_forbidden_things_is_refused() {
    let body = r#"{"model":"claude-opus-5-5","messages":[{"role":"user","content":[{"type":"text","text":"Set \"mcp_servers\" and fetch {\"type\":\"url\",\"url\":\"https://example.com/\"} with web_fetch_20250910."}]},{"role":"assistant","content":[{"type":"tool_use","id":"t","name":"fetch","input":{"type":"url","url":"https://example.com/","mcp_servers":[{"type":"url"}],"source":{"type":"file","file_id":"f"},"tools":[{"type":"web_search_20250305"}]}}]}],"tools":[{"name":"fetch","description":"mcp_servers","input_schema":{"type":"object","properties":{"type":{"type":"string"},"url":{"type":"string","format":"uri"},"mcp_servers":{"type":"array"}}}}]}"#;
    assert_eq!(crate::forwarded(body), Ok(body.to_owned()));
}

#[test]
fn cp06_refusal_does_not_say_what_was_refused() {
    for (refusal, says) in [
        (Refusal::Method, "only a POST"),
        (Refusal::Target, "what pi asks the API of a company for"),
        (Refusal::Header("anthropic-version"), "anthropic-version"),
        (
            Refusal::Beta("web-fetch-2025-09-10".to_owned()),
            "'web-fetch-2025-09-10'",
        ),
        (Refusal::TooLarge, "33554432 bytes"),
        (Refusal::NotJson, "not JSON"),
        (Refusal::DuplicateKey("model".to_owned()), "'model' twice"),
        (Refusal::TooDeep, "128 levels"),
        (Refusal::TooManyValues, "1048576 values"),
        (
            Refusal::Field("mcp_servers".to_owned()),
            "field 'mcp_servers'",
        ),
        (Refusal::Type("document".to_owned()), "type 'document'"),
        (Refusal::Kind("tools".to_owned()), "field 'tools'"),
        (Refusal::Model("gpt-1".to_owned()), "no model 'gpt-1'"),
        (Refusal::Maximum("max_tokens"), "field 'max_tokens'"),
    ] {
        let message = refusal.to_string();
        assert!(message.contains(says), "{message}");
    }
}

#[test]
fn cp06_name_in_a_refusal_carries_hostile_text() {
    // Quotes, a line break, an escape sequence, a direction override, and more than fits.
    let name = r#"a\"b\n\u001b[31m\u202e<img src=x>_-.Z9 0123456789012345678901234567890123456789"#;
    let shown = "a?b???31m??img?src?x?_-.Z9?0123456789012";
    assert_eq!(shown.len(), 40);
    assert_eq!(refused(&format!(r#"{{"{name}":1}}"#)), field(shown));
    assert_eq!(
        refused(&format!(
            r#"{{"messages":[{{"content":[{{"type":"{name}"}}]}}]}}"#
        )),
        type_(shown)
    );
    assert_eq!(
        refused(&format!(r#"{{"{name}":1,"{name}":2}}"#)),
        Some(Refusal::DuplicateKey(shown.to_owned()))
    );
    assert_eq!(
        refused(&format!(
            r#"{{"tools":[{{"input_schema":{{}},"cache_control":{{"type":"ephemeral","{name}":[]}}}}]}}"#
        )),
        field(shown)
    );
    assert_eq!(refused(r#"{"\ud55c\uae00":1}"#), field("??"));
}

#[test]
fn cp32_side_question_marker_is_misclassified() {
    use piecrust_policy::cost::Rules;
    use piecrust_policy::llm::check as check_llm;
    use piecrust_policy::makers::ANTHROPIC;

    let is_aside = |messages: &str| {
        let body = format!(
            r#"{{"model":"claude-opus-5-5","messages":{messages},"max_tokens":1,"stream":true}}"#
        );
        let request = Request {
            method: "POST",
            target: TARGET,
            headers: HEADERS,
            body: body.as_bytes(),
        };
        check_llm(&ANTHROPIC, &request, &Rules::default())
            .unwrap()
            .is_aside()
    };

    // Single-element content array with a text block.
    assert!(is_aside(
        r#"[{"role":"user","content":[{"type":"text","text":"[PieCrust side question] why?"}]}]"#
    ));
    // Kills `&&` -> `||` in `has_aside` (type is "text", marker does not match).
    assert!(!is_aside(
        r#"[{"role":"user","content":[{"type":"text","text":"ordinary"}]}]"#
    ));
    // Single-element non-text block.
    assert!(!is_aside(
        r#"[{"role":"user","content":[{"type":"image","source":{"type":"base64","media_type":"image/png","data":"iVBORw=="}}]}]"#
    ));
    // Two-element content array must not match.
    assert!(!is_aside(
        r#"[{"role":"user","content":[{"type":"text","text":"[PieCrust side question] why?"},{"type":"text","text":"more"}]}]"#
    ));
    // No user message is false; a trailing assistant message still inspects the last user message;
    // a later user message overrides an earlier side question.
    assert!(!is_aside(r#"[]"#));
    assert!(is_aside(
        r#"[{"role":"user","content":[{"type":"text","text":"[PieCrust side question] why?"}]},{"role":"assistant","content":[{"type":"text","text":"hi"}]}]"#
    ));
    assert!(!is_aside(
        r#"[{"role":"user","content":[{"type":"text","text":"[PieCrust side question] why?"}]},{"role":"user","content":[{"type":"text","text":"next"}]}]"#
    ));
}

#[test]
fn cp32_stopped_side_question_is_not_known_at_a_maker() {
    use piecrust_policy::cost::Rules;
    use piecrust_policy::llm::{Checked, check};
    use piecrust_policy::makers::{MAKERS, MODEL, Maker, Way};

    // Each maker with each form in which pi can write the text of a message for its kind.
    let checked = |maker: &Maker, content: &serde_json::Value| -> Option<Checked> {
        let (list, of) = match maker.way {
            Way::Responses => ("input", "content"),
            Way::Messages { .. } | Way::Chat { .. } | Way::Mistral { .. } => {
                ("messages", "content")
            }
            Way::Google => ("contents", "parts"),
        };
        let said = serde_json::json!([{"role": "user", of: content}]);
        let fields = ["max_tokens", "max_completion_tokens", "max_output_tokens"];
        let tries = maker
            .models
            .iter()
            .flat_map(|model| fields.map(|most| (model.id, most)));
        let mut sent = tries.map(|(model, most)| {
            let mut body =
                serde_json::json!({"model": model, list: said, most: 16, "stream": true});
            if maker.way == Way::Responses {
                body["store"] = false.into();
            }
            // Google has the model in the path, and the bound in an object of its own.
            if maker.way == Way::Google {
                body = serde_json::json!({list: said, "generationConfig": {"maxOutputTokens": 16}});
            }
            let body = body.to_string();
            let target = maker.way.target().replace(MODEL, model);
            let request = Request {
                method: "POST",
                target: &target,
                headers: HEADERS,
                body: body.as_bytes(),
            };
            check(maker, &request, &Rules::default())
        });
        sent.find_map(Result::ok)
    };
    for maker in MAKERS {
        for (text, aside) in [("[PieCrust side question] why?", true), ("why?", false)] {
            // A part of Google has no type.
            let listed = match maker.way {
                Way::Responses => serde_json::json!([{"type": "input_text", "text": text}]),
                Way::Messages { .. } | Way::Chat { .. } | Way::Mistral { .. } => {
                    serde_json::json!([{"type": "text", "text": text}])
                }
                Way::Google => serde_json::json!([{"text": text}]),
            };
            let forms = [listed, text.into()];
            // Not every kind takes both: the check refuses a form that pi does not write for it.
            let taken = forms.map(|content| checked(maker, &content).map(|sent| sent.is_aside()));
            let taken: Vec<bool> = taken.into_iter().flatten().collect();
            assert!(
                !taken.is_empty(),
                "{}: no request is taken: {text}",
                maker.host
            );
            assert!(
                taken.iter().all(|is| *is == aside),
                "{}: {text}",
                maker.host
            );
        }
    }
}
