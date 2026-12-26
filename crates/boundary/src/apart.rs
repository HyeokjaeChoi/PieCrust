//! A folder that a session has to itself: a linked worktree of the user's repository, on a branch
//! of its own (ADR 0021).
//!
//! # How it is made
//!
//! 1. [`plan`] judges the repository and names the folder and the branch. Nothing changes. The
//!    caller writes the [`Apart`] down before it goes on, so that whoever finds what is left of a
//!    process that was killed knows whose it is.
//! 2. [`make`] lets the host's git add the worktree with an index and **without a file**: git would
//!    run the hooks and filters that the repository names.
//! 3. The start of the session puts the files there with the session's own git, which has none of
//!    these settings, in the sandbox that the session gets. What the sandbox closes stays away, and
//!    the index says so. Then [`Apart::made`] is written down.
//!
//! Until then nobody has worked there, so a start that finds the note without that mark removes
//! what there is.
//!
//! # How it goes
//!
//! With the last session that works there: see [`kept`](crate::kept). [`unmake`] removes the folder,
//! and then the user's repository forgets this one worktree. `git worktree prune` would forget the
//! user's own as well, if their disk is not there right now. The branch stays, unless it still is
//! where it began.

use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{self, Write as _};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use piecrust_policy::Policy;
use piecrust_protocol::{LostFolder, Places, SessionId};
use piecrust_sandbox::{Inputs, Reading, Work, free_space, read_repository};
use serde::{Deserialize, Serialize};

use crate::Programs;
use crate::bring_out::{closed_one, collect, denied_in};
use crate::commits::WithoutGit;
use crate::repository::{Answer, Host, Unusable, make as make_folder, problem};
use crate::start::{SWEEP_PATIENCE, git_dir, holds, no_proxy, own_directory, read_policy};

/// Stays free on the disk.
const SPARE: u64 = 64 << 20;
/// Characters of the name of the user's folder that go into the name of the new one.
const MOST_NAME: usize = 40;
/// For a user who waits before a dialog.
const COUNTING: Duration = Duration::from_secs(10);
/// For all files of a repository.
const FILLING: Duration = Duration::from_mins(5);
/// Names of changed files.
const LISTING: u64 = 64 << 20;
/// The git directory of a look, in what is kept of the session.
const LOOK: &str = "look";

/// What a folder was made from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Apart {
    /// The folder that the user chose. The policy, the notes and what the user has confirmed are
    /// this one's.
    pub origin: PathBuf,
    /// As the user names it, without `refs/heads/`.
    pub branch: String,
    /// The commit that the branch began at.
    pub start: String,
    /// Whether the files are there.
    pub made: bool,
}

impl Apart {
    fn reference(&self) -> String {
        format!("refs/heads/{}", self.branch)
    }

    /// The user's policy for a session that works in `folder`.
    pub(crate) fn policy_in(&self, folder: &Path, policy: &mut Policy) -> Result<(), String> {
        let text = |path: &Path| {
            let not_text = || format!("{}: 이름이 UTF-8이 아닙니다", path.display());
            path.to_str().map(str::to_owned).ok_or_else(not_text)
        };
        policy
            .moved(&text(&self.origin)?, &text(folder)?)
            .map_err(|error| format!("정책을 {}에 옮길 수 없습니다: {error:?}", folder.display()))
    }

    /// What is denied and not there cannot be covered, and would be open once it is made. Nobody has
    /// worked in the folder yet, so no link leads out of it.
    #[cfg(target_os = "linux")]
    pub(crate) fn cover(&self, folder: &Path, policy: &Policy) -> Result<(), String> {
        for below in denied_in(folder, policy) {
            let path = folder.join(&below);
            let failed = |error: io::Error| format!("{}: {error}", path.display());
            if self.origin.join(&below).is_dir() {
                fs::create_dir_all(&path).map_err(failed)?;
            } else if path.symlink_metadata().is_err() {
                fs::create_dir_all(path.parent().unwrap_or(folder)).map_err(failed)?;
                File::create_new(&path).map_err(failed)?;
            }
        }
        Ok(())
    }
}

/// Puts the files there, in the sandbox of the session and with its own git, which is laid out
/// already. `own` is the git directory of the folder.
pub(crate) fn fill(mut inputs: Inputs, policy: &Policy, own: Option<&Path>) -> Result<(), String> {
    let text = |error: io::Error| error.to_string();
    let denied = denied_in(&inputs.workspace, policy);
    let own = own.ok_or("git 저장소가 아닙니다")?;
    let developer_dir = fs::canonicalize(&inputs.developer_dir).map_err(text)?;
    let host = Host::ask(&developer_dir, own, &inputs.git_dir).map_err(unusable)?;
    // The user's git is not to take them for removed either.
    let (files, _) = host.leave_closed(own, &denied, &inputs.session_dir.join("ro/closed"))?;

    let _proxy = no_proxy(&mut inputs).map_err(text)?;
    let cleared = piecrust_sandbox::clear(&inputs, policy).map_err(|why| why.to_string())?;
    let git = inputs.session_dir.join("ro/bin/git");
    let write = ["checkout-index", "-f", "-u", "-z", "--stdin"];
    let nothing_else = [("GIT_CONFIG_NOSYSTEM", "1"), ("GIT_ATTR_NOSYSTEM", "1")];
    let mut running = cleared.spawn(&git, &write, &nothing_else).map_err(text)?;
    if let Some(mut stdin) = running.stdin.take() {
        // This ends when git does.
        let write = move || drop(stdin.write_all(&files));
        thread::Builder::new().spawn(write).map_err(text)?;
    }
    let until = Instant::now() + FILLING;
    match collect(running, Vec::new(), LISTING, until) {
        Ok((0, _)) => Ok(()),
        // What it says of it may hold words from inside.
        Ok((code, _)) => Err(format!("git checkout-index: {code}")),
        Err(error) if error.kind() == io::ErrorKind::TimedOut => {
            Err("파일이 많아 제때 담지 못했습니다".to_owned())
        }
        Err(error) => Err(error.to_string()),
    }
}

/// The repository whose top folder this is.
fn host_of(workspace: &Path, programs: &Programs) -> Result<Option<Host>, String> {
    let Some((own, common)) = git_dir(workspace).map_err(|refusal| refusal.to_string())? else {
        return Ok(None);
    };
    let developer_dir = fs::canonicalize(&programs.developer_dir)
        .map_err(|error| format!("{}: {error}", programs.developer_dir.display()))?;
    Host::ask(&developer_dir, &own, &common)
        .map(Some)
        .map_err(unusable)
}

fn unusable(why: Unusable) -> String {
    match why {
        Unusable::Without(why) => why.to_string().replacen(WithoutGit::PREFIX, "", 1),
        Unusable::Broken(problem) => problem,
    }
}

/// Refuses a folder that was made for another session: its policy is the one of the folder that it
/// was made from, and nothing in it says which that is.
pub fn is_free(places: &Places, workspace: &Path) -> Result<(), String> {
    let folders = places.folders();
    match folders.exists() && holds(folders, workspace).map_err(|error| error.to_string())? {
        true => Err("다른 세션의 전용 폴더입니다. 원래 폴더에서 시작하세요".to_owned()),
        false => Ok(()),
    }
}

/// Where the session with this id is to work, and on which branch. Refuses, with a sentence for
/// the user, what no folder can be made of. Changes nothing.
pub fn plan(
    places: &Places,
    id: &SessionId,
    origin: &Path,
    programs: &Programs,
) -> Result<(PathBuf, Apart), String> {
    let on_disk = |path: &Path| {
        fs::canonicalize(path).map_err(|error| format!("{}: {error}", path.display()))
    };
    let origin = on_disk(origin)?;
    let folders = places.folders();
    let host = host_of(&origin, programs)?;
    let host = host.ok_or("git 저장소의 맨 위 폴더에서만 만들 수 있습니다")?;
    let start = host.start.clone();
    let start = start.ok_or("저장소에 아직 commit이 없습니다. 첫 commit을 한 뒤에 하세요")?;

    let listed = host.run(&["ls-tree", "-r", "-l", "-z", "--full-tree", &start])?;
    if listed.code != Some(0) {
        return Err(problem(listed.said));
    }
    // `<mode> <kind> <object> <size>`, a tab and the name.
    let size = |entry: &[u8]| -> Option<u64> {
        let before = entry.split(|byte| *byte == b'\t').next()?;
        str::from_utf8(before)
            .ok()?
            .split_whitespace()
            .nth(3)?
            .parse()
            .ok()
    };
    let bytes: u64 = listed
        .stdout
        .split(|byte| *byte == 0)
        .filter_map(size)
        .sum();
    let home = folders.parent().unwrap_or(folders);
    if free_space(home).map_err(|error| error.to_string())? < bytes.saturating_add(SPARE) {
        return Err(format!(
            "디스크에 남은 공간이 모자랍니다. 파일만 {}MB입니다",
            bytes >> 20
        ));
    }

    let short: String = id.as_str().chars().take(8).collect();
    let name = origin.file_name().unwrap_or_default().to_string_lossy();
    let plain = |c: char| match c {
        c if c.is_alphanumeric() => c,
        '-' | '_' | '.' => c,
        _ => '-',
    };
    let name: String = name.chars().take(MOST_NAME).map(plain).collect();
    let folder = on_disk(home)?
        .join(folders.file_name().unwrap_or_default())
        .join(format!("{}-{short}", name.trim_start_matches(['.', '-'])));
    let apart = Apart {
        origin,
        branch: format!("piecrust/{short}"),
        start,
        made: false,
    };
    let taken = host.commit(&apart.reference())?.is_some() || folder.symlink_metadata().is_ok();
    match taken {
        true => Err("같은 이름의 폴더나 branch가 있습니다. 다시 하세요".to_owned()),
        false => Ok((folder, apart)),
    }
}

/// Runs git with the lock of the session as its input. If this process is killed, git goes on and
/// may yet make something. Until it has ended the session is taken, so nobody clears up too early.
fn run_locked(host: &Host, arguments: &[&str], lock: &File) -> Result<Answer, String> {
    let lock = lock.try_clone().map_err(|error| error.to_string())?;
    host.run_with(arguments, lock.into())
}

/// Adds the worktree, without its files, in place of what a process that was killed has left of it.
/// `lock` is the one of the session.
pub fn make(
    places: &Places,
    folder: &Path,
    apart: &Apart,
    programs: &Programs,
    lock: &File,
) -> Result<(), String> {
    let _all = own_directory(places.folders()).map_err(|refusal| refusal.to_string())?;
    unmake(places, folder, apart, programs, lock)?;
    let name = named(folder)?;
    let gone = || format!("{}: 저장소가 없습니다", apart.origin.display());
    let host = host_of(&apart.origin, programs)?.ok_or_else(gone)?;
    let add = [
        // The two directories find each other by whole paths, also if the user's git would not.
        "-c",
        "worktree.useRelativePaths=false",
        "worktree",
        "add",
        "--quiet",
        "--no-checkout",
        "-b",
        &apart.branch,
        name,
        &apart.start,
    ];
    run_locked(&host, &add, lock)?.line().map_err(problem)?;
    let made = host_of(folder, programs)?.filter(|made| made.is_of_the_same(&host));
    let made = made.ok_or("git이 만든 폴더가 이 저장소의 것이 아닙니다")?;
    run_locked(&made, &["read-tree", &apart.start], lock)?
        .line()
        .map_err(problem)?;
    Ok(())
}

fn named(folder: &Path) -> Result<&str, String> {
    let not_text = || format!("{}: 이름이 UTF-8이 아닙니다", folder.display());
    folder.to_str().ok_or_else(not_text)
}

/// Removes the folder with all that is in it, and what the user's repository knows of it. Whoever
/// is cut short does it again. Returns what there is to tell the user.
pub fn unmake(
    places: &Places,
    folder: &Path,
    apart: &Apart,
    programs: &Programs,
    lock: &File,
) -> Result<Option<String>, String> {
    let failed = |error: io::Error| format!("{}: {error}", folder.display());
    // The path comes from a note of our own. Nothing else is ever removed.
    let all = match fs::canonicalize(places.folders()) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        all => all.map_err(failed)?,
    };
    if folder.parent() != Some(&*all) || folder.file_name().is_none() {
        return Err(failed(io::Error::other("전용 폴더가 아닙니다")));
    }
    // Its name goes first, so that half of it is never taken for a folder that somebody has changed.
    let mut hidden = OsString::from(".");
    hidden.push(folder.file_name().unwrap_or_default());
    let hidden = all.join(hidden);
    let remove = || match hidden.symlink_metadata() {
        Ok(_) => piecrust_sandbox::remove(&hidden, SWEEP_PATIENCE).map_err(failed),
        Err(_) => Ok(()),
    };
    remove()?;
    if folder.symlink_metadata().is_ok() {
        fs::rename(folder, &hidden).map_err(failed)?;
        remove()?;
    }
    // The ways back to its files.
    match fs::remove_dir_all(places.policy(folder)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(failed(error)),
        _ => {}
    }
    // If the repository is gone, or cannot be read any more, nothing there names the folder.
    let Ok(Some(host)) = host_of(&apart.origin, programs) else {
        return Ok(None);
    };
    let name = named(folder)?;
    let (own, others): (Vec<_>, Vec<_>) = worktrees(&host)?
        .into_iter()
        .partition(|one| one.path == name);
    if !own.is_empty() {
        // Twice: git locks one that it has not finished.
        let remove = ["worktree", "remove", "--force", "--force", name];
        let removed = run_locked(&host, &remove, lock)?.line();
        if let Err(said) = removed {
            return Ok(Some(format!(
                "전용 폴더는 지웠지만 저장소의 worktree 목록에 남아 있습니다: {said}"
            )));
        }
    }
    let branch = apart.reference();
    let is_used = others
        .iter()
        .any(|one| one.branch.as_ref() == Some(&branch));
    if !is_used && host.commit(&branch)?.as_ref() == Some(&apart.start) {
        let forget = ["update-ref", "-d", &branch, &apart.start];
        run_locked(&host, &forget, lock)?.line().map_err(problem)?;
    }
    Ok(None)
}

/// What the user's repository knows of a worktree.
#[derive(Default)]
struct Worktree {
    path: String,
    commit: String,
    /// None if no branch is checked out.
    branch: Option<String>,
    is_locked: bool,
}

fn worktrees(host: &Host) -> Result<Vec<Worktree>, String> {
    let listed = host.run(&["worktree", "list", "--porcelain"])?.line()?;
    let one = |lines: &str| {
        let mut one = Worktree::default();
        for line in lines.lines() {
            let (name, value) = line.split_once(' ').unwrap_or((line, ""));
            match name {
                "worktree" => value.clone_into(&mut one.path),
                "HEAD" => value.clone_into(&mut one.commit),
                "branch" => one.branch = Some(value.to_owned()),
                "locked" => one.is_locked = true,
                _ => {}
            }
        }
        one
    };
    Ok(listed.split("\n\n").map(one).collect())
}

/// Why the folder stays whatever the user says to its files: git would lose something of theirs
/// with it that no number of files tells of. A sentence for the user.
pub(crate) fn why_it_stays(
    folder: &Path,
    apart: &Apart,
    programs: &Programs,
) -> Result<Option<String>, String> {
    let host = host_of(&apart.origin, programs)?.ok_or("저장소가 없습니다")?;
    let name = named(folder)?;
    let (own, others): (Vec<_>, Vec<_>) = worktrees(&host)?
        .into_iter()
        .partition(|one| one.path == name);
    let branch = Some(apart.reference());
    if others.iter().any(|one| one.branch == branch) {
        let why = format!("branch {}를 다른 폴더에서도 쓰고 있습니다", apart.branch);
        return Ok(Some(why));
    }
    let Some(own) = own.first() else {
        return Ok(Some("저장소의 worktree 목록에 없습니다".to_owned()));
    };
    if own.is_locked {
        return Ok(Some("git worktree lock이 걸려 있습니다".to_owned()));
    }
    let refs = ["for-each-ref", "--count=1", "--contains", &own.commit];
    let is_lost = own.branch.is_none() && host.run(&refs)?.line().map_err(problem)?.is_empty();
    Ok(is_lost.then(|| "어느 branch에도 없는 commit이 있습니다".to_owned()))
}

/// Removes the folder if nothing is in it but what the user was `told` of, and says so if it stays.
/// Without that nobody was asked, and it has to be as it was made. The caller holds the lock of all
/// such folders, and `lock` is the one of the session.
pub(crate) fn take_down(
    places: &Places,
    (folder, apart): (&Path, &Apart),
    programs: &Programs,
    scratch: &Path,
    told: Option<LostFolder>,
    lock: &File,
) -> Result<Option<String>, String> {
    // Before it was finished nobody has worked there.
    if !apart.made || folder.symlink_metadata().is_err() {
        return unmake(places, folder, apart, programs, lock);
    }
    let unknown = |problem| format!("안에 무엇이 있는지 보지 못했습니다: {problem}");
    let agreed_to_all = matches!(told, Some(LostFolder { changes: None }));
    let look = || changes(places, folder, apart, programs, scratch, told.is_none());
    let why = match why_it_stays(folder, apart, programs) {
        Ok(Some(why)) => Some(why),
        _ if agreed_to_all => None,
        Err(problem) => Some(unknown(problem)),
        Ok(None) => match (told.and_then(|told| told.changes), look()) {
            (_, Err(problem)) => Some(unknown(problem)),
            (Some(told), Ok((now, _))) if now > told => {
                Some("말씀드린 뒤에 바뀐 파일이 있습니다".to_owned())
            }
            (Some(_), _) | (None, Ok((0, true))) => None,
            (None, Ok((0, false))) => Some("만든 뒤에 한 commit이 있습니다".to_owned()),
            (None, Ok((count, _))) => Some(format!("commit하지 않은 파일이 {count}개 있습니다")),
        },
    };
    match why {
        None => unmake(places, folder, apart, programs, lock),
        Some(why) => Ok(Some(format!(
            "전용 폴더 {}를 남겼습니다. {why}. 필요 없으면 git worktree remove로 지우세요.",
            folder.display()
        ))),
    }
}

/// How many files are not as the last commit of the branch has them, and whether that commit is
/// still the one that the branch began at. git looks at them in a sandbox. Without `all` those that
/// git ignores are left out. `scratch` is a directory of ours.
pub(crate) fn changes(
    places: &Places,
    folder: &Path,
    apart: &Apart,
    programs: &Programs,
    scratch: &Path,
    all: bool,
) -> Result<(u32, bool), String> {
    if folder.symlink_metadata().is_err() {
        return Ok((0, false));
    }
    let host = host_of(folder, programs)?.ok_or("git 저장소가 아닙니다")?;
    let policy = read_policy(&places.policy(&apart.origin));
    let mut policy = policy.map_err(|refusal| refusal.to_string())?;
    apart.policy_in(folder, &mut policy)?;
    let denied = denied_in(folder, &policy);
    let stores = host.stores(&policy).map_err(unusable)?;

    let look = Look(scratch.join(LOOK));
    drop(fs::remove_dir_all(&look.0));
    make_folder(&look.0)?;
    host.for_a_look(&look.0, &stores)?;
    let (_, left_out) = host.leave_closed(&look.0, &denied, &look.0.join("closed"))?;
    let mut ask = vec!["ls-files", "-z", "-o", "-m", "-d"];
    ask.extend((!all).then_some("--exclude-standard"));
    ask.push("--");
    // git cannot look into what is denied.
    let closed: Vec<String> = denied.iter().map(|path| closed_one(path)).collect();
    ask.extend(closed.iter().map(String::as_str));
    let reading = Reading {
        git_dir: &look.0,
        work: Some(Work {
            root: folder,
            denied: &denied,
            repositories: false,
        }),
        stores: &stores,
        developer_dir: &programs.developer_dir,
        helper: &programs.helper,
    };
    let running = read_repository(&reading, &ask).map_err(problem)?;
    let until = Instant::now() + COUNTING;
    let (code, listed) = collect(running, Vec::new(), LISTING, until).map_err(problem)?;
    if code != 0 {
        return Err(problem(format!("ls-files: {code}")));
    }
    // One that is gone is named twice.
    let names = listed.split(|byte| *byte == 0);
    let names: BTreeSet<&[u8]> = names.filter(|name| !name.is_empty()).collect();
    // What the sandbox closes was not put there, so what is there is somebody's. Ours is at most an
    // empty cover.
    let is_there = |path: &Path| {
        let path = folder.join(path);
        match path.symlink_metadata() {
            Ok(about) if about.is_dir() => {
                fs::read_dir(path).is_ok_and(|mut inside| inside.next().is_some())
            }
            Ok(about) => about.len() > 0,
            Err(_) => false,
        }
    };
    let left_out: Vec<&Path> = left_out
        .split(|byte| *byte == 0)
        .filter(|name| !name.is_empty())
        .map(|name| Path::new(OsStr::from_bytes(name)))
        .collect();
    let whole = denied.iter().map(Path::new);
    let whole = whole.filter(|path| !left_out.iter().any(|name| name.starts_with(path)));
    let by_hand = left_out.iter().copied().chain(whole);
    let count = names.len() + by_hand.filter(|path| is_there(path)).count();
    let count = u32::try_from(count).unwrap_or(u32::MAX);
    Ok((count, host.start.as_ref() == Some(&apart.start)))
}

struct Look(PathBuf);

impl Drop for Look {
    fn drop(&mut self) {
        // What stays goes with the session.
        drop(fs::remove_dir_all(&self.0));
    }
}
