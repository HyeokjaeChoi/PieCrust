//! What the user looks at in the workspace: its folders, its files, and which of them changed.
//!
//! Nothing here opens any of it. A program in a sandbox of its own does, which holds the workspace
//! without what the session's sandbox closes, writes nothing and follows no link: see
//! [`read_files`]. The names of all files come from git, as for the diff. The agent has made the
//! files, the names and what git ignores, and can change them while this reads.

use std::fs::File as Opened;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use piecrust_core::{FilePath, Text};
use piecrust_protocol::files::{
    Change, Entry, File, Files as Listed, Folder, Folders, Kind, MAX_FOLDERS,
};
use piecrust_proxy::Reader;
use piecrust_sandbox::{MAX_FILE, MAX_PAGE, Reading, Work, read_files, read_repository};

use crate::Commits;
use crate::bring_out::{Names, Part, closed, collect, partly};
use crate::repository::write;
use crate::run_dir::{RECORD, open_record};

/// The git directory for a workspace that has none.
const NO_GIT: &str = "ro/files";
/// Bytes of names from one git.
pub(crate) const NAMES_LIMIT: u64 = 16 << 20;
/// Bytes of all names on their way to a UI, which takes no longer message than 64 MiB.
const ROOM: usize = 48 << 20;
/// Bytes of names in some folders: as many as there can be, each with the longest name.
const FOLDERS_LIMIT: u64 = 64 << 20;
/// For a whole file on its way to a page.
const PAGE_TIME: Duration = Duration::from_secs(10);
const BROKEN: &str = "파일을 읽지 못했습니다";
/// A file that holds a NUL this far from its beginning is no text, as git says.
const LOOKS_BINARY: usize = 8000;

/// Reads the workspace of one session. Every call blocks, for at most the time that it is given.
/// `Err` is a sentence for the user.
#[derive(Debug, Clone)]
pub struct Files {
    pub(crate) commits: Option<Commits>,
    pub(crate) workspace: PathBuf,
    pub(crate) session_dir: PathBuf,
    /// What the policy denies in the workspace, relative to it.
    pub(crate) denied: Vec<String>,
    pub(crate) developer_dir: PathBuf,
    pub(crate) helper: PathBuf,
    /// Where what was discarded is kept until the session is deleted. Outside every sandbox.
    pub(crate) copies: Option<PathBuf>,
    /// The record of the workspace's skills that the user has confirmed. Outside every sandbox.
    pub(crate) confirmed: PathBuf,
}

impl Files {
    /// All files but the ignored ones, and what git says of them. Without a git there are names
    /// and no marks.
    pub fn names(&self, patience: Duration) -> Result<Listed, String> {
        let names = match &self.commits {
            Some(commits) => commits.names(patience)?,
            None => self.without_git(Instant::now() + patience)?,
        };
        if let ([], Some(why)) = (&*names.all.0, &names.all.1) {
            return Err(why.clone());
        }
        Ok(listed(&names, self.commits.is_some()))
    }

    /// What is in each of these folders.
    pub fn folders(&self, paths: &[FilePath], patience: Duration) -> Result<Folders, String> {
        let asked = paths.iter().take(MAX_FOLDERS).map(FilePath::as_str);
        let arguments: Vec<&str> = std::iter::once("folders").chain(asked).collect();
        let answer = self.read(&arguments, FOLDERS_LIMIT, patience)?;
        Ok(folders(paths, &answer))
    }

    pub fn file(&self, path: &FilePath, patience: Duration) -> Result<File, String> {
        let limit = MAX_FILE as u64 + 4096;
        file(&self.read(&["file", path.as_str()], limit, patience)?)
    }

    /// All of a file, for the browser. What [`file`](Self::file) does not open is not in here
    /// either.
    pub fn page(&self, path: &FilePath, patience: Duration) -> Result<Vec<u8>, String> {
        let limit = MAX_PAGE as u64 + 4096;
        page(&self.read(&["page", path.as_str()], limit, patience)?)
    }

    /// The same for the listener of the browser's pages.
    pub(crate) fn reader(self) -> Reader {
        Arc::new(move |path: &str| {
            let path = FilePath::new(path).ok_or("워크스페이스의 파일이 아닙니다")?;
            self.page(&path, PAGE_TIME)
        })
    }

    /// pi's record of the running session. Code inside writes it, also while it is read. `None`
    /// if there is none that can be taken.
    pub fn record(&self) -> io::Result<Option<Opened>> {
        open_record(&self.session_dir.join(RECORD))
    }

    pub(crate) fn work(&self) -> Work<'_> {
        Work {
            root: &self.workspace,
            denied: &self.denied,
            repositories: false,
        }
    }

    fn read(&self, arguments: &[&str], limit: u64, patience: Duration) -> Result<Vec<u8>, String> {
        let until = Instant::now() + patience;
        let running = read_files(&self.work(), &self.developer_dir, &self.helper, arguments);
        let running = running.map_err(unread)?;
        match collect(running, Vec::new(), limit, until).map_err(unread)? {
            (0, answer) => Ok(answer),
            (code, _) => Err(unread(io::Error::other(format!("exit {code}")))),
        }
    }

    /// A git directory with nothing in it, so that git lists what it would add to a repository
    /// here. It does not see the repositories below, and lists what is in them.
    fn without_git(&self, until: Instant) -> Result<Names, String> {
        let git_dir = self.session_dir.join(NO_GIT);
        make_empty(&git_dir).map_err(unread)?;
        let reading = Reading {
            git_dir: &git_dir,
            work: Some(self.work()),
            stores: &[],
            developer_dir: &self.developer_dir,
            helper: &self.helper,
        };
        let closed = closed(&self.denied);
        let mut arguments = [
            "ls-files",
            "-t",
            "-z",
            "--others",
            "--exclude-standard",
            "--",
        ]
        .to_vec();
        arguments.extend(closed.iter().map(String::as_str));
        let run = |kept| {
            let running = read_repository(&reading, &arguments);
            collect(running.map_err(unread)?, kept, NAMES_LIMIT, until).map_err(unread)
        };
        Ok(Names {
            all: partly(run, NAMES_LIMIT, until)?,
            modified: Part::default(),
            ignored: Part::default(),
        })
    }
}

fn unread(error: io::Error) -> String {
    match error.kind() {
        io::ErrorKind::TimedOut => "제때 다 읽지 못했습니다. 다시 시도하세요".to_owned(),
        _ => format!("워크스페이스를 읽지 못했습니다: {error}"),
    }
}

/// Nothing inside can change it: the sandbox closes all of `ro` for writing.
fn make_empty(git_dir: &Path) -> io::Result<()> {
    if git_dir.join("HEAD").exists() {
        return Ok(());
    }
    for directory in ["objects", "refs"] {
        std::fs::create_dir_all(git_dir.join(directory))?;
    }
    write(&git_dir.join("HEAD"), b"ref: refs/heads/none\n").map_err(io::Error::other)
}

/// The words between the NULs. What was cut off has none at its end.
fn tokens(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    let whole = bytes.split_inclusive(|byte| *byte == 0);
    whole.filter_map(|token| token.strip_suffix(b"\0"))
}

fn path(bytes: &[u8]) -> Option<FilePath> {
    FilePath::new(std::str::from_utf8(bytes).ok()?)
}

/// What a name costs as JSON, where a control character takes six bytes.
fn cost(path: &FilePath) -> usize {
    let escaped = |byte: &u8| *byte < 0x20 || matches!(byte, b'"' | b'\\');
    let bytes = path.as_str().as_bytes();
    bytes.len() + 5 * bytes.iter().filter(|byte| escaped(byte)).count() + 16
}

/// Puts together what git wrote. A line of `all` is `? name` for a new file, `H mode id stage`, a
/// tab and the name for one of the commit, and `R` and the same if that is gone.
fn listed(names: &Names, has_git: bool) -> Listed {
    let mut files = Listed::default();
    let mut room = ROOM;
    let mut missing = [&names.all, &names.modified, &names.ignored]
        .iter()
        .any(|(_, cut)| cut.is_some());
    let mut fits = |path: &FilePath| {
        let left = room.checked_sub(cost(path));
        missing |= left.is_none();
        room = left.unwrap_or_default();
        left.is_some()
    };
    let mut gone = Vec::new();
    for token in tokens(&names.all.0) {
        let Some((tag, rest)) = token.split_first_chunk::<2>() else {
            continue;
        };
        if tag == b"? " {
            // One that ends in `/` is another repository, and no path.
            let Some(new) = path(rest).filter(|new| fits(new)) else {
                continue;
            };
            if has_git && fits(&new) {
                files.changed.push((new.clone(), Change::Added));
            }
            files.names.push(new);
            continue;
        }
        let tab = rest.iter().position(|byte| *byte == b'\t');
        let Some((mode, name)) = tab.and_then(|at| rest.split_at_checked(at)) else {
            continue;
        };
        // A submodule is a folder.
        let name = path(name.get(1..).unwrap_or_default());
        let Some(name) = name.filter(|name| !mode.starts_with(b"160000") && fits(name)) else {
            continue;
        };
        if tag == b"R " {
            gone.push(name.clone());
            files.changed.push((name, Change::Deleted));
        } else {
            files.names.push(name);
        }
    }
    for modified in tokens(&names.modified.0).filter_map(path) {
        if fits(&modified) {
            files.changed.push((modified, Change::Modified));
        }
    }
    for ignored in tokens(&names.ignored.0) {
        let ignored = path(ignored.strip_suffix(b"/").unwrap_or(ignored));
        files
            .ignored
            .extend(ignored.filter(|ignored| fits(ignored)));
    }
    gone.sort_unstable();
    files.names.retain(|name| gone.binary_search(name).is_err());
    files.names.sort_unstable();
    files.changed.sort_unstable_by(|(a, _), (b, _)| a.cmp(b));
    files.ignored.sort_unstable();
    let note = match (missing, has_git) {
        (true, _) => "파일이 너무 많거나 읽는 데 오래 걸려, 빠진 이름이나 표시가 있습니다",
        (false, false) => "이 세션에는 git이 없어 바뀐 파일을 표시하지 않습니다",
        (false, true) => return files,
    };
    files.note = Some(Text::new(note));
    files
}

/// Why the program could not read something. `said` is the number of an error, or nothing.
pub(crate) fn closed_because(said: &[u8]) -> Text {
    let number = std::str::from_utf8(said)
        .ok()
        .and_then(|said| said.parse().ok());
    Text::new(&match number {
        None => "link를 지나는 길이라 열지 않습니다".to_owned(),
        Some(1) => "샌드박스가 닫아 둔 곳이라 열지 않습니다".to_owned(),
        Some(2) => "지금은 없습니다".to_owned(),
        Some(13) => "읽을 권한이 없습니다".to_owned(),
        // Another thing has the name now: a folder, a file or a link, which is 40 on Linux.
        Some(20 | 21 | 40 | 62) => "그사이에 바뀌었습니다. 목록에서 다시 여세요".to_owned(),
        Some(number) => format!("읽지 못했습니다: {}", io::Error::from_raw_os_error(number)),
    })
}

/// An answer to `folders`, one for each path. `reader.rs` of the sandbox describes it.
fn folders(paths: &[FilePath], answer: &[u8]) -> Folders {
    let mut tokens = tokens(answer);
    let mut next = |above: &FilePath| {
        let (first, said) = tokens.next()?.split_first()?;
        if *first != b'+' {
            return Some(Err(closed_because(said)));
        }
        let mut folder = Folder::default();
        loop {
            let (kind, name) = tokens.next()?.split_first()?;
            let kind = match kind {
                b'd' => Kind::Folder,
                b'f' => Kind::File,
                b'l' => Kind::Link,
                b'o' => Kind::Other,
                _ => {
                    let more: u64 = std::str::from_utf8(name).ok()?.parse().ok()?;
                    folder.left_out += more;
                    return Some(Ok(folder));
                }
            };
            let below = match above.as_str() {
                "" => name.to_vec(),
                above => [above.as_bytes(), b"/", name].concat(),
            };
            match path(&below) {
                Some(path) => folder.entries.push(Entry { path, kind }),
                None => folder.left_out += 1,
            }
        }
    };
    let unread = || Err(Text::new("한 번에 읽기에는 열린 폴더가 너무 많습니다"));
    let each = |path: &FilePath| (path.clone(), next(path).unwrap_or_else(unread));
    paths.iter().map(each).collect()
}

/// An answer to `file`.
fn file(answer: &[u8]) -> Result<File, String> {
    let (said, bytes) = head(answer)?;
    match said.split_first() {
        Some((b'f', size)) => {
            let size = std::str::from_utf8(size)
                .ok()
                .and_then(|size| size.parse().ok());
            Ok(shown(bytes, size.ok_or(BROKEN)?))
        }
        Some((b'l', target)) => {
            let target =
                String::from_utf8_lossy(target).replace(['\n', '\u{2028}', '\u{2029}'], "␊");
            Ok(File::Link(Text::new(&target)))
        }
        Some((b'o', _)) => Ok(File::Other),
        Some((b'!', why)) => Err(closed_because(why).as_str().to_owned()),
        _ => Err(BROKEN.to_owned()),
    }
}

/// An answer to `page`.
fn page(answer: &[u8]) -> Result<Vec<u8>, String> {
    let (said, bytes) = head(answer)?;
    match said.split_first() {
        Some((b'f', size)) => {
            let size = std::str::from_utf8(size)
                .ok()
                .and_then(|size| size.parse().ok());
            match size {
                Some(0..=MAX_PAGE) => Ok(bytes.to_vec()),
                Some(_) => Err("10 MiB보다 커서 브라우저로 보지 않습니다".to_owned()),
                None => Err(BROKEN.to_owned()),
            }
        }
        Some((b'l', _)) => Err(closed_because(b"").as_str().to_owned()),
        Some((b'o', _)) => Err("파일이 아니라서 열지 않습니다".to_owned()),
        // EISDIR, which means here what it says.
        Some((b'!', b"21")) => Err("폴더의 목록은 보여 주지 않습니다".to_owned()),
        Some((b'!', why)) => Err(closed_because(why).as_str().to_owned()),
        _ => Err(BROKEN.to_owned()),
    }
}

/// The first word of an answer about one file, and its bytes.
fn head(answer: &[u8]) -> Result<(&[u8], &[u8]), String> {
    let end = answer.iter().position(|byte| *byte == 0);
    let parts = end.and_then(|end| answer.split_at_checked(end));
    let (said, bytes) = parts.ok_or(BROKEN)?;
    Ok((said, bytes.get(1..).unwrap_or_default()))
}

/// The beginning of a file of this size. One line stays one line, so that the numbers beside them
/// are those of the file.
pub(crate) fn shown(bytes: &[u8], size: u64) -> File {
    if bytes.iter().take(LOOKS_BINARY).any(|byte| *byte == 0) {
        return File::Binary(size);
    }
    let whole = String::from_utf8_lossy(bytes);
    let mut lines = String::new();
    let (mut count, mut long) = (0, false);
    let mut cut = size > bytes.len() as u64;
    for line in whole.split_inclusive('\n') {
        let line = line.strip_suffix('\n').unwrap_or(line);
        let line = line.strip_suffix('\r').unwrap_or(line);
        // These two would begin a line.
        let line = Text::new(&line.replace(['\u{2028}', '\u{2029}'], "\u{fffd}"));
        let (first, rest) = line
            .as_str()
            .split_once('\n')
            .unwrap_or((line.as_str(), ""));
        if lines.len() + first.len() + 1 > MAX_FILE {
            cut = true;
            break;
        }
        long |= !rest.is_empty();
        lines.push_str(first);
        lines.push('\n');
        count += 1;
    }
    let cut = cut.then(|| format!("파일이 커서 처음 {count}줄만 보입니다"));
    let long = long.then(|| "아주 긴 줄은 앞부분만 보입니다".to_owned());
    let notes: Vec<String> = cut.into_iter().chain(long).collect();
    File::Text {
        text: Text::new(&lines),
        cut: (!notes.is_empty()).then(|| Text::new(&notes.join(". "))),
    }
}

#[cfg(test)]
#[expect(clippy::indexing_slicing, reason = "a test may panic")]
mod tests {
    use super::*;

    fn names(all: &str, modified: &str, ignored: &str) -> Names {
        let part = |words: &str| (words.replace('|', "\0").into_bytes(), None);
        Names {
            all: part(all),
            modified: part(modified),
            ignored: part(ignored),
        }
    }

    fn paths(paths: &[FilePath]) -> Vec<&str> {
        paths.iter().map(FilePath::as_str).collect()
    }

    #[test]
    fn cp12_missing_name_is_not_told() {
        let whole =
            "? new|H 100644 0 0\ta|R 100644 0 0\tb|H 100644 0 0\tb|H 160000 0 0\tsub|? other/|";
        let mut names = names(whole, "a|", "x/|y|");
        let found = listed(&names, true);
        assert_eq!(paths(&found.names), ["a", "new"]);
        let changed: Vec<_> = found.changed.iter().map(|(_, change)| *change).collect();
        assert_eq!(changed, [Change::Modified, Change::Deleted, Change::Added]);
        assert_eq!(paths(&found.ignored), ["x", "y"]);
        assert_eq!(found.note, None);
        // Any of the three was cut, and the last name with it.
        names.modified = (b"a\0ne".to_vec(), Some("long".to_owned()));
        let found = listed(&names, true);
        assert_eq!(found.changed.len(), 3);
        assert!(found.note.unwrap().as_str().contains("빠진"));
        // Without git nothing is new, and that is said.
        names.modified = Part::default();
        let found = listed(&names, false);
        assert_eq!(found.changed.len(), 1);
        assert!(found.note.unwrap().as_str().contains("git이 없어"));
    }

    /// A UI cuts the link at a message that is too long, and would ask for it again and again.
    #[test]
    fn cp09_names_from_inside_make_an_answer_that_no_ui_takes() {
        let name = "\u{1}".repeat(1000);
        let all: String = (0..NAMES_LIMIT as usize / 1100)
            .map(|n| format!("? {n}{name}|"))
            .collect();
        let found = listed(&names(&all, "", ""), true);
        assert!(found.note.is_some() && found.names.len() > 1000);
        let answer = piecrust_protocol::Found::Files(Ok(found));
        let length = piecrust_protocol::encode(&answer).unwrap().len();
        assert!((ROOM / 2..60 << 20).contains(&length), "{length}");
    }

    #[test]
    fn cp12_folder_shows_what_is_in_another() {
        let of = |path| FilePath::new(path).unwrap();
        let asked = [of(""), of("gone"), of("d"), of("late")];
        let answer = b"+\0dd\0f\xff\0ld/x\0=3\0!2\0+\0oe\0=0\0+\0ff\0";
        let mut found = folders(&asked, answer).into_iter();
        let mut next = || found.next().unwrap();
        let (path, first) = next();
        let first = first.unwrap();
        assert_eq!((path.as_str(), first.left_out), ("", 4));
        assert_eq!(first.entries.len(), 2);
        assert_eq!(first.entries[0].kind, Kind::Folder);
        assert_eq!(next().1.unwrap_err().as_str(), "지금은 없습니다");
        let entry = Entry {
            path: of("d/e"),
            kind: Kind::Other,
        };
        assert_eq!(next().1.unwrap().entries, [entry]);
        // The answer ends before its end.
        assert!(next().1.unwrap_err().as_str().contains("너무 많습니다"));
    }

    #[test]
    fn cp12_number_of_a_line_is_not_that_of_the_file() {
        let text = |bytes: &[u8]| match shown(bytes, bytes.len() as u64) {
            File::Text { text, cut } => (text.as_str().to_owned(), cut),
            other => panic!("{other:?}"),
        };
        let (seen, cut) = text("a\r\n\tb\u{2028}c\n\n\u{1b}[2J\u{202e}\r\r\n\u{301}d".as_bytes());
        assert_eq!(seen, "a\n    b\u{fffd}c\n\n␛[2J\u{fffd}\n◌\u{301}d\n");
        assert_eq!(cut, None);
        let long = format!("{}\nend", "x".repeat(10_000));
        let (seen, cut) = text(long.as_bytes());
        assert_eq!(seen.lines().count(), 2);
        assert!(seen.ends_with("x\nend\n") && cut.unwrap().as_str().contains("긴 줄"));
        // More than a text holds, though the file is not.
        let tabs = "\t\n".repeat(MAX_FILE / 2);
        let (seen, cut) = text(tabs.as_bytes());
        let count = seen.lines().count();
        assert_eq!(count, MAX_FILE / 5);
        assert!(cut.unwrap().as_str().contains(&format!("처음 {count}줄")));
        assert_eq!(text(b""), (String::new(), None));
        assert!(matches!(shown(b"ab", 3), File::Text { cut: Some(_), .. }));
        assert_eq!(shown(b"PNG\0\n", 5), File::Binary(5));
    }

    #[test]
    fn cp10_link_or_answer_from_inside_speaks_as_piecrust() {
        let target = file(b"la\n\xe2\x80\xaeb\0").unwrap();
        assert_eq!(target, File::Link(Text::new("a␊\u{202e}b")));
        assert_eq!(
            file(b"!1\0").unwrap_err(),
            "샌드박스가 닫아 둔 곳이라 열지 않습니다"
        );
        assert!(file(b"!\0").unwrap_err().contains("link"));
        for broken in [&b""[..], b"f", b"f12", b"fx\0abc", b"q\0"] {
            assert!(file(broken).is_err(), "{broken:?}");
        }
    }
}
