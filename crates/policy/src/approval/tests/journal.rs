//! The journal as text: what survives, what is refused, and what a new process concludes.

use proptest::collection::vec;
use proptest::prelude::{Just, Strategy, any};
use proptest::{prop_assert, prop_assert_eq, prop_oneof, proptest};

use super::*;
use crate::display::quote_visibly;
use crate::recovery::{Unreadable, read};

const FIRST: RequestId = RequestId {
    process: 1,
    number: 1,
};

/// Written by hand from the description of the format, with the checksums from another
/// implementation of FNV-1a.
const GOLDEN: &str = "\
c5df2fe2fac95909 start\t1
975d28561680706b intent\t1\t1\tpush\tgithub.com/owner/name\tmain\t\
0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a\t\
0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b\t32
b4e5c82bfe6a8050 result\t1\t1\tsucceeded
4d48bbcfaa241741 intent\t1\t2\tcommand\tempty\t/bin/sh\t/bin/dash\t\ta b\\nc\\\\d
18fadedb6a3e2931 intent\t1\t3\thost\tnew.example
c5df2ce2fac953f0 start\t2
5b06c52fe2c878ae intent\t2\t1\tcommand\tworkspace\t/bin/echo\t/bin/echo
27acb74f25d34f93 result\t2\t1\taborted
";

fn intent(id: RequestId, action: Action) -> String {
    Record::Intent { id, action }.to_text()
}

fn result(id: RequestId, conclusion: Conclusion) -> String {
    Record::Result { id, conclusion }.to_text()
}

/// The first lines of a new session.
fn first_start() -> String {
    read(b"").unwrap().start()
}

fn unknown(journal: &str) -> Vec<(RequestId, Action)> {
    let state = start(journal);
    state.unknown().clone().into_iter().collect()
}

#[test]
fn cp03_journal_of_an_earlier_build_is_read_differently() {
    let second = RequestId {
        process: 1,
        number: 2,
    };
    let fields = ["empty", "/bin/sh", "/bin/dash", "", "a b\nc\\d"];
    let action = Action::HostCommand(HostCommand::from_fields(&fields).unwrap());
    assert_eq!(unknown(GOLDEN), [(second, action)]);
    let past = read(GOLDEN.as_bytes()).unwrap();
    assert_eq!(past.intact(), GOLDEN.len());
    assert_eq!(past.start(), "c5df2de2fac955a3 start\t3\n");
    let last = RequestId {
        process: 2,
        number: 1,
    };
    for (stop, line) in [
        (
            Stop::Aborted,
            "1c9ebc0898f1079a result\t2\t1\tcut-aborted\n",
        ),
        (
            Stop::Abandoned,
            "b16e0fb3d189ab65 result\t2\t1\tcut-abandoned\n",
        ),
    ] {
        assert_eq!(result(last, Conclusion::Ran(Outcome::Cut(stop))), line);
    }
}

/// The same for a call of an MCP tool, whose arguments have a line feed in a text.
#[test]
fn cp03_journal_of_an_mcp_call_is_read_differently() {
    let fields = [
        "linear",
        "https://mcp.example.com/mcp",
        "create_issue",
        r#"{"title":"a\nb"}"#,
    ];
    let action = Action::McpCall(McpCall::from_fields(fields).unwrap());
    let line = "39748a6e08c2d9f7 intent\t1\t1\tmcp\tlinear\thttps://mcp.example.com/mcp\tcreate_issue\t{\"title\":\"a\\\\nb\"}\n";
    assert_eq!(intent(FIRST, action.clone()), line);
    assert_eq!(unknown(&(first_start() + line)), [(FIRST, action)]);
    // Whoever writes the journal by hand gets no other spelling of the same call through.
    for wrong in [
        ["Linear", "https://mcp.example.com/mcp", "a", "{}"],
        ["linear", "https://MCP.example.com/mcp", "a", "{}"],
        ["linear", "http://mcp.example.com/mcp", "a", "{}"],
        ["linear", "https://mcp.example.com/mcp", "a b", "{}"],
        ["linear", "https://mcp.example.com/mcp", "a", "{ }"],
        ["linear", "https://mcp.example.com/mcp", "a", "[]"],
        [
            "linear",
            "https://mcp.example.com/mcp",
            "a",
            "{\"a\":\"\u{200b}\"}",
        ],
    ] {
        assert_eq!(McpCall::from_fields(wrong), None, "{wrong:?}");
    }
}

#[test]
fn cp03_intent_without_a_result_is_carried_out_again_after_a_restart() {
    let ran = Conclusion::Ran;
    for action in [push("main"), command("test"), call("create_issue")] {
        let begun = first_start() + &intent(FIRST, action.clone());
        assert_eq!(unknown(&begun), [(FIRST, action.clone())]);
        for conclusion in [
            ran(Outcome::Succeeded),
            ran(Outcome::Failed),
            ran(Outcome::Cut(Stop::Aborted)),
            ran(Outcome::Cut(Stop::Abandoned)),
            Conclusion::DidNotRun(Stop::Aborted),
            Conclusion::DidNotRun(Stop::Abandoned),
        ] {
            assert_eq!(unknown(&(begun.clone() + &result(FIRST, conclusion))), []);
        }

        // The new process asks for nothing, and no event about the old request does either.
        let mut state = start(&begun);
        for event in [
            Event::UiAttached(TUI),
            yes(TUI, FIRST),
            Event::IntentRecorded(FIRST),
            finished(FIRST, Outcome::Succeeded),
            Event::ResultRecorded(FIRST),
            Event::AbortRequested(FIRST),
        ] {
            assert_eq!(step(&mut state, event), vec![]);
        }
    }
}

#[test]
fn cp03_push_is_listed_with_another_result_than_it_had() {
    let ran = Conclusion::Ran;
    let mut journal = first_start();
    let conclusions = [
        None,
        Some(ran(Outcome::Succeeded)),
        Some(ran(Outcome::Failed)),
        Some(Conclusion::DidNotRun(Stop::Abandoned)),
    ];
    let id = |number| RequestId { process: 1, number };
    for (number, conclusion) in (1..).zip(conclusions) {
        journal += &intent(id(number), push("main"));
        journal += &conclusion.map_or_else(String::new, |known| result(id(number), known));
    }
    // What is no push is not in the list, and neither is a line that was cut short.
    journal += &intent(id(9), command("test"));
    journal += &intent(id(10), host("new.example"));
    let torn = intent(id(11), push("main"));
    journal += torn.get(..torn.len() - 2).unwrap();
    let found = recovery::pushes(journal.as_bytes()).unwrap();
    let listed: Vec<_> = found.iter().map(|one| (one.id, one.conclusion)).collect();
    let expected: Vec<_> = (1..).map(id).zip(conclusions).collect();
    assert_eq!(listed, expected);
    let Action::Push(expected) = push("main") else {
        panic!("no push");
    };
    assert!(found.iter().all(|one| one.action == expected));
    let Action::HostCommand(expected) = command("test") else {
        panic!("no command");
    };
    let found = recovery::commands(journal.as_bytes()).unwrap();
    let listed: Vec<_> = found.iter().map(|one| (one.id, &one.action)).collect();
    assert_eq!(listed, [(id(9), &expected)]);
    assert!(recovery::pushes(b"not a journal\nat all\n").is_err());
}

#[test]
fn cp07_approved_host_stays_open_after_a_restart() {
    let mut state = start(&(first_start() + &intent(FIRST, host("new.example"))));
    assert!(state.unknown().is_empty());
    let id = ask(&mut state, host("new.example"));
    assert_eq!((id.process, id.number), (2, 1));
}

#[test]
fn cp03_request_id_repeats_after_a_restart() {
    let mut journal = String::new();
    for process in 1..5 {
        let past = read(journal.as_bytes()).unwrap();
        journal += &past.start();
        if process == 3 {
            // A repaired journal holds the start of its process again.
            journal += &past.start();
        }
        let id = ask(&mut recovery::recover(past, &policy()), push("main"));
        assert_eq!((id.process, id.number), (process, 1));
    }
    // There is no number after the last one.
    let text = |process: u64| format!("start\t{process}");
    let line = |body: String| format!("{:016x} {body}\n", fnv1a(body.as_bytes()));
    assert!(read(line(text(u64::MAX - 1)).as_bytes()).is_ok());
    assert!(read(line(text(u64::MAX)).as_bytes()).is_err());
}

/// The reference algorithm, written without looking at the one in `recovery`.
fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash = 14_695_981_039_346_656_037u128;
    for byte in bytes {
        hash ^= u128::from(*byte);
        hash = hash * 1_099_511_628_211 % (1 << 64);
    }
    u64::try_from(hash).unwrap()
}

#[test]
fn cp03_torn_last_record_is_read_or_stops_the_journal() {
    let whole = first_start() + &intent(FIRST, push("main"));
    let last = result(FIRST, Conclusion::Ran(Outcome::Succeeded));
    for length in 0..last.len() {
        let torn = whole.clone() + last.get(..length).unwrap();
        let past = read(torn.as_bytes()).unwrap();
        assert_eq!(past.intact(), whole.len(), "{length} bytes");
        assert_eq!(unknown(&torn), [(FIRST, push("main"))]);
    }
    // The blocks of a write can reach the disk in any order.
    let mut zeros = (whole.clone() + &last).into_bytes();
    zeros
        .get_mut(whole.len()..whole.len() + 20)
        .unwrap()
        .fill(0);
    assert_eq!(read(&zeros).unwrap().intact(), whole.len());
    // One line further there is no excuse.
    zeros.extend(last.into_bytes());
    assert_eq!(read(&zeros), Err(Unreadable { at: whole.len() }));
}

/// The last line was written in full, so it is no leftover of a cut write. To drop it would hide
/// what another build did.
#[test]
fn cp03_whole_last_record_of_an_unknown_kind_is_dropped() {
    let whole = first_start() + &intent(FIRST, push("main"));
    let at = whole.len();
    let body = "intent\t1\t2\ttag\tv1";
    let line = format!("{:016x} {body}\n", fnv1a(body.as_bytes()));
    let journal = whole + &line;
    assert_eq!(read(journal.as_bytes()), Err(Unreadable { at }));
    // Without its line feed, or with a wrong checksum, it can be a cut write.
    let cut = journal.trim_end().to_owned();
    let damaged = journal.replace("tag", "tab");
    for journal in [cut, damaged] {
        assert_eq!(read(journal.as_bytes()).unwrap().intact(), at);
    }
}

/// Each journal has a line that its own writer never puts there.
#[test]
fn cp03_unreadable_record_is_skipped() {
    let start = first_start();
    let second_start = start.clone() + &read(start.as_bytes()).unwrap().start();
    let begun = intent(FIRST, push("main"));
    let done = result(FIRST, Conclusion::Ran(Outcome::Failed));
    let line = |body: &str| format!("{:016x} {body}\n", fnv1a(body.as_bytes()));
    let nobody = RequestId {
        process: 0,
        number: 1,
    };
    let bad = [
        begun.clone(),                           // before any start
        intent(nobody, push("main")),            // a process that never started
        start.clone() + &done,                   // a result without its intent
        start.clone() + &begun + &begun,         // an ID twice
        start.clone() + &begun + &done + &done,  // two results
        start.clone() + &begun + &done + &begun, // an ID again after its result
        second_start.clone() + &begun,           // an ID of a process that is gone
        start.clone() + &begun + &read(start.as_bytes()).unwrap().start() + &done,
        second_start + &start, // a number that is taken
    ];
    for journal in &bad {
        assert!(read(journal.as_bytes()).is_err(), "{journal}");
    }
    let pushed = |bytes: &str| {
        let ids = "0a".repeat(20) + "\t" + &"0b".repeat(20);
        format!("intent\t1\t1\tpush\tgithub.com/owner/name\tmain\t{ids}\t{bytes}")
    };
    // Each of these is damaged or from elsewhere, with a good line behind it.
    for body in [
        "",
        "start",
        "start\t0",
        "start\t01",
        "start\t+1",
        "start\t1\t",
        "start\t-1",
        "begin\t1",
        "intent\t1\t1",
        "intent\t1\t1\ttag\tx",
        &pushed("32").replace("\t32", ""),
        &pushed(""),
        &pushed("032"),
        &pushed("32\t"),
        "intent\t1\t1\tcommand\troot\t/bin/echo\t/bin/echo",
        "intent\t1\t1\tcommand\tempty\t/bin/echo",
        "intent\t1\t1\tcommand\tempty\t/bin/echo\t/bin/echo\ta\\",
        "intent\t1\t1\tcommand\tempty\t/bin/echo\t/bin/echo\ta\\x",
        "intent\t1\t1\tcommand\tempty\t/bin/echo\t/bin/echo\ta\\tb",
        "intent\t1\t1\thost\tNEW.example",
        "intent\t1\t1\thost\tnew.example\tx",
        "intent\t1\t1\thost\t127.0.0.1",
        "result\t1\t1\tunknown",
        "result\t1\t1",
    ] {
        let journal = start.clone() + &line(body) + &begun;
        let at = start.len();
        assert_eq!(read(journal.as_bytes()), Err(Unreadable { at }), "{body}");
    }
    for twin in ["intent\t1\t1\thost\tnew.example", &pushed("32")] {
        let begun_well = start.clone() + &line(twin) + &done;
        assert!(read(begun_well.as_bytes()).is_ok(), "{twin}");
    }
}

fn text() -> impl Strategy<Value = String> {
    prop_oneof![
        "[ -~가-힣\\n]{0,40}",
        "[\\\\tn\\n ]{0,6}",
        Just(String::new()),
    ]
}

fn any_action() -> impl Strategy<Value = Action> {
    let directory = prop_oneof![Just("workspace"), Just("empty")];
    prop_oneof![
        (
            "[a-z]{1,9}/[a-z]{1,9}",
            "[a-z가-힣]{1,9}",
            "[0-9a-f]{40}",
            "[0-9a-f]{40}",
            32..1u64 << 31
        )
            .prop_filter_map("no push", |(name, branch, old, new, bytes)| {
                let (repository, bytes) = (format!("github.com/{name}"), bytes.to_string());
                let push = Push::from_fields([&repository, &branch, &old, &new, &bytes]);
                push.map(Action::Push)
            }),
        ("[ -~]{1,20}", vec(text(), 0..4), directory).prop_map(|(program, given, directory)| {
            let mut fields = vec![directory, "/bin/echo", &program];
            fields.extend(given.iter().map(String::as_str));
            Action::HostCommand(HostCommand::from_fields(&fields).unwrap())
        }),
        "[a-z]{1,8}\\.example".prop_map(|name| host(&name)),
        ("[a-z]{1,8}(-[a-z0-9]{1,8})?", "[A-Za-z0-9_.-]{1,9}", text()).prop_map(
            |(server, tool, text)| {
                let mut arguments = "{\"text\":".to_owned();
                quote_visibly(&text, &mut arguments);
                arguments.push('}');
                let address = format!("https://{server}.example/a");
                let call = McpCall::from_fields([&server, &address, &tool, &arguments]);
                Action::McpCall(call.unwrap())
            }
        ),
    ]
}

/// One session after another: in each, actions and how each of them ended, if it did.
fn sessions() -> impl Strategy<Value = Vec<Vec<(Action, Option<Conclusion>)>>> {
    let conclusion = prop_oneof![
        Just(None),
        Just(Some(Conclusion::Ran(Outcome::Succeeded))),
        Just(Some(Conclusion::Ran(Outcome::Failed))),
        Just(Some(Conclusion::Ran(Outcome::Cut(Stop::Aborted)))),
        Just(Some(Conclusion::DidNotRun(Stop::Aborted))),
        Just(Some(Conclusion::DidNotRun(Stop::Abandoned))),
    ];
    vec(vec((any_action(), conclusion), 0..4), 0..4)
}

/// The lines of these sessions, each with the action that it starts or ends.
type Lines = Vec<(String, Option<(RequestId, Action, bool)>)>;

fn written(sessions: Vec<Vec<(Action, Option<Conclusion>)>>) -> Lines {
    let mut lines: Lines = vec![];
    for (process, actions) in (1..).zip(sessions) {
        let journal: String = lines.iter().map(|(line, _)| line.as_str()).collect();
        lines.push((read(journal.as_bytes()).unwrap().start(), None));
        for (number, (action, conclusion)) in (1..).zip(actions) {
            let id = RequestId { process, number };
            let begun = Some((id, action.clone(), true));
            lines.push((intent(id, action.clone()), begun));
            if let Some(conclusion) = conclusion {
                let done = Some((id, action, false));
                lines.push((result(id, conclusion), done));
            }
        }
    }
    lines
}

proptest! {
    #[test]
    fn cp03_record_changes_on_the_way_through_the_journal(action in any_action()) {
        let journal = first_start() + &intent(FIRST, action.clone());
        prop_assert_eq!(journal.matches('\n').count(), 2);
        let expected = match action {
            Action::OpenHost(_) => vec![],
            Action::Push(_) | Action::HostCommand(_) | Action::McpCall(_) => vec![(FIRST, action)],
        };
        prop_assert_eq!(unknown(&journal), expected);
    }

    #[test]
    fn cp03_journal_cut_anywhere_starts_an_action_again(
        sessions in sessions(),
        cut in any::<proptest::sample::Index>(),
    ) {
        let lines = written(sessions);
        let journal: String = lines.iter().map(|(line, _)| line.as_str()).collect();
        let cut = cut.index(journal.len() + 1);
        let journal = journal.as_bytes().get(..cut).unwrap();
        let past = read(journal).unwrap();

        // What the lines that are whole say, worked out from how they were made.
        let mut expected = BTreeMap::new();
        let mut intact = 0;
        for (line, about) in &lines {
            if intact + line.len() > cut {
                break;
            }
            intact += line.len();
            match about {
                Some((id, action, true)) if !matches!(action, Action::OpenHost(_)) => {
                    expected.insert(*id, action.clone());
                }
                Some((id, _, _)) => { expected.remove(id); }
                None => {}
            }
        }
        prop_assert_eq!(past.intact(), intact);
        let mut state = recovery::recover(past, &policy());
        prop_assert_eq!(state.unknown(), &expected);
        prop_assert_eq!(step(&mut state, Event::UiAttached(TUI)), vec![]);
    }

    /// Damage never turns one record into another. In front of a good line it stops the
    /// journal. In the last line it takes away that line.
    #[test]
    fn cp03_damaged_journal_is_read_as_something_else(
        sessions in sessions(),
        at in any::<proptest::sample::Index>(),
        other in 1..=255u8,
    ) {
        let lines = written(sessions);
        let journal: String = lines.iter().map(|(line, _)| line.as_str()).collect();
        if !journal.is_empty() {
            let mut damaged = journal.clone().into_bytes();
            let at = at.index(damaged.len());
            *damaged.get_mut(at).unwrap() ^= other;
            if let Ok(past) = read(&damaged) {
                let intact = journal.get(..past.intact());
                prop_assert!(intact.is_some_and(|text| text.is_empty() || text.ends_with('\n')));
                prop_assert!(past.intact() <= at, "read the damaged byte");
                let good = read(journal.as_bytes().get(..past.intact()).unwrap());
                prop_assert_eq!(Ok(past), good);
            }
        }
    }
}
