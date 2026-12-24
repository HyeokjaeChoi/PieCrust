//! Throws away what the user points at in a diff, and gets it back.
//!
//! The content of the workspace is from inside, and writing it with the user's rights could reach
//! beyond it through a link. So the change is made by a program in a sandbox that can write the
//! workspace alone: see `sandbox::write_files`. It changes a file only if that is byte for byte
//! what was read here, and what was read here is what the diff has shown: git names it by the
//! same id.
//!
//! Before the workspace changes, both contents are written down outside every sandbox, beside
//! what is kept of the session.

use std::fs::{self, DirBuilder};
use std::io::{self, Write as _};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use piecrust_core::FilePath;
use piecrust_policy::path::commit_touches_closed;
use piecrust_protocol::review::{Discard, Discarded, Hunk, Review};
use piecrust_sandbox::{
    MAX_CHANGED, State, decode_state, encode_change, encode_state, read_files, write_files,
};

use super::changes::{End, read};
use super::{Session, collect, problem};
use crate::files::{Files, closed_because};
use crate::repository::write_whole;

const UNREAD: &str = "파일을 읽지 못했습니다";
/// What the copies of one session may take, and how long they are kept.
const MOST_BYTES: u64 = 64 << 20;
const MOST: usize = 100;
const MOST_AGE: Duration = Duration::from_hours(30 * 24);

const CHANGED: &str = "보여 준 뒤에 파일이 바뀌어 그대로 두었습니다. 바뀐 내용을 다시 보고 고르세요. git 속성이 \
                       줄 끝을 바꿔 읽는 파일은 여기서 버릴 수 없습니다";
const CHANGED_SINCE: &str = "버린 뒤에 파일이 바뀌어 되돌리지 않습니다. 같은 파일에서 여러 번 버렸다면 나중 것부터 \
                             되돌리세요";

/// One thing that was discarded, with what the file held before and after.
struct Copy {
    what: Discard,
    before: State,
    after: State,
}

impl Copy {
    fn encode(&self) -> Result<Vec<u8>, String> {
        let mut encoded = serde_json::to_vec(&self.what).map_err(problem)?;
        encoded.push(b'\n');
        encoded.extend(encode_state(&self.before));
        encoded.extend(encode_state(&self.after));
        Ok(encoded)
    }

    fn decode(bytes: &[u8]) -> Option<Self> {
        let end = bytes.iter().position(|byte| *byte == b'\n')?;
        let (what, states) = bytes.split_at_checked(end)?;
        let (before, rest) = decode_state(states.get(1..)?)?;
        let (after, _) = decode_state(rest)?;
        Some(Self {
            what: serde_json::from_slice(what).ok()?,
            before,
            after,
        })
    }
}

/// The folder of the copies of one session, one file each, named by a number that only grows.
struct Copies<'a>(&'a Path);

impl Copies<'_> {
    fn file(&self, id: u32) -> PathBuf {
        self.0.join(id.to_string())
    }

    /// The ids with the size and age of each, the oldest first.
    fn all(&self) -> Vec<(u32, u64, Duration)> {
        let entries = fs::read_dir(self.0).into_iter().flatten().flatten();
        let mut all: Vec<_> = entries
            .filter_map(|entry| {
                let id = entry.file_name().to_str()?.parse().ok()?;
                let found = entry.metadata().ok()?;
                let written = found.modified().ok()?;
                let age = SystemTime::now().duration_since(written);
                Some((id, found.len(), age.unwrap_or_default()))
            })
            .collect();
        all.sort_unstable();
        all
    }

    fn get(&self, id: u32) -> Option<Copy> {
        Copy::decode(&fs::read(self.file(id)).ok()?)
    }

    fn forget(&self, id: u32) {
        // There may be none.
        drop(fs::remove_file(self.file(id)));
    }

    /// Writes one down, and makes room for it by forgetting the oldest.
    fn keep(&self, copy: &Copy) -> Result<u32, String> {
        let encoded = copy.encode()?;
        let size = encoded.len() as u64;
        if size > MOST_BYTES {
            return Err("되돌릴 사본을 두기에는 너무 커서 버리지 않습니다".to_owned());
        }
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(self.0)
            .map_err(problem)?;
        let all = self.all();
        let id = all.last().map_or(0, |(id, ..)| *id).saturating_add(1);
        let mut total: u64 = all.iter().map(|(_, size, _)| size).sum();
        let mut count = all.len();
        for (old, old_size, age) in all {
            if age <= MOST_AGE && total.saturating_add(size) <= MOST_BYTES && count < MOST {
                continue;
            }
            self.forget(old);
            total = total.saturating_sub(old_size);
            count -= 1;
        }
        write_whole(&self.file(id), &encoded)?;
        Ok(id)
    }

    fn list(&self) -> Vec<Discarded> {
        let all = self.all().into_iter().rev();
        all.filter(|(_, _, age)| *age <= MOST_AGE)
            .filter_map(|(id, ..)| {
                let what = self.get(id)?.what;
                Some(Discarded {
                    id,
                    path: what.path,
                    hunk: what.hunk,
                })
            })
            .collect()
    }

    /// Whether exactly this was done, and the file has stayed as it was left. A question that is
    /// asked twice is answered the same.
    fn has_done(&self, what: &Discard, now: &State) -> bool {
        let all = self.all().into_iter().rev();
        let mut copies = all.filter_map(|(id, ..)| self.get(id));
        copies.any(|copy| copy.what == *what && copy.after == *now)
    }
}

impl Files {
    /// Does what the user asks of the changes, and tells what can be got back then. `Err` is a
    /// sentence for the user. It blocks like [`Commits::changes`](crate::Commits::changes).
    pub fn review(&self, asked: &Review, patience: Duration) -> Result<Vec<Discarded>, String> {
        let Some(copies) = self.copies.as_deref() else {
            return Err("이 세션에서는 버릴 수 없습니다".to_owned());
        };
        let copies = Copies(copies);
        match asked {
            Review::Discarded => {}
            Review::Discard(what) => self.discard(&copies, what, patience)?,
            Review::Undo(id) => self.undo(&copies, *id, patience)?,
        }
        Ok(copies.list())
    }

    fn discard(&self, copies: &Copies, what: &Discard, patience: Duration) -> Result<(), String> {
        let commits = self.commits.as_ref();
        let commits = commits.ok_or("이 세션에는 git이 없어 버릴 수 없습니다")?;
        // One look or change at a time.
        let session = commits.looking(patience)?;
        let until = session.host.until;
        let now = self.state(&what.path, until)?;
        let base = match &what.blobs {
            // Only the mode differs, so the content stays.
            None => now.as_ref().map(|(_, bytes)| bytes.clone()),
            Some((old, new)) => {
                let shown = match &now {
                    None => zeros(new),
                    Some((_, bytes)) => !zeros(new) && session.name_of(bytes)?.starts_with(new),
                };
                if !shown || new.len() < 7 {
                    return match copies.has_done(what, &now) {
                        true => Ok(()),
                        false => Err(CHANGED.to_owned()),
                    };
                }
                session.blob(old)?
            }
        };
        let base = match (what.mode, base) {
            (None, _) => None,
            (Some(mode @ (0o100_644 | 0o100_755)), Some(bytes)) => Some((mode & 0o777, bytes)),
            _ => return Err("link나 submodule은 여기서 버릴 수 없습니다".to_owned()),
        };
        let new = match what.hunk {
            None => keeping_mode(base, now.as_ref()),
            Some(hunk) => Some(reverted(base, now.as_ref(), hunk)?),
        };
        if new == now {
            return match copies.has_done(what, &now) {
                true => Ok(()),
                false => Err("버릴 것이 없습니다".to_owned()),
            };
        }
        let copy = Copy {
            what: what.clone(),
            before: now,
            after: new,
        };
        let id = copies.keep(&copy)?;
        let done = self.put(&what.path, &copy.before, &copy.after, until);
        if let Err(Unput::Refused(_)) = &done {
            copies.forget(id);
        }
        done.map_err(Unput::words)
    }

    fn undo(&self, copies: &Copies, id: u32, patience: Duration) -> Result<(), String> {
        // Held only so that nothing else changes the workspace meanwhile.
        let commits = self.commits.as_ref();
        let session = commits
            .map(|commits| commits.looking(patience))
            .transpose()?;
        let until = Instant::now() + patience;
        // Asked twice, it is gone and done.
        let Some(copy) = copies.get(id) else {
            return Ok(());
        };
        let now = self.state(&copy.what.path, until)?;
        if now != copy.before {
            if now != copy.after {
                return Err(CHANGED_SINCE.to_owned());
            }
            self.put(&copy.what.path, &copy.after, &copy.before, until)
                .map_err(Unput::words)?;
        }
        copies.forget(id);
        drop(session);
        Ok(())
    }

    /// The whole file as it is now.
    pub(crate) fn state(&self, path: &FilePath, until: Instant) -> Result<State, String> {
        let limit = MAX_CHANGED as u64 + 64;
        let states = self.states(std::slice::from_ref(path), limit, until);
        let state = states.map_err(problem)?.pop();
        state.unwrap_or_else(|| Err(UNREAD.to_owned()))
    }

    /// All of each file as it is now, one answer for each, read by one program. The answer is
    /// [`io::ErrorKind::FileTooLarge`] if it would be longer than `limit`.
    pub(crate) fn states(
        &self,
        paths: &[FilePath],
        limit: u64,
        until: Instant,
    ) -> io::Result<Vec<Result<State, String>>> {
        let shut = |path: &FilePath| closes(path.as_str(), &self.denied);
        let open = paths
            .iter()
            .filter(|path| !shut(path))
            .map(FilePath::as_str);
        let arguments: Vec<&str> = std::iter::once("whole").chain(open).collect();
        let running = read_files(&self.work(), &self.developer_dir, &self.helper, &arguments)?;
        let (_, answer) = collect(running, Vec::new(), limit, until)?;
        let mut rest = answer.as_slice();
        let mut next = |path: &FilePath| {
            if shut(path) {
                return Err(closed_because(b"1").as_str().to_owned());
            }
            if let Some(said) = rest.strip_prefix(b"!") {
                let end = said.iter().position(|byte| *byte == 0).ok_or(UNREAD)?;
                let (why, after) = said.split_at_checked(end).ok_or(UNREAD)?;
                rest = after.get(1..).ok_or(UNREAD)?;
                return Err(refusal(why));
            }
            let (state, after) = decode_state(rest).ok_or(UNREAD)?;
            rest = after;
            Ok(state)
        };
        Ok(paths.iter().map(&mut next).collect())
    }

    fn put(&self, path: &FilePath, old: &State, new: &State, until: Instant) -> Result<(), Unput> {
        let unknown = |why: io::Error| {
            Unput::Unknown(format!(
                "결과를 확인하지 못했습니다. 파일을 확인하세요: {why}"
            ))
        };
        let running = write_files(&self.work(), &self.developer_dir, &self.helper);
        let mut running = running.map_err(|error| Unput::Refused(problem(error)))?;
        let input = encode_change(path.as_str(), old, new);
        // A program that ends early says why below.
        if let Some(mut stdin) = running.stdin.take() {
            drop(stdin.write_all(&input));
        }
        let (_, answer) = collect(running, Vec::new(), 4096, until).map_err(unknown)?;
        match answer.strip_suffix(b"\0") {
            Some(b"+") => Ok(()),
            Some([b'!', why @ ..]) => Err(Unput::Refused(refusal(why))),
            _ => Err(unknown(io::Error::other("답이 없습니다"))),
        }
    }
}

/// Why a file may not be as it was asked to be.
enum Unput {
    /// It was not touched, or is as before.
    Refused(String),
    Unknown(String),
}

impl Unput {
    fn words(self) -> String {
        match self {
            Self::Refused(words) | Self::Unknown(words) => words,
        }
    }
}

/// The words for what `sandbox::write_files` or `read whole` said after `!`.
fn refusal(why: &[u8]) -> String {
    match why {
        b"changed" => CHANGED.to_owned(),
        b"links" => "이름이 둘 이상인 파일(hard link)이라 건드리지 않습니다".to_owned(),
        b"big" => "파일이 너무 커서 여기서 버릴 수 없습니다".to_owned(),
        b"kind" => "보통 파일이 아니라 건드리지 않습니다".to_owned(),
        why => match why.strip_prefix(b"left ") {
            Some(name) => format!(
                "그 사이에 파일이 여러 번 바뀌었습니다. 빠진 내용은 같은 폴더의 {}에 있습니다",
                super::git::line(&String::from_utf8_lossy(name)).as_str()
            ),
            None => closed_because(why).as_str().to_owned(),
        },
    }
}

/// Whether the sandbox closes this path, or git's own.
fn closes(path: &str, denied: &[String]) -> bool {
    let git = path
        .split('/')
        .any(|name| name.eq_ignore_ascii_case(".git"));
    git || commit_touches_closed(path, denied)
}

fn zeros(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|byte| byte == b'0')
}

/// The content at the commit with the mode that the file has, if it can be run as it could then.
fn keeping_mode(base: State, now: Option<&(u32, Vec<u8>)>) -> State {
    let (then, bytes) = base?;
    let runs = |mode: u32| mode & 0o100 != 0;
    let kept = now
        .map(|(mode, _)| *mode)
        .filter(|mode| runs(*mode) == runs(then));
    Some((kept.unwrap_or(then), bytes))
}

/// `now` with the lines of one hunk as they are in `base`. Lines end where git ends them, so
/// what ends them stays as it is, and so does a last line without an end.
fn reverted(
    base: State,
    now: Option<&(u32, Vec<u8>)>,
    hunk: Hunk,
) -> Result<(u32, Vec<u8>), String> {
    let ((_, base), (mode, now)) = base
        .zip(now)
        .ok_or("새 파일과 지운 파일은 파일 전체를 버립니다")?;
    let lines = |bytes: &[u8]| -> Vec<Vec<u8>> {
        let lines = bytes.split_inclusive(|byte| *byte == b'\n');
        lines.map(<[u8]>::to_vec).collect()
    };
    let (base, mut new) = (lines(&base), lines(now));
    // A side with no lines names the line after which they would be.
    let range = |(start, count): (u32, u32)| {
        let start = usize::try_from(start).ok()?;
        let first = match count {
            0 => start,
            _ => start.checked_sub(1)?,
        };
        Some(first..first.checked_add(usize::try_from(count).ok()?)?)
    };
    let fits = |lines: &[Vec<u8>], side| range(side).filter(|range| range.end <= lines.len());
    let (old, there) = fits(&base, hunk.old)
        .zip(fits(&new, hunk.new))
        .ok_or(CHANGED)?;
    let old = base.get(old).unwrap_or_default().to_vec();
    drop(new.splice(there, old));
    Ok((*mode, new.concat()))
}

impl Session {
    /// The name that git gives this content. It goes over stdin: the sandbox of Linux has no
    /// file of the session under its own path.
    fn name_of(&self, bytes: &[u8]) -> Result<String, String> {
        let look = self.begin_look()?;
        let asked = ["hash-object", "--no-filters", "--stdin"];
        let (told, _) = self.answer(bytes.to_vec(), &look.0, &asked, 4096)?;
        Ok(String::from_utf8_lossy(&told).trim().to_owned())
    }

    /// The content that git names so, or `None` for no file.
    fn blob(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        if zeros(name) {
            return Ok(None);
        }
        // It is no option and no other name of something.
        if name.len() < 7 || !name.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(CHANGED.to_owned());
        }
        let look = self.begin_look()?;
        let asked = ["cat-file", "blob", name];
        let (content, end) = self.answer(Vec::new(), &look.0, &asked, MAX_CHANGED as u64)?;
        match end {
            End::Code(_) => Ok(Some(content)),
            _ => Err(refusal(b"big")),
        }
    }

    /// Runs git without the workspace. What it answers may be cut.
    fn answer(
        &self,
        input: Vec<u8>,
        git_dir: &Path,
        arguments: &[&str],
        limit: u64,
    ) -> Result<(Vec<u8>, End), String> {
        let run = |kept| self.confined_with(input, git_dir, None, arguments, kept, limit);
        let (told, end) = read(run, limit, self.host.until)?;
        match end {
            End::Code(0) | End::TooLong => Ok((told, end)),
            _ => Err("git이 파일을 읽지 못했습니다. 바뀐 내용을 다시 보세요".to_owned()),
        }
    }
}

#[cfg(test)]
#[expect(clippy::indexing_slicing, reason = "a test may panic")]
mod tests {
    use super::*;

    fn state(text: &str) -> State {
        Some((0o644, text.into()))
    }

    fn after(base: &str, now: &str, old: (u32, u32), new: (u32, u32)) -> Result<String, String> {
        let now = state(now).unwrap();
        let hunk = Hunk { old, new };
        let (_, bytes) = reverted(state(base), Some(&now), hunk)?;
        Ok(String::from_utf8(bytes).unwrap())
    }

    /// The hunks are those of `git diff -U0` of these contents.
    #[test]
    fn cp04_discard_of_a_hunk_changes_other_lines() {
        let base = "1\r\n2\r\n3\r\n4\r\n5";
        // Line 2 changed, a line added after 4, and the last one got its end.
        let now = "1\r\ntwo\r\n3\r\n4\r\nnew\r\n5\r\n";
        assert_eq!(
            after(base, now, (2, 1), (2, 1)).unwrap(),
            "1\r\n2\r\n3\r\n4\r\nnew\r\n5\r\n"
        );
        assert_eq!(
            after(base, now, (4, 0), (5, 1)).unwrap(),
            "1\r\ntwo\r\n3\r\n4\r\n5\r\n"
        );
        assert_eq!(
            after(base, now, (5, 1), (6, 1)).unwrap(),
            "1\r\ntwo\r\n3\r\n4\r\nnew\r\n5"
        );
        // Lines that are gone come back where they were, at the beginning too.
        assert_eq!(
            after("a\nb\nc\n", "b\nc\n", (1, 1), (0, 0)).unwrap(),
            "a\nb\nc\n"
        );
        assert_eq!(after("a\nb\n", "", (1, 2), (0, 0)).unwrap(), "a\nb\n");
        assert_eq!(after("", "x\n", (0, 0), (1, 1)).unwrap(), "");
        // A hunk that does not fit the file is not of this file.
        for (old, new) in [((9, 1), (1, 1)), ((1, 1), (9, 1)), ((0, 1), (1, 1))] {
            assert!(after(base, now, old, new).is_err(), "{old:?} {new:?}");
        }
        assert!(
            reverted(
                None,
                state("x").as_ref(),
                Hunk {
                    old: (0, 0),
                    new: (1, 1)
                }
            )
            .is_err()
        );
    }

    #[test]
    fn cp04_discard_of_a_closed_path() {
        let denied = ["keys".to_owned()];
        for path in [
            ".env",
            "a/.ENV.local",
            ".git/config",
            "a/.GIT/x",
            "keys/id",
            "KEYS",
        ] {
            assert!(closes(path, &denied), "{path}");
        }
        for path in [".env.example", "a.env", "key", "a/keys"] {
            assert!(!closes(path, &denied), "{path}");
        }
    }

    #[test]
    fn cp04_copy_of_what_was_discarded_is_lost() {
        let folder = std::env::temp_dir().join(format!("pc-copies-{:p}", &MOST));
        drop(fs::remove_dir_all(&folder));
        let copies = Copies(&folder);
        let what = Discard {
            path: FilePath::new("d/가 나").unwrap(),
            blobs: None,
            mode: None,
            hunk: None,
        };
        let copy = Copy {
            what: what.clone(),
            before: Some((0o755, b"a\r\n\0".to_vec())),
            after: None,
        };
        let id = copies.keep(&copy).unwrap();
        let back = copies.get(id).unwrap();
        assert_eq!((back.before, back.after), (copy.before.clone(), None));
        assert!(copies.has_done(&what, &None) && !copies.has_done(&what, &copy.before));
        let listed = copies.list();
        assert_eq!((listed[0].id, &listed[0].path), (id, &what.path));
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&folder), mode(&copies.file(id))), (0o700, 0o600));
        // The oldest goes when there is no room.
        for _ in 0..MOST {
            copies.keep(&copy).unwrap();
        }
        let all = copies.all();
        assert_eq!(all.len(), MOST);
        assert_eq!((all[0].0, all[MOST - 1].0), (2, 101));
        fs::remove_dir_all(&folder).unwrap();
    }
}
