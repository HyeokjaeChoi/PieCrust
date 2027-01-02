//! Skills and commands. The user's own lie in `PieCrust`'s folder, the skills of a workspace in its
//! `.agents/skills`. pi gets copies of them in `ro`, which the sandbox closes for writing, and finds
//! nothing by itself.
//!
//! The user's own are on. One of the workspace is what anybody who wrote the repository says, so it
//! is copied only once the user has confirmed exactly what is in it: the record of that, outside
//! every sandbox, holds a hash of what was copied. The workspace is read by the confined reader of
//! the file panel, so no link out of it is followed and nothing closed to the sandbox is read.
//!
//! What the user confirms is what the model gets: the panel shows every file as it was read, whole
//! and with an escape for what would not show, and a skill for which that is too much cannot be
//! turned on. A name is taken only if it is drawn letter for letter on one line.
//!
//! What is over a limit is left out as a whole, and said. Part of a skill would be another skill.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs::{self, DirBuilder};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use piecrust_core::{FilePath, Text};
use piecrust_policy::display::{DisplayText, quoted, revealed};
use piecrust_policy::plugin::{self, name_of_skill};
use piecrust_protocol::files::{Folder, Kind, MAX_FOLDERS};
use piecrust_protocol::instructions::{self, Instructions, Origin, Skill, Trust};
use piecrust_sandbox::State;
use piecrust_sandbox::folder::OpenFolder;
use ring::digest;

use crate::files::Files;
use crate::plugins::Brought;
use crate::repositories::enter;
use crate::start::holds;

/// Where the user's own lie, in the folder of what stays.
const OWN_SKILLS: &str = "skills";
const OWN_COMMANDS: &str = "commands";
/// Where the workspace's lie.
const FOLDER_SKILLS: &str = ".agents/skills";
/// What a skill is made of. Without it a folder is none.
const HEAD: &str = "SKILL.md";
/// Where the copies go, below the session directory, and where the confirmations lie, below the
/// directory of the workspace outside.
const COPIES: &str = "ro/skills";
const COMMANDS: &str = "ro/commands";
pub(crate) const CONFIRMED: &str = "skills.json";

/// Skills of one origin.
pub(crate) const MOST_SKILLS: usize = 32;
/// What one skill may be.
const ONE_SKILL: Limits = Limits {
    files: 64,
    depth: 4,
    bytes: 1 << 20,
    hidden: false,
};
/// Bytes of a `SKILL.md` or a command: the model may get all of it.
pub(crate) const MOST_TEXT: usize = 64 << 10;
/// Bytes of a skill of the workspace as the user is shown it. With all of them a message to a UI
/// stays far below the 64 MiB that it takes.
const MOST_SHOWN: usize = 256 << 10;
pub(crate) const MOST_COMMANDS: usize = 64;
/// Files of all skills of the workspace together.
const MOST_FOLDER_FILES: usize = 128;
/// How long the reading of the workspace may take at a start.
const READ_TIME: Duration = Duration::from_secs(10);
/// More than what the files of one skill within the limits take as [`Files::states`] reads them.
const ANSWER: u64 = ONE_SKILL.answer();

/// How much a folder may hold that is copied for the model.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Limits {
    /// Files, and as many that are left out.
    pub(crate) files: usize,
    /// How deep its folders go.
    pub(crate) depth: usize,
    /// All files together.
    pub(crate) bytes: usize,
    /// Whether what begins with a dot belongs to it. `.git` never does.
    pub(crate) hidden: bool,
}

impl Limits {
    /// More than what the files take as [`Files::states`] reads them.
    pub(crate) const fn answer(self) -> u64 {
        (self.bytes + self.files * 64) as u64
    }

    /// Whether an entry of this name is no part of it, whatever it is.
    fn skips(self, name: &str) -> bool {
        name == "node_modules" || name == ".git" || !self.hidden && name.starts_with('.')
    }

    /// Where all of a folder counts, code may miss what it needs.
    fn say(self, notes: &mut Vec<String>, below: &str, name: &str) -> Result<(), Why> {
        if self.hidden && name == "node_modules" {
            note(notes, below, "가져오지 않습니다", self)?;
        }
        Ok(())
    }

    fn too_deep(self) -> Why {
        format!("폴더가 {}단보다 깊어 주지 않았습니다", self.depth)
    }

    fn too_large(self) -> Why {
        let most = self.bytes >> 20;
        format!("파일이 모두 {most} MiB보다 커서 주지 않았습니다")
    }

    fn too_many(self) -> Why {
        format!("파일이 {}개보다 많아 주지 않았습니다", self.files)
    }
}

/// One file of a skill: its path below the folder of the skill.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Part {
    pub(crate) path: String,
    pub(crate) runs: bool,
    pub(crate) bytes: Vec<u8>,
}

/// What a session gets.
#[derive(Default)]
pub(crate) struct Given {
    pub(crate) skills: Vec<Skill>,
    /// Why something that is there is not given to the model, one sentence each.
    pub(crate) left_out: Vec<Text>,
    /// The names that the user's own have for pi. Nothing of a plugin takes their place.
    pub(crate) own: Names,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Names {
    pub(crate) skills: Vec<String>,
    pub(crate) commands: Vec<String>,
}

/// The record of what the user has confirmed: the hash of a skill by the name of its folder.
type Confirmed = BTreeMap<String, String>;

/// Reads them and writes the copies that pi loads. `kept` is the folder of what stays, `writable`
/// what the sandbox may write: nothing of the user's own comes from there. Blocks for some
/// seconds at most.
pub(crate) fn gather(
    files: &Files,
    kept: &Path,
    confirmed: &Path,
    writable: &[PathBuf],
) -> io::Result<Given> {
    let mut given = Given::default();
    let until = Instant::now() + READ_TIME;
    let copies = files.session_dir.join(COPIES);
    let confirmed = read_confirmed(confirmed);

    let own = copies.join("own");
    for (name, parts) in own_skills(&kept.join(OWN_SKILLS), writable, &mut given.left_out) {
        if let Some(why) = copy(&own.join(&name), &parts)? {
            given.left_out.push(named(&name, &why));
            continue;
        }
        let head = parts.iter().find(|part| part.path == HEAD);
        let text = head.and_then(|head| std::str::from_utf8(&head.bytes).ok());
        let called = name_of_skill(text.unwrap_or_default(), &name);
        given.own.skills.push(called);
        given
            .skills
            .push(skill(name, Origin::User, &parts, true, Trust::On));
    }
    let folder = copies.join("folder");
    for (name, parts) in folder_skills(files, until, &mut given.left_out) {
        let hash = hash(&parts);
        let trust = match confirmed.get(&name) {
            Some(was) if *was == hash => Trust::On,
            Some(_) => Trust::Changed,
            None => Trust::Off,
        };
        let on = trust == Trust::On;
        if on && let Some(why) = copy(&folder.join(&name), &parts)? {
            given.left_out.push(named(&name, &why));
            continue;
        }
        given
            .skills
            .push(skill(name, Origin::Folder, &parts, on, trust));
    }
    let commands = files.session_dir.join(COMMANDS);
    for (name, bytes) in own_commands(&kept.join(OWN_COMMANDS), writable, &mut given.left_out) {
        let command = name.strip_suffix(".md").unwrap_or(&name);
        given.own.commands.push(command.to_owned());
        let part = Part {
            path: name,
            runs: false,
            bytes,
        };
        write(&commands, &[part])?;
    }
    Ok(given)
}

/// What pi is started with. The user's own come first, then the plugins, then the workspace: of two
/// skills or commands with one name pi keeps the first.
pub(crate) fn arguments(session_dir: &Path, plugins: &[Brought]) -> io::Result<Vec<String>> {
    let copies = session_dir.join(COPIES);
    let there = |folder: PathBuf| folder.is_dir().then_some(folder);
    // Files and not folders: in a folder pi looks for other skills, and for what it is to ignore.
    let of_plugins = plugins.iter().flat_map(|plugin| {
        let heads = plugin.skills.iter().map(plugin::Skill::head);
        heads.map(|head| plugin.root.join(head))
    });
    let skills = there(copies.join("own")).into_iter().chain(of_plugins);
    let skills = skills.chain(there(copies.join("folder")));
    let of_plugins = plugins.iter().flat_map(|plugin| {
        let commands = plugin.commands.iter();
        commands.map(|command| plugin.root.join(&command.path))
    });
    let commands = there(session_dir.join(COMMANDS)).into_iter();
    let commands = commands.chain(of_plugins);

    let mut arguments = vec!["--no-skills".to_owned()];
    for path in skills {
        arguments.extend(["--skill".to_owned(), text(&path)?]);
    }
    arguments.push("--no-prompt-templates".to_owned());
    for path in commands {
        arguments.extend(["--prompt-template".to_owned(), text(&path)?]);
    }
    Ok(arguments)
}

fn text(path: &Path) -> io::Result<String> {
    let text = path.to_str().map(str::to_owned);
    text.ok_or_else(|| io::Error::other(format!("{} is not UTF-8", path.display())))
}

fn skill(name: String, origin: Origin, parts: &[Part], given: bool, trust: Trust) -> Skill {
    let mut text = Text::default();
    let mut others = Vec::new();
    // The user knows their own. One of the workspace is read before it is confirmed.
    if origin == Origin::Folder {
        let drawn: Vec<_> = parts.iter().map(drawn).collect();
        // The files that are text have their place, all of them.
        let mut all = length(&drawn);
        for (part, (drawn, strange)) in parts.iter().zip(drawn) {
            if part.path == HEAD {
                text = drawn;
                continue;
            }
            let with = all + drawn.as_str().len();
            let fits = strange == 0 || with <= MOST_SHOWN;
            if strange > 0 && fits {
                all = with;
            }
            others.push(instructions::Part {
                path: Text::new(&part.path),
                runs: part.runs,
                size: part.bytes.len() as u64,
                strange,
                text: fits.then_some(drawn),
            });
        }
    }
    Skill {
        name: Text::new(&name),
        origin,
        text,
        others,
        hash: Text::new(&hash(parts)),
        given,
        trust,
    }
}

/// What the user is shown of a file, all of it, and how many of its bytes are no text. A shell
/// goes past those and runs the rest, so they hide nothing: each is an escape.
pub(crate) fn drawn(part: &Part) -> (Text, u64) {
    let mut drawn = String::new();
    let mut strange = 0;
    for chunk in part.bytes.utf8_chunks() {
        for (at, text) in chunk.valid().split('\0').enumerate() {
            if at > 0 {
                strange += 1;
                drawn.push_str("\\x00");
            }
            drawn.push_str(&revealed(text));
        }
        strange += chunk.invalid().len() as u64;
        drawn.extend(chunk.invalid().escape_ascii().map(char::from));
    }
    (Text::new(&drawn), strange)
}

/// Of the files that are text, as they are drawn.
fn length(drawn: &[(Text, u64)]) -> usize {
    let texts = drawn.iter().filter(|(_, strange)| *strange == 0);
    texts.map(|(text, _)| text.as_str().len()).sum()
}

/// Of the names, what is in the files and whether they can be run. `parts` are sorted.
pub(crate) fn hash(parts: &[Part]) -> String {
    let mut all = digest::Context::new(&digest::SHA256);
    for part in parts {
        for bytes in [part.path.as_bytes(), &[u8::from(part.runs)], &part.bytes] {
            all.update(&(bytes.len() as u64).to_le_bytes());
            all.update(bytes);
        }
    }
    let hex = |byte: &u8| format!("{byte:02x}");
    all.finish().as_ref().iter().map(hex).collect()
}

/// Writes a skill to `to`, or says why that failed and leaves nothing there. The system may take
/// no path as long as one in there, and that must not stop the session. An error if a part stays:
/// pi would take it for a skill.
pub(crate) fn copy(to: &Path, parts: &[Part]) -> io::Result<Option<Why>> {
    let Err(error) = write(to, parts) else {
        return Ok(None);
    };
    match fs::remove_dir_all(to) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(Some(format!("복사하지 못해 주지 않았습니다: {error}"))),
    }
}

/// Writes the files below `to`, which only this user reads.
pub(crate) fn write(to: &Path, parts: &[Part]) -> io::Result<()> {
    for part in parts {
        let path = to.join(&part.path);
        if let Some(folder) = path.parent() {
            DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(folder)?;
        }
        let mode = if part.runs { 0o700 } else { 0o600 };
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .open(path)?;
        file.write_all(&part.bytes)?;
    }
    Ok(())
}

/// Why a skill or a command is not given.
pub(crate) type Why = String;

/// Refuses a name that is drawn as another one or on several lines. The user says yes to the name
/// that is drawn, and the sentences of `PieCrust` hold it.
pub(crate) fn plain(name: &str) -> Result<(), Why> {
    match DisplayText::verbatim(name) {
        Some(_) if !name.contains('\n') => Ok(()),
        _ => Err("이름에 그대로 보일 수 없는 글자가 있어 주지 않았습니다".to_owned()),
    }
}

/// Notes what is in a skill and is not given. Too much of that is too many files.
fn note(notes: &mut Vec<String>, below: &str, why: &str, limits: Limits) -> Result<(), Why> {
    if notes.len() == limits.files {
        return Err(limits.too_many());
    }
    notes.push(format!("{}: {why}", quoted(below)));
    Ok(())
}

/// The entries of a folder of the user's own, by name, without the hidden ones. Nothing if there is
/// no folder.
pub(crate) fn entries(folder: &Path, left_out: &mut Vec<Text>) -> Vec<(String, PathBuf)> {
    let found = match fs::read_dir(folder) {
        Ok(found) => found,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Vec::new(),
        Err(error) => {
            let folder = folder.file_name().unwrap_or_default().display();
            left_out.push(Text::new(&format!(
                "내 {folder} 폴더를 읽지 못했습니다: {error}"
            )));
            return Vec::new();
        }
    };
    let mut entries: Vec<(String, PathBuf)> = found
        .filter_map(Result::ok)
        .filter_map(|entry| Some((entry.file_name().into_string().ok()?, entry.path())))
        .filter(|(name, _)| !name.starts_with('.'))
        .collect();
    entries.sort_unstable();
    entries
}

/// Where the entry leads. The user may have made a link of it, but not into what the agent writes,
/// nor to a folder that holds some of that.
pub(crate) fn mine(path: &Path, writable: &[PathBuf]) -> Result<PathBuf, Why> {
    let real = fs::canonicalize(path).map_err(|error| error.to_string())?;
    // What cannot be looked up may be the very place.
    let unknown = |error: io::Error| {
        format!("에이전트가 쓸 수 있는 곳인지 확인하지 못해 주지 않았습니다: {error}")
    };
    for writable in writable {
        if holds(writable, &real).map_err(unknown)? || holds(&real, writable).map_err(unknown)? {
            return Err("에이전트가 쓸 수 있는 곳을 가리켜 주지 않았습니다".to_owned());
        }
    }
    Ok(real)
}

fn own_skills(
    folder: &Path,
    writable: &[PathBuf],
    left_out: &mut Vec<Text>,
) -> Vec<(String, Vec<Part>)> {
    let mut skills = Vec::new();
    for (name, path) in entries(folder, left_out) {
        if !path.is_dir() {
            continue;
        }
        let read = plain(&name).and_then(|()| mine(&path, writable));
        let read = read.and_then(|real| {
            if skills.len() == MOST_SKILLS {
                return Err(format!("스킬은 {MOST_SKILLS}개까지만 줍니다"));
            }
            let mut notes = Vec::new();
            let mut parts = own_files(&real, &mut notes)?;
            checked(&mut parts)?;
            left_out.extend(notes.iter().map(|note| named(&name, note)));
            Ok(parts)
        });
        match read {
            Ok(parts) => skills.push((name, parts)),
            Err(why) => left_out.push(named(&name, &why)),
        }
    }
    skills
}

/// The files of a folder of the user's own, within the limits of a skill. `notes` gets what
/// is not among them.
pub(crate) fn own_files(real: &Path, notes: &mut Vec<String>) -> Result<Vec<Part>, Why> {
    files_within(real, ONE_SKILL, notes)
}

/// The same within other limits.
pub(crate) fn files_within(
    real: &Path,
    limits: Limits,
    notes: &mut Vec<String>,
) -> Result<Vec<Part>, Why> {
    let mut walk = Walk::new(limits, notes);
    let folder = enter(real).map_err(unread)?;
    walk.through(&folder, "", limits.depth)?;
    Ok(walk.parts)
}

struct Walk<'a> {
    limits: Limits,
    /// Bytes that may still come.
    left: usize,
    parts: Vec<Part>,
    notes: &'a mut Vec<String>,
}

fn named(skill: &str, why: &str) -> Text {
    Text::new(&format!("스킬 {}: {why}", quoted(skill)))
}

impl<'a> Walk<'a> {
    fn new(limits: Limits, notes: &'a mut Vec<String>) -> Self {
        Self {
            limits,
            left: limits.bytes,
            parts: Vec::new(),
            notes,
        }
    }

    /// All files below a folder of the user's own, without links and what the limits skip.
    /// Nothing may write there ([`mine`]). Whoever does so nevertheless and puts a link or a pipe
    /// in the place of something gets nothing else read, and holds nobody up.
    fn through(&mut self, folder: &OpenFolder, below: &str, depth: usize) -> Result<(), Why> {
        let limits = self.limits;
        for entry in folder.entries().map_err(unread)? {
            let (name, kind) = entry.map_err(unread)?;
            let name = name.to_str().ok_or("이름이 글이 아닌 파일이 있습니다")?;
            let path = format!("{below}{name}");
            if limits.skips(name) {
                limits.say(self.notes, &path, name)?;
                continue;
            }
            if let Err(why) = plain(name) {
                note(self.notes, &path, &why, limits)?;
                continue;
            }
            if kind.is_symlink() {
                note(self.notes, &path, "link라 주지 않았습니다", limits)?;
            } else if kind.is_dir() {
                let depth = depth.checked_sub(1).ok_or_else(|| limits.too_deep())?;
                let folder = folder.folder(name.as_ref()).map_err(unread)?;
                self.through(&folder, &format!("{path}/"), depth)?;
            } else if kind.is_file() {
                if self.parts.len() == limits.files {
                    return Err(limits.too_many());
                }
                let (runs, bytes) = read(folder, name.as_ref(), self.left).map_err(unread)?;
                let left = self.left.checked_sub(bytes.len());
                self.left = left.ok_or_else(|| limits.too_large())?;
                self.parts.push(Part { path, runs, bytes });
            } else {
                note(
                    self.notes,
                    &path,
                    "일반 파일이 아니라 주지 않았습니다",
                    limits,
                )?;
            }
        }
        Ok(())
    }
}

fn unread(error: io::Error) -> Why {
    format!("읽지 못했습니다: {error}")
}

/// A plain file: whether it can be run, and its bytes, one more than `most` of them at most.
fn read(folder: &OpenFolder, name: &OsStr, most: usize) -> io::Result<(bool, Vec<u8>)> {
    let file = folder.file(name)?;
    let runs = file.metadata()?.permissions().mode() & 0o111 != 0;
    let mut bytes = Vec::new();
    file.take(most as u64 + 1).read_to_end(&mut bytes)?;
    Ok((runs, bytes))
}

/// Sorts them, and holds them against the limits.
fn checked(parts: &mut [Part]) -> Result<(), Why> {
    parts.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    let head = parts.iter().find(|part| part.path == HEAD);
    let head = head.ok_or_else(|| format!("{HEAD}가 없습니다"))?;
    if head.bytes.len() > MOST_TEXT {
        return Err(format!("{HEAD}가 64 KiB보다 커서 주지 않았습니다"));
    }
    if drawn(head).1 > 0 {
        return Err(format!("{HEAD}가 글이 아니라 주지 않았습니다"));
    }
    let all: usize = parts.iter().map(|part| part.bytes.len()).sum();
    if all > ONE_SKILL.bytes {
        return Err(ONE_SKILL.too_large());
    }
    Ok(())
}

fn folder_skills(
    files: &Files,
    until: Instant,
    left_out: &mut Vec<Text>,
) -> Vec<(String, Vec<Part>)> {
    // Without one there is nothing to start a program for.
    if fs::symlink_metadata(files.workspace.join(FOLDER_SKILLS)).is_err() {
        return Vec::new();
    }
    let top = FilePath::new(FOLDER_SKILLS).map(|top| listed(files, &[top], until));
    let top = match top.unwrap_or_else(|| Err("읽지 못했습니다".to_owned())) {
        Ok(top) => top,
        Err(why) => {
            left_out.push(Text::new(&format!(
                "이 폴더의 스킬을 읽지 못했습니다: {why}"
            )));
            return Vec::new();
        }
    };
    let mut skills = Vec::new();
    for (path, kind) in top {
        let name = name_of(&path);
        if name.starts_with('.') || kind == Kind::File {
            continue;
        }
        if let Err(why) = plain(name) {
            left_out.push(named(name, &why));
        } else if kind != Kind::Folder {
            left_out.push(named(name, "link라 읽지 않았습니다"));
        } else if skills.len() == MOST_SKILLS {
            let why = format!("스킬은 {MOST_SKILLS}개까지만 봅니다");
            left_out.push(named(name, &why));
        } else {
            skills.push(Listing::new(name, path.clone(), ONE_SKILL));
        }
    }
    // One program for each level of all of them and one for their files, however many there are.
    list(files, &mut skills, left_out, until, named);
    let mut all = 0;
    skills.retain(|skill| {
        let count = skill.found.len();
        let why = if count > ONE_SKILL.files {
            ONE_SKILL.too_many()
        } else if all + count > MOST_FOLDER_FILES {
            format!("이 폴더의 스킬 파일은 모두 {MOST_FOLDER_FILES}개까지만 봅니다")
        } else {
            all += count;
            return true;
        };
        left_out.push(named(&skill.name, &why));
        false
    });
    read_listed(files, skills, left_out, until)
}

/// The files of a folder of the workspace, read as [`files_within`] reads those of others, but by
/// the confined reader of the file panel.
pub(crate) fn listed_within(
    files: &Files,
    folder: FilePath,
    limits: Limits,
    notes: &mut Vec<String>,
    until: Instant,
) -> Result<Vec<Part>, Why> {
    let mut one = vec![Listing::new("", folder, limits)];
    let mut left_out = Vec::new();
    list(files, &mut one, &mut left_out, until, |_, why| {
        Text::new(why)
    });
    let Some(one) = one.pop() else {
        let why = left_out.pop().unwrap_or_default();
        return Err(why.as_str().to_owned());
    };
    if one.found.len() > limits.files {
        return Err(limits.too_many());
    }
    let states = files.states(&one.found, limits.answer(), until);
    let states = states.map_err(|error| unread_state(&error, limits))?;
    let parts = parts_of(&one, states)?;
    if parts.iter().map(|part| part.bytes.len()).sum::<usize>() > limits.bytes {
        return Err(limits.too_large());
    }
    notes.extend(one.notes);
    Ok(parts)
}

/// One skill of the workspace while it is read, or another folder.
struct Listing {
    /// That of its folder.
    name: String,
    /// The path of its folder, with a `/`.
    start: String,
    /// The folders that are listed next.
    level: Vec<FilePath>,
    found: Vec<FilePath>,
    /// What is in it and is not given.
    notes: Vec<String>,
    limits: Limits,
}

impl Listing {
    fn new(name: &str, folder: FilePath, limits: Limits) -> Self {
        let start = match folder.as_str() {
            "" => String::new(),
            path => format!("{path}/"),
        };
        Self {
            name: name.to_owned(),
            start,
            level: vec![folder],
            found: Vec::new(),
            notes: Vec::new(),
            limits,
        }
    }
}

/// Finds the files of the skills, level by level. One over a limit is taken out, and `named` says
/// it of its name.
fn list(
    files: &Files,
    skills: &mut Vec<Listing>,
    left_out: &mut Vec<Text>,
    until: Instant,
    named: fn(&str, &str) -> Text,
) {
    for depth in 0.. {
        let asked: Vec<FilePath> = skills.iter().flat_map(|it| it.level.clone()).collect();
        if asked.is_empty() {
            return;
        }
        let answers = asked
            .chunks(MAX_FOLDERS)
            .map(|folders| files.folders(folders, until.saturating_duration_since(Instant::now())));
        let answers: Result<Vec<_>, Why> = answers.collect();
        let mut answers = match answers {
            Ok(answers) => answers.into_iter().flatten(),
            Err(why) => {
                skills.retain(|skill| {
                    let listed = skill.level.is_empty();
                    if !listed {
                        left_out.push(named(&skill.name, &why));
                    }
                    listed
                });
                return;
            }
        };
        skills.retain_mut(|skill| {
            let asked = std::mem::take(&mut skill.level).len();
            let listed: Vec<_> = answers.by_ref().take(asked).collect();
            let sorted = listed
                .into_iter()
                .try_for_each(|(_, folder)| sort(skill, folder));
            let within = sorted.and_then(|()| match skill.level.len() {
                0 => Ok(()),
                _ if depth == skill.limits.depth => Err(skill.limits.too_deep()),
                folders if folders > skill.limits.files => Err(skill.limits.too_many()),
                _ => Ok(()),
            });
            within
                .map_err(|why| left_out.push(named(&skill.name, &why)))
                .is_ok()
        });
    }
}

/// Puts what a folder of the skill holds where it belongs.
fn sort(skill: &mut Listing, folder: Result<Folder, Text>) -> Result<(), Why> {
    let limits = skill.limits;
    for (path, kind) in entries_of(folder, limits)? {
        let name = name_of(&path);
        if limits.skips(name) {
            let below = path.as_str().strip_prefix(&skill.start);
            limits.say(&mut skill.notes, below.unwrap_or(name), name)?;
            continue;
        }
        let below = path.as_str().strip_prefix(&skill.start).unwrap_or_default();
        match (plain(name), kind) {
            (Err(why), _) => note(&mut skill.notes, below, &why, limits)?,
            (_, Kind::Folder) => skill.level.push(path),
            (_, Kind::File) => skill.found.push(path),
            (_, Kind::Link | Kind::Other) => {
                note(
                    &mut skill.notes,
                    below,
                    "일반 파일이 아니라 주지 않았습니다",
                    limits,
                )?;
            }
        }
    }
    Ok(())
}

/// Reads the files of all of them by one program. Where that is too much for one answer, by one
/// for each skill, so that a large one takes no other with it.
fn read_listed(
    files: &Files,
    skills: Vec<Listing>,
    left_out: &mut Vec<Text>,
    until: Instant,
) -> Vec<(String, Vec<Part>)> {
    let wanted: Vec<FilePath> = skills.iter().flat_map(|it| it.found.clone()).collect();
    let mut together = files.states(&wanted, 4 * ANSWER, until).map(Vec::into_iter);
    let mut read = Vec::new();
    for skill in skills {
        let states = match &mut together {
            Ok(states) => Ok(states.by_ref().take(skill.found.len()).collect()),
            Err(error) if error.kind() == io::ErrorKind::FileTooLarge => {
                files.states(&skill.found, ANSWER, until)
            }
            Err(error) => Err(io::Error::new(error.kind(), error.to_string())),
        };
        let states = states.map_err(|error| unread_state(&error, ONE_SKILL));
        match states.and_then(|states| skill_of(&skill, states)) {
            Ok(parts) => {
                let notes = skill.notes.iter();
                left_out.extend(notes.map(|note| named(&skill.name, note)));
                read.push((skill.name, parts));
            }
            Err(why) => left_out.push(named(&skill.name, &why)),
        }
    }
    read
}

fn unread_state(error: &io::Error, limits: Limits) -> Why {
    match error.kind() {
        io::ErrorKind::FileTooLarge => limits.too_large(),
        _ => format!("읽지 못했습니다: {error}"),
    }
}

fn parts_of(skill: &Listing, states: Vec<Result<State, String>>) -> Result<Vec<Part>, Why> {
    let mut parts = Vec::new();
    for (path, state) in skill.found.iter().zip(states) {
        let below = path.as_str().strip_prefix(&skill.start).unwrap_or_default();
        let state = state.map_err(|why| format!("{}: {why}", quoted(below)))?;
        let (mode, bytes) = state.ok_or_else(|| format!("{}: 지금은 없습니다", quoted(below)))?;
        parts.push(Part {
            path: below.to_owned(),
            runs: mode & 0o111 != 0,
            bytes,
        });
    }
    Ok(parts)
}

fn skill_of(skill: &Listing, states: Vec<Result<State, String>>) -> Result<Vec<Part>, Why> {
    let mut parts = parts_of(skill, states)?;
    checked(&mut parts)?;
    let drawn: Vec<_> = parts.iter().map(drawn).collect();
    if length(&drawn) > MOST_SHOWN {
        return Err("글이 256 KiB보다 많아 다 보일 수 없으므로 켤 수 없습니다".to_owned());
    }
    Ok(parts)
}

fn name_of(path: &FilePath) -> &str {
    path.as_str().rsplit('/').next().unwrap_or_default()
}

fn entries_of(folder: Result<Folder, Text>, limits: Limits) -> Result<Vec<(FilePath, Kind)>, Why> {
    let folder = folder.map_err(|why| why.as_str().to_owned())?;
    if folder.left_out > 0 {
        return Err(limits.too_many());
    }
    let entries = folder.entries.into_iter();
    Ok(entries.map(|entry| (entry.path, entry.kind)).collect())
}

/// What is in these folders of the workspace.
pub(crate) fn listed(
    files: &Files,
    folders: &[FilePath],
    until: Instant,
) -> Result<Vec<(FilePath, Kind)>, Why> {
    let patience = until.saturating_duration_since(Instant::now());
    let mut all = Vec::new();
    for (_, folder) in files.folders(folders, patience)? {
        all.extend(entries_of(folder, ONE_SKILL)?);
    }
    Ok(all)
}

/// The user's commands: the name of each file, and its content.
fn own_commands(
    folder: &Path,
    writable: &[PathBuf],
    left_out: &mut Vec<Text>,
) -> Vec<(String, Vec<u8>)> {
    let mut commands = Vec::new();
    for (name, path) in entries(folder, left_out) {
        let Some(command) = name.strip_suffix(".md") else {
            continue;
        };
        let read = plain(command).and_then(|()| mine(&path, writable));
        let read = read.and_then(|real| {
            // pi takes the name of the file, and a command is written as one word.
            if command.is_empty() || command.contains(char::is_whitespace) {
                return Err("이름에 빈칸이 있어 주지 않았습니다".to_owned());
            }
            if commands.len() == MOST_COMMANDS {
                return Err(format!("명령은 {MOST_COMMANDS}개까지만 줍니다"));
            }
            let bytes = command_file(&real).map_err(|error| error.to_string())?;
            if bytes.len() > MOST_TEXT {
                return Err("64 KiB보다 커서 주지 않았습니다".to_owned());
            }
            Ok(bytes)
        });
        match read {
            Ok(bytes) => commands.push((name, bytes)),
            Err(why) => left_out.push(Text::new(&format!("명령 {}: {why}", quoted(command)))),
        }
    }
    commands
}

pub(crate) fn command_file(real: &Path) -> io::Result<Vec<u8>> {
    let (folder, name) = real
        .parent()
        .zip(real.file_name())
        .ok_or(io::ErrorKind::NotFound)?;
    Ok(read(&enter(folder)?, name, MOST_TEXT)?.1)
}

/// Without a record, or with one that cannot be read, nothing of the workspace is on.
fn read_confirmed(record: &Path) -> Confirmed {
    let record = fs::read(record).ok();
    record
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

impl Files {
    /// Puts into `shown` what a session that starts now would get of the workspace's skills.
    pub fn marked(&self, mut shown: Instructions) -> Instructions {
        let confirmed = read_confirmed(&self.confirmed);
        let folder = shown
            .skills
            .iter_mut()
            .filter(|skill| skill.origin == Origin::Folder);
        for skill in folder {
            skill.trust = match confirmed.get(skill.name.as_str()) {
                Some(was) if *was == skill.hash.as_str() => Trust::On,
                Some(_) => Trust::Changed,
                None => Trust::Off,
            };
        }
        shown
    }

    /// The user says yes or no to a skill of the workspace as `shown` shows it. It counts for the
    /// sessions that start from now on.
    pub fn confirm(&self, shown: &Instructions, name: &Text, on: bool) -> Result<(), String> {
        let skill = shown
            .skills
            .iter()
            .find(|skill| skill.origin == Origin::Folder && skill.name == *name)
            .ok_or("그런 스킬이 없습니다")?;
        // Another session of the workspace may write it at the same moment. Then one of the two
        // is kept, and the user sees which.
        let mut confirmed = read_confirmed(&self.confirmed);
        if on {
            confirmed.insert(name.as_str().to_owned(), skill.hash.as_str().to_owned());
        } else {
            confirmed.remove(name.as_str());
        }
        let problem = |error: io::Error| format!("저장하지 못했습니다: {error}");
        let json = serde_json::to_vec(&confirmed)
            .map_err(io::Error::from)
            .map_err(problem)?;
        crate::start::replace(&self.confirmed, &mut json.as_slice()).map_err(problem)
    }
}

#[cfg(test)]
#[expect(clippy::indexing_slicing, reason = "a test may panic")]
mod tests {
    use std::hash::{BuildHasher, RandomState};
    use std::os::unix::fs::{PermissionsExt, symlink};

    use super::*;
    use crate::repositories::tests::{after_the_swap, swap_once_entered};

    fn folder() -> PathBuf {
        let name = format!("pc-skills-{:016x}", RandomState::new().hash_one(0_u8));
        let folder = fs::canonicalize(std::env::temp_dir()).unwrap().join(name);
        fs::create_dir(&folder).unwrap();
        folder
    }

    fn write(path: &Path, content: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    #[test]
    fn cp04_skill_of_the_user_brings_what_is_not_theirs() {
        let root = folder();
        write(&root.join("secret"), "MARKER");
        write(&root.join("ws/theirs/SKILL.md"), "from the workspace");
        let skills = root.join("kept/skills");
        write(&skills.join("good/SKILL.md"), "good");
        write(&skills.join("good/scripts/run.sh"), "echo");
        fs::set_permissions(
            skills.join("good/scripts/run.sh"),
            fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        write(&skills.join("good/.env"), "MARKER");
        symlink(root.join("secret"), skills.join("good/key")).unwrap();
        // A link of the user's own, and one that leads where the agent writes.
        write(&root.join("elsewhere/SKILL.md"), "linked");
        symlink(root.join("elsewhere"), skills.join("linked")).unwrap();
        symlink(root.join("ws/theirs"), skills.join("theirs")).unwrap();
        symlink(&root, skills.join("above")).unwrap();

        let mut left_out = Vec::new();
        let found = own_skills(&skills, &[root.join("ws")], &mut left_out);
        let names: Vec<&str> = found.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["good", "linked"]);
        let parts: Vec<(&str, bool)> = found[0]
            .1
            .iter()
            .map(|part| (part.path.as_str(), part.runs))
            .collect();
        assert_eq!(parts, [("SKILL.md", false), ("scripts/run.sh", true)]);
        let left_out: Vec<&str> = left_out.iter().map(Text::as_str).collect();
        assert_eq!(left_out.len(), 3, "{left_out:?}");
        assert!(left_out[1].contains("\"key\": link"), "{left_out:?}");
        for refused in [left_out[0], left_out[2]] {
            assert!(refused.contains("에이전트가 쓸 수 있는 곳"), "{left_out:?}");
        }

        let to = root.join("to");
        copy(&to, &found[0].1).unwrap();
        let mode = |path: &str| fs::metadata(to.join(path)).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode("SKILL.md"), mode("scripts/run.sh")), (0o600, 0o700));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn cp05_skill_or_command_over_a_limit_is_given_in_part_or_without_a_word() {
        let root = folder();
        let skills = root.join("skills");
        let large = "x".repeat(MOST_TEXT + 1);
        write(&skills.join("head/SKILL.md"), &large);
        write(&skills.join("size/SKILL.md"), "s");
        write(&skills.join("size/data"), &"x".repeat(ONE_SKILL.bytes));
        for file in 0..ONE_SKILL.files {
            write(&skills.join(format!("files/{file}")), "");
        }
        write(&skills.join("files/SKILL.md"), "f");
        write(&skills.join("deep/a/b/c/d/e/SKILL.md"), "d");
        write(&skills.join("nothing/README.md"), "");
        for skill in 0..=MOST_SKILLS {
            write(&skills.join(format!("z{skill:02}/SKILL.md")), "z");
        }
        let mut left_out = Vec::new();
        let found = own_skills(&skills, &[], &mut left_out);
        assert_eq!(found.len(), MOST_SKILLS);
        let said = |name: &str, why: &str| {
            let start = format!("스킬 \"{name}\": ");
            let said = left_out.iter().map(Text::as_str);
            said.into_iter()
                .any(|line| line.starts_with(&start) && line.contains(why))
        };
        assert!(said("head", "64 KiB"), "{left_out:?}");
        assert!(said("size", "1 MiB"), "{left_out:?}");
        assert!(said("files", "64개"), "{left_out:?}");
        assert!(said("deep", "깊어"), "{left_out:?}");
        assert!(said("nothing", "SKILL.md가 없습니다"), "{left_out:?}");
        assert!(said("z32", "32개까지"), "{left_out:?}");

        let commands = root.join("commands");
        write(&commands.join("big.md"), &large);
        write(&commands.join("two words.md"), "w");
        write(&commands.join("note.txt"), "n");
        write(&commands.join("fix.md"), "fix it");
        let mut left_out = Vec::new();
        let found = own_commands(&commands, &[], &mut left_out);
        assert_eq!(found, [("fix.md".to_owned(), b"fix it".to_vec())]);
        assert_eq!(left_out.len(), 2, "{left_out:?}");
        for command in 0..MOST_COMMANDS {
            write(&commands.join(format!("c{command:02}.md")), "c");
        }
        let mut left_out = Vec::new();
        let found = own_commands(&commands, &[], &mut left_out);
        assert_eq!(found.len(), MOST_COMMANDS);
        let mut said = left_out.iter().map(Text::as_str);
        assert!(said.any(|why| why.contains("64개까지")), "{left_out:?}");
        fs::remove_dir_all(root).unwrap();
    }

    /// What the sandbox writes cannot be told from what is the user's if it cannot be looked up.
    #[test]
    fn cp04_place_that_cannot_be_looked_up_is_taken_for_the_users_own() {
        let root = folder();
        write(&root.join("skills/mine/SKILL.md"), "mine");
        write(&root.join("commands/fix.md"), "fix");
        let gone = [root.join("ws"), root.join("gone")];
        fs::create_dir(&gone[0]).unwrap();
        let mut left_out = Vec::new();
        let skills = own_skills(&root.join("skills"), &gone, &mut left_out);
        let commands = own_commands(&root.join("commands"), &gone, &mut left_out);
        assert!(skills.is_empty() && commands.is_empty(), "{left_out:?}");
        assert_eq!(left_out.len(), 2, "{left_out:?}");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn cp04_own_skill_is_read_where_a_link_leads_that_came_meanwhile() {
        let root = folder();
        for (place, text) in [("own", "inside"), ("outside", "outside")] {
            write(&root.join(place).join("s/SKILL.md"), text);
            write(&root.join(place).join("s/folder/deep"), text);
            write(&root.join(place).join("c/c.md"), text);
        }
        let own = root.join("own");
        swap_once_entered(&own.join("s"), &root.join("outside/s"));
        let mut left_out = Vec::new();
        let skills = own_skills(&own, &[], &mut left_out);
        after_the_swap(&own);
        let mut texts = skills.iter().flat_map(|(_, parts)| parts);
        assert!(texts.all(|part| part.bytes == b"inside"), "from elsewhere");
        // `c` has no `SKILL.md`, and is not there any more to be asked.
        let read = skills.iter().map(|(name, parts)| (&**name, parts.len()));
        let read: Vec<_> = read.collect();
        assert_eq!(read, [("s", 2)], "{left_out:?}");

        fs::remove_dir_all(own.join("aside")).unwrap();
        swap_once_entered(&own.join("c"), &root.join("outside/c"));
        let mut left_out = Vec::new();
        let commands = own_commands(&own.join("c"), &[], &mut left_out);
        after_the_swap(&own);
        assert_eq!(
            commands,
            [("c.md".to_owned(), b"inside".to_vec())],
            "{left_out:?}"
        );
        fs::remove_dir_all(root).unwrap();
    }

    /// Code that swaps a file for a link or a pipe, and a folder for a link, as fast as it can.
    /// It gets nowhere near a skill of the user's own, but only as long as [`mine`] holds.
    #[test]
    fn cp04_link_that_appears_while_an_own_skill_is_read_is_followed() {
        let root = folder();
        let skill = root.join("skills/s");
        write(&skill.join("SKILL.md"), "inside");
        write(&root.join("commands/c.md"), "inside");
        // So many and so large that a swap falls between the look at the folder and its last file,
        // and a whole one, during which there is no folder, between two of them.
        let inside = "inside".repeat(40_000);
        let from_outside = "outside".repeat(40_000);
        for file in 0..ONE_SKILL.files - 1 {
            write(&skill.join(format!("folder/{file}")), &inside);
            write(&root.join(format!("outside/{file}")), &from_outside);
        }
        // A link that is there from the start may be the user's own, but not into this.
        let outside = [root.join("outside")];
        symlink(root.join("outside/0"), root.join("link")).unwrap();
        symlink(root.join("outside"), root.join("way")).unwrap();
        #[expect(clippy::disallowed_methods, reason = "std makes no named pipe")]
        let made = std::process::Command::new("/usr/bin/mkfifo")
            .arg(root.join("pipe"))
            .status();
        assert!(made.unwrap().success());

        let look = || {
            let mut seen = [0; 3];
            // As many as a computer with nothing else to do comes to in three seconds.
            while seen.iter().any(|&times| times < 200) {
                let mut notes = Vec::new();
                let mut walk = Walk::new(ONE_SKILL, &mut notes);
                let done = enter(&skill)
                    .map_err(unread)
                    .and_then(|skill| walk.through(&skill, "", ONE_SKILL.depth));
                let parts = walk.parts;
                seen[0] += usize::from(done.is_err() || !notes.is_empty());
                for part in parts.iter().filter(|part| part.path != HEAD) {
                    assert!(part.bytes == inside.as_bytes(), "{}", part.path);
                    seen[1] += 1;
                }
                let mut left_out = Vec::new();
                let commands = own_commands(&root.join("commands"), &outside, &mut left_out);
                for (_, bytes) in commands {
                    assert_eq!(bytes, b"inside");
                    seen[2] += 1;
                }
            }
        };
        let turn = |from: &Path, to: &str| fs::rename(from, root.join(to)).unwrap();
        let swaps = [
            ("skills/s/folder/20", "link"),
            ("skills/s/folder/40", "link"),
            ("skills/s/folder/20", "pipe"),
            ("skills/s/folder/40", "pipe"),
            ("skills/s/folder", "way"),
            ("commands/c.md", "link"),
            ("commands/c.md", "pipe"),
        ];
        std::thread::scope(|scope| {
            let looking = scope.spawn(look);
            while !looking.is_finished() {
                for (real, other) in swaps {
                    turn(&root.join(real), "aside");
                    turn(&root.join(other), real);
                    turn(&root.join(real), other);
                    turn(&root.join("aside"), real);
                }
            }
            looking.join().unwrap();
        });
        fs::remove_dir_all(&root).unwrap();
    }

    /// The reader does not answer: a disk that hangs, or a program that code inside keeps busy.
    /// Linux shows the helper no shell that could play it.
    #[cfg(target_os = "macos")]
    #[test]
    fn cp05_skills_that_cannot_be_read_hold_up_the_start() {
        let root = folder();
        write(&root.join("ws/.agents/skills/s/SKILL.md"), "s");
        let helper = root.join("helper");
        // As the watcher of such a program, it ends when the session lets go of descriptor 3.
        write(&helper, "#!/bin/sh\nexec cat <&3\n");
        fs::set_permissions(&helper, fs::Permissions::from_mode(0o755)).unwrap();
        let files = Files {
            commits: None,
            workspace: root.join("ws"),
            session_dir: root.join("session"),
            denied: Vec::new(),
            developer_dir: "/usr".into(),
            helper,
            copies: None,
            confirmed: root.join("confirmed"),
        };
        let mut left_out = Vec::new();
        let began = Instant::now();
        let until = began + Duration::from_millis(300);
        let skills = folder_skills(&files, until, &mut left_out);
        let took = began.elapsed();
        assert!(skills.is_empty() && took < READ_TIME, "{took:?}");
        let why: Vec<&str> = left_out.iter().map(Text::as_str).collect();
        assert!(
            matches!(&*why, [why] if why.contains("제때 다 읽지 못했습니다")),
            "{why:?}"
        );
        fs::remove_dir_all(root).unwrap();
    }

    /// The shell goes past a byte that is no text, and past NUL, and runs what is around it.
    #[test]
    fn cp12_byte_that_is_no_text_hides_a_file_from_whoever_confirms_it() {
        let part = |path: &str, bytes: &[u8]| Part {
            path: path.to_owned(),
            runs: false,
            bytes: bytes.to_vec(),
        };
        let mut behind = b"echo behind; exit\n".to_vec();
        behind.resize(MOST_SHOWN / 4 + 100, 0xff);
        let parts = [
            part(HEAD, b"s"),
            part("byte", b"echo byte #\xff\n"),
            part("late", b"\xed\xa0\x80echo late\r\0\n"),
            part("much", &behind),
            part("nul", b"echo nul #\0\0\n"),
        ];
        let skill = skill("a".to_owned(), Origin::Folder, &parts, false, Trust::Off);
        let shown = skill.others.iter();
        let shown = shown.map(|part| (part.strange, part.text.as_ref().map(Text::as_str)));
        let much = (behind.len() - 18) as u64;
        assert_eq!(
            shown.collect::<Vec<_>>(),
            [
                (1, Some("echo byte #\\xff\n")),
                (4, Some("\\xed\\xa0\\x80echo late\\u{d}\\x00\n")),
                (much, None),
                (2, Some("echo nul #\\x00\\x00\n")),
            ]
        );
        assert!(
            skill
                .unseen()
                .unwrap()
                .ends_with("1개도 함께 켜집니다: \"much\"")
        );
        // A little less of it is shown, if nothing else needs the room.
        let less = [
            part(HEAD, b"s"),
            part("much", &behind[..MOST_SHOWN / 4 - 100]),
        ];
        let skill = super::skill("a".to_owned(), Origin::Folder, &less, false, Trust::Off);
        let text = skill.others[0].text.as_ref().unwrap();
        assert!(text.as_str().starts_with("echo behind; exit\n\\xff\\xff"));
        // All files share the room.
        let half = &behind[..MOST_SHOWN / 6];
        let two = [part(HEAD, b"s"), part("one", half), part("two", half)];
        let skill = super::skill("a".to_owned(), Origin::Folder, &two, false, Trust::Off);
        assert!(
            skill
                .unseen()
                .unwrap()
                .ends_with("1개도 함께 켜집니다: \"two\"")
        );
    }

    /// A UI cuts the link at a message that is too long, and would ask for it again and again.
    #[test]
    fn cp09_skills_make_an_answer_that_no_ui_takes() {
        // What becomes the longest JSON: each byte is drawn as it is, and JSON writes two.
        let bytes = vec![b'"'; MOST_SHOWN - 1];
        let part = |path: &str, bytes: &[u8]| Part {
            path: path.to_owned(),
            runs: true,
            bytes: bytes.to_vec(),
        };
        let parts = [part("a", &bytes), part(HEAD, b"s")];
        let skill = || skill("s".repeat(255), Origin::Folder, &parts, false, Trust::Off);
        let shown = Instructions {
            skills: (0..MOST_SKILLS).map(|_| skill()).collect(),
            ..Instructions::default()
        };
        let answer = piecrust_protocol::Found::Instructions(Ok(Box::new(shown)));
        let length = piecrust_protocol::encode(&answer).unwrap().len();
        let most = piecrust_protocol::MAX_TO_UI / 2;
        assert!(
            (2 * MOST_SKILLS * (MOST_SHOWN - 1)..most).contains(&length),
            "{length}"
        );
    }

    #[test]
    fn cp12_changed_skill_has_the_same_hash() {
        let part = |path: &str, runs, bytes: &str| Part {
            path: path.to_owned(),
            runs,
            bytes: bytes.as_bytes().to_vec(),
        };
        let of = |parts: &[Part]| hash(parts);
        let one = of(&[part("SKILL.md", false, "ab")]);
        assert_eq!(one, of(&[part("SKILL.md", false, "ab")]));
        let others = [
            of(&[part("SKILL.md", false, "abc")]),
            of(&[part("SKILL.md", true, "ab")]),
            of(&[part("SKILL.m", false, "dab")]),
            of(&[part("SKILL.md", false, "ab"), part("x", false, "")]),
        ];
        assert!(others.iter().all(|other| *other != one), "{others:?}");
    }
}
