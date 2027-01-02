use piecrust_core::Text;
use piecrust_protocol::SessionEntry;
use piecrust_protocol::approval::{Directory, What, command_line};

#[test]
fn cp12_session_has_another_title_than_its_name() {
    let titled = |name: Option<&str>, prompt: &str| {
        let entry = SessionEntry {
            id: "0000000000000001".parse().unwrap(),
            workspace: Text::new("/work"),
            branch: None,
            last_used: 0,
            first_prompt: Text::new(prompt),
            name: name.map(Text::new),
            running: false,
            approvals: 0,
            part: None,
        };
        entry.title().into_owned()
    };
    assert_eq!(titled(Some("이름"), "첫 메시지"), "이름");
    assert_eq!(titled(None, "\n  \n첫 줄\n둘째 줄"), "첫 줄");
    assert_eq!(titled(None, " \n"), "");
}

#[test]
fn cp01_request_reads_like_another_one_in_one_line() {
    let line = |program: &str, arguments: &[&str]| {
        let arguments: Vec<String> = arguments.iter().map(|one| (*one).to_owned()).collect();
        command_line(program, &arguments)
    };
    assert_eq!(line("/bin/ls", &[]), "/bin/ls");
    // Each argument that could read as two, or as none, has its borders.
    assert_eq!(
        line("docker", &["run", "", "a b", "c\nd", "\"", "'", "e\\f"]),
        r#"docker run "" "a b" "c\nd" "\"" "'" "e\\f""#
    );

    let short = |arguments: Vec<String>| {
        What::Command {
            program: "p".into(),
            real: None,
            arguments,
            directory: Directory::Empty,
        }
        .in_short()
    };
    // 160 characters in all are shown whole, and one more is marked as cut.
    let whole = "가".repeat(158);
    assert_eq!(
        short(vec![whole.clone()]),
        format!("호스트 명령 · p {whole}")
    );
    assert_eq!(
        short(vec![format!("{whole}나")]),
        format!("호스트 명령 · p {whole}…")
    );
    let push = What::Push {
        repository: "github.com/a/b".into(),
        branch: "main".into(),
        old: None,
        new: "0".repeat(40),
        bytes: 1,
    };
    assert_eq!(push.in_short(), "git push · main · github.com/a/b");
    assert_eq!(What::Host("x.dev".into()).in_short(), "도메인 · x.dev");
}
