//! What is different in the workspace since the session was opened, uncommitted and new files too.
//!
//! The program inside has written the files, their attributes and what git ignores. So the git that
//! reads them runs in a sandbox of its own, which holds the workspace without what is closed in
//! it, and writes nothing. It works with a git directory that is made here for this one look:
//! with none of the user's or the session's settings, so there is no filter and no program to
//! run, and with the attributes of the commit that it compares with. Another git, outside, only
//! puts the names of new files into that directory's index.
//!
//! What git ignores is not in the diff. If the session has written the rule, that is counted.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::DirBuilder;
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use piecrust_core::Text;
use piecrust_policy::path::commit_touches_closed;
use piecrust_protocol::Changes;
use piecrust_protocol::diff::shown;
use piecrust_sandbox::{Ended, Running, Work};

use super::{Commits, RECORD, Session, Staging, problem};
use crate::files::NAMES_LIMIT;
use crate::repository::{keeping_time, read_all, write};

/// The git directory of one look.
const LOOK: &str = "ro/look";
/// Bytes of a diff. A [`Text`] holds as many.
const DIFF_LIMIT: u64 = 1 << 20;
/// Files with rules that are compared with what they were. All others count as the session's.
const IGNORE_FILES: usize = 100;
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
pub(crate) struct Kept(Arc<Mutex<Vec<u8>>>);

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
pub(crate) type Part = (Vec<u8>, Option<String>);

/// What git says of the files of a workspace, for [`Files`](crate::Files).
pub(crate) struct Names {
    /// Those of the commit and the new ones, as `ls-files -t -s -z` writes them.
    pub(crate) all: Part,
    pub(crate) modified: Part,
    pub(crate) ignored: Part,
}

impl Commits {
    /// The difference between the workspace and the commit that this session was opened at. `Err`
    /// is a sentence for the user. It blocks, for at most this long and what a call that goes on
    /// still takes.
    ///
    /// What the sandbox closes is left out, and so are the files of submodules:
    /// [`Changes::LEFT_OUT`] says so.
    pub fn changes(&self, patience: Duration) -> Result<Changes, String> {
        let session = self.looking(patience)?;
        let look = session.begin_look()?;
        let mut changes = session.changes(&look)?;
        // Last, so that nothing in there takes the time of the diff.
        changes.hidden = session.hidden(&look);
        Ok(changes)
    }

    /// Every file of the workspace, for [`Files`](crate::Files). It blocks like
    /// [`changes`](Self::changes).
    pub(crate) fn names(&self, patience: Duration) -> Result<Names, String> {
        self.looking(patience)?.names()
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
    /// Makes the git directory of a look, for as long as it takes.
    pub(super) fn begin_look(&self) -> Result<Staging, String> {
        let look = Staging(self.session_dir.join(LOOK));
        DirBuilder::new()
            .mode(0o700)
            .create(&look.0)
            .map_err(problem)?;
        self.host.for_a_look(&look.0, &self.stores)?;
        Ok(look)
    }

    /// The commit to compare with.
    fn since(&self) -> &str {
        self.host.start.as_deref().unwrap_or(self.no_files())
    }

    pub(super) fn no_files(&self) -> &'static str {
        let none = NO_FILES.iter().find(|(kind, _)| *kind == self.host.format);
        none.map(|(_, tree)| *tree).unwrap_or_default()
    }

    fn names(&self) -> Result<Names, String> {
        let look = self.begin_look()?;
        let all = [
            "ls-files",
            "-t",
            "-s",
            "-z",
            "--cached",
            "--others",
            "--deleted",
        ];
        let all = [&all[..], &["--exclude-standard", "--"]].concat();
        let ignored = [
            "ls-files",
            "-z",
            "--others",
            "--ignored",
            "--exclude-standard",
        ];
        let ignored = [&ignored[..], &["--directory"]].concat();
        let modified = [
            "-c",
            "core.bigFileThreshold=16m",
            "diff",
            "--name-only",
            "--no-renames",
            "--diff-filter=MT",
            "-z",
            "--no-ext-diff",
            "--no-textconv",
            "--ignore-submodules=all",
            self.since(),
            "--",
        ];
        Ok(Names {
            all: self.look_at_open(&look, true, &all, NAMES_LIMIT)?,
            modified: self.look_at_open(&look, false, &modified, NAMES_LIMIT)?,
            ignored: self.look(&look, true, &ignored, NAMES_LIMIT)?,
        })
    }

    /// Without counting what is hidden.
    pub(super) fn changes(&self, look: &Staging) -> Result<Changes, String> {
        let list = ["ls-files", "--others", "--exclude-standard", "-z", "--"];
        let (names, names_cut) = self.look_at_open(look, true, &list, NAMES_LIMIT)?;
        self.add(look, &names)?;

        let start = self.since();
        let diff = [
            "--attr-source",
            start,
            "-c",
            "core.quotePath=false",
            // It reads longer files whole, to say only that they are different.
            "-c",
            "core.bigFileThreshold=16m",
            "diff",
            // Tells a discard what was shown.
            "--full-index",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--ignore-submodules=all",
            start,
            "--",
        ];
        let (diff, cut) = self.look_at_open(look, false, &diff, DIFF_LIMIT)?;
        let cut = cut.or(names_cut);
        let (diff, paths) = shown(&diff);
        if let (Some(why), "") = (&cut, diff.as_str()) {
            return Err(why.clone());
        }
        let long = (diff.dropped() > 0).then(too_long);
        let cut = cut.or(long);
        Ok(Changes {
            diff,
            paths,
            cut: cut.map(|why| Text::new(&format!("{why}. 여기까지만 보입니다"))),
            hidden: None,
        })
    }

    /// How many new files git leaves out for a rule that the session has written. `None` if not
    /// all of them could be read.
    fn hidden(&self, look: &Staging) -> Option<u32> {
        let whole = |part: Result<Part, String>| part.ok().filter(|(_, cut)| cut.is_none());
        let list = [
            "ls-files",
            "-z",
            "--others",
            "--ignored",
            "--exclude-standard",
            "--directory",
        ];
        let (ignored, _) = whole(self.look(look, true, &list, NAMES_LIMIT))?;
        let names: Vec<&[u8]> = ignored.split_inclusive(|byte| *byte == 0).collect();
        // A folder with a rule in it for all that it holds is there with each of its files.
        let twice = |at: usize, name: &[u8]| {
            let folder = name.strip_suffix(b"\0").filter(|name| name.ends_with(b"/"));
            let next = names.get(at + 1);
            folder.is_some_and(|folder| next.is_some_and(|next| next.starts_with(folder)))
        };
        let closed = |name: &[u8]| {
            let name = String::from_utf8_lossy(name);
            commit_touches_closed(name.trim_end_matches(['/', '\0']), &self.denied)
        };
        let asked = names.iter().enumerate();
        let asked = asked.filter(|(at, name)| !twice(*at, name) && !closed(name));
        let asked: Vec<u8> = asked.flat_map(|(_, name)| name.iter().copied()).collect();
        if asked.is_empty() {
            return Some(0);
        }

        let why = ["check-ignore", "--no-index", "-v", "-z", "--stdin"];
        let limit = 8 * NAMES_LIMIT;
        let run =
            |kept| self.confined_with(asked, &look.0, Some(self.work(true)), &why, kept, limit);
        let (rules, _) = whole(partly(run, limit, self.host.until))?;
        let changed = [
            "diff",
            "--name-only",
            "--no-renames",
            "-z",
            "--no-ext-diff",
            "--no-textconv",
            "--ignore-submodules=all",
            self.since(),
            "--",
            ":(top,glob)**/.gitignore",
        ];
        let (changed, _) = whole(self.look(look, false, &changed, NAMES_LIMIT))?;
        let changed: BTreeSet<&[u8]> = changed.split(|byte| *byte == 0).collect();

        // The file with the rule, its line there, the rule, and what it is about.
        let rules: Vec<&[u8]> = rules.split(|byte| *byte == 0).collect();
        let mut earlier: BTreeMap<&[u8], Option<Vec<u8>>> = BTreeMap::new();
        let mut hidden = 0;
        for [file, _, rule, _] in rules.as_chunks::<4>().0 {
            // The others are the user's own, and not in the workspace.
            if *file != b".gitignore" && !file.ends_with(b"/.gitignore") {
                continue;
            }
            if !earlier.contains_key(file) && earlier.len() < IGNORE_FILES {
                earlier.insert(file, self.at_the_start(file));
            }
            let same = match earlier.get(file) {
                Some(Some(_)) if !changed.contains(file) => true,
                // Where one rule takes back another, a line alone says nothing.
                Some(Some(earlier)) => {
                    let mut lines = earlier.split(|byte| *byte == b'\n');
                    !earlier.contains(&b'!') && lines.any(|line| line.trim_ascii_end() == *rule)
                }
                _ => false,
            };
            hidden += u32::from(!same);
        }
        Some(hidden)
    }

    /// The content of a file when the session was opened, if it was there.
    fn at_the_start(&self, file: &[u8]) -> Option<Vec<u8>> {
        let name = format!("{}:{}", self.since(), str::from_utf8(file).ok()?);
        let ask = ["cat-file", "blob", &name];
        let answer = self.host.run(&ask);
        let answer = answer.ok().filter(|answer| answer.code == Some(0))?;
        Some(answer.stdout)
    }

    /// Runs git on all that the sandbox leaves open: first without any `.env` file, then on the
    /// examples of one, since nothing brings back what a pathspec has excluded.
    fn look_at_open(
        &self,
        look: &Staging,
        repositories: bool,
        arguments: &[&str],
        limit: u64,
    ) -> Result<Part, String> {
        let closed = closed(&self.denied);
        let mut paths: Vec<&str> = closed.iter().map(String::as_str).collect();
        let (mut found, mut cut) =
            self.look(look, repositories, &[arguments, &paths].concat(), limit)?;
        if cut.is_none() {
            paths.retain(|path| *path != ENV_FILES);
            paths.extend(EXAMPLES);
            let left = limit.saturating_sub(found.len() as u64);
            let (examples, why) =
                self.look(look, repositories, &[arguments, &paths].concat(), left)?;
            found.extend(examples);
            cut = why;
        }
        Ok((found, cut))
    }

    /// Runs git on the workspace. An answer that is too long or takes too long ends early.
    ///
    /// Only a git that looks for new files needs to see the `repositories` below, to leave them
    /// alone. One that compares gives up when it cannot read the settings of a submodule, and one
    /// that it does not see is not checked out.
    fn look(
        &self,
        look: &Staging,
        repositories: bool,
        arguments: &[&str],
        limit: u64,
    ) -> Result<Part, String> {
        let run = |kept| {
            let work = Some(self.work(repositories));
            self.confined(&look.0, work, arguments, kept, limit)
        };
        partly(run, limit, self.host.until)
    }

    fn work(&self, repositories: bool) -> Work<'_> {
        Work {
            root: &self.workspace,
            denied: &self.denied,
            repositories,
        }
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
        keeping_time(&look.0.join("index"), || {
            let listed = Stdio::from(listed);
            let answer = self
                .host
                .run_elsewhere(&look.0, &look.0, &arguments, listed)?;
            answer.line().map(drop).map_err(problem)
        })
    }
}

/// Pathspecs for all but what the sandbox closes. What it closes cannot be read, but the commit at
/// the start may hold an older version.
///
/// ponytail: git tells a denied name in another normalization apart. Then the old version shows,
/// which code inside can read in the user's objects all the same.
pub(crate) fn closed(denied: &[String]) -> Vec<String> {
    let mut closed: Vec<String> = [
        ENV_FILES,
        ":(top,exclude,icase,glob)**/.env",
        ":(top,exclude,icase,glob)**/.env/**",
        ":(top,exclude,icase,glob)**/.env.*/**",
    ]
    .map(str::to_owned)
    .into();
    for path in denied {
        closed.push(closed_one(path));
    }
    closed
}

pub(crate) fn closed_one(path: &str) -> String {
    format!(":(top,exclude,icase,literal){path}")
}

/// Runs a git that may be stopped, and keeps what it has written until then.
pub(crate) fn partly(
    run: impl FnOnce(Kept) -> Result<(i32, Kept), String>,
    limit: u64,
    until: Instant,
) -> Result<Part, String> {
    let (kept, end) = read(run, limit, until)?;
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

/// Like [`partly`], for one who has other words for its end.
pub(super) fn read(
    run: impl FnOnce(Kept) -> Result<(i32, Kept), String>,
    limit: u64,
    until: Instant,
) -> Result<(Vec<u8>, End), String> {
    let kept = Kept::default();
    let answer = run(kept.clone());
    let mut kept = std::mem::take(&mut *kept.0.lock().unwrap_or_else(PoisonError::into_inner));
    let limit = usize::try_from(limit).unwrap_or(usize::MAX);
    let end = if kept.len() > limit {
        End::TooLong
    } else if Instant::now() >= until {
        End::TooLate
    } else {
        End::Code(answer?.0)
    };
    kept.truncate(limit);
    Ok((kept, end))
}

/// Collects the answer of a program that only reads, and its exit code. It is stopped if it writes
/// too much or takes too long.
pub(crate) fn collect<S: io::Write + Send + 'static>(
    mut running: Running,
    sink: S,
    limit: u64,
    until: Instant,
) -> io::Result<(i32, S)> {
    drop(running.stdin.take());
    let (stdout, stderr) = (running.stdout.take(), running.stderr.take());
    let read = read_all(stdout, stderr, sink, limit, until);
    // Both pipes are at their ends once the sandbox is empty.
    let ended = match &read {
        Ok(_) => running.wait(),
        Err(_) => running.end(),
    };
    let (sink, _) = read?;
    match ended? {
        Ended::Exited(code) => Ok((code, sink)),
        Ended::SurvivorsPossible => Err(io::Error::other("끝나지 않았습니다")),
    }
}

fn too_long() -> String {
    "바뀐 내용이 너무 깁니다".to_owned()
}
