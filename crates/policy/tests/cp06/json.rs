//! The body is read as strict JSON and written back in one form.

use piecrust_policy::llm::{MAX_BODY, Refusal};

use crate::{decide, forwarded, refused};

/// A tool's input schema is the tool author's, so any JSON may stand inside it.
const BEFORE: &str = r#"{"model":"claude-opus-5-5","tools":[{"input_schema":{"v":"#;
const AFTER: &str = "}}]}";

/// What goes upstream in the place of `value`.
fn rewritten(value: &str) -> Result<String, Refusal> {
    let body = forwarded(&format!("{BEFORE}{value}{AFTER}"))?;
    let inner = body
        .strip_prefix(BEFORE)
        .and_then(|rest| rest.strip_suffix(AFTER));
    Ok(inner.map_or(body.clone(), str::to_owned))
}

fn kept(value: &str) -> Result<String, Refusal> {
    Ok(value.to_owned())
}

#[test]
fn cp06_body_as_pi_writes_it_is_changed_on_the_way() {
    // Written by `JSON.stringify` in Node 24, which is what pi's client uses.
    let body = include_bytes!("../fixtures/body_as_json_stringify_writes_it.json");
    assert_eq!(
        decide(body).map(|upstream| upstream.body),
        Ok(body.to_vec())
    );
}

#[test]
fn cp06_number_is_rounded_or_respelled() {
    for number in [
        "0",
        "-0",
        "7",
        "-1",
        "10",
        "1.0",
        "1.50",
        "0.1",
        "-0.0",
        "1e5",
        "1E5",
        "1e+5",
        "1E-5",
        "0e0",
        "0.1e10",
        "1e+21",
        "5e-7",
        "9007199254740993",
        "123456789012345678901234567890",
        "1.7976931348623157e309",
        "0.30000000000000004",
    ] {
        assert_eq!(rewritten(number), kept(number), "{number}");
    }
}

#[test]
fn cp06_malformed_number_is_accepted() {
    for number in [
        "01",
        "-01",
        "00",
        "-",
        "+1",
        ".5",
        "-.5",
        "1.",
        "1.e5",
        "1e",
        "1e+",
        "1e-",
        "1E",
        "0x10",
        "1_000",
        "1,5 ",
        "NaN",
        "Infinity",
        "-Infinity",
        "--1",
        "1.2.3",
        "1e5.5",
        "1e5e5",
        "- 1",
        "1 .5",
        "0.",
        "1a",
        "\u{661}",
    ] {
        assert_eq!(rewritten(number), Err(Refusal::NotJson), "{number}");
    }
}

#[test]
fn cp06_key_order_is_changed() {
    for object in [
        r#"{"b":1,"a":2,"c":3}"#,
        r#"{"z":{"y":0,"x":1},"a":[{"k":1,"j":2}]}"#,
        r#"{"10":0,"9":1,"":2,"A":3,"a":4}"#,
    ] {
        assert_eq!(rewritten(object), kept(object), "{object}");
    }
}

#[test]
fn cp06_literal_or_empty_container_is_changed() {
    for value in [
        "true",
        "false",
        "null",
        "[]",
        "{}",
        "[[]]",
        r#""""#,
        "[null,true,false]",
    ] {
        assert_eq!(rewritten(value), kept(value), "{value}");
    }
}

#[test]
fn cp06_escape_stands_for_another_character_upstream() {
    for (written, upstream) in [
        (r#""\u0041""#, r#""A""#),
        (r#""\u00e9\u00E9""#, "\"\u{e9}\u{e9}\""),
        (r#""\/""#, r#""/""#),
        (r#""\"\\""#, r#""\"\\""#),
        (r#""\b\f\n\r\t""#, r#""\b\f\n\r\t""#),
        (r#""\u0008\u000c\u000a\u000d\u0009""#, r#""\b\f\n\r\t""#),
        (r#""\u0000\u0001\u001F""#, r#""\u0000\u0001\u001f""#),
        (r#""\u000b\u000e\u001b""#, r#""\u000b\u000e\u001b""#),
        (r#""\u0020\u007f""#, "\" \u{7f}\""),
        (r#""\u2028\u2029""#, "\"\u{2028}\u{2029}\""),
        (r#""\ud7ff\ue000\uffff""#, "\"\u{d7ff}\u{e000}\u{ffff}\""),
        (r#""\ud83d\ude00""#, "\"\u{1f600}\""),
        (r#""\uD83D\uDE00""#, "\"\u{1f600}\""),
        (r#""\ud800\udc00\udbff\udfff""#, "\"\u{10000}\u{10ffff}\""),
        (r#""\\u0041""#, r#""\\u0041""#),
        (r#""\\\u0041""#, r#""\\A""#),
        (r#""a\u0062c""#, r#""abc""#),
    ] {
        assert_eq!(rewritten(written), kept(upstream), "{written}");
    }
}

#[test]
fn cp06_text_as_written_is_changed() {
    for text in [
        "\"\u{7f}\"",
        "\"\u{80}\u{a0}\u{feff}\"",
        "\"\u{d55c}\u{ae00} \u{e9} \u{1f600}\"",
        "\"' / < > & \u{2028}\"",
        r#""a b""#,
    ] {
        assert_eq!(rewritten(text), kept(text), "{text}");
    }
}

#[test]
fn cp06_half_a_surrogate_pair_is_accepted() {
    for text in [
        r#""\ud83d""#,
        r#""\ude00""#,
        r#""\udc00\ud800""#,
        r#""\ud83d\u0041""#,
        r#""\ud83d\ud83d""#,
        r#""\ud83dx""#,
        r#""\ud83d\n""#,
        r#""\ud83d\\ude00""#,
        r#""\ud83d ude00""#,
        r#""\ud83d\Ude00""#,
        r#""\ud83d\ude0""#,
        r#""\udbff\ue000""#,
        r#""\udbff\udbff""#,
        r#""\ud800\ud7ff""#,
    ] {
        assert_eq!(rewritten(text), Err(Refusal::NotJson), "{text}");
    }
}

#[test]
fn cp06_malformed_text_is_accepted() {
    for text in [
        "\"a\tb\"",
        "\"a\nb\"",
        "\"a\u{0}b\"",
        "\"a\u{1f}b\"",
        "\"unterminated",
        "\"",
        r#""\""#,
        r#""\x41""#,
        r#""\a""#,
        r#""\0""#,
        r#""\'""#,
        r#""\ ""#,
        r#""\u12""#,
        r#""\u12G4""#,
        r#""\u+123""#,
        r#""\u-123""#,
        r#""\u 123""#,
        r#""\U0041""#,
        r#""\u{41}""#,
        "'single'",
        "\u{201c}curly\u{201d}",
    ] {
        assert_eq!(rewritten(text), Err(Refusal::NotJson), "{text:?}");
    }
}

#[test]
fn cp06_malformed_structure_is_accepted() {
    for value in [
        "",
        " ",
        "[1,]",
        "[,1]",
        "[,]",
        "[1 2]",
        "[1;2]",
        "[",
        "[1",
        "[1,",
        "]",
        r#"{"a":1,}"#,
        r#"{,"a":1}"#,
        "{,}",
        r#"{"a"}"#,
        r#"{"a":}"#,
        r#"{"a" 1}"#,
        r#"{"a"=1}"#,
        r#"{"a":1 "b":2}"#,
        r#"{"a":1;"b":2}"#,
        "{a:1}",
        "{1:1}",
        "{'a':1}",
        r#"{"a":1"#,
        r#"{"a""#,
        "{",
        "}",
        "nul",
        "Null",
        "True",
        "tru",
        "truefalse",
        "None",
        "undefined",
        "/* c */ 1",
        "1 // c",
        "# c\n1",
    ] {
        assert_eq!(rewritten(value), Err(Refusal::NotJson), "{value}");
    }
}

#[test]
fn cp06_text_around_the_body_is_accepted() {
    for body in [
        "",
        " ",
        "{} {}",
        "{}{}",
        "{}x",
        "{},",
        "{}]",
        "{}\u{0}",
        "x{}",
        "\u{feff}{}",
        "{}\u{feff}",
        "\u{a0}{}",
        "{}\u{c}",
        "{}\u{b}",
        "{}\u{2028}",
        "{\u{a0}}",
        "{\u{c}}",
    ] {
        assert_eq!(refused(body), Some(Refusal::NotJson), "{body:?}");
    }
}

#[test]
fn cp06_space_between_tokens_reaches_upstream() {
    assert_eq!(
        forwarded(
            " \t\r\n{ \"model\" \n:\t\"claude-opus-5-5\" , \"messages\" : [ ] ,\r\n\"max_tokens\":1 } \n"
        ),
        Ok(r#"{"model":"claude-opus-5-5","messages":[],"max_tokens":1}"#.to_owned())
    );
    assert_eq!(
        rewritten(" [ 1 , { \"a\" : [ ] , \"b\" : { } } , \"x y\" , true ] "),
        kept(r#"[1,{"a":[],"b":{}},"x y",true]"#)
    );
}

#[test]
fn cp06_duplicate_key_is_accepted() {
    let twice = |name: &str| Some(Refusal::DuplicateKey(name.to_owned()));
    assert_eq!(refused(r#"{"model":"a","model":"b"}"#), twice("model"));
    assert_eq!(
        refused(r#"{"model":"a","stream":true,"model":"a"}"#),
        twice("model")
    );
    // The same key in another spelling.
    assert_eq!(refused(r#"{"model":"a","\u006dodel":"b"}"#), twice("model"));
    assert_eq!(
        refused(
            r#"{"tools":[],"max_tokens":1,"mcp_servers":[],"tools":[{"type":"web_fetch_20250910"}]}"#
        ),
        twice("tools")
    );
    for object in [
        r#"{"a":1,"a":1}"#,
        r#"{"c":0,"a":1,"b":2,"a":3}"#,
        r#"{"a":1,"b":2,"c":3,"a":4}"#,
        r#"{"x":{"b":0,"a":1,"a":2}}"#,
        r#"[{"a":{"a":1},"a":2}]"#,
        r#"{"a":1,"\u0061":2}"#,
    ] {
        assert_eq!(rewritten_refusal(object), twice("a"), "{object}");
    }
    assert_eq!(rewritten_refusal(r#"{"":1,"":2}"#), twice(""));
}

fn rewritten_refusal(value: &str) -> Option<Refusal> {
    rewritten(value).err()
}

#[test]
fn cp06_same_key_in_different_objects_is_called_a_duplicate() {
    for object in [
        r#"{"a":{"a":{"a":1}},"b":[{"a":1},{"a":2}]}"#,
        r#"{"a":1,"A":2,"aa":3,"a ":4}"#,
    ] {
        assert_eq!(rewritten(object), kept(object), "{object}");
    }
}

/// `count` lists, one inside the other, inside the schema object, which is the fourth
/// container of the body.
fn nested(count: usize) -> Result<String, Refusal> {
    rewritten(&format!("{}{}", "[".repeat(count), "]".repeat(count)))
}

#[test]
fn cp06_depth_limit_is_off_by_one() {
    assert_eq!(
        nested(124),
        kept(&format!("{}{}", "[".repeat(124), "]".repeat(124)))
    );
    assert_eq!(nested(125), Err(Refusal::TooDeep));
    assert_eq!(nested(100_000), Err(Refusal::TooDeep));
    // Objects count like lists.
    let objects = |count: usize| {
        rewritten(&format!(
            "{}1{}",
            r#"{"a":"#.repeat(count),
            "}".repeat(count)
        ))
    };
    assert_eq!(objects(124).err(), None);
    assert_eq!(objects(125), Err(Refusal::TooDeep));
    // Depth is not length: many containers side by side are fine.
    assert_eq!(
        rewritten(&format!("[{}[]]", "[],".repeat(1000))).err(),
        None
    );
}

#[test]
fn cp06_value_count_limit_is_off_by_one() {
    // The body, the model, the tool list, the tool, the schema object and this list are six values.
    let list = |count: usize| format!("[{}0]", "0,".repeat(count - 1));
    let at_limit = list((1 << 20) - 6);
    assert_eq!(rewritten(&at_limit), kept(&at_limit));
    assert_eq!(rewritten(&list((1 << 20) - 5)), Err(Refusal::TooManyValues));
}

#[test]
fn cp06_body_size_limit_is_off_by_one() {
    let body = r#"{"model":"claude-opus-5-5"}"#;
    let padded = |size: usize| format!("{body}{}", " ".repeat(size - body.len())).into_bytes();
    assert_eq!(
        decide(&padded(MAX_BODY)).map(|upstream| upstream.body),
        Ok(body.as_bytes().to_vec())
    );
    assert_eq!(decide(&padded(MAX_BODY + 1)), Err(Refusal::TooLarge));
    assert_eq!(MAX_BODY, 33_554_432);
}

#[test]
fn cp06_bytes_that_are_not_utf8_are_accepted() {
    let text = |bytes: &[u8]| [b"\"", bytes, b"\""].concat();
    let in_text = |bytes| [BEFORE.as_bytes(), &text(bytes), AFTER.as_bytes()].concat();
    for bytes in [
        &b"\xff"[..],
        b"\x80",
        // Overlong forms of `/` and NUL.
        b"\xc0\xaf",
        b"\xc0\x80",
        // A surrogate half written as UTF-8.
        b"\xed\xa0\xbd",
        b"\xf4\x90\x80\x80",
        b"\xe2\x82",
    ] {
        assert_eq!(decide(&in_text(bytes)), Err(Refusal::NotJson), "{bytes:?}");
    }
    assert_eq!(decide(&in_text(b"\xed\x95\x9c")).err(), None);
    // UTF-16, with and without a byte order mark.
    assert_eq!(decide(b"\xff\xfe{\0}\0"), Err(Refusal::NotJson));
    assert_eq!(decide(b"{\0}\0"), Err(Refusal::NotJson));
}
