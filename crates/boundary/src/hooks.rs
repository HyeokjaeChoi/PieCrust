//! The user's own hooks: `hooks/hooks.json` in `PieCrust`'s folder, with the scripts beside it
//! (ADR 0018). The extension runs them inside. It gets copies in `ro`, which the sandbox closes for
//! writing, of what the user is shown.
//!
//! Hooks that a repository brings are never read, only named: whoever wrote the repository would
//! run commands, and the agent could change them for the next session.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::{Duration, Instant};

use piecrust_core::{FilePath, Text};
use piecrust_policy::hooks::{self, Hook, When};
use piecrust_protocol::plugins::{self, Manage, Plugin, Plugins, Turned, Whose};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::files::Files;
use crate::mcp::from_home;
use crate::skills::{Part, copy, mine, own_files};
use crate::start::{O_NOFOLLOW, private_file, replace_on_disk, small_text};

/// The user's own folder, below the folder of what stays, and the list in it.
const OWN: &str = "hooks";
const LIST: &str = "hooks.json";
/// What the user has turned off, in the folder of what stays, and the lock that guards it across
/// sessions.
const RECORD: &str = "plugins.json";
const RECORD_LOCK: &str = "plugins.lock";
const LOCK_TRIES: usize = 100;
const LOCK_WAIT: Duration = Duration::from_millis(20);
const MAX_RECORD: u64 = 64 << 10;
/// Below the session directory: the copy, what the extension runs, and what of that is off.
const COPY: &str = "ro/own";
const GIVEN: &str = "ro/hooks.json";
const OFF: &str = "ro/hooks.off";
const DATA: &str = "tmp/plugins/own";
/// Where other tools look for hooks in a workspace. Those that hold other settings as well count
/// only if they name hooks.
const OTHERS: &[(&str, bool)] = &[
    (".claude/settings.json", true),
    (".claude/settings.local.json", true),
    (".codex/hooks.json", false),
    (".cursor/hooks.json", false),
    (".gemini/settings.json", true),
    (".github/hooks", false),
];
const MAX_SETTINGS: u64 = 256 << 10;
const LOOK_TIME: Duration = Duration::from_secs(5);

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    /// The user's own hooks are off.
    #[serde(default)]
    mine_off: bool,
}

/// The hooks of a session, and what the user turns on and off.
#[derive(Debug, Clone)]
pub struct Hooks {
    /// The folder of what stays.
    kept: PathBuf,
    /// The path of the record as the user knows it.
    record: Text,
    session_dir: PathBuf,
    /// As they were when the session began.
    shown: Plugins,
    /// The user had turned them off before it began.
    was_off: bool,
    /// What the user hears at the start, if a damaged record keeps their hooks from running.
    at_start: Option<String>,
    /// What marks a word of the session process to the extension, if hooks run in this session.
    secret: Option<String>,
    /// The user turned them off and that is not saved. It is held as long as an answer is made:
    /// questions come beside each other, and each may write the same files.
    only_now: Arc<Mutex<bool>>,
}

/// Reads them and writes what the extension runs. `kept` is the folder of what stays, `writable`
/// what the sandbox may write: no hook comes from there. `home` is the user's.
pub(crate) fn gather(
    files: &Files,
    kept: &Path,
    writable: &[PathBuf],
    home: &Path,
) -> io::Result<Hooks> {
    let mut hooks = Hooks {
        kept: kept.to_owned(),
        record: from_home(&kept.join(RECORD), home),
        session_dir: files.session_dir.clone(),
        shown: Plugins {
            file: from_home(&kept.join(OWN).join(LIST), home),
            each: Vec::new(),
            of_the_folder: of_the_folder(files),
        },
        was_off: false,
        at_start: None,
        secret: None,
        only_now: Arc::default(),
    };
    let folder = kept.join(OWN);
    // A link that leads nowhere, or a folder that cannot be read, is there and gets a word.
    if nothing(&folder.join(LIST)) && (folder.exists() || nothing(&folder)) {
        return Ok(hooks);
    }
    let mut unused = Vec::new();
    let read = mine(&folder, writable).and_then(|real| {
        own_hook_dir(&real, kept)?;
        own_files(&real, &mut unused)
    });
    let read = read.and_then(|parts| Ok((understood(&parts)?, parts)));
    let mut unused: Vec<Text> = unused.iter().map(|note| Text::new(note)).collect();
    let mut found = Vec::new();
    let mut turned = Turned::Unusable;
    match read {
        Err(why) => unused.push(Text::new(&why)),
        Ok((list, parts)) => {
            unused.extend(list.unused.iter().map(|one| Text::new(&one.to_string())));
            found = list.hooks;
            // A record that cannot be read may say that they are off.
            match record(kept) {
                Ok(record) if !record.mine_off => {
                    turned = Turned::On;
                    if let Some(why) = copy(&files.session_dir.join(COPY).join(OWN), &parts)? {
                        unused.push(Text::new(&why));
                        turned = Turned::Unusable;
                    }
                }
                read => {
                    hooks.was_off = true;
                    turned = Turned::Off;
                    if read.is_err() && !found.is_empty() {
                        let file = hooks.record.as_str();
                        hooks.at_start = Some(format!(
                            "이 세션에서는 훅이 돌지 않습니다: {file}을 읽을 수 없습니다. 까닭은 \
                             '지침과 기억'의 '훅' 탭이나 /플러그인에서 볼 수 있습니다."
                        ));
                    }
                }
            }
        }
    }
    if turned == Turned::On && !found.is_empty() {
        let secret = secret()?;
        let given = json!({
            "secret": secret,
            "hooks": found.iter().zip(0_u32..).map(|(hook, number)| given(files, hook, number)).collect::<Vec<_>>(),
        });
        let mut file = private_file(&files.session_dir.join(GIVEN))?;
        io::Write::write_all(&mut file, given.to_string().as_bytes())?;
        hooks.secret = Some(secret);
    }
    hooks.shown.each.push(Plugin {
        whose: Whose::Mine,
        turned,
        hooks: found
            .iter()
            .zip(0..)
            .map(|(hook, number)| shown(hook, number))
            .collect(),
        unused,
    });
    Ok(hooks)
}

fn nothing(path: &Path) -> bool {
    let there = fs::symlink_metadata(path);
    there.is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
}

/// Ensures the canonicalized hooks folder belongs to the same user as `kept` and cannot be
/// written by group or others (e.g. a symlink pointing into a world-writable folder).
fn own_hook_dir(real: &Path, kept: &Path) -> Result<(), String> {
    let owner = fs::metadata(kept).map_err(|error| error.to_string())?.uid();
    let found = fs::metadata(real).map_err(|error| error.to_string())?;
    if found.uid() != owner {
        return Err("내 훅 폴더가 현재 사용자의 것이 아닙니다".to_owned());
    }
    if found.mode() & 0o022 != 0 {
        return Err("다른 사용자가 쓸 수 있는 훅 폴더는 쓰지 않습니다".to_owned());
    }
    Ok(())
}

fn understood(parts: &[Part]) -> Result<hooks::Hooks, String> {
    let list = parts.iter().find(|part| part.path == LIST);
    let list = list.ok_or_else(|| format!("{LIST}이 일반 파일이 아닙니다"))?;
    let text = std::str::from_utf8(&list.bytes).map_err(|_| hooks::NotHooks.to_string())?;
    hooks::parse(text).map_err(|not| not.to_string())
}

/// As `features/hooks` reads it.
fn given(files: &Files, hook: &Hook, number: u32) -> serde_json::Value {
    json!({
        "number": number,
        "source": "",
        "when": hook.when.name(),
        "matcher": hook.matcher,
        "command": hook.command,
        "args": hook.args,
        "seconds": hook.seconds,
        "blocks": hook.blocks_on_failure,
        "root": files.session_dir.join(COPY),
        "data": files.session_dir.join(DATA),
    })
}

fn shown(hook: &Hook, number: u32) -> plugins::Hook {
    plugins::Hook {
        number,
        when: match hook.when {
            When::SessionStart => plugins::When::SessionStart,
            When::UserPromptSubmit => plugins::When::UserPromptSubmit,
            When::PreToolUse => plugins::When::PreToolUse,
            When::PostToolUse => plugins::When::PostToolUse,
            When::Stop => plugins::When::Stop,
        },
        matcher: hook.matcher.as_deref().map(Text::new),
        command: Text::new(&hook.shown()),
        seconds: hook.seconds,
        blocks_on_failure: hook.blocks_on_failure,
    }
}

/// Nobody who types can guess it. The code inside can read it, and can stop hooks anyway.
fn secret() -> io::Result<String> {
    let mut bytes = [0; 16];
    let random = SystemRandom::new().fill(&mut bytes);
    random.map_err(|_| io::Error::other("no random numbers"))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Without a record the user's own are on. An empty one is damaged: it may be what a lost write
/// left of a record that says off.
fn record(kept: &Path) -> io::Result<Record> {
    match small_text(&kept.join(RECORD), MAX_RECORD) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Record::default()),
        Err(error) => Err(error),
        Ok(text) => Ok(serde_json::from_str(&text)?),
    }
}

/// Names what other tools would run here. It is read like the file panel reads, so a link leads
/// nowhere.
fn of_the_folder(files: &Files) -> Vec<Text> {
    let there =
        |(path, _): &&(&str, bool)| fs::symlink_metadata(files.workspace.join(path)).is_ok();
    let there: Vec<_> = OTHERS.iter().filter(there).collect();
    let until = Instant::now() + LOOK_TIME;
    let names = |path: &str| {
        let Some(path) = FilePath::new(path) else {
            return true;
        };
        // Of one that cannot be read nobody knows, so it is named.
        let read = files.states(&[path], MAX_SETTINGS, until);
        match read.ok().and_then(|mut states| states.pop()) {
            Some(Ok(Some((_, bytes)))) => String::from_utf8_lossy(&bytes).contains("\"hooks\""),
            _ => true,
        }
    };
    let named = there
        .iter()
        .filter(|(path, settings)| !settings || names(path));
    named.map(|(path, _)| Text::new(path)).collect()
}

impl Hooks {
    /// What PieCrust says of them at the start of the session.
    pub fn at_start(&self) -> Option<&str> {
        self.at_start.as_deref()
    }

    /// For the words of the session process to the extension. `None` if no hook runs here.
    pub fn secret(&self) -> Option<&str> {
        self.secret.as_deref()
    }

    /// Does what was asked, and returns how it then is. `Err` is a sentence for the user.
    pub fn answer(&self, asked: &Manage) -> Result<Plugins, String> {
        let only_now = self.only_now.lock();
        let mut only_now = only_now.unwrap_or_else(PoisonError::into_inner);
        let _lock = lock_record(&self.kept).map_err(unsaved)?;
        if let Manage::Turn(whose, on) = asked {
            if *whose != Whose::Mine {
                return Err("그런 플러그인이 없습니다".to_owned());
            }
            if !on {
                // Fail-closed for this session before touching the record or clearing only_now.
                *only_now = true;
                self.tell(true).map_err(unsaved)?;
            }
            // A damaged record is the user's to mend. Written anew it would lose what it says.
            if record(&self.kept).is_ok() {
                match self.save(!on) {
                    Ok(()) => *only_now = false,
                    Err(error) if *on => return Err(unsaved(error)),
                    Err(_) => {}
                }
            }
        }
        let mut shown = self.shown.clone();
        let read = record(&self.kept).map(|record| record.mine_off);
        // Another session may have turned them. What is shown is what goes on here.
        let off = *only_now || *read.as_ref().unwrap_or(&true);
        let told = self.tell(off);
        let off = match (read, told) {
            (Ok(off), Ok(())) => off,
            (Ok(_), Err(error)) => return Err(unsaved(error)),
            (Err(why), told) => {
                let file = self.record.as_str();
                let base = format!(
                    "{file}을 읽을 수 없습니다: {why}. 고칠 때까지 훅과 플러그인을 하나도 쓰지 않습니다"
                );
                return Err(match told {
                    Ok(()) => base,
                    Err(error) => format!("{base} ({})", unsaved(error)),
                });
            }
        };
        for plugin in &mut shown.each {
            if plugin.turned == Turned::Unusable {
                continue;
            }
            if off {
                plugin.turned = Turned::Off;
            } else if *only_now {
                plugin.turned = Turned::OnlyNow;
            } else if self.was_off {
                plugin.turned = Turned::Next;
            }
        }
        Ok(shown)
    }

    /// Tells the extension.
    fn tell(&self, off: bool) -> io::Result<()> {
        if self.secret.is_none() {
            return Ok(());
        }
        let list: &[u8] = if off { b"[\"\"]" } else { b"[]" };
        replace(&self.session_dir.join(OFF), list)
    }

    fn save(&self, off: bool) -> io::Result<()> {
        let record = serde_json::to_vec(&Record { mine_off: off })?;
        replace(&self.kept.join(RECORD), &record)
    }
}

fn unsaved(error: io::Error) -> String {
    format!("저장하지 못했습니다: {error}")
}

/// Guards `plugins.json` check-and-replace across sessions without following symlinks.
fn lock_record(kept: &Path) -> io::Result<File> {
    let lock = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(O_NOFOLLOW)
        .open(kept.join(RECORD_LOCK))?;
    let (_nobody, waits) = mpsc::sync_channel::<()>(0);
    for _ in 0..LOCK_TRIES {
        match lock.try_lock() {
            Ok(()) => return Ok(lock),
            Err(TryLockError::WouldBlock) => drop(waits.recv_timeout(LOCK_WAIT)),
            Err(TryLockError::Error(error)) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::WouldBlock,
        "다른 세션이 플러그인 기록을 바꾸고 있습니다",
    ))
}

/// The whole file at once, synced along with its parent directory.
fn replace(file: &Path, content: &[u8]) -> io::Result<()> {
    replace_on_disk(file, &mut &*content)
}

#[cfg(test)]
mod egm_tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn cp29_symlinked_hooks_dir_writable_by_others_is_refused() {
        let root = std::env::temp_dir().join(format!("pc-hooks-perm-{}", std::process::id()));
        drop(fs::remove_dir_all(&root));
        let kept = root.join("kept");
        let target = root.join("target");
        fs::create_dir_all(&kept).unwrap();
        fs::create_dir_all(&target).unwrap();
        fs::set_permissions(&kept, fs::Permissions::from_mode(0o700)).unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o777)).unwrap();
        fs::write(
            target.join(LIST),
            r#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"true"}]}]}}"#,
        )
        .unwrap();
        let link = kept.join(OWN);
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let real = mine(&link, &[]).unwrap();
        let refused = own_hook_dir(&real, &kept).unwrap_err();
        assert!(refused.contains("다른 사용자가 쓸 수 있는"), "{refused}");
        // Group-writable (0o775) is also refused.
        fs::set_permissions(&target, fs::Permissions::from_mode(0o775)).unwrap();
        assert!(own_hook_dir(&real, &kept).is_err());
        // Owner-only writable (0o755) is accepted.
        fs::set_permissions(&target, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(own_hook_dir(&real, &kept).is_ok());
        drop(fs::remove_dir_all(&root));
    }

    #[test]
    fn cp29_record_lock_rejects_symlink_and_is_private() {
        let root = std::env::temp_dir().join(format!("pc-hooks-lock-{}", std::process::id()));
        drop(fs::remove_dir_all(&root));
        fs::create_dir_all(&root).unwrap();
        let lock = lock_record(&root).unwrap();
        let mode = fs::metadata(root.join(RECORD_LOCK)).unwrap().mode() & 0o777;
        assert_eq!(mode, 0o600);
        // A second handle sees WouldBlock while the lock is held.
        let other = OpenOptions::new()
            .write(true)
            .open(root.join(RECORD_LOCK))
            .unwrap();
        assert!(matches!(other.try_lock(), Err(TryLockError::WouldBlock)));
        drop(other);
        drop(lock);
        // Replacing the lock file with a symlink is refused by O_NOFOLLOW.
        fs::remove_file(root.join(RECORD_LOCK)).unwrap();
        let decoy = root.join("decoy");
        fs::write(&decoy, b"").unwrap();
        std::os::unix::fs::symlink(&decoy, root.join(RECORD_LOCK)).unwrap();
        assert!(lock_record(&root).is_err());
        drop(fs::remove_dir_all(&root));
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Barrier;
    use std::thread;

    use super::*;

    const ON: Manage = Manage::Turn(Whose::Mine, true);
    const OFF_NOW: Manage = Manage::Turn(Whose::Mine, false);

    struct Place(PathBuf, Hooks);

    impl Place {
        fn new(name: &str) -> Self {
            let name = format!("pc-hooks-{name}-{}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            fs::create_dir_all(folder.join("ro")).unwrap();
            let mine = Plugin {
                whose: Whose::Mine,
                turned: Turned::On,
                hooks: Vec::new(),
                unused: Vec::new(),
            };
            let hooks = Hooks {
                kept: folder.clone(),
                record: Text::new(RECORD),
                session_dir: folder.clone(),
                shown: Plugins {
                    each: vec![mine],
                    ..Plugins::default()
                },
                was_off: false,
                at_start: None,
                secret: Some(String::new()),
                only_now: Arc::default(),
            };
            Self(folder, hooks)
        }

        /// What is shown, and whether the extension runs them.
        fn after(&self, asked: &Manage) -> (Result<Turned, String>, bool) {
            let shown = self
                .1
                .answer(asked)
                .map(|shown| match shown.each.as_slice() {
                    [own] => own.turned,
                    each => panic!("{each:?}"),
                });
            let told = fs::read(self.0.join(OFF));
            (shown, told.is_ok_and(|told| told == b"[]"))
        }

        /// Whether they are on or off cannot be saved while there is a folder in the way.
        fn blocked(&self, blocked: bool) {
            let way = self.0.join(RECORD).with_extension("new");
            if blocked {
                fs::create_dir(way).unwrap();
            } else {
                fs::remove_dir(way).unwrap();
            }
        }

        /// Whether the extension can be told cannot be written while there is a folder in the way.
        fn tell_blocked(&self, blocked: bool) {
            let way = self.0.join(OFF).with_extension("new");
            if blocked {
                fs::create_dir(way).unwrap();
            } else {
                fs::remove_dir(way).unwrap();
            }
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            drop(fs::remove_dir_all(&self.0));
        }
    }

    #[test]
    fn cp29_hooks_run_although_turning_them_on_was_not_saved() {
        let place = Place::new("on");
        assert_eq!(place.after(&OFF_NOW), (Ok(Turned::Off), false));
        place.blocked(true);
        let (shown, run) = place.after(&ON);
        assert!(shown.is_err_and(|why| why.starts_with("저장하지 못했습니다")));
        assert!(!run);
        assert_eq!(place.after(&Manage::List), (Ok(Turned::Off), false));
        place.blocked(false);
        assert_eq!(place.after(&ON), (Ok(Turned::On), true));
    }

    #[test]
    fn cp29_hooks_turned_off_run_again_because_that_was_not_saved() {
        let place = Place::new("off");
        assert_eq!(place.after(&ON), (Ok(Turned::On), true));
        place.blocked(true);
        for asked in [&OFF_NOW, &Manage::List, &Manage::List] {
            assert_eq!(place.after(asked), (Ok(Turned::OnlyNow), false));
        }
        // Not on either, as long as that cannot be saved.
        let (shown, run) = place.after(&ON);
        assert!(shown.is_err() && !run);
        assert_eq!(place.after(&Manage::List), (Ok(Turned::OnlyNow), false));
        place.blocked(false);
        assert_eq!(place.after(&OFF_NOW), (Ok(Turned::Off), false));
        assert_eq!(place.after(&ON), (Ok(Turned::On), true));
        assert_eq!(place.after(&Manage::List), (Ok(Turned::On), true));
    }

    #[test]
    fn cp29_look_at_the_hooks_turns_them_on_again() {
        let place = Place::new("look");
        let hooks = &place.1;
        for _ in 0..200 {
            hooks.answer(&ON).unwrap();
            let both = Barrier::new(2);
            let at_once = |asked: Manage| {
                both.wait();
                hooks.answer(&asked)
            };
            let answers = thread::scope(|scope| {
                let look = scope.spawn(|| at_once(Manage::List));
                (at_once(OFF_NOW), look.join().unwrap())
            });
            assert!(answers.0.is_ok() && answers.1.is_ok(), "{answers:?}");
            assert_eq!(fs::read(place.0.join(OFF)).unwrap(), b"[\"\"]");
        }
    }

    #[test]
    fn cp29_tell_failure_does_not_save_off_or_clear_only_now() {
        let place = Place::new("tell_fail");
        assert_eq!(place.after(&ON), (Ok(Turned::On), true));
        place.tell_blocked(true);
        let err = place.1.answer(&OFF_NOW).unwrap_err();
        assert!(err.starts_with("저장하지 못했습니다"), "{err}");
        // Record was not flipped to off behind a failed tell.
        assert!(!record(&place.0).unwrap().mine_off);
        // Once tell works again, only_now is still true (fail-closed for this session).
        place.tell_blocked(false);
        assert_eq!(place.after(&Manage::List), (Ok(Turned::OnlyNow), false));
    }

    #[test]
    fn cp29_damaged_record_error_is_kept_when_tell_fails() {
        let place = Place::new("damaged_tell");
        fs::write(place.0.join(RECORD), b"{broken").unwrap();
        place.tell_blocked(true);
        let err = place.1.answer(&Manage::List).unwrap_err();
        assert!(err.contains("읽을 수 없습니다"), "{err}");
        assert!(err.contains("저장하지 못했습니다"), "{err}");
    }
}
