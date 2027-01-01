//! The record of what a session has searched the web for. No sandbox reaches it.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use piecrust_policy::search::Searched;
use piecrust_proxy::{KeepSearches, Search};
use serde::{Deserialize, Serialize};

use crate::start::{replace_on_disk, small_text};

/// A hundred searches of 300 characters, each with four others that it became.
const MAX_RECORD: u64 = 1 << 20;

#[derive(Debug, Serialize, Deserialize)]
struct Record {
    /// In seconds since 1970.
    at: u64,
    words: String,
    /// As `Searched` has it.
    left: Option<bool>,
    instead: Vec<String>,
}

/// For the session whose record is in this file. Without a file nothing outlives this process.
/// Whether the search was on is not in it: it is off again.
pub(crate) fn search(file: Option<PathBuf>) -> Search {
    Search::new(listed(file.as_ref()), keep(file))
}

/// `None` if the file cannot be read. Then it is not known what has left, and that is not the same
/// as nothing.
fn listed(file: Option<&PathBuf>) -> Option<Vec<Searched>> {
    let Some(file) = file else {
        return Some(Vec::new());
    };
    let text = match small_text(file, MAX_RECORD) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Some(Vec::new()),
        text => text.ok()?,
    };
    let records: Vec<Record> = serde_json::from_str(&text).ok()?;
    let searched = |record: Record| Searched {
        at: Duration::from_secs(record.at),
        words: record.words,
        left: record.left,
        instead: record.instead,
    };
    Some(records.into_iter().map(searched).collect())
}

fn keep(file: Option<PathBuf>) -> KeepSearches {
    Arc::new(move |listed| {
        let Some(file) = &file else {
            return Ok(());
        };
        let record = |searched: &Searched| Record {
            at: searched.at.as_secs(),
            words: searched.words.clone(),
            left: searched.left,
            instead: searched.instead.clone(),
        };
        let records: Vec<Record> = listed.iter().map(record).collect();
        // No search leaves before this is done, so the list has it also when the power fails.
        replace_on_disk(file, &mut &*serde_json::to_vec(&records)?)
    })
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::{PermissionsExt, symlink};

    use super::*;

    const KEPT: &str = r#"[{"at":1800000000,"words":"a","left":true,"instead":["b"]}]"#;

    /// The place of a record in a new folder, and the record in it, if there is one.
    fn record(test: &str, text: Option<&str>) -> PathBuf {
        let folder = format!("piecrust-searches-{test}-{}", std::process::id());
        let folder = std::env::temp_dir().join(folder);
        drop(fs::remove_dir_all(&folder));
        fs::create_dir(&folder).unwrap();
        let file = folder.join("searches.json");
        if let Some(text) = text {
            fs::write(&file, text).unwrap();
        }
        file
    }

    fn searched(words: &str, instead: &[&str]) -> Searched {
        Searched {
            at: Duration::from_secs(1_800_000_000),
            words: words.to_owned(),
            left: Some(true),
            instead: instead.iter().map(|&words| words.to_owned()).collect(),
        }
    }

    #[test]
    fn cp27_next_process_of_a_session_forgets_what_was_searched_or_searches_by_itself() {
        let file = record("again", None);
        for new in [search(None), search(Some(file.clone()))] {
            assert!(new.listed().is_empty() && new.on().is_none());
        }
        // The longest list that there can be.
        let words = "\"\u{10ffff}".repeat(150);
        let each = searched(&words, &[words.as_str(); 4]);
        // What nobody knew stays unknown, and what did not leave has not left.
        let states = [Some(true), None, Some(false)].into_iter().cycle();
        let each = |left| Searched {
            left,
            ..each.clone()
        };
        let all: Vec<Searched> = states.map(each).take(100).collect();
        keep(Some(file.clone()))(&all).unwrap();
        let mode = fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        let again = search(Some(file));
        assert!(again.listed() == all && again.on().is_none());
        // As it was written by this version.
        let file = record("kept", Some(KEPT));
        assert_eq!(listed(Some(&file)), Some(vec![searched("a", &["b"])]));
    }

    #[test]
    fn cp27_damaged_list_is_taken_for_an_empty_one() {
        let long = format!("{KEPT}{}", " ".repeat(1 << 20));
        let half = KEPT.replace(r#","instead":["b"]"#, "");
        for text in [
            "",
            "{}",
            "null",
            "[{}]",
            "[1]",
            &half,
            KEPT.get(..20).unwrap(),
            &long,
        ] {
            let file = record("damaged", Some(text));
            assert_eq!(listed(Some(&file)), None, "{text}");
        }
        let file = record("link", None);
        let target = file.with_file_name("target");
        fs::write(&target, KEPT).unwrap();
        symlink(&target, &file).unwrap();
        assert_eq!(listed(Some(&file)), None);
    }

    #[test]
    fn cp27_list_that_cannot_be_written_is_not_seen() {
        let file = record("full", None);
        fs::remove_dir(file.parent().unwrap()).unwrap();
        assert!(keep(Some(file))(&[searched("a", &[])]).is_err());
        assert!(keep(None)(&[searched("a", &[])]).is_ok());
    }
}
