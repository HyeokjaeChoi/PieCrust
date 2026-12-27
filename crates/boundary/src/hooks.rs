//! The user's own hooks: `hooks/hooks.json` in `PieCrust`'s folder, with the scripts beside it, and
//! those of the plugins that are on (ADR 0018). The extension runs them inside. It gets copies in
//! `ro`, which the sandbox closes for writing, of what the user is shown.
//!
//! Hooks that a repository brings are never read, only named: whoever wrote the repository would
//! run commands, and the agent could change them for the next session.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use piecrust_core::{FilePath, Text};
use piecrust_policy::hooks::{self, Hook, When};
use piecrust_protocol::plugins::{
    self as protocol, Candidate, Manage, Plugin, Plugins, Turned, Whose,
};
use ring::rand::{SecureRandom, SystemRandom};
use serde_json::json;

use crate::files::Files;
use crate::mcp::from_home;
use crate::plugins::{
    self, Brought, COPIES, Content, Entry, Held, RECORD, Record, Taken, alone, record,
};
use crate::skills::{Part, copy, mine, own_files};
use crate::start::{private_file, replace_on_disk};

/// The user's own folder, below the folder of what stays, and the list in it.
const OWN: &str = "hooks";
const LIST: &str = "hooks.json";
/// Their name as a source of hooks. A plugin has one of its own.
const MINE: &str = "";
/// Below the session directory: the copy, what the extension runs, and what of that is off.
const COPY: &str = "ro/own";
const GIVEN: &str = "ro/hooks.json";
const OFF: &str = "ro/hooks.off";
const DATA: &str = "tmp/own-hooks";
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

/// The hooks of a session and its plugins, and what the user turns on and off.
#[derive(Debug, Clone)]
pub struct Hooks {
    /// The folder of what stays.
    kept: PathBuf,
    /// The path of the record as the user knows it.
    record: Text,
    files: Files,
    /// What the sandbox may write: nothing that runs comes from there.
    writable: Vec<PathBuf>,
    home: PathBuf,
    /// The user's own, as they were when the session began.
    shown: Plugins,
    /// The user had turned those off before it began.
    was_off: bool,
    /// What the user hears at the start, if a damaged record keeps what they have from running.
    at_start: Option<String>,
    /// What marks a word of the session process to the extension, if hooks run in this session.
    secret: Option<String>,
    /// The plugins that this session has, by name.
    given: BTreeMap<String, Given>,
    /// It is held as long as an answer is made: questions come beside each other, and each may
    /// write the same files.
    state: Arc<Mutex<State>>,
}

#[derive(Debug, Clone)]
struct Given {
    from: String,
    hash: String,
    /// Whether it brought more than hooks, which stays until the session ends.
    more: bool,
}

#[derive(Debug, Default)]
struct State {
    /// The sources that the user turned off, as long as that is not saved.
    only_now: BTreeSet<String>,
    /// The plugins that the user removed. None of what they gave to this session comes back.
    removed: BTreeSet<String>,
    /// What was read of a plugin, by its name and hash.
    seen: BTreeMap<(String, String), Plugin>,
    /// The folder that the user looks at.
    held: Option<Held>,
}

/// Reads them and writes what the extension runs. `kept` is the folder of what stays, `writable`
/// what the sandbox may write: no hook comes from there. `home` is the user's. `taken` is what the
/// user has beside hooks, and what comes back second is what the plugins bring beside them.
pub(crate) fn gather(
    files: &Files,
    kept: &Path,
    writable: &[PathBuf],
    home: &Path,
    mut taken: Taken,
) -> io::Result<(Hooks, Vec<Brought>)> {
    let mut hooks = Hooks {
        kept: kept.to_owned(),
        record: from_home(&kept.join(RECORD), home),
        files: files.clone(),
        writable: writable.to_vec(),
        home: home.to_owned(),
        shown: Plugins {
            file: from_home(&kept.join(OWN).join(LIST), home),
            each: Vec::new(),
            of_the_folder: of_the_folder(files),
        },
        was_off: false,
        at_start: None,
        secret: None,
        given: BTreeMap::new(),
        state: Arc::default(),
    };
    // Nobody changes a copy while it is read. Without plugins there is nothing to wait for.
    let _alone = match record(kept) {
        Ok(record) if !record.plugins.is_empty() => Some(alone(kept)?),
        _ => None,
    };
    let record = record(kept);
    let mut run = hooks.own(record.as_ref().ok())?;
    let own = hooks.shown.each.iter().any(|own| !own.hooks.is_empty());
    let plugins = fs::read_dir(kept.join(COPIES));
    let plugins = plugins.is_ok_and(|mut copies| copies.next().is_some());
    if record.is_err() && (own || plugins) {
        let file = hooks.record.as_str();
        let what = match (own, plugins) {
            (_, false) => "훅이 돌지 않습니다",
            (true, true) => "훅과 플러그인을 쓰지 않습니다",
            (false, true) => "플러그인을 쓰지 않습니다",
        };
        hooks.at_start = Some(format!(
            "이 세션에서는 {what}: {file}을 읽을 수 없습니다. 까닭은 '지침과 기억'의 '훅' 탭이나 \
             /플러그인에서 볼 수 있습니다."
        ));
    }
    taken.hooks = run.len();
    let brought = hooks.plugins(&record.unwrap_or_default(), &mut run, taken)?;
    if !run.is_empty() {
        let secret = secret()?;
        let given = json!({ "secret": secret, "hooks": run });
        let mut file = private_file(&files.session_dir.join(GIVEN))?;
        io::Write::write_all(&mut file, given.to_string().as_bytes())?;
        hooks.secret = Some(secret);
    }
    Ok((hooks, brought))
}

impl Hooks {
    /// The user's own: what is shown of them, and what the extension runs. Without a record nobody
    /// knows whether they are off.
    fn own(&mut self, record: Option<&Record>) -> io::Result<Vec<serde_json::Value>> {
        let folder = self.kept.join(OWN);
        // A link that leads nowhere, or a folder that cannot be read, is there and gets a word.
        if nothing(&folder.join(LIST)) && (folder.exists() || nothing(&folder)) {
            return Ok(Vec::new());
        }
        let mut unused = Vec::new();
        let read = mine(&folder, &self.writable).and_then(|real| own_files(&real, &mut unused));
        let read = read.and_then(|parts| Ok((understood(&parts)?, parts)));
        let mut own = Plugin::new(Whose::Mine);
        own.turned = Turned::Unusable;
        own.unused = unused.iter().map(|note| Text::new(note)).collect();
        let mut run = Vec::new();
        match read {
            Err(why) => own.unused.push(Text::new(&why)),
            Ok((list, parts)) => {
                let left = list.unused.iter();
                own.unused
                    .extend(left.map(|one| Text::new(&one.to_string())));
                let numbered = || list.hooks.iter().zip(0_u32..);
                own.hooks = numbered()
                    .map(|(hook, number)| shown_hook(hook, Some(number)))
                    .collect();
                if record.is_some_and(|record| !record.mine_off) {
                    let root = self.files.session_dir.join(COPY);
                    let data = self.files.session_dir.join(DATA);
                    if let Some(why) = copy(&root.join(OWN), &parts)? {
                        own.unused.push(Text::new(&why));
                    } else {
                        own.turned = Turned::On;
                        let each = numbered();
                        run.extend(each.map(|(it, number)| given(it, number, "", &root, &data)));
                    }
                } else {
                    self.was_off = true;
                    own.turned = Turned::Off;
                }
            }
        }
        self.shown.each.push(own);
        Ok(run)
    }

    /// Gives the session the plugins that are on, and adds their hooks to `run`.
    fn plugins(
        &mut self,
        record: &Record,
        run: &mut Vec<serde_json::Value>,
        mut taken: Taken,
    ) -> io::Result<Vec<Brought>> {
        let mut all = Vec::new();
        for (name, entry) in &record.plugins {
            let mut shown = self.read(name, entry);
            if let Ok((content, plugin)) = &mut shown
                && entry.on
            {
                let hooks = &content.plugin.hooks;
                let mut unused = Vec::new();
                let gave = plugins::give(content, &self.files, &mut taken, &mut unused)?;
                plugin
                    .unused
                    .extend(unused.iter().map(|why| Text::new(why)));
                match gave {
                    Err(why) => {
                        plugin.unused.push(Text::new(&why));
                        plugin.turned = Turned::Unusable;
                    }
                    Ok(brought) => {
                        let (root, data) = plugins::places(&self.files.session_dir, name);
                        let first = self.next_number(run);
                        let numbered = || hooks.iter().zip(first..);
                        plugin.hooks = numbered()
                            .map(|(hook, number)| shown_hook(hook, Some(number)))
                            .collect();
                        let each = numbered();
                        run.extend(each.map(|(it, number)| given(it, number, name, &root, &data)));
                        let gave = Given {
                            from: entry.from.clone(),
                            hash: entry.hash.clone(),
                            more: !brought.skills.is_empty()
                                || !brought.commands.is_empty()
                                || !brought.servers.is_empty(),
                        };
                        self.given.insert(name.clone(), gave);
                        all.push(brought);
                    }
                }
            }
            let plugin = shown.map_or_else(|plugin| plugin, |(_, plugin)| plugin);
            let key = (name.clone(), entry.hash.clone());
            self.state().seen.insert(key, plugin);
        }
        Ok(all)
    }

    /// The user's own hooks have their numbers also while they are off.
    fn next_number(&self, run: &[serde_json::Value]) -> u32 {
        let own = self.shown.each.iter().flat_map(|own| &own.hooks);
        let own = own.filter_map(|hook| hook.number).max();
        let run = run.iter().filter_map(|hook| hook["number"].as_u64()).max();
        let run = run.and_then(|number| u32::try_from(number).ok());
        own.max(run).map_or(0, |last| last + 1)
    }

    /// An installed plugin, or what is shown in its place if it cannot be used.
    fn read(&self, name: &str, entry: &Entry) -> Result<(Content, Plugin), Plugin> {
        match plugins::installed(&self.kept, name, entry, &self.writable) {
            Ok(content) => {
                let shown = content.shown(&entry.from, Turned::Off);
                Ok((content, shown))
            }
            Err(why) => Err(Plugin {
                turned: Turned::Unusable,
                from: Some(Text::new(&entry.from)),
                unused: vec![Text::new(&why)],
                ..Plugin::new(Whose::Plugin(Text::new(name)))
            }),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn nothing(path: &Path) -> bool {
    let there = fs::symlink_metadata(path);
    there.is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
}

fn understood(parts: &[Part]) -> Result<hooks::Hooks, String> {
    let list = parts.iter().find(|part| part.path == LIST);
    let list = list.ok_or_else(|| format!("{LIST}이 일반 파일이 아닙니다"))?;
    let text = std::str::from_utf8(&list.bytes).map_err(|_| hooks::NotHooks.to_string())?;
    hooks::parse(text).map_err(|not| not.to_string())
}

/// As `features/hooks` reads it. `source` is the name of the plugin, or empty for the user's own.
fn given(hook: &Hook, number: u32, source: &str, root: &Path, data: &Path) -> serde_json::Value {
    json!({
        "number": number,
        "source": source,
        "when": hook.when.name(),
        "matcher": hook.matcher,
        "command": hook.command,
        "args": hook.args,
        "seconds": hook.seconds,
        "blocks": hook.blocks_on_failure,
        "root": root,
        "data": data,
    })
}

pub(crate) fn shown_hook(hook: &Hook, number: Option<u32>) -> protocol::Hook {
    protocol::Hook {
        number,
        when: match hook.when {
            When::SessionStart => protocol::When::SessionStart,
            When::UserPromptSubmit => protocol::When::UserPromptSubmit,
            When::PreToolUse => protocol::When::PreToolUse,
            When::PostToolUse => protocol::When::PostToolUse,
            When::Stop => protocol::When::Stop,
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
        let mut state = self.state();
        let done = self.manage(asked, &mut state);
        let read = record(&self.kept);
        // Another session may have turned them. What is shown is what goes on here.
        let off = self.off(read.as_ref().ok(), &state);
        self.tell(&off).map_err(unsaved)?;
        let record = read.map_err(|why| self.damaged(&why))?;
        done?;
        let mut shown = self.shown.clone();
        for own in &mut shown.each {
            if own.turned == Turned::Unusable {
                continue;
            }
            if record.mine_off {
                own.turned = Turned::Off;
            } else if state.only_now.contains(MINE) {
                own.turned = Turned::OnlyNow;
            } else if self.was_off {
                own.turned = Turned::Next;
            }
        }
        for (name, entry) in &record.plugins {
            shown.each.push(self.plugin(name, entry, &mut state));
        }
        Ok(shown)
    }

    /// `Err` is a sentence for the user. What was to be off is off all the same.
    fn manage(&self, asked: &Manage, state: &mut State) -> Result<(), String> {
        // A damaged record is the user's to mend, and the answer says so.
        let readable = record(&self.kept);
        match asked {
            Manage::List => {}
            Manage::Turn(whose, on) => {
                let name = match whose {
                    Whose::Mine => MINE,
                    Whose::Plugin(name) => name.as_str(),
                };
                let known = |record: &Record| name == MINE || record.plugins.contains_key(name);
                if readable.as_ref().is_ok_and(|record| !known(record)) {
                    return Err("그런 플러그인이 없습니다".to_owned());
                }
                // Off counts at once and whatever becomes of the record, on only once it is saved.
                if !on {
                    state.only_now.insert(name.to_owned());
                }
                let turned = plugins::change(&self.kept, |record| {
                    if name == MINE {
                        record.mine_off = !on;
                    } else if let Some(entry) = record.plugins.get_mut(name) {
                        entry.on = *on;
                    }
                    Ok(())
                });
                match turned {
                    Ok(()) => drop(state.only_now.remove(name)),
                    Err(error) if *on => return Err(unsaved(error)),
                    Err(_) => {}
                }
            }
            Manage::Install { from, hash } => {
                if let Some(held) = state.held.take_if(|held| held.is(from, hash)) {
                    let name = held.content.plugin.name.as_str().to_owned();
                    if let Err(error) = held.install(&self.kept) {
                        state.held = Some(held);
                        return Err(unsaved(error));
                    }
                    state.only_now.remove(&name);
                } else {
                    // The same question came twice.
                    let there =
                        |entry: &Entry| entry.from == from.as_str() && entry.hash == hash.as_str();
                    if !readable.is_ok_and(|record| record.plugins.values().any(there)) {
                        return Err(plugins::read_again());
                    }
                }
            }
            Manage::Remove(name) => {
                state.removed.insert(name.as_str().to_owned());
                plugins::remove(&self.kept, name.as_str()).map_err(unsaved)?;
            }
        }
        Ok(())
    }

    /// What a folder would bring. It reads for some seconds, and nothing waits for that.
    pub fn folder(&self, path: &str) -> Result<Candidate, String> {
        let held = plugins::read(&self.files, path, &self.writable, &self.home)?;
        let record = record(&self.kept).map_err(|why| self.damaged(&why))?;
        let name = held.content.plugin.name.as_str();
        let entry = record.plugins.get(name);
        let old = entry
            .and_then(|entry| plugins::installed(&self.kept, name, entry, &self.writable).ok());
        let shown = held.shown(entry, old.as_ref())?;
        self.state().held = Some(held);
        Ok(shown)
    }

    /// All of a file of what [`Self::folder`] read last.
    pub fn file(&self, hash: &Text, path: &Text) -> Result<Text, String> {
        let state = self.state();
        let held = state.held.as_ref().ok_or_else(plugins::read_again)?;
        held.file(hash, path)
    }

    fn damaged(&self, why: &io::Error) -> String {
        let file = self.record.as_str();
        format!(
            "{file}을 읽을 수 없습니다: {why}. 고칠 때까지 훅과 플러그인을 하나도 쓰지 않습니다"
        )
    }

    /// What this session has of a plugin that the record means.
    fn given(&self, name: &str, entry: &Entry, state: &State) -> Option<&Given> {
        let given = self.given.get(name)?;
        // One of the same name from elsewhere is another one.
        (given.from == entry.from && !state.removed.contains(name)).then_some(given)
    }

    fn plugin(&self, name: &str, entry: &Entry, state: &mut State) -> Plugin {
        let key = (name.to_owned(), entry.hash.clone());
        let mut plugin = state.seen.get(&key).cloned().unwrap_or_else(|| {
            let read = self.read(name, entry);
            read.map_or_else(|plugin| plugin, |(_, plugin)| plugin)
        });
        state.seen.insert(key, plugin.clone());
        if plugin.turned == Turned::Unusable {
            return plugin;
        }
        let given = self.given(name, entry, state);
        let same = given.is_some_and(|given| given.hash == entry.hash);
        if !same {
            plugin.hooks.iter_mut().for_each(|hook| hook.number = None);
        }
        plugin.turned = match (entry.on, given) {
            (false, Some(given)) if given.more => Turned::Leaving,
            (false, _) => Turned::Off,
            (true, _) if state.only_now.contains(name) => Turned::OnlyNow,
            (true, None) => Turned::Next,
            (true, Some(_)) if same => Turned::On,
            (true, Some(_)) => Turned::Renewed,
        };
        plugin
    }

    /// The sources whose hooks do not run now.
    fn off(&self, record: Option<&Record>, state: &State) -> Vec<&str> {
        let mine = record.is_none_or(|record| record.mine_off) || state.only_now.contains(MINE);
        let plugins = self.given.keys().filter(|name| {
            let entry = record.and_then(|record| record.plugins.get(*name));
            let on = entry.is_some_and(|it| it.on && self.given(name, it, state).is_some());
            !on || state.only_now.contains(*name)
        });
        let mine = mine.then_some(MINE);
        mine.into_iter()
            .chain(plugins.map(String::as_str))
            .collect()
    }

    /// Tells the extension.
    fn tell(&self, off: &[&str]) -> io::Result<()> {
        if self.secret.is_none() {
            return Ok(());
        }
        let list = serde_json::to_vec(off)?;
        replace_on_disk(&self.files.session_dir.join(OFF), &mut list.as_slice())
    }
}

fn unsaved(error: io::Error) -> String {
    format!("저장하지 못했습니다: {error}")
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
}
