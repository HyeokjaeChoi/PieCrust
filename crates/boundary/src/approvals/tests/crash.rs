//! Session processes that die, or whose disk takes no more. Each test starts itself once more as
//! a child process, which finds its directory in `CHILD` and holds the session. GitHub, git and
//! the repositories stay with the test.

use std::io::{self, BufRead, BufReader};
use std::process::{Child, ChildStdin, ChildStdout};

use piecrust_policy::host_command::HostCommand;
use piecrust_policy::push::Push;
use piecrust_policy::recovery::Record;

use super::*;

const CHILD: &str = "PIECRUST_TEST_APPROVALS_CHILD";

#[expect(clippy::disallowed_methods, reason = "tells the child from the test")]
fn child() -> Option<PathBuf> {
    std::env::var_os(CHILD).map(PathBuf::from)
}

/// A session process with one UI. It says every event, and does what it is told: `approve` the
/// question on the screen, or `hold` the journal.
async fn session(directory: PathBuf) {
    let github = fs::read_to_string(directory.join("github")).unwrap();
    let root = fs::read(directory.join("root")).unwrap();
    let (questions, asked) = mpsc::channel(4);
    let github = (github.parse().unwrap(), &root[..]);
    let session = start(&directory, github, questions, asked, there(), WAIT).await;
    let mut ui = session.approvals.attach().await;
    let say = |what: String| writeln!(io::stdout(), "\nchild: {what}").unwrap();
    let (tell, mut told) = mpsc::channel(4);
    thread::spawn(move || {
        for line in io::stdin().lines().map(Result::unwrap) {
            tell.blocking_send(line).unwrap();
        }
    });
    say("ready".to_owned());
    let (mut on_screen, mut held) = (None, None);
    loop {
        tokio::select! {
            event = ui.next() => {
                let event = event.unwrap();
                say(format!("{event:?}"));
                if let Event::Asked(question) = event {
                    on_screen = Some(question);
                }
            }
            line = told.recv() => match line.as_deref() {
                Some("approve") => {
                    let question = on_screen.take().unwrap();
                    ui.answer(question.id, question.unknown, Answer::Approve).await;
                }
                Some("hold") => {
                    held = Some(hold(&session.journal));
                    say("held".to_owned());
                }
                // The test is over.
                _ => return drop(held),
            },
        }
    }
}

struct Started {
    child: Child,
    stdin: ChildStdin,
    said: BufReader<ChildStdout>,
}

impl Started {
    /// Runs this test, `name`, as the session process of `outer`.
    fn new(mut program: Program, name: &str, outer: &Outer) -> Self {
        let directory = outer.directory();
        let github = outer.github.address().to_string();
        fs::write(directory.join("github"), github).unwrap();
        fs::write(directory.join("root"), outer.github.root()).unwrap();
        let test = format!("approvals::tests::crash::{name}");
        let mut child = program
            .args(["--exact", &test, "--nocapture"])
            .env(CHILD, directory)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut started = Self {
            stdin: child.stdin.take().unwrap(),
            said: BufReader::new(child.stdout.take().unwrap()),
            child,
        };
        started.until("ready");
        started
    }

    fn tell(&mut self, what: &str) {
        writeln!(self.stdin, "{what}").unwrap();
    }

    /// Reads on until it says something that begins like this. Returns all that it said.
    fn until(&mut self, start: &str) -> Vec<String> {
        let mut said = Vec::new();
        for line in (&mut self.said).lines().map(Result::unwrap) {
            if let Some(line) = line.strip_prefix("child: ") {
                said.push(line.to_owned());
                if line.starts_with(start) {
                    return said;
                }
            }
        }
        panic!("it ended without {start:?}: {said:?}");
    }

    fn kill(&mut self) {
        self.child.kill().unwrap();
        self.child.wait().unwrap();
    }
}

impl Drop for Started {
    fn drop(&mut self) {
        self.child.kill().ok();
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "starts this test again as a child"
)]
fn this_program() -> Program {
    Program::new(std::env::current_exe().unwrap())
}

/// What the panel for git gets to hear about the pushes.
async fn pushes(session: &Session) -> Vec<Pushed> {
    let pushes = session.approvals.pushes().await.unwrap();
    pushes.into_iter().map(|push| push.ended).collect()
}

/// Each word is one that a user acts on.
#[test]
fn cp03_result_of_a_push_is_called_something_else() {
    let outer = Outer::new("results", at_once);
    let policy = Policy::parse(POLICY, PathFlavor::Linux, |_| None).unwrap();
    let (mut journal, _) = Journal::open(&outer.directory().join("journal"), &policy).unwrap();
    let ran = Conclusion::Ran;
    let id = |number| rules::RequestId { process: 1, number };
    let mut expected = Vec::new();
    for (number, conclusion, shown) in [
        (1, Some(ran(rules::Outcome::Succeeded)), Pushed::Done),
        (2, Some(ran(rules::Outcome::Failed)), Pushed::Refused),
        (
            3,
            Some(Conclusion::DidNotRun(Stop::Aborted)),
            Pushed::NotSent,
        ),
        (
            4,
            Some(ran(rules::Outcome::Cut(Stop::Aborted))),
            Pushed::Unknown,
        ),
        (5, None, Pushed::Unknown),
        (6, None, Pushed::Running),
    ] {
        let to = format!("{number}a").repeat(20);
        let fields = ["github.com/owner/name", "main", &"0a".repeat(20), &to, "32"];
        let action = Action::Push(Push::from_fields(fields).unwrap());
        let id = id(number);
        journal.record(&Record::Intent { id, action });
        if let Some(conclusion) = conclusion {
            journal.record(&Record::Result { id, conclusion });
        }
        expected.insert(0, (to, shown));
    }
    let journal = Mutex::new(journal);
    let shown = crate::approvals::pushes(&journal, &BTreeSet::from([id(5)])).unwrap();
    let shown = shown.into_iter();
    let shown: Vec<_> = shown
        .map(|one| (one.id.as_str().to_owned(), one.ended))
        .collect();
    assert_eq!(shown, expected);
    // It still takes records after somebody has read it.
    let action = Action::OpenHost(Host::parse("a.example").unwrap());
    let written = lock(&journal).record(&Record::Intent { id: id(7), action });
    assert!(matches!(written, rules::Event::IntentRecorded(told) if told == id(7)));
}

/// What the panel for jobs says of a host command. What the session process remembers of it adds
/// to the journal and never speaks against it.
#[test]
fn cp14_host_command_is_shown_with_an_end_that_it_did_not_have() {
    let outer = Outer::new("ends", at_once);
    let policy = Policy::parse(POLICY, PathFlavor::Linux, |_| None).unwrap();
    let (mut journal, _) = Journal::open(&outer.directory().join("journal"), &policy).unwrap();
    let ran = |outcome| Some(Conclusion::Ran(outcome));
    let id = |number| rules::RequestId { process: 1, number };
    let known = |state| Job {
        command: Text::new("something else"),
        state,
        since: Some(3),
        until: Some(5),
        output: Text::new("written"),
    };
    let mut remembered = BTreeMap::new();
    let mut expected = Vec::new();
    for (number, conclusion, knows, shown) in [
        (1, None, None, State::Unknown),
        (2, ran(rules::Outcome::Failed), None, State::Failed),
        (3, None, Some(State::Running), State::Running),
        (
            4,
            ran(rules::Outcome::Failed),
            Some(State::Killed(9)),
            State::Killed(9),
        ),
        (
            5,
            ran(rules::Outcome::Succeeded),
            Some(State::Exited(0)),
            State::Exited(0),
        ),
        (
            6,
            ran(rules::Outcome::Cut(Stop::Aborted)),
            Some(State::Running),
            State::Stopped,
        ),
        (
            7,
            Some(Conclusion::DidNotRun(Stop::Aborted)),
            None,
            State::NotStarted,
        ),
        (
            8,
            ran(rules::Outcome::Failed),
            Some(State::Running),
            State::Failed,
        ),
    ] {
        let fields = ["empty", "/bin/echo", "/bin/echo", &number.to_string()];
        let action = Action::HostCommand(HostCommand::from_fields(&fields).unwrap());
        let id = id(number);
        journal.record(&Record::Intent { id, action });
        if let Some(conclusion) = conclusion {
            journal.record(&Record::Result { id, conclusion });
        }
        let known = knows.map(known);
        expected.insert(0, (format!("/bin/echo {number}"), shown, known.is_some()));
        remembered.extend(known.map(|job| (id, job)));
    }
    let journal = Mutex::new(journal);
    let show = |ran| crate::approvals::commands_in(&journal, &BTreeSet::from([id(1)]), ran);
    let shown = show(remembered).unwrap();
    assert_eq!(shown.more, 0);
    let shown = shown.commands.into_iter();
    let shown: Vec<_> = shown
        .map(|job| {
            let known =
                (job.since, job.until, job.output.as_str()) == (Some(3), Some(5), "written");
            assert!(known || job.since.is_none() && job.output.as_str().is_empty());
            (job.command.as_str().to_owned(), job.state, known)
        })
        .collect();
    assert_eq!(shown, expected);

    // Only the last of many, and it says that there are more.
    for number in 9..=30 {
        let fields = ["empty", "/bin/echo", "/bin/echo", &number.to_string()];
        let action = Action::HostCommand(HostCommand::from_fields(&fields).unwrap());
        let id = id(number);
        lock(&journal).record(&Record::Intent { id, action });
    }
    let shown = show(BTreeMap::new()).unwrap();
    assert_eq!((shown.commands.len(), shown.more), (20, 10));
    let last = shown.commands.first().unwrap();
    assert_eq!(last.command.as_str(), "/bin/echo 30");
}

/// Where the session process is killed.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Point {
    Asked,
    /// The yes is on its way to the disk.
    Approved,
    /// GitHub has the push and has not answered.
    Sent,
    /// GitHub has done it and says so. That is on its way to the disk.
    Reported,
    Ended,
}

/// CP-03 in one sentence: what the next process does and says is right, wherever this one died.
#[tokio::test]
async fn cp03_killed_session_process_pushes_twice_or_forgets_what_it_did() {
    if let Some(directory) = child() {
        return session(directory).await;
    }
    let name = "cp03_killed_session_process_pushes_twice_or_forgets_what_it_did";
    for (point, sent, unknown) in [
        (Point::Asked, false, false),
        (Point::Approved, false, false),
        (Point::Sent, true, true),
        (Point::Reported, true, true),
        (Point::Ended, true, false),
    ] {
        let (mut gate, decide) = Gate::new();
        let outer = Outer::new(&format!("killed-{point:?}"), decide);
        let (old, new) = (outer.main(), outer.head());
        let mut child = Started::new(this_program(), name, &outer);
        let git = outer.git(&PUSH);
        child.until("Asked(");
        if point == Point::Approved {
            child.tell("hold");
            child.until("held");
        }
        if point != Point::Asked {
            child.tell("approve");
            child.until("Approved(");
        }
        if sent {
            gate.arrived().await;
        }
        if point == Point::Reported {
            child.tell("hold");
            child.until("held");
        }
        if matches!(point, Point::Reported | Point::Ended) {
            gate.go.send(Fate::Answered).unwrap();
            // Asking the server takes long enough for its answer to arrive in the child.
            while outer.main() != new {}
        }
        if point == Point::Ended {
            child.until("Ended {");
        }
        child.kill();
        if point == Point::Sent {
            gate.go.send(Fate::Answered).unwrap();
            while outer.main() != new {}
        }
        let (succeeded, said) = git.end().await;
        assert_eq!(succeeded, point == Point::Ended, "{point:?}: {said}");
        let main = if sent { new.clone() } else { old };
        assert_eq!((outer.sent(), outer.main()), (usize::from(sent), main));
        let packs = fs::read_dir(outer.directory().join("packs")).unwrap();
        assert_eq!(packs.count(), 0, "{point:?}: a pack is left");

        // The next process: nothing happens by itself, and the same push can be asked again.
        let again = outer.session().await;
        let mut ui = again.approvals.attach().await;
        let events = heard(&mut ui, &again.approvals).await;
        let expected = if unknown { 1 } else { 0 };
        assert_eq!(events.len(), expected, "{point:?}: {events:?}");
        for event in events {
            let Event::Unknown(actions) = event else {
                panic!("{point:?}: {event:?}");
            };
            assert!(matches!(&actions[..], [(_, What::Push { new: to, .. })] if *to == new));
        }
        // Nobody who looks later hears that it is done, or that it is still on its way.
        let shown = match point {
            Point::Asked | Point::Approved => vec![],
            Point::Sent | Point::Reported => vec![Pushed::Unknown],
            Point::Ended => vec![Pushed::Done],
        };
        assert_eq!(pushes(&again).await, shown, "{point:?}");
        if !sent {
            let git = outer.git(&PUSH);
            let question = asked(&mut ui).await;
            assert_eq!(question.unknown, 0, "{point:?}");
            ui.answer(question.id, 0, Answer::Approve).await;
            gate.arrived().await;
            assert_eq!(pushes(&again).await, [Pushed::Running]);
            gate.go.send(Fate::Answered).unwrap();
            assert_eq!(ended(&mut ui).await, Ending::Done);
            assert_eq!(pushes(&again).await, [Pushed::Done]);
            assert!(git.end().await.0);
        }
        assert_eq!((outer.sent(), outer.main()), (1, new), "{point:?}");
    }
}

/// How much of the journal's limit is left when the session starts.
#[derive(Debug, Clone, Copy)]
enum Room {
    /// Not even for a repair.
    Nothing,
    /// For a repair, and not for the intent.
    Repair,
    /// For the intent, and not for the result.
    Intent,
}

/// A limit on the size of files stands in for a full disk: the journal takes no more.
#[tokio::test]
async fn cp02_push_goes_out_without_an_intent_on_the_disk() {
    if let Some(directory) = child() {
        fill(&directory);
        return session(directory).await;
    }
    let name = "cp02_push_goes_out_without_an_intent_on_the_disk";
    for room in [Room::Nothing, Room::Repair, Room::Intent] {
        let outer = Outer::new(&format!("full-{room:?}"), at_once);
        let old = outer.main();
        fs::write(outer.directory().join("room"), format!("{room:?}")).unwrap();
        // The signal would kill the child. Ignored, it leaves the error.
        let script = "trap '' XFSZ; ulimit -f 8; exec \"$0\" \"$@\"";
        #[expect(
            clippy::disallowed_methods,
            reason = "only a shell sets the limit without unsafe"
        )]
        let mut shell = Program::new("/bin/sh");
        shell.args(["-c", script]).arg(this_program().get_program());
        let mut child = Started::new(shell, name, &outer);
        let git = outer.git(&PUSH);
        child.until("Asked(");
        child.tell("approve");
        let said = child.until("Ended {").pop().unwrap();
        let (succeeded, heard) = git.end().await;
        assert!(!succeeded, "{room:?}: {heard}");
        if let Room::Intent = room {
            // It is done, and that cannot be written down. So nobody may say that it is.
            assert!(said.contains("ending: Unknown"), "{said}");
            assert_eq!((outer.sent(), outer.main()), (1, outer.head()));
        } else {
            assert!(said.contains("ending: NotRecorded"), "{room:?}: {said}");
            assert!(heard.contains(NOT_RECORDED), "{room:?}: {heard}");
            assert_eq!((outer.sent(), outer.main()), (0, old));
        }
        if let Room::Nothing = room {
            // The user hears why, and that a yes does not count until it works again.
            let said = child.until("CannotRecord(").pop().unwrap();
            assert!(said.contains("File too large"), "{said}");
            let git = outer.git(&PUSH);
            child.until("Asked(");
            child.tell("approve");
            child.until("NotCounted(");
            git.kill().await;
            assert!(
                child
                    .until("Ended {")
                    .pop()
                    .unwrap()
                    .contains("ending: Left")
            );
        }
        child.kill();
        let again = outer.session().await;
        let mut ui = again.approvals.attach().await;
        let events = heard_of(&mut ui, &again).await;
        assert_eq!(
            events,
            usize::from(matches!(room, Room::Intent)),
            "{room:?}"
        );
    }
}

/// How many actions a new session calls unknown.
async fn heard_of(ui: &mut Ui, session: &Session) -> usize {
    let events = heard(ui, &session.approvals).await;
    let unknown = |event: &Event| match event {
        Event::Unknown(actions) => actions.len(),
        other => panic!("{other:?}"),
    };
    events.iter().map(unknown).sum()
}

/// Fills the journal with an earlier session, up to the room that the test wants to be left.
fn fill(directory: &Path) {
    // The shells of two systems count the limit differently, so this finds out.
    let probe = directory.join("probe");
    let mut file = fs::File::create(&probe).unwrap();
    while file.write_all(&[0]).is_ok() {}
    let limit = fs::metadata(&probe).unwrap().len();

    let id = |process, number| rules::RequestId { process, number };
    let ids = ["1".repeat(40), "2".repeat(40)];
    let push = Push::from_fields(["github.com/owner/name", "main", &ids[0], &ids[1], "200"]);
    let intent = |id, action| Record::Intent { id, action };
    let push = intent(id(2, 1), Action::Push(push.unwrap()))
        .to_text()
        .len() as u64;
    let policy = Policy::parse("", PathFlavor::Linux, |_| None).unwrap();
    let path = directory.join("journal");
    let (mut journal, _) = Journal::open(&path, &policy).unwrap();
    let start = fs::metadata(&path).unwrap().len();
    let room = match fs::read_to_string(directory.join("room")).unwrap().as_str() {
        "Nothing" => 1,
        "Repair" => start + 1,
        "Intent" => push + 1,
        other => panic!("{other}"),
    };
    let command = |length: u64| {
        // A line break takes two bytes, and a line without one would be too long.
        let length: usize = length.try_into().unwrap();
        let argument = "\n".repeat(length / 2) + &"x".repeat(length % 2);
        let fields = ["empty", "/bin/echo", "/bin/echo", &argument];
        let command = HostCommand::from_fields(&fields).unwrap();
        intent(id(1, 1), Action::HostCommand(command))
    };
    let conclusion = rules::Conclusion::Ran(rules::Outcome::Succeeded);
    let result = Record::Result {
        id: id(1, 1),
        conclusion,
    };
    let short = command(0).to_text().len() + result.to_text().len();
    // Behind it comes the start of the session.
    let filler = limit - room - 2 * start - short as u64;
    for record in [command(filler), result] {
        let event = journal.record(&record);
        assert!(!matches!(
            event,
            rules::Event::IntentFailed(_) | rules::Event::ResultFailed(_)
        ));
    }
    assert_eq!(fs::metadata(&path).unwrap().len(), limit - room - start);
}
