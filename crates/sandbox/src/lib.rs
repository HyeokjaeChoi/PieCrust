//! Starts the untrusted program inside one OS sandbox, and ends everything in it. Starts an
//! approved host command outside of it, and ends that too: [`process_tree`].
//! The only crate with `unsafe`: all of it is in `os.rs`.
//!
//! macOS confines with Seatbelt, Linux with `bwrap` and a system call filter. WSL2 is Linux. Windows itself compiles and refuses every start.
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
//! [`clear`] resolves the paths on disk, runs a probe (`piecrust-inside try`) inside a sandbox
//! built from the same rules, and asks `policy::launch::decide`. Nothing else makes a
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
//! # On Linux
//!
//! - The sandbox has its own processes, network and root directory. What it cannot see it cannot
//!   touch: beside the system's `/usr` and `/etc` only the paths of [`Inputs`] and the policy
//!   are in it, under the names they have outside.
//! - `piecrust-inside watch` is the first process inside. No signal from inside reaches it, and
//!   the kernel ends every other process with it. [`Ended::SurvivorsPossible`] means that `bwrap`
//!   was killed: by somebody else, or by [`Running::end`] when the end took over ten seconds.
//! - The probe runs in the sandbox that the program gets. [`Cleared`] holds it, and has compared
//!   its mounts with what was asked for. So nothing that a session beside this one moves in the
//!   workspace meanwhile opens anything: the start is refused, or the move comes too late.
//! - The way out: `piecrust-inside` listens on `proxy_port` and the policy's `loopback_ports`
//!   on 127.0.0.1 inside and passes connections on through Unix sockets.
//! - Inside, `.git` is the session's own git directory (below). A session without one finds a
//!   closed `.git`. If the workspace has none, an empty folder `.git` stays behind. git ignores
//!   it, and it keeps the name taken.
//! - The `.git` of a repository below the workspace is closed. A submodule that is not checked out
//!   can be read and not changed.
//! - A denied path must be there if the sandbox can see its place. Only what is there can be
//!   covered.
//! - Code inside can use neither io_uring, vsock, the session keyring, bpf and a few more, nor
//!   make a user namespace or a file or folder with the set-user-ID or set-group-ID bit.
//! - Root gets no session, and neither does a workspace or write path on a disk that is none
//!   of ext4, btrfs, xfs, f2fs, ZFS, tmpfs and overlayfs. In WSL that shuts out `/mnt/c`.
//! - Every folder above something that is closed or fixed stays in its place: above a `.env`
//!   file, a socket, a repository or a denied path in the workspace or a write path, and above a
//!   workspace in a write path. Code inside can neither move nor remove such a folder. For the
//!   kernel it is a disk of its own, so a rename or a hard link into it or out of it fails: `mv`
//!   copies instead, `git mv` and programs that only rename give up.
//! - A session has at most 8192 processes and threads (from kernel 5.14 on), 2 GiB in `/tmp`,
//!   2 GiB in `/dev/shm` and 256 MiB beside pi's settings. Memory, the disk and the number of
//!   watched files have no limit of the session's own.
//!
//! # What the caller must provide
//!
//! - `session_dir` holds `ro/` (injected settings, read-only inside), `agent/`, `home/` (`HOME`)
//!   and `tmp/` (`TMPDIR`). The probe fails without `ro/` and `tmp/`. `ro/bin` is the first
//!   place in `PATH`.
//! - git inside works on a git directory in `session_dir` that borrows the host's objects. The
//!   caller makes it, and puts a `git` into `ro/bin` that knows it. On macOS the rules do not: a
//!   program that asks the workspace's own `.git` finds no repository there. On Linux it is
//!   `git/`, takes the place of the workspace's `.git`, and borrows from `HOST_OBJECTS`. The
//!   session has no git if it is not there.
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
//! - Every descriptor of the session process is close-on-exec (std's default). Linux marks them
//!   itself.
//! - After [`Ended::SurvivorsPossible`], close the proxy and never reuse its port or token.
//!
//! # What still gets through
//!
//! - What git has stored, in the objects of the host: every version of a file that was committed or
//!   staged, a tracked `.env` and a stash included. git inside needs them.
//! - The settings of repositories, and `.env` files, in the policy's `read_paths` and
//!   `write_paths`: the user has listed those places.
//! - macOS: a disk that is not APFS and mounted below the workspace: only the workspace itself, the
//!   session directory and the write paths are looked at.
//! - A hard link to a denied file that was made before the session, under a name the sandbox
//!   may read: the rules know paths, not files.
//! - A bare repository in a folder below the workspace or in a write path: it runs code when the
//!   user calls git in that folder. `piecrust-boundary` disarms those below the workspace once the
//!   session is over.
//! - macOS: code that kills the watcher lives on, confined: it keeps the workspace and the
//!   policy's `loopback_ports`. So does code that stops the watcher: the session process then
//!   kills the watcher, and if that process is dead too, the watcher stays stopped. macOS has no
//!   public call that finds the processes of a sandbox from outside.
//! - Linux: any new repository in the workspace, because mounts cannot forbid a `.git`. Once the
//!   user has run `git add` on its folder, git on the host obeys its settings, and at once if the
//!   folder is that of a submodule which was not there, or of one in another submodule. In a
//!   workspace without a repository of its own the parts of a bare one can lie beside the files,
//!   and then `git status` is enough. `piecrust-boundary` disarms all of them once the session is
//!   over.
//! - Linux: `.env` files, sockets and repositories below the workspace that appear on the host
//!   after the start, and a `.env` or a `.git` that is replaced there, are open inside. A disk that
//!   is mounted on the host after the start, in a folder that the sandbox sees, can also be written
//!   inside, even where the folder is read-only.
//! - Linux: everything in `/etc` and `/usr` that this user may read.
//!
//! # What does not work inside on macOS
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
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
#[expect(unsafe_code, reason = "calls the OS to confine and end processes")]
mod os;
#[cfg(target_os = "linux")]
#[path = "linux/os.rs"]
#[expect(unsafe_code, reason = "calls the OS to confine and end processes")]
mod os;
pub mod process_tree;
#[cfg(target_os = "macos")]
mod profile;
#[cfg(target_os = "macos")]
mod remove;
#[cfg(target_os = "macos")]
mod start;
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod unsupported;

#[cfg(target_os = "macos")]
pub use inside::inside;
/// For `OpenOptions::custom_flags`. Their values differ between the processors that Linux runs on.
#[cfg(target_os = "linux")]
pub use libc::{O_DIRECTORY, O_NOFOLLOW, O_NONBLOCK};
#[cfg(target_os = "linux")]
pub use linux::{
    Cleared, HOST_OBJECTS, RuleGroup, Running, check, clear, harden_process, inside,
    read_repository, refusal_without, remove, user_id,
};
#[cfg(target_os = "macos")]
pub use remove::remove;
#[cfg(target_os = "macos")]
pub use start::{Cleared, Running, check, clear, harden_process, read_repository, refusal_without};
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub use unsupported::{
    Cleared, Running, check, clear, harden_process, inside, read_repository, refusal_without,
    remove,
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
    /// The `.git` of each submodule, resolved up to that name, also where it is not checked
    /// out and has none. git inside does not see them.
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
    /// Xcode or the command line tools: git and the compilers. On Linux `/usr`.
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
    /// The object stores of the host that it borrows from.
    pub stores: &'a [PathBuf],
    /// As in [`Inputs`].
    pub developer_dir: &'a Path,
    pub helper: &'a Path,
}

/// Why no session starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// This operating system has no sandbox.
    Unsupported,
    /// Linux: `bwrap` is not installed.
    NoBwrap,
    /// Linux: `bwrap` is there and the system does not let it make a sandbox. Holds what it
    /// said.
    BwrapBlocked(String),
    /// Linux: this process runs as root, and what only root may read in `/etc` would be open.
    Root,
    /// Linux: something was moved while the sandbox was made, as a session beside this one can do
    /// it, and this place in the sandbox holds something else than it should.
    Moved(PathBuf),
    /// Linux: a denied path is not there, and the sandbox can see its place.
    DeniedNotOnDisk(PathBuf),
    /// Linux: nobody but root may listen on this one of the policy's `loopback_ports`.
    LowPort(NonZeroU16),
    /// A path of [`Inputs`] is not on disk or is not UTF-8.
    Unresolved(PathBuf),
    /// The probe did not run to its end inside a sandbox. Holds how it ended and what it wrote
    /// to stderr.
    NoSandbox(String),
    /// `.git` leads to another place than when the caller judged it.
    GitDirMoved(PathBuf),
    /// The workspace has no repository and holds a file `HEAD`. With a few more files from inside,
    /// git on the host would take it for a repository, and run what its `config` says.
    RepositoryInWorkspace(PathBuf),
    /// A place that the sandbox writes, or has to close something in, lies on a disk of this kind.
    /// The rules are about names, and were checked only where no name of another kind leads to
    /// what is closed under the first.
    FileSystem(PathBuf, String),
    Launch(piecrust_policy::launch::Refusal),
}

/// What to do about a `bwrap` that is missing or blocked. Ubuntu keeps user namespaces from
/// programs without an AppArmor profile, and has the profile for `bwrap` in a package.
const INSTALL: &str = "On Ubuntu run: sudo apt install bubblewrap apparmor-profiles && \
    sudo install -m 644 /usr/share/apparmor/extra-profiles/bwrap-userns-restrict \
    /etc/apparmor.d/ && sudo apparmor_parser -r /etc/apparmor.d/bwrap-userns-restrict. On other \
    systems install the package bubblewrap.";

/// Why a session needs another disk, and which.
const ELSEWHERE: &str = if cfg!(target_os = "macos") {
    "There, code inside could make a repository that PieCrust does not notice. Move it to an \
     APFS disk"
} else {
    "There the sandbox cannot keep .env files and .git closed, so no session starts. Move it to a \
     Linux file system such as ext4. In WSL that is a folder below your home directory, not one \
     below /mnt"
};

const UNSUPPORTED: &str = "PieCrust has no sandbox for this operating system, so no session \
    starts. On Windows run PieCrust inside WSL2: `wsl --install -d Ubuntu` installs it";

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported => f.write_str(UNSUPPORTED),
            Self::NoBwrap => write!(
                f,
                "/usr/bin/bwrap is not installed, so no session starts. {INSTALL}"
            ),
            Self::BwrapBlocked(said) => write!(
                f,
                "this system does not let bwrap make a sandbox, so no session starts. {INSTALL} \
                 There is no need to turn the restriction off for other programs. bwrap said: \
                 {said}"
            ),
            Self::Root => f.write_str(
                "PieCrust runs as root, and a session of root could read every secret of this \
                 system, so no session starts. Run PieCrust as an ordinary user. If this system \
                 has none, make one with `adduser NAME`. In WSL, `wsl -d DISTRIBUTION -u NAME` \
                 starts as that user, and `wsl --manage DISTRIBUTION --set-default-user NAME` \
                 makes it the default",
            ),
            Self::Moved(path) => write!(
                f,
                "something was moved while the sandbox was made, and {} is not what it should be \
                 in there, so no session starts. Start again. If it stays so, end the other \
                 session in this workspace",
                path.display()
            ),
            Self::DeniedNotOnDisk(path) => write!(
                f,
                "the policy denies {}, which is not on disk. Make it, or remove it from the \
                 policy",
                path.display()
            ),
            Self::LowPort(port) => write!(
                f,
                "the policy opens port {port}, and ports below 1024 cannot be opened on Linux"
            ),
            Self::Unresolved(path) => {
                write!(f, "{} is not on disk or is not UTF-8", path.display())
            }
            Self::NoSandbox(said) => write!(f, "the sandbox probe did not run: {said}"),
            Self::GitDirMoved(git_dir) => write!(
                f,
                "{} was replaced while the session started. Start it again",
                git_dir.display()
            ),
            Self::RepositoryInWorkspace(head) => write!(
                f,
                "{} could make git take the workspace itself for a repository: rename it",
                head.display()
            ),
            Self::FileSystem(place, kind) => write!(
                f,
                "{} is on a disk of the kind {kind}. {ELSEWHERE}",
                place.display()
            ),
            Self::Launch(refusal) => write!(f, "the session may not start: {refusal:?}"),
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
#[cfg(not(target_os = "linux"))]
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

#[cfg(not(target_os = "linux"))]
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
