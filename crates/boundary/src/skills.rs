//! Skills and commands. The user's own lie in `PieCrust`'s folder, the skills of a workspace in its
//! `.agents/skills`. pi gets copies of them in `ro`, which the sandbox closes for writing, and finds
//! nothing by itself.
//!
//! The user's own are on. One of the workspace is what anybody who wrote the repository says, so it
//! is copied only once the user has confirmed exactly what is in it: the record of that, outside
//! every sandbox, holds a hash of what was copied. The workspace is read by the confined reader of
//! the file panel, so no link out of it is followed and nothing closed to the sandbox is read.
//!
//! What is over a limit is left out as a whole, and said. Part of a skill would be another skill.

use std::collections::BTreeMap;
use std::fs::{self, DirBuilder};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use piecrust_core::{FilePath, Text};
use piecrust_protocol::files::{Folder, Kind, MAX_FOLDERS};
use piecrust_protocol::instructions::{Instructions, Origin, Skill, Trust};
use piecrust_sandbox::State;
use ring::digest;

use crate::files::Files;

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
const MOST_SKILLS: usize = 32;
/// Files of one skill, how deep its folders go and how large they are together.
const MOST_FILES: usize = 64;
const MOST_DEPTH: usize = 4;
const MOST_BYTES: usize = 1 << 20;
/// Bytes of a `SKILL.md` or a command: the model may get all of it.
const MOST_TEXT: usize = 64 << 10;
const MOST_COMMANDS: usize = 64;
/// Files of all skills of the workspace together.
const MOST_FOLDER_FILES: usize = 128;
/// How long the reading of the workspace may take at a start.
const READ_TIME: Duration = Duration::from_secs(10);
/// More than what the files of one skill within the limits take as [`Files::states`] reads them.
const ANSWER: u64 = (MOST_BYTES + MOST_FILES * 64) as u64;

/// One file of a skill: its path below the folder of the skill.
#[derive(Debug, PartialEq, Eq)]
struct Part {
    path: String,
    runs: bool,
    bytes: Vec<u8>,
}

/// What a session gets.
#[derive(Default)]
pub(crate) struct Given {
    pub(crate) skills: Vec<Skill>,
    /// Why something that is there is not given to the model, one sentence each.
    pub(crate) left_out: Vec<Text>,
    /// What pi is started with.
    pub(crate) arguments: Vec<String>,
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
    let copies = files.session_dir.join(COPIES);
    let confirmed = read_confirmed(confirmed);

    let own = copies.join("own");
    for (name, parts) in own_skills(&kept.join(OWN_SKILLS), writable, &mut given.left_out) {
        copy(&own.join(&name), &parts)?;
        given
            .skills
            .push(skill(name, Origin::User, &parts, true, Trust::On));
    }
    let folder = copies.join("folder");
    for (name, parts) in folder_skills(files, &mut given.left_out) {
        let hash = hash(&parts);
        let trust = match confirmed.get(&name) {
            Some(was) if *was == hash => Trust::On,
            Some(_) => Trust::Changed,
            None => Trust::Off,
        };
        let on = trust == Trust::On;
        if on {
            copy(&folder.join(&name), &parts)?;
        }
        given
            .skills
            .push(skill(name, Origin::Folder, &parts, on, trust));
    }
    let commands = files.session_dir.join(COMMANDS);
    for (name, bytes) in own_commands(&kept.join(OWN_COMMANDS), writable, &mut given.left_out) {
        let part = Part {
            path: name,
            runs: false,
            bytes,
        };
        copy(&commands, &[part])?;
    }

    // The user's own first: of two skills with one name pi keeps the first.
    given.arguments.push("--no-skills".to_owned());
    for folder in [own, folder] {
        if folder.is_dir() {
            given
                .arguments
                .extend(["--skill".to_owned(), text(&folder)?]);
        }
    }
    given.arguments.push("--no-prompt-templates".to_owned());
    if commands.is_dir() {
        given
            .arguments
            .extend(["--prompt-template".to_owned(), text(&commands)?]);
    }
    Ok(given)
}

fn text(path: &Path) -> io::Result<String> {
    let text = path.to_str().map(str::to_owned);
    text.ok_or_else(|| io::Error::other(format!("{} is not UTF-8", path.display())))
}

fn skill(name: String, origin: Origin, parts: &[Part], given: bool, trust: Trust) -> Skill {
    // The user knows their own. One of the workspace is read before it is confirmed.
    let shown = origin == Origin::Folder;
    let head = parts.iter().find(|part| part.path == HEAD);
    let text = head
        .filter(|_| shown)
        .map(|part| String::from_utf8_lossy(&part.bytes));
    let others = parts.iter().filter(|part| shown && part.path != HEAD);
    Skill {
        name: Text::new(&name),
        origin,
        text: Text::new(text.as_deref().unwrap_or_default()),
        others: others.map(|part| Text::new(&part.path)).collect(),
        hash: Text::new(&hash(parts)),
        given,
        trust,
    }
}

/// Of the names, what is in the files and whether they can be run. `parts` are sorted.
fn hash(parts: &[Part]) -> String {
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

/// Writes the files below `to`, which only this user reads.
fn copy(to: &Path, parts: &[Part]) -> io::Result<()> {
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
type Why = String;

/// The entries of a folder of the user's own, by name, without the hidden ones. Nothing if there is
/// no folder.
fn entries(folder: &Path, left_out: &mut Vec<Text>) -> Vec<(String, PathBuf)> {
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
fn mine(path: &Path, writable: &[PathBuf]) -> Result<PathBuf, Why> {
    let real = fs::canonicalize(path).map_err(|error| error.to_string())?;
    let within = writable.iter().any(|writable| {
        let writable = fs::canonicalize(writable);
        writable.is_ok_and(|writable| real.starts_with(&writable) || writable.starts_with(&real))
    });
    if within {
        return Err("에이전트가 쓸 수 있는 곳을 가리켜 주지 않았습니다".to_owned());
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
        let read = mine(&path, writable).and_then(|real| {
            if skills.len() == MOST_SKILLS {
                return Err(format!("스킬은 {MOST_SKILLS}개까지만 줍니다"));
            }
            let mut parts = Vec::new();
            let mut notes = Vec::new();
            walk(&real, "", MOST_DEPTH, &mut parts, &mut notes)?;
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

fn named(skill: &str, why: &str) -> Text {
    Text::new(&format!("스킬 {skill}: {why}"))
}

/// All files below a folder of the user's own, without the hidden ones, `node_modules` and links.
fn walk(
    folder: &Path,
    below: &str,
    depth: usize,
    parts: &mut Vec<Part>,
    notes: &mut Vec<String>,
) -> Result<(), Why> {
    let problem = |error: io::Error| format!("읽지 못했습니다: {error}");
    for entry in fs::read_dir(folder).map_err(problem)? {
        let entry = entry.map_err(problem)?;
        let name = entry.file_name();
        let name = name.to_str().ok_or("이름이 글이 아닌 파일이 있습니다")?;
        if name.starts_with('.') || name == "node_modules" {
            continue;
        }
        let path = format!("{below}{name}");
        let kind = entry.file_type().map_err(problem)?;
        if kind.is_symlink() {
            notes.push(format!("{path}는 link라 주지 않았습니다"));
        } else if kind.is_dir() {
            let depth = depth.checked_sub(1).ok_or_else(too_deep)?;
            walk(&entry.path(), &format!("{path}/"), depth, parts, notes)?;
        } else if kind.is_file() {
            if parts.len() == MOST_FILES {
                return Err(too_many());
            }
            let (runs, bytes) = read(&entry.path(), MOST_BYTES).map_err(problem)?;
            parts.push(Part { path, runs, bytes });
        }
    }
    Ok(())
}

fn too_deep() -> Why {
    format!("폴더가 {MOST_DEPTH}단보다 깊어 주지 않았습니다")
}

fn too_large() -> Why {
    "파일이 모두 1 MiB보다 커서 주지 않았습니다".to_owned()
}

fn too_many() -> Why {
    format!("파일이 {MOST_FILES}개보다 많아 주지 않았습니다")
}

/// A plain file: whether it can be run, and its bytes, one more than `most` of them at most.
fn read(path: &Path, most: usize) -> io::Result<(bool, Vec<u8>)> {
    let file = fs::File::open(path)?;
    let about = file.metadata()?;
    if !about.is_file() {
        return Err(io::Error::other("일반 파일이 아닙니다"));
    }
    let mut bytes = Vec::new();
    file.take(most as u64 + 1).read_to_end(&mut bytes)?;
    let mode = std::os::unix::fs::PermissionsExt::mode(&about.permissions());
    Ok((mode & 0o111 != 0, bytes))
}

/// Sorts them, and holds them against the limits.
fn checked(parts: &mut [Part]) -> Result<(), Why> {
    parts.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    let head = parts.iter().find(|part| part.path == HEAD);
    let head = head.ok_or_else(|| format!("{HEAD}가 없습니다"))?;
    if head.bytes.len() > MOST_TEXT {
        return Err(format!("{HEAD}가 64 KiB보다 커서 주지 않았습니다"));
    }
    let all: usize = parts.iter().map(|part| part.bytes.len()).sum();
    if all > MOST_BYTES {
        return Err(too_large());
    }
    Ok(())
}

fn folder_skills(files: &Files, left_out: &mut Vec<Text>) -> Vec<(String, Vec<Part>)> {
    // Without one there is nothing to start a program for.
    if fs::symlink_metadata(files.workspace.join(FOLDER_SKILLS)).is_err() {
        return Vec::new();
    }
    let until = Instant::now() + READ_TIME;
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
        if kind != Kind::Folder {
            left_out.push(named(name, "link라 읽지 않았습니다"));
        } else if skills.len() == MOST_SKILLS {
            let why = format!("스킬은 {MOST_SKILLS}개까지만 봅니다");
            left_out.push(named(name, &why));
        } else {
            skills.push(Listing {
                name: name.to_owned(),
                start: format!("{}/", path.as_str()),
                level: vec![path],
                found: Vec::new(),
                notes: Vec::new(),
            });
        }
    }
    // One program for each level of all of them and one for their files, however many there are.
    list(files, &mut skills, left_out, until);
    let mut all = 0;
    skills.retain(|skill| {
        let count = skill.found.len();
        let why = if count > MOST_FILES {
            too_many()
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

/// One skill of the workspace while it is read.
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
}

/// Finds the files of the skills, level by level. One over a limit is taken out, and said.
fn list(files: &Files, skills: &mut Vec<Listing>, left_out: &mut Vec<Text>, until: Instant) {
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
                _ if depth == MOST_DEPTH => Err(too_deep()),
                folders if folders > MOST_FILES => Err(too_many()),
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
    for (path, kind) in entries_of(folder)? {
        let name = name_of(&path);
        if name.starts_with('.') || name == "node_modules" {
            continue;
        }
        match kind {
            Kind::Folder => skill.level.push(path),
            Kind::File => skill.found.push(path),
            Kind::Link | Kind::Other => {
                let below = path.as_str().strip_prefix(&skill.start).unwrap_or_default();
                let note = format!("{below}는 일반 파일이 아니라 주지 않았습니다");
                skill.notes.push(note);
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
        let states = states.map_err(|error| match error.kind() {
            io::ErrorKind::FileTooLarge => too_large(),
            _ => format!("읽지 못했습니다: {error}"),
        });
        match states.and_then(|states| parts_of(&skill, states)) {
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

fn parts_of(skill: &Listing, states: Vec<Result<State, String>>) -> Result<Vec<Part>, Why> {
    let mut parts = Vec::new();
    for (path, state) in skill.found.iter().zip(states) {
        let below = path.as_str().strip_prefix(&skill.start).unwrap_or_default();
        let state = state.map_err(|why| format!("{below}: {why}"))?;
        let (mode, bytes) = state.ok_or_else(|| format!("{below}: 지금은 없습니다"))?;
        parts.push(Part {
            path: below.to_owned(),
            runs: mode & 0o111 != 0,
            bytes,
        });
    }
    checked(&mut parts)?;
    Ok(parts)
}

fn name_of(path: &FilePath) -> &str {
    path.as_str().rsplit('/').next().unwrap_or_default()
}

fn entries_of(folder: Result<Folder, Text>) -> Result<Vec<(FilePath, Kind)>, Why> {
    let folder = folder.map_err(|why| why.as_str().to_owned())?;
    if folder.left_out > 0 {
        return Err(too_many());
    }
    let entries = folder.entries.into_iter();
    Ok(entries.map(|entry| (entry.path, entry.kind)).collect())
}

/// What is in these folders of the workspace.
fn listed(
    files: &Files,
    folders: &[FilePath],
    until: Instant,
) -> Result<Vec<(FilePath, Kind)>, Why> {
    let patience = until.saturating_duration_since(Instant::now());
    let mut all = Vec::new();
    for (_, folder) in files.folders(folders, patience)? {
        all.extend(entries_of(folder)?);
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
        let read = mine(&path, writable).and_then(|real| {
            // pi takes the name of the file, and a command is written as one word.
            if command.is_empty() || command.contains(char::is_whitespace) {
                return Err("이름에 빈칸이 있어 주지 않았습니다".to_owned());
            }
            if commands.len() == MOST_COMMANDS {
                return Err(format!("명령은 {MOST_COMMANDS}개까지만 줍니다"));
            }
            let (_, bytes) = read(&real, MOST_TEXT).map_err(|error| error.to_string())?;
            if bytes.len() > MOST_TEXT {
                return Err("64 KiB보다 커서 주지 않았습니다".to_owned());
            }
            Ok(bytes)
        });
        match read {
            Ok(bytes) => commands.push((name, bytes)),
            Err(why) => left_out.push(Text::new(&format!("명령 {command}: {why}"))),
        }
    }
    commands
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
        assert!(left_out[1].contains("key는 link"), "{left_out:?}");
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
        write(&skills.join("size/data"), &"x".repeat(MOST_BYTES));
        for file in 0..MOST_FILES {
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
            let start = format!("스킬 {name}: ");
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
