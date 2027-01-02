//! `piecrust-inside read folders <path>...` and `piecrust-inside read file <path>`: what the user
//! looks at in the workspace, which is the working directory. It runs in the sandbox of
//! [`read_files`](crate::read_files), so it cannot open what the session may not read either.
//!
//! That sandbox lets it read some files of the system, and the agent makes links while this runs.
//! So it follows none: it goes to the folder, asks the system where that is, and from there uses
//! names without a `/` only.
//!
//! It writes tokens that end in NUL, which no name can hold. `!` and an error number, or `!` alone
//! where a link is on the way, say that something cannot be read. For what the sandbox closes the
//! number is that of `EPERM`.
//!
//! - For each folder: `+`, an entry each (`d`, `f`, `l` or `o`, then the name), and `=` with how
//!   many it left out. Folders come first.
//! - For a file: `f` with its size and then, up to the end, its first bytes; `l` with where the
//!   link says that it leads; or `o` for a pipe, a socket or a device, which it does not open.
//! - `page <path>` writes the same with more of the bytes, for the browser.
//! - `whole <path>...` writes all of each as a [`State`], or `!` and why not: see [`Why`].

use std::ffi::{OsStr, OsString};
use std::fs::{self, FileType, Metadata, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt};
use std::path::{Component, Path};
use std::process::ExitCode;

use piecrust_policy::display::composed;

use crate::{MAX_CHANGED, MAX_ENTRIES, MAX_FILE, MAX_PAGE, State, encode_state};

/// Why something is not shown. `None` for a link on the way.
pub(crate) type Closed = Option<i32>;

fn closed(error: io::Error) -> Closed {
    Some(error.raw_os_error().unwrap_or(libc::EIO))
}

/// Why a whole file is not handed out, or not changed.
#[derive(Debug)]
pub(crate) enum Why {
    Closed(Closed),
    /// Not a plain file.
    Kind,
    /// It has a second name, so changing it would change another file.
    Links,
    /// More than [`MAX_CHANGED`].
    Big,
    /// Not what was expected.
    Changed,
    /// What could not be put back lies in this file, beside the one that was asked for.
    Left(String),
}

impl Why {
    pub(crate) fn io(error: io::Error) -> Self {
        Self::Closed(closed(error))
    }

    pub(crate) fn said(&self) -> String {
        match self {
            Self::Closed(number) => number.map(|number| number.to_string()).unwrap_or_default(),
            Self::Kind => "kind".to_owned(),
            Self::Links => "links".to_owned(),
            Self::Big => "big".to_owned(),
            Self::Changed => "changed".to_owned(),
            Self::Left(name) => format!("left {name}"),
        }
    }
}

/// Whether the sandbox closes what is there. macOS refuses it by itself. On Linux it is covered:
/// a folder with one that nobody may enter, and anything else with `/dev/null`.
fn is_cover(there: &Metadata) -> bool {
    let null = |device| fs::metadata("/dev/null").is_ok_and(|null| null.rdev() == device);
    cfg!(target_os = "linux")
        && ((there.is_dir() && there.mode() & 0o777 == 0)
            || (there.file_type().is_char_device() && null(there.rdev())))
}

/// `None` if it does not understand what to read.
pub(crate) fn read(what: &OsStr, paths: &[OsString]) -> Option<io::Result<ExitCode>> {
    let read = match (what.to_str()?, paths) {
        ("folders", _) => folders(paths),
        ("file", [path]) => file(path, MAX_FILE),
        ("page", [path]) => file(path, MAX_PAGE),
        ("whole", _) => whole(paths),
        _ => return None,
    };
    Some(read.map(|()| ExitCode::SUCCESS))
}

fn folders(paths: &[OsString]) -> io::Result<()> {
    let root = std::env::current_dir()?;
    let mut to = io::stdout().lock();
    for path in paths {
        match folder(&root, path.as_ref()) {
            Ok((entries, left_out)) => {
                to.write_all(b"+\0")?;
                for (kind, name) in entries {
                    token(&mut to, kind, name.as_bytes())?;
                }
                token(&mut to, b'=', left_out.to_string().as_bytes())?;
            }
            Err(why) => refuse(&mut to, why)?,
        }
    }
    to.flush()
}

fn file(path: &OsStr, most: usize) -> io::Result<()> {
    let root = std::env::current_dir()?;
    let mut to = io::stdout().lock();
    match content(&root, path.as_ref(), most) {
        Ok((kind, said, bytes)) => {
            token(&mut to, kind, &said)?;
            to.write_all(&bytes)?;
        }
        Err(why) => refuse(&mut to, why)?,
    }
    to.flush()
}

fn whole(paths: &[OsString]) -> io::Result<()> {
    let root = std::env::current_dir()?;
    let mut to = io::stdout().lock();
    for path in paths {
        match state(&root, path.as_ref()) {
            Ok(state) => to.write_all(&encode_state(&state))?,
            Err(why) => token(&mut to, b'!', why.said().as_bytes())?,
        }
    }
    to.flush()
}

/// The file at this path below `root`, reached through no link. There is none where a folder on
/// the way is missing.
pub(crate) fn state(root: &Path, path: &Path) -> Result<State, Why> {
    let name = path.file_name().ok_or(Why::Closed(None))?;
    match enter(root, path.parent().ok_or(Why::Closed(None))?) {
        Err(Some(libc::ENOENT)) => Ok(None),
        Err(why) => Err(Why::Closed(why)),
        Ok(()) => here(name),
    }
}

/// The file of this name in the working directory, all of it.
pub(crate) fn here(name: &OsStr) -> Result<State, Why> {
    match fs::symlink_metadata(name) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(Why::io(error)),
        Ok(found) if !found.is_file() => return Err(Why::Kind),
        Ok(_) => {}
    }
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(name)
        .map_err(Why::io)?;
    let found = file.metadata().map_err(Why::io)?;
    // Set-ID and sticky bits cannot be written again.
    if !found.is_file() || found.mode() & 0o7000 != 0 {
        return Err(Why::Kind);
    }
    if found.nlink() > 1 {
        return Err(Why::Links);
    }
    let mut bytes = Vec::new();
    let mut all = file.take(MAX_CHANGED as u64 + 1);
    all.read_to_end(&mut bytes).map_err(Why::io)?;
    if bytes.len() > MAX_CHANGED {
        return Err(Why::Big);
    }
    Ok(Some((found.mode() & 0o777, bytes)))
}

fn token(to: &mut impl Write, kind: u8, words: &[u8]) -> io::Result<()> {
    to.write_all(&[kind])?;
    to.write_all(words)?;
    to.write_all(b"\0")
}

fn refuse(to: &mut impl Write, why: Closed) -> io::Result<()> {
    let number = why.map(|number| number.to_string()).unwrap_or_default();
    token(to, b'!', number.as_bytes())
}

/// Makes `folder` the working directory, if no link leads there.
pub(crate) fn enter(root: &Path, folder: &Path) -> Result<(), Closed> {
    let inside = |part| matches!(part, Component::Normal(_));
    if !folder.components().all(inside) {
        return Err(None);
    }
    std::env::set_current_dir(root).map_err(closed)?;
    if folder.as_os_str().is_empty() {
        return Ok(());
    }
    std::env::set_current_dir(folder).map_err(|error| {
        let mut way = folder.ancestors();
        let covered = way.any(|above| fs::symlink_metadata(above).is_ok_and(|it| is_cover(&it)));
        if covered {
            Some(libc::EPERM)
        } else {
            closed(error)
        }
    })?;
    let here = std::env::current_dir().map_err(closed)?;
    // The disk of macOS may spell the same letters in another way. On Linux those are other names.
    let same = |path: &Path| match path.to_str()? {
        path if cfg!(target_os = "macos") => Some(composed(path).to_lowercase()),
        path => Some(path.to_owned()),
    };
    let there = here.strip_prefix(root).ok().and_then(same);
    if there.is_some() && there == same(folder) {
        Ok(())
    } else {
        Err(None)
    }
}

fn kind(of: FileType) -> u8 {
    if of.is_dir() {
        b'd'
    } else if of.is_file() {
        b'f'
    } else if of.is_symlink() {
        b'l'
    } else {
        b'o'
    }
}

type Entries = Vec<(u8, OsString)>;

fn folder(root: &Path, path: &Path) -> Result<(Entries, usize), Closed> {
    enter(root, path)?;
    let mut entries = Vec::new();
    for entry in fs::read_dir(".").map_err(closed)? {
        let entry = entry.map_err(closed)?;
        let name = entry.file_name();
        if name.eq_ignore_ascii_case(".git") {
            continue;
        }
        // The folder says it, so nothing is opened. What has gone meanwhile is not there.
        if let Ok(of) = entry.file_type() {
            entries.push((kind(of), name));
        }
    }
    entries.sort_unstable_by(|(a, one), (b, other)| (*a != b'd', one).cmp(&(*b != b'd', other)));
    let left_out = entries.len().saturating_sub(MAX_ENTRIES);
    entries.truncate(MAX_ENTRIES);
    Ok((entries, left_out))
}

fn content(root: &Path, path: &Path, most: usize) -> Result<(u8, Vec<u8>, Vec<u8>), Closed> {
    let name = path.file_name().ok_or(None)?;
    enter(root, path.parent().ok_or(None)?)?;
    let there = fs::symlink_metadata(name).map_err(closed)?;
    if is_cover(&there) {
        return Err(Some(libc::EPERM));
    }
    let of = kind(there.file_type());
    match of {
        b'd' => return Err(Some(libc::EISDIR)),
        b'l' => {
            let target = fs::read_link(name).map_err(closed)?;
            return Ok((of, target.into_os_string().as_bytes().to_vec(), Vec::new()));
        }
        b'f' => {}
        _ => return Ok((of, Vec::new(), Vec::new())),
    }
    // It may have become something else: a link is not followed, and nobody waits for a pipe.
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(name)
        .map_err(closed)?;
    let found = file.metadata().map_err(closed)?;
    if !found.is_file() {
        return Ok((b'o', Vec::new(), Vec::new()));
    }
    let mut bytes = Vec::new();
    let mut first = file.take(most as u64);
    first.read_to_end(&mut bytes).map_err(closed)?;
    Ok((of, found.len().to_string().into_bytes(), bytes))
}

#[cfg(test)]
pub(crate) mod tests {
    use std::hash::{BuildHasher, RandomState};
    use std::os::unix::fs::symlink;

    use super::*;

    const OUTSIDE: &str = "from outside";

    /// The working directory is that of the whole process, so one test uses it at a time.
    pub(crate) static WORKING_DIRECTORY: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// An agent that swaps a file for a link or a pipe, and a folder for a link, as fast as it can.
    /// Without a sandbox around the reader, so that only its own care counts.
    #[test]
    fn cp04_link_that_appears_between_look_and_read_is_followed() {
        let _alone = WORKING_DIRECTORY.lock();
        let root = fs::canonicalize(std::env::temp_dir()).unwrap();
        let root = root.join(format!(
            "pc-reader-{:016x}",
            RandomState::new().hash_one(0_u8)
        ));
        let ws = root.join("ws");
        fs::create_dir_all(ws.join("folder")).unwrap();
        fs::create_dir(root.join("outside")).unwrap();
        fs::write(root.join("outside/file"), OUTSIDE).unwrap();
        fs::write(root.join("outside/other"), OUTSIDE).unwrap();
        fs::write(ws.join("file"), "inside").unwrap();
        fs::write(ws.join("folder/file"), "inside").unwrap();
        symlink(root.join("outside/file"), ws.join("link")).unwrap();
        symlink(root.join("outside"), ws.join("way")).unwrap();
        #[expect(clippy::disallowed_methods, reason = "std makes no named pipe")]
        let made = std::process::Command::new("/usr/bin/mkfifo")
            .arg(ws.join("pipe"))
            .status();
        assert!(made.unwrap().success());

        let look = || {
            let mut seen = [0; 4];
            for _ in 0..30_000 {
                for path in ["file", "folder/file"] {
                    match content(&ws, path.as_ref(), MAX_FILE) {
                        Ok((b'f', _, bytes)) => {
                            assert_eq!(bytes, b"inside");
                            seen[0] += 1;
                        }
                        Ok(_) => seen[1] += 1,
                        Err(_) => seen[2] += 1,
                    }
                }
                if let Ok((entries, _)) = folder(&ws, "folder".as_ref()) {
                    assert_eq!(entries, [(b'f', "file".into())]);
                    seen[3] += 1;
                }
            }
            seen
        };
        let turn = |from: &str, to: &str| fs::rename(ws.join(from), ws.join(to)).unwrap();
        let seen = std::thread::scope(|scope| {
            let looking = scope.spawn(look);
            while !looking.is_finished() {
                for (real, other) in [("file", "link"), ("file", "pipe"), ("folder", "way")] {
                    turn(real, "aside");
                    turn(other, real);
                    turn(real, other);
                    turn("aside", real);
                }
            }
            looking.join().unwrap()
        });
        fs::remove_dir_all(&root).unwrap();
        // Otherwise nothing was tried.
        assert!(seen.iter().all(|&times| times > 100), "{seen:?}");
    }
}
