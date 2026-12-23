//! The files of the workspace: their tree, a search by name, and the text of one. All of it comes
//! from inside the sandbox.

mod ui;

use crossterm::event::KeyEvent;
use piecrust_client::files::Kind;
use piecrust_client::{Command, RowEntry, Tree};

use crate::shared::menu::{Does, Entry};
use crate::shared::{Reply, keys};

pub(crate) const ENTRY: Entry = Entry {
    names: ["파일", "files"],
    key: Some(keys::FILES),
    about: "파일 보기와 찾기",
    does: Does::Open(|| Box::<Page>::default()),
};

/// Columns that one key press moves sideways.
const STEP: usize = 20;

#[derive(Default)]
struct Page {
    tree: Tree,
    list: View,
    file: View,
    /// Columns of the file that are scrolled out on the left, and all that the longest line on the
    /// screen has too many.
    left: usize,
    hidden: usize,
}

/// What of some rows is on the screen, and which one is picked.
#[derive(Default)]
struct View {
    at: usize,
    top: usize,
    height: usize,
}

impl View {
    /// Returns whether the key moves.
    fn key(&mut self, key: &KeyEvent, rows: usize) -> bool {
        let page = self.height.saturating_sub(1).max(1);
        self.at = if keys::UP.is(key) {
            self.at.saturating_sub(1)
        } else if keys::DOWN.is(key) {
            self.at + 1
        } else if keys::PAGE_UP.is(key) {
            self.at.saturating_sub(page)
        } else if keys::PAGE_DOWN.is(key) {
            self.at + page
        } else if keys::TOP.is(key) || keys::HOME.is(key) {
            0
        } else if keys::BOTTOM.is(key) || keys::END.is(key) {
            rows
        } else {
            return false;
        };
        self.at = self.at.min(rows.saturating_sub(1));
        true
    }
}

impl Page {
    fn picked(&self) -> Option<&RowEntry> {
        self.tree.rows().get(self.list.at)?.entry.as_ref()
    }

    fn press(&mut self, key: &KeyEvent) -> Reply {
        if self.tree.file().is_some() {
            return self.press_in_file(key);
        }
        if self.list.key(key, self.tree.rows().len()) {
            return Reply::Redraw;
        }
        let typed = self.tree.typed();
        if keys::ESCAPE.is(key) && !typed.is_empty() {
            return self.search(String::new());
        }
        if keys::BACKSPACE.is(key) {
            let mut typed = typed.to_owned();
            typed.pop();
            return self.search(typed);
        }
        if let Some(c) = keys::typed(key) {
            return self.search(format!("{typed}{c}"));
        }
        let Some(entry) = self.picked().cloned() else {
            return Reply::Nothing;
        };
        let folder = entry.kind == Kind::Folder;
        let opens = keys::ENTER.is(key) || keys::RIGHT.is(key) && !entry.open;
        if keys::MENTION.is(key) {
            Reply::Mention(entry.path.mention())
        } else if opens && folder {
            let ask = self.tree.toggle(&entry.path);
            ask.map_or(Reply::Redraw, |ask| Reply::Send(Command::Ask(ask)))
        } else if opens {
            (self.file, self.left) = (View::default(), 0);
            Reply::Send(Command::Ask(self.tree.open(entry.path)))
        } else if keys::LEFT.is(key) && entry.open {
            // It only closes, so there is nothing to ask.
            drop(self.tree.toggle(&entry.path));
            Reply::Redraw
        } else if keys::LEFT.is(key) {
            self.go_up();
            Reply::Redraw
        } else {
            Reply::Nothing
        }
    }

    /// To the folder that the picked line is in.
    fn go_up(&mut self) {
        let rows = self.tree.rows();
        let depth = rows.get(self.list.at).map_or(0, |row| row.depth);
        let above = rows
            .iter()
            .take(self.list.at)
            .rposition(|row| row.depth < depth);
        self.list.at = above.unwrap_or(self.list.at);
    }

    fn search(&mut self, typed: String) -> Reply {
        self.tree.search(&typed);
        self.list.at = 0;
        Reply::Redraw
    }

    fn press_in_file(&mut self, key: &KeyEvent) -> Reply {
        let Some(file) = self.tree.file() else {
            return Reply::Nothing;
        };
        if keys::ESCAPE.is(key) {
            self.tree.close();
        } else if keys::MENTION.is(key) {
            return Reply::Mention(file.path.mention());
        } else if keys::TOP.is(key) || keys::HOME.is(key) {
            (self.file.at, self.left) = (0, 0);
        } else if keys::LEFT.is(key) {
            self.left = self.left.saturating_sub(STEP);
        } else if keys::RIGHT.is(key) {
            self.left = (self.left + STEP).min(self.hidden.max(self.left));
        } else if !self
            .file
            .key(key, file.count().saturating_sub(self.file.height) + 1)
        {
            return Reply::Nothing;
        }
        Reply::Redraw
    }
}
