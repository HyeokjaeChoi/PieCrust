use piecrust_client::files::Kind;
use piecrust_client::{Ask, Found, RowEntry, Tree};

use crate::shared::kit::TextEdit;

#[derive(Default)]
pub(crate) struct Page {
    pub(super) tree: Tree,
    /// What the user searches for.
    pub(super) typed: TextEdit,
    /// Another one for each change, so that the rows are drawn anew.
    pub(super) version: usize,
}

impl Page {
    pub(crate) fn asks(&self) -> Vec<Ask> {
        self.tree.asks()
    }

    pub(crate) fn arrived(&mut self, found: Found) {
        self.version += 1;
        self.tree.arrived(found);
    }

    /// Finds what is typed now. A syllable that is still being composed counts too, and the
    /// toolkit calls nobody for that. Returns whether it is something new.
    pub(crate) fn search(&mut self) -> bool {
        let typed = self.typed.display().0;
        let new = typed != self.tree.typed();
        if new {
            self.version += 1;
            self.tree.search(&typed);
        }
        new
    }

    /// Whether a file stands beside the tree.
    pub(crate) fn has_file(&self) -> bool {
        self.tree.file().is_some()
    }

    /// What a press on a line does. Returns what to ask the session.
    pub(super) fn press(&mut self, entry: &RowEntry) -> Option<Ask> {
        self.version += 1;
        if entry.kind == Kind::Folder {
            self.tree.toggle(&entry.path)
        } else {
            Some(self.tree.open(entry.path.clone()))
        }
    }

    pub(super) fn close(&mut self) {
        self.version += 1;
        self.tree.close();
    }
}
