//! The plugins that the user installed (ADR 0018). Installing one is copying a folder: it is read
//! into memory, the user is shown what was read, and exactly that is written into `PieCrust`'s
//! folder, where no sandbox writes. Nothing of it runs before a session has its own copy inside.
//!
//! The record binds a plugin to the hash of what was shown. A copy that is another one by now is
//! not used, and nobody is asked to say yes to it again without reading it.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use piecrust_core::{FilePath, Text};
use piecrust_policy::display::quoted;
use piecrust_policy::hooks::MAX_HOOKS;
use piecrust_policy::mcp::MAX_SERVERS;
use piecrust_policy::plugin::{self, Name, Paths, Plugin, filled};
use piecrust_protocol::plugins::{
    self as shown, Candidate, File, Server, Shown, Turned, Update, Whose, Words,
};
use serde::{Deserialize, Serialize};

use crate::files::Files;
use crate::hooks::shown_hook;
use crate::mcp::OfPlugin;
use crate::run_dir::locked;
use crate::skills::{
    Limits, MOST_COMMANDS, MOST_SKILLS, Names, Part, copy, drawn, files_within, hash,
    listed_within, mine, plain,
};
use crate::start::{own_directory, replace_on_disk, small_text};

/// What the user has turned on and off, in the folder of what stays, and the copies.
pub(crate) const RECORD: &str = "plugins.json";
pub(crate) const COPIES: &str = "plugins";
const MAX_RECORD: u64 = 64 << 10;
const MOST_PLUGINS: usize = 32;
/// Bytes of all that are on together.
const MOST_ON: usize = 32 << 20;
const ONE: Limits = Limits {
    files: 1024,
    depth: 16,
    bytes: 16 << 20,
    hidden: true,
};
/// Bytes of what the user reads before a yes. Nobody reads more, and a UI draws all of it.
const MOST_SHOWN: usize = 1 << 20;
/// Bytes of one other file that can be looked into.
const MOST_OPENED: usize = 1 << 20;
const READ_TIME: Duration = Duration::from_secs(20);

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Record {
    /// The user's own hooks are off.
    #[serde(default)]
    pub(crate) mine_off: bool,
    /// By name.
    #[serde(default)]
    pub(crate) plugins: BTreeMap<String, Entry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Entry {
    /// The folder that it was copied from.
    pub(crate) from: String,
    /// Of what the user has read.
    pub(crate) hash: String,
    pub(crate) on: bool,
}

/// Without a record the user's own hooks are on and there is no plugin. An empty one is damaged: it
/// may be what a lost write left of a record that says off.
pub(crate) fn record(kept: &Path) -> io::Result<Record> {
    match small_text(&kept.join(RECORD), MAX_RECORD) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Record::default()),
        Err(error) => Err(error),
        Ok(text) => Ok(serde_json::from_str(&text)?),
    }
}

/// Changes the record, and nobody else does so meanwhile. A damaged one stays as it is: written
/// anew it would lose what it says.
pub(crate) fn change(
    kept: &Path,
    change: impl FnOnce(&mut Record) -> io::Result<()>,
) -> io::Result<()> {
    let _alone = alone(kept)?;
    change_locked(kept, change)
}

/// Changes the record while the caller holds [`alone`].
fn change_locked(
    kept: &Path,
    change: impl FnOnce(&mut Record) -> io::Result<()>,
) -> io::Result<()> {
    let mut record = record(kept)?;
    change(&mut record)?;
    let text = serde_json::to_vec(&record)?;
    replace_on_disk(&kept.join(RECORD), &mut text.as_slice())
}

/// Other sessions read and change the same.
pub(crate) fn alone(kept: &Path) -> io::Result<fs::File> {
    let copies = kept.join(COPIES);
    own_directory(&copies).map_err(|refusal| io::Error::other(refusal.to_string()))?;
    locked(&copies)
}

/// All of a plugin, as it was read.
#[derive(Debug, Clone)]
pub(crate) struct Content {
    /// Sorted by path.
    pub(crate) parts: Vec<Part>,
    pub(crate) hash: String,
    pub(crate) plugin: Plugin,
}

impl Content {
    /// `notes` says what of the folder is not among the parts.
    fn new(mut parts: Vec<Part>, folder: &str, notes: Vec<String>) -> Result<Self, String> {
        parts.sort_unstable_by(|a, b| a.path.cmp(&b.path));
        let files = parts.iter().map(|part| (&*part.path, &*part.bytes));
        let mut plugin =
            plugin::read(&files.collect(), folder).map_err(|refusal| refusal.to_string())?;
        plugin.unused.extend(notes);
        Ok(Self {
            hash: hash(&parts),
            parts,
            plugin,
        })
    }

    pub(crate) fn bytes(&self) -> usize {
        self.parts.iter().map(|part| part.bytes.len()).sum()
    }

    /// For the panel. The hooks have no number yet.
    pub(crate) fn shown(&self, from: &str, turned: Turned) -> shown::Plugin {
        let Plugin {
            name,
            version,
            skills,
            commands,
            hooks,
            servers,
            unused,
        } = &self.plugin;
        shown::Plugin {
            whose: Whose::Plugin(Text::new(name.as_str())),
            turned,
            version: version.as_deref().map(Text::new),
            from: Some(Text::new(from)),
            hooks: hooks.iter().map(|hook| shown_hook(hook, None)).collect(),
            servers: servers
                .iter()
                .map(|server| Server {
                    name: Text::new(server.name.as_str()),
                    command: Text::new(&server.shown()),
                })
                .collect(),
            skills: skills.iter().map(|skill| Text::new(&skill.name)).collect(),
            commands: commands.iter().map(|it| Text::new(&it.name)).collect(),
            unused: unused.iter().map(|why| Text::new(why)).collect(),
        }
    }

    /// The paths of what the model may get as a whole.
    pub(crate) fn words(&self) -> impl Iterator<Item = String> {
        let skills = self.plugin.skills.iter().map(plugin::Skill::head);
        let commands = self.plugin.commands.iter().map(|it| it.path.clone());
        skills.chain(commands)
    }

    fn part(&self, path: &str) -> Option<&Part> {
        self.parts.iter().find(|part| part.path == path)
    }
}

/// Reads the copy that the record means. `Err` is a sentence for the user.
pub(crate) fn installed(
    kept: &Path,
    name: &str,
    entry: &Entry,
    writable: &[PathBuf],
) -> Result<Content, String> {
    // Whoever changes a record by hand gives no path.
    let name = Name::parse(name).ok_or("이름이 플러그인의 이름이 아닙니다")?;
    let hashed = !entry.hash.is_empty() && entry.hash.bytes().all(|it| it.is_ascii_hexdigit());
    if !hashed {
        return Err("기록에 해시가 없습니다".to_owned());
    }
    let folder = kept.join(COPIES).join(name.as_str()).join(&entry.hash);
    let real = mine(&folder, writable)?;
    let mut notes = Vec::new();
    let content = Content::new(files_within(&real, ONE, &mut notes)?, name.as_str(), notes)?;
    if content.hash != entry.hash || content.plugin.name != name {
        return Err("확인한 뒤에 바뀌어 꺼졌습니다. 지우고 다시 설치하세요".to_owned());
    }
    Ok(content)
}

/// What a folder brings, until the user says yes or looks at another one.
#[derive(Debug, Clone)]
pub(crate) struct Held {
    /// As the user is shown it, and as the record keeps it.
    from: String,
    pub(crate) content: Content,
}

/// What a plugin that is on brings to a session beside its hooks.
#[derive(Debug)]
pub(crate) struct Brought {
    /// Its copy inside, which nobody there can change.
    pub(crate) root: PathBuf,
    pub(crate) skills: Vec<plugin::Skill>,
    pub(crate) commands: Vec<plugin::Command>,
    pub(crate) servers: Vec<OfPlugin>,
}

/// What of a session is taken: by the user's own, and by the plugins before this one.
#[derive(Debug, Clone, Default)]
pub(crate) struct Taken {
    pub(crate) bytes: usize,
    pub(crate) hooks: usize,
    pub(crate) names: Names,
    /// Of MCP servers.
    pub(crate) servers: Vec<String>,
}

impl Taken {
    /// Whether all of a plugin has a place beside this. Part of one would be another one.
    fn with(&mut self, content: &Content) -> Result<(), String> {
        let Plugin {
            hooks,
            skills,
            commands,
            servers,
            ..
        } = &content.plugin;
        self.bytes += content.bytes();
        self.hooks += hooks.len();
        let most = [
            (
                "크기 1 MiB짜리",
                self.bytes.div_ceil(1 << 20),
                MOST_ON >> 20,
            ),
            ("훅", self.hooks, MAX_HOOKS),
            ("스킬", self.names.skills.len() + skills.len(), MOST_SKILLS),
            (
                "명령",
                self.names.commands.len() + commands.len(),
                MOST_COMMANDS,
            ),
            ("MCP 서버", self.servers.len() + servers.len(), MAX_SERVERS),
        ];
        let over = most.iter().find(|(_, all, most)| all > most);
        over.map_or(Ok(()), |(what, all, most)| {
            Err(format!(
                "다른 것과 함께 {what} {all}개라 한도 {most}개를 넘어 쓰지 않습니다. 다른 것을 끄고 \
                 세션을 새로 여세요"
            ))
        })
    }
}

/// Keeps what has a name that nobody has yet, and says of the rest that it is not used.
fn left<T>(
    all: &[T],
    name: impl Fn(&T) -> &str,
    what: &str,
    taken: &mut Vec<String>,
    unused: &mut Vec<String>,
) -> Vec<T>
where
    T: Clone,
{
    let mut kept = Vec::new();
    for one in all {
        let name = name(one);
        if taken.iter().any(|it| it == name) {
            let name = quoted(name);
            unused.push(format!(
                "{what} {name}: 같은 이름이 먼저 있어 그것을 씁니다"
            ));
        } else {
            taken.push(name.to_owned());
            kept.push(one.clone());
        }
    }
    kept
}

/// Puts a copy into the session, with the paths in what the model reads. `unused` gets what is left
/// out, one sentence each. `Err` within is one too, and then nothing of the plugin is there.
pub(crate) fn give(
    content: &Content,
    files: &Files,
    taken: &mut Taken,
    unused: &mut Vec<String>,
) -> io::Result<Result<Brought, String>> {
    let mut with = taken.clone();
    if let Err(why) = with.with(content) {
        return Ok(Err(why));
    }
    let Plugin {
        name,
        skills,
        commands,
        servers,
        ..
    } = &content.plugin;
    let (root, data) = places(&files.session_dir, name.as_str());
    let text = |path: &Path| {
        let text = path.to_str().map(str::to_owned);
        text.ok_or_else(|| io::Error::other(format!("{} is not UTF-8", path.display())))
    };
    let (in_root, in_data, project) = (text(&root)?, text(&data)?, text(&files.workspace)?);
    let paths = Paths {
        root: &in_root,
        data: &in_data,
        project: &project,
    };
    let words: Vec<String> = content.words().collect();
    let mut parts = content.parts.clone();
    for part in parts.iter_mut().filter(|part| words.contains(&part.path)) {
        // It is a text, or it would be none of these.
        if let Ok(words) = std::str::from_utf8(&part.bytes) {
            part.bytes = filled(words, paths).into_bytes();
        }
    }
    if let Some(why) = copy(&root, &parts)? {
        return Ok(Err(why));
    }
    // Nothing runs inside yet, so nobody puts a link in the way.
    fs::create_dir_all(&data)?;
    let Names {
        skills: of_skills,
        commands: of_commands,
    } = &mut with.names;
    let skills = left(skills, |it| &it.name, "스킬", of_skills, unused);
    let commands = left(commands, |it| &it.name, "명령", of_commands, unused);
    let of_servers = &mut with.servers;
    let servers = left(
        servers,
        |it| it.name.as_str(),
        "MCP 서버",
        of_servers,
        unused,
    );
    let servers = servers.into_iter().map(|server| {
        let parts = server.command.iter();
        OfPlugin {
            by: name.as_str().to_owned(),
            command: parts.map(|part| filled(part, paths)).collect(),
            name: server.name,
        }
    });
    *taken = with;
    Ok(Ok(Brought {
        root,
        skills,
        commands,
        servers: servers.collect(),
    }))
}

/// Where a plugin lies inside, and what it may write. The second goes with the session.
pub(crate) fn places(session_dir: &Path, name: &str) -> (PathBuf, PathBuf) {
    (
        session_dir.join("ro/plugins").join(name),
        session_dir.join("tmp/plugins").join(name),
    )
}

/// Reads a folder. A place in the workspace is read by the confined reader, since code inside may
/// change it meanwhile; from anywhere else that the sandbox writes nothing is taken.
pub(crate) fn read(
    files: &Files,
    path: &str,
    writable: &[PathBuf],
    home: &Path,
) -> Result<Held, String> {
    let place = match path.strip_prefix("~/") {
        Some(below) => home.join(below),
        None => PathBuf::from(path),
    };
    if !place.is_absolute() {
        return Err("절대 경로나 '~/'로 시작하는 경로를 적으세요".to_owned());
    }
    let real = fs::canonicalize(&place).map_err(|error| format!("읽지 못했습니다: {error}"))?;
    if !real.is_dir() {
        return Err("폴더가 아닙니다".to_owned());
    }
    let from = real.to_str().ok_or("경로가 글이 아닙니다")?;
    plain(from).map_err(|_| "경로에 그대로 보일 수 없는 글자가 있습니다".to_owned())?;
    let mut notes = Vec::new();
    let workspace = fs::canonicalize(&files.workspace).map_err(|error| error.to_string())?;
    let parts = match real.strip_prefix(&workspace) {
        Ok(below) => {
            let below = below.to_str().and_then(FilePath::new);
            let below = below.ok_or("경로가 너무 깁니다")?;
            let until = Instant::now() + READ_TIME;
            listed_within(files, below, ONE, &mut notes, until)?
        }
        Err(_) => files_within(&mine(&real, writable)?, ONE, &mut notes)?,
    };
    let folder = real.file_name().and_then(|name| name.to_str());
    Ok(Held {
        from: from.to_owned(),
        content: Content::new(parts, folder.unwrap_or_default(), notes)?,
    })
}

impl Held {
    /// For the user, with what is installed under the name, if that was copied from here.
    pub(crate) fn shown(
        &self,
        entry: Option<&Entry>,
        old: Option<&Content>,
    ) -> Result<Candidate, String> {
        let name = &self.content.plugin.name;
        if let Some(entry) = entry
            && entry.from != self.from
        {
            return Err(taken(name, &entry.from));
        }
        let content = &self.content;
        if old.is_some_and(|old| old.hash == content.hash) {
            return Err("설치한 것과 같습니다. 달라진 것이 없습니다".to_owned());
        }
        let mut plugin = content.shown(&self.from, Turned::Off);
        let words: Vec<String> = content.words().collect();
        let before = |path: &str| old.and_then(|old| old.part(path));
        let same = |part: &&Part| before(&part.path) == Some(part);
        // Only what the model got before is known to the user: the same file may have been none of
        // its words until now.
        let known: Vec<String> = old.into_iter().flat_map(Content::words).collect();
        let is_text = |part: &Part| drawn(part).1 == 0;
        let read = |part: &Part| {
            let old = before(&part.path).filter(|_| known.contains(&part.path))?;
            (is_text(old) && is_text(part)).then_some(old)
        };

        let (of_model, others): (Vec<&Part>, Vec<&Part>) = content
            .parts
            .iter()
            .partition(|part| words.contains(&part.path));
        let candidate = Candidate {
            hash: Text::new(&content.hash),
            words: of_model
                .into_iter()
                .filter_map(|part| {
                    let text = match read(part) {
                        None => Shown::Whole(drawn(part).0),
                        Some(old) if old == part => return None,
                        Some(old) => Shown::Changed(lines_between(old, part)),
                    };
                    let path = Text::new(&part.path);
                    Some(Words { path, text })
                })
                .collect(),
            files: others
                .into_iter()
                .filter(|part| !same(part))
                .map(|part| File {
                    path: Text::new(&part.path),
                    runs: part.runs,
                    size: part.bytes.len() as u64,
                    changed: before(&part.path).map(|old| lines_between(old, part)),
                })
                .collect(),
            update: old.map(|old| {
                let was = old.shown(&self.from, Turned::Off);
                let gone = gone(&was, &plugin, old, content);
                plugin.hooks.retain(|hook| !was.hooks.contains(hook));
                plugin.servers.retain(|it| !was.servers.contains(it));
                Update {
                    gone,
                    same: u32::try_from(content.parts.iter().filter(same).count())
                        .unwrap_or(u32::MAX),
                }
            }),
            plugin,
        };
        // All of it, as a UI gets it: each of the lists comes from the plugin.
        let size = serde_json::to_vec(&candidate).map_err(|error| error.to_string())?;
        if size.len() > MOST_SHOWN {
            return Err("읽을 글이 1 MiB보다 많아 다 보일 수 없으므로 켤 수 없습니다".to_owned());
        }
        Ok(candidate)
    }

    /// All of one file.
    pub(crate) fn file(&self, hash: &Text, path: &Text) -> Result<Text, String> {
        if self.content.hash != hash.as_str() {
            return Err(read_again());
        }
        let part = self
            .content
            .part(path.as_str())
            .ok_or("그런 파일이 없습니다")?;
        if part.bytes.len() > MOST_OPENED {
            return Err("1 MiB보다 커서 보이지 않습니다".to_owned());
        }
        Ok(drawn(part).0)
    }

    pub(crate) fn is(&self, from: &Text, hash: &Text) -> bool {
        self.from == from.as_str() && self.content.hash == hash.as_str()
    }

    /// Writes the copy and then the record, so that the record never means what is not there.
    pub(crate) fn install(&self, kept: &Path) -> io::Result<()> {
        let Self { from, content } = self;
        let name = &content.plugin.name;
        let copies = kept.join(COPIES).join(name.as_str());
        let _alone = alone(kept)?;
        change_locked(kept, |record| {
            let there = record.plugins.get(name.as_str());
            match there {
                Some(there) if there.from != *from => {
                    return Err(io::Error::other(taken(name, &there.from)));
                }
                None if record.plugins.len() == MOST_PLUGINS => {
                    let why = format!("플러그인은 {MOST_PLUGINS}개까지 설치합니다");
                    return Err(io::Error::other(why));
                }
                _ => {}
            }
            let to = copies.join(&content.hash);
            // What an interrupted copy left.
            gone_for_good(&to)?;
            if let Some(why) = copy(&to, &content.parts)? {
                return Err(io::Error::other(why));
            }
            let entry = Entry {
                from: from.clone(),
                hash: content.hash.clone(),
                on: true,
            };
            record.plugins.insert(name.as_str().to_owned(), entry);
            Ok(())
        })?;
        // Sessions have copies of their own. One that stays takes only room.
        for old in fs::read_dir(&copies)?.filter_map(Result::ok) {
            if old.file_name() != *content.hash {
                drop(fs::remove_dir_all(old.path()));
            }
        }
        Ok(())
    }
}

/// Forgets it, and deletes the copy.
pub(crate) fn remove(kept: &Path, name: &str) -> io::Result<()> {
    let _alone = alone(kept)?;
    change_locked(kept, |record| {
        record.plugins.remove(name);
        Ok(())
    })?;
    // Whoever changes a record by hand gives no path.
    let folder = Name::parse(name).map(|name| kept.join(COPIES).join(name.as_str()));
    folder.map_or(Ok(()), |folder| gone_for_good(&folder))
}

fn gone_for_good(folder: &Path) -> io::Result<()> {
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

pub(crate) fn read_again() -> String {
    "보인 것이 더는 없습니다. 폴더를 다시 읽으세요".to_owned()
}

fn taken(name: &Name, from: &str) -> String {
    format!("{from}에서 온 플러그인 {name}이 이미 있습니다. 먼저 그것을 지우세요")
}

/// What the old one had and the new one has not.
fn gone(was: &shown::Plugin, is: &shown::Plugin, old: &Content, new: &Content) -> Vec<Text> {
    let hooks = was.hooks.iter().filter(|hook| !is.hooks.contains(hook));
    let hooks = hooks.map(|hook| format!("훅 {} {}", hook.title(), quoted(hook.command.as_str())));
    let servers = was.servers.iter().filter(|it| !is.servers.contains(it));
    let servers =
        servers.map(|it| format!("MCP 서버 {} {}", it.name.as_str(), it.command.as_str()));
    let files = old.parts.iter().filter(|old| new.part(&old.path).is_none());
    let files = files.map(|part| format!("파일 {}", quoted(&part.path)));
    let gone = hooks.chain(servers).chain(files);
    gone.map(|line| Text::new(&line)).collect()
}

/// The lines between what both have at the beginning and at the end.
fn lines_between(old: &Part, new: &Part) -> Text {
    let ((was, strange), (is, also)) = (drawn(old), drawn(new));
    let mut said = String::new();
    if old.runs != new.runs {
        let now = if new.runs { "이제" } else { "더는" };
        said.push_str(&format!("({now} 실행 파일)\n"));
    }
    if strange + also > 0 {
        said.push_str("(글이 아닌 파일이라 달라진 곳을 보이지 않습니다)");
        return Text::new(&said);
    }
    let (was, is): (Vec<&str>, Vec<&str>) = (
        was.as_str().split('\n').collect(),
        is.as_str().split('\n').collect(),
    );
    let same = |(a, b): &(&&str, &&str)| a == b;
    let head = was.iter().zip(&is).take_while(same).count();
    let (was, is) = (was.get(head..), is.get(head..));
    let (was, is) = (was.unwrap_or_default(), is.unwrap_or_default());
    let tail = was
        .iter()
        .rev()
        .zip(is.iter().rev())
        .take_while(same)
        .count();
    for (sign, lines) in [('-', was), ('+', is)] {
        for line in lines.iter().take(lines.len() - tail) {
            said.push_str(&format!("{sign}{line}\n"));
        }
    }
    Text::new(said.trim_end_matches('\n'))
}

#[cfg(test)]
#[expect(clippy::indexing_slicing, reason = "a test may panic")]
mod tests {
    use super::*;

    fn content(files: &[(&str, &str)]) -> Content {
        let parts = files.iter().map(|(path, text)| Part {
            path: (*path).to_owned(),
            runs: false,
            bytes: text.as_bytes().to_vec(),
        });
        Content::new(parts.collect(), "kit", Vec::new()).expect("a plugin")
    }

    fn held(content: &Content) -> Held {
        Held {
            from: "/src".to_owned(),
            content: content.clone(),
        }
    }

    /// Up to a limit it is used, and beyond nothing of it is.
    #[test]
    fn cp29_plugin_over_a_limit_is_used_in_part() {
        let hooks = r#"{"hooks": {"Stop": [{"hooks": [{"type": "command", "command": "a"}]}]}}"#;
        let one = content(&[
            ("skills/a/SKILL.md", "x"),
            ("commands/a.md", "x"),
            ("hooks/hooks.json", hooks),
            (".mcp.json", r#"{"a": {"command": "a"}}"#),
        ]);
        let some = |count: usize| vec![String::new(); count];
        let taken = |bytes, hooks, skills, commands, servers| Taken {
            bytes,
            hooks,
            names: Names {
                skills: some(skills),
                commands: some(commands),
            },
            servers: some(servers),
        };
        let bytes = MOST_ON - one.bytes();
        let mut full = taken(bytes, 63, 31, 63, 15);
        assert_eq!(full.with(&one), Ok(()));
        for (mut over, what) in [
            (taken(bytes + 1, 0, 0, 0, 0), "33개라 한도 32개"),
            (taken(0, 64, 0, 0, 0), "훅 65개라 한도 64개"),
            (taken(0, 0, 32, 0, 0), "스킬 33개라 한도 32개"),
            (taken(0, 0, 0, 64, 0), "명령 65개라 한도 64개"),
            (taken(0, 0, 0, 0, 16), "MCP 서버 17개라 한도 16개"),
        ] {
            let why = over.with(&one).expect_err("over a limit");
            assert!(why.contains(what), "{why}");
        }
    }

    /// Whatever is not as it was is named, and what the user reads is all that is new.
    #[test]
    fn cp29_update_of_a_plugin_leaves_out_what_is_new() {
        let hooks = |command: &str| {
            let hook = format!(r#"{{"type": "command", "command": "{command}"}}"#);
            format!(r#"{{"hooks": {{"Stop": [{{"hooks": [{hook}]}}]}}}}"#)
        };
        let (was, is) = (hooks("old"), hooks("new"));
        let old = content(&[
            ("bin/a", "one\ntwo\nthree"),
            ("bin/gone", ""),
            ("bin/same", "x"),
            ("bin/\u{1}", "x\u{1b}"),
            ("hooks/hooks.json", &was),
            ("skills/a/SKILL.md", "one\ntwo\n"),
            (".mcp.json", r#"{"a": {"command": "a"}}"#),
        ]);
        let mut new = content(&[
            ("bin/a", "one\n2\nthree"),
            ("bin/b", ""),
            ("bin/same", "x"),
            ("hooks/hooks.json", &is),
            ("skills/a/SKILL.md", "one\ntwo\ntwo\n"),
            ("skills/b/SKILL.md", "all of it"),
            (".mcp.json", r#"{"a": {"command": "b"}}"#),
        ]);
        let entry = Entry {
            from: "/src".to_owned(),
            hash: old.hash.clone(),
            on: true,
        };
        let shown = held(&new).shown(Some(&entry), Some(&old)).expect("shown");
        let changed = shown
            .files
            .iter()
            .map(|file| (file.path.as_str(), file.changed.as_ref().map(Text::as_str)));
        let changed: Vec<_> = changed.collect();
        assert_eq!(changed[0].0, ".mcp.json");
        assert_eq!(
            changed[1..3],
            [("bin/a", Some("-two\n+2")), ("bin/b", None)]
        );
        assert_eq!(changed[3].0, "hooks/hooks.json");
        assert_eq!(changed.len(), 4);
        let words: Vec<_> = shown
            .words
            .iter()
            .map(|it| (it.path.as_str(), &it.text))
            .collect();
        let all = Shown::Whole(Text::new("all of it"));
        let lines = Shown::Changed(Text::new("+two"));
        assert_eq!(
            words,
            [("skills/a/SKILL.md", &lines), ("skills/b/SKILL.md", &all)]
        );
        assert_eq!(shown.plugin.hooks.len(), 1);
        assert_eq!(shown.plugin.hooks[0].command.as_str(), "new");
        assert_eq!(shown.plugin.servers[0].command.as_str(), "\"b\"");
        let update = shown.update.expect("an update");
        assert_eq!(update.same, 1);
        let gone: Vec<&str> = update.gone.iter().map(Text::as_str).collect();
        let expected = [
            "훅 일을 끝낼 때 · 60초까지 \"old\"",
            "MCP 서버 a \"a\"",
            "파일 \"bin/\\u{1}\"",
            "파일 \"bin/gone\"",
        ];
        assert_eq!(gone, expected);

        // What the model did not get before is new to the user, whatever lay there.
        let manifest = r#"{"name": "kit"}"#;
        let with = r#"{"name": "kit", "commands": "./docs/x.md"}"#;
        let (path, place) = ("skills/s/SKILL.md", ".claude-plugin/plugin.json");
        let long = format!("first\n{}", "x".repeat(plugin::MAX_TEXT));
        let same = &[("docs/x.md", "say it"), (place, manifest)][..];
        for (was, is, shown_path, text) in [
            (
                same,
                &[("docs/x.md", "say it"), (place, with)][..],
                "docs/x.md",
                "say it",
            ),
            (
                &[(path, "a\0"), (place, manifest)],
                &[(path, "a"), (place, manifest)],
                path,
                "a",
            ),
            (
                &[(path, &*long), (place, manifest)],
                &[(path, "first"), (place, manifest)],
                path,
                "first",
            ),
        ] {
            let (was, is) = (content(was), content(is));
            assert_eq!(was.words().count(), 0);
            let shown = held(&is).shown(Some(&entry), Some(&was)).expect("shown");
            let [words] = &shown.words[..] else {
                panic!("{:?}", shown.words);
            };
            assert_eq!(words.path.as_str(), shown_path);
            assert_eq!(words.text, Shown::Whole(Text::new(text)));
        }

        // Every list counts, and not only the texts.
        let name = "x".repeat(MOST_SHOWN);
        let much = format!(r#"{{"name": "kit", "{name}": 1}}"#);
        let why = held(&content(&[(place, &much)])).shown(None, None);
        assert!(why.is_err_and(|why| why.contains("1 MiB")));

        // A file that is only now a program, and one that is no text.
        let part = new.parts.iter_mut().find(|part| part.path == "bin/a");
        let part = part.expect("the file");
        let before = part.clone();
        part.runs = true;
        assert_eq!(lines_between(&before, part).as_str(), "(이제 실행 파일)");
        part.bytes = vec![0xff];
        let said = lines_between(&before, part);
        assert!(said.as_str().contains("글이 아닌"), "{said:?}");

        // All of it, if nobody can say what the user has read of it.
        let whole = held(&old).shown(Some(&entry), None).expect("shown");
        assert_eq!((whole.words.len(), whole.files.len()), (1, 6));
        assert!(whole.update.is_none());
        let elsewhere = Entry {
            from: "/other".to_owned(),
            ..entry
        };
        assert!(held(&old).shown(Some(&elsewhere), None).is_err());
    }
}
