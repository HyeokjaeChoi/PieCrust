//! The record of the images that a session had made. No sandbox reaches it.

use std::path::PathBuf;
use std::time::Duration;

use piecrust_policy::images::Pictured;
use piecrust_proxy::Pictures;
use serde::{Deserialize, Serialize};

use crate::searches::{keep, listed};

#[derive(Debug, Serialize, Deserialize)]
struct Record {
    /// In seconds since 1970.
    at: u64,
    words: String,
    by: String,
    /// As `Pictured` has it, and the next one too.
    left: Option<bool>,
    cost: Option<u64>,
}

impl From<Record> for Pictured {
    fn from(record: Record) -> Self {
        Self {
            at: Duration::from_secs(record.at),
            words: record.words,
            by: record.by,
            left: record.left,
            cost: record.cost,
        }
    }
}

impl From<&Pictured> for Record {
    fn from(pictured: &Pictured) -> Self {
        Self {
            at: pictured.at.as_secs(),
            words: pictured.words.clone(),
            by: pictured.by.clone(),
            left: pictured.left,
            cost: pictured.cost,
        }
    }
}

/// For the session whose record is in this file, as with [`search`](crate::searches::search). It is
/// off again, whatever it was in another process.
pub(crate) fn images(file: Option<PathBuf>) -> Pictures {
    Pictures::new(listed::<Record, _>(file.as_ref()), keep::<Record, _>(file))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    const KEPT: &str =
        r#"[{"at":1800000000,"words":"a red fox","by":"xAI","left":true,"cost":40000}]"#;

    #[test]
    fn cp35_next_session_makes_images_by_itself_or_forgets_their_number() {
        let folder = format!("piecrust-images-{}", std::process::id());
        let folder = std::env::temp_dir().join(folder);
        drop(fs::remove_dir_all(&folder));
        fs::create_dir(&folder).unwrap();
        let file = folder.join("images.json");
        for new in [images(None), images(Some(file.clone()))] {
            assert!(new.listed().is_empty() && new.on().is_none());
        }
        // The longest list that there can be, with all that can be known of an image.
        let states = [Some(true), None, Some(false)].into_iter().cycle();
        let each = |left: Option<bool>| Pictured {
            at: Duration::from_secs(1_800_000_000),
            words: "\"\u{10ffff}".repeat(1_000),
            by: "OpenAI".to_owned(),
            left,
            cost: left.map(u64::from),
        };
        let all: Vec<Pictured> = states.map(each).take(30).collect();
        keep::<Record, _>(Some(file.clone()))(&all).unwrap();
        let again = images(Some(file.clone()));
        assert!(again.listed() == all && again.on().is_none() && !again.is_lost());

        // As it was written by this version, and then damaged.
        fs::write(&file, KEPT).unwrap();
        let kept = images(Some(file.clone())).listed();
        let kept = kept.first().unwrap();
        assert_eq!((&*kept.words, kept.cost), ("a red fox", Some(40_000)));
        fs::write(&file, KEPT.replace(r#""by":"xAI","#, "")).unwrap();
        assert!(images(Some(file)).is_lost());
    }
}
