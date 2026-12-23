//! What is different in the workspace since the session was opened, uncommitted and new files too.
//!
//! The program inside has written the files, their attributes and what git ignores. So the git that
//! reads them runs in a sandbox of its own, which holds the workspace without what is closed in
//! it, and writes nothing. It works with a git directory that is made here for this one look:
//! with none of the user's or the session's settings, so there is no filter and no program to
//! run, and with the attributes of the commit that it compares with. Another git, outside, only
//! puts the names of new files into that directory's index.

use std::fs::DirBuilder;
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use piecrust_core::Text;
use piecrust_protocol::Changes;

use super::{Commits, RECORD, Session, Staging, problem};
use crate::repository::write;

/// The git directory of one look.
const LOOK: &str = "ro/look";
/// Bytes of a diff. A [`Text`] holds as many.
const DIFF_LIMIT: u64 = 1 << 20;
/// Bytes of the names of new files. Long before that, the diff is full.
const NAMES_LIMIT: u64 = 16 << 20;
/// The commit to compare with where there is none: the tree without a file, by its content.
const NO_FILES: [(&str, &str); 2] = [
    ("sha1", "4b825dc642cb6eb9a060e54bf8d69288fbee4904"),
    (
        "sha256",
        "6ef19b41225c5369f1c104d45d8d85efa9b057b53b14b4b9b939dd74decc5321",
    ),
];

/// Leaves out every file whose name begins like this, the examples too.
const ENV_FILES: &str = ":(top,exclude,icase,glob)**/.env.*";
/// The three that the sandbox leaves open, in the only spelling that it does so for.
///
/// ponytail: a folder of such a name is open too, but the files in it do not show.
const EXAMPLES: [&str; 3] = [
    ":(top,glob)**/.env.example",
    ":(top,glob)**/.env.sample",
    ":(top,glob)**/.env.template",
];

/// Holds what git has written also when it is stopped.
#[derive(Clone, Default)]
struct Kept(Arc<Mutex<Vec<u8>>>);

impl io::Write for Kept {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        kept.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// How a git ended that reads for a screen.
pub(super) enum End {
    /// With this code.
    Code(i32),
    /// Its answer is cut.
    TooLong,
    TooLate,
}

/// The beginning of an answer, and why it is not all.
type Part = (Vec<u8>, Option<String>);

impl Commits {
    /// The difference between the workspace and the commit that this session was opened at. `Err`
    /// is a sentence for the user. It blocks, for at most this long and what a call that goes on
    /// still takes.
    ///
    /// What the sandbox closes is left out, and so are the files of submodules:
    /// [`Changes::LEFT_OUT`] says so.
    pub fn changes(&self, patience: Duration) -> Result<Changes, String> {
        self.looking(patience)?.changes()
    }

    /// The session, for a look that may take this long.
    pub(super) fn looking(&self, patience: Duration) -> Result<MutexGuard<'_, Session>, String> {
        let broken = |_| "앞선 시도가 도중에 끊겼습니다".to_owned();
        let mut session = self.0.lock().map_err(broken)?;
        // It goes when everything is out, and the session directory goes next.
        if !session.session_dir.join(RECORD).exists() {
            return Err("세션이 끝났습니다".to_owned());
        }
        session.host.until = Instant::now() + patience;
        Ok(session)
    }
}

impl Session {
    fn changes(&self) -> Result<Changes, String> {
        let look = Staging(self.session_dir.join(LOOK));
        DirBuilder::new()
            .mode(0o700)
            .create(&look.0)
            .map_err(problem)?;
        self.host.for_a_look(&look.0)?;

        let list = ["ls-files", "--others", "--exclude-standard", "-z", "--"];
        let (names, names_cut) = self.look_at_open(&look, &list, NAMES_LIMIT)?;
        self.add(&look, &names)?;

        let start = self.host.start.as_deref();
        let none = NO_FILES.iter().find(|(kind, _)| *kind == self.host.format);
        let start = start.or(none.map(|(_, tree)| *tree)).unwrap_or_default();
        let diff = [
            "--attr-source",
            start,
            "-c",
            "core.quotePath=false",
            // It reads longer files whole, to say only that they are different.
            "-c",
            "core.bigFileThreshold=16m",
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--ignore-submodules=all",
            start,
            "--",
        ];
        let (diff, cut) = self.look_at_open(&look, &diff, DIFF_LIMIT)?;
        let cut = cut.or(names_cut);
        let diff = Text::new(&String::from_utf8_lossy(&diff));
        if let (Some(why), "") = (&cut, diff.as_str()) {
            return Err(why.clone());
        }
        let long = (diff.dropped() > 0).then(too_long);
        let cut = cut.or(long);
        Ok(Changes {
            diff,
            cut: cut.map(|why| Text::new(&format!("{why}. 여기까지만 보입니다"))),
        })
    }

    /// Runs git on all that the sandbox leaves open: first without any `.env` file, then on the
    /// examples of one, since nothing brings back what a pathspec has excluded.
    fn look_at_open(&self, look: &Staging, arguments: &[&str], limit: u64) -> Result<Part, String> {
        let closed = self.closed();
        let mut paths: Vec<&str> = closed.iter().map(String::as_str).collect();
        let (mut found, mut cut) = self.look(look, &[arguments, &paths].concat(), limit)?;
        if cut.is_none() {
            paths.retain(|path| *path != ENV_FILES);
            paths.extend(EXAMPLES);
            let left = limit.saturating_sub(found.len() as u64);
            let (examples, why) = self.look(look, &[arguments, &paths].concat(), left)?;
            found.extend(examples);
            cut = why;
        }
        Ok((found, cut))
    }

    /// Pathspecs for all but what the sandbox closes. What it closes cannot be read, but the
    /// commit at the start may hold an older version.
    ///
    /// ponytail: git tells a denied name in another normalization apart. Then the old version
    /// shows, which code inside can read in the user's objects all the same.
    fn closed(&self) -> Vec<String> {
        let mut closed: Vec<String> = [
            ENV_FILES,
            ":(top,exclude,icase,glob)**/.env",
            ":(top,exclude,icase,glob)**/.env/**",
            ":(top,exclude,icase,glob)**/.env.*/**",
        ]
        .map(str::to_owned)
        .into();
        for path in &self.denied {
            closed.push(format!(":(top,exclude,icase,literal){path}"));
        }
        closed
    }

    /// Runs git on the workspace. An answer that is too long or takes too long ends early.
    fn look(&self, look: &Staging, arguments: &[&str], limit: u64) -> Result<Part, String> {
        let (kept, end) = self.read(&look.0, true, arguments, limit)?;
        let why = match end {
            End::Code(0) => return Ok((kept, None)),
            End::TooLong => too_long(),
            End::TooLate => "바뀐 내용을 제때 다 읽지 못했습니다".to_owned(),
            // It does not know an option.
            End::Code(129) => "이 git으로는 볼 수 없습니다. git 2.41 이상이 필요합니다".to_owned(),
            // What it says about it may hold words from inside.
            End::Code(_) => "git이 바뀐 파일을 다 읽지 못했습니다".to_owned(),
        };
        Ok((kept, Some(why)))
    }

    /// Like [`Session::confined`], and gives what has come also when it ends early.
    pub(super) fn read(
        &self,
        git_dir: &Path,
        with_workspace: bool,
        arguments: &[&str],
        limit: u64,
    ) -> Result<(Vec<u8>, End), String> {
        let kept = Kept::default();
        let answer = self.confined(git_dir, with_workspace, arguments, kept.clone(), limit);
        let mut kept = std::mem::take(&mut *kept.0.lock().unwrap_or_else(PoisonError::into_inner));
        let limit = usize::try_from(limit).unwrap_or(usize::MAX);
        let end = if kept.len() > limit {
            End::TooLong
        } else if Instant::now() >= self.host.until {
            End::TooLate
        } else {
            End::Code(answer?.0)
        };
        kept.truncate(limit);
        Ok((kept, end))
    }

    /// Puts new files into the index as empty ones, so that git compares them too.
    fn add(&self, look: &Staging, names: &[u8]) -> Result<(), String> {
        // A name that was cut off has no end.
        let names = names.split_inclusive(|byte| *byte == 0);
        let names = names.filter(|name| name.ends_with(b"\0"));
        let empty = "0".repeat(if self.host.format == "sha1" { 39 } else { 63 });
        let mut entries = Vec::new();
        // One that ends in `/` is another repository.
        for name in names.filter(|name| !name.ends_with(b"/\0")) {
            entries.extend([b"100644 ", empty.as_bytes(), b"1\t", name].concat());
        }
        let listed = look.0.join("new");
        write(&listed, &entries)?;
        let listed = std::fs::File::open(&listed).map_err(problem)?;
        let arguments = [
            // A name that means `.git` on another system is as good as any here.
            "-c",
            "core.protectHFS=false",
            "-c",
            "core.protectNTFS=false",
            "update-index",
            "--add",
            "--replace",
            "-z",
            "--index-info",
        ];
        let answer = self
            .host
            .run_elsewhere(&look.0, &look.0, &arguments, Stdio::from(listed))?;
        answer.line().map(drop).map_err(problem)
    }
}

fn too_long() -> String {
    "바뀐 내용이 너무 깁니다".to_owned()
}
