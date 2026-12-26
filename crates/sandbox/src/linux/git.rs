//! What stands for the workspace's `.git` inside.
//!
//! A mount protects a path that is there. It cannot forbid a name, so the host's `.git` could
//! not be opened for writing without opening `config`, `hooks` and `commondir`, which make the
//! host's next git command run a program. So a git directory of the session's own is mounted in
//! that place. The caller has made it, and it borrows the host's objects, read-only.

use std::ffi::OsStr;
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use super::options::Options;
use super::relay::SOCKETS;
use super::scan::{Found, scan};
use super::start::{Running, existing, launch};
use crate::{Reading, Refusal, Work};

/// The session's git directory, in the session directory.
const PRIVATE: &str = "git";
/// Where the object store of the workspace's repository is inside. The name that it has outside
/// leads to the session's own there.
pub const HOST_OBJECTS: &str = "/run/piecrust/objects";

/// The `.git` of a workspace.
pub(super) struct DotGit {
    entry: PathBuf,
    /// `None` for a session without git.
    own: Option<Own>,
}

struct Own {
    git_dir: PathBuf,
    /// The host's.
    store: PathBuf,
    /// For a linked worktree, whose `.git` is a file: another one, that names `git_dir`.
    file: Option<PathBuf>,
}

/// Whether git takes no notice of what is there, because it is nothing or an empty folder.
pub(super) fn is_none(entry: &Path) -> bool {
    match fs::read_dir(entry) {
        Ok(mut entries) => entries.next().is_none(),
        Err(error) => error.kind() == io::ErrorKind::NotFound && !entry.is_symlink(),
    }
}

impl DotGit {
    /// `git_dir` is the common git directory, and `readable` what the policy opens.
    ///
    /// A workspace without a `.git` gets an empty one. git on the host does not take it for a
    /// repository, and nothing inside can put one in its place.
    pub(super) fn find(
        workspace: &Path,
        git_dir: &Path,
        session_dir: &Path,
        readable: &[PathBuf],
    ) -> Result<Self, Refusal> {
        let entry = workspace.join(".git");
        let moved = || Refusal::GitDirMoved(entry.clone());
        let private = session_dir.join(PRIVATE);
        let there = match fs::symlink_metadata(&entry) {
            // No mount can cover a link.
            Ok(there) if there.is_symlink() => return Err(moved()),
            there => there.ok(),
        };
        let own = match there {
            Some(there) if private.is_dir() => {
                let own = git_dir.join("objects");
                let store = fs::canonicalize(&own).map_err(|_| moved())?;
                // It can be a link, and the sandbox gets to read this.
                if store != own && !readable.iter().any(|root| store.starts_with(root)) {
                    return Err(moved());
                }
                let file = session_dir.join("gitfile");
                if there.is_file() {
                    write(&file, &format!("gitdir: {SOCKETS}/{PRIVATE}\n"))
                        .map_err(|_| Refusal::Unresolved(file.clone()))?;
                }
                Some(Own {
                    git_dir: private,
                    store,
                    file: there.is_file().then_some(file),
                })
            }
            // It was there when the caller made the session's own.
            None if private.is_dir() => return Err(moved()),
            Some(_) => None,
            None => {
                let made = DirBuilder::new().mode(0o700).create(&entry);
                made.map_err(|_| Refusal::Unresolved(entry.clone()))?;
                None
            }
        };
        Ok(Self { entry, own })
    }

    pub(super) fn is_open(&self) -> bool {
        self.own.is_some()
    }

    /// Puts the session's own in place of the host's.
    pub(super) fn show(&self, options: &mut Options) {
        let Some(own) = &self.own else {
            return options.hide(&self.entry);
        };
        match &own.file {
            Some(file) => {
                options.bind(&own.git_dir, format!("{SOCKETS}/{PRIVATE}"));
                options.bind_read_only(file, &self.entry);
            }
            None => options.bind(&own.git_dir, &self.entry),
        }
        lend(&own.store, options);
    }
}

/// Where the sandbox finds the [`cover`].
pub(super) const COVER: &str = "/run/piecrust/cover";
/// In it, what covers a `.git` that is a file.
pub(super) const COVER_FILE: &str = "gitfile";

/// Makes what covers the `.git` of another repository: one without commits, that finds nothing new
/// around it. Where an index has a link to a folder, git ends at a `.git` that is no repository,
/// and otherwise it takes the files for the workspace's.
pub(super) fn cover(session_dir: &Path) -> io::Result<PathBuf> {
    let cover = session_dir.join("cover");
    let mut folder = DirBuilder::new();
    folder.recursive(true).mode(0o700);
    for part in ["objects", "refs", "info"] {
        folder.create(cover.join(part))?;
    }
    write(&cover.join("HEAD"), "ref: refs/heads/closed\n")?;
    write(&cover.join("info/exclude"), "*\n")?;
    write(&cover.join(COVER_FILE), &format!("gitdir: {COVER}\n"))?;
    Ok(cover)
}

/// Writes a file that only this user can read.
fn write(path: &Path, text: &str) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true).mode(0o600);
    options.open(path)?.write_all(text.as_bytes())
}

/// Shows the store of the workspace's repository.
fn lend(store: &Path, options: &mut Options) {
    options.bind_read_only(store, HOST_OBJECTS);
    // The names in it may be relative, and then they lead nowhere from here. The caller has
    // listed those stores in the session's own directory.
    if store.join("info/alternates").exists() {
        options.empty(&Path::new(HOST_OBJECTS).join("info"));
    }
}

/// Shows a workspace, and closes in it what a session does not see. Only where `writable` is set
/// can anything be written, and then nothing that a session may not change. That goes by what lies
/// there now: a session that runs beside this can move only what it sees anyway,
/// because what is closed for it has to stay in its place.
///
/// `git_dir` is where the [`cover`] of the repositories goes. Without it they are closed.
fn show_work(
    work: &Work<'_>,
    root: &Path,
    git_dir: Option<&Path>,
    writable: bool,
    options: &mut Options,
) -> io::Result<()> {
    let mut found = Found::default();
    scan(root, true, true, &mut found).map_err(|refusal| io::Error::other(refusal.to_string()))?;
    if writable {
        options.bind(root, root);
        for path in &found.fixed {
            options.bind_read_only(path, path);
        }
    } else {
        options.bind_read_only(root, root);
    }
    let entry = root.join(".git");
    if entry.symlink_metadata().is_ok_and(|it| !it.is_symlink()) {
        options.hide(&entry);
    }
    if let Some(git_dir) = git_dir {
        let cover = cover(git_dir)?;
        options.bind_read_only(&cover, COVER);
        options.cover_repositories(&found, &cover);
    } else {
        found.unseen.append(&mut found.repositories);
    }
    let denied = work.denied.iter().map(|path| root.join(path));
    let denied = denied.filter(|path| path.symlink_metadata().is_ok());
    let closed = found.unseen.into_iter().chain(found.sockets);
    for path in closed.chain(found.secrets).chain(denied) {
        options.hide(&path);
    }
    Ok(())
}

/// The path as the disk has it, for a mount.
fn resolved(path: &Path) -> io::Result<String> {
    existing(path).map_err(|_| {
        let problem = format!("{} is not on disk or is not UTF-8", path.display());
        io::Error::new(io::ErrorKind::NotFound, problem)
    })
}

/// A sandbox that has only the system and these programs, and no way out.
fn only_reading(programs: &[&str]) -> Options {
    let mut options = Options::new(None);
    for program in programs {
        if !Path::new(program).starts_with("/usr") {
            options.bind_read_only(program, program);
        }
    }
    // A link to one of these, in place of a file that git reads whole, would have no end.
    for device in ["/dev/zero", "/dev/full", "/dev/random", "/dev/urandom"] {
        options.hide(Path::new(device));
    }
    options
}

/// Reads folders or one file of a workspace, in a sandbox that holds [`Work`] and nothing else of
/// the user's. `arguments` and what it writes are described in `reader.rs`. Handle it as
/// [`read_repository`].
///
/// ponytail: it looks through the whole workspace for what to close, each time that the user opens
/// a folder. Look only on the way to what is asked if a workspace is ever so large that this shows.
pub fn read_files(
    work: &Work<'_>,
    _developer_dir: &Path,
    helper: &Path,
    arguments: &[&str],
) -> io::Result<Running> {
    let (root, helper) = (resolved(work.root)?, resolved(helper)?);
    let mut options = only_reading(&[&helper]);
    show_work(work, Path::new(&root), None, false, &mut options)?;
    let mut words = vec![OsStr::new("read")];
    words.extend(arguments.iter().map(OsStr::new));
    let options = options.finish(Path::new(&root));
    launch(&options, &[], &helper, OsStr::new(&helper), &words, &[])
}

/// Changes files of a workspace, in a sandbox that holds [`Work`] and nothing else of the user's,
/// and there only that workspace can be written. What goes over its pipes is described in
/// `writer.rs`; one start takes several files. Handle it as [`read_repository`].
///
/// A mount covers what is there and cannot forbid a name, so the program refuses by itself to make
/// a `.git`, a `.env` file or what is denied.
pub fn write_files(work: &Work<'_>, _developer_dir: &Path, helper: &Path) -> io::Result<Running> {
    let (root, helper) = (resolved(work.root)?, resolved(helper)?);
    let mut options = only_reading(&[&helper]);
    show_work(work, Path::new(&root), None, true, &mut options)?;
    let options = options.finish(Path::new(&root));
    let mut words = vec![OsStr::new("put")];
    words.extend(work.denied.iter().map(OsStr::new));
    launch(&options, &[], &helper, OsStr::new(&helper), &words, &[])
}

/// Starts git on one git directory, in a sandbox of its own that has only this directory, the
/// object stores that it borrows from and the files of [`Reading::work`], all of them read-only,
/// and no way out. What it writes to stdout is as trustworthy as the program that wrote the
/// directory.
///
/// Without a probe: nothing that this could open is worth more than what a session sees, and a
/// `bwrap` that makes no sandbox starts nothing.
pub fn read_repository(reading: &Reading<'_>, arguments: &[&str]) -> io::Result<Running> {
    git(reading, arguments, false)
}

/// The same for a git that takes files of the workspace into this git directory, which is
/// `PieCrust`'s own: nothing else can be written. No mount keeps git from starting another
/// program, so the caller leaves no setting that names one, and shows no repository of the
/// workspace. What ran all the same could spoil that directory and nothing else.
pub fn record_repository(reading: &Reading<'_>, arguments: &[&str]) -> io::Result<Running> {
    git(reading, arguments, true)
}

fn git(reading: &Reading<'_>, arguments: &[&str], records: bool) -> io::Result<Running> {
    let helper = resolved(reading.helper)?;
    let developer_dir = resolved(reading.developer_dir)?;
    let git = format!("{developer_dir}/bin/git");
    let mut options = only_reading(&[&helper, &developer_dir]);
    let mut directory = "/".to_owned();
    if let Some(work) = &reading.work {
        directory = resolved(work.root)?;
        let git_dir = work.repositories.then_some(reading.git_dir);
        show_work(work, Path::new(&directory), git_dir, false, &mut options)?;
    }
    // The first is the repository's own.
    for (index, store) in reading.stores.iter().enumerate() {
        let store = resolved(store)?;
        match index {
            0 => lend(Path::new(&store), &mut options),
            _ => options.bind_read_only(&store, &store),
        }
    }
    let git_dir = format!("{SOCKETS}/{PRIVATE}");
    if records {
        options.bind(reading.git_dir, &git_dir);
    } else {
        options.bind_read_only(reading.git_dir, &git_dir);
    }
    let mut words = vec![OsStr::new("--git-dir"), OsStr::new(&git_dir)];
    words.extend(arguments.iter().map(OsStr::new));
    launch(
        &options.finish(Path::new(&directory)),
        &[],
        &helper,
        OsStr::new(&git),
        &words,
        &[
            ("PATH", "/usr/bin:/bin"),
            ("LC_ALL", "C"),
            ("GIT_CONFIG_NOSYSTEM", "1"),
            ("GIT_CONFIG_GLOBAL", "/dev/null"),
            ("GIT_ATTR_NOSYSTEM", "1"),
            ("GIT_NO_LAZY_FETCH", "1"),
            ("GIT_NO_REPLACE_OBJECTS", "1"),
            ("GIT_OPTIONAL_LOCKS", "0"),
        ],
    )
}
