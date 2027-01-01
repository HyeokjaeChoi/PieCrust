//! CP-29: of a plugin only what is understood is used, the rest is named, and nothing outside its
//! folder is meant by it.

use piecrust_policy::plugin::{Files, MAX_LEFT, MAX_TEXT, NotPlugin, Paths, Plugin, filled, read};
use proptest::{prop_assert, prop_assert_eq, proptest};
use serde_json::{Value, json};

const MANIFEST: &str = ".claude-plugin/plugin.json";

fn of<'a>(files: &'a [(&'a str, String)]) -> Files<'a> {
    let files = files.iter();
    files.map(|(path, text)| (*path, text.as_bytes())).collect()
}

#[expect(clippy::expect_used, reason = "a test may panic")]
fn found(files: &[(&str, String)]) -> Plugin {
    read(&of(files), "of-the-folder").expect("a plugin")
}

/// A plugin with these fields in its manifest, and these files that hold `x`.
fn with(fields: Value, files: &[&str]) -> Plugin {
    let mut manifest = json!({"name": "p"});
    for (field, value) in fields.as_object().into_iter().flatten() {
        manifest[field] = value.clone();
    }
    let mut all = vec![(MANIFEST, manifest.to_string())];
    all.extend(files.iter().map(|path| (*path, "x".to_owned())));
    found(&all)
}

fn skills(plugin: &Plugin) -> Vec<(&str, &str)> {
    let skills = plugin.skills.iter();
    skills.map(|it| (&*it.name, &*it.folder)).collect()
}

fn commands(plugin: &Plugin) -> Vec<(&str, &str)> {
    let commands = plugin.commands.iter();
    commands.map(|it| (&*it.name, &*it.path)).collect()
}

fn servers(plugin: &Plugin) -> Vec<(&str, String)> {
    let servers = plugin.servers.iter();
    servers.map(|it| (it.name.as_str(), it.shown())).collect()
}

fn hook(command: &str) -> Value {
    json!({"Stop": [{"hooks": [{"type": "command", "command": command}]}]})
}

fn hook_file(command: &str) -> String {
    json!({"hooks": hook(command)}).to_string()
}

fn hooks(plugin: &Plugin) -> Vec<&str> {
    plugin.hooks.iter().map(|it| &*it.command).collect()
}

#[test]
fn cp29_part_of_a_plugin_is_lost_or_found_elsewhere() {
    let server = json!({"mcpServers": {"docs": {"command": "node", "args": ["a b"]}}});
    let plugin = found(&[
        (MANIFEST, r#"{"name":"p","version":"1.2"}"#.to_owned()),
        ("skills/one/SKILL.md", "---\nname: first\n---\n".to_owned()),
        ("skills/two/SKILL.md", "no head".to_owned()),
        ("skills/two/deep/SKILL.md", "part of two".to_owned()),
        ("skills/none/README.md", "x".to_owned()),
        ("skills-of-others/three/SKILL.md", "x".to_owned()),
        ("commands/go.md", "x".to_owned()),
        ("commands/notes.txt", "x".to_owned()),
        ("hooks/hooks.json", hook_file("a")),
        (".mcp.json", server.to_string()),
        (
            "SKILL.md",
            "not a skill, there is a folder of them".to_owned(),
        ),
    ]);
    assert_eq!(plugin.name.as_str(), "p");
    assert_eq!(plugin.version.as_deref(), Some("1.2"));
    assert_eq!(
        skills(&plugin),
        [("first", "skills/one"), ("two", "skills/two")]
    );
    assert_eq!(plugin.skills[0].head(), "skills/one/SKILL.md");
    assert_eq!(commands(&plugin), [("go", "commands/go.md")]);
    assert_eq!(hooks(&plugin), ["a"]);
    assert_eq!(servers(&plugin), [("docs", r#""node" "a b""#.to_owned())]);
    assert_eq!(plugin.unused, [""; 0]);

    // Without a manifest the folder gives the name, and one skill can be all of it.
    let plugin = found(&[("SKILL.md", "x".to_owned())]);
    assert_eq!(skills(&plugin), [("of-the-folder", "")]);
    assert_eq!(plugin.skills[0].head(), "SKILL.md");
    assert_eq!(plugin.version, None);
}

#[test]
fn cp29_place_that_a_manifest_names_is_read_otherwise_than_meant() {
    // Skills are added, each once.
    let plugin = with(
        json!({"skills": ["./more/", "./skills/a", "."]}),
        &[
            "skills/a/SKILL.md",
            "more/b/SKILL.md",
            "more/c/d/SKILL.md",
            "SKILL.md",
        ],
    );
    assert_eq!(
        skills(&plugin),
        [("a", "skills/a"), ("b", "more/b"), ("p", "")]
    );
    // Commands take the place of the default.
    let plugin = with(
        json!({"commands": ["./x/one.md", "./y"]}),
        &["commands/not.md", "x/one.md", "x/two.md", "y/three.md"],
    );
    assert_eq!(
        commands(&plugin),
        [("one", "x/one.md"), ("three", "y/three.md")]
    );
    assert_eq!(plugin.unused.len(), 1);
    assert!(plugin.unused[0].starts_with("\"commands\""));
    let plugin = with(json!({"commands": "./commands"}), &["commands/a.md"]);
    assert_eq!(commands(&plugin), [("a", "commands/a.md")]);

    // Hooks and servers come together, a file once, and the later server of a name counts.
    let manifest = json!({
        "name": "p",
        "hooks": ["./hooks/hooks.json", "./b.json", hook("c")],
        "mcpServers": ["./.mcp.json", "./s.json", {"x": {"command": "third"}}],
    });
    let plugin = found(&[
        (MANIFEST, manifest.to_string()),
        ("hooks/hooks.json", hook_file("a")),
        ("b.json", hook_file("b")),
        (
            ".mcp.json",
            json!({"x": {"command": "1"}, "y": {"command": "1"}}).to_string(),
        ),
        (
            "s.json",
            json!({"mcpServers": {"x": {"command": "2"}}}).to_string(),
        ),
    ]);
    assert_eq!(hooks(&plugin), ["a", "b", "c"]);
    assert_eq!(
        servers(&plugin),
        [("y", "\"1\"".to_owned()), ("x", "\"third\"".to_owned())]
    );
    assert_eq!(plugin.unused, [""; 0]);

    // A manifest pointing at the plugin root finds skills directly below it.
    let root_skills = with(json!({"skills": "."}), &["a/SKILL.md"]);
    assert_eq!(skills(&root_skills), [("a", "a")]);
    assert_eq!(root_skills.unused, [""; 0]);

    // Declaring `.mcp.json` again does not read or report its bad server twice.
    let dup = found(&[
        (
            MANIFEST,
            json!({"name": "p", "mcpServers": "./.mcp.json"}).to_string(),
        ),
        (".mcp.json", json!({"a": {"command": ""}}).to_string()),
    ]);
    assert_eq!(dup.unused.len(), 1, "{:?}", dup.unused);

    // Unknown top-level keys in hook files and server files (and non-object mcpServers) are named.
    let bad_hook = found(&[
        (MANIFEST, json!({"name": "p"}).to_string()),
        (
            "hooks/hooks.json",
            json!({"extra": 1, "hooks": hook("a")}).to_string(),
        ),
    ]);
    assert!(
        bad_hook.unused.iter().any(|why| why.contains("\"extra\"")),
        "{:?}",
        bad_hook.unused
    );
    let bad_srv = found(&[
        (MANIFEST, json!({"name": "p"}).to_string()),
        (".mcp.json", json!({"mcpServers": []}).to_string()),
    ]);
    assert!(
        bad_srv
            .unused
            .iter()
            .any(|why| why.contains("JSON 객체가 아닙니다")),
        "{:?}",
        bad_srv.unused
    );
    let sibling_srv = found(&[
        (MANIFEST, json!({"name": "p"}).to_string()),
        (
            ".mcp.json",
            json!({"mcpServers": {"a": {"command": "x"}}, "extra": 1}).to_string(),
        ),
    ]);
    assert!(
        sibling_srv
            .unused
            .iter()
            .any(|why| why.contains("\"extra\"")),
        "{:?}",
        sibling_srv.unused
    );
    let net = with(json!({"network": {"allow": ["example.com"]}}), &[]);
    assert!(
        net.unused.iter().any(|why| why.contains("network")),
        "{:?}",
        net.unused
    );
}

#[test]
fn cp29_path_of_a_plugin_leads_out_of_its_folder() {
    let files = ["skills/a/SKILL.md", "b/SKILL.md", "c.md"];
    for path in [
        "../b",
        "./../b",
        "./x/../b",
        "/b",
        "b",
        "./b//",
        ".//b",
        "./b/.",
        "~/b",
        "./x\\..\\b",
        "",
        "..",
    ] {
        for field in ["skills", "commands", "hooks", "mcpServers"] {
            let plugin = with(json!({field: [path]}), &files);
            let read = (
                plugin.commands.len(),
                plugin.hooks.len(),
                plugin.servers.len(),
            );
            assert_eq!(read, (0, 0, 0), "{field} {path}");
            assert_eq!(skills(&plugin), [("a", "skills/a")], "{field} {path}");
            assert_eq!(plugin.unused.len(), 1, "{field} {path}");
            assert!(plugin.unused[0].contains("이 폴더 안을"), "{field} {path}");
        }
    }
    let plugin = with(json!({"skills": "./b"}), &files);
    assert_eq!(skills(&plugin), [("a", "skills/a"), ("b", "b")]);
}

#[test]
fn cp29_unused_part_of_a_plugin_is_not_named() {
    let one = |plugin: Plugin, word: &str| {
        assert_eq!(plugin.unused.len(), 1, "{word}: {:?}", plugin.unused);
        assert!(plugin.unused[0].contains(word), "{:?}", plugin.unused);
    };
    // They change nothing of what it does.
    let words = json!({"$schema": "x", "description": "x", "author": {}, "license": "x",
        "keywords": [], "homepage": "x", "defaultEnabled": false, "displayName": "x"});
    assert_eq!(with(words, &[]).unused, [""; 0]);
    for field in [
        "agents",
        "userConfig",
        "dependencies",
        "lspServers",
        "later",
    ] {
        one(with(json!({field: "./x"}), &["x"]), field);
    }
    for part in [
        "agents/a.md",
        "bin/run",
        ".lsp.json",
        "output-styles/a.md",
        "monitors/monitors.json",
        "themes/a.json",
        "workflows/a.js",
    ] {
        one(with(json!({}), &[part]), part.split('/').next().unwrap());
    }
    // A name that only begins like one of them.
    assert_eq!(with(json!({}), &["agents.md", "binary/x"]).unused, [""; 0]);
    for version in [
        json!(1),
        json!("a\nb"),
        json!("\u{202e}"),
        json!("1".repeat(65)),
    ] {
        let plugin = with(json!({"version": version}), &[]);
        assert_eq!(plugin.version, None);
        one(plugin, "version");
    }
    let longest = "1".repeat(64);
    let plugin = with(json!({"version": longest}), &[]);
    assert_eq!(plugin.version, Some(longest));

    one(with(json!({"skills": "./gone"}), &[]), "gone");
    one(with(json!({"commands": "./gone"}), &[]), "gone");
    one(with(json!({"hooks": "./gone.json"}), &[]), "gone.json");
    one(with(json!({"mcpServers": "./gone.json"}), &[]), "gone.json");
    for field in ["skills", "commands", "hooks", "mcpServers"] {
        one(with(json!({field: [1]}), &[]), field);
    }
    one(
        with(json!({"commands": {"a": {"source": "./a.md"}}}), &["a.md"]),
        "commands",
    );
    one(with(json!({"hooks": {"Stop": 1}}), &[]), "hooks");
    one(with(json!({}), &["hooks/hooks.json"]), "hooks/hooks.json");
    one(with(json!({}), &[".mcp.json"]), ".mcp.json");
    one(with(json!({}), &["commands/a/b.md"]), "commands/a/b.md");
    one(with(json!({}), &["commands/a b.md"]), "a b.md");
    one(with(json!({}), &["commands/.md"]), "commands/.md");
    one(with(json!({"commands": "./a.txt"}), &["a.txt"]), "a.txt");
    one(with(json!({"hooks": {"Other": [{}]}}), &[]), "훅 \"Other\"");
    let settings = json!({"hooks": hook("x ${user_config.key}")});
    one(with(settings, &[]), "user_config");

    // What the model would get is a text of a size that a person can read.
    let texts = [
        ("x".repeat(MAX_TEXT), true),
        ("x".repeat(MAX_TEXT + 1), false),
        ("a\0b".to_owned(), false),
    ];
    for (text, fits) in texts {
        let files = [("commands/a.md", text.clone()), ("skills/s/SKILL.md", text)];
        let plugin = found(&files);
        let used = (
            plugin.commands.len(),
            plugin.skills.len(),
            plugin.unused.len(),
        );
        assert_eq!(used, if fits { (1, 1, 0) } else { (0, 0, 2) });
    }
    let mut files = Files::new();
    files.insert("commands/a.md", b"\xff");
    let plugin = read(&files, "p").unwrap();
    one(plugin, "commands/a.md");
    let hidden = "---\nname: \u{202e}x\n---\n".to_owned();
    one(found(&[("skills/s/SKILL.md", hidden)]), "skills/s");
}

#[test]
fn cp29_server_of_a_plugin_is_used_otherwise_than_shown() {
    let server = |name: &str, server: Value| with(json!({"mcpServers": {name: server}}), &[]);
    let plugin = server(
        "a",
        json!({"type": "stdio", "command": "${CLAUDE_PLUGIN_ROOT}/x", "args": [], "env": {}}),
    );
    assert_eq!(plugin.unused, [""; 0]);
    assert_eq!(plugin.servers[0].command, ["${CLAUDE_PLUGIN_ROOT}/x"]);
    let long = "x".repeat(4 << 10);
    for (name, given, word) in [
        ("A", json!({"command": "x"}), "이름은"),
        (
            "a",
            json!({"url": "https://a.example/mcp"}),
            "https://a.example/mcp",
        ),
        ("a", json!({"command": "x", "url": "https://a"}), "mcp.toml"),
        (
            "a",
            json!({"command": "x", "env": {"KEY": "1"}}),
            "환경 변수(env)",
        ),
        ("a", json!({"command": "x", "env": 1}), "환경 변수(env)"),
        ("a", json!({"command": "x", "cwd": "/"}), "cwd"),
        (
            "a",
            json!({"command": "x", "type": "http"}),
            "칸의 값이 틀렸습니다",
        ),
        ("a", json!({"command": ""}), "칸의 값이 틀렸습니다"),
        (
            "a",
            json!({"command": "x", "args": "y"}),
            "칸의 값이 틀렸습니다",
        ),
        (
            "a",
            json!({"command": "x", "args": [1]}),
            "칸의 값이 틀렸습니다",
        ),
        ("a", json!({"args": ["x"]}), "command"),
        ("a", json!(1), "command"),
        ("a", json!({"command": "~/x"}), "~"),
        ("a", json!({"command": "x", "args": ["${HOME}"]}), "변수"),
        ("a", json!({"command": "x", "args": ["\u{202e}"]}), "글자"),
        ("a", json!({"command": "x", "args": [long]}), "길어"),
        ("a", json!({"command": "x", "args": vec!["y"; 64]}), "길어"),
    ] {
        let plugin = server(name, given.clone());
        assert_eq!(plugin.servers, [], "{given}");
        assert_eq!(plugin.unused.len(), 1, "{given}");
        assert!(plugin.unused[0].contains(word), "{:?}", plugin.unused);
    }
    let most = server("a", json!({"command": "x", "args": vec!["y"; 63]}));
    assert_eq!(most.servers.len(), 1);
    let many = |count: usize| {
        let each = (0..count).map(|at| (format!("s{at}"), json!({"command": "x"})));
        let each: serde_json::Map<_, _> = each.collect();
        let plugin = with(json!({"mcpServers": each}), &[]);
        (plugin.servers.len(), plugin.unused.len())
    };
    assert_eq!([many(16), many(18)], [(16, 0), (16, 2)]);
}

#[test]
fn cp29_folder_that_is_no_plugin_is_guessed_at() {
    let refused = |files: &[(&str, String)], folder: &str| read(&of(files), folder).unwrap_err();
    assert_eq!(refused(&[], "p"), NotPlugin::Nothing);
    assert_eq!(
        refused(&[("README.md", "x".to_owned())], "p"),
        NotPlugin::Nothing
    );
    for text in ["", "[]", "{", r#"{"name":"a","name":"b"}"#] {
        let refused = refused(&[(MANIFEST, text.to_owned())], "p");
        assert_eq!(refused, NotPlugin::Manifest(MANIFEST), "{text}");
    }
    for name in [
        "",
        "A",
        "a b",
        "a--b",
        "-a",
        "a-",
        "..",
        "a/b",
        "é",
        "mine",
        &"a".repeat(65),
    ] {
        let of_manifest = refused(&[(MANIFEST, json!({"name": name}).to_string())], "p");
        assert_eq!(of_manifest, NotPlugin::Name(name.to_owned()));
        let of_folder = refused(&[("SKILL.md", "x".to_owned())], name);
        assert_eq!(of_folder, NotPlugin::Name(name.to_owned()));
        assert!(of_folder.to_string().contains("소문자"));
    }
    for manifest in ["{}", r#"{"name":1}"#] {
        let files = [(MANIFEST, manifest.to_owned())];
        assert_eq!(refused(&files, "p"), NotPlugin::Name(String::new()));
    }
    for name in ["a", "a-b_c.9", &"a".repeat(64)] {
        let plugin = found(&[(MANIFEST, json!({"name": name}).to_string())]);
        assert_eq!(plugin.name.to_string(), name);
    }
}

#[test]
fn cp29_plugin_of_another_format_is_read_as_this_one() {
    let files = |first: &'static str| {
        vec![
            (first, r#"{"name":"p","version":"2","later":1}"#.to_owned()),
            ("skills/a/SKILL.md", "x".to_owned()),
            ("commands/c.md", "x".to_owned()),
            ("hooks/hooks.json", hook_file("h")),
            ("hooks.json", "x".to_owned()),
            ("mcp.json", "x".to_owned()),
            (".mcp.json", json!({"s": {"command": "x"}}).to_string()),
        ]
    };
    let plugin = found(&files("plugin.json"));
    assert_eq!(plugin.version.as_deref(), Some("2"));
    assert_eq!(skills(&plugin), [("a", "skills/a")]);
    let read = (
        plugin.commands.len(),
        plugin.hooks.len(),
        plugin.servers.len(),
    );
    assert_eq!(read, (0, 0, 0));
    assert_eq!(plugin.unused.len(), 5, "{:?}", plugin.unused);
    // With both it is one of Claude Code.
    let mut both = files("plugin.json");
    both.push((MANIFEST, r#"{"name":"q"}"#.to_owned()));
    let plugin = found(&both);
    assert_eq!((plugin.name.as_str(), hooks(&plugin)), ("q", vec!["h"]));
}

/// A list of any length is no longer than what somebody reads, and says how much is not named.
#[test]
fn cp29_parts_of_a_plugin_that_are_not_used_have_no_end() {
    let unused = |count: usize| {
        let fields: Vec<String> = (0..count).map(|at| format!(r#""x{at}": 1"#)).collect();
        let servers = format!(r#"{{"mcpServers": {{}}, {}}}"#, fields.join(", "));
        found(&[
            (MANIFEST, r#"{"name":"q"}"#.to_owned()),
            (".mcp.json", servers),
        ])
        .unused
    };
    let whole = unused(MAX_LEFT);
    assert_eq!(whole.len(), MAX_LEFT);
    assert!(whole.iter().all(|why| why.contains("칸을 따르지 못합니다")));
    let more = unused(MAX_LEFT + 44);
    assert_eq!(more[..MAX_LEFT], whole);
    assert_eq!(more[MAX_LEFT..], ["그 밖에 44개도 쓰지 않습니다"]);
}

#[test]
fn cp29_path_in_the_words_of_a_plugin_is_put_in_wrong() {
    let paths = Paths {
        root: "/r",
        data: "${CLAUDE_PLUGIN_ROOT}",
        project: "/p",
    };
    let words = "${CLAUDE_PLUGIN_ROOT}/a ${CLAUDE_PLUGIN_DATA} ${CLAUDE_PROJECT_DIR}${X} ${";
    assert_eq!(filled(words, paths), "/r/a ${CLAUDE_PLUGIN_ROOT} /p${X} ${");
    assert_eq!(
        filled("$CLAUDE_PLUGIN_ROOT}", paths),
        "$CLAUDE_PLUGIN_ROOT}"
    );
}

proptest! {
    /// Whatever is written there, every path that a session gets is one of the files that were
    /// read, and every command is drawn as it runs.
    #[test]
    fn cp29_plugin_means_a_file_that_is_not_its_own(
        paths in proptest::collection::vec("(\\./|\\.\\./|/)?[ab.]{1,2}(/[ab.]{1,2}){0,2}", 0..4),
        argument in "\\PC{0,20}",
    ) {
        let manifest = json!({
            "name": "p", "skills": paths, "commands": paths, "hooks": paths,
            "mcpServers": {"s": {"command": "x", "args": [argument]}},
        });
        let files = [
            (MANIFEST, manifest.to_string()),
            ("a/SKILL.md", "x".to_owned()),
            ("a/b/SKILL.md", "x".to_owned()),
            ("b/a.md", "x".to_owned()),
        ];
        let files = of(&files);
        let plugin = read(&files, "p").unwrap();
        for skill in &plugin.skills {
            prop_assert!(files.contains_key(skill.head().as_str()));
        }
        for command in &plugin.commands {
            prop_assert!(files.contains_key(command.path.as_str()));
        }
        for server in &plugin.servers {
            prop_assert_eq!(&server.command[1], &argument);
            let drawn = piecrust_policy::display::DisplayText::new(&server.shown());
            prop_assert_eq!(drawn.as_str(), &server.shown());
        }
    }
}
