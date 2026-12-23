//! The approval journal on a real disk, with processes that really die.
//!
//! Three tests start this same test once more as a child process, which finds its directory in
//! `CHILD`. `kill` is SIGKILL, or `TerminateProcess` on Windows. What a killed process wrote is
//! still in the cache of the system, so this says nothing about a power cut.
#![expect(
    clippy::unwrap_used,
    reason = "clippy exempts test functions, but not the helpers they share"
)]

use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use piecrust_boundary::journal::{Journal, MAX_LEN, OpenError};
use piecrust_policy::Policy;
use piecrust_policy::approval::{
    Action, Answer, Approvals, Conclusion, Directory, Earlier, Effect, Event, HostCommand, Outcome,
    Push, Reply, RequestId, UiId, step,
};
use piecrust_policy::path::PathFlavor;
use piecrust_policy::recovery::{Record, recover};

const CHILD: &str = "PIECRUST_TEST_JOURNAL_CHILD";
const UI: UiId = UiId(1);

fn push(branch: &str) -> Action {
    Action::Push(Push {
        repository: "owner/name".into(),
        branch: branch.into(),
        old: "0a".into(),
        new: "0b".into(),
    })
}

fn intent(process: u64, number: u64, branch: &str) -> Record {
    Record::Intent {
        id: RequestId { process, number },
        action: push(branch),
    }
}

fn result(process: u64, number: u64) -> Record {
    Record::Result {
        id: RequestId { process, number },
        conclusion: Conclusion::Ran(Outcome::Succeeded),
    }
}

/// An empty directory for one test. The next run empties it again.
fn empty(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    if dir.exists() {
        fs::remove_dir_all(&dir).unwrap();
    }
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// Opens the journal in this directory as a new session process does.
fn open(dir: &Path) -> (Journal, Approvals) {
    let policy = Policy::parse("", PathFlavor::Linux, |path| Some(path.to_owned())).unwrap();
    let (journal, past) = Journal::open(&dir.join("journal")).unwrap();
    (journal, recover(past, &policy))
}

fn unknown(approvals: &Approvals) -> Vec<(u64, u64)> {
    let ids = approvals.unknown().keys();
    ids.map(|id| (id.process, id.number)).collect()
}

#[expect(clippy::disallowed_methods, reason = "tells the child from the test")]
fn child_dir() -> Option<PathBuf> {
    std::env::var_os(CHILD).map(PathBuf::from)
}

/// What a child says to the test. The harness writes to the same place.
fn say(what: &str) {
    let mut stdout = io::stdout();
    writeln!(stdout, "\nchild: {what}").unwrap();
}

struct Started {
    child: Child,
    stdin: ChildStdin,
    said: BufReader<ChildStdout>,
}

impl Started {
    /// `command` runs this test binary, with this one test.
    fn new(mut command: Command, test: &str, dir: &Path) -> Self {
        let mut child = command
            .args(["--exact", test, "--nocapture"])
            .env(CHILD, dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        Self {
            stdin: child.stdin.take().unwrap(),
            said: BufReader::new(child.stdout.take().unwrap()),
            child,
        }
    }

    /// The next thing it says, or `None` at its end.
    fn next(&mut self) -> Option<String> {
        let mut lines = (&mut self.said).lines().map(Result::unwrap);
        lines.find_map(|line| Some(line.strip_prefix("child: ")?.to_owned()))
    }

    /// Kills it and returns what it had still said.
    fn kill(mut self) -> Vec<String> {
        self.child.kill().unwrap();
        self.child.wait().unwrap();
        std::iter::from_fn(|| self.next()).collect()
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "starts this test again as a child"
)]
fn this_binary() -> Command {
    Command::new(std::env::current_exe().unwrap())
}

// ------------------------------------------------------------------ killed

/// Where the child waits, how often the push has happened by then, and whether the next process
/// has to call it unknown.
const POINTS: [(&str, usize, bool); 6] = [
    ("asked", 0, false),
    ("approved", 0, false),
    // Did not run yet, but nobody can know.
    ("intent recorded", 0, true),
    ("carried out", 1, true),
    ("result recorded", 1, false),
    ("announced", 1, false),
];

/// A session process with one push. The push adds a line to the file `done`.
fn session(dir: &Path) {
    let wait_at = |point: &str| {
        say(point);
        // The end of the input, when the test is gone, lets the child finish too.
        let _read: usize = io::stdin().read(&mut [0]).unwrap();
    };
    let (mut journal, mut approvals) = open(dir);
    let mut events = VecDeque::from([Event::UiAttached(UI), Event::Submitted(push("main"))]);
    while let Some(event) = events.pop_front() {
        for effect in step(&mut approvals, event) {
            if let Effect::Show { ui, id, .. } = effect {
                wait_at("asked");
                let answer = Answer::Approve;
                events.push_back(Event::Answered { ui, id, answer });
            } else if let Effect::RecordIntent { id, action } = effect {
                wait_at("approved");
                journal.append(&Record::Intent { id, action }).unwrap();
                wait_at("intent recorded");
                events.push_back(Event::IntentRecorded(id));
            } else if let Effect::StartPush(approved) = effect {
                let (id, push) = approved.into_parts();
                let done = dir.join("done");
                let mut done = OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(done)
                    .unwrap();
                writeln!(done, "{}", push.branch).unwrap();
                wait_at("carried out");
                let outcome = Outcome::Succeeded;
                events.push_back(Event::ActionFinished { id, outcome });
            } else if let Effect::RecordResult { id, conclusion } = effect {
                journal.append(&Record::Result { id, conclusion }).unwrap();
                wait_at("result recorded");
                events.push_back(Event::ResultRecorded(id));
            } else if let Effect::Announce { .. } = effect {
                wait_at("announced");
            }
        }
    }
}

#[test]
fn cp03_action_runs_again_after_its_session_process_was_killed() {
    if let Some(dir) = child_dir() {
        return session(&dir);
    }
    let test = "cp03_action_runs_again_after_its_session_process_was_killed";
    for (point, done, is_unknown) in POINTS {
        let dir = empty("killed-at").join(point);
        fs::create_dir(&dir).unwrap();
        let mut child = Started::new(this_binary(), test, &dir);
        while child.next().expect("ended before the point") != point {
            child.stdin.write_all(b"\n").unwrap();
        }
        assert_eq!(child.kill(), Vec::<String>::new());

        let (_journal, mut approvals) = open(&dir);
        let expected = if is_unknown { vec![(1, 1)] } else { vec![] };
        assert_eq!(unknown(&approvals), expected, "{point}");
        // Nothing starts by itself. Asked again, the question says what is not known.
        assert_eq!(step(&mut approvals, Event::UiAttached(UI)), vec![]);
        let id = RequestId {
            process: 2,
            number: 1,
        };
        let earlier = if is_unknown {
            Earlier::ResultUnknown
        } else {
            Earlier::NothingUnknown
        };
        let action = push("main");
        assert_eq!(
            step(&mut approvals, Event::Submitted(action.clone())),
            vec![
                Effect::Respond(Reply::Waiting(id)),
                Effect::StartTimer(id),
                Effect::Show {
                    ui: UI,
                    id,
                    action,
                    earlier
                },
            ],
            "{point}"
        );
        let ran = fs::read_to_string(dir.join("done")).unwrap_or_default();
        assert_eq!(ran, "main\n".repeat(done), "{point}");
    }
}

#[test]
fn cp03_killed_process_loses_a_record_it_reported_or_reuses_an_id() {
    if let Some(dir) = child_dir() {
        let (mut journal, past) = Journal::open(&dir.join("journal")).unwrap();
        let start = past.start();
        let process = start.trim_end().rsplit('\t').next().unwrap();
        let process = process.parse().unwrap();
        say(start.trim_end());
        let mut number = 0;
        loop {
            number += 1;
            for record in [intent(process, number, "main"), result(process, number)] {
                journal.append(&record).unwrap();
                say(record.to_text().trim_end());
            }
        }
    }
    let test = "cp03_killed_process_loses_a_record_it_reported_or_reuses_an_id";
    let dir = empty("killed-while-writing");
    let mut reported = Vec::new();
    // It goes on writing while the kill is on its way, so this ends anywhere in a write.
    for lines in [1, 2, 3, 4, 7, 12, 20] {
        let mut child = Started::new(this_binary(), test, &dir);
        reported.extend((0..lines).map(|_| child.next().expect("ended by itself")));
        reported.extend(child.kill());
    }
    // It opens, and that refuses an ID that comes twice.
    drop(open(&dir));
    let journal = fs::read_to_string(dir.join("journal")).unwrap();
    let journal: Vec<&str> = journal.lines().collect();
    for line in &reported {
        let times = journal.iter().filter(|kept| *kept == line).count();
        assert_eq!(times, 1, "{line}");
    }
    let starts = |lines: &[&str]| {
        lines
            .iter()
            .filter(|line| line.contains(" start\t"))
            .count()
    };
    assert_eq!(starts(&journal), 7 + 1);
}

// ------------------------------------------------------------------ writes that fail

/// The limit on the size of a file makes the system take half of a write and refuse the rest,
/// as a full disk does.
#[cfg(unix)]
#[test]
fn cp02_failed_write_is_reported_as_written_or_ruins_the_journal() {
    if let Some(dir) = child_dir() {
        return write_until_the_limit(&dir);
    }
    let test = "cp02_failed_write_is_reported_as_written_or_ruins_the_journal";
    let dir = empty("limit");
    // The signal would kill the child. Ignored, it leaves the error.
    let script = "trap '' XFSZ; ulimit -f 2; exec \"$0\" \"$@\"";
    #[expect(
        clippy::disallowed_methods,
        reason = "only a shell sets the limit without unsafe"
    )]
    let mut shell = Command::new("/bin/sh");
    shell.args(["-c", script]).arg(this_binary().get_program());
    let mut child = Started::new(shell, test, &dir);
    let appended = child.next().expect("the child failed");
    assert!(child.child.wait().unwrap().success());

    // Without the limit: everything that was reported is there, and no more.
    let (_journal, approvals) = open(&dir);
    assert_eq!(unknown(&approvals).len().to_string(), appended);
}

#[cfg(unix)]
fn write_until_the_limit(dir: &Path) {
    let path = dir.join("journal");
    let text = || fs::read(&path).unwrap();
    let (mut journal, past) = Journal::open(&path).unwrap();
    journal.append(&intent(1, 1, "main")).unwrap();
    let good = text();

    assert!(journal.append(&intent(1, 2, &"x".repeat(8192))).is_err());
    let torn = text();
    assert!(
        torn.starts_with(&good) && torn.len() > good.len(),
        "nothing was torn"
    );
    // If the process ends here, the next one drops the half record.
    assert_eq!(
        piecrust_policy::recovery::read(&torn).unwrap().intact(),
        good.len()
    );
    // This one would fit, but behind it the half record would no longer be the last.
    assert!(journal.append(&intent(1, 2, "main")).is_err());
    assert_eq!(text(), torn);

    journal.repair().unwrap();
    assert_eq!(text(), [good, past.start().into_bytes()].concat());
    let mut appended = 1;
    while journal.append(&intent(1, appended + 1, "main")).is_ok() {
        appended += 1;
    }
    assert!(appended > 1, "a repaired journal takes no record");
    // A repair writes a little itself, so in the end it fails too, and nothing works after it.
    while journal.repair().is_ok() {}
    assert!(journal.append(&intent(1, appended + 1, "main")).is_err());
    say(&appended.to_string());
}

/// 64 MiB in one record, which no parser lets through. It is the quick way to the limit.
#[test]
fn cp02_journal_grows_larger_than_what_is_read_back() {
    let dir = empty("too-large");
    let path = dir.join("journal");
    let command = |length: usize| Record::Intent {
        id: RequestId {
            process: 1,
            number: 1,
        },
        action: Action::HostCommand(HostCommand {
            program: "/bin/echo".into(),
            arguments: vec!["x".repeat(length)],
            directory: Directory::Empty,
        }),
    };
    let (mut journal, past) = Journal::open(&path).unwrap();
    let max = usize::try_from(MAX_LEN).unwrap();
    // The first line and its repeat after the repair, and the record without its argument.
    let room = max - 2 * past.start().len() - command(0).to_text().len();
    assert!(
        journal
            .append(&command(room + 1 + past.start().len()))
            .is_err()
    );
    assert_eq!(
        fs::metadata(&path).unwrap().len(),
        past.start().len() as u64
    );
    journal.repair().unwrap();
    journal.append(&command(room)).unwrap();
    assert_eq!(fs::metadata(&path).unwrap().len(), MAX_LEN);
    assert!(journal.append(&result(1, 1)).is_err());
    assert!(journal.repair().is_err());
    drop(journal);

    // Zeros are what a system can leave of a write that was cut short.
    let file = OpenOptions::new().write(true).open(&path).unwrap();
    file.set_len(0).unwrap();
    file.set_len(MAX_LEN + 1).unwrap();
    assert!(matches!(Journal::open(&path), Err(OpenError::TooLarge)));
    file.set_len(MAX_LEN).unwrap();
    assert!(Journal::open(&path).is_ok());
}

// ------------------------------------------------------------------ opened

#[test]
fn cp03_torn_record_stays_in_front_of_new_ones() {
    let dir = empty("torn");
    let path = dir.join("journal");
    let (mut journal, first) = Journal::open(&path).unwrap();
    journal.append(&intent(1, 1, "main")).unwrap();
    drop(journal);
    let whole = fs::read_to_string(&path).unwrap();
    // Longer than what comes in its place.
    let torn = intent(1, 2, &"x".repeat(500)).to_text();
    fs::write(&path, whole.clone() + torn.get(..torn.len() - 1).unwrap()).unwrap();

    let (mut journal, second) = Journal::open(&path).unwrap();
    journal.append(&intent(2, 1, "main")).unwrap();
    drop(journal);
    let expected = [
        first.start(),
        intent(1, 1, "main").to_text(),
        second.start(),
        intent(2, 1, "main").to_text(),
    ];
    assert_eq!(fs::read_to_string(&path).unwrap(), expected.concat());
    assert_eq!(unknown(&open(&dir).1), [(1, 1), (2, 1)]);
}

#[test]
fn cp03_unreadable_journal_opens_a_session_or_is_changed() {
    let dir = empty("unreadable");
    let path = dir.join("journal");
    let (mut journal, _) = Journal::open(&path).unwrap();
    journal.append(&intent(1, 1, "main")).unwrap();
    drop(journal);
    let damaged = fs::read_to_string(&path)
        .unwrap()
        .replacen("start", "START", 1);
    fs::write(&path, &damaged).unwrap();
    match Journal::open(&path) {
        Err(OpenError::Unreadable(unreadable)) => assert_eq!(unreadable.at, 0),
        other => panic!("{other:?}"),
    }
    assert_eq!(fs::read_to_string(&path).unwrap(), damaged);
}

#[test]
fn cp11_two_processes_have_the_journal_of_one_session_open() {
    let dir = empty("locked");
    let path = dir.join("journal");
    let (journal, _) = Journal::open(&path).unwrap();
    assert!(matches!(Journal::open(&path), Err(OpenError::InUse)));
    drop(journal);
    drop(open(&dir));
}

#[cfg(unix)]
#[test]
fn cp04_other_users_can_read_the_journal() {
    use std::os::unix::fs::PermissionsExt;

    let path = empty("mode").join("journal");
    drop(Journal::open(&path).unwrap());
    let mode = fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}
