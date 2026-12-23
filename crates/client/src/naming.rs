//! Naming a file in a message: an `@` and a part of its path open a list of the files that fit, in
//! both UIs. What is chosen is written in place of the `@` and the letters behind it.

use piecrust_core::{FilePath, Text};
use piecrust_protocol::Ask;
use piecrust_protocol::files::{Change, Files, Mark};

/// Files that the list shows.
const MOST: usize = 50;

/// Begins anew with every session.
#[derive(Debug, Default)]
pub struct Naming {
    files: Option<Result<Files, Text>>,
    /// Whether [`Ask::Files`] has to be sent, or is not answered yet.
    asks: Asks,
    word: Option<Word>,
    /// Until another `@`.
    closed: bool,
    picked: usize,
    found: Vec<Named>,
    more: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
enum Asks {
    #[default]
    Nothing,
    Wanted,
    Sent,
}

#[derive(Debug, PartialEq, Eq)]
struct Word {
    /// Where the `@` is, in bytes.
    at: usize,
    typed: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Named {
    pub path: FilePath,
    pub mark: Option<Mark>,
}

impl Naming {
    /// Call it with everything before the cursor whenever that may have changed, also with the
    /// syllable that is being composed. The files are asked for anew with every `@`.
    pub fn follow(&mut self, before: &str) {
        let word = word(before);
        if word == self.word {
            return;
        }
        let at = |word: &Option<Word>| word.as_ref().map(|word| word.at);
        let begins = word.is_some() && at(&word) != at(&self.word);
        self.closed &= !begins;
        self.word = word;
        self.find();
        if begins && self.asks == Asks::Nothing {
            self.asks = Asks::Wanted;
        }
    }

    /// What to ask the session now. It says so once.
    #[must_use = "nothing comes without it"]
    pub fn ask(&mut self) -> Option<Ask> {
        let wanted = self.asks == Asks::Wanted;
        wanted.then(|| {
            self.asks = Asks::Sent;
            Ask::Files
        })
    }

    /// Whether the files of the last `@` have not come yet.
    pub fn waits(&self) -> bool {
        self.asks != Asks::Nothing
    }

    pub fn arrived(&mut self, files: Result<Files, Text>) {
        self.asks = Asks::Nothing;
        self.files = Some(files);
        let picked = self.found.get(self.picked).map(|named| named.path.clone());
        self.find();
        let still = |named: &Named| Some(&named.path) == picked.as_ref();
        self.picked = self.found.iter().position(still).unwrap_or_default();
    }

    /// Nothing while no file is being named, or after the user closed the list.
    pub fn open(&self) -> Option<&[Named]> {
        (self.word.is_some() && !self.closed).then_some(&self.found)
    }

    /// The one that Enter takes.
    pub fn picked(&self) -> usize {
        self.picked
    }

    pub fn pick(&mut self, at: usize) {
        self.picked = at.min(self.found.len().saturating_sub(1));
    }

    /// What was typed stays as it is.
    pub fn close(&mut self) {
        self.closed = true;
    }

    /// Where the `@` is, and what to write from there up to the cursor.
    pub fn take(&self, at: usize) -> Option<(usize, String)> {
        let named = self.open()?.get(at)?;
        Some((self.word.as_ref()?.at, format!("{} ", named.path.mention())))
    }

    /// What there is to say besides the files, or in place of them.
    pub fn note(&self) -> Option<&str> {
        match self.files.as_ref() {
            None => Some("파일 이름을 읽는 중입니다"),
            Some(Err(why)) => Some(why.as_str()),
            Some(Ok(_)) if self.found.is_empty() => Some("그런 이름의 파일이 없습니다"),
            Some(Ok(_)) if self.more => Some("더 있습니다. 이름을 더 입력하세요"),
            Some(Ok(files)) => files.note.as_ref().map(Text::as_str),
        }
    }

    fn find(&mut self) {
        self.picked = 0;
        self.found.clear();
        let (Some(Ok(files)), Some(word)) = (&self.files, &self.word) else {
            return;
        };
        let found = if word.typed.is_empty() {
            // Nobody has said anything yet, and these are the likely ones.
            let changed = files.changed.iter();
            let changed = changed.filter(|(_, change)| *change != Change::Deleted);
            let others = files.names.iter().filter(|path| files.mark(path).is_none());
            let all = changed.map(|(path, _)| path).chain(others);
            all.take(MOST + 1).collect()
        } else {
            files.matching(&word.typed, MOST + 1)
        };
        self.more = found.len() > MOST;
        let named = |path: &FilePath| Named {
            path: path.clone(),
            mark: files.mark(path),
        };
        self.found = found.into_iter().take(MOST).map(named).collect();
    }
}

/// The word that the cursor is behind, if it begins with an `@`. An address of a mail does not.
fn word(before: &str) -> Option<Word> {
    let word = before.rsplit(char::is_whitespace).next()?;
    let typed = word.strip_prefix('@')?;
    Some(Word {
        at: before.len() - word.len(),
        typed: typed.to_owned(),
    })
}

#[cfg(test)]
#[expect(clippy::indexing_slicing, reason = "a test may panic")]
mod tests {
    use super::*;

    fn path(path: &str) -> FilePath {
        FilePath::new(path).unwrap()
    }

    fn files() -> Files {
        let changed = [
            ("src/new.rs", Change::Added),
            ("src/old.rs", Change::Deleted),
        ];
        Files {
            names: ["a.rs", "docs/설계 노트.md", "src/main.rs", "src/new.rs"]
                .map(path)
                .into(),
            changed: changed.map(|(name, change)| (path(name), change)).into(),
            ..Files::default()
        }
    }

    fn names(naming: &Naming) -> Vec<&str> {
        let found = naming.open().unwrap_or_default().iter();
        found.map(|named| named.path.as_str()).collect()
    }

    #[test]
    fn cp12_file_is_offered_where_none_is_named_or_put_somewhere_else() {
        let mut naming = Naming::default();
        let asks = |naming: &mut Naming, before: &str| {
            naming.follow(before);
            naming.ask()
        };
        for before in ["", "a", "me@", "me@host", "@a ", "@a\n", "x @a b"] {
            assert_eq!(asks(&mut naming, before), None, "{before:?}");
            assert_eq!(naming.open(), None, "{before:?}");
        }
        assert_eq!(asks(&mut naming, "고쳐 줘 @"), Some(Ask::Files));
        assert_eq!(naming.note(), Some("파일 이름을 읽는 중입니다"));
        // It is on its way already.
        assert_eq!(
            (asks(&mut naming, "x"), asks(&mut naming, "@")),
            (None, None)
        );
        assert!(asks(&mut naming, "고쳐 줘 @").is_none() && naming.waits());
        naming.arrived(Ok(files()));
        // The changed ones first, and none that is gone.
        let all = ["src/new.rs", "a.rs", "docs/설계 노트.md", "src/main.rs"];
        assert_eq!(names(&naming), all);
        assert_eq!(naming.open().unwrap()[0].mark, Some(Mark::Added));
        assert_eq!(naming.note(), None);
        for typed in ["ㄴ", "녿", "노ㅌ", "노트"] {
            assert_eq!(asks(&mut naming, &format!("고쳐 줘 @{typed}")), None);
            let expected: &[&str] = if typed == "녿" { &[] } else { &all[2..3] };
            assert_eq!(names(&naming), expected, "{typed}");
        }
        let there = "고쳐 줘 ".len();
        let words = "\"docs/설계 노트.md\" ".to_owned();
        assert_eq!(naming.take(0), Some((there, words)));
        assert_eq!(naming.take(1), None);
        assert_eq!(asks(&mut naming, "고쳐 줘 @nothing"), None);
        assert_eq!(naming.note(), Some("그런 이름의 파일이 없습니다"));
        // What the agent has changed since is there with the next one.
        assert_eq!(asks(&mut naming, "a.rs @"), Some(Ask::Files));
    }

    #[test]
    fn cp12_list_of_files_comes_back_after_it_was_closed_or_loses_the_mark() {
        let mut naming = Naming::default();
        naming.pick(3);
        naming.follow("@");
        naming.arrived(Ok(files()));
        naming.pick(9);
        assert_eq!(naming.picked(), 3);
        // A file is new, and the mark stays where it was.
        let mut more = files();
        more.names.insert(0, path("0"));
        naming.arrived(Ok(more));
        assert_eq!((names(&naming).len(), naming.picked()), (5, 4));
        naming.follow("@s");
        assert_eq!(naming.picked(), 0);
        naming.close();
        naming.follow("@sr");
        assert_eq!(naming.open(), None);
        assert_eq!(naming.take(0), None);
        naming.follow("@sr @");
        assert!(naming.open().is_some());
        naming.arrived(Err(Text::new("why")));
        assert_eq!((names(&naming).len(), naming.note()), (0, Some("why")));
        let many = (0..=MOST).map(|n| path(&format!("f{n}"))).collect();
        naming.arrived(Ok(Files {
            names: many,
            ..Files::default()
        }));
        assert_eq!(names(&naming).len(), MOST);
        assert!(naming.note().unwrap().starts_with("더 있습니다"));
    }
}
