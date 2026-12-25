//! The approval journal on a real disk, with processes that really die.
//!
//! Some tests start this same test once more as a child process, which finds its directory in
//! `CHILD`. `kill` is SIGKILL, or `TerminateProcess` on Windows. What a killed process wrote is
//! still in the cache of the system, so this says nothing about a power cut.
#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "clippy exempts test functions, but not the helpers they share"
)]

use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use piecrust_boundary::journal::{Journal, MAX_LEN, OpenError};
use piecrust_policy::Policy;
use piecrust_policy::approval::{
    Action, Answer, Approvals, Conclusion, Effect, Event, Outcome, Reply, RequestId, SIZE_LIMIT,
    UiId, step,
};
use piecrust_policy::host_command::HostCommand;
use piecrust_policy::path::PathFlavor;
use piecrust_policy::push::Push;
use piecrust_policy::recovery::Record;

const CHILD: &str = "PIECRUST_TEST_JOURNAL_CHILD";
const UI: UiId = UiId(1);

/// The first lines of the first two processes, written by hand.
const START: [&str; 2] = ["c5df2fe2fac95909 start\t1\n", "c5df2ce2fac953f0 start\t2\n"];

fn push(branch: &str) -> Action {
    let ids = ["0a".repeat(20), "0b".repeat(20)];
    let [old, new] = &ids;
    let fields = ["github.com/owner/name", branch, old, new, "32"];
    Action::Push(Push::from_fields(fields).unwrap())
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

fn try_open(path: &Path) -> Result<(Journal, Approvals), OpenError> {
    let policy = Policy::parse("", PathFlavor::Linux, |path| Some(path.to_owned())).unwrap();
    Journal::open(path, &policy)
}

/// Opens the journal in this directory as a new session process does.
fn open(dir: &Path) -> (Journal, Approvals) {
    try_open(&dir.join("journal")).unwrap()
}

/// Whether the journal reports this record as written.
fn takes(journal: &mut Journal, record: &Record) -> bool {
    match (record, journal.record(record)) {
        (Record::Intent { id, .. }, Event::IntentRecorded(told)) if *id == told => true,
        (Record::Intent { id, .. }, Event::IntentFailed(told)) if *id == told => false,
        (Record::Result { id, .. }, Event::ResultRecorded(told)) if *id == told => true,
        (Record::Result { id, .. }, Event::ResultFailed(told)) if *id == told => false,
        (_, event) => panic!("{event:?} about {record:?}"),
    }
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
            if let Effect::Show {
                ui, id, unknown, ..
            } = effect
            {
                wait_at("asked");
                events.push_back(Event::Answered {
                    ui,
                    id,
                    unknown,
                    answer: Answer::Approve,
                });
            } else if let Effect::Record(record) = effect {
                let after = match record {
                    Record::Intent { .. } => {
                        wait_at("approved");
                        "intent recorded"
                    }
                    Record::Result { .. } => "result recorded",
                };
                events.push_back(journal.record(&record));
                wait_at(after);
            } else if let Effect::StartPush(approved) = effect {
                let (id, push) = approved.into_parts();
                let done = dir.join("done");
                let mut done = OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(done)
                    .unwrap();
                writeln!(done, "{}", push.branch().as_str()).unwrap();
                wait_at("carried out");
                let outcome = Some(Outcome::Succeeded);
                events.push_back(Event::ActionFinished { id, outcome });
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
        assert_eq!(step(&mut approvals, Event::UiAttached(UI)).next(), None);
        let id = RequestId {
            process: 2,
            number: 1,
        };
        let action = push("main");
        let effects = step(&mut approvals, Event::Submitted(action.clone()));
        assert_eq!(
            effects.collect::<Vec<_>>(),
            [
                Effect::Respond(Reply::Waiting(id)),
                Effect::StartTimer(id),
                Effect::Show {
                    ui: UI,
                    id,
                    action,
                    unknown: usize::from(is_unknown),
                    unanswered: None,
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
        let (mut journal, mut approvals) = open(&dir);
        let reply = step(&mut approvals, Event::Submitted(push("main"))).next();
        let Some(Effect::Respond(Reply::Waiting(RequestId { process, .. }))) = reply else {
            panic!("{reply:?}");
        };
        let mut number = 0;
        loop {
            number += 1;
            for record in [intent(process, number, "main"), result(process, number)] {
                assert!(takes(&mut journal, &record));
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

/// This binary, unable to make a file longer than this. The end is in the middle of the write.
#[cfg(unix)]
fn with_file_limit(bytes: u64) -> Command {
    // The signal would kill the child. Ignored, it leaves the error. One unit of the limit is
    // 512 or 1024 bytes, depending on the shell.
    let script = format!(
        "trap '' XFSZ; unit=1024
        (ulimit -f 1; head -c 1024 /dev/zero > \"${CHILD}/unit\") 2> /dev/null || unit=512
        ulimit -f $(({bytes} / unit)); exec \"$0\" \"$@\""
    );
    #[expect(
        clippy::disallowed_methods,
        reason = "only a shell sets the limit without unsafe"
    )]
    let mut shell = Command::new("/bin/sh");
    shell.args(["-c", &script]).arg(this_binary().get_program());
    shell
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
    let mut child = Started::new(with_file_limit(1024), test, &dir);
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
    let (mut journal, _) = open(dir);
    assert!(takes(&mut journal, &intent(1, 1, "main")));
    let good = text();

    assert!(!takes(&mut journal, &command(2, filling(8192))));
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
    assert!(!takes(&mut journal, &intent(1, 2, "main")));
    assert_eq!(text(), torn);

    let repaired = journal.repair(7).unwrap();
    assert!(
        matches!(repaired, Event::RecordingRepaired(7)),
        "{repaired:?}"
    );
    assert_eq!(text(), [&good, START[0].as_bytes()].concat());
    let mut appended = 1;
    while takes(&mut journal, &intent(1, appended + 1, "main")) {
        appended += 1;
    }
    assert!(appended > 1, "a repaired journal takes no record");
    // A repair writes a little itself, so in the end it fails too, and nothing works after it.
    while journal.repair(8).is_ok() {}
    assert!(!takes(&mut journal, &intent(1, appended + 1, "main")));
    say(&appended.to_string());
}

/// An argument that takes this many bytes in the journal. No line of one may be that long.
fn filling(bytes: usize) -> String {
    "\n".repeat(bytes / 2) + &"x".repeat(bytes % 2)
}

/// An intent of a host command with one argument.
fn command(number: u64, argument: String) -> Record {
    let fields = ["empty", "/bin/echo", "/bin/echo", &argument];
    Record::Intent {
        id: RequestId { process: 1, number },
        action: Action::HostCommand(HostCommand::from_fields(&fields).unwrap()),
    }
}

/// What does not fit is refused before any of it is on the disk.
#[test]
fn cp03_record_that_does_not_fit_is_written_into_the_journal() {
    let dir = empty("too-large");
    let path = dir.join("journal");
    let length = || fs::metadata(&path).unwrap().len();
    let (mut journal, _) = open(&dir);
    let max = usize::try_from(MAX_LEN).unwrap();
    // To the last byte, and with less left than a result takes.
    let whole = max - START[0].len() - command(1, String::new()).to_text().len();
    for length in [whole, whole - 40] {
        assert!(!takes(&mut journal, &command(1, filling(length))));
    }
    assert_eq!(length(), START[0].len() as u64, "it wrote what cannot fit");
    // Nothing was written, so nothing is broken.
    assert!(takes(&mut journal, &intent(1, 1, "main")));
    assert!(takes(&mut journal, &result(1, 1)));
}

/// What was approved can always be said to be done, and what is unknown is told to the last.
/// The first record is larger than any that the state machine lets through. It is the quick way
/// to the limit.
#[test]
fn cp03_full_journal_loses_a_result_or_hides_what_is_unknown() {
    let dir = empty("full");
    let path = dir.join("journal");
    let length = || fs::metadata(&path).unwrap().len();
    let (mut journal, _) = open(&dir);
    let max = usize::try_from(MAX_LEN).unwrap();
    assert!(takes(&mut journal, &intent(1, 1, "main")));
    assert!(takes(&mut journal, &result(1, 1)));

    // The largest request, all of it in characters that take two bytes in the journal.
    let largest = command(3, "\n".repeat(SIZE_LIMIT - 50));
    let done: Vec<Record> = (4..=43)
        .flat_map(|number| [intent(1, number, "main"), result(1, number)])
        .collect();
    let needed: usize = done.iter().map(|record| record.to_text().len()).sum();
    let left = largest.to_text().len() + needed + 4096;
    let filler = filling(max - left - usize::try_from(length()).unwrap() - 100);
    assert!(takes(&mut journal, &command(2, filler)));
    // Those that have their result keep no room any more.
    assert!(done.iter().all(|record| takes(&mut journal, record)));
    journal.repair(1).unwrap();
    assert!(takes(&mut journal, &largest));
    let mut last = 43;
    while takes(&mut journal, &intent(1, last + 1, "main")) {
        last += 1;
    }
    assert!(last > 50, "only {last} fit in");
    let reason = journal.repair(2).unwrap_err().to_string();
    assert_eq!(reason, "승인 기록이 가득 찼습니다");

    // Every one gets its result, but for two that nobody can tell.
    for number in 44..=last {
        assert!(takes(&mut journal, &result(1, number)), "{number}");
    }
    assert!(length() <= MAX_LEN);
    drop(journal);
    let before = fs::read(&path).unwrap();
    let Err(OpenError::Full { unknown }) = try_open(&path) else {
        panic!("it opened, or said nothing of what is unknown");
    };
    let numbers: Vec<u64> = unknown.keys().map(|id| id.number).collect();
    assert_eq!(numbers, [2, 3]);
    assert!(fs::read(&path).unwrap() == before, "it was changed");
}

/// The disk fails while the journal is nearly full. What was approved before that can still be
/// said to be done.
#[cfg(unix)]
#[test]
fn cp03_full_journal_takes_no_result_after_a_failed_write() {
    let test = "cp03_full_journal_takes_no_result_after_a_failed_write";
    if let Some(dir) = child_dir() {
        let (mut journal, _) = open(&dir);
        let used = START[0].len() + command(1, String::new()).to_text().len();
        let filler = usize::try_from(MAX_LEN).unwrap() - used - (100 << 10);
        assert!(takes(&mut journal, &command(1, filling(filler))));
        // There is room for this one, but the disk ends in the middle of it.
        assert!(!takes(&mut journal, &command(2, filling(70 << 10))));
        assert!(!takes(&mut journal, &result(1, 1)));
        let reason = journal.repair(1).unwrap_err().to_string();
        assert_eq!(reason, "승인 기록이 가득 찼습니다");
        assert!(takes(&mut journal, &result(1, 1)));
        return say("done");
    }
    let dir = empty("full-and-failed");
    let limit = MAX_LEN - (64 << 10);
    let mut child = Started::new(with_file_limit(limit), test, &dir);
    assert_eq!(child.next().as_deref(), Some("done"));
    assert!(child.child.wait().unwrap().success());
    let Err(OpenError::Full { unknown }) = try_open(&dir.join("journal")) else {
        panic!("it opened, or said something else");
    };
    assert_eq!(unknown.len(), 0, "{:?}", unknown.keys());
}

#[test]
fn cp02_file_larger_than_a_journal_gets_is_read() {
    let dir = empty("too-large");
    let path = dir.join("journal");
    // Zeros are what a system can leave of a write that was cut short.
    let file = File::create(&path).unwrap();
    file.set_len(MAX_LEN + 1).unwrap();
    assert!(matches!(try_open(&path), Err(OpenError::TooLarge)));
    file.set_len(MAX_LEN).unwrap();
    // It says why, if not.
    try_open(&path).unwrap();
}

// ------------------------------------------------------------------ opened

#[test]
fn cp03_torn_record_stays_in_front_of_new_ones() {
    let dir = empty("torn");
    let path = dir.join("journal");
    let (mut journal, _) = open(&dir);
    assert!(takes(&mut journal, &intent(1, 1, "main")));
    drop(journal);
    let whole = fs::read_to_string(&path).unwrap();
    // Longer than what comes in its place.
    let torn = command(2, "x".repeat(500)).to_text();
    fs::write(&path, whole.clone() + torn.get(..torn.len() - 1).unwrap()).unwrap();

    let (mut journal, _) = open(&dir);
    assert!(takes(&mut journal, &intent(2, 1, "main")));
    drop(journal);
    let expected = [
        START[0],
        &intent(1, 1, "main").to_text(),
        START[1],
        &intent(2, 1, "main").to_text(),
    ];
    assert_eq!(fs::read_to_string(&path).unwrap(), expected.concat());
    assert_eq!(unknown(&open(&dir).1), [(1, 1), (2, 1)]);
}

#[test]
fn cp03_unreadable_journal_opens_a_session_or_is_changed() {
    let dir = empty("unreadable");
    let path = dir.join("journal");
    let (mut journal, _) = open(&dir);
    assert!(takes(&mut journal, &intent(1, 1, "main")));
    drop(journal);
    let damaged = fs::read_to_string(&path)
        .unwrap()
        .replacen("start", "START", 1);
    fs::write(&path, &damaged).unwrap();
    match try_open(&path) {
        Err(OpenError::Unreadable(unreadable)) => assert_eq!(unreadable.at, 0),
        other => panic!("{other:?}"),
    }
    assert_eq!(fs::read_to_string(&path).unwrap(), damaged);
}

#[test]
fn cp11_two_processes_have_the_journal_of_one_session_open() {
    let dir = empty("locked");
    let path = dir.join("journal");
    let (journal, _) = open(&dir);
    assert!(matches!(try_open(&path), Err(OpenError::InUse)));
    drop(journal);
    drop(open(&dir));
}

#[cfg(unix)]
#[test]
fn cp04_other_users_can_read_the_journal() {
    use std::os::unix::fs::PermissionsExt;

    let dir = empty("mode");
    let path = dir.join("journal");
    let mode = || fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    drop(open(&dir));
    assert_eq!(mode(), 0o600);
    // Copied back from somewhere, say.
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    drop(open(&dir));
    assert_eq!(mode(), 0o600);
}

/// Two names for one file, or a file somewhere else than its name says.
#[cfg(unix)]
#[test]
fn cp03_journal_is_opened_through_a_symlink() {
    let dir = empty("symlink");
    let path = dir.join("journal");
    let target = dir.join("target");
    std::os::unix::fs::symlink(&target, &path).unwrap();
    assert!(matches!(try_open(&path), Err(OpenError::Symlink)));
    assert!(!target.exists(), "it was created");
    fs::write(&target, "").unwrap();
    assert!(matches!(try_open(&path), Err(OpenError::Symlink)));
    assert_eq!(fs::read(&target).unwrap(), b"");
}

/// The file is in the directory that the process runs in, and is named without it.
#[test]
fn cp03_journal_named_without_a_directory_does_not_open() {
    if child_dir().is_some() {
        let opened = try_open(Path::new("journal"));
        return say(&format!("{:?}", opened.map(|_| ())));
    }
    let test = "cp03_journal_named_without_a_directory_does_not_open";
    let dir = empty("bare-name");
    let mut command = this_binary();
    command.current_dir(&dir);
    let mut child = Started::new(command, test, &dir);
    assert_eq!(child.next().as_deref(), Some("Ok(())"));
    assert!(child.child.wait().unwrap().success());
    assert_eq!(unknown(&open(&dir).1), []);
}
