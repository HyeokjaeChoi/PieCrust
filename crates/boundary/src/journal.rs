//! The approval journal of one session on the disk.
//!
//! `piecrust_policy::recovery` says what the text means. This module only gets it onto the disk
//! and back, and knows at every moment up to which byte that is certain.
//!
//! # What is on the disk before what
//!
//! This is the one list. "On the disk" is what [`File::sync_all`] promises, on macOS with
//! `F_FULLFSYNC`.
//!
//! | First on the disk | Only then | Because otherwise |
//! |---|---|---|
//! | the start of this process, and the name of a new file | any request ID leaves the process | a later process repeats the ID, and an old answer or record fits a new request |
//! | the intent | [`Event::IntentRecorded`], and with it every start of an action | a crash hides that the action ran, and it is carried out again |
//! | the result, or that it did not run | [`Event::ResultRecorded`], and with it "completed" on a screen | what was shown as done turns up as unknown |
//!
//! [`Journal::open`] sees to the first line, and the event that [`Journal::record`] returns to the
//! others. Nothing else waits for the disk. In particular the end of a request is shown first and
//! recorded later: forgetting it can only make a request that never ran look unknown.
//!
//! # When a write fails
//!
//! What is on the disk behind the last certain byte is then anybody's guess: nothing, half a
//! record, all of it. So `record` refuses until [`Journal::repair`] has cut that off and seen
//! a write succeed. The state machine does its part: a failed intent denies, a failed result is
//! unknown, and nothing is approved until [`Event::RecordingRepaired`].
//!
//! ```no_run
//! use std::collections::VecDeque;
//! use piecrust_boundary::journal::Journal;
//! use piecrust_policy::approval::{Effect, Event, step};
//! # fn example(path: &std::path::Path, policy: &piecrust_policy::Policy, event: Event)
//! # -> Result<(), Box<dyn std::error::Error>> {
//! let (mut journal, mut approvals) = Journal::open(path, policy)?;
//! let mut events = VecDeque::from([event]);
//! while let Some(event) = events.pop_front() {
//!     for effect in step(&mut approvals, event) {
//!         match effect {
//!             Effect::Record(record) => events.push_back(journal.record(&record)),
//!             Effect::RepairRecording(number) => {
//!                 // ... again and again, and longer apart each time, with the reason of the last
//!                 // failure on every screen. A full disk is not asked in a loop ...
//!                 events.push_back(journal.repair(number)?);
//!             }
//!             // ...
//!             _ => {}
//!         }
//!     }
//! }
//! # Ok(()) }
//! ```
//!
//! All of this blocks until the disk has answered: call it off the async runtime.
//!
//! # When it is full
//!
//! An intent is taken only if there is still room for its result, and for the results of all the
//! others. So what was approved can always be said to be done. Once there is no room for the
//! largest request, [`Journal::repair`] and [`Journal::open`] say that the journal is full:
//! nothing is approved in this session any more, and it does not open again. `open` then still
//! says what is unknown. To go on, the user begins another session, which has its own journal.
//!
//! # What is not covered
//!
//! - A disk that says it wrote and did not, or that damages the last line later. See
//!   [`recovery`].
//! - **Whoever replaces the file.** The lock is on the file, not on its name. If the file is
//!   renamed, deleted or replaced while a session runs, a second process can open the new one:
//!   both give out the same request IDs, and what the first one still records is in a file that
//!   nobody will read. Whoever shortens or deletes it between two sessions makes the request IDs
//!   start again. It lies where the sandbox cannot reach, and only PieCrust has a reason to
//!   touch it. A symlink is refused, so that the name says which file this is.
//! - No test makes `sync_all` itself fail, or cuts the power. None sees the moment between the
//!   creation of the file and the line that sets its mode, where the mode is 0600 already.
//!
//! [`Event::IntentRecorded`]: piecrust_policy::approval::Event::IntentRecorded
//! [`Event::ResultRecorded`]: piecrust_policy::approval::Event::ResultRecorded
//! [`Event::RecordingRepaired`]: piecrust_policy::approval::Event::RecordingRepaired

use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

use piecrust_policy::Policy;
use piecrust_policy::approval::{Action, Approvals, Event, RequestId, SIZE_LIMIT};
use piecrust_policy::recovery::{self, Record, Unreadable};

/// A journal never gets larger, and a larger file is not read. Some hundred thousand approvals,
/// or some hundred of the largest.
pub const MAX_LEN: u64 = 64 << 20;

/// More than the longest line of an intent: every byte of the action escaped, the checksum, the
/// word and two numbers.
const INTENT_LEN: u64 = 2 * SIZE_LIMIT as u64 + 128;

/// More than the longest line of a result or a start.
const RESULT_LEN: u64 = 128;

/// The journal of a session, held by the one process of that session.
#[derive(Debug)]
pub struct Journal {
    /// Locked until the journal is dropped, or the process ends.
    file: File,
    /// The bytes up to here are on the disk, and are whole records.
    certain: u64,
    /// The intents of this process without a result. Some never get one: hosts, and what the
    /// executor could not tell.
    open: u64,
    /// The last write failed.
    broken: bool,
    /// Takes the number of this process. Writing it again says nothing new.
    start: String,
}

/// Why a session cannot be opened. What the file says is unchanged, except after
/// [`Io`](Self::Io).
#[derive(Debug)]
pub enum OpenError {
    /// Another process has this session open.
    InUse,
    /// The path is a symlink.
    Symlink,
    /// More than [`MAX_LEN`], so this is no journal.
    TooLarge,
    /// No more approvals fit in. This is what [`Approvals::unknown`] would have said, and it
    /// has to be shown all the same.
    Full {
        unknown: BTreeMap<RequestId, Action>,
    },
    Unreadable(Unreadable),
    Io(io::Error),
}

impl Journal {
    /// Opens the journal at this path, or begins one. Cuts off a write that an earlier process
    /// did not finish, takes the number of this process, and returns the state it starts from.
    /// Only this user can read the file afterwards.
    ///
    /// The directory must exist.
    pub fn open(path: &Path, policy: &Policy) -> Result<(Self, Approvals), OpenError> {
        match fs::symlink_metadata(path) {
            Ok(found) if found.is_symlink() => return Err(OpenError::Symlink),
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.into()),
            Ok(_) | Err(_) => {}
        }
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let file = options.open(path)?;
        file.try_lock().map_err(|error| match error {
            TryLockError::WouldBlock => OpenError::InUse,
            TryLockError::Error(error) => OpenError::Io(error),
        })?;
        // From here on the lock is given back by the drop, also on an error.
        let mut journal = Self {
            file,
            certain: 0,
            open: 0,
            broken: true,
            start: String::new(),
        };
        // The mode above is for a new file only, so that nobody opens it before this line.
        #[cfg(unix)]
        journal
            .file
            .set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600))?;

        let mut text = Vec::new();
        (&journal.file).take(MAX_LEN + 1).read_to_end(&mut text)?;
        if text.len() as u64 > MAX_LEN {
            return Err(OpenError::TooLarge);
        }
        let past = recovery::read(&text).map_err(OpenError::Unreadable)?;

        journal.certain = past.intact() as u64;
        journal.start = past.start();
        let approvals = recovery::recover(past, policy);
        if journal.is_full() {
            let unknown = approvals.unknown().clone();
            return Err(OpenError::Full { unknown });
        }
        journal.cut_and_try()?;
        // The file is there after a crash only if its directory is on the disk too. Windows
        // cannot open a directory like this, and NTFS journals the names itself.
        #[cfg(unix)]
        if let Some(directory) = path.parent() {
            let here = directory.as_os_str().is_empty();
            File::open(if here { Path::new(".") } else { directory })?.sync_all()?;
        }
        Ok((journal, approvals))
    }

    /// Adds a record, and says to the state machine whether it is on the disk. If it is not, the
    /// state machine asks for a [`repair`](Self::repair), which has the reason.
    pub fn record(&mut self, record: &Record) -> Event {
        let is_on_disk = self.append(record).is_ok();
        match *record {
            Record::Intent { id, .. } if is_on_disk => Event::IntentRecorded(id),
            Record::Intent { id, .. } => Event::IntentFailed(id),
            Record::Result { id, .. } if is_on_disk => Event::ResultRecorded(id),
            Record::Result { id, .. } => Event::ResultFailed(id),
        }
    }

    /// After a failed write: cuts off what it left, and tries whether a write works again. Call
    /// it with the number of the last `RepairRecording` until it is `Ok`, longer apart each time.
    pub fn repair(&mut self, number: u64) -> io::Result<Event> {
        self.cut_and_try()?;
        Ok(Event::RecordingRepaired(number))
    }

    /// What is certainly on the disk, for whoever shows it. [`recovery::pushes`] reads it.
    pub fn text(&mut self) -> io::Result<Vec<u8>> {
        self.file.rewind()?;
        let mut text = Vec::new();
        (&self.file).take(self.certain).read_to_end(&mut text)?;
        Ok(text)
    }

    fn append(&mut self, record: &Record) -> io::Result<()> {
        if self.broken {
            return Err(io::Error::other("the last write to the journal failed"));
        }
        let line = record.to_text();
        match record {
            Record::Intent { .. } => {
                if line.len() as u64 + RESULT_LEN > self.room() {
                    return Err(full());
                }
                self.write(&line)?;
                self.open += 1;
            }
            Record::Result { .. } => {
                self.write(&line)?;
                self.open = self.open.saturating_sub(1);
            }
        }
        Ok(())
    }

    fn cut_and_try(&mut self) -> io::Result<()> {
        self.file.set_len(self.certain)?;
        // On its own first. Else a crash could leave a new line in front of old remains, and
        // damage in the middle refuses the whole journal.
        self.file.sync_all()?;
        if self.is_full() {
            // Results still go into the room that was kept for them.
            self.broken = false;
            return Err(full());
        }
        let start = self.start.clone();
        self.write(&start)
    }

    /// The bytes that are free once every open intent has its result.
    fn room(&self) -> u64 {
        MAX_LEN.saturating_sub(self.certain + self.open * RESULT_LEN)
    }

    /// Whether a start and one more request of any size, with its result, no longer fit.
    fn is_full(&self) -> bool {
        self.room() < RESULT_LEN + INTENT_LEN + RESULT_LEN
    }

    fn write(&mut self, line: &str) -> io::Result<()> {
        self.broken = true;
        self.file.seek(SeekFrom::Start(self.certain))?;
        self.file.write_all(line.as_bytes())?;
        self.file.sync_all()?;
        self.certain += line.len() as u64;
        self.broken = false;
        Ok(())
    }
}

/// The lock is given back before the file is closed. A program that is starting holds the file of
/// its parent for a moment, so a close alone does not give the lock back then, and Windows says
/// that it may give the lock of a closed file back later.
impl Drop for Journal {
    fn drop(&mut self) {
        // The close gives it back as well.
        drop(self.file.unlock());
    }
}

fn full() -> io::Error {
    io::Error::other("승인 기록이 가득 찼습니다")
}

impl From<io::Error> for OpenError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InUse => write!(f, "다른 프로세스가 이 세션을 열고 있습니다"),
            Self::Symlink => write!(f, "승인 기록이 symlink입니다"),
            Self::TooLarge => write!(f, "승인 기록이 {MAX_LEN}바이트보다 큽니다"),
            Self::Full { unknown } => write!(
                f,
                "승인 기록이 가득 찼고, 결과를 모르는 일이 {}개 있습니다",
                unknown.len()
            ),
            Self::Unreadable(Unreadable { at }) => write!(
                f,
                "승인 기록을 {at}바이트부터 읽을 수 없어 무엇이 이미 실행됐는지 알 수 없습니다. \
                 깨졌거나 더 새로운 PieCrust가 쓴 기록입니다"
            ),
            Self::Io(error) => write!(f, "승인 기록: {error}"),
        }
    }
}

impl Error for OpenError {}

#[cfg(test)]
mod tests {
    use piecrust_policy::approval::{Conclusion, Outcome};
    use piecrust_policy::host_command::HostCommand;
    use piecrust_policy::path::PathFlavor;

    use super::*;

    /// Then a journal that is not full would refuse what a person approved.
    #[test]
    fn cp02_record_is_longer_than_the_room_that_is_kept_for_it() {
        let id = RequestId {
            process: u64::MAX,
            number: u64::MAX,
        };
        // Every byte takes two in the journal. The limit counts one more for each of the five
        // fields, and the kind and the directory are fields too.
        let words = ["command", "workspace", "/p", "/p"].concat().len();
        let argument = "\n".repeat(SIZE_LIMIT - words - 5);
        let command = HostCommand::from_fields(&["workspace", "/p", "/p", &argument]);
        let action = Action::HostCommand(command.unwrap());
        let intent = Record::Intent { id, action }.to_text().len() as u64;
        assert!(intent <= INTENT_LEN && intent > INTENT_LEN - 128);
        let conclusion = Conclusion::Ran(Outcome::Succeeded);
        let result = Record::Result { id, conclusion }.to_text().len() as u64;
        assert!(result <= RESULT_LEN);
    }

    /// Then a session that ends and begins again at once could be refused.
    #[test]
    fn cp11_dropped_journal_is_free_while_its_file_is_still_held() {
        let folder = std::env::temp_dir().join(format!("pc-journal-free-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("journal");
        let policy = Policy::parse("", PathFlavor::Linux, |path| Some(path.to_owned())).unwrap();
        let (journal, _) = Journal::open(&path, &policy).unwrap();
        let other = journal.file.try_clone().unwrap();
        drop(journal);
        let again = Journal::open(&path, &policy);
        assert!(again.is_ok(), "{:?}", again.err());
        drop((other, again));
        fs::remove_dir_all(folder).unwrap();
    }
}
