//! The tree of the workspace, the search in it and the file that is open: what both UIs show of
//! them, and what they ask for. What they draw of a name is a [`Text`].

use std::collections::{BTreeMap, BTreeSet};

use piecrust_core::{FilePath, Text};
use piecrust_protocol::files::{File, Files, Folder, Kind, MAX_FOLDERS, Mark};
use piecrust_protocol::{Ask, Found};

/// Files that a search shows.
const MOST: usize = 200;

/// Begin anew with every session.
#[derive(Debug)]
pub struct Tree {
    /// Those that were ever open. A folder that opens again shows the old answer until the new one
    /// comes.
    folders: BTreeMap<FilePath, Result<Folder, Text>>,
    open: BTreeSet<FilePath>,
    files: Option<Result<Files, Text>>,
    typed: String,
    tree: Vec<Row>,
    found: Vec<Row>,
    file: Option<Opened>,
}

/// A line of the tree or of what was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// How many folders it is in.
    pub depth: usize,
    /// The name, or all of the path if it was found. With no `entry` a sentence of PieCrust.
    pub words: Text,
    pub entry: Option<RowEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowEntry {
    pub path: FilePath,
    pub kind: Kind,
    /// What is in the folder is below it.
    pub open: bool,
    pub mark: Option<Mark>,
}

impl RowEntry {
    /// What a sign says of it, in words.
    pub fn about(&self) -> Option<&'static str> {
        let kind = match self.kind {
            Kind::Link => Some("링크"),
            Kind::Other => Some("파이프나 장치"),
            Kind::Folder | Kind::File => None,
        };
        self.mark.map(Mark::words).or(kind)
    }
}

/// The file that is on the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opened {
    pub path: FilePath,
    /// `None` until it is read.
    found: Option<Result<File, Text>>,
    /// Where each line starts, and where one more would.
    starts: Vec<usize>,
}

impl Opened {
    fn new(path: FilePath, found: Option<Result<File, Text>>) -> Self {
        let mut starts = Vec::new();
        if let Some(Ok(File::Text { text, .. })) = &found
            && !text.as_str().is_empty()
        {
            let text = text.as_str();
            let text = text.strip_suffix('\n').unwrap_or(text);
            let breaks = text.match_indices('\n').map(|(at, _)| at + 1);
            starts.extend([0].into_iter().chain(breaks).chain([text.len() + 1]));
        }
        Self {
            path,
            found,
            starts,
        }
    }

    pub fn count(&self) -> usize {
        self.starts.len().saturating_sub(1)
    }

    /// Counted from 0.
    pub fn line(&self, at: usize) -> &str {
        let Some(Ok(File::Text { text, .. })) = &self.found else {
            return "";
        };
        let ends = self.starts.get(at).zip(self.starts.get(at + 1));
        let line = ends.and_then(|(from, to)| text.as_str().get(*from..to - 1));
        line.unwrap_or_default()
    }

    /// What there is to say besides the lines, and in place of them if there are none.
    pub fn note(&self) -> Option<String> {
        match self.found.as_ref() {
            None => Some("파일을 읽는 중입니다".into()),
            Some(Err(why)) => Some(why.as_str().into()),
            Some(Ok(File::Text { cut: Some(cut), .. })) => Some(cut.as_str().into()),
            Some(Ok(File::Text { .. })) => (self.count() == 0).then(|| "빈 파일입니다".into()),
            Some(Ok(File::Binary(bytes))) => Some(format!(
                "그림이나 실행 파일처럼 글이 아닌 파일이라 보이지 않습니다. 크기 {}",
                crate::kept::size(*bytes)
            )),
            Some(Ok(File::Link(target))) => Some(format!(
                "다른 곳을 가리키는 링크입니다. 따라가지 않습니다: {}",
                target.as_str()
            )),
            Some(Ok(File::Other)) => Some("파이프나 장치라 열지 않습니다".into()),
        }
    }

    /// Whether the built-in browser shows this file: a page or a picture by its ending, that was
    /// read as a file.
    pub fn shows_in_browser(&self) -> bool {
        const ENDINGS: [&str; 8] = ["html", "htm", "svg", "png", "jpg", "jpeg", "gif", "webp"];
        let read = matches!(self.found, Some(Ok(File::Text { .. } | File::Binary(_))));
        let name = self.path.as_str().rsplit_once('.');
        let ending = name.map_or("", |(_, ending)| ending);
        read && ENDINGS.iter().any(|it| ending.eq_ignore_ascii_case(it))
    }

    /// Whether anything of the file is known.
    pub fn is_read(&self) -> bool {
        matches!(self.found, Some(Ok(_)))
    }
}

impl Default for Tree {
    fn default() -> Self {
        let mut tree = Self {
            folders: BTreeMap::new(),
            open: BTreeSet::new(),
            files: None,
            typed: String::new(),
            tree: Vec::new(),
            found: Vec::new(),
            file: None,
        };
        // That it is being read is a row, too.
        tree.grow();
        tree
    }
}

impl Tree {
    /// Everything on the screen anew: when it opens, and when something may have changed it.
    pub fn asks(&self) -> Vec<Ask> {
        let open = |row: &Row| row.entry.clone().filter(|entry| entry.open);
        let mut folders = vec![FilePath::default()];
        folders.extend(self.tree.iter().filter_map(open).map(|entry| entry.path));
        let folders = folders.chunks(MAX_FOLDERS);
        let file = self.file.iter().map(|file| Ask::File(file.path.clone()));
        std::iter::once(Ask::Files)
            .chain(folders.map(|some| Ask::Folders(some.to_vec())))
            .chain(file)
            .collect()
    }

    /// Takes what is about files. An answer for something that is not open any more is dropped.
    pub fn arrived(&mut self, found: Found) {
        match found {
            Found::Files(files) => {
                self.files = Some(files);
                self.find();
            }
            Found::Folders(folders) => self.folders.extend(folders),
            Found::File(path, file) if self.file.as_ref().is_some_and(|it| it.path == path) => {
                self.file = Some(Opened::new(path, Some(file)));
            }
            _ => return,
        }
        self.grow();
    }

    /// The tree, or what was found if something is typed.
    pub fn rows(&self) -> &[Row] {
        if self.typed.trim().is_empty() {
            &self.tree
        } else {
            &self.found
        }
    }

    /// What the marks and the search do without.
    pub fn note(&self) -> Option<&str> {
        match self.files.as_ref()? {
            Ok(files) => files.note.as_ref().map(Text::as_str),
            Err(why) => Some(why.as_str()),
        }
    }

    /// Whether anything of the workspace is known.
    pub fn is_read(&self) -> bool {
        let root = self.folders.get(&FilePath::default());
        matches!(root, Some(Ok(_))) || matches!(self.files, Some(Ok(_)))
    }

    pub fn typed(&self) -> &str {
        &self.typed
    }

    pub fn search(&mut self, typed: &str) {
        typed.clone_into(&mut self.typed);
        self.find();
    }

    /// Opens or closes a folder.
    #[must_use = "the session has to be asked what is in it"]
    pub fn toggle(&mut self, folder: &FilePath) -> Option<Ask> {
        let opens = !self.open.remove(folder);
        if opens {
            self.open.insert(folder.clone());
        }
        self.grow();
        opens.then(|| Ask::Folders(vec![folder.clone()]))
    }

    pub fn file(&self) -> Option<&Opened> {
        self.file.as_ref()
    }

    #[must_use = "the session has to be asked for it"]
    pub fn open(&mut self, file: FilePath) -> Ask {
        self.file = Some(Opened::new(file.clone(), None));
        Ask::File(file)
    }

    pub fn close(&mut self) {
        self.file = None;
    }

    fn grow(&mut self) {
        let mut rows = Vec::new();
        self.add(&FilePath::default(), 0, &mut rows);
        self.tree = rows;
    }

    /// As deep as a path has names, which its length limits.
    fn add(&self, folder: &FilePath, depth: usize, rows: &mut Vec<Row>) {
        let note = |words: &str| Row {
            depth,
            words: Text::new(words),
            entry: None,
        };
        let folder = match self.folders.get(folder) {
            None => return rows.push(note("폴더를 읽는 중입니다")),
            Some(Err(why)) => return rows.push(note(why.as_str())),
            Some(Ok(folder)) => folder,
        };
        for entry in &folder.entries {
            let open = entry.kind == Kind::Folder && self.open.contains(&entry.path);
            rows.push(Row {
                depth,
                words: entry.path.name(),
                entry: Some(RowEntry {
                    path: entry.path.clone(),
                    kind: entry.kind,
                    open,
                    mark: self.mark(&entry.path),
                }),
            });
            if open {
                self.add(&entry.path, depth + 1, rows);
            }
        }
        match folder.left_out {
            0 if folder.entries.is_empty() => rows.push(note("빈 폴더입니다")),
            0 => {}
            more => rows.push(note(&format!(
                "{more}개가 더 있습니다. 너무 많거나 이름을 읽을 수 없어 보이지 않습니다"
            ))),
        }
    }

    pub fn mark(&self, path: &FilePath) -> Option<Mark> {
        self.files.as_ref()?.as_ref().ok()?.mark(path)
    }

    fn find(&mut self) {
        let note = |words: &str| Row {
            depth: 0,
            words: Text::new(words),
            entry: None,
        };
        self.found = match &self.files {
            None => vec![note("파일 이름을 읽는 중입니다")],
            Some(Err(why)) => vec![note(why.as_str())],
            Some(Ok(files)) => {
                let mut found = files.matching(&self.typed, MOST + 1);
                let more = found.len() > MOST;
                found.truncate(MOST);
                let row = |path: &FilePath| Row {
                    depth: 0,
                    words: path.shown(),
                    entry: Some(RowEntry {
                        path: path.clone(),
                        kind: Kind::File,
                        open: false,
                        mark: files.mark(path),
                    }),
                };
                let mut rows: Vec<Row> = found.into_iter().map(row).collect();
                if rows.is_empty() {
                    rows.push(note("그런 이름의 파일이 없습니다"));
                }
                if more {
                    let most = format!("처음 {MOST}개만 보입니다. 이름을 더 입력하세요");
                    rows.push(note(&most));
                }
                rows.push(note(Files::LEFT_OUT));
                rows
            }
        };
    }
}

#[cfg(test)]
#[expect(clippy::indexing_slicing, reason = "a test may panic")]
mod tests {
    use piecrust_protocol::files::Entry;

    use super::*;

    fn path(path: &str) -> FilePath {
        FilePath::new(path).unwrap()
    }

    fn folder(entries: &[(&str, Kind)], left_out: u64) -> Result<Folder, Text> {
        let entry = |(name, kind): &(&str, Kind)| Entry {
            path: path(name),
            kind: *kind,
        };
        let entries = entries.iter().map(entry).collect();
        Ok(Folder { entries, left_out })
    }

    fn lines(tree: &Tree) -> Vec<String> {
        let line = |row: &Row| {
            let about = row.entry.as_ref().and_then(RowEntry::about);
            let about = about.map_or_else(String::new, |about| format!(" [{about}]"));
            format!("{}{}{about}", " ".repeat(row.depth), row.words.as_str())
        };
        tree.rows().iter().map(line).collect()
    }

    fn text(text: &str) -> Result<File, Text> {
        Ok(File::Text {
            text: Text::new(text),
            cut: None,
        })
    }

    #[test]
    fn cp12_tree_shows_a_folder_that_is_closed_gone_or_not_read() {
        let mut tree = Tree::default();
        assert_eq!(lines(&tree), ["폴더를 읽는 중입니다"]);
        assert!(!tree.is_read());
        assert_eq!(tree.asks(), [Ask::Files, Ask::Folders(vec![path("")])]);
        let root = [("d", Kind::Folder), ("a", Kind::File), ("l", Kind::Link)];
        tree.arrived(Found::Folders(vec![(path(""), folder(&root, 3))]));
        assert!(lines(&tree)[3].starts_with("3개가 더 있습니다"));
        assert!(tree.is_read());
        assert_eq!(tree.toggle(&path("d")), Some(Ask::Folders(vec![path("d")])));
        assert_eq!(lines(&tree)[..2], ["d", " 폴더를 읽는 중입니다"]);
        let below = [("d/e", Kind::Folder), ("d/p", Kind::Other)];
        tree.arrived(Found::Folders(vec![(path("d"), folder(&below, 0))]));
        assert!(tree.toggle(&path("d/e")).is_some());
        tree.arrived(Found::Folders(vec![(path("d/e"), folder(&[], 0))]));
        let seen = [
            "d",
            " e",
            "  빈 폴더입니다",
            " p [파이프나 장치]",
            "a",
            "l [링크]",
        ];
        assert_eq!(lines(&tree)[..6], seen);
        let all = Ask::Folders(vec![path(""), path("d"), path("d/e")]);
        assert_eq!(tree.asks(), [Ask::Files, all]);
        // What is below a closed folder is not asked for, and is there again when it opens.
        assert_eq!(tree.toggle(&path("d")), None);
        assert_eq!(tree.asks()[1], Ask::Folders(vec![path("")]));
        assert!(tree.toggle(&path("d")).is_some());
        assert_eq!(lines(&tree)[..6], seen);
        // The agent has put a link in place of the folder.
        let root = [("d", Kind::Link)];
        tree.arrived(Found::Folders(vec![(path(""), folder(&root, 0))]));
        assert_eq!(lines(&tree), ["d [링크]"]);
        assert_eq!(tree.asks()[1], Ask::Folders(vec![path("")]));
    }

    #[test]
    fn cp12_search_hides_that_something_is_missing() {
        let mut tree = Tree::default();
        tree.search("f");
        assert_eq!(lines(&tree), ["파일 이름을 읽는 중입니다"]);
        let mut names: Vec<_> = (0..MOST).map(|n| path(&format!("d/f{n:04}"))).collect();
        tree.arrived(Found::Files(Ok(Files {
            names: names.clone(),
            ..Files::default()
        })));
        assert_eq!(lines(&tree).len(), MOST + 1);
        names.push(path("d/f0200"));
        let changed = vec![(names[0].clone(), piecrust_protocol::files::Change::Modified)];
        tree.arrived(Found::Files(Ok(Files {
            names,
            changed,
            note: Some(Text::new("빠졌습니다")),
            ..Files::default()
        })));
        let seen = lines(&tree);
        assert_eq!(seen[0], "d/f0000 [고침]");
        assert_eq!(seen.len(), MOST + 2);
        assert!(seen[MOST].contains("처음 200개") && seen[MOST + 1] == Files::LEFT_OUT);
        assert_eq!(tree.note(), Some("빠졌습니다"));
        tree.search("f0200");
        assert_eq!(lines(&tree), ["d/f0200", Files::LEFT_OUT]);
        tree.search("g");
        assert_eq!(lines(&tree)[0], "그런 이름의 파일이 없습니다");
        tree.arrived(Found::Files(Err(Text::new("시간이 다 됐습니다"))));
        assert_eq!(lines(&tree), ["시간이 다 됐습니다"]);
        // Only spaces search nothing.
        tree.search(" ");
        assert_eq!(lines(&tree), ["폴더를 읽는 중입니다"]);
    }

    #[test]
    fn cp12_answer_for_another_file_is_shown() {
        let mut tree = Tree::default();
        assert_eq!(tree.open(path("a")), Ask::File(path("a")));
        tree.arrived(Found::File(path("b"), text("b\n")));
        let file = tree.file().unwrap();
        assert_eq!((file.count(), file.is_read()), (0, false));
        assert_eq!(file.note().unwrap(), "파일을 읽는 중입니다");
        assert_eq!(tree.asks().last(), Some(&Ask::File(path("a"))));
        for (whole, seen) in [
            ("", &[][..]),
            ("\n", &[""]),
            ("a\n\nb\n", &["a", "", "b"]),
            ("a\n\n", &["a", ""]),
        ] {
            tree.arrived(Found::File(path("a"), text(whole)));
            let file = tree.file().unwrap();
            let lines: Vec<&str> = (0..file.count()).map(|at| file.line(at)).collect();
            assert_eq!(lines, seen, "{whole:?}");
            assert!(file.is_read());
            assert_eq!(file.note().is_some(), seen.is_empty());
            assert_eq!(file.line(9), "");
        }
        tree.close();
        tree.arrived(Found::File(path("a"), text("late")));
        assert_eq!(tree.file(), None);
    }
}
