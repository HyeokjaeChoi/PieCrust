//! The file of the notes that the user keeps for a workspace. It lies beside the policy file, so
//! nothing inside a sandbox reads or writes it: what a session proposes gets here only when the
//! user sends it from a UI. What may be kept is `piecrust_policy::memory`.

use std::fs;
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use piecrust_core::Text;
use piecrust_policy::memory::{self, Entry, Refused};
use piecrust_protocol::SessionId;
use piecrust_protocol::memory::{Memory, Note, Remember};
use serde::{Deserialize, Serialize};

use crate::run_dir::{lock_until, open_directory};
use crate::start::{private_file, small_text};

const FILE: &str = "memory.json";
/// Much more than the notes may hold, with what JSON writes around them.
const MAX_FILE: usize = 64 << 10;
const VERSION: u32 = 1;
/// Another session writes for some milliseconds. A process that was stopped may hold on forever.
const PATIENCE: Duration = Duration::from_secs(5);

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Kept {
    version: u32,
    entries: Vec<Line>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Line {
    text: String,
    session: SessionId,
    kept: u64,
}

/// The notes of the workspace of one session.
#[derive(Debug, Clone)]
pub struct Notes {
    pub(crate) state_dir: PathBuf,
    /// Written on each note that is kept from here. Not the UI's to say.
    pub(crate) session: SessionId,
}

impl Notes {
    /// Does what was asked, and returns all the notes as they then are. `Err` is a sentence for
    /// the user, and then nothing has changed. Blocks while another session writes.
    pub fn answer(&self, asked: &Remember) -> Result<Memory, String> {
        let file = self.state_dir.join(FILE);
        let problem = |error: io::Error| format!("기억을 저장하지 못했습니다: {error}");
        // Who only looks needs no lock: the file is replaced as a whole.
        let _alone = match asked {
            Remember::List => None,
            _ => Some(alone(&self.state_dir, PATIENCE).map_err(problem)?),
        };
        let mut entries = read(&file)?;
        let before = entries.len();
        match asked {
            Remember::List => {}
            Remember::Keep(text) => {
                let now = SystemTime::now().duration_since(UNIX_EPOCH);
                let entry = Entry {
                    text: text.clone(),
                    session: self.session.to_string(),
                    kept: now.map_or(0, |now| now.as_secs()),
                };
                memory::add(&mut entries, entry).map_err(|refused| refused.words().to_owned())?;
            }
            Remember::Forget(text) => memory::forget(&mut entries, text),
            Remember::ForgetFrom(session) => memory::forget_from(&mut entries, session.as_str()),
        }
        if entries.len() != before {
            write(&file, &entries)?;
        }
        view(entries)
    }
}

/// What the model is given of the notes when a session begins.
pub(crate) fn prompt(state_dir: &Path) -> Result<String, String> {
    Ok(memory::prompt(&read(&state_dir.join(FILE))?))
}

/// Nobody else changes the notes of this folder while the returned file is open.
fn alone(state_dir: &Path, patience: Duration) -> io::Result<File> {
    let lock = open_directory(state_dir)?;
    match lock_until(&lock, Instant::now() + patience)? {
        true => Ok(lock),
        false => Err(io::Error::other("다른 세션이 붙잡고 있습니다")),
    }
}

/// A file that cannot be read is neither changed nor written over.
fn read(file: &Path) -> Result<Vec<Entry>, String> {
    let problem = |why: &str| format!("기억 파일을 읽을 수 없습니다: {}: {why}", file.display());
    let text = match small_text(file, MAX_FILE as u64) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        text => text.map_err(|error| problem(&error.to_string()))?,
    };
    let kept: Kept = serde_json::from_str(&text).map_err(|error| problem(&error.to_string()))?;
    let entries: Vec<Entry> = kept
        .entries
        .into_iter()
        .map(|line| Entry {
            text: line.text,
            session: line.session.to_string(),
            kept: line.kept,
        })
        .collect();
    if kept.version != VERSION || !memory::holds(&entries) {
        return Err(problem("PieCrust가 적지 않은 내용이 있습니다"));
    }
    Ok(entries)
}

/// The whole file at once: whoever reads it finds the old notes or the new.
fn write(file: &Path, entries: &[Entry]) -> Result<(), String> {
    let problem = |error: io::Error| format!("기억을 저장하지 못했습니다: {error}");
    let lines = entries.iter().map(|entry| {
        Ok(Line {
            text: entry.text.clone(),
            session: entry.session.parse().map_err(io::Error::other)?,
            kept: entry.kept,
        })
    });
    let kept = Kept {
        version: VERSION,
        entries: lines.collect::<io::Result<_>>().map_err(problem)?,
    };
    let json = serde_json::to_vec(&kept).map_err(|error| problem(error.into()))?;
    // Many short notes take more than their text. What could not be read again is not written.
    if json.len() > MAX_FILE {
        return Err(Refused::Full.words().to_owned());
    }
    let new = file.with_extension("new");
    match fs::remove_file(&new) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(problem(error)),
        _ => {}
    }
    let mut written = private_file(&new).map_err(problem)?;
    written.write_all(&json).map_err(problem)?;
    written.sync_all().map_err(problem)?;
    drop(written);
    fs::rename(new, file).map_err(problem)
}

fn view(entries: Vec<Entry>) -> Result<Memory, String> {
    let room = memory::room(&entries);
    let notes = entries.into_iter().map(|entry| {
        let session = entry.session.parse();
        Ok(Note {
            text: Text::new(&entry.text),
            session: session.map_err(|_| "세션 ID가 아닙니다".to_owned())?,
            kept: entry.kept,
        })
    });
    Ok(Memory {
        entries: notes.collect::<Result<_, String>>()?,
        room,
    })
}

#[cfg(test)]
mod tests {
    use std::thread;

    use super::*;
    use crate::run_dir::locked;

    /// A folder that goes with the test.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!("pc-{name}-{}", std::process::id()));
            drop(fs::remove_dir_all(&folder));
            fs::create_dir(&folder).unwrap();
            Self(folder)
        }

        fn notes(&self, session: u64) -> Notes {
            Notes {
                state_dir: self.0.clone(),
                session: SessionId::new(session),
            }
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            drop(fs::remove_dir_all(&self.0));
        }
    }

    #[test]
    fn cp17_two_sessions_lose_an_entry() {
        let folder = Folder::new("two");
        thread::scope(|scope| {
            for session in [1, 2] {
                let notes = folder.notes(session);
                scope.spawn(move || {
                    for at in 0..40 {
                        let text = format!("{session} {at}");
                        notes.answer(&Remember::Keep(text)).unwrap();
                    }
                });
            }
        });
        let all = folder.notes(3).answer(&Remember::List).unwrap();
        assert_eq!(all.entries.len(), 80);
        let of = |session| SessionId::new(session);
        let rest = folder
            .notes(3)
            .answer(&Remember::ForgetFrom(of(1)))
            .unwrap();
        assert_eq!(rest.entries.len(), 40);
        assert!(rest.entries.iter().all(|note| note.session == of(2)));
    }

    #[test]
    fn cp17_note_waits_without_end_for_another_writer() {
        let folder = Folder::new("held");
        let other = open_directory(&folder.0).unwrap();
        for _ in 0..20 {
            let held = locked(&folder.0).unwrap();
            assert!(alone(&folder.0, Duration::from_millis(1)).is_err());
            drop(held);
            // Whoever has given up does not get it later, when nobody would own it.
            let until = Instant::now() + Duration::from_millis(10);
            while Instant::now() < until {
                other.try_lock_shared().unwrap();
                other.unlock().unwrap();
                thread::yield_now();
            }
        }
        assert!(alone(&folder.0, PATIENCE).is_ok());
    }

    #[test]
    fn cp17_notes_are_written_that_cannot_be_read_again() {
        let folder = Folder::new("large");
        let file = folder.0.join(FILE);
        // Little text, but JSON writes much around each.
        let many = |count: u32| {
            let note = |at: u32| Entry {
                text: at.to_string(),
                session: SessionId::new(1).to_string(),
                kept: 1,
            };
            (0..count).map(note).collect::<Vec<_>>()
        };
        write(&file, &many(1000)).unwrap();
        let before = fs::read(&file).unwrap();
        assert_eq!(
            write(&file, &many(2000)),
            Err(Refused::Full.words().to_owned())
        );
        assert_eq!(fs::read(&file).unwrap(), before);
        assert_eq!(read(&file).unwrap().len(), 1000);
    }

    #[test]
    fn cp17_unreadable_memory_file_is_written_over() {
        let folder = Folder::new("broken");
        let file = folder.0.join(FILE);
        let hidden = "{\"version\":1,\"entries\":[{\"text\":\"a\u{200b}\",\
                      \"session\":\"0000000000000001\",\"kept\":1}]}";
        let later = "{\"version\":2,\"entries\":[]}";
        for broken in ["{", "", hidden, later] {
            fs::write(&file, broken).unwrap();
            for asked in [Remember::List, Remember::Keep("b".into())] {
                assert!(folder.notes(1).answer(&asked).is_err(), "{broken}");
            }
            assert!(prompt(&folder.0).is_err(), "{broken}");
            assert_eq!(fs::read_to_string(&file).unwrap(), broken);
        }
    }
}
