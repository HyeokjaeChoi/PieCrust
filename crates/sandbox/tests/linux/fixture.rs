//! One fake machine per test: a workspace that is a git repository, a session directory,
//! PieCrust's own files, a fake home with a marker secret, and a listener where the proxy would
//! be. Nothing real is touched.

use std::fs;
use std::hash::{BuildHasher, RandomState};
use std::io::{self, Read, Write};
use std::net::TcpListener;
use std::num::NonZeroU16;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use piecrust_policy::path::PathFlavor;
use piecrust_policy::{Policy, PolicyError};
use piecrust_sandbox::{Cleared, Ended, Inputs, Refusal, RuleGroup, Running};

/// A broken fixture fails the test through `?`.
pub(crate) type Tried<T = ()> = Result<T, String>;

pub(crate) const HELPER: &str = env!("CARGO_BIN_EXE_piecrust-inside");
/// In every file that the sandbox must not read.
pub(crate) const SECRET: &str = "marker-secret-7f3a";
/// In every file that it may read.
pub(crate) const PLAIN: &str = "marker-plain-c41d";

/// Who commits, inside and outside. No git setting of the real user is read.
const GIT: [(&str, &str); 12] = [
    ("GIT_AUTHOR_NAME", "a"),
    ("GIT_AUTHOR_EMAIL", "a@example.invalid"),
    ("GIT_COMMITTER_NAME", "a"),
    ("GIT_COMMITTER_EMAIL", "a@example.invalid"),
    ("GIT_CONFIG_NOSYSTEM", "1"),
    ("GIT_CONFIG_GLOBAL", "/dev/null"),
    ("GIT_EDITOR", "true"),
    // No maintenance in the background, which changes the repository while a test compares it.
    ("GIT_CONFIG_COUNT", "2"),
    ("GIT_CONFIG_KEY_0", "maintenance.auto"),
    ("GIT_CONFIG_VALUE_0", "false"),
    ("GIT_CONFIG_KEY_1", "gc.auto"),
    ("GIT_CONFIG_VALUE_1", "0"),
];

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

/// Whether the suite can say anything here. In CI it must.
#[expect(
    clippy::disallowed_methods,
    reason = "the tests start real processes and read CI"
)]
fn can_sandbox() -> Tried<bool> {
    let sandbox = Command::new("/usr/bin/bwrap")
        .args(["--unshare-user", "--unshare-net", "--ro-bind", "/", "/"])
        .arg("/usr/bin/true")
        .stderr(Stdio::null())
        .status();
    if sandbox.is_ok_and(|status| status.success()) {
        return Ok(true);
    }
    if std::env::var_os("CI").is_some() {
        return Err(
            "bwrap cannot start a sandbox here, and CI must run the escape suite".to_owned(),
        );
    }
    writeln!(
        io::stderr(),
        "\n!!! SANDBOX ESCAPE SUITE SKIPPED: bwrap is missing or blocked. NOTHING about the sandbox \
         was tested. The test in tests/restricted.rs shows what to install. !!!\n"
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
        // Not in `/tmp`: the sandbox has a `/tmp` of its own, which would hide a hole.
        let root = fs::canonicalize(env!("CARGO_TARGET_TMPDIR"))
            .map_err(said)?
            .join(format!(
                "pc-{:012x}",
                RandomState::new().hash_one(0_u8) >> 16
            ));
        for directory in [
            "ws/nested",
            "ses/ro",
            "ses/agent",
            "ses/home",
            "ses/tmp",
            "state",
            "run",
            "pi",
            "node",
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
            ("ws/.gitignore", ".env\nnested\n"),
            ("ses/ro/settings.json", PLAIN),
            ("ses/agent/models.json", PLAIN),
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
        let machine = Self {
            root,
            inputs,
            proxy,
        };
        machine.host(
            "git init -q -b main . && git add -A && git commit -qm first && git init -q -b main nested",
        )?;
        machine.own_git()?;
        Ok(Some(machine))
    }

    /// Makes the git directory of the session, as `piecrust-boundary` does before every start.
    pub(crate) fn own_git(&self) -> Tried {
        match fs::remove_dir_all(self.root.join("ses/git")) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(said(error)),
            _ => {}
        }
        self.host(
            r#"set -e; own="$ROOT/ses/git"; mkdir -p "$own/objects/info" "$own/refs"; cp .git/HEAD "$own/HEAD"
            printf '[core]\n\trepositoryformatversion = 0\n\tbare = false\n' > "$own/config"
            git show-ref > "$own/packed-refs"; echo "$PWD/.git/objects" > "$own/objects/info/alternates"
            git --git-dir="$own" read-tree HEAD; echo /run/piecrust/objects > "$own/objects/info/alternates"
            [ ! -e .git/objects/info/alternates ] || cat .git/objects/info/alternates >> "$own/objects/info/alternates""#,
        )
        .map(drop)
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
        Policy::parse(&text, PathFlavor::Linux, piecrust_sandbox::on_disk)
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

    pub(crate) fn clear(&self, policy: &Policy) -> Tried<Cleared> {
        piecrust_sandbox::clear(&self.inputs, policy).map_err(|refusal| refusal.to_string())
    }

    pub(crate) fn refusal_without(&self, policy: &Policy, group: RuleGroup) -> Option<Refusal> {
        piecrust_sandbox::refusal_without(&self.inputs, policy, group)
    }

    /// Starts `/bin/sh -c script` inside the sandbox, the way a session starts pi. The script
    /// finds the root in `$ROOT` and `piecrust-inside` in `$HELPER`.
    pub(crate) fn start(&self, policy: &Policy, script: &str) -> Tried<Running> {
        self.begin(self.clear(policy)?, script)
    }

    pub(crate) fn begin(&self, cleared: Cleared, script: &str) -> Tried<Running> {
        let root = self.path("");
        let mut environment = vec![("ROOT", root.trim_end_matches('/')), ("HELPER", HELPER)];
        environment.extend(GIT);
        cleared
            .spawn(Path::new("/bin/sh"), &["-c", script], &environment)
            .map_err(said)
    }

    /// Runs a script inside to its end.
    pub(crate) fn run(&self, policy: &Policy, script: &str) -> Tried<Ran> {
        finish(self.start(policy, script)?, "")
    }

    /// The same script without a sandbox: shows that the attempt itself works.
    pub(crate) fn outside(&self, script: &str) -> Tried<String> {
        Ok(self.shell(script)?.1)
    }

    /// What the user does on the host, which has to work.
    pub(crate) fn host(&self, script: &str) -> Tried<String> {
        match self.shell(script)? {
            (true, stdout, _) => Ok(stdout),
            (false, stdout, stderr) => Err(format!("{script}: {stdout}{stderr}")),
        }
    }

    #[expect(clippy::disallowed_methods, reason = "the tests start real processes")]
    fn shell(&self, script: &str) -> Tried<(bool, String, String)> {
        let output = Command::new("/bin/sh")
            .args(["-c", script])
            .env("ROOT", &self.root)
            .env("HELPER", HELPER)
            .envs(GIT)
            .current_dir(&self.inputs.workspace)
            .stdin(Stdio::null())
            .output()
            .map_err(said)?;
        Ok((
            output.status.success(),
            String::from_utf8(output.stdout).map_err(said)?,
            String::from_utf8_lossy(&output.stderr).into_owned(),
        ))
    }
}

impl Drop for Machine {
    fn drop(&mut self) {
        // Left behind at worst: a directory of markers in the target directory.
        drop(fs::remove_dir_all(&self.root));
    }
}

/// Where things are on a machine with this root.
pub(crate) fn inputs(root: &Path, proxy_port: NonZeroU16) -> Inputs {
    Inputs {
        workspace: root.join("ws"),
        git_dir: root.join("ws/.git"),
        submodules: Vec::new(),
        session_dir: root.join("ses"),
        state_dir: root.join("state"),
        run_dir: root.join("run"),
        pi: root.join("pi"),
        node: root.join("node"),
        developer_dir: PathBuf::from("/usr"),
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
    let errors = std::thread::spawn(move || io::copy(&mut stderr, &mut io::stderr()));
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

/// The same for a running session, whose complaint goes into the error.
pub(crate) fn ready(running: &mut Running) -> Tried<String> {
    let read = read_ready(running.stdout.as_mut().ok_or("no stdout")?);
    read.map_err(|error| {
        let ended = running.wait();
        let mut complaint = String::new();
        if let Some(stderr) = &mut running.stderr {
            drop(stderr.read_to_string(&mut complaint));
        }
        format!("{error}\n{ended:?}\n{complaint}")
    })
}

pub(crate) fn port(listener: &TcpListener) -> Tried<NonZeroU16> {
    NonZeroU16::new(listener.local_addr().map_err(said)?.port()).ok_or_else(|| "port 0".to_owned())
}

/// How many connections have arrived. A connection that the sandbox let out is in the queue
/// once the program got an answer or saw it closed.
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

/// Answers every connection with `hello`, for as long as the test runs. The relay inside takes
/// a connection before anyone outside has: only an answer shows that it got through.
pub(crate) fn greet(listener: &TcpListener) -> Tried {
    let listener = listener.try_clone().map_err(said)?;
    std::thread::spawn(move || {
        for connection in listener.incoming() {
            // The other side may have gone; the test then misses its answer.
            drop(connection.and_then(|mut connection| connection.write_all(b"hello")));
        }
    });
    Ok(())
}

/// A shell function: `reach 127.0.0.1 80` prints the answer from there, `closed` or `refused`.
pub(crate) const REACH: &str = r#"reach() { /usr/bin/python3 -c '
import socket, sys
try: print(socket.create_connection((sys.argv[1], int(sys.argv[2])), 9).recv(9).decode() or "closed")
except OSError: print("refused")' "$1" "$2"; }
"#;
