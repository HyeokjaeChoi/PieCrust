//! Starts the untrusted program inside one OS sandbox, and ends everything in it. Starts an
//! approved host command outside of it, and ends that too: [`process_tree`].
//! The only crate with `unsafe`: all of it is in `os.rs`.
//!
//! macOS confines with Seatbelt. Linux and Windows compile and refuse every start.
//!
//! # For the session process
//!
//! ```no_run
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! # use piecrust_policy::{Policy, path::PathFlavor};
//! # let (inputs, text): (piecrust_sandbox::Inputs, &str) = todo!();
//! piecrust_sandbox::harden_process()?; // first thing in `main`
//! // The policy's paths are compared with the disk here, by `on_disk`.
//! let policy = Policy::parse(text, PathFlavor::MacOs, piecrust_sandbox::on_disk).map_err(|error| format!("{error:?}"))?;
//! // ... make the session directory, start the proxy listening on `inputs.proxy_port` ...
//! let cleared = piecrust_sandbox::clear(&inputs, &policy).map_err(|refusal| refusal.to_string())?;
//! let mut running = cleared.spawn("/path/to/pi".as_ref(), &["--mode", "rpc"], &[("PI_OFFLINE", "1")])?;
//! let (stdin, stdout, stderr) = (running.stdin.take(), running.stdout.take(), running.stderr.take());
//! // ... talk over the three pipes ...
//! let ended = running.end()?; // kills what is left inside
//! # Ok(()) }
//! ```
//!
//! [`clear`] resolves the paths on disk, runs a probe (`piecrust-inside try`) inside a fresh
//! sandbox built from the same rules, and asks `policy::launch::decide`. Nothing else makes a
//! [`Cleared`], and a `Cleared` starts one program. [`check`] is the part of it that starts
//! nothing, for a caller that wants to know before it goes on.
//!
//! The program runs under `piecrust-inside watch`, the first process in the sandbox. When the
//! program exits, when [`Running::end`] is called or `Running` is dropped, and when the session
//! process dies (even by SIGKILL), the watcher kills every process it may signal. Seatbelt lets
//! it signal exactly the processes of its own sandbox, so descendants that left the process
//! group or session die too. Code that kills or stops the watcher first survives:
//! [`Ended::SurvivorsPossible`].
//!
//! # What the caller must provide
//!
//! - `session_dir` holds `ro/` (injected settings, read-only inside), `agent/`, `home/` (`HOME`)
//!   and `tmp/` (`TMPDIR`). The probe fails without `ro/` and `tmp/`. `ro/bin` is the first
//!   place in `PATH`.
//! - git inside works on a git directory in `session_dir` that borrows the host's objects. The
//!   caller makes it and puts a `git` into `ro/bin` that uses it. The rules do not know it: a
//!   program that asks the workspace's own `.git` finds no repository there.
//! - `state_dir` (policy file, approvals, locks, token) and `run_dir` (the directories of all
//!   sessions) lie outside the workspace, the session directory, the git directory and the
//!   policy's paths, and hold none of them but the session directory.
//! - No program (PieCrust's own, `pi`, `node`, `developer_dir`) lies in a place that the
//!   sandbox writes, or around one.
//! - The policy was read with [`on_disk`] as its resolver, so that every path in it is spelled
//!   as the disk spells it, with no symlink in it. [`clear`] does not compare them again.
//! - Every `read_paths` and `write_paths` entry is on disk; [`clear`] refuses and names the one
//!   that is not. A denied path may be absent: its rules are kept, and nothing inside can make
//!   that path or a directory that is missing above it, so whatever appears there is denied.
//! - The proxy listens on `proxy_port` before [`clear`]; no other port of the session process
//!   is in the policy's `loopback_ports`.
//! - Every descriptor of the session process is close-on-exec (std's default).
//! - After [`Ended::SurvivorsPossible`], close the proxy and never reuse its port or token.
//!
//! # What still gets through
//!
//! - What git has stored, in the objects of the host: every version of a file that was committed or
//!   staged, a tracked `.env` and a stash included. git inside needs them.
//! - The settings of repositories, and `.env` files, in the policy's `read_paths` and
//!   `write_paths`: the user has listed those places.
//! - A disk that is not APFS and mounted below the workspace: only the workspace itself, the
//!   session directory and the write paths are looked at.
//! - A hard link to a denied file that was made before the session, under a name the sandbox
//!   may read: the rules know paths, not files.
//! - A bare repository in a folder below the workspace or in a write path: it runs code when the
//!   user calls git in that folder. `piecrust-boundary` disarms those below the workspace once the
//!   session is over.
//! - Code that kills the watcher lives on, confined: it keeps the workspace and the policy's
//!   `loopback_ports`. So does code that stops the watcher: the session process then kills the
//!   watcher, and if that process is dead too, the watcher stays stopped. macOS has no public
//!   call that finds the processes of a sandbox from outside.
//!
//! # What does not work inside
//!
//! No `.git` can be made in any place that the sandbox writes: `git init`, `git clone`, `git
//! worktree add`, git dependencies of package managers and tests that make repositories fail,
//! `TMPDIR` included. git does not work in other repositories below the workspace, submodules
//! included: their settings can hold a token and are closed.

use std::fmt;
use std::io;
use std::num::NonZeroU16;
use std::path::{Path, PathBuf};

#[cfg(target_os = "macos")]
mod inside;
#[cfg(target_os = "macos")]
#[expect(unsafe_code, reason = "calls the OS to confine and end processes")]
mod os;
pub mod process_tree;
#[cfg(target_os = "macos")]
mod profile;
#[cfg(target_os = "macos")]
mod reader;
#[cfg(target_os = "macos")]
mod remove;
#[cfg(target_os = "macos")]
mod start;
#[cfg(not(target_os = "macos"))]
mod unsupported;
#[cfg(target_os = "macos")]
mod writer;

#[cfg(target_os = "macos")]
pub use inside::inside;
#[cfg(target_os = "macos")]
pub use remove::remove;
#[cfg(target_os = "macos")]
pub use start::{
    Cleared, Running, check, clear, harden_process, read_files, read_repository, refusal_without,
    write_files,
};
#[cfg(not(target_os = "macos"))]
pub use unsupported::{
    Cleared, Running, check, clear, harden_process, inside, read_files, read_repository,
    refusal_without, remove, write_files,
};

/// The resolver for `Policy::parse`: the path as the disk has it, every symlink followed and
/// every name in the case and form it is stored in. Of a path that is not there, the part that
/// is there is resolved and the rest kept as listed. `None` when the disk cannot say, as for a
/// link to nowhere: it would lead to wherever its target appears.
pub fn on_disk(listed: &str) -> Option<String> {
    let listed = Path::new(listed);
    let mut there = listed;
    // A link to nowhere is there, and the search stops at it.
    while let Err(error) = there.symlink_metadata() {
        if error.kind() != io::ErrorKind::NotFound {
            return None;
        }
        there = there.parent()?;
    }
    let rest = listed.strip_prefix(there).ok()?;
    let mut resolved = std::fs::canonicalize(there).ok()?;
    if !rest.as_os_str().is_empty() {
        resolved.push(rest);
    }
    resolved.into_os_string().into_string().ok()
}

/// Where things are. [`clear`] resolves every path on disk but `git_dir`, `submodules` and
/// `socket`; the others must exist.
#[derive(Debug, Clone)]
pub struct Inputs {
    pub workspace: PathBuf,
    /// The common git directory: `<workspace>/.git`, or the main repository's for a linked
    /// worktree. Resolved by whoever judged that this is the workspace's: [`clear`] refuses if
    /// it has become another. `<workspace>/.git`, with the workspace resolved, if there is none.
    pub git_dir: PathBuf,
    /// The `.git` of each submodule that is checked out, resolved up to that name. git
    /// inside does not see them.
    pub submodules: Vec<PathBuf>,
    pub session_dir: PathBuf,
    pub state_dir: PathBuf,
    /// Where the directories of all sessions and the sockets of the UIs lie.
    pub run_dir: PathBuf,
    /// The pi copy.
    pub pi: PathBuf,
    /// The node installation; its `bin` goes on `PATH`. Its `bin`, `lib`, `include` and `share`
    /// can be read.
    pub node: PathBuf,
    /// Xcode or the command line tools: git and the compilers.
    pub developer_dir: PathBuf,
    /// `piecrust-inside`.
    pub helper: PathBuf,
    /// Every other PieCrust executable that takes part.
    pub executables: Vec<PathBuf>,
    /// Where a UI connects. Only its length is judged.
    pub socket: PathBuf,
    pub proxy_port: NonZeroU16,
}

/// What [`read_repository`] lets git read.
#[derive(Debug)]
pub struct Reading<'a> {
    /// The session's git directory. Code inside may have changed anything in it.
    pub git_dir: &'a Path,
    /// The files that git compares, if it is to see any.
    pub work: Option<Work<'a>>,
    /// The object stores of the host that it borrows from.
    pub stores: &'a [PathBuf],
    /// As in [`Inputs`].
    pub developer_dir: &'a Path,
    pub helper: &'a Path,
}

/// A workspace that git may read, without its `.env` files and the settings of the repositories in
/// it.
#[derive(Debug)]
pub struct Work<'a> {
    pub root: &'a Path,
    /// What the policy denies in it, relative to it.
    pub denied: &'a [String],
    /// Whether git sees the repositories in it. If not, nothing in a `.git` can be read.
    pub repositories: bool,
}

/// How much of a file [`read_files`] hands out, in bytes.
pub const MAX_FILE: usize = 1024 * 1024;
/// How many entries of one folder it names.
pub const MAX_ENTRIES: usize = 2000;

/// Bytes of a file that [`write_files`] changes, and that `read whole` hands out.
pub const MAX_CHANGED: usize = 16 << 20;

/// A file as `read whole` hands it out and [`write_files`] takes it: its permission bits and its
/// content, or `None` where there is none.
pub type State = Option<(u32, Vec<u8>)>;

/// `a` and NUL for no file. Otherwise `f`, the bits in octal, NUL, the length, NUL and the bytes.
pub fn encode_state(state: &State) -> Vec<u8> {
    let Some((mode, bytes)) = state else {
        return b"a\0".to_vec();
    };
    let mut encoded = format!("f{mode:o}\0{}\0", bytes.len()).into_bytes();
    encoded.extend_from_slice(bytes);
    encoded
}

/// What [`write_files`] is told about one file: its path below the workspace and a NUL, what it
/// has to be now, and what it is to become. The path holds no NUL, as no name on disk does.
pub fn encode_change(path: &str, expected: &State, new: &State) -> Vec<u8> {
    let mut encoded = [path.as_bytes(), b"\0"].concat();
    encoded.extend(encode_state(expected));
    encoded.extend(encode_state(new));
    encoded
}

/// The state at the beginning of these bytes, and the rest of them.
pub fn decode_state(bytes: &[u8]) -> Option<(State, &[u8])> {
    let word = |bytes| -> Option<(&str, &[u8])> {
        let bytes: &[u8] = bytes;
        let end = bytes.iter().position(|byte| *byte == 0)?;
        let (word, rest) = bytes.split_at_checked(end)?;
        Some((std::str::from_utf8(word).ok()?, rest.get(1..)?))
    };
    let (first, rest) = word(bytes)?;
    if first == "a" {
        return Some((None, rest));
    }
    let mode = u32::from_str_radix(first.strip_prefix('f')?, 8).ok()?;
    let (length, rest) = word(rest)?;
    let (content, rest) = rest.split_at_checked(length.parse().ok()?)?;
    Some((Some((mode, content.to_vec())), rest))
}

/// Why no session starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// This operating system has no sandbox yet.
    Unsupported,
    /// A path of [`Inputs`] is not on disk or is not UTF-8.
    Unresolved(PathBuf),
    /// The probe did not run to its end inside a sandbox. Holds how it ended and what it wrote
    /// to stderr.
    NoSandbox(String),
    /// `.git` leads to another place than when the caller judged it.
    GitDirMoved(PathBuf),
    /// The workspace has no `.git` and holds a file `HEAD`. With a few more files from inside,
    /// git on the host would take it for a repository, and run what its `config` says.
    RepositoryInWorkspace(PathBuf),
    /// A place that the sandbox writes lies on a disk of this kind. The rules compare names, and
    /// were checked only where nothing but `.git` in some case of letters is `.git`.
    FileSystem(PathBuf, String),
    Launch(piecrust_policy::launch::Refusal),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported => f.write_str(
                "이 운영체제에는 아직 PieCrust의 샌드박스가 없어 세션을 시작하지 않습니다",
            ),
            Self::Unresolved(path) => {
                write!(
                    f,
                    "{}이 디스크에 없거나 이름이 UTF-8이 아닙니다",
                    path.display()
                )
            }
            Self::NoSandbox(said) => write!(f, "샌드박스를 시험하지 못했습니다: {said}"),
            Self::GitDirMoved(git_dir) => write!(
                f,
                "세션을 시작하는 동안 {}이 바뀌었습니다. 다시 시작하세요",
                git_dir.display()
            ),
            Self::RepositoryInWorkspace(head) => write!(
                f,
                "{} 때문에 git이 워크스페이스 자체를 저장소로 볼 수 있습니다. 이름을 바꾸세요",
                head.display()
            ),
            Self::FileSystem(place, kind) => write!(
                f,
                "{}이 있는 디스크의 형식이 {kind}입니다. 거기서는 안의 코드가 PieCrust 모르게 \
                 저장소를 만들 수 있습니다. APFS 디스크로 옮기세요",
                place.display()
            ),
            Self::Launch(refusal) => write!(f, "세션을 시작할 수 없습니다: {refusal}"),
        }
    }
}

/// What dies inside when the program has come to rest: see [`Running::settle`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Settle {
    /// Nothing. The program came to rest by itself.
    Nothing,
    /// What was not there the last time that it came to rest. The user stopped a run.
    New,
    /// Everything that is not in the program's own session. The user stopped the program while it
    /// said that it rests.
    All,
}

/// How a session ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// Nothing is left inside. Holds the program's exit code, or 128 plus the signal that
    /// ended it. A program that never started ends like this too, and stderr says why: 127 if
    /// it could not be started, 78 if the watcher refused, 65 or 71 if `sandbox-exec` did.
    Exited(i32),
    /// The watcher was killed or stopped, so processes may be left. They stay confined.
    SurvivorsPossible,
}

/// One part of the sandbox's rules. The probe must notice the loss of each.
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleGroup {
    Process,
    ProcessArguments,
    System,
    PolicyRead,
    Writable,
    PolicyWrite,
    Injected,
    Git,
    DotEnv,
    Proxy,
    LoopbackPorts,
    UserLookup,
    Semaphores,
    FileEvents,
    PolicyDenied,
}

impl RuleGroup {
    /// In the order the rules are written: the last rule that matches wins.
    pub const ALL: [Self; 15] = [
        Self::Process,
        Self::ProcessArguments,
        Self::System,
        Self::PolicyRead,
        Self::Writable,
        Self::PolicyWrite,
        Self::Injected,
        Self::Git,
        Self::DotEnv,
        Self::Proxy,
        Self::LoopbackPorts,
        Self::UserLookup,
        Self::Semaphores,
        Self::FileEvents,
        Self::PolicyDenied,
    ];
}
