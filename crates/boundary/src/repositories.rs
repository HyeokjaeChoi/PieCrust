//! Takes the settings away from repositories that a session leaves in the workspace.
//!
//! git on the host obeys every repository that it comes upon: `git add .` makes a link of one in
//! a folder, and the `git status` after that runs the program that its `config` names. Inside a
//! folder that is laid out like a bare repository any git command does, also that of a shell
//! prompt. The macOS sandbox lets no `.git` be made, so there only the second kind is left. Linux
//! cannot forbid either. So this compares the workspace after the session, or at the next start
//! if the session crashed, with what was there before it.
//!
//! What came new loses the one name without which git sees no repository: `HEAD` of a git
//! directory, or `.git` if that is a file or a link. Nothing is deleted, and who wants the
//! repository gives the name back.
//!
//! What this does not see: places outside the workspace, what a commit holds and a `git checkout`
//! puts back, and repositories that were there before and in which only something other than
//! `HEAD`, `config`, `commondir` and the hooks has changed. The sandbox has to keep those of the
//! kind `.git` closed.

use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::hash::{BuildHasher, RandomState};
use std::io::{self, Read};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use piecrust_sandbox::folder::{FileType, OpenFolder, Stat};

use crate::commits::{Disarmed, Renamed};
use crate::repository::{SMALL, write_whole};

/// In the session directory, where nothing inside can write.
const RECORD: &str = "ro/repositories";
/// How long a start looks. The user waits for it. 50,000 files take less than half a second.
const LOOK_TIME: Duration = Duration::from_secs(20);
/// Folders that wait to be read. A session can make more than fit into the memory.
const WAITING: usize = 1 << 18;
/// Hooks of one repository that are looked at one by one.
const HOOKS: usize = 64;

/// Whether the sandbox lets a `.git` be made, or one that is there be changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DotGit {
    /// It does not. So each one is the user's, also one that is new, and nobody touches it.
    Closed,
    Open,
}

/// The repositories that were in a workspace when a session started.
struct Known {
    workspace: PathBuf,
    /// The common git directory of the workspace's own repository. Only the user writes there.
    common: Option<PathBuf>,
    dot_git: DotGit,
    /// One key for each: its path and what tells it from another one there.
    keys: BTreeSet<Vec<u8>>,
    /// Where the look did not get to. What lies there may be the user's.
    skipped: BTreeSet<PathBuf>,
}

/// What the walk comes upon: the entry that makes it a repository, and its key.
struct Repository {
    entry: PathBuf,
    key: Vec<u8>,
}

/// The places that a walk has not dealt with.
#[derive(Default)]
struct Missed {
    failed: Vec<PathBuf>,
    /// It did not get there: there was too much, or no time.
    skipped: Vec<PathBuf>,
}

/// Looks through the workspace of a session that is about to start, before anything of it runs,
/// and writes what is there into the session directory. Both are resolved. `common` is the common
/// git directory of the workspace's repository, if it has one.
pub fn remember(
    workspace: &Path,
    common: Option<&Path>,
    dot_git: DotGit,
    session_dir: &Path,
) -> Result<(), String> {
    let known = Known {
        workspace: workspace.to_owned(),
        common: common.map(Path::to_owned),
        dot_git,
        keys: BTreeSet::new(),
        skipped: BTreeSet::new(),
    };
    let mut record = Vec::new();
    let mut add = |kind: &[u8], field: &[u8]| record.extend([kind, field, b"\0"].concat());
    add(b"W", workspace.as_os_str().as_bytes());
    if let Some(common) = common {
        add(b"C", common.as_os_str().as_bytes());
    }
    if dot_git == DotGit::Closed {
        add(b"D", b"");
    }
    if let Some(itself) = common.and_then(identity) {
        add(b"I", itself.as_bytes());
    }
    // What cannot be read now is new if it can be read later: code inside can open a folder.
    let missed = known.walk(Instant::now() + LOOK_TIME, |_, repository| {
        add(b"K", &repository.key);
        Ok(())
    });
    for folder in missed.skipped {
        add(b"S", folder.as_os_str().as_bytes());
    }
    write_whole(&session_dir.join(RECORD), &record)
}

/// Takes the name away from every repository in the workspace that was not there when the session
/// of this directory started. Call it when nothing of the session runs any more, at its end or at
/// a later start. It works once: whoever gives a name back keeps it.
pub fn disarm(session_dir: &Path, until: Instant) -> Result<Disarmed, String> {
    let file = session_dir.join(RECORD);
    let problem = |error: io::Error| format!("{}: {error}", file.display());
    let record = match fs::read(&file) {
        // It had not got that far, or this has been done.
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Disarmed::default()),
        record => record.map_err(problem)?,
    };
    let known = Known::from_record(&record).ok_or("세션의 기록을 읽을 수 없습니다")?;
    let disarmed = known.disarm(until);
    fs::remove_file(&file).map_err(problem)?;
    Ok(disarmed)
}

impl Known {
    fn from_record(record: &[u8]) -> Option<Self> {
        let fields: Vec<(&u8, &[u8])> = (record.split(|byte| *byte == 0))
            .filter_map(<[u8]>::split_first)
            .collect();
        let all = |wanted: u8| {
            let of_kind = fields.iter().filter(move |(kind, _)| **kind == wanted);
            of_kind.map(|(_, field)| field.to_vec())
        };
        let path = |field| PathBuf::from(OsString::from_vec(field));
        let dot_git = match all(b'D').next() {
            Some(_) => DotGit::Closed,
            None => DotGit::Open,
        };
        let itself = all(b'I').next();
        // The sandbox has covered the one that was there. If the user has removed it since, the
        // cover went with it, and the session may have made or changed what is there now.
        let covered = |common: &PathBuf| {
            dot_git == DotGit::Closed || identity(common).map(String::into_bytes) == itself
        };
        Some(Self {
            workspace: all(b'W').next().map(path)?,
            common: all(b'C').next().map(path).filter(covered),
            dot_git,
            keys: all(b'K').collect(),
            skipped: all(b'S').map(path).collect(),
        })
    }

    fn disarm(&self, until: Instant) -> Disarmed {
        let mut renamed = Vec::new();
        let missed = self.walk(until, |open, repository| {
            if self.keys.contains(&repository.key) {
                return Ok(());
            }
            let from = repository.entry;
            let tag = RandomState::new().hash_one(0_u8) >> 16;
            let old = from.file_name().unwrap_or_default();
            let mut new = old.to_owned();
            new.push(format!(".piecrust-{tag:012x}"));
            open.rename(old, &new)?;
            let to = from.with_file_name(new);
            renamed.push(Renamed { from, to });
            Ok(())
        });
        let mut unchecked = missed.failed;
        unchecked.extend(missed.skipped);
        Disarmed { renamed, unchecked }
    }

    /// Calls `each` for every repository in the workspace but the workspace's own, with the folder
    /// that its entry is in. Links are not followed. Something of the session may have outlived it,
    /// or another session is at work here, and either can put a link to any place of the user where
    /// a folder was. So all that is done with a folder is done with the one that is open.
    fn walk(
        &self,
        until: Instant,
        mut each: impl FnMut(&OpenFolder, Repository) -> io::Result<()>,
    ) -> Missed {
        let mut missed = Missed::default();
        let mut to_read = vec![self.workspace.clone()];
        while let Some(folder) = to_read.pop() {
            if self.skipped.contains(&folder) {
                missed.skipped.push(folder);
                continue;
            }
            let looked = enter(&folder).and_then(|open| {
                let found = self.look(&open, &folder, until, &mut to_read)?;
                Ok(found.map(|found| (open, found)))
            });
            let (open, found) = match looked {
                Ok(Some(looked)) => looked,
                Ok(None) => {
                    missed.skipped.push(folder);
                    break;
                }
                Err(_) => {
                    missed.failed.push(folder);
                    continue;
                }
            };
            for repository in found {
                let entry = repository.entry.clone();
                if each(&open, repository).is_err() {
                    missed.failed.push(entry);
                }
            }
        }
        missed.skipped.append(&mut to_read);
        missed
    }

    /// Reads one folder: whether it is a git directory, whether it holds a `.git` that is no
    /// folder, and which folders are below it. `None` if there is too much, or no time.
    fn look(
        &self,
        open: &OpenFolder,
        folder: &Path,
        until: Instant,
        to_read: &mut Vec<PathBuf>,
    ) -> io::Result<Option<Vec<Repository>>> {
        let mut found = Vec::new();
        let mut below = Vec::new();
        let mut head = None;
        let (mut objects, mut refs, mut elsewhere) = (false, false, false);
        for entry in open.entries()? {
            if Instant::now() >= until || to_read.len() + below.len() > WAITING {
                return Ok(None);
            }
            let (name, kind) = entry?;
            let path = folder.join(&name);
            // Some disks do not tell cases apart.
            let is = |other: &str| name.eq_ignore_ascii_case(other);
            let closed = self.dot_git == DotGit::Closed && is(".git");
            if kind.is_dir() {
                if self.common.as_ref() != Some(&path) && !closed {
                    below.push(path);
                }
            } else if is("HEAD") {
                head = Some(path);
            } else if is(".git") && !closed && !(kind.is_file() && self.of_the_user(open, &path)) {
                let key = key(&path, [open.about(&name)], true);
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
                key(&head, [open.about(".".as_ref())], false)
            } else {
                let parts = ["HEAD", "config", "commondir", "hooks"];
                let parts = parts.map(|name| open.about(name.as_ref()));
                key(&head, parts.into_iter().chain(hooks(folder)), true)
            };
            if usual && self.keys.contains(&key) {
                // Neither does anybody look below it: its submodules change with it.
                return Ok(Some(found));
            }
            found.push(Repository { entry: head, key });
        }
        to_read.append(&mut below);
        Ok(Some(found))
    }

    /// Whether this `.git` file leads to a git directory that lies in the workspace's own: that
    /// of a submodule or of a linked worktree.
    fn of_the_user(&self, open: &OpenFolder, file: &Path) -> bool {
        let leads = || {
            let common = self.common.as_ref()?;
            let mut text = Vec::new();
            let opened = open.file(file.file_name()?).ok()?;
            opened.take(SMALL).read_to_end(&mut text).ok()?;
            let named = text.strip_prefix(b"gitdir: ")?;
            let named = named.strip_suffix(b"\n").unwrap_or(named);
            let git_dir = fs::canonicalize(file.parent()?.join(OsStr::from_bytes(named))).ok()?;
            let ours = ["modules", "worktrees"].map(|part| common.join(part));
            Some(ours.iter().any(|part| git_dir.starts_with(part)))
        };
        leads() == Some(true)
    }
}

/// What tells the hooks in this folder apart, by name. The user may have made a link of `hooks`: of
/// what it leads to nothing is read or changed, and only this is asked.
fn hooks(folder: &Path) -> Vec<io::Result<Stat>> {
    let hooks = fs::canonicalize(folder.join("hooks")).and_then(|hooks| OpenFolder::open(&hooks));
    let Ok(hooks) = hooks else {
        return Vec::new();
    };
    let names = hooks.entries().into_iter().flatten().flatten();
    let mut names: Vec<(OsString, FileType)> = names.take(HOOKS).collect();
    names.sort_by(|one, other| one.0.cmp(&other.0));
    names.iter().map(|(name, _)| hooks.about(name)).collect()
}

/// Opens a folder where code inside writes, or may write, by its path, which was resolved. Fails if
/// a link is on the way by now.
pub(crate) fn enter(folder: &Path) -> io::Result<OpenFolder> {
    let open = OpenFolder::open(folder)?;
    #[cfg(test)]
    tests::entered(folder);
    Ok(open)
}

/// Tells a folder from one that takes its place, also where the disk gives the number of the first
/// to the second.
fn identity(folder: &Path) -> Option<String> {
    let found = fs::metadata(folder).ok()?;
    let made = found.created().ok();
    Some(format!("{}:{}:{made:?}", found.dev(), found.ino()))
}

/// Tells a repository from every other one at this place: by which files these are and, if
/// asked, by when something about them has changed last. Nobody can set that time.
fn key(
    entry: &Path,
    files: impl IntoIterator<Item = io::Result<Stat>>,
    with_time: bool,
) -> Vec<u8> {
    let mut key = entry.as_os_str().as_bytes().to_vec();
    for file in files {
        let state = |found: Stat| {
            let time = (with_time).then_some((found.st_ctime, found.st_ctime_nsec));
            format!(" {}:{}:{time:?}", found.st_dev, found.st_ino)
        };
        key.extend(file.map_or(" -".to_owned(), state).into_bytes());
    }
    key
}

#[cfg(test)]
pub(crate) mod tests {
    use std::cell::RefCell;
    use std::fs::{self, Permissions};
    use std::hash::{BuildHasher, RandomState};
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    use super::{DotGit, disarm, enter, remember};

    type Then = (PathBuf, Box<dyn FnOnce()>);
    thread_local! {
        static THEN: RefCell<Option<Then>> = const { RefCell::new(None) };
    }

    pub(super) fn entered(folder: &Path) {
        let due = THEN.with_borrow_mut(|then| then.take_if(|(at, _)| at == folder));
        if let Some((_, then)) = due {
            then();
        }
    }

    /// The next time that this thread has opened `folder`, and before it does anything with it, a
    /// link to `other` takes its place, and it goes to `aside` beside it. Nobody can look up a name
    /// there from then on, so whoever goes by a path is seen each time and not only when a swap
    /// falls between two steps of the system.
    pub(crate) fn swap_once_entered(folder: &Path, other: &Path) {
        let (at, other) = (folder.to_owned(), other.to_owned());
        let then = move || {
            let above = at.parent().unwrap();
            fs::rename(&at, above.join("aside")).unwrap();
            symlink(other, &at).unwrap();
            fs::set_permissions(above, Permissions::from_mode(0o000)).unwrap();
        };
        THEN.set(Some((folder.to_owned(), Box::new(then))));
    }

    /// Opens the folder again that held the swapped one. The swap has to have happened.
    pub(crate) fn after_the_swap(above: &Path) {
        assert!(THEN.with_borrow(Option::is_none), "nobody opened it");
        fs::set_permissions(above, Permissions::from_mode(0o700)).unwrap();
    }

    fn root() -> PathBuf {
        let name = format!("pc-{:016x}", RandomState::new().hash_one(0_u8));
        fs::canonicalize(std::env::temp_dir()).unwrap().join(name)
    }

    #[test]
    fn cp04_link_in_the_place_of_a_folder_leads_to_a_name_elsewhere() -> std::io::Result<()> {
        let root = root();
        fs::create_dir_all(root.join("user/deep"))?;
        fs::create_dir(root.join("ws"))?;
        fs::write(root.join("user/deep/HEAD"), "")?;
        let head = |folder: &str| {
            let open = enter(&root.join(folder));
            let renamed = open.and_then(|open| open.rename("HEAD".as_ref(), "away".as_ref()));
            (renamed.is_ok(), root.join("user/deep/HEAD").exists())
        };
        // The folder itself, and one above it.
        symlink("../user/deep", root.join("ws/deep"))?;
        symlink("../user", root.join("ws/user"))?;
        let seen = [head("ws/deep"), head("ws/user/deep"), head("user/deep")];
        fs::remove_dir_all(&root)?;
        // The last one is the twin.
        assert_eq!(seen, [(false, true), (false, true), (true, false)]);
        Ok(())
    }

    #[test]
    fn cp04_repository_is_disarmed_where_a_link_leads_that_came_meanwhile() {
        let root = root();
        let ws = root.join("ws");
        fs::create_dir_all(root.join("session/ro")).unwrap();
        fs::create_dir(&ws).unwrap();
        remember(&ws, None, DotGit::Open, &root.join("session")).unwrap();
        // One that the session has made, and one of the user elsewhere.
        for repository in ["ws/deep", "user"] {
            for part in ["objects", "refs", "hooks"] {
                fs::create_dir_all(root.join(repository).join(part)).unwrap();
            }
            fs::write(root.join(repository).join("HEAD"), repository).unwrap();
        }
        swap_once_entered(&ws.join("deep"), &root.join("user"));
        let disarmed = disarm(
            &root.join("session"),
            Instant::now() + Duration::from_secs(60),
        );
        after_the_swap(&ws);
        let disarmed = disarmed.unwrap();
        let names = |folder: &str| {
            let entries = fs::read_dir(root.join(folder)).unwrap();
            let names = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap());
            let mut names: Vec<_> = names.collect();
            names.sort();
            names
        };
        let head = |folder: &str| root.join(folder).join("HEAD").exists();
        assert!(head("user"), "of the user: {:?}", names("user"));
        assert_eq!(names("user"), ["HEAD", "hooks", "objects", "refs"]);
        assert!(!head("ws/aside"), "still a repository: {disarmed:?}");
        assert_eq!(disarmed.renamed.len(), 1, "{disarmed:?}");
        // What is below it cannot be found by its name any more, and is told.
        assert_eq!(disarmed.unchecked.len(), 3, "{disarmed:?}");
        fs::remove_dir_all(&root).unwrap();
    }
}
