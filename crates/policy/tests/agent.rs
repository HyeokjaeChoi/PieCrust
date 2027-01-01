//! CP-04 and CP-05: a file with an agent of the user's is read right or not at all. What is
//! misread would give a model tools that the user has not written down.

use piecrust_policy::agent::{Agent, read};

fn agent(head: &str) -> Result<Agent, String> {
    read("file-name", &format!("---\n{head}\n---\n\nDo it.\n"))
}

#[expect(clippy::unwrap_used, reason = "a test may panic")]
fn tools(head: &str) -> (Vec<&'static str>, usize) {
    let agent = agent(&format!("description: d\n{head}")).unwrap();
    (agent.tools, agent.without.len())
}

#[test]
fn cp04_agent_gets_a_tool_that_its_file_does_not_name() {
    let reading = vec!["read", "ls", "grep", "find"];
    for (head, expected, said) in [
        // To forget the line gives nothing that changes files.
        ("", reading.clone(), 0),
        ("tools:", vec![], 0),
        ("tools: []", vec![], 0),
        ("tools: Read", vec!["read"], 0),
        ("tools: read,  Glob , LS", vec!["read", "find", "ls"], 0),
        (
            "tools: [Read, \"Bash\", 'Edit']",
            vec!["read", "bash", "edit"],
            0,
        ),
        ("tools: \"Read, Write\"", vec!["read", "write"], 0),
        (
            "tools:\n  - Read\n  - \"WebSearch\"",
            vec!["read", "web_search"],
            0,
        ),
        ("tools:\n- Grep\n- Grep", vec!["grep"], 0),
        // What starts others, asks the user or leaves the sandbox is no tool of an agent.
        (
            "tools: Task, Agent, run_agent, explore, advice, ask_user, host_command, job_start, \
             remember, mcp__a__b, codemode, *",
            vec![],
            1,
        ),
        // A part of a tool is not the whole of it.
        ("tools: Read, Bash(git diff:*)", vec!["read"], 1),
        ("disallowedTools: Grep", vec!["read", "ls", "find"], 0),
        (
            "tools: Read, Bash, Edit\ndisallowedTools: bash",
            vec!["read", "edit"],
            0,
        ),
        (
            "tools: Read, Bash\ndisallowedTools: Bash(rm:*)",
            vec!["read"],
            0,
        ),
        (
            "tools: Read, Bash\ndisallowedTools:\n  - Bash",
            vec!["read"],
            0,
        ),
        // One that closes nothing is said.
        (
            "tools: Read, Bash\ndisallowedTools: Bahs",
            vec!["read", "bash"],
            1,
        ),
        ("disallowed-tools: Read", reading.clone(), 1),
        (
            "permissionMode: bypassPermissions\ntools: Read",
            vec!["read"],
            1,
        ),
    ] {
        assert_eq!(tools(head), (expected, said), "{head}");
    }
}

#[test]
fn cp04_agent_that_changes_files_is_taken_for_one_that_reads() {
    for (tool, changes) in [
        ("Read", false),
        ("LS", false),
        ("Grep", false),
        ("Glob", false),
        ("WebSearch", false),
        ("Bash", true),
        ("Edit", true),
        ("Write", true),
    ] {
        let agent = agent(&format!("description: d\ntools: Read, {tool}")).unwrap();
        assert_eq!(agent.changes(), changes, "{tool}");
    }
}

#[test]
fn cp05_agent_is_read_in_part_or_in_another_way_than_it_is_written() {
    let whole = read(
        "file-name",
        "\u{feff}---\r\n# mine\r\nname: 검토자-1\r\ndescription: \"Says \\\"no\\\":\\n often\"\r\n\r\n\
         model: anthropic/claude-haiku-4-5\r\ntools: Read\r\n---\r\n\r\nOne.\r\n---\r\nTwo.\r\n",
    );
    let whole = whole.unwrap();
    let model = whole.model.as_ref().map(|(maker, id)| (maker.id, &**id));
    assert_eq!(
        (&*whole.name, model),
        ("검토자-1", Some(("anthropic", "claude-haiku-4-5")))
    );
    assert_eq!(whole.about, "Says \"no\":\n often");
    // A line in the text ends nothing.
    assert_eq!(whole.prompt, "One.\r\n---\r\nTwo.");

    // A `#` that begins no comment stays, and so does one inside quotes.
    let plain = agent("description: When to: 'use' C# now\nmodel: inherit").unwrap();
    assert_eq!((&*plain.name, plain.model), ("file-name", None));
    assert_eq!(plain.about, "When to: 'use' C# now");
    let quoted = agent("description: \"issue #1\"\n# a line of its own").unwrap();
    assert_eq!(quoted.about, "issue #1");

    // Exactly at a limit is still within it.
    let (name, about) = ("가".repeat(64), "가".repeat(2_000));
    let most = agent(&format!("name: {name}\ndescription: {about}")).unwrap();
    assert_eq!((most.name, most.about), (name, about));
    let tab = agent("description: \"a\\tb\\\\c\\/d\"").unwrap();
    assert_eq!(tab.about, "a\tb\\c/d");
    // A file that is only called `.md` gives no name.
    let nameless = read("", "---\ndescription: d\n---\nDo it.\n");
    assert!(nameless.is_err_and(|why| why.contains("이름")));

    let long = format!("description: {}", "가".repeat(2_001));
    let long_name = format!("description: d\nname: {}", "a".repeat(65));
    for (head, why) in [
        ("name: a", "description"),
        ("description:", "description"),
        (&*long, "2000자"),
        (&*long_name, "64자"),
        // Only tools are written as a list.
        ("description:\n  - a", "한 줄"),
        ("name:\n- a\ndescription: d", "한 줄"),
        ("description: '", "한 줄"),
        // What stands in a comment gives no tool and takes none away.
        (
            "description: d\ntools: Read, Grep # not Bash, Edit, Write",
            "`#`",
        ),
        ("description: d\ntools: Read # later: , Bash", "`#`"),
        ("description: d\ntools: Read\t# , Bash", "`#`"),
        ("description: d\ntools: [Read] # , Bash", "`#`"),
        ("description: d\ntools: # , Bash", "`#`"),
        ("description: d\ntools:\n  - Read # , Bash", "`#`"),
        ("description: d\ntools:\n- Read\n  # , Bash", "`#`"),
        ("description: d\ndisallowedTools: Bash # , Read", "`#`"),
        ("description: d\ndisallowedTools:\n  - Bash # , Read", "`#`"),
        ("description: d # e", "`#`"),
        ("description: d\ntools: 'Read' # , 'Bash'", "한 줄"),
        ("description: d\ntools: \"Read\" # , \"Bash\"", "한 줄"),
        ("description: d\ntools:\n  - 'Read' # , 'Bash'", "한 줄"),
        ("description: 'open", "한 줄"),
        ("description: >-\n  folded", "한 줄"),
        ("description: |\n  many", "한 줄"),
        ("description: >", "한 줄"),
        ("description: one\n  goes on", "한 줄"),
        ("description: \"open", "한 줄"),
        ("description: \"", "한 줄"),
        ("description: \"a\\x41\"", "한 줄"),
        ("description: \"a\" b\"", "한 줄"),
        ("description: d\ntools: {Read: true}", "한 줄"),
        ("description: d\ntools: Read\n  - Bash", "한 줄"),
        ("description: d\ntools:\n  Read", "한 줄"),
        ("description: d\ndescription: e", "두 번"),
        ("description: d\ntools: Read\ntools: Bash", "두 번"),
        ("description: d\n  tools: Read\nx", "한 줄"),
        ("description: d\nno key", "읽을 수 없습니다"),
        ("description: d\nname: two words", "이름"),
        ("description: d\nname: a/b", "이름"),
        ("description: d\nname: a\u{202e}b", "이름"),
        ("description: d\nname: a\u{3164}b", "이름"),
        ("description: d\nname: a\u{ffa0}b", "이름"),
        ("description: d\nmodel: opus", "opus"),
        ("description: d\nmodel: claude-opus-9", "claude-opus-9"),
        // The name of one maker before the model of another.
        ("description: d\nmodel: anthropic/MiniMax-M4", "MiniMax-M4"),
        ("description: d\nmodel: openai/gpt-x", "gpt-x"),
    ] {
        let refused = agent(head);
        assert!(
            refused.as_ref().is_err_and(|said| said.contains(why)),
            "{head}: {refused:?}"
        );
    }
    for text in [
        "",
        "Do it.",
        "---\ndescription: d\n",
        " ---\ndescription: d\n---\nx",
    ] {
        assert!(
            read("a", text).is_err_and(|why| why.contains("머리말")),
            "{text}"
        );
    }
    let empty = read("a", "---\ndescription: d\n---\n\n");
    assert!(empty.is_err_and(|why| why.contains("지시")));
}
