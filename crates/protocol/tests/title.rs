use piecrust_core::Text;
use piecrust_protocol::SessionEntry;

#[test]
fn cp12_session_has_another_title_than_its_name() {
    let titled = |name: Option<&str>, prompt: &str| {
        let entry = SessionEntry {
            id: "0000000000000001".parse().unwrap(),
            workspace: Text::new("/work"),
            last_used: 0,
            first_prompt: Text::new(prompt),
            name: name.map(Text::new),
            running: false,
            approvals: 0,
        };
        entry.title().to_owned()
    };
    assert_eq!(titled(Some("이름"), "첫 메시지"), "이름");
    assert_eq!(titled(None, "\n  \n첫 줄\n둘째 줄"), "첫 줄");
    assert_eq!(titled(None, " \n"), "");
}
