//! `piecrust-inside put`: changes files of the workspace, which is the working directory. It runs
//! in the sandbox of [`write_files`](crate::write_files), which can write nothing but that
//! workspace, and there neither `.git` nor `.env` files nor denied paths.
//!
//! Its standard input holds one [`encode_change`](crate::encode_change) for each file. For each it
//! writes `+` and NUL, or `!`, why not and NUL: see [`Why`]. A refused file stops no other one.
//!
//! The agent may write the same file at any moment. So nothing is compared and then replaced: the
//! two files change places in one step, and what came out is compared. If it is not what was
//! expected, it changes places again. Like the reader, it follows no link, and names a file
//! without a `/` only.

use std::ffi::{OsStr, OsString};
use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::process::ExitCode;

use rustix::fs::{CWD, RenameFlags, renameat_with};
use rustix::io::Errno;

use piecrust_policy::path::commit_touches_closed;

#[cfg(target_os = "linux")]
use crate::linux::unguessable;
use crate::reader::{Why, enter, here};
#[cfg(target_os = "macos")]
use crate::start::unguessable;
use crate::{State, TEMPORARY, decode_state};

/// `None` if it cannot say what happened. The sandbox of macOS refuses the `denied` paths by
/// itself. A mount covers only what is there, so on Linux they are arguments.
pub(crate) fn write(denied: &[String]) -> Option<ExitCode> {
    // ponytail: all of it is read before the first answer, so that neither side waits for the
    // other. Who asks bounds what one start holds.
    let mut asked = Vec::new();
    io::stdin().lock().read_to_end(&mut asked).ok()?;
    let root = std::env::current_dir().ok()?;
    change_all(denied, &root, &asked, &mut io::stdout().lock())
}

/// Each answer is sent before the next file is changed. If nobody reads it, whoever asked is gone,
/// and nothing more is changed.
fn change_all(
    denied: &[String],
    root: &Path,
    asked: &[u8],
    to: &mut impl Write,
) -> Option<ExitCode> {
    let mut rest = asked;
    while !rest.is_empty() {
        let end = rest.iter().position(|byte| *byte == 0)?;
        let (path, states) = rest.split_at_checked(end)?;
        let (expected, states) = decode_state(states.get(1..)?)?;
        let (new, after) = decode_state(states)?;
        rest = after;
        let path = Path::new(OsStr::from_bytes(path));
        let done = if cfg!(target_os = "linux") && closed_name(path, denied) {
            Err(Why::Closed(Some(libc::EPERM)))
        } else {
            put(root, path, &expected, &new, &|_| ())
        };
        if done.is_ok() && expected.is_some() && new.is_none() {
            remove_emptied(root, path);
        }
        let answer = match done {
            Ok(()) => "+\0".to_owned(),
            Err(why) => format!("!{}\0", why.said()),
        };
        to.write_all(answer.as_bytes()).ok()?;
        to.flush().ok()?;
    }
    Some(ExitCode::SUCCESS)
}

/// A file beside the one that is changed. It goes when this is dropped, unless it has to stay.
struct Temporary {
    name: OsString,
    stays: bool,
}

impl Temporary {
    fn new() -> Self {
        let name = format!("{TEMPORARY}{}", unguessable()).into();
        Self { name, stays: false }
    }

    fn holding(mode: u32, bytes: &[u8]) -> Result<Self, Why> {
        let new = Self::new();
        let mut options = OpenOptions::new();
        let mut file: File = options
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&new.name)
            .map_err(Why::io)?;
        file.write_all(bytes).map_err(Why::io)?;
        // Not through the open call: the umask would take bits away.
        file.set_permissions(Permissions::from_mode(mode & 0o777))
            .map_err(Why::io)?;
        file.sync_all().map_err(Why::io)?;
        Ok(new)
    }

    /// It holds what nobody else does.
    fn keep(mut self) -> Why {
        self.stays = true;
        Why::Left(self.name.to_string_lossy().into_owned())
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        if !self.stays {
            // There may be none.
            drop(fs::remove_file(&self.name));
        }
    }
}

fn rename(from: &OsStr, to: &OsStr, how: RenameFlags) -> Result<(), Why> {
    renameat_with(CWD, from, CWD, to, how).map_err(|error| match error {
        // Something came, or went, since it was looked at.
        Errno::EXIST | Errno::NOENT => Why::Changed,
        error => Why::io(error.into()),
    })
}

/// Makes the folders that are missing on the way.
fn make_way(root: &Path, folder: &Path) -> Result<(), Why> {
    match enter(root, folder) {
        Ok(()) => Ok(()),
        Err(Some(libc::ENOENT)) => {
            let (above, name) = folder.parent().zip(folder.file_name()).ok_or(Why::Kind)?;
            make_way(root, above)?;
            match fs::create_dir(name) {
                Err(error) if error.kind() != io::ErrorKind::AlreadyExists => Err(Why::io(error)),
                _ => enter(root, folder).map_err(Why::Closed),
            }
        }
        Err(why) => Err(Why::Closed(why)),
    }
}

/// Removes the folders that held this file and nothing else, from the nearest one up.
fn remove_emptied(root: &Path, file: &Path) {
    let folders = file.ancestors().skip(1);
    for (above, name) in folders.filter_map(|folder| folder.parent().zip(folder.file_name())) {
        // It fails for a link and where something is left.
        if enter(root, above).is_err() || fs::remove_dir(name).is_err() {
            return;
        }
    }
}

/// Whether no session may make or change a file of this name: git's own, `.env` files, and what is
/// denied.
fn closed_name(path: &Path, denied: &[String]) -> bool {
    let Some(path) = path.to_str() else {
        return true;
    };
    let git = path
        .split('/')
        .any(|name| name.eq_ignore_ascii_case(".git"));
    git || commit_touches_closed(path, denied)
}

/// The step before which the test writes the file, as the agent might, or ends this program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Exchange,
    /// What was there is aside, and nothing has looked at it yet.
    Compare,
    PutBack,
}

/// Turns the file at `path` below `root` from `expected` into `new`, or changes nothing.
fn put(
    root: &Path,
    path: &Path,
    expected: &State,
    new: &State,
    before: &dyn Fn(Step),
) -> Result<(), Why> {
    let name = path.file_name().ok_or(Why::Closed(None))?;
    let folder = path.parent().ok_or(Why::Closed(None))?;
    if expected.is_none() && new.is_some() {
        make_way(root, folder)?;
    } else {
        match enter(root, folder) {
            Err(Some(libc::ENOENT)) if expected.is_none() => return Ok(()),
            Err(Some(libc::ENOENT)) => return Err(Why::Changed),
            entered => entered.map_err(Why::Closed)?,
        }
    }
    // So that a refusal says why. What counts is compared again, after the step.
    if here(name)? != *expected {
        return Err(Why::Changed);
    }
    let is_expected = |file: &OsStr| matches!(here(file), Ok(found) if found == *expected);
    match (expected, new) {
        (None, None) => Ok(()),
        (None, Some((mode, bytes))) => {
            let new = Temporary::holding(*mode, bytes)?;
            before(Step::Exchange);
            rename(&new.name, name, RenameFlags::NOREPLACE)
        }
        (Some(_), Some((mode, bytes))) => {
            let other = Temporary::holding(*mode, bytes)?;
            before(Step::Exchange);
            rename(&other.name, name, RenameFlags::EXCHANGE)?;
            before(Step::Compare);
            // `other` is what was at `name` now.
            if is_expected(&other.name) {
                return Ok(());
            }
            before(Step::PutBack);
            if rename(&other.name, name, RenameFlags::EXCHANGE).is_err() {
                return Err(other.keep());
            }
            // Somebody may have written the new one in between.
            match here(&other.name) {
                Ok(Some((_, found))) if found == *bytes => Err(Why::Changed),
                _ => Err(other.keep()),
            }
        }
        (Some(_), None) => {
            let gone = Temporary::new();
            before(Step::Exchange);
            rename(name, &gone.name, RenameFlags::NOREPLACE)?;
            before(Step::Compare);
            if is_expected(&gone.name) {
                return Ok(());
            }
            before(Step::PutBack);
            match rename(&gone.name, name, RenameFlags::NOREPLACE) {
                Ok(()) => Err(Why::Changed),
                Err(_) => Err(gone.keep()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::os::unix::fs::{MetadataExt, symlink};
    use std::os::unix::process::ExitStatusExt;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;
    use crate::reader::tests::WORKING_DIRECTORY;

    struct Place(PathBuf);

    impl Place {
        fn new() -> Self {
            let root = fs::canonicalize(std::env::temp_dir()).unwrap();
            let root = root.join(format!("pc-writer-{}", unguessable()));
            fs::create_dir_all(root.join("ws/a/b")).unwrap();
            fs::create_dir(root.join("outside")).unwrap();
            Self(root)
        }

        fn ws(&self) -> PathBuf {
            self.0.join("ws")
        }

        fn read(&self, path: &str) -> Option<String> {
            fs::read_to_string(self.ws().join(path)).ok()
        }

        fn write(&self, path: &str, content: &str) {
            fs::write(self.ws().join(path), content).unwrap();
            fs::set_permissions(self.ws().join(path), Permissions::from_mode(0o644)).unwrap();
        }

        /// The files of this program that are still there.
        fn left(&self) -> Vec<String> {
            let names = fs::read_dir(self.ws().join("a/b")).unwrap();
            let names = names.map(|entry| entry.unwrap().file_name().into_string().unwrap());
            let left = names.filter(|name| name.starts_with(TEMPORARY));
            left.map(|name| self.read(&format!("a/b/{name}")).unwrap())
                .collect()
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            drop(fs::remove_dir_all(&self.0));
        }
    }

    fn file(content: &str) -> State {
        Some((0o644, content.into()))
    }

    fn change(place: &Place, path: &str, expected: &State, new: &State) -> Result<(), Why> {
        put(&place.ws(), path.as_ref(), expected, new, &|_| ())
    }

    fn said(result: Result<(), Why>) -> String {
        result.map_or_else(|why| why.said(), |()| "done".to_owned())
    }

    #[test]
    fn cp04_link_on_the_way_is_written_through() {
        let _alone = WORKING_DIRECTORY.lock();
        for part in ["a", "a/b", "a/b/file"] {
            let place = Place::new();
            let outside = place.0.join("outside");
            fs::create_dir_all(outside.join("b")).unwrap();
            for path in ["file", "b/file"] {
                fs::write(outside.join(path), "from outside").unwrap();
            }
            place.write("a/b/file", "inside");
            let target = match part {
                "a" => outside.clone(),
                "a/b" => outside.join("b"),
                _ => outside.join("file"),
            };
            fs::rename(place.ws().join(part), place.ws().join("aside")).unwrap();
            symlink(&target, place.ws().join(part)).unwrap();
            let old = file("from outside");
            for (expected, new) in [(&old, &file("new")), (&old, &None), (&None, &file("new"))] {
                assert_ne!(
                    said(change(&place, "a/b/file", expected, new)),
                    "done",
                    "{part}"
                );
            }
            for path in ["file", "b/file"] {
                let now = fs::read_to_string(outside.join(path)).unwrap();
                assert_eq!(now, "from outside", "{part}");
            }
            assert!(
                fs::symlink_metadata(place.ws().join(part))
                    .unwrap()
                    .is_symlink()
            );
        }
        let place = Place::new();
        symlink(place.0.join("outside"), place.ws().join("way")).unwrap();
        for path in ["way/new", "way/more/new", "../outside/new"] {
            assert_ne!(
                said(change(&place, path, &None, &file("x"))),
                "done",
                "{path}"
            );
        }
        assert_eq!(fs::read_dir(place.0.join("outside")).unwrap().count(), 0);
    }

    #[test]
    fn cp04_change_is_not_what_was_asked() {
        let _alone = WORKING_DIRECTORY.lock();
        let place = Place::new();
        // Changes, keeps the mode, and takes away what it made.
        place.write("a/b/file", "old");
        fs::set_permissions(place.ws().join("a/b/file"), Permissions::from_mode(0o755)).unwrap();
        let run = |content: &str| Some((0o755, content.as_bytes().to_vec()));
        change(&place, "a/b/file", &run("old"), &run("new")).unwrap();
        assert_eq!(place.read("a/b/file").unwrap(), "new");
        let mode = fs::metadata(place.ws().join("a/b/file")).unwrap().mode();
        assert_eq!(mode & 0o777, 0o755);
        // Another content or mode than expected is left alone.
        for wrong in [run("old"), file("new"), None] {
            assert_eq!(
                said(change(&place, "a/b/file", &wrong, &file("x"))),
                "changed"
            );
        }
        change(&place, "a/b/file", &run("new"), &None).unwrap();
        assert_eq!(place.read("a/b/file"), None);
        // Missing folders are made, and nothing is replaced.
        change(&place, "c d/한글/새 파일", &None, &file("x")).unwrap();
        assert_eq!(place.read("c d/한글/새 파일").unwrap(), "x");
        assert_eq!(
            said(change(&place, "c d/한글/새 파일", &None, &file("y"))),
            "changed"
        );
        assert_eq!(place.left(), [""; 0]);
    }

    #[test]
    fn cp04_file_with_two_names_or_no_file_is_changed() {
        let _alone = WORKING_DIRECTORY.lock();
        let place = Place::new();
        place.write("a/b/file", "old");
        fs::hard_link(place.ws().join("a/b/file"), place.0.join("outside/second")).unwrap();
        assert_eq!(
            said(change(&place, "a/b/file", &file("old"), &file("new"))),
            "links"
        );
        assert_eq!(
            said(change(&place, "a/b/file", &file("old"), &None)),
            "links"
        );
        assert_eq!(said(change(&place, "a/b", &file("old"), &None)), "kind");
        assert_eq!(place.read("a/b/file").unwrap(), "old");
    }

    /// The agent writes between the look and the step, and again between the step and the way
    /// back.
    #[test]
    fn cp04_write_that_comes_in_between_is_lost() {
        let _alone = WORKING_DIRECTORY.lock();
        for (expected, new) in [
            (file("old"), file("new")),
            (file("old"), None),
            (None, file("new")),
        ] {
            for twice in [false, true] {
                let place = Place::new();
                if expected.is_some() {
                    place.write("a/b/file", "old");
                }
                let calls = Cell::new(0);
                let agent = |step: Step| match step {
                    Step::Exchange => place.write("a/b/file", "theirs"),
                    Step::Compare => {}
                    Step::PutBack => {
                        calls.set(calls.get() + 1);
                        if twice {
                            place.write("a/b/file", "later");
                        }
                    }
                };
                let done = put(&place.ws(), "a/b/file".as_ref(), &expected, &new, &agent);
                let said = said(done);
                let mut kept = place.left();
                kept.extend(place.read("a/b/file"));
                kept.sort();
                if twice && calls.get() == 1 {
                    // Both of what the agent wrote are still somewhere.
                    assert_eq!(kept, ["later", "theirs"], "{expected:?} {new:?}");
                    assert!(said.starts_with("left "), "{said}");
                } else {
                    assert_eq!(said, "changed");
                    assert_eq!(kept, ["theirs"], "{expected:?} {new:?}");
                }
            }
        }
    }

    #[test]
    fn cp21_writer_changes_the_next_file_after_its_session_was_killed() {
        let _alone = WORKING_DIRECTORY.lock();
        let place = Place::new();
        let paths = ["a/b/first", "a/b/second", "a/b/third"];
        let mut asked = Vec::new();
        for path in paths {
            place.write(path, "old");
            asked.extend(crate::encode_change(path, &file("old"), &file("new")));
        }
        // Buffered as the output of a program is.
        let (reader, writer) = io::pipe().unwrap();
        drop(reader);
        let mut to = io::LineWriter::new(writer);
        assert!(change_all(&[], &place.ws(), &asked, &mut to).is_none());
        let now = paths.map(|path| place.read(path).unwrap());
        assert_eq!(now, ["new", "old", "old"]);
    }

    /// The name of the test that runs again as the program that is killed, and where.
    const KILLED: &str = "PIECRUST_TEST_KILLED";

    #[test]
    #[expect(clippy::disallowed_methods, reason = "this test itself, to be killed")]
    fn cp21_killed_restore_loses_a_file() {
        let _alone = WORKING_DIRECTORY.lock();
        let states = [file("old"), file("new"), None];
        if let Ok(asked) = std::env::var(KILLED) {
            let mut asked = asked.splitn(4, ' ');
            let mut state = || states[asked.next().unwrap().parse::<usize>().unwrap()].clone();
            let (expected, new) = (state(), state());
            let (at, root) = (asked.next().unwrap(), asked.next().unwrap());
            let kill = |step: Step| {
                if format!("{step:?}") == at {
                    let me = i32::try_from(std::process::id()).unwrap();
                    crate::os::signal(me, libc::SIGKILL).unwrap();
                    // The signal ends the whole program, but this thread may still get a step further.
                    loop {
                        std::thread::park();
                    }
                }
            };
            put(root.as_ref(), "a/b/file".as_ref(), &expected, &new, &kill).unwrap();
            return;
        }
        for (expected, new, steps) in [
            (0, 1, &[Step::Exchange, Step::Compare][..]),
            (0, 2, &[Step::Exchange, Step::Compare]),
            (2, 1, &[Step::Exchange]),
        ] {
            for step in steps {
                let place = Place::new();
                if states[expected].is_some() {
                    place.write("a/b/file", "old");
                }
                let asked = format!("{expected} {new} {step:?} {}", place.ws().display());
                let ran = std::process::Command::new(std::env::current_exe().unwrap())
                    .args(["--exact", "writer::tests::cp21_killed_restore_loses_a_file"])
                    .env(KILLED, asked)
                    .output()
                    .unwrap();
                assert_eq!(ran.status.signal(), Some(libc::SIGKILL), "{ran:?}");
                // Its own name holds one of the two whole, or what was there lies beside it.
                let (named, left) = (place.read("a/b/file"), place.left());
                let case = format!("{expected} {new} {step:?}: {named:?} {left:?}");
                match (*step, new) {
                    (Step::Exchange, 2) => assert!(named.unwrap() == "old" && left.is_empty()),
                    (Step::Exchange, _) => {
                        assert_eq!(named.as_deref(), (expected == 0).then_some("old"), "{case}");
                        assert_eq!(left, ["new"], "{case}");
                    }
                    (_, 1) => assert!(named.unwrap() == "new" && left == ["old"], "{case}"),
                    _ => assert!(named.is_none() && left == ["old"], "{case}"),
                }
            }
        }
    }

    /// On Linux only root makes a small disk.
    #[cfg(target_os = "macos")]
    #[test]
    fn cp21_full_disk_loses_a_file() {
        let _alone = WORKING_DIRECTORY.lock();
        let place = Place::new();
        let run = |arguments: &[&str]| {
            #[expect(clippy::disallowed_methods, reason = "a small disk for this test")]
            let ran = std::process::Command::new("/usr/bin/hdiutil")
                .args(arguments)
                .output()
                .unwrap();
            assert!(ran.status.success(), "{ran:?}");
        };
        let (disk, at) = (place.0.join("disk.dmg"), place.0.join("small"));
        let (disk, at) = (disk.to_str().unwrap(), at.to_str().unwrap());
        run(&[
            "create", "-size", "12m", "-fs", "APFS", "-volname", "small", disk,
        ]);
        run(&["attach", "-nobrowse", "-mountpoint", at, disk]);
        let on_disk = Place(at.into());
        let detach = || run(&["detach", "-force", at]);
        let tried = std::panic::catch_unwind(|| {
            fs::create_dir_all(on_disk.ws().join("a/b")).unwrap();
            on_disk.write("a/b/file", "old");
            on_disk.write("a/b/gone", "old");
            let mut full = File::create(on_disk.0.join("full")).unwrap();
            for size in [1 << 20, 1 << 12] {
                while full.write_all(&vec![1; size]).is_ok() {}
            }
            drop(full.sync_all());
            let large = Some((0o644, vec![b'n'; 1 << 20]));
            for (path, expected) in [("a/b/file", file("old")), ("a/b/new", None)] {
                let refused = said(change(&on_disk, path, &expected, &large));
                assert!(refused.contains("28"), "{path}: {refused}");
                assert!(on_disk.left().is_empty(), "{path}");
            }
            assert_eq!(on_disk.read("a/b/file").as_deref(), Some("old"));
            assert_eq!(on_disk.read("a/b/new"), None);
            // Without room for more, a file can still go.
            assert_eq!(
                said(change(&on_disk, "a/b/gone", &file("old"), &None)),
                "done"
            );
        });
        std::env::set_current_dir("/").unwrap();
        detach();
        std::mem::forget(on_disk);
        tried.unwrap();
    }

    /// The agent saves as editors do, as fast as it can.
    #[test]
    fn cp04_writer_in_a_loop_loses_a_version() {
        let _alone = WORKING_DIRECTORY.lock();
        let place = Place::new();
        place.write("a/b/file", "old");
        let stop = AtomicBool::new(false);
        let (ws, aside) = (place.ws(), place.0.join("outside/next"));
        let (done, refused) = std::thread::scope(|scope| {
            scope.spawn(|| {
                while !stop.load(Ordering::Relaxed) {
                    for content in ["theirs", "old"] {
                        fs::write(&aside, content).unwrap();
                        fs::set_permissions(&aside, Permissions::from_mode(0o644)).unwrap();
                        fs::rename(&aside, ws.join("a/b/file")).unwrap();
                    }
                }
            });
            let (mut done, mut refused) = (0, 0);
            for _ in 0..3000 {
                match change(&place, "a/b/file", &file("old"), &file("new")) {
                    Ok(()) => done += 1,
                    Err(Why::Changed | Why::Left(_)) => refused += 1,
                    Err(why) => panic!("{why:?}"),
                }
                let now = place.read("a/b/file").unwrap();
                assert!(["old", "theirs", "new"].contains(&&*now), "{now}");
            }
            stop.store(true, Ordering::Relaxed);
            (done, refused)
        });
        // Otherwise nothing was tried.
        assert!(done > 0 && refused > 0, "{done} {refused}");
    }
}
