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
use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use piecrust_policy::Policy;
use piecrust_protocol::{Places, SessionId};
use piecrust_sandbox::{Inputs, Reading, Work, free_space, read_repository};
use serde::{Deserialize, Serialize};

use crate::Programs;
use crate::bring_out::{closed, closed_one, collect, denied_in};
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
    let files = host.leave_closed(own, &denied, &inputs.session_dir.join("ro/closed"))?;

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
    host.is_whole().map_err(unusable)?;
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
    if folder.symlink_metadata().is_ok() {
        piecrust_sandbox::remove(folder, SWEEP_PATIENCE).map_err(failed)?;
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
    let listed = host.run(&["worktree", "list", "--porcelain"])?;
    let entry = format!("worktree {name}");
    if listed.line()?.lines().any(|line| line == entry) {
        let remove = ["worktree", "remove", "--force", name];
        let removed = run_locked(&host, &remove, lock)?.line();
        if let Err(said) = removed {
            // The user has locked it. Then the branch is theirs too.
            return Ok(Some(format!(
                "전용 폴더는 지웠지만 저장소의 worktree 목록에 남아 있습니다: {said}"
            )));
        }
    }
    let branch = apart.reference();
    if host.commit(&branch)?.as_ref() == Some(&apart.start) {
        let forget = ["update-ref", "-d", &branch, &apart.start];
        run_locked(&host, &forget, lock)?.line().map_err(problem)?;
    }
    Ok(None)
}

/// How many files are not as the last commit of the branch has them, and whether that commit is
/// still the one that the branch began at. git looks at them in a sandbox. Without `all` those that
/// git ignores are left out, and `.env` files. `scratch` is a directory of ours.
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
    host.leave_closed(&look.0, &denied, &look.0.join("closed"))?;
    let mut ask = vec!["ls-files", "-z", "-o", "-m", "-d"];
    ask.extend((!all).then_some("--exclude-standard"));
    ask.push("--");
    // One that is there is somebody's work. What is denied may be a cover that we have put there.
    let closed = match all {
        true => denied.iter().map(|path| closed_one(path)).collect(),
        false => closed(&denied),
    };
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
    let count = u32::try_from(names.len()).unwrap_or(u32::MAX);
    Ok((count, host.start.as_ref() == Some(&apart.start)))
}

struct Look(PathBuf);

impl Drop for Look {
    fn drop(&mut self) {
        // What stays goes with the session.
        drop(fs::remove_dir_all(&self.0));
    }
}
