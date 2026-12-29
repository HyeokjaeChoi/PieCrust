//! CP-29: only hooks that are understood whole are used, and the user sees what runs and what does
//! not.

use piecrust_policy::display::DisplayText;
use piecrust_policy::hooks::{Hook, MAX_HOOKS, NotHooks, When, Why, parse};

use proptest::{prop_assert_eq, prop_assume, proptest};
use serde_json::{Value, json};

/// A file with one hook that has these fields beside `type` and `command`.
fn one(event: &str, group: Value, fields: Value) -> String {
    let add = |to: &mut Value, fields: &Value| {
        for (name, value) in fields.as_object().into_iter().flatten() {
            to[name] = value.clone();
        }
    };
    let mut hook = json!({"type": "command", "command": "run"});
    add(&mut hook, &fields);
    let mut of_group = json!({"hooks": [hook]});
    add(&mut of_group, &group);
    json!({"description": "x", "hooks": {event: [of_group]}}).to_string()
}

/// The only hook of a file of which everything is used.
fn used(text: &str) -> Result<Hook, String> {
    let found = parse(text).map_err(|not| format!("{not}: {text}"))?;
    match <[Hook; 1]>::try_from(found.hooks) {
        Ok([hook]) if found.unused.is_empty() => Ok(hook),
        hooks => Err(format!("{hooks:?}, unused {:?}: {text}", found.unused)),
    }
}

#[test]
fn cp29_field_of_a_hook_is_read_as_another() {
    let plain = Hook {
        when: When::Stop,
        matcher: None,
        command: "run".to_owned(),
        args: None,
        seconds: 60,
        blocks_on_failure: false,
    };
    assert_eq!(used(&one("Stop", json!({}), json!({}))).unwrap(), plain);
    // They change nothing of what it does.
    let ignored = json!({"statusMessage": "x", "shell": "bash", "async": false,
        "powershell": "y", "onFailure": "continue"});
    assert_eq!(
        used(&one("Stop", json!({"matcher": "x"}), ignored)).unwrap(),
        plain
    );

    let all = json!({"args": ["a b", "\""], "timeout": 5, "onFailure": "block"});
    let hook = used(&one("PreToolUse", json!({"matcher": "Edit|Write"}), all)).unwrap();
    assert_eq!(hook.shown(), r#""run" "a b" "\"""#);
    let expected = Hook {
        when: When::PreToolUse,
        matcher: Some("Edit|Write".to_owned()),
        args: Some(vec!["a b".to_owned(), "\"".to_owned()]),
        seconds: 5,
        blocks_on_failure: true,
        ..plain
    };
    assert_eq!(hook, expected);
    for when in ["SessionStart", "UserPromptSubmit", "PostToolUse"] {
        assert_eq!(
            used(&one(when, json!({}), json!({}))).unwrap().when.name(),
            when
        );
    }
    for (given, seconds) in [(1, 1), (600, 600), (601, 600), (100_000, 600)] {
        let hook = used(&one("Stop", json!({}), json!({"timeout": given}))).unwrap();
        assert_eq!(hook.seconds, seconds, "{given}");
    }
    for matcher in ["", "*"] {
        let hook = used(&one("PreToolUse", json!({"matcher": matcher}), json!({}))).unwrap();
        assert_eq!(hook.matcher, None);
    }
    for matcher in ["startup|clear|compact", "resume", "^start"] {
        let hook = used(&one("SessionStart", json!({"matcher": matcher}), json!({}))).unwrap();
        assert_eq!(hook.matcher.as_deref(), Some(matcher));
    }
}

#[test]
fn cp29_unused_part_of_a_hook_is_not_named() {
    let field = |name: &str| Why::Field(name.to_owned());
    let long = "x".repeat((4 << 10) + 1);
    let half = "x".repeat(2 << 10);
    for (event, group, fields, why) in [
        ("SessionEnd", json!({}), json!({}), Why::Event),
        ("PreToolUse", json!({"if": "x"}), json!({}), field("if")),
        (
            "PreToolUse",
            json!({"matcher": 1}),
            json!({}),
            Why::WrongType("matcher"),
        ),
        (
            "PreToolUse",
            json!({"matcher": "a\tb"}),
            json!({}),
            Why::NotShown,
        ),
        (
            "PreToolUse",
            json!({"matcher": "Edit\nWrite"}),
            json!({}),
            Why::NotShown,
        ),
        (
            "SessionStart",
            json!({"matcher": "clear | compact"}),
            json!({}),
            Why::NeverMatches,
        ),
        (
            "PreToolUse",
            json!({}),
            json!({"if": "Bash(git *)"}),
            field("if"),
        ),
        ("Stop", json!({}), json!({"async": true}), field("async")),
        ("Stop", json!({}), json!({"once": false}), field("once")),
        (
            "Stop",
            json!({}),
            json!({"shell": "powershell"}),
            field("shell"),
        ),
        (
            "Stop",
            json!({}),
            json!({"type": "prompt"}),
            Why::Type("prompt".to_owned()),
        ),
        (
            "Stop",
            json!({}),
            json!({"type": null}),
            Why::WrongType("type"),
        ),
        (
            "Stop",
            json!({}),
            json!({"command": " "}),
            Why::WrongType("command"),
        ),
        (
            "Stop",
            json!({}),
            json!({"timeout": 0}),
            Why::WrongType("timeout"),
        ),
        (
            "Stop",
            json!({}),
            json!({"timeout": 1.5}),
            Why::WrongType("timeout"),
        ),
        (
            "Stop",
            json!({}),
            json!({"onFailure": "stop"}),
            Why::WrongType("onFailure"),
        ),
        (
            "Stop",
            json!({}),
            json!({"args": "x"}),
            Why::WrongType("args"),
        ),
        (
            "Stop",
            json!({}),
            json!({"args": ["x", 1]}),
            Why::WrongType("args"),
        ),
        (
            "Stop",
            json!({}),
            json!({"args": vec!["x"; 64]}),
            Why::TooLong,
        ),
        ("Stop", json!({}), json!({"args": [long]}), Why::TooLong),
        // Each fits, but not the line that shows them all.
        (
            "Stop",
            json!({}),
            json!({"args": [half, half]}),
            Why::TooLong,
        ),
        (
            "Stop",
            json!({}),
            json!({"args": ["x".repeat((4 << 10) - 7)]}),
            Why::TooLong,
        ),
        ("Stop", json!({}), json!({"command": long}), Why::TooLong),
        (
            "Stop",
            json!({}),
            json!({"command": "echo \u{202e}x"}),
            Why::NotShown,
        ),
        (
            "Stop",
            json!({}),
            json!({"args": ["\u{1b}[2K"]}),
            Why::NotShown,
        ),
    ] {
        let text = one(event, group, fields);
        let found = parse(&text).unwrap();
        assert_eq!(found.hooks, [], "{text}");
        assert_eq!(found.unused.len(), 1, "{text}");
        assert_eq!(found.unused[0].why, why, "{text}");
        assert!(found.unused[0].to_string().contains(event), "{text}");
    }
    // Just within the limits.
    let most = "x".repeat(4 << 10);
    // Drawn as `"run" "x"`.
    let one_line = "x".repeat((4 << 10) - 8);
    for fields in [
        json!({"command": most}),
        json!({"args": [one_line]}),
        json!({"args": vec!["x"; 63]}),
    ] {
        used(&one("Stop", json!({}), fields)).unwrap();
    }

    // One that is not used takes none of its neighbours with it.
    let two = json!({"hooks": {
        "Other": [{"hooks": [{"type": "command", "command": "a"}]}, {"hooks": []}],
        "Stop": [{}, {"hooks": [7, {"type": "command", "command": "b"}]}],
    }, "more": 1});
    let found = parse(&two.to_string()).unwrap();
    assert_eq!(found.hooks.len(), 1);
    let named: Vec<_> = found.unused.iter().map(ToString::to_string).collect();
    assert_eq!(
        named,
        [
            "\"more\": \"more\" 칸을 따르지 못합니다. 모른 척하면 뜻이 바뀝니다",
            "\"Other\" \"a\": PieCrust에 없는 때입니다",
            "\"Other\": PieCrust에 없는 때입니다",
            "\"Stop\": 'hooks' 칸의 값이 틀렸습니다",
            "\"Stop\": 'hooks' 칸의 값이 틀렸습니다",
        ]
    );
}

#[test]
fn cp29_hooks_beyond_the_limit_are_used_or_not_named() {
    let hooks = |count| {
        let each = vec![json!({"type": "command", "command": "x"}); count];
        json!({"hooks": {"Stop": [{"hooks": each}]}}).to_string()
    };
    let found = parse(&hooks(MAX_HOOKS)).unwrap();
    assert_eq!((found.hooks.len(), found.unused.len()), (MAX_HOOKS, 0));
    let found = parse(&hooks(MAX_HOOKS + 2)).unwrap();
    assert_eq!(found.hooks.len(), MAX_HOOKS);
    assert_eq!(found.unused.len(), 1);
    assert_eq!(found.unused[0].why, Why::TooMany);

    // Unknown top-level fields count toward MAX_HOOKS and cannot push past the cap.
    let mut map = serde_json::Map::new();
    for i in 0..=MAX_HOOKS {
        map.insert(format!("extra_{i}"), json!(1));
    }
    map.insert(
        "hooks".to_owned(),
        json!({"Stop": [{"hooks": [{"type": "command", "command": "x"}]}]}),
    );
    let found = parse(&Value::Object(map).to_string()).unwrap();
    assert_eq!(found.hooks, []);
    assert_eq!(found.unused.len(), MAX_HOOKS + 1);
    assert_eq!(found.unused[MAX_HOOKS].why, Why::TooMany);

    // Both hooks and unused entries add (never multiply) against MAX_HOOKS when capping the next group.
    let mut mixed = serde_json::Map::new();
    for i in 0..10 {
        mixed.insert(format!("extra_{i}"), json!(1));
    }
    let first_group = vec![json!({"type": "command", "command": "a"}); 10];
    let second_group = vec![json!({"type": "command", "command": "b"}); 50];
    mixed.insert(
        "hooks".to_owned(),
        json!({"Stop": [{"hooks": first_group}, {"hooks": second_group}]}),
    );
    let found = parse(&Value::Object(mixed).to_string()).unwrap();
    assert_eq!(found.hooks.len(), MAX_HOOKS - 10);
    assert_eq!(found.unused.len(), 11);
    assert_eq!(found.unused[10].why, Why::TooMany);
}

#[test]
fn cp29_file_that_is_no_list_of_hooks_is_guessed_at() {
    for text in [
        "",
        "[]",
        "{}",
        r#"{"hooks":[]}"#,
        r#"{"hooks":{"Stop":{}}}"#,
        r#"{"hooks":{"Stop":[]},"hooks":{}}"#,
        r#"{"hooks":{}} x"#,
    ] {
        assert_eq!(parse(text), Err(NotHooks), "{text}");
    }
    assert_eq!(parse(r#"{"hooks":{}}"#), Ok(Default::default()));
    assert!(NotHooks.to_string().contains("hooks.json"));
}

proptest! {
    /// Whatever is in the file, what the panel draws is what the shell gets.
    #[test]
    fn cp29_shown_command_is_not_the_one_that_runs(command in "\\PC{1,40}", arg in "\\PC{0,40}") {
        let hooks = parse(&one("Stop", json!({}), json!({"command": command}))).unwrap().hooks;
        prop_assume!(!hooks.is_empty());
        prop_assert_eq!(&hooks[0].command, &command);
        let drawn = DisplayText::new(&hooks[0].shown());
        prop_assert_eq!(drawn.as_str(), &command);

        let with = one("Stop", json!({}), json!({"command": command, "args": [arg]}));
        if let [hook] = &parse(&with).unwrap().hooks[..] {
            let drawn = DisplayText::new(&hook.shown());
            prop_assert_eq!(drawn.as_str(), &hook.shown());
            prop_assert_eq!(hook.args.as_deref(), Some(&[arg][..]));
        }
    }
}
