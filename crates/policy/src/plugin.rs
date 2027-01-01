//! What a plugin of Claude Code brings (ADR 0018): skills, commands, hooks and local MCP servers,
//! out of the files of its folder. What is not used is named with the reason. Nothing here runs
//! anything, and what the user is shown is the very value that a session gets.
//!
//! A `plugin.json` at the top, as Agent Plugins has it, gives its name and the folder `skills`.

use std::collections::BTreeMap;
use std::fmt;

use crate::display::{DisplayText, quoted};
use crate::hooks::{Hook, Hooks, NotHooks};
use crate::llm::{Json, parse as json};
use crate::mcp::{self, MAX_SERVERS};

const MANIFEST: &str = ".claude-plugin/plugin.json";
const AGENT_MANIFEST: &str = "plugin.json";
const HEAD: &str = "SKILL.md";
const HOOKS: &str = "hooks/hooks.json";
const SERVERS: &str = ".mcp.json";
/// Bytes of a `SKILL.md` or a command: the model may get all of it.
pub const MAX_TEXT: usize = 64 << 10;
const MAX_NAME: usize = 64;
const MAX_VERSION: usize = 64;
const MAX_PARTS: usize = 64;
/// Parts that are not used and named one by one. Nobody reads more, and a list can have any number.
pub const MAX_LEFT: usize = 256;

/// What of the manifest changes nothing of what the plugin does.
const ONLY_WORDS: &[&str] = &[
    "$schema",
    "author",
    "defaultEnabled",
    "description",
    "displayName",
    "documentationUrl",
    "engines",
    "homepage",
    "icon",
    "keywords",
    "license",
    "metadata",
    "name",
    "privacyPolicyUrl",
    "repository",
    "supportUrl",
    "termsOfServiceUrl",
    "version",
];
/// Where a plugin has what is not used here, by the first part of the path.
const NOT_HERE: &[&str] = &[
    ".lsp.json",
    "agents",
    "bin",
    "monitors",
    "output-styles",
    "themes",
    "workflows",
];
/// What stands for a path in the words of a plugin.
const ROOT: &str = "${CLAUDE_PLUGIN_ROOT}";
const DATA: &str = "${CLAUDE_PLUGIN_DATA}";
const PROJECT: &str = "${CLAUDE_PROJECT_DIR}";

/// The files by their path below the folder, with `/` between the parts.
pub type Files<'a> = BTreeMap<&'a str, &'a [u8]>;

/// The name of a plugin: `[a-z0-9]+([._-][a-z0-9]+)*`, at most 64. It is the name of a folder, and
/// no two of them look the same.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Name(String);

impl Name {
    pub fn parse(text: &str) -> Option<Self> {
        let plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
        let mut parts = text.split(['.', '_', '-']);
        let named = parts.all(|part| !part.is_empty() && part.bytes().all(plain));
        // The hooks of the user call themselves so to the model.
        (named && text.len() <= MAX_NAME && text != "mine").then(|| Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plugin {
    pub name: Name,
    pub version: Option<String>,
    pub skills: Vec<Skill>,
    pub commands: Vec<Command>,
    pub hooks: Vec<Hook>,
    pub servers: Vec<Server>,
    /// One sentence for each part that is not used.
    pub unused: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skill {
    /// As the model gets it.
    pub name: String,
    /// Its folder. Empty if that is the plugin itself.
    pub folder: String,
}

impl Skill {
    /// The path of its `SKILL.md`.
    pub fn head(&self) -> String {
        below(&self.folder, HEAD)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    pub name: String,
    pub path: String,
}

/// A program that pi starts inside the sandbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Server {
    pub name: mcp::Name,
    /// As written. [`filled`] puts the paths in.
    pub command: Vec<String>,
}

impl Server {
    /// What runs, every part in quotes, as no shell takes it apart.
    pub fn shown(&self) -> String {
        let parts: Vec<String> = self.command.iter().map(|part| quoted(part)).collect();
        parts.join(" ")
    }
}

/// Where the paths of a plugin lead inside.
#[derive(Debug, Clone, Copy)]
pub struct Paths<'a> {
    pub root: &'a str,
    pub data: &'a str,
    pub project: &'a str,
}

/// Puts the paths into words of a plugin. What comes out is not read again.
pub fn filled(words: &str, paths: Paths<'_>) -> String {
    let mut filled = String::with_capacity(words.len());
    let mut rest = words;
    while let Some(at) = rest.find("${") {
        let (before, from) = rest.split_at(at);
        filled.push_str(before);
        let known = [
            (ROOT, paths.root),
            (DATA, paths.data),
            (PROJECT, paths.project),
        ];
        let found = known
            .iter()
            .find_map(|(name, path)| Some((from.strip_prefix(name)?, *path)));
        // Another one stays as it is.
        let (after, put) = found.unwrap_or((from.strip_prefix("${").unwrap_or_default(), "${"));
        filled.push_str(put);
        rest = after;
    }
    filled.push_str(rest);
    filled
}

/// Why a folder is no plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotPlugin {
    /// The manifest is no JSON object.
    Manifest(&'static str),
    Name(String),
    /// Neither a manifest nor anything where a plugin has it.
    Nothing,
}

impl fmt::Display for NotPlugin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Manifest(file) => write!(f, "{file}을 읽을 수 없습니다. JSON 객체여야 합니다"),
            Self::Name(name) => write!(
                f,
                "플러그인 이름 {}: 소문자와 숫자를 '-', '_', '.' 하나로 이어 {MAX_NAME}자 안이어야 \
                 합니다. 'mine'은 쓸 수 없습니다",
                quoted(name)
            ),
            Self::Nothing => f.write_str(
                "플러그인이 아닙니다. .claude-plugin/plugin.json도 skills, commands, \
                 hooks/hooks.json, .mcp.json도 없습니다",
            ),
        }
    }
}

/// Reads a plugin. `folder` is the name of its folder, which counts if it does not say its own.
pub fn read(files: &Files<'_>, folder: &str) -> Result<Plugin, NotPlugin> {
    let manifest = |path: &'static str| {
        let Some(bytes) = files.get(path) else {
            return Ok(None);
        };
        let read = text_of(bytes).and_then(|text| json(text).ok());
        let object = read.filter(|json| matches!(json, Json::Object(_)));
        object.map(Some).ok_or(NotPlugin::Manifest(path))
    };
    let own = manifest(MANIFEST)?;
    let agent = match own {
        Some(_) => None,
        None => manifest(AGENT_MANIFEST)?,
    };
    let of_agents = agent.is_some();
    let manifest = own.or(agent);

    let name = match manifest.as_ref().map(|manifest| manifest.member("name")) {
        Some(Some(Json::Text(name))) => name,
        Some(_) => "",
        None => folder,
    };
    let name = Name::parse(name).ok_or_else(|| NotPlugin::Name(name.to_owned()))?;
    let mut reader = Reader {
        files,
        plugin: Plugin {
            name,
            version: None,
            skills: Vec::new(),
            commands: Vec::new(),
            hooks: Vec::new(),
            servers: Vec::new(),
            unused: Vec::new(),
        },
        hooks: Hooks::default(),
        unnamed: 0,
    };
    let empty = Json::Object(Vec::new());
    let fields = manifest.as_ref().unwrap_or(&empty);
    reader.version(fields);
    if of_agents {
        reader.skills(None);
        reader.leave_of_agents();
    } else {
        reader.fields(fields);
        reader.skills(fields.member("skills"));
        reader.commands(fields.member("commands"));
        reader.hooks(fields.member("hooks"));
        reader.servers(fields.member("mcpServers"));
        reader.leave_the_rest();
    }
    let hooks = std::mem::take(&mut reader.hooks);
    for unused in &hooks.unused {
        reader.say(format!("훅 {unused}"));
    }
    let Reader {
        mut plugin,
        unnamed,
        ..
    } = reader;
    if unnamed > 0 {
        let more = format!("그 밖에 {unnamed}개도 쓰지 않습니다");
        plugin.unused.push(more);
    }
    plugin.hooks = hooks.hooks;
    let nothing = plugin.skills.is_empty()
        && plugin.commands.is_empty()
        && plugin.hooks.is_empty()
        && plugin.servers.is_empty()
        && plugin.unused.is_empty();
    if manifest.is_none() && nothing {
        return Err(NotPlugin::Nothing);
    }
    Ok(plugin)
}

struct Reader<'a> {
    files: &'a Files<'a>,
    plugin: Plugin,
    hooks: Hooks,
    /// What is not used beyond [`MAX_LEFT`].
    unnamed: usize,
}

impl Reader<'_> {
    fn leave(&mut self, what: &str, why: impl fmt::Display) {
        self.say(format!("{}: {why}", quoted(what)));
    }

    /// Names one part that is not used, or counts it.
    fn say(&mut self, sentence: String) {
        if self.plugin.unused.len() < MAX_LEFT {
            self.plugin.unused.push(sentence);
        } else {
            self.unnamed += 1;
        }
    }

    fn version(&mut self, manifest: &Json<'_>) {
        match manifest.member("version") {
            None => {}
            Some(Json::Text(version))
                if version.len() <= MAX_VERSION && !version.contains('\n') && shows(version) =>
            {
                self.plugin.version = Some(version.clone());
            }
            Some(_) => self.leave("version", "그대로 보일 수 있는 짧은 글이 아닙니다"),
        }
    }

    /// Names the fields that are not used.
    fn fields(&mut self, manifest: &Json<'_>) {
        for (field, _) in members(manifest) {
            let read = ["skills", "commands", "hooks", "mcpServers"];
            if !read.contains(&field.as_str()) && !ONLY_WORDS.contains(&field.as_str()) {
                self.leave(field, "plugin.json의 이 칸은 쓰지 않습니다");
            }
        }
    }

    fn leave_the_rest(&mut self) {
        for part in NOT_HERE {
            if self.there(part) {
                self.leave(part, "PieCrust가 쓰지 않는 종류입니다");
            }
        }
    }

    fn leave_of_agents(&mut self) {
        let mut rest = NOT_HERE.to_vec();
        rest.extend(["commands", "hooks", "hooks.json", "mcp.json", SERVERS]);
        for part in rest {
            if self.there(part) {
                self.leave(part, "이 형식의 플러그인에서는 스킬만 씁니다");
            }
        }
    }

    /// Whether there is a file of this path, or a folder with one.
    fn there(&self, path: &str) -> bool {
        self.files.contains_key(path) || self.inside(path).next().is_some()
    }

    /// The files in this folder and below, by the path from there.
    fn inside<'b>(&'b self, folder: &'b str) -> impl Iterator<Item = &'b str> {
        let paths = self.files.keys();
        paths.filter_map(move |path| match folder {
            "" => Some(*path),
            _ => path.strip_prefix(folder)?.strip_prefix('/'),
        })
    }

    /// The paths of a field, below the folder. One that leads out of it is left.
    fn paths(&mut self, field: &str, value: Option<&Json<'_>>) -> Vec<String> {
        let each = match value {
            None => return Vec::new(),
            Some(Json::List(items)) => items.iter().collect(),
            Some(value) => vec![value],
        };
        let mut paths = Vec::new();
        for one in each {
            match one {
                Json::Text(path) => match below_the_folder(path) {
                    Some(path) => paths.push(path),
                    None => self.leave(
                        path,
                        format_args!("{field}의 경로는 './'로 시작해 이 폴더 안을 가리켜야 합니다"),
                    ),
                },
                Json::Null | Json::Bool(_) | Json::Number(_) | Json::List(_) | Json::Object(_) => {
                    self.leave(field, "경로로 적은 것만 씁니다")
                }
            }
        }
        paths
    }

    fn skills(&mut self, declared: Option<&Json<'_>>) {
        let mut folders = vec!["skills".to_owned()];
        if declared.is_none() && !self.there("skills") {
            // A plugin can be one skill.
            folders.push(String::new());
        }
        let extra = self.paths("skills", declared);
        for folder in &extra {
            if !self.there(folder) {
                self.leave(folder, "skills에 적힌 폴더가 없습니다");
            }
        }
        let only_itself = declared.is_none();
        folders.extend(extra);
        for folder in folders {
            if self.files.contains_key(below(&folder, HEAD).as_str()) {
                self.skill(folder);
            } else if !(folder.is_empty() && only_itself) {
                let heads = self.inside(&folder).filter_map(|path| {
                    let (name, head) = path.split_once('/')?;
                    (head == HEAD).then(|| below(&folder, name))
                });
                let heads: Vec<String> = heads.collect();
                for folder in heads {
                    self.skill(folder);
                }
            }
        }
    }

    fn skill(&mut self, folder: String) {
        if self.plugin.skills.iter().any(|it| it.folder == folder) {
            return;
        }
        let head = below(&folder, HEAD);
        let text = self.files.get(head.as_str());
        let text = match text.map_or(Err("없습니다"), |bytes| for_the_model(bytes)) {
            Ok(text) => text,
            Err(why) => return self.leave(&head, why),
        };
        let of_folder = match folder.rsplit('/').next() {
            Some(name) if !name.is_empty() => name,
            _ => self.plugin.name.as_str(),
        };
        let name = name_of_skill(text, of_folder);
        if !shows(&name) || name.contains('\n') {
            return self.leave(&head, "이름에 그대로 보일 수 없는 글자가 있습니다");
        }
        self.plugin.skills.push(Skill { name, folder });
    }

    fn commands(&mut self, declared: Option<&Json<'_>>) {
        let places = match declared {
            None => vec!["commands".to_owned()],
            Some(_) => {
                if self.there("commands") {
                    let listed = "plugin.json의 commands가 가리키는 것만 씁니다";
                    self.leave("commands", listed);
                }
                self.paths("commands", declared)
            }
        };
        for place in places {
            if self.files.contains_key(place.as_str()) {
                self.command(place);
                continue;
            }
            let found: Vec<String> = self
                .inside(&place)
                .filter(|path| path.ends_with(".md"))
                .map(|path| below(&place, path))
                .collect();
            if found.is_empty() && declared.is_some() {
                self.leave(&place, "commands에 적힌 것이 없습니다");
            }
            for path in found {
                if path.rsplit_once('/').map_or("", |(folder, _)| folder) == place {
                    self.command(path);
                } else {
                    self.leave(&path, "폴더 안의 폴더에 든 명령은 쓰지 않습니다");
                }
            }
        }
    }

    fn command(&mut self, path: String) {
        if self.plugin.commands.iter().any(|it| it.path == path) {
            return;
        }
        let file = path.rsplit('/').next().unwrap_or_default();
        let name = file.strip_suffix(".md").unwrap_or_default().to_owned();
        let named = !name.is_empty() && !name.contains(char::is_whitespace) && shows(&name);
        let text = self.files.get(path.as_str());
        let read = text.map_or(Err("없습니다"), |bytes| for_the_model(bytes));
        match read {
            _ if !named => self.leave(&path, "명령의 이름은 빈칸이 없는 <이름>.md여야 합니다"),
            Err(why) => self.leave(&path, why),
            Ok(_) => self.plugin.commands.push(Command { name, path }),
        }
    }

    fn hooks(&mut self, declared: Option<&Json<'_>>) {
        let mut read = Vec::new();
        if self.files.contains_key(HOOKS) {
            read.push(HOOKS.to_owned());
            self.hook_file(HOOKS);
        }
        for (one, path) in self.mixed("hooks", declared) {
            match path {
                Some(path) if read.contains(&path) => {}
                Some(path) => {
                    self.hook_file(&path);
                    read.push(path);
                }
                None => {
                    if let Err(why) = self.hooks.add(one) {
                        self.leave("plugin.json의 hooks", why);
                    }
                }
            }
        }
    }

    fn hook_file(&mut self, path: &str) {
        let text = self.files.get(path).and_then(|bytes| text_of(bytes));
        let list = text.and_then(|text| json(text).ok());
        if let Some(Json::Object(fields)) = &list {
            for (field, _) in fields {
                if !matches!(field.as_str(), "hooks" | "description" | "$schema") {
                    self.leave(path, format!("{} 칸을 따르지 못합니다", quoted(field)));
                }
            }
        }
        let events = list.as_ref().and_then(|list| list.member("hooks"));
        let added = events.ok_or(NotHooks).and_then(|it| self.hooks.add(it));
        if let Err(why) = added {
            self.leave(path, why);
        }
    }

    /// The values of a field that takes files and what could stand in them: those that stand there
    /// themselves, and the paths of the others.
    fn mixed<'j, 'a>(
        &mut self,
        field: &str,
        declared: Option<&'j Json<'a>>,
    ) -> Vec<(&'j Json<'a>, Option<String>)> {
        let each: Vec<&Json<'a>> = match declared {
            None => Vec::new(),
            Some(Json::List(items)) => items.iter().collect(),
            Some(one) => vec![one],
        };
        let mut found = Vec::new();
        for one in each {
            if matches!(one, Json::Object(_)) {
                found.push((one, None));
            } else if let Some(path) = self.paths(field, Some(one)).pop() {
                found.push((one, Some(path)));
            }
        }
        found
    }

    fn servers(&mut self, declared: Option<&Json<'_>>) {
        if self.files.contains_key(SERVERS) {
            self.server_file(SERVERS);
        }
        for (one, path) in self.mixed("mcpServers", declared) {
            match path {
                Some(path) if path == SERVERS => {}
                Some(path) => self.server_file(&path),
                None => self.server_list(one),
            }
        }
    }

    fn server_file(&mut self, path: &str) {
        let text = self.files.get(path).and_then(|bytes| text_of(bytes));
        match text.and_then(|text| json(text).ok()) {
            Some(ref list @ Json::Object(ref fields)) => {
                if let Some(wrapped) = list.member("mcpServers") {
                    if !matches!(wrapped, Json::Object(_)) {
                        self.leave(path, "mcpServers가 JSON 객체가 아닙니다");
                        return;
                    }
                    for (field, _) in fields {
                        if field != "mcpServers" {
                            self.leave(path, format!("{} 칸을 따르지 못합니다", quoted(field)));
                        }
                    }
                    self.server_list(wrapped);
                } else {
                    self.server_list(list);
                }
            }
            _ => self.leave(path, "MCP 서버의 목록이 없거나 JSON 객체가 아닙니다"),
        }
    }

    fn server_list(&mut self, list: &Json<'_>) {
        for (name, server) in members(list) {
            match server_of(name, server) {
                Err(why) => self.leave_server(name, why),
                Ok(server) => {
                    // The later one of two with a name counts.
                    self.plugin.servers.retain(|it| it.name != server.name);
                    if self.plugin.servers.len() == MAX_SERVERS {
                        let why = format!("서버는 {MAX_SERVERS}개까지만 씁니다");
                        self.leave_server(name, why);
                    } else {
                        self.plugin.servers.push(server);
                    }
                }
            }
        }
    }

    fn leave_server(&mut self, name: &str, why: String) {
        self.say(format!("MCP 서버 {}: {why}", quoted(name)));
    }
}

fn server_of(name: &str, server: &Json<'_>) -> Result<Server, String> {
    let known = mcp::Name::parse(name)
        .ok_or_else(|| "이름은 소문자와 숫자를 '-' 하나로 이어 32자 안이어야 합니다".to_owned())?;
    if let Some(Json::Text(url)) = server.member("url") {
        return Err(format!(
            "원격 서버는 플러그인에서 쓰지 않습니다. 쓰려면 mcp.toml에 직접 적으세요: {}",
            quoted(url)
        ));
    }
    let mut command = None;
    let mut arguments = Vec::new();
    for (field, value) in members(server) {
        let wrong = || format!("{} 칸의 값이 틀렸습니다", quoted(field));
        match (field.as_str(), value) {
            ("type", Json::Text(kind)) if kind == "stdio" => {}
            ("env", Json::Object(each)) if each.is_empty() => {}
            ("env", _) => {
                return Err(
                    "환경 변수(env)가 필요한 서버는 쓰지 않습니다. 비밀은 샌드박스에 \
                            넣지 않습니다"
                        .to_owned(),
                );
            }
            ("command", Json::Text(program)) if !program.is_empty() => {
                command = Some(program.clone());
            }
            ("args", Json::List(items)) => {
                for item in items {
                    let Json::Text(argument) = item else {
                        return Err(wrong());
                    };
                    arguments.push(argument.clone());
                }
            }
            ("command" | "args" | "type", _) => return Err(wrong()),
            _ => return Err(format!("{} 칸을 따르지 못합니다", quoted(field))),
        }
    }
    let program = command.ok_or("command가 없습니다")?;
    let parts: Vec<String> = std::iter::once(program).chain(arguments).collect();
    if parts.iter().any(|part| part.starts_with('~')) {
        return Err("'~'는 홈 폴더로 읽지 않습니다".to_owned());
    }
    let nothing = Paths {
        root: "",
        data: "",
        project: "",
    };
    if parts
        .iter()
        .any(|part| filled(part, nothing).contains("${"))
    {
        return Err("여기에 없는 변수를 씁니다".to_owned());
    }
    let server = Server {
        name: known,
        command: parts,
    };
    if server.command.len() > MAX_PARTS || !shows(&server.shown()) {
        return Err("명령이 너무 길어 그대로 보일 수 없습니다".to_owned());
    }
    if !server.command.iter().all(|part| shows(part)) {
        return Err("명령에 그대로 보일 수 없는 글자가 있습니다".to_owned());
    }
    Ok(server)
}

fn members<'j, 'a>(json: &'j Json<'a>) -> &'j [(String, Json<'a>)] {
    match json {
        Json::Object(members) => members,
        Json::Null | Json::Bool(_) | Json::Number(_) | Json::Text(_) | Json::List(_) => &[],
    }
}

fn below(folder: &str, name: &str) -> String {
    if folder.is_empty() {
        name.to_owned()
    } else {
        format!("{folder}/{name}")
    }
}

/// A path as a manifest writes it, below the folder. `None` if it may lead out of it.
fn below_the_folder(path: &str) -> Option<String> {
    let path = if path == "." { "./" } else { path };
    let rest = path.strip_prefix("./")?;
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    let part = |part: &str| !matches!(part, "" | "." | "..") && !part.contains('\\');
    (rest.is_empty() || rest.split('/').all(part)).then(|| rest.to_owned())
}

fn text_of(bytes: &[u8]) -> Option<&str> {
    let text = std::str::from_utf8(bytes).ok()?;
    Some(text.strip_prefix('\u{feff}').unwrap_or(text))
}

/// What the model may get as a whole, and the user can read as a whole.
fn for_the_model(bytes: &[u8]) -> Result<&str, &'static str> {
    if bytes.len() > MAX_TEXT {
        return Err("64 KiB보다 커서 쓰지 않습니다");
    }
    let text = text_of(bytes).filter(|text| !text.contains('\0'));
    text.ok_or("글이 아니라 쓰지 않습니다")
}

/// The name that the head of a `SKILL.md` gives, or that of its folder. pi reads all of YAML there. A
/// name that is written in another way is only not seen here, and of two skills with one name pi
/// keeps the first, so none takes the place of one of the user's own.
pub fn name_of_skill(text: &str, folder: &str) -> String {
    named(text).unwrap_or_else(|| folder.to_owned())
}

fn named(text: &str) -> Option<String> {
    let mut lines = text.lines();
    lines.next().filter(|line| line.trim_end() == "---")?;
    let mut head = lines.take_while(|line| line.trim_end() != "---");
    let name = head.find_map(|line| line.strip_prefix("name:"))?.trim();
    let unquoted = ['"', '\'']
        .iter()
        .find_map(|quote| name.strip_prefix(*quote)?.strip_suffix(*quote));
    let name = unquoted.unwrap_or(name);
    (!name.is_empty()).then(|| name.to_owned())
}

fn shows(text: &str) -> bool {
    DisplayText::verbatim(text).is_some()
}
