//! The record of what a session costs. No sandbox reaches it.

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use piecrust_core::cost::Cost;
use piecrust_policy::cost::{Choices, Kept, Ledger};
use piecrust_proxy::Spending;
use serde::{Deserialize, Serialize};

use super::Costs;
use crate::start::{replace, replace_on_disk, small_text};

/// It is some hundred bytes long.
const MAX_RECORD: u64 = 16 << 10;

/// Amounts are kept and never what they were made of, so that a version with other prices changes
/// nothing in what was spent.
#[derive(Debug, Serialize, Deserialize)]
struct Record {
    /// Written also when there is none: a record without it is damaged.
    #[serde(deserialize_with = "Option::deserialize")]
    limit: Option<u64>,
    spent: u64,
    uncounted: u64,
    guessed: u64,
    fast: Vec<String>,
    fallbacks: Vec<String>,
    /// A record from before there was advice has none.
    #[serde(default)]
    advice: bool,
    /// In seconds since 1970. A record from before this was kept has none.
    #[serde(default)]
    cuts: Vec<u64>,
    /// A record from before there were teams has none.
    #[serde(default)]
    given: u64,
}

impl Record {
    fn of(kept: &Kept) -> Self {
        let names = |ids: &BTreeSet<&str>| ids.iter().map(|id| (*id).to_owned()).collect();
        Self {
            limit: kept.limit,
            spent: kept.spent,
            uncounted: kept.uncounted,
            guessed: kept.guessed,
            fast: names(&kept.choices.fast),
            fallbacks: names(&kept.choices.fallbacks),
            advice: kept.choices.advice,
            cuts: kept.cuts.iter().map(Duration::as_secs).collect(),
            given: kept.given,
        }
    }

    /// Without the models that this version does not offer any more.
    fn kept(&self) -> Kept {
        Kept {
            limit: self.limit,
            spent: self.spent,
            uncounted: self.uncounted,
            guessed: self.guessed,
            choices: Choices {
                advice: self.advice,
                ..Choices::of(
                    self.fast.iter().map(String::as_str),
                    self.fallbacks.iter().map(String::as_str),
                )
            },
            cuts: self.cuts.iter().copied().map(Duration::from_secs).collect(),
            given: self.given,
        }
    }
}

/// Goes on with what the file says. A file that cannot be read may have held a limit, so that is
/// not the same as none.
fn ledger(file: Option<&PathBuf>) -> Ledger {
    let Some(file) = file else {
        return Ledger::default();
    };
    match small_text(file, MAX_RECORD) {
        Ok(text) => serde_json::from_str::<Record>(&text)
            .map_or_else(|_| Ledger::damaged(), |record| Ledger::new(record.kept())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ledger::default(),
        Err(_) => Ledger::damaged(),
    }
}

fn write(file: &Path, kept: &Kept) -> io::Result<()> {
    let record = serde_json::to_vec(&Record::of(kept))?;
    // No request leaves before this is done, so under a limit nothing that was sent is forgotten
    // when the power fails. On a Mac it takes 6 ms, and 16 at the 99th percentile.
    match kept.limit {
        Some(_) => replace_on_disk(file, &mut &*record),
        None => replace(file, &mut &*record),
    }
}

/// For the session whose record is in this file. Without a file nothing outlives this process.
pub(crate) fn costs(file: Option<PathBuf>) -> (Spending, Costs) {
    let ledger = ledger(file.as_ref());
    let keep = Arc::new(move |kept: &Kept| {
        let Some(file) = &file else {
            return Ok(());
        };
        write(file, kept)
    });
    let (spending, news) = Spending::new(ledger, keep);
    let costs = Costs {
        account: spending.account(),
        spending: spending.clone(),
        news,
    };
    (spending, costs)
}

/// Begins the record of a session that is made from another, with the choices of the other and
/// nothing spent. `limit` makes the new one of that of the other. The answers that were cut off go
/// with it, or the new one would allow some more. Returns what the new one begins with.
pub(crate) fn hand_on(
    from: &PathBuf,
    to: PathBuf,
    limit: impl FnOnce(Option<u64>) -> Option<u64>,
) -> io::Result<Cost> {
    let ledger = ledger(Some(from));
    if ledger.is_damaged() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let kept = ledger.kept();
    let begins = Kept {
        limit: limit(kept.limit),
        spent: 0,
        uncounted: 0,
        guessed: 0,
        given: 0,
        ..kept
    };
    write(&to, &begins)?;
    Ok(costs(Some(to)).1.now())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::{PermissionsExt, symlink};

    use piecrust_core::Text;
    use piecrust_core::status::Order;

    use super::*;

    const WHOLE: &str = r#"{"limit":5000000,"spent":1234567,"uncounted":2,"guessed":3,"fast":["claude-opus-5-5"],"fallbacks":["claude-opus-5"]}"#;

    /// The place of a record in a new folder, and the record in it, if there is one.
    fn record(test: &str, text: Option<&str>) -> PathBuf {
        let folder = format!("piecrust-costs-{test}-{}", std::process::id());
        let folder = std::env::temp_dir().join(folder);
        drop(fs::remove_dir_all(&folder));
        fs::create_dir(&folder).unwrap();
        let file = folder.join("costs.json");
        if let Some(text) = text {
            fs::write(&file, text).unwrap();
        }
        file
    }

    fn opened(file: &Path) -> Cost {
        costs(Some(file.to_owned())).1.now()
    }

    #[test]
    fn cp26_limit_or_choices_are_lost_when_the_session_is_opened_again() {
        let file = record("again", None);
        let (_, mut costs) = costs(Some(file.clone()));
        assert_eq!(costs.now(), Cost::default());
        let model = "claude-opus-5-5".to_owned();
        costs.order(&Order::Fast { model, on: true });
        let model = "claude-opus-4-8".to_owned();
        costs.order(&Order::Fallback { model, on: true });
        costs.order(&Order::Advice(true));
        costs.order(&Order::Limit(Some(7)));
        let now = costs.now();
        assert_eq!(now.limit, Some(7));
        assert_eq!((now.fast.len(), now.fallbacks.len()), (1, 1));
        assert_eq!(opened(&file), now);
        let mode = fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        costs.order(&Order::Limit(None));
        assert_eq!(opened(&file).limit, None);
    }

    #[test]
    fn cp26_answers_that_were_cut_off_are_forgotten_when_the_session_is_opened_again() {
        let kept = Kept {
            limit: Some(1),
            cuts: vec![Duration::from_secs(1_798_000_000)],
            ..Kept::default()
        };
        let text = serde_json::to_string(&Record::of(&kept)).unwrap();
        let read: Record = serde_json::from_str(&text).unwrap();
        assert_eq!(read.kept(), kept);
        // One that was written before this was kept.
        let read: Record = serde_json::from_str(WHOLE).unwrap();
        assert!(read.kept().cuts.is_empty());
    }

    #[test]
    fn cp26_branched_session_allows_more_answers_that_were_cut_off() {
        let text = WHOLE.replace('}', r#","cuts":[1798000000]}"#);
        let from = record("branch", Some(&text));
        let to = from.with_file_name("branch.json");
        hand_on(&from, to.clone(), |limit| limit).unwrap();
        let kept = |file| ledger(Some(file)).kept();
        let wanted = Kept {
            spent: 0,
            uncounted: 0,
            guessed: 0,
            ..kept(&from)
        };
        assert_eq!(wanted.cuts, [Duration::from_secs(1_798_000_000)]);
        assert_eq!(kept(&to), wanted);
    }

    /// Prices and models of another version of PieCrust are not those of this one.
    #[test]
    fn cp26_new_version_changes_what_was_spent() {
        let text = WHOLE.replace("claude-opus-5\"", "claude-opus-3\"").replace(
            "\"fast\":[",
            "\"fast\":[\"claude-gone\",\"claude-sonnet-5-5\",",
        );
        let kept = opened(&record("version", Some(&text)));
        assert_eq!((kept.spent, kept.limit), (1_234_567, Some(5_000_000)));
        assert_eq!((kept.uncounted, kept.guessed), (2, 3));
        assert_eq!(kept.fast, [Text::new("claude-opus-5-5")]);
        assert_eq!(kept.fallbacks, []);
        assert!(!kept.damaged);
    }

    /// It may have held a limit. So the user decides, and until then the file stays as it is.
    #[test]
    fn cp26_damaged_record_is_taken_for_a_session_without_a_limit() {
        let long = format!("{WHOLE}{}", " ".repeat(16 << 10));
        for text in [
            "",
            "{",
            "{}",
            "null",
            &WHOLE.replace("\"limit\":5000000,", ""),
            &WHOLE.replace("1234567", "-1"),
            &WHOLE.replace("1234567", "1.5"),
            &WHOLE.replace("1234567", "99999999999999999999"),
            &long,
        ] {
            let file = record("damaged", Some(text));
            let (spending, mut costs) = costs(Some(file.clone()));
            assert!(costs.now().damaged, "{text}");
            assert!(costs.now().problem().unwrap().contains("손상"));
            // Another choice is no answer to it.
            let model = "claude-opus-5-5".to_owned();
            costs.order(&Order::Fast { model, on: true });
            spending.finish();
            assert_eq!(fs::read_to_string(&file).unwrap(), text);
            assert!(opened(&file).damaged);

            costs.order(&Order::Limit(None));
            assert!(!costs.now().damaged && costs.now().problem().is_none());
            assert_eq!(opened(&file), costs.now());
            assert_eq!(opened(&file).fast.len(), 1);
        }
    }

    #[test]
    fn cp26_record_that_is_no_file_is_followed() {
        let file = record("link", None);
        let target = file.with_file_name("target");
        fs::write(&target, WHOLE).unwrap();
        symlink(&target, &file).unwrap();
        let (_, mut costs) = costs(Some(file.clone()));
        assert!(costs.now().damaged);
        costs.order(&Order::Limit(Some(1)));
        assert_eq!(fs::read_to_string(&target).unwrap(), WHOLE);
        assert_eq!(opened(&file).limit, Some(1));
    }

    /// No test cuts the power. A folder that may not be read can be written to, but not synced.
    #[test]
    fn cp26_power_failure_takes_back_what_was_sent_under_a_limit() {
        let file = record("power", None);
        let folder = file.parent().unwrap();
        let mode = |mode| fs::set_permissions(folder, fs::Permissions::from_mode(mode)).unwrap();
        let (_, mut costs) = costs(Some(file.clone()));
        mode(0o300);
        // Whoever has set no limit does not wait for the disk.
        costs.order(&Order::Limit(None));
        assert!(!costs.now().unkept);
        costs.order(&Order::Limit(Some(1)));
        assert!(costs.now().unkept);
        mode(0o700);
        costs.order(&Order::Limit(Some(2)));
        assert!(!costs.now().unkept);
        assert_eq!(opened(&file).limit, Some(2));
    }

    #[test]
    fn cp26_record_that_cannot_be_written_is_not_seen() {
        let file = record("full", None);
        let folder = file.parent().unwrap();
        let (_, mut costs) = costs(Some(file.clone()));
        fs::remove_dir(folder).unwrap();
        costs.order(&Order::Limit(Some(1)));
        assert!(costs.now().unkept && costs.now().problem().is_some());
        fs::create_dir(folder).unwrap();
        costs.order(&Order::Limit(Some(2)));
        assert!(!costs.now().unkept);
        assert_eq!(opened(&file).limit, Some(2));
    }
}
