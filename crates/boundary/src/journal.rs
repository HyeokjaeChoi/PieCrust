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
//! [`Journal::open`] sees to the first line, [`Journal::append`] returning `Ok` to the others.
//! Nothing else waits for the disk. In particular the end of a request is shown first and
//! recorded later: forgetting it can only make a request that never ran look unknown.
//!
//! # When a write fails
//!
//! What is on the disk behind the last certain byte is then anybody's guess: nothing, half a
//! record, all of it. So `append` refuses until [`Journal::repair`] has cut that off and seen
//! a write succeed. The state machine does its part: a failed intent denies, a failed result is
//! unknown, and nothing is approved until [`Event::RecordingRepaired`].
//!
//! ```no_run
//! use piecrust_boundary::journal::Journal;
//! use piecrust_policy::{approval::{Effect, Event, step}, recovery::{Record, recover}};
//! # fn example(path: &std::path::Path, policy: &piecrust_policy::Policy, event: Event)
//! # -> Result<(), Box<dyn std::error::Error>> {
//! let (mut journal, past) = Journal::open(path)?;
//! let mut approvals = recover(past, policy);
//! for effect in step(&mut approvals, event) {
//!     match effect {
//!         Effect::RecordIntent { id, action } => {
//!             let report = match journal.append(&Record::Intent { id, action }) {
//!                 Ok(()) => Event::IntentRecorded(id),
//!                 Err(_) => Event::IntentFailed(id),
//!             };
//!             // ... goes to the next `step`, whose effects may start the action ...
//!         }
//!         // ...
//!         _ => {}
//!     }
//! }
//! # Ok(()) }
//! ```
//!
//! All of this blocks until the disk has answered: call it off the async runtime.
//!
//! # What is not covered
//!
//! - A disk that says it wrote and did not. The checksums find the damage, not what is missing
//!   at the end.
//! - Whoever deletes or shortens the file also makes the request IDs start again. It lies where
//!   the sandbox cannot reach.
//! - No test makes `sync_all` itself fail, or cuts the power.
//!
//! [`Event::IntentRecorded`]: piecrust_policy::approval::Event::IntentRecorded
//! [`Event::ResultRecorded`]: piecrust_policy::approval::Event::ResultRecorded
//! [`Event::RecordingRepaired`]: piecrust_policy::approval::Event::RecordingRepaired

use std::error::Error;
use std::fmt;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

use piecrust_policy::recovery::{self, Past, Record, Unreadable};

/// A journal never gets larger, and a larger file is not read. Some hundred thousand approvals.
/// A full one takes no approval, and the session does not open again.
pub const MAX_LEN: u64 = 64 << 20;

/// The journal of a session, held by the one process of that session.
#[derive(Debug)]
pub struct Journal {
    /// Locked until it is closed, also by the end of the process.
    file: File,
    /// The bytes up to here are on the disk, and are whole records.
    certain: u64,
    /// The last write failed.
    broken: bool,
    /// Takes the number of this process. Writing it again says nothing new.
    start: String,
}

/// Why a session cannot be opened. The file is as it was, except after [`Io`](Self::Io).
#[derive(Debug)]
pub enum OpenError {
    /// Another process has this session open.
    InUse,
    /// More than [`MAX_LEN`].
    TooLarge,
    Unreadable(Unreadable),
    Io(io::Error),
}

impl Journal {
    /// Opens the journal at this path, or begins one that only this user can read. Cuts off a
    /// write that an earlier process did not finish, and takes the number of this process.
    ///
    /// The directory must exist.
    pub fn open(path: &Path) -> Result<(Self, Past), OpenError> {
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let file = options.open(path)?;
        file.try_lock().map_err(|error| match error {
            TryLockError::WouldBlock => OpenError::InUse,
            TryLockError::Error(error) => OpenError::Io(error),
        })?;

        let mut text = Vec::new();
        (&file).take(MAX_LEN + 1).read_to_end(&mut text)?;
        if text.len() as u64 > MAX_LEN {
            return Err(OpenError::TooLarge);
        }
        let past = recovery::read(&text).map_err(OpenError::Unreadable)?;

        let mut journal = Self {
            file,
            certain: past.intact() as u64,
            broken: true,
            start: past.start(),
        };
        journal.repair()?;
        // The file is there after a crash only if its directory is on the disk too. Windows
        // cannot open a directory like this, and NTFS journals the names itself.
        #[cfg(unix)]
        if let Some(directory) = path.parent() {
            File::open(directory)?.sync_all()?;
        }
        Ok((journal, past))
    }

    /// Adds a record. `Ok` means that it is on the disk.
    pub fn append(&mut self, record: &Record) -> io::Result<()> {
        if self.broken {
            return Err(io::Error::other("the last write to the journal failed"));
        }
        self.write(&record.to_text())
    }

    /// After a failed write: cuts off what it left, and tries whether a write works again.
    /// Call it until it is `Ok`, then report `RecordingRepaired`.
    pub fn repair(&mut self) -> io::Result<()> {
        self.file.set_len(self.certain)?;
        // On its own first. Else a crash could leave a new line in front of old remains, and
        // damage in the middle refuses the whole journal.
        self.file.sync_all()?;
        let start = self.start.clone();
        self.write(&start)
    }

    fn write(&mut self, line: &str) -> io::Result<()> {
        self.broken = true;
        let end = self.certain + line.len() as u64;
        if end > MAX_LEN {
            return Err(io::Error::other("the journal is full"));
        }
        self.file.seek(SeekFrom::Start(self.certain))?;
        self.file.write_all(line.as_bytes())?;
        self.file.sync_all()?;
        self.certain = end;
        self.broken = false;
        Ok(())
    }
}

impl From<io::Error> for OpenError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InUse => write!(f, "another process has this session open"),
            Self::TooLarge => write!(f, "the approval journal is larger than {MAX_LEN} bytes"),
            Self::Unreadable(Unreadable { at }) => write!(
                f,
                "the approval journal cannot be read from byte {at} on, so nobody can say what \
                 already ran. It is damaged, or a newer PieCrust wrote it"
            ),
            Self::Io(error) => write!(f, "the approval journal: {error}"),
        }
    }
}

impl Error for OpenError {}
