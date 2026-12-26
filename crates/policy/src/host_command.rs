//! One program run outside the sandbox: read, found and judged before anyone is asked.
//!
//! The request comes from inside the sandbox and is taken for hostile. It names a program and
//! its arguments, never a path and never a line for a shell. The program is looked up on the
//! host's `PATH`, and nothing is run that code in the sandbox could have written or could
//! exchange later. What cannot be judged is refused.
//!
//! The caller observes the disk and this module decides. [`SearchPath`] is the host's `PATH`
//! without the directories that the sandbox reaches, [`Request::find`] looks there, and only
//! the [`HostCommand`] that comes out can be asked about.
//!
//! ```
//! use piecrust_policy::host_command::{Directory, File, Reach, Request, SearchPath};
//! # use piecrust_policy::{Policy, path::PathFlavor};
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! # let policy = Policy::parse("", PathFlavor::MacOs, |_| None).map_err(|e| format!("{e:?}"))?;
//! let body = br#"{"program":"docker","arguments":["version"],"directory":"workspace"}"#;
//! let request = Request::parse(body)?;
//!
//! let reach = Reach::new(&policy, "/work/project", &[]).map_err(|e| format!("{e:?}"))?;
//! let own_place = |directory: &str| Some(vec![directory.to_owned()]);
//! let entries = ["/work/project/bin", "", "bin", "/usr/local/bin"];
//! let path = SearchPath::new(entries, &reach, own_place);
//! assert_eq!(path.entries(), ["/usr/local/bin"]);
//!
//! let look = |file: &str| {
//!     (file == "/usr/local/bin/docker").then(|| File {
//!         places: vec![file.to_owned(), "/Applications/Docker.app/docker".to_owned()],
//!         head: b"\xcf\xfa\xed\xfe".to_vec(),
//!     })
//! };
//! let no_link = |argument: &str| Some(vec![format!("/work/project/{argument}")]);
//! let command = request.find(&path, &reach, look, no_link)?;
//! // Every field goes on the screen.
//! assert_eq!(command.program(), "/usr/local/bin/docker");
//! assert_eq!(command.real(), "/Applications/Docker.app/docker");
//! assert_eq!(command.arguments(), ["version"]);
//! assert_eq!(command.directory(), Directory::Workspace);
//! assert!(command.ways_out().is_empty());
//! # Ok(()) }
//! ```
//!
//! # What an approved command still does not say
//!
//! - **What it does.** It has every right of the user. The files it reads in the workspace may
//!   be written by the agent, also while it runs, and a program may run what they say.
//!   [`HostCommand::runs_code`] knows a few that do, and is no limit.
//! - **Which files it opens.** A [`WayOut`] is an argument that leads out of the workspace
//!   through a link. Not seen are paths in any other form (`-ofile`, `@file`, `a:b`, a line for
//!   a shell), links below a directory that is named, links that code in the sandbox makes after
//!   the last look, and whatever a program opens by itself.
//! - **Which program a program chooses.** rustup, asdf and mise pick another one by what lies
//!   in the working directory, and `sh`, `python` or `xcrun` run what their arguments name.
//!   Refusing the names of such programs would only look like a limit.
//! - **That git is not called.** `git`, `gh`, `hub` and `glab` are refused where they would
//!   read the workspace's git settings. That is advice for the agent: any other program can
//!   call git there.

use std::fmt;

use crate::approval::SIZE_LIMIT;
use crate::display::DisplayText;
use crate::file::Policy;
use crate::llm::{Json, parse, quote};
use crate::path::{PathError, PathFlavor, ResolvedPath};

/// Nobody reads more before a yes.
pub const MAX_ARGUMENTS: usize = 256;
/// As much of a file as [`File::head`] holds. No system reads a longer `#!` line.
pub const HEAD: usize = 512;
/// A script whose interpreter is a script, and so on. More is refused.
const MAX_PROGRAMS: usize = 4;

/// Shells, interpreters and build tools: they run what they find in files, and the files are
/// the agent's. There are more, so nothing is concluded about a name that is not here.
const RUNNERS: &[&str] = &[
    "sh",
    "bash",
    "zsh",
    "dash",
    "ksh",
    "fish",
    "csh",
    "tcsh",
    "env",
    "xcrun",
    "python",
    "node",
    "deno",
    "bun",
    "ruby",
    "perl",
    "php",
    "osascript",
    "make",
    "gmake",
    "cmake",
    "ninja",
    "just",
    "bazel",
    "gradle",
    "mvn",
    "xcodebuild",
    "swift",
    "cargo",
    "go",
    "dotnet",
    "npm",
    "npx",
    "pnpm",
    "yarn",
    "pip",
    "uv",
    "poetry",
    "rake",
    "bundle",
    "composer",
];

/// What code in the sandbox asked for. Nothing has been looked up yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    name: String,
    arguments: Vec<String>,
    directory: Directory,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Directory {
    /// The root of the workspace.
    Workspace,
    /// An empty directory that the session process makes for this one run, outside the sandbox.
    Empty,
}

/// One program, to be run once outside the sandbox.
///
/// Every field can be shown exactly as it is: drawing it safely changes nothing. Only an
/// argument can hold line breaks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostCommand {
    program: String,
    real: String,
    arguments: Vec<String>,
    directory: Directory,
    ways_out: Vec<WayOut>,
}

/// An argument that names a file through a link which code in the sandbox can make, and the
/// file is not in the workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WayOut {
    /// Counted from 1.
    pub argument: usize,
    /// Where it leads, whether anything is there or not.
    pub real: String,
}

/// Where code in the sandbox can write.
#[derive(Debug, Clone)]
pub struct Reach {
    workspace: String,
    roots: Vec<ResolvedPath>,
    flavor: PathFlavor,
}

/// The directories of the host's `PATH` in which a program may be looked for.
#[derive(Debug, Clone)]
pub struct SearchPath(Vec<String>);

/// What the disk has under one path, as the caller found it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    /// Where each symlink on the way lies, and last where the file itself lies. Whoever can
    /// write one of these places decides what runs. Each is resolved: absolute, and with no
    /// symlink above its last name.
    pub places: Vec<String>,
    /// The first [`HEAD`] bytes, or all of a shorter file.
    pub head: Vec<u8>,
}

/// Why nobody is asked about a command. The words are for the agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// Not one JSON object with exactly the three fields.
    NotUnderstood,
    TooLong,
    TooManyArguments,
    /// The program is not a plain name.
    Name,
    /// The argument with this number, counted from 1, would not look on a screen as it is.
    Argument(usize),
    /// git belongs inside the sandbox.
    Git,
    /// It calls git in its working directory, which was to be the workspace.
    CallsGit(String),
    NotFound(String),
    /// Code in the sandbox can write the program, or a link or interpreter that leads to it.
    Reachable(String),
    /// A script or no program at all, and what would run it cannot be told.
    Interpreter(String),
    /// The path of the program would not look on a screen as it is.
    Unshowable(String),
    /// Where the argument with this number leads cannot be told, or not be shown as it is.
    WayOut(usize),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotUnderstood => f.write_str(
                "a host command is one JSON object with `program`, `arguments` (a list of \
                 strings) and `directory` (`workspace` or `empty`), and nothing else",
            ),
            Self::TooLong => write!(f, "a host command may have {SIZE_LIMIT} bytes at most"),
            Self::TooManyArguments => {
                write!(
                    f,
                    "a host command may have {MAX_ARGUMENTS} arguments at most"
                )
            }
            Self::Name => f.write_str(
                "the program must be a plain name that is looked up on the host's PATH: no \
                 path, no shell command line and no arguments in it",
            ),
            Self::Argument(number) => write!(
                f,
                "argument {number} cannot be shown to the user exactly as it is. Leave out tabs, \
                 control characters, invisible characters, emoji variants and lines over 4096 \
                 characters",
            ),
            Self::Git => f.write_str(
                "git does not run on the host, because the workspace's git settings would run \
                 there too. Run git inside the sandbox",
            ),
            Self::CallsGit(name) => write!(
                f,
                "{name} calls git in its working directory, and git does not run on the host in \
                 the workspace. Ask again with the directory `empty`, and name the repository \
                 and the branch in the arguments (`gh`: --repo and --head)",
            ),
            Self::NotFound(name) => write!(
                f,
                "there is no {name} on the host's PATH, apart from places that the sandbox can \
                 write",
            ),
            Self::Reachable(name) => write!(
                f,
                "{name} on the host, or a link or interpreter that it needs, lies where the \
                 sandbox can write, so it does not run outside",
            ),
            Self::Interpreter(name) => write!(
                f,
                "{name} on the host is a script or no program at all, and its first line does \
                 not say plainly which program runs it",
            ),
            Self::Unshowable(name) => write!(
                f,
                "the path of {name} on the host cannot be shown to the user exactly as it is",
            ),
            Self::WayOut(number) => write!(
                f,
                "argument {number} names a path with links that cannot be followed to an end, or \
                 the end cannot be shown to the user exactly as it is",
            ),
        }
    }
}

impl std::error::Error for Refusal {}

impl Request {
    /// Reads the body of a request: `{"program": …, "arguments": […], "directory": …}`.
    pub fn parse(body: &[u8]) -> Result<Self, Refusal> {
        if body.len() > SIZE_LIMIT {
            return Err(Refusal::TooLong);
        }
        let text = std::str::from_utf8(body).map_err(|_| Refusal::NotUnderstood)?;
        let Ok(Json::Object(members)) = parse(text) else {
            return Err(Refusal::NotUnderstood);
        };
        let (mut program, mut arguments, mut directory) = (None, None, None);
        for (name, value) in members {
            match (name.as_str(), value) {
                ("program", Json::Text(name)) => program = Some(name),
                ("arguments", Json::List(items)) => arguments = Some(texts(items)?),
                ("directory", Json::Text(word)) => directory = Directory::parse(&word),
                _ => return Err(Refusal::NotUnderstood),
            }
        }
        let (Some(name), Some(arguments), Some(directory)) = (program, arguments, directory) else {
            return Err(Refusal::NotUnderstood);
        };

        if !is_name(&name) {
            return Err(Refusal::Name);
        }
        // Some file systems do not tell `GIT` from `git`.
        let is = |other: &&str| name.eq_ignore_ascii_case(other);
        if is(&"git") {
            return Err(Refusal::Git);
        }
        if directory == Directory::Workspace && ["gh", "hub", "glab"].iter().any(is) {
            return Err(Refusal::CallsGit(name));
        }
        showable(&arguments)?;
        Ok(Self {
            name,
            arguments,
            directory,
        })
    }

    pub fn directory(&self) -> Directory {
        self.directory
    }

    /// Finds the program: the first of its name on `path`. `look` answers with the file under a
    /// path if it is one that this user can execute.
    ///
    /// If that one may not run, no other of its name is taken. Of a script, what runs it is
    /// found and judged in the same way.
    ///
    /// `follow` gets a path as an argument names it, which is relative to where the command will
    /// run. It answers as [`File::places`] describes, also if nothing is there: then the last is
    /// where it would be. `None` if that cannot be told.
    pub fn find(
        &self,
        path: &SearchPath,
        reach: &Reach,
        look: impl Fn(&str) -> Option<File>,
        follow: impl Fn(&str) -> Option<Vec<String>>,
    ) -> Result<HostCommand, Refusal> {
        let name = &self.name;
        let (program, file) = path
            .find(name, &look)
            .ok_or_else(|| Refusal::NotFound(name.clone()))?;
        let real = file.places.last().cloned().unwrap_or_default();

        let mut file = file;
        // Whether the kernel has to start this one to run a script. macOS does not start a script
        // for that, and hands the first one to a shell instead. What `env` starts is new again.
        let mut runs_a_script = false;
        for _ in 0..MAX_PROGRAMS {
            if !reach.spares_all(&file.places) {
                return Err(Refusal::Reachable(name.clone()));
            }
            let interpreter = Interpreter::of(&file.head, reach.flavor);
            let next = match interpreter {
                Interpreter::None => {
                    let command = HostCommand {
                        program,
                        real,
                        arguments: self.arguments.clone(),
                        directory: self.directory,
                        ways_out: self.ways_out(reach, follow)?,
                    };
                    let command = Some(command).filter(HostCommand::is_showable);
                    return command.ok_or_else(|| Refusal::Unshowable(name.clone()));
                }
                _ if runs_a_script && reach.flavor == PathFlavor::MacOs => None,
                Interpreter::At(interpreter) => {
                    runs_a_script = true;
                    look(interpreter)
                }
                Interpreter::OnPath(env, interpreter) => {
                    runs_a_script = false;
                    // The file that looks for the interpreter runs as well.
                    let env = look(env).ok_or_else(|| Refusal::Interpreter(name.clone()))?;
                    if !reach.spares_all(&env.places) {
                        return Err(Refusal::Reachable(name.clone()));
                    }
                    let native = Interpreter::of(&env.head, reach.flavor);
                    let found = path.find(interpreter, &look).map(|(_, file)| file);
                    found.filter(|_| matches!(native, Interpreter::None))
                }
                Interpreter::Unclear => None,
            };
            file = next.ok_or_else(|| Refusal::Interpreter(name.clone()))?;
        }
        Err(Refusal::Interpreter(name.clone()))
    }

    /// Takes every argument for a path, and what comes after its first `=`.
    fn ways_out(
        &self,
        reach: &Reach,
        follow: impl Fn(&str) -> Option<Vec<String>>,
    ) -> Result<Vec<WayOut>, Refusal> {
        let mut ways_out = Vec::new();
        for (before, text) in self.arguments.iter().enumerate() {
            let argument = before + 1;
            let value = text.split_once('=').map(|(_, value)| value);
            for path in [text.as_str()].into_iter().chain(value) {
                let places = follow(path).ok_or(Refusal::WayOut(argument))?;
                let (real, links) = places.split_last().ok_or(Refusal::WayOut(argument))?;
                if reach.is_in_workspace(real) || links.iter().all(|link| reach.fixes(link)) {
                    continue;
                }
                if !is_line(real) {
                    return Err(Refusal::WayOut(argument));
                }
                let real = real.clone();
                let way = WayOut { argument, real };
                // Both readings of an argument can lead to the same place.
                if !ways_out.contains(&way) {
                    ways_out.push(way);
                }
            }
        }
        Ok(ways_out)
    }
}

/// What the beginning of a file says about who runs it.
enum Interpreter<'a> {
    /// The system runs it by itself.
    None,
    At(&'a str),
    /// `env`, the first, looks for the second on `PATH`.
    OnPath(&'a str, &'a str),
    Unclear,
}

impl<'a> Interpreter<'a> {
    fn of(head: &'a [u8], flavor: PathFlavor) -> Self {
        // How a program begins, how much of a script the kernel reads, and whether a comment
        // ends its line too.
        let (programs, read, comments): (&[&[u8]], _, _) = match flavor {
            // For one processor with 64 bits, and for several.
            PathFlavor::MacOs => (&[b"\xcf\xfa\xed\xfe", b"\xca\xfe\xba\xbe"], HEAD, true),
            PathFlavor::Linux => (&[b"\x7fELF"], 256, false),
            // Nothing runs there yet.
            PathFlavor::Windows => (&[], 0, false),
        };
        if programs.iter().any(|start| head.starts_with(start)) {
            return Self::None;
        }
        // Whatever else has no such line is run by a shell.
        let head = head.get(..read).unwrap_or(head);
        let Some(line) = head.strip_prefix(b"#!") else {
            return Self::Unclear;
        };
        // A line that is cut off could go on with anything.
        let ends = |&byte: &u8| byte == b'\n' || (comments && byte == b'#');
        let Some(end) = line.iter().position(ends) else {
            return Self::Unclear;
        };
        let Some(Ok(line)) = line.get(..end).map(std::str::from_utf8) else {
            return Self::Unclear;
        };
        let mut words = line.split([' ', '\t']).filter(|word| !word.is_empty());
        // A relative one would be looked for in the working directory.
        let Some(program) = words.next().filter(|word| word.starts_with('/')) else {
            return Self::Unclear;
        };
        let rest: Vec<&str> = words.collect();
        if program.ends_with("/env") {
            return match *rest.as_slice() {
                [name] if is_name(name) => Self::OnPath(program, name),
                // An option, a variable, a path or a line to split.
                _ => Self::Unclear,
            };
        }
        // Options are for the interpreter. Anything else could be one more thing that it runs.
        let is_option = |word: &&str| word.starts_with('-') && !word.contains('/');
        if rest.iter().all(is_option) {
            Self::At(program)
        } else {
            Self::Unclear
        }
    }
}

impl HostCommand {
    /// Whether no screen would have to change anything in it.
    fn is_showable(&self) -> bool {
        let mut lines = [&self.program, &self.real]
            .into_iter()
            .chain(self.ways_out.iter().map(|way| &way.real));
        lines.all(|line| is_line(line)) && showable(&self.arguments).is_ok()
    }

    /// The path that was found on `PATH`: what the program is told its name is.
    pub fn program(&self) -> &str {
        &self.program
    }

    /// Where the file lies that runs, with every symlink followed. Show it if it is not
    /// [`program`](Self::program).
    pub fn real(&self) -> &str {
        &self.real
    }

    pub fn arguments(&self) -> &[String] {
        &self.arguments
    }

    pub fn directory(&self) -> Directory {
        self.directory
    }

    /// The arguments that lead out of the workspace without saying so. Show each. The module
    /// says which are not found.
    pub fn ways_out(&self) -> &[WayOut] {
        &self.ways_out
    }

    /// Whether this is one of the well-known programs that run code out of files, whatever their
    /// arguments say.
    pub fn runs_code(&self) -> bool {
        let is_runner = |path: &String| {
            let name = path.rsplit('/').next().unwrap_or_default();
            // `python3.12`
            let version = |c: char| c.is_ascii_digit() || matches!(c, '.' | '-');
            let name = name.trim_end_matches(version);
            RUNNERS
                .iter()
                .any(|runner| runner.eq_ignore_ascii_case(name))
        };
        is_runner(&self.program) || is_runner(&self.real)
    }

    /// Every field, for the journal. [`ways_out`](Self::ways_out) is not one: it is about the disk
    /// when the user was asked, and nobody approves a command that an earlier process asked about.
    pub fn fields(&self) -> Vec<String> {
        let mut fields = vec![
            self.directory.word().to_owned(),
            self.program.clone(),
            self.real.clone(),
        ];
        fields.extend(self.arguments.iter().cloned());
        fields
    }

    /// What [`fields`](Self::fields) wrote. `None` for anything else.
    ///
    /// It is for showing what an earlier session process did or may have done. To run it again
    /// takes a new request, which finds the program again.
    pub fn from_fields(fields: &[&str]) -> Option<Self> {
        let [directory, program, real, ref arguments @ ..] = *fields else {
            return None;
        };
        let command = Self {
            program: program.to_owned(),
            real: real.to_owned(),
            arguments: arguments.iter().map(|&text| text.to_owned()).collect(),
            directory: Directory::parse(directory)?,
            ways_out: Vec::new(),
        };
        Some(command).filter(Self::is_showable)
    }
}

impl Directory {
    fn word(self) -> &'static str {
        match self {
            Self::Workspace => "workspace",
            Self::Empty => "empty",
        }
    }

    fn parse(word: &str) -> Option<Self> {
        [Self::Workspace, Self::Empty]
            .into_iter()
            .find(|directory| directory.word() == word)
    }
}

impl Reach {
    /// The workspace, the write paths of the policy, and `own`: the git directory and the session
    /// directory. Each is resolved.
    pub fn new(policy: &Policy, workspace: &str, own: &[&str]) -> Result<Self, PathError> {
        let flavor = policy.flavor();
        let mut roots: Vec<ResolvedPath> = policy.write_paths().iter().cloned().collect();
        for path in own.iter().chain([&workspace]) {
            roots.push(ResolvedPath::parse(flavor, path)?);
        }
        let workspace = workspace.to_owned();
        Ok(Self {
            workspace,
            roots,
            flavor,
        })
    }

    /// Whether it is certain that code in the sandbox can neither write to this resolved path
    /// nor replace it.
    pub fn spares(&self, place: &str) -> bool {
        ResolvedPath::parse(self.flavor, place).is_ok_and(|place| {
            let apart = |root: &ResolvedPath| !place.is_under(root) && !root.is_under(&place);
            self.roots.iter().all(apart)
        })
    }

    /// Whether code in the sandbox can certainly not decide where this link leads.
    fn fixes(&self, link: &str) -> bool {
        // Of the names that `ResolvedPath` does not take, these are part of macOS.
        let of_the_system = ["/etc", "/tmp", "/var"].contains(&link);
        (of_the_system && self.flavor == PathFlavor::MacOs) || self.spares(link)
    }

    /// Whether this resolved path is spelled like one of the workspace. A path that is only
    /// spelled differently is taken for one outside.
    fn is_in_workspace(&self, place: &str) -> bool {
        let below = place.strip_prefix(self.workspace.as_str());
        below.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    }

    fn spares_all(&self, places: &[String]) -> bool {
        !places.is_empty() && places.iter().all(|place| self.spares(place))
    }
}

impl SearchPath {
    /// What is left of the host's `PATH`. `places` answers for a directory as [`File::places`]
    /// describes, and with `None` if it is not there.
    ///
    /// Left out is what is relative or empty, because it depends on the working directory, and
    /// what code in the sandbox can write. A command gets this list as its `PATH`.
    pub fn new<'a>(
        entries: impl IntoIterator<Item = &'a str>,
        reach: &Reach,
        places: impl Fn(&str) -> Option<Vec<String>>,
    ) -> Self {
        let outside = |entry: &&str| {
            entry.starts_with('/')
                && is_line(entry)
                && places(entry).is_some_and(|places| reach.spares_all(&places))
        };
        let entries = entries.into_iter().filter(outside);
        Self(entries.map(str::to_owned).collect())
    }

    pub fn entries(&self) -> &[String] {
        &self.0
    }

    fn find(&self, name: &str, look: impl Fn(&str) -> Option<File>) -> Option<(String, File)> {
        self.0.iter().find_map(|entry| {
            let path = format!("{}/{name}", entry.trim_end_matches('/'));
            look(&path).map(|file| (path, file))
        })
    }
}

/// What the sandbox hears in the end: `{"failed": …, "text": "…"}`. The text is for the model.
pub fn answer(failed: bool, text: &str) -> String {
    let mut body = format!("{{\"failed\":{failed},\"text\":");
    quote(text, &mut body);
    body.push('}');
    body
}

/// A name that no program can take for a path, an option or a variable.
fn is_name(name: &str) -> bool {
    let plain = |c: char| c.is_ascii_graphic() && !matches!(c, '/' | '\\' | '=');
    !name.is_empty()
        && name.len() <= 255
        && name.chars().all(plain)
        && !name.starts_with('-')
        && !matches!(name, "." | "..")
}

/// One line that is drawn exactly as it is.
pub(crate) fn is_line(text: &str) -> bool {
    !text.contains('\n') && DisplayText::verbatim(text).is_some()
}

fn showable(arguments: &[String]) -> Result<(), Refusal> {
    if arguments.len() > MAX_ARGUMENTS {
        return Err(Refusal::TooManyArguments);
    }
    let changed = |argument: &String| DisplayText::verbatim(argument).is_none();
    match arguments.iter().position(changed) {
        Some(before) => Err(Refusal::Argument(before + 1)),
        None => Ok(()),
    }
}

fn texts(items: Vec<Json<'_>>) -> Result<Vec<String>, Refusal> {
    let text = |item| match item {
        Json::Text(text) => Ok(text),
        Json::Null | Json::Bool(_) | Json::Number(_) | Json::List(_) | Json::Object(_) => {
            Err(Refusal::NotUnderstood)
        }
    };
    items.into_iter().map(text).collect()
}
