//! What changed in the workspace. The text comes from inside the sandbox, so it is something to
//! read and never the ground for an approval.

mod model;
mod review;
mod ui;

use crate::shared::keys;
use crate::shared::menu::{Does, Entry};

pub(crate) const ENTRY: Entry = Entry {
    names: ["바뀐 내용", "diff"],
    key: Some(keys::DIFF),
    about: "파일마다 바뀐 줄",
    does: Does::Open(|| Box::<model::Diff>::default()),
};
