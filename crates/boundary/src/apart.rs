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
//! With the last session that works there: see [`kept`](crate::kept). If the user has agreed,
//! [`unmake`] removes the folder, and then the user's repository forgets this one worktree. `git
//! worktree prune` would forget the user's own as well, if their disk is not there right now. The
//! branch stays, unless it still is where it began.
//!
//! If nobody was asked, git removes it with a plain `git worktree remove`, after we have found
//! nothing in it. What either of us has something against stays, and the user is told.

use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::fs::{self, DirEntry, File};
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::io::{self, Write as _};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use piecrust_policy::Policy;
use piecrust_policy::display::composed;
use piecrust_protocol::{LostFolder, Places, SessionId};
use piecrust_sandbox::{Inputs, Reading, Work, free_space, read_repository};
use serde::{Deserialize, Serialize};

use crate::Programs;
use crate::bring_out::{closed_one, collect, denied_in};
use crate::commits::WithoutGit;
use crate::repository::{Answer, Host, Unusable, make as make_folder, problem};
use crate::start::{
    MAX_GIT_LINK, SWEEP_PATIENCE, git_dir, holds, is_empty, no_proxy, own_directory, read_policy,
    small_text,
};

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
    let mut planned = plan_all(places, std::slice::from_ref(id), origin, programs)?;
    planned.pop().ok_or_else(String::new)
}

/// The same for several sessions. All of them begin at one commit, and there is room for all.
pub fn plan_all(
    places: &Places,
    ids: &[SessionId],
    origin: &Path,
    programs: &Programs,
) -> Result<Vec<(PathBuf, Apart)>, String> {
    let on_disk = |path: &Path| {
        fs::canonicalize(path).map_err(|error| format!("{}: {error}", path.display()))
    };
    let origin = on_disk(origin)?;
    let folders = places.folders();
    let host = host_of(&origin, programs)?;
    let host = host.ok_or("git 저장소의 맨 위 폴더에서만 만들 수 있습니다")?;
    let start = host.start.clone();
    let start = start.ok_or("저장소에 아직 커밋이 없습니다. 첫 커밋을 한 뒤에 하세요")?;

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
        .fold(0, u64::saturating_add)
        .saturating_mul(ids.len() as u64);
    let home = folders.parent().unwrap_or(folders);
    if free_space(home).map_err(|error| error.to_string())? < bytes.saturating_add(SPARE) {
        return Err(format!(
            "디스크에 남은 공간이 모자랍니다. 파일만 {}MB입니다",
            bytes >> 20
        ));
    }

    // git on macOS writes the names that it is given in this form, and so does its list.
    let name = composed(&origin.file_name().unwrap_or_default().to_string_lossy());
    let plain = |c: char| match c {
        c if c.is_alphanumeric() => c,
        '-' | '_' | '.' => c,
        _ => '-',
    };
    let name: String = name.chars().take(MOST_NAME).map(plain).collect();
    let folders = on_disk(home)?.join(folders.file_name().unwrap_or_default());
    let one = |id: &SessionId| {
        let short: String = id.as_str().chars().take(8).collect();
        let folder = folders.join(format!("{}-{short}", name.trim_start_matches(['.', '-'])));
        let apart = Apart {
            origin: origin.clone(),
            branch: format!("piecrust/{short}"),
            start: start.clone(),
            made: false,
        };
        let taken = host.commit(&apart.reference())?.is_some() || folder.symlink_metadata().is_ok();
        match taken {
            true => Err("같은 이름의 폴더나 브랜치가 있습니다. 다시 하세요".to_owned()),
            false => Ok((folder, apart)),
        }
    };
    ids.iter().map(one).collect()
}

/// How many files of the user's own folder are not as its last commit has them, without those that
/// git ignores or the sandbox closes. `scratch` is a directory of ours.
pub fn uncommitted(
    places: &Places,
    folder: &Path,
    programs: &Programs,
    scratch: &Path,
) -> Result<u32, String> {
    let host = host_of(folder, programs)?.ok_or("git 저장소가 아닙니다")?;
    let policy = read_policy(&places.policy(folder)).map_err(|refusal| refusal.to_string())?;
    let denied = denied_in(folder, &policy);
    let stores = host.stores(&policy).map_err(unusable)?;
    let until = Instant::now() + COUNTING;
    let closed = (&*stores, &*denied);
    let (files, _) = changed(&host, folder, closed, programs, scratch, false, until)?;
    Ok(u32::try_from(files.len()).unwrap_or(u32::MAX))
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

/// Whether git means `folder` with this path. On macOS a name in parts and the same in whole
/// letters are one file, and git makes one of the other. On Linux they are two.
fn is_at(listed: &str, folder: &str) -> bool {
    listed == folder || cfg!(target_os = "macos") && composed(listed) == composed(folder)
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
        .partition(|one| is_at(&one.path, name));
    if !own.is_empty() {
        // git locks one that it has not finished, and nobody has worked there. Of any other the
        // files are gone, so there is nothing to force.
        let force: &[&str] = if apart.made {
            &[]
        } else {
            &["--force", "--force"]
        };
        let remove = [&["worktree", "remove"], force, &[name]].concat();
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
        .partition(|one| is_at(&one.path, name));
    let branch = Some(apart.reference());
    if others.iter().any(|one| one.branch == branch) {
        let why = format!("브랜치 {}를 다른 폴더에서도 쓰고 있습니다", apart.branch);
        return Ok(Some(why));
    }
    let Some(own) = own.first() else {
        return Ok(Some("저장소의 worktree 목록에 없습니다".to_owned()));
    };
    if own.is_locked {
        return Ok(Some("git worktree lock이 걸려 있습니다".to_owned()));
    }
    // A folder that cannot be asked is not looked into either, and that is said.
    if let Ok(Some(inside)) = host_of(folder, programs) {
        let only_here = ["for-each-ref", "--count=1", "refs/worktree"];
        if !inside.run(&only_here)?.line().map_err(problem)?.is_empty() {
            return Ok(Some(
                "refs/worktree에 이 폴더만의 커밋이 있습니다".to_owned(),
            ));
        }
    }
    let refs = ["for-each-ref", "--count=1", "--contains", &own.commit];
    let is_lost = own.branch.is_none() && host.run(&refs)?.line().map_err(problem)?.is_empty();
    Ok(is_lost.then(|| "어느 브랜치에도 없는 커밋이 있습니다".to_owned()))
}

/// What goes with the folder. `is_cut_off` says that [`why_it_stays`] could not be answered.
pub(crate) fn lost(
    places: &Places,
    (folder, apart): (&Path, &Apart),
    programs: &Programs,
    scratch: &Path,
    is_cut_off: bool,
) -> LostFolder {
    let inside = look(places, (folder, apart), programs, scratch, false);
    LostFolder {
        is_cut_off,
        ..inside.map_or_else(|_| LostFolder::default(), |inside| inside.lost)
    }
}

/// Whether other things go with the folder `now` than the user was `told`. Who was told that not
/// everything could be looked at has agreed to whatever is there.
pub(crate) fn is_more(now: LostFolder, told: LostFolder) -> bool {
    let is_inside = told.changes.is_some_and(|told_of| {
        now.changes.is_none_or(|now| now > told_of)
            || now.repositories > 0 && now.stamp != told.stamp
            || now.is_unfinished && !told.is_unfinished
    });
    is_inside || now.is_cut_off && !told.is_cut_off
}

/// Removes the folder if nothing is in it but what the user was `told` of, and says so if it stays.
/// Without that nobody was asked: it has to be as it was made, and git has to agree. The caller
/// holds the lock of all such folders, and `lock` is the one of the session.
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
    let why = match (why_it_stays(folder, apart, programs), told) {
        (Ok(Some(why)), _) => Some(why),
        (seen, Some(told)) => {
            let now = lost(places, (folder, apart), programs, scratch, seen.is_err());
            is_more(now, told).then(|| "말씀드린 뒤에 안에 더 생긴 것이 있습니다".to_owned())
        }
        (seen, None) => {
            let looked = seen.and_then(|_| look(places, (folder, apart), programs, scratch, true));
            let unknown = |problem| format!("안에 무엇이 있는지 보지 못했습니다: {problem}");
            match looked {
                Err(problem) => Some(unknown(problem)),
                Ok(inside) => match inside.why_it_is_used() {
                    None => let_git_remove(places, (folder, apart), programs, lock)?,
                    used => used,
                },
            }
        }
    };
    match why {
        None => unmake(places, folder, apart, programs, lock),
        Some(why) => Ok(Some(format!(
            "전용 폴더 {}를 남겼습니다. {why}. 필요 없으면 직접 지우세요.",
            folder.display()
        ))),
    }
}

/// Lets git remove the folder if it has nothing against it. Returns what it has.
fn let_git_remove(
    places: &Places,
    (folder, apart): (&Path, &Apart),
    programs: &Programs,
    lock: &File,
) -> Result<Option<String>, String> {
    let gone = || format!("{}: 저장소가 없습니다", apart.origin.display());
    let mut host = host_of(&apart.origin, programs)?.ok_or_else(gone)?;
    let inside = host_of(folder, programs)?.ok_or_else(gone)?;
    #[cfg(target_os = "linux")]
    uncover(folder, &closed_in(places, folder, apart)?.1)?;
    #[cfg(not(target_os = "linux"))]
    let _ = places;
    // It reads every file, and then half a folder is no folder that git has made.
    host.until = Instant::now() + FILLING;
    let lock = lock.try_clone().map_err(|error| error.to_string())?;
    let remove = ["worktree", "remove", named(folder)?];
    let removed = host.run_without_filters(&inside, &remove, lock.into())?;
    let refused = removed.line().err();
    Ok(refused.map(|said| format!("git이 지우지 않았습니다: {said}")))
}

/// Takes away the empty files that [`Apart::cover`] has put there, which git takes for the user's.
#[cfg(target_os = "linux")]
fn uncover(folder: &Path, denied: &[String]) -> Result<(), String> {
    for path in denied.iter().map(|below| folder.join(below)) {
        let is_ours = |about: fs::Metadata| about.is_file() && about.len() == 0;
        if path.symlink_metadata().is_ok_and(is_ours) {
            fs::remove_file(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        }
    }
    Ok(())
}

/// The policy for the folder, and what that closes in it.
fn closed_in(
    places: &Places,
    folder: &Path,
    apart: &Apart,
) -> Result<(Policy, Vec<String>), String> {
    let policy = read_policy(&places.policy(&apart.origin));
    let mut policy = policy.map_err(|refusal| refusal.to_string())?;
    apart.policy_in(folder, &mut policy)?;
    let denied = denied_in(folder, &policy);
    Ok((policy, denied))
}

/// What there is in a folder that was not there when it was made.
struct Inside {
    /// Without what its repository knows.
    lost: LostFolder,
    /// Whether the last commit is still the one that the branch began at.
    is_at_start: bool,
}

impl Inside {
    /// None if it is as it was made.
    fn why_it_is_used(&self) -> Option<String> {
        let LostFolder {
            changes,
            repositories,
            is_unfinished,
            ..
        } = self.lost;
        if repositories > 0 {
            Some(format!("안에 다른 git 저장소가 {repositories}개 있습니다"))
        } else if is_unfinished {
            Some("끝나지 않은 rebase나 merge가 있습니다".to_owned())
        } else if changes != Some(0) {
            let count = changes.unwrap_or_default();
            Some(format!("커밋하지 않은 파일이 {count}개 있습니다"))
        } else {
            (!self.is_at_start).then(|| "만든 뒤에 한 커밋이 있습니다".to_owned())
        }
    }
}

/// Looks into the folder. git looks at the files in a sandbox. Without `all` those that git ignores
/// are left out. `scratch` is a directory of ours. Fails if not everything can be looked at.
fn look(
    places: &Places,
    (folder, apart): (&Path, &Apart),
    programs: &Programs,
    scratch: &Path,
    all: bool,
) -> Result<Inside, String> {
    let host = host_of(folder, programs)?.ok_or("git 저장소가 아닙니다")?;
    let (policy, denied) = closed_in(places, folder, apart)?;
    let stores = host.stores(&policy).map_err(unusable)?;
    let until = Instant::now() + COUNTING;
    // git goes on without a folder that it may not open, and its exit code does not tell. In the
    // sandbox it cannot tell a repository in the folder from any other files either.
    let (repositories, stamp) = repositories(folder, &host.git_dir.join("modules"), until)?;
    let closed = (&*stores, &*denied);
    let (mut files, left_out) = changed(&host, folder, closed, programs, scratch, all, until)?;

    // What the sandbox closes was not put there, so what is there is somebody's. Ours is at most an
    // empty cover.
    let left_out: Vec<&Path> = left_out
        .split(|byte| *byte == 0)
        .filter(|name| !name.is_empty())
        .map(|name| Path::new(OsStr::from_bytes(name)))
        .collect();
    let whole = denied.iter().map(Path::new);
    let whole = whole.filter(|path| !left_out.iter().any(|name| name.starts_with(path)));
    for closed in left_out.iter().copied().chain(whole) {
        let path = folder.join(closed);
        let is_somebodys = match path.symlink_metadata() {
            Ok(about) if about.is_dir() => {
                let mut inside = fs::read_dir(&path).map_err(at(&path))?;
                inside.next().is_some()
            }
            Ok(about) => about.len() > 0,
            Err(error) if is_not_there(&error) => false,
            Err(error) => return Err(at(&path)(error)),
        };
        if is_somebodys {
            files.insert(closed.as_os_str().as_bytes().to_vec());
        }
    }
    let count = |many: usize| u32::try_from(many).unwrap_or(u32::MAX);
    Ok(Inside {
        lost: LostFolder {
            changes: Some(count(files.len())),
            repositories: count(repositories),
            stamp,
            is_unfinished: is_unfinished(&host.git_dir)?,
            is_cut_off: false,
        },
        is_at_start: host.start.as_ref() == Some(&apart.start),
    })
}

/// The files in the folder that are not as its last commit has them, and the names of those in the
/// commit that the sandbox closes. git looks at the files in a sandbox, which opens `stores` and
/// not what is `denied`.
fn changed(
    host: &Host,
    folder: &Path,
    (stores, denied): (&[PathBuf], &[String]),
    programs: &Programs,
    scratch: &Path,
    all: bool,
    until: Instant,
) -> Result<(BTreeSet<Vec<u8>>, Vec<u8>), String> {
    let look = Look(scratch.join(LOOK));
    drop(fs::remove_dir_all(&look.0));
    make_folder(&look.0)?;
    host.for_a_look(&look.0, stores)?;
    let (_, left_out) = host.leave_closed(&look.0, denied, &look.0.join("closed"))?;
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
            denied,
            repositories: false,
        }),
        stores,
        developer_dir: &programs.developer_dir,
        helper: &programs.helper,
    };
    let running = read_repository(&reading, &ask).map_err(problem)?;
    let (code, listed) = collect(running, Vec::new(), LISTING, until).map_err(problem)?;
    if code != 0 {
        return Err(problem(format!("ls-files: {code}")));
    }
    // That was the index of the last commit. What is staged may be nowhere else.
    let staged = host.run(&[
        "diff-index",
        "--cached",
        "--name-only",
        "--no-renames",
        "--ignore-submodules=none",
        "-z",
        "HEAD",
    ])?;
    if staged.code != Some(0) {
        return Err(problem(staged.said));
    }
    let names = listed.split(|byte| *byte == 0);
    let names = names.chain(staged.stdout.split(|byte| *byte == 0));
    // One that ends like this is a repository, which is counted already.
    let is_file = |name: &&[u8]| !name.is_empty() && !name.ends_with(b"/");
    let files = names.filter(is_file).map(<[u8]>::to_vec).collect();
    Ok((files, left_out))
}

/// Whether git has not finished something in this git directory, for which it may have put changes
/// of the user aside: they are in no file and on no branch then.
fn is_unfinished(git_dir: &Path) -> Result<bool, String> {
    let begun = [
        "rebase-merge",
        "rebase-apply",
        "sequencer",
        "MERGE_HEAD",
        "MERGE_AUTOSTASH",
        "CHERRY_PICK_HEAD",
        "REVERT_HEAD",
    ];
    for name in begun {
        let path = git_dir.join(name);
        match path.symlink_metadata() {
            Ok(_) => return Ok(true),
            Err(error) if is_not_there(&error) => {}
            Err(error) => return Err(at(&path)(error)),
        }
    }
    Ok(false)
}

/// How many repositories lie below this folder or in `modules`, and a stamp of what is in them.
/// `modules` is where the git directories of the submodules are that were ever checked out here:
/// they stay when git takes the files away. Nothing in them is believed or run. Fails if any folder
/// cannot be opened.
fn repositories(top: &Path, modules: &Path, until: Instant) -> Result<(usize, u64), String> {
    // By git directory, because a submodule that is checked out is found twice.
    let mut found = BTreeSet::new();
    let mut holding = Vec::new();
    each_below(top, until, |entry, is_folder| {
        let path = entry.path();
        if !entry.file_name().eq_ignore_ascii_case(".git") {
            return Ok(is_folder);
        }
        let folder = path.parent().unwrap_or(top);
        // An empty one is a cover on Linux, and git does not see a repository there.
        if folder != top && !(is_folder && is_empty(&path)) {
            holding.push(folder.to_owned());
            let elsewhere = (!is_folder).then(|| named_in(&path)).flatten();
            found.insert(elsewhere.unwrap_or(path));
        }
        Ok(false)
    })?;
    if modules.symlink_metadata().is_ok() {
        each_below(modules, until, |entry, is_folder| {
            let path = entry.path();
            let folder = path.parent().unwrap_or(modules);
            // The name of a submodule may have folders in it.
            if entry.file_name() == "HEAD" && folder.join("objects").is_dir() {
                found.insert(folder.to_owned());
            }
            Ok(is_folder)
        })?;
        holding.push(modules.to_owned());
    }

    // Entries come in any order, so the sum of all is the stamp.
    let mut stamp = 0_u64;
    for folder in &holding {
        each_below(folder, until, |entry, is_folder| {
            let about = entry.metadata().map_err(at(&entry.path()))?;
            let mut hash = DefaultHasher::new();
            entry.path().hash(&mut hash);
            // Nobody can set the time of this change.
            (about.ctime(), about.ctime_nsec(), about.len()).hash(&mut hash);
            stamp = stamp.wrapping_add(hash.finish());
            Ok(is_folder)
        })?;
    }
    Ok((found.len(), stamp))
}

/// The git directory that this `.git` names, if it is there.
fn named_in(dot_git: &Path) -> Option<PathBuf> {
    let text = small_text(dot_git, MAX_GIT_LINK).ok()?;
    let named = text.trim_end_matches('\n').strip_prefix("gitdir: ")?;
    fs::canonicalize(dot_git.parent()?.join(named)).ok()
}

/// Shows everything below this folder to `visit`, which says of a folder whether to go on in it.
/// Follows no link.
fn each_below(
    top: &Path,
    until: Instant,
    mut visit: impl FnMut(&DirEntry, bool) -> Result<bool, String>,
) -> Result<(), String> {
    let mut folders = vec![top.to_owned()];
    while let Some(folder) = folders.pop() {
        if Instant::now() > until {
            return Err("파일이 많아 제때 다 보지 못했습니다".to_owned());
        }
        for entry in fs::read_dir(&folder).map_err(at(&folder))? {
            let entry = entry.map_err(at(&folder))?;
            let is_folder = entry.file_type().map_err(at(&folder))?.is_dir();
            if visit(&entry, is_folder)? && is_folder {
                folders.push(entry.path());
            }
        }
    }
    Ok(())
}

fn at(path: &Path) -> impl Fn(io::Error) -> String {
    move |error| format!("{}: {error}", path.display())
}

/// Also if a file is where a folder on the way was.
fn is_not_there(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
    )
}

struct Look(PathBuf);

impl Drop for Look {
    fn drop(&mut self) {
        // What stays goes with the session.
        drop(fs::remove_dir_all(&self.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cp21_more_than_was_told_goes_with_the_folder() {
        let told = LostFolder {
            changes: Some(2),
            repositories: 1,
            stamp: 7,
            ..LostFolder::default()
        };
        let is_asked = |change: fn(&mut LostFolder)| {
            let mut now = told;
            change(&mut now);
            is_more(now, told)
        };
        assert!(!is_asked(|_| {}));
        assert!(!is_asked(|now| now.changes = Some(1)));
        assert!(is_asked(|now| now.changes = Some(3)));
        assert!(is_asked(|now| now.changes = None));
        // Others in place of the first, or none.
        assert!(is_asked(|now| now.stamp = 8));
        assert!(!is_asked(|now| (now.repositories, now.stamp) = (0, 0)));
        assert!(is_asked(|now| now.is_unfinished = true));
        assert!(is_asked(|now| now.is_cut_off = true));
        // Who was told that it was not looked at has agreed to what is in it, and to no more.
        let unseen = LostFolder::default();
        assert!(!is_more(told, unseen));
        let is_cut_off = true;
        assert!(is_more(
            LostFolder {
                is_cut_off,
                ..unseen
            },
            unseen
        ));
    }

    #[test]
    fn cp21_two_folders_are_taken_for_one() {
        let (whole, parts) = ("/w/\u{ac00}-1", "/w/\u{1100}\u{1161}-1");
        assert!(is_at(whole, whole) && is_at(parts, parts));
        assert_eq!(is_at(whole, parts), cfg!(target_os = "macos"));
        assert_eq!(is_at(parts, whole), cfg!(target_os = "macos"));
        assert!(!is_at(whole, "/w/\u{ac00}-2"));
    }
}
