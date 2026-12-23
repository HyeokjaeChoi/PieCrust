//! Takes the settings away from repositories that a session leaves in the workspace.
//!
//! git on the host obeys every repository that it comes upon: `git add .` makes a link of one in
//! a folder, and the `git status` after that runs the program that its `config` names. Inside a
//! folder that is laid out like a bare repository any git command does, also that of a shell
//! prompt. The macOS sandbox lets no `.git` be made. Linux cannot forbid it, so there this
//! compares the workspace after the session, or before the next one if the session crashed,
//! with what was there when it started.
//!
//! What came new loses the one name without which git sees no repository: `HEAD` of a git
//! directory, or `.git` if that is a file or a link. Nothing is deleted, and who wants the
//! repository gives the name back.
//!
//! What this does not see: places outside the workspace, and repositories that were there
//! before and in which only something other than `HEAD`, `config` and `commondir` has changed.
//! The sandbox has to keep those of the kind `.git` closed.

use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::fs::{self, Metadata};
use std::hash::{BuildHasher, RandomState};
use std::io;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::repository::{small, write};

/// In the session directory, where nothing inside can write.
const RECORD: &str = "ro/repositories";
/// A session can make more folders than anyone waits for.
const TIME: Duration = Duration::from_mins(1);

/// The repositories that were in a workspace when a session started.
#[derive(Debug)]
pub struct Repositories {
    workspace: PathBuf,
    /// The common git directory of the workspace's own repository. Only the user writes there.
    common: Option<PathBuf>,
    /// One key for each: its path and what tells it from another one there.
    known: BTreeSet<Vec<u8>>,
}

/// A name that was taken away.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Renamed {
    pub from: PathBuf,
    pub to: PathBuf,
}

/// What [`Repositories::disarm`] has done. Tell the user each line of it.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Disarmed {
    pub renamed: Vec<Renamed>,
    /// Places that could not be looked at, or changed. A repository there still works.
    pub unchecked: Vec<PathBuf>,
}

impl fmt::Display for Renamed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "The session left a git repository in your workspace. git would run what its settings \
             name, so {:?} is {:?} now. Rename it back if you trust the repository.",
            self.from, self.to
        )
    }
}

/// What the walk comes upon: the entry that makes it a repository, and its key.
struct Repository {
    entry: PathBuf,
    key: Vec<u8>,
}

impl Repositories {
    /// Looks through the workspace of a session that is about to start, before anything of it
    /// runs, and writes what is there into the session directory. Both are resolved. `common` is
    /// the common git directory of the workspace's repository, if it has one.
    pub fn before(
        workspace: &Path,
        common: Option<&Path>,
        session_dir: &Path,
    ) -> Result<Self, String> {
        let mut found = Self {
            workspace: workspace.to_owned(),
            common: common.map(Path::to_owned),
            known: BTreeSet::new(),
        };
        let mut known = BTreeSet::new();
        // What cannot be read now is new if it can be read later.
        found.walk(|repository| {
            known.insert(repository.key);
            Ok(())
        });
        found.known = known;

        let common = common.unwrap_or(Path::new(""));
        let mut record = Vec::new();
        let paths = [workspace, common].map(|path| path.as_os_str().as_bytes());
        let known = found.known.iter().map(Vec::as_slice);
        for field in paths.into_iter().chain(known) {
            record.extend([field, b"\0"].concat());
        }
        let half = session_dir.join("ro/repositories.new");
        write(&half, &record)?;
        fs::rename(&half, session_dir.join(RECORD)).map_err(|error| error.to_string())?;
        Ok(found)
    }

    /// The same from the directory of a session whose process is gone. `None` if it had not got
    /// that far.
    pub fn left_in(session_dir: &Path) -> Result<Option<Self>, String> {
        let Some(record) = small(&session_dir.join(RECORD))? else {
            return Ok(None);
        };
        let mut fields = record.split(|byte| *byte == 0).map(<[u8]>::to_vec);
        let mut path = || {
            fields
                .next()
                .map(|path| PathBuf::from(OsString::from_vec(path)))
        };
        let (Some(workspace), Some(common)) = (path(), path()) else {
            return Err("the record of the session is not understood".to_owned());
        };
        Ok(Some(Self {
            workspace,
            common: Some(common).filter(|common| common.is_absolute()),
            known: fields.collect(),
        }))
    }

    /// Takes the name away from every repository that was not there before. Call it when nothing
    /// of the session runs any more. Calling it again does no harm.
    pub fn disarm(&self) -> Disarmed {
        let mut renamed = Vec::new();
        let unchecked = self.walk(|repository| {
            if self.known.contains(&repository.key) {
                return Ok(());
            }
            let from = repository.entry;
            let folder = from.parent().unwrap_or(&self.workspace);
            // ponytail: another session in the same workspace can put a link in place of the
            // folder right after this look, and one name elsewhere changes. `renameat` ends that,
            // if two sessions at a time in one workspace ever become ordinary.
            if fs::canonicalize(folder)? != folder {
                return Err(io::Error::other("a folder was replaced"));
            }
            let tag = RandomState::new().hash_one(0_u8) >> 16;
            let mut name = from.file_name().unwrap_or_default().to_owned();
            name.push(format!(".piecrust-{tag:012x}"));
            let to = folder.join(name);
            fs::rename(&from, &to)?;
            renamed.push(Renamed { from, to });
            Ok(())
        });
        Disarmed { renamed, unchecked }
    }

    /// Calls `each` for every repository in the workspace but the workspace's own, and returns
    /// the places where that failed. Links are not followed.
    fn walk(&self, mut each: impl FnMut(Repository) -> io::Result<()>) -> Vec<PathBuf> {
        let until = Instant::now() + TIME;
        let mut unchecked = Vec::new();
        let mut to_read = vec![self.workspace.clone()];
        while let Some(folder) = to_read.pop() {
            if Instant::now() > until {
                unchecked.push(folder);
                break;
            }
            let Ok(found) = self.look(&folder, &mut to_read) else {
                unchecked.push(folder);
                continue;
            };
            for repository in found {
                let entry = repository.entry.clone();
                if each(repository).is_err() {
                    unchecked.push(entry);
                }
            }
        }
        unchecked
    }

    /// Reads one folder: whether it is a git directory, whether it holds a `.git` that is no
    /// folder, and which folders are below it.
    fn look(&self, folder: &Path, to_read: &mut Vec<PathBuf>) -> io::Result<Vec<Repository>> {
        let mut found = Vec::new();
        let mut below = Vec::new();
        let mut head = None;
        let (mut objects, mut refs, mut elsewhere) = (false, false, false);
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            let (name, path, kind) = (entry.file_name(), entry.path(), entry.file_type()?);
            // Some disks do not tell cases apart.
            let is = |other: &str| name.eq_ignore_ascii_case(other);
            if kind.is_dir() {
                if self.common.as_ref() != Some(&path) {
                    below.push(path);
                }
            } else if is("HEAD") {
                head = Some(path);
            } else if is(".git") && !self.of_the_user(&path) {
                let key = key(&path, &[&path], true);
                found.push(Repository { entry: path, key });
            }
            objects |= is("objects");
            refs |= is("refs");
            elsewhere |= is("commondir");
        }
        // git looks at the others only where it finds this one.
        if let Some(head) = head.filter(|_| elsewhere || (objects && refs)) {
            // The sandbox keeps a `.git` closed that was there before: what changes in it is the
            // user's work.
            let usual = folder
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case(".git"));
            let key = if usual {
                key(&head, &[folder], false)
            } else {
                let more = ["config", "commondir"].map(|name| folder.join(name));
                key(&head, &[&head, &more[0], &more[1]], true)
            };
            if usual && self.known.contains(&key) {
                return Ok(found);
            }
            found.push(Repository { entry: head, key });
        }
        to_read.append(&mut below);
        Ok(found)
    }

    /// Whether this `.git` file leads to a git directory that lies in the workspace's own: that
    /// of a submodule or of a linked worktree.
    fn of_the_user(&self, file: &Path) -> bool {
        let leads = || {
            let common = self.common.as_ref()?;
            let text = small(file).ok()??;
            let named = text.strip_prefix(b"gitdir: ")?;
            let named = named.strip_suffix(b"\n").unwrap_or(named);
            let git_dir = fs::canonicalize(file.parent()?.join(OsStr::from_bytes(named))).ok()?;
            let ours = ["modules", "worktrees"].map(|part| common.join(part));
            Some(ours.iter().any(|part| git_dir.starts_with(part)))
        };
        // Anything else could hold up who opens it.
        fs::symlink_metadata(file).is_ok_and(|found| found.is_file()) && leads() == Some(true)
    }
}

/// Tells a repository from every other one at this place: by which files these are and, if
/// asked, by when something about them has changed last. Nobody can set that time.
fn key(entry: &Path, files: &[&Path], with_time: bool) -> Vec<u8> {
    let mut key = entry.as_os_str().as_bytes().to_vec();
    for file in files {
        let state = |found: Metadata| {
            let time = (with_time).then(|| (found.ctime(), found.ctime_nsec()));
            format!(" {}:{}:{time:?}", found.dev(), found.ino())
        };
        let found = fs::symlink_metadata(file).ok();
        key.extend(found.map_or(" -".to_owned(), state).into_bytes());
    }
    key
}
