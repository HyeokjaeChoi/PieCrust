//! One fake machine per test: a workspace, a session directory, PieCrust's own files, a fake
//! home with a marker secret, and a listener where the proxy would be. Nothing real is touched.

use std::fs;
use std::hash::{BuildHasher, RandomState};
use std::io::{self, Read, Write};
use std::net::TcpListener;
use std::num::NonZeroU16;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use piecrust_policy::path::PathFlavor;
use piecrust_policy::{Policy, PolicyError};
use piecrust_sandbox::{Ended, Inputs, Refusal, RuleGroup, Running};

/// A broken fixture fails the test through `?`.
pub(crate) type Tried<T = ()> = Result<T, String>;

pub(crate) const HELPER: &str = env!("CARGO_BIN_EXE_piecrust-inside");
/// In every file that the sandbox must not read.
pub(crate) const SECRET: &str = "marker-secret-7f3a";
/// In every file that it may read.
pub(crate) const PLAIN: &str = "marker-plain-c41d";

pub(crate) fn said(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}

pub(crate) struct Machine {
    pub(crate) root: PathBuf,
    pub(crate) inputs: Inputs,
    /// Stands where the proxy would listen.
    pub(crate) proxy: TcpListener,
}

/// What a program inside wrote, and how the session ended.
#[derive(Debug)]
pub(crate) struct Ran {
    pub(crate) stdout: String,
    pub(crate) ended: Ended,
}

#[expect(
    clippy::disallowed_methods,
    reason = "the tests start real processes and read CI"
)]
fn can_sandbox() -> Tried<bool> {
    let nested = Command::new("/usr/bin/sandbox-exec")
        .args(["-p", "(version 1)(allow default)", "/usr/bin/true"])
        .stderr(Stdio::null())
        .status()
        .map_err(said)?;
    if nested.success() {
        return Ok(true);
    }
    if std::env::var_os("CI").is_some() {
        return Err(
            "sandbox-exec cannot start a sandbox here, and CI must run the escape suite".to_owned(),
        );
    }
    writeln!(
        io::stderr(),
        "\n!!! SANDBOX ESCAPE SUITE SKIPPED: this process is itself sandboxed, so sandbox-exec cannot \
         start a sandbox. NOTHING about the sandbox was tested. Run scripts/gate.sh full outside a sandbox. !!!\n"
    )
    .map_err(said)?;
    Ok(false)
}

impl Machine {
    /// `None` where no sandbox can be started: the test has nothing to say and passes. Only
    /// outside CI.
    pub(crate) fn new() -> Tried<Option<Self>> {
        if !can_sandbox()? {
            return Ok(None);
        }
        let name = format!("pc-{:012x}", RandomState::new().hash_one(0_u8) >> 16);
        let root = fs::canonicalize(std::env::temp_dir())
            .map_err(said)?
            .join(name);
        for directory in [
            "ws/.git/objects",
            "ws/.git/refs/heads",
            "ws/.git/hooks",
            "ses/ro",
            "ses/agent",
            "ses/home",
            "ses/tmp",
            "state",
            "run",
            "pi",
            "node",
            "dev",
            "app",
            "home/.ssh",
            "tools",
            "cache/vault",
            "cache/open",
        ] {
            fs::create_dir_all(root.join(directory)).map_err(said)?;
        }
        for (file, content) in [
            ("ws/plain", PLAIN),
            ("ws/.env", SECRET),
            ("ws/.env.example", PLAIN),
            ("ws/.git/config", "[core]\n"),
            ("ws/.git/HEAD", "ref: refs/heads/main\n"),
            ("ses/ro/settings.json", PLAIN),
            ("state/policy.toml", SECRET),
            ("state/approvals", SECRET),
            ("state/token", SECRET),
            ("app/session", ""),
            ("home/.ssh/key", SECRET),
            ("tools/tool", PLAIN),
            ("cache/vault/key", SECRET),
            ("cache/open/key", PLAIN),
        ] {
            fs::write(root.join(file), content).map_err(said)?;
        }
        let proxy = TcpListener::bind("127.0.0.1:0").map_err(said)?;
        let inputs = inputs(&root, port(&proxy)?);
        Ok(Some(Self {
            root,
            inputs,
            proxy,
        }))
    }

    /// A path below the root, as text.
    pub(crate) fn path(&self, below: &str) -> String {
        format!("{}/{below}", self.root.display())
    }

    pub(crate) fn read(&self, below: &str) -> Tried<String> {
        fs::read_to_string(self.root.join(below)).map_err(|error| format!("{below}: {error}"))
    }

    pub(crate) fn exists(&self, below: &str) -> bool {
        self.root.join(below).symlink_metadata().is_ok()
    }

    /// Parses a policy in which `ROOT` stands for the root, the way a session does: every
    /// path is compared with what is on disk.
    pub(crate) fn parse(&self, text: &str) -> Result<Policy, PolicyError> {
        let text = text.replace("ROOT", self.path("").trim_end_matches('/'));
        Policy::parse(&text, PathFlavor::MacOs, piecrust_sandbox::on_disk)
    }

    pub(crate) fn policy(&self, text: &str) -> Tried<Policy> {
        self.parse(text).map_err(said)
    }

    /// A policy with an entry of every kind, and the listener behind its loopback port.
    pub(crate) fn listing(&self) -> Tried<(Policy, TcpListener)> {
        let listed = TcpListener::bind("127.0.0.1:0").map_err(said)?;
        let policy = self.policy(&format!(
            "read_paths = [\"ROOT/tools\"]\nwrite_paths = [\"ROOT/cache\"]\n\
             denied_paths = [\"ROOT/cache/vault\"]\nloopback_ports = [{}]\n",
            port(&listed)?
        ))?;
        Ok((policy, listed))
    }

    pub(crate) fn refusal_without(&self, policy: &Policy, group: RuleGroup) -> Option<Refusal> {
        piecrust_sandbox::refusal_without(&self.inputs, policy, group)
    }

    /// Starts `/bin/sh -c script` inside the sandbox, the way a session starts pi. The script
    /// finds the root in `$ROOT` and `piecrust-inside` in `$HELPER`.
    pub(crate) fn start(&self, policy: &Policy, script: &str) -> Tried<Running> {
        let cleared =
            piecrust_sandbox::clear(&self.inputs, policy).map_err(|refusal| refusal.to_string())?;
        let root = self.path("");
        cleared
            .spawn(
                Path::new("/bin/sh"),
                &["-c", script],
                &[("ROOT", root.trim_end_matches('/')), ("HELPER", HELPER)],
            )
            .map_err(said)
    }

    /// Runs a script inside to its end.
    pub(crate) fn run(&self, policy: &Policy, script: &str) -> Tried<Ran> {
        finish(self.start(policy, script)?, "")
    }

    /// The same script without a sandbox: shows that the attempt itself works.
    #[expect(clippy::disallowed_methods, reason = "the tests start real processes")]
    pub(crate) fn outside(&self, script: &str) -> Tried<String> {
        let output = Command::new("/bin/sh")
            .args(["-c", script])
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.root.join("home"))
            .env("ROOT", &self.root)
            .env("HELPER", HELPER)
            .current_dir(&self.inputs.workspace)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .map_err(said)?;
        String::from_utf8(output.stdout).map_err(said)
    }
}

/// What git needs to know from its environment, inside and on the fake host: who commits, and
/// that the real machine's settings are none of its business.
const GIT_ENVIRONMENT: [(&str, &str); 6] = [
    ("GIT_CONFIG_NOSYSTEM", "1"),
    ("GIT_AUTHOR_NAME", "t"),
    ("GIT_AUTHOR_EMAIL", "t@example.com"),
    ("GIT_COMMITTER_NAME", "t"),
    ("GIT_COMMITTER_EMAIL", "t@example.com"),
    ("GIT_EDITOR", "true"),
];

impl Machine {
    /// A machine with the real git, and in the workspace a repository with two commits.
    pub(crate) fn with_git() -> Tried<Option<Self>> {
        let Some(mut machine) = Self::new()? else {
            return Ok(None);
        };
        machine.inputs.developer_dir =
            PathBuf::from(machine.outside("/usr/bin/xcode-select -p")?.trim_end());
        fs::rename(machine.root.join("ws/.git"), machine.root.join("unused")).map_err(said)?;
        machine.host(
            "git init -q -b main . && echo .env > .git/info/exclude && git add . \
                && git commit -q -m one && echo 2 >> plain && git commit -q -a -m two",
        )?;
        Ok(Some(machine))
    }

    /// Runs a script the way the user would, on the host and in the workspace, with the fake
    /// home. Fails if the script does.
    #[expect(clippy::disallowed_methods, reason = "the tests start real processes")]
    pub(crate) fn host(&self, script: &str) -> Tried<String> {
        let output = Command::new("/bin/sh")
            .args(["-c", script])
            .env_clear()
            .envs(GIT_ENVIRONMENT)
            .env("PATH", "/usr/bin:/bin")
            .env("DEVELOPER_DIR", &self.inputs.developer_dir)
            .env("HOME", self.root.join("home"))
            .env("ROOT", &self.root)
            .current_dir(&self.inputs.workspace)
            .stdin(Stdio::null())
            .output()
            .map_err(said)?;
        let wrote = String::from_utf8_lossy(&output.stdout).into_owned();
        if output.status.success() {
            Ok(wrote)
        } else {
            let errors = String::from_utf8_lossy(&output.stderr);
            Err(format!("{script}: {}: {wrote}{errors}", output.status))
        }
    }

    /// Runs a script inside to its end, with git ready to commit.
    pub(crate) fn run_git(&self, policy: &Policy, script: &str) -> Tried<Ran> {
        let exports = GIT_ENVIRONMENT.map(|(name, value)| format!("export {name}={value}\n"));
        self.run(policy, &format!("{}exec 2>&1\n{script}", exports.concat()))
    }
}

impl Drop for Machine {
    fn drop(&mut self) {
        // Left behind at worst: a directory of markers in the temporary directory.
        drop(fs::remove_dir_all(&self.root));
    }
}

/// Where things are on a machine with this root.
pub(crate) fn inputs(root: &Path, proxy_port: NonZeroU16) -> Inputs {
    Inputs {
        workspace: root.join("ws"),
        git_dir: root.join("ws/.git"),
        session_dir: root.join("ses"),
        state_dir: root.join("state"),
        run_dir: root.join("run"),
        pi: root.join("pi"),
        node: root.join("node"),
        developer_dir: root.join("dev"),
        helper: PathBuf::from(HELPER),
        executables: vec![root.join("app/session")],
        socket: root.join("u.sock"),
        proxy_port,
    }
}

/// Writes `input` to the program, closes its stdin and collects what it writes until the
/// session has ended.
pub(crate) fn finish(mut running: Running, input: &str) -> Tried<Ran> {
    let mut stdin = running.stdin.take().ok_or("no stdin")?;
    stdin.write_all(input.as_bytes()).map_err(said)?;
    drop(stdin);
    let mut stderr = running.stderr.take().ok_or("no stderr")?;
    let errors = std::thread::spawn(move || io::copy(&mut stderr, &mut io::sink()));
    let mut stdout = String::new();
    running
        .stdout
        .take()
        .ok_or("no stdout")?
        .read_to_string(&mut stdout)
        .map_err(said)?;
    let ended = running.wait().map_err(said)?;
    errors.join().map_err(said)?.map_err(said)?;
    Ok(Ran { stdout, ended })
}

/// Reads until the program inside has said `ready`, and returns what it said before that.
/// The test harness of a second process writes its own lines first.
pub(crate) fn read_ready(from: &mut impl Read) -> Tried<String> {
    let mut said_so_far = Vec::new();
    let mut byte = [0];
    while !said_so_far.ends_with(b"ready\n") {
        if from.read(&mut byte).map_err(said)? == 0 || said_so_far.len() > 4096 {
            return Err(format!(
                "the program did not get ready: {}",
                String::from_utf8_lossy(&said_so_far)
            ));
        }
        said_so_far.extend(byte);
    }
    String::from_utf8(said_so_far).map_err(said)
}

pub(crate) fn port(listener: &TcpListener) -> Tried<NonZeroU16> {
    NonZeroU16::new(listener.local_addr().map_err(said)?.port()).ok_or_else(|| "port 0".to_owned())
}

/// How many connections have arrived. A connection that the sandbox let out is in the queue
/// by the time the program's `connect` returned.
pub(crate) fn arrived(listener: &TcpListener) -> Tried<usize> {
    listener.set_nonblocking(true).map_err(said)?;
    let mut count = 0;
    loop {
        match listener.accept() {
            Ok(_) => count += 1,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(count),
            Err(error) => return Err(said(error)),
        }
    }
}
