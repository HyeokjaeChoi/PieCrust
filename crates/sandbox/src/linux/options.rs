//! What `bwrap` is told: the namespaces, and the folders that the sandbox is made of.
//!
//! The root is empty and holds what is named here. Nothing of the host's `/run`, `/tmp`,
//! `/home` or, in WSL, `/init` and `/mnt` is in it, and with them no socket of a service, of a
//! desktop or of Windows.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use piecrust_policy::Policy;

use super::RuleGroup;
use super::git::{COVER, COVER_FILE, DotGit};
use super::mounts::Mount;
use super::relay::{self, Relay};
use super::scan::{Found, parents};

/// Directories that are links into `/usr` on most systems.
const BESIDE_USR: [&str; 6] = ["/bin", "/sbin", "/lib", "/lib32", "/lib64", "/libx32"];

/// The devices that `bwrap --dev` takes from the host.
const DEVICES: [&str; 6] = ["null", "zero", "full", "random", "urandom", "tty"];
/// Bytes that `/tmp`, `/dev/shm` and pi's folder beside its settings hold at most. They are in
/// memory. `TMPDIR` is on disk and has no such limit.
const IN_MEMORY: u64 = 2 << 30;
const BESIDE_SETTINGS: u64 = 256 << 20;

/// Arguments for `bwrap`, up to the program to run.
#[derive(Debug, Clone)]
pub(super) struct Options {
    /// Each ends in NUL, as `bwrap --args` reads them.
    pub(super) words: Vec<u8>,
    /// Whether the system call filter goes with them.
    pub(super) filtered: bool,
    /// The mounts that these words ask for.
    pub(super) mounts: Vec<Mount>,
}

/// Resolved paths.
pub(super) struct Places<'a> {
    pub(super) workspace: &'a Path,
    pub(super) session_dir: &'a Path,
    /// pi, node, the tools beside `/usr` and `piecrust-inside`.
    pub(super) programs: &'a [&'a str],
    /// See [`cover`](super::git::cover).
    pub(super) cover: &'a Path,
}

impl Options {
    fn add<const N: usize>(&mut self, words: [&OsStr; N]) {
        for word in words {
            self.words.extend(word.as_bytes());
            self.words.push(0);
        }
    }

    fn flags(&mut self, flags: &[&str]) {
        for flag in flags {
            self.add([OsStr::new(flag)]);
        }
    }

    fn mount(&mut self, from: Option<&OsStr>, to: &OsStr, read_only: bool) {
        self.mounts.push(Mount {
            from: from.map(PathBuf::from),
            to: to.into(),
            read_only,
        });
    }

    pub(super) fn bind(&mut self, from: impl AsRef<OsStr>, to: impl AsRef<OsStr>) {
        self.add([OsStr::new("--bind"), from.as_ref(), to.as_ref()]);
        self.mount(Some(from.as_ref()), to.as_ref(), false);
    }

    pub(super) fn bind_read_only(&mut self, from: impl AsRef<OsStr>, to: impl AsRef<OsStr>) {
        self.add([OsStr::new("--ro-bind"), from.as_ref(), to.as_ref()]);
        self.mount(Some(from.as_ref()), to.as_ref(), true);
    }

    /// An empty folder in memory that holds this many bytes.
    fn in_memory(&mut self, path: &OsStr, size: u64) {
        self.flags(&["--size", &size.to_string(), "--tmpfs"]);
        self.add([path]);
        self.mount(None, path, false);
    }

    /// Covers a directory with an empty one.
    pub(super) fn empty(&mut self, path: &Path) {
        self.flags(&["--tmpfs"]);
        self.add([path.as_os_str()]);
        self.add([OsStr::new("--remount-ro"), path.as_os_str()]);
        self.mount(None, path.as_os_str(), true);
    }

    /// Covers a directory with an empty one that nobody may enter, and anything else with a
    /// device in a place where devices do not open.
    pub(super) fn hide(&mut self, path: &Path) {
        if path.is_dir() {
            self.flags(&["--perms", "0000"]);
            self.empty(path);
        } else {
            self.bind_read_only("/dev/null", path);
        }
    }

    /// The namespaces and the system's own folders. `finish` has to follow.
    pub(super) fn new(without: Option<RuleGroup>) -> Self {
        let mut options = Self {
            words: Vec::new(),
            filtered: without != Some(RuleGroup::Seccomp),
            mounts: Vec::new(),
        };
        options.flags(&[
            "--die-with-parent",
            "--unshare-user",
            "--unshare-uts",
            "--unshare-cgroup-try",
        ]);
        for (group, flags) in [
            // The first process is ours, so nothing inside can stop it: the kernel keeps
            // signals from inside away from it.
            (
                RuleGroup::Processes,
                ["--unshare-pid", "--as-pid-1"].as_slice(),
            ),
            (RuleGroup::Network, &["--unshare-net"]),
            (RuleGroup::Ipc, &["--unshare-ipc"]),
            (
                RuleGroup::Privileges,
                &["--cap-drop", "ALL", "--disable-userns"],
            ),
            (RuleGroup::NewSession, &["--new-session"]),
        ] {
            if without != Some(group) {
                options.flags(flags);
            }
        }
        options.flags(&["--hostname", "piecrust"]);
        if without == Some(RuleGroup::PrivateRoot) {
            options.bind_read_only("/", "/");
            options.flags(&["--tmpfs", "/run"]);
        } else {
            for path in ["/usr", "/etc"] {
                options.bind_read_only(path, path);
            }
            for path in BESIDE_USR {
                match fs::read_link(path) {
                    Ok(target) => options.add([
                        OsStr::new("--symlink"),
                        target.as_os_str(),
                        OsStr::new(path),
                    ]),
                    Err(_) if Path::new(path).is_dir() => options.bind_read_only(path, path),
                    Err(_) => {}
                }
            }
            options.in_memory(OsStr::new("/tmp"), IN_MEMORY);
        }
        options.flags(&["--proc", "/proc", "--dev", "/dev"]);
        for device in DEVICES {
            let device = Path::new("/dev").join(device);
            options.mount(Some(device.as_os_str()), device.as_os_str(), false);
        }
        options.in_memory(OsStr::new("/dev/shm"), IN_MEMORY);
        // It lists the keys of the user, which no namespace hides.
        if Path::new("/proc/keys").exists() {
            options.bind_read_only("/dev/null", "/proc/keys");
        }
        options
    }

    /// Closes the root and `/dev`: what is written beside the folders of the session fails, rather
    /// than fill the memory and vanish with the sandbox.
    pub(super) fn finish(mut self, directory: &Path) -> Self {
        self.flags(&["--remount-ro", "/dev", "--remount-ro", "/"]);
        self.add([OsStr::new("--chdir"), directory.as_os_str()]);
        self
    }

    /// Everything a session gets to see.
    pub(super) fn session(
        places: &Places<'_>,
        policy: &Policy,
        dot_git: &DotGit,
        found: &Found,
        denied: &[&Path],
        (relay, proxy_port): (&Relay, u16),
        without: Option<RuleGroup>,
    ) -> Self {
        let with = |group| without != Some(group);
        let mut options = Self::new(without);
        for program in places.programs {
            if !Path::new(program).starts_with("/usr") {
                options.bind_read_only(program, program);
            }
        }
        // A later mount covers an earlier one, so what may be written comes after what may
        // only be read.
        if with(RuleGroup::PolicyRead) {
            for path in policy.read_paths().iter().map(ToString::to_string) {
                if with(RuleGroup::ReadOnly) {
                    options.bind_read_only(&path, &path);
                } else {
                    options.bind(&path, &path);
                }
            }
        }
        if with(RuleGroup::PolicyWrite) {
            for path in policy.write_paths() {
                options.bind(path.to_string(), path.to_string());
            }
        }
        // What stays closed or fixed in a place that is written must also stay where it is, or
        // the next session, and one beside this one, would find something else there. That goes
        // for the workspace too.
        let stays: Vec<&Path> = found
            .covered()
            .chain(denied.iter().copied())
            .chain([places.workspace])
            .collect();
        let written = policy.write_paths().iter().map(ToString::to_string);
        let above: BTreeSet<&Path> = written
            .flat_map(|root| parents(Path::new(&root), &stays))
            .collect();
        for parent in above {
            options.bind(parent, parent);
        }
        if with(RuleGroup::Writable) {
            options.bind(places.workspace, places.workspace);
        }
        for parent in parents(places.workspace, &stays) {
            options.bind(parent, parent);
        }
        options.session_directory(places.session_dir, without);
        if with(RuleGroup::Git) {
            dot_git.show(&mut options);
        }
        options.bind_read_only(places.cover, COVER);
        if with(RuleGroup::NestedGit) {
            for path in &found.fixed {
                options.bind_read_only(path, path);
            }
            options.cover_repositories(found, places.cover);
        }
        // From here on nothing is bound that could uncover what these hide.
        for path in found.unseen.iter().chain(&found.sockets) {
            options.hide(path);
        }
        if with(RuleGroup::DotEnv) {
            for path in &found.secrets {
                options.hide(path);
            }
        }
        if with(RuleGroup::PolicyDenied) {
            for path in denied {
                options.hide(path);
            }
        }
        let mut open = |(outside, inside): (PathBuf, PathBuf)| {
            options.bind_read_only(outside, inside);
        };
        if with(RuleGroup::Proxy) {
            open(relay.socket(proxy_port));
            open(relay.socket(relay::SERVE));
        }
        if with(RuleGroup::LoopbackPorts) {
            policy
                .loopback_ports()
                .iter()
                .for_each(|port| open(relay.socket(port.get())));
        }
        options.finish(places.workspace)
    }

    /// Puts `cover` in the place of every repository below the workspace.
    pub(super) fn cover_repositories(&mut self, found: &Found, cover: &Path) {
        // The one of a submodule or a linked worktree is a file.
        let file = cover.join(COVER_FILE);
        for path in &found.repositories {
            self.bind_read_only(if path.is_dir() { cover } else { &file }, path);
        }
    }

    /// The parts of the session directory, one by one: what else is in it stays outside.
    fn session_directory(&mut self, session_dir: &Path, without: Option<RuleGroup>) {
        let settings = |options: &mut Self, path: &Path| {
            if without == Some(RuleGroup::Injected) {
                options.bind(path, path);
            } else {
                options.bind_read_only(path, path);
            }
        };
        settings(self, &session_dir.join("ro"));
        // pi makes files of its own beside its settings. They end with the session.
        let agent = session_dir.join("agent");
        self.in_memory(agent.as_os_str(), BESIDE_SETTINGS);
        for injected in fs::read_dir(&agent).into_iter().flatten().flatten() {
            settings(self, &injected.path());
        }
        if without != Some(RuleGroup::Writable) {
            for part in ["home", "tmp", "sessions"] {
                let part = session_dir.join(part);
                if part.is_dir() {
                    self.bind(&part, &part);
                }
            }
        }
    }
}
