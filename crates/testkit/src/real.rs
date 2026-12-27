//! Everything that a UI needs to run for real, but for the world outside: the session process, pi
//! and the sandbox are the real ones, and the home, the key and the model are made up.
//!
//! The session process is the example `made-up-world` of `piecrust-session`. A UI finds its
//! programs beside itself, so a copy of the UI beside that example runs as the user would run it,
//! and the product needs no switch for tests.

use std::fs;
use std::hash::{BuildHasher, RandomState};
use std::io::{self, Write};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use piecrust_client::Config;
use piecrust_protocol::Places;

use crate::anthropic::PATIENCE;
use crate::place::{GITHUB, NO_MAINTENANCE};
use crate::{FakeAnthropic, FakeGitHub, Fate, Reply, SERVER};

/// Goes with the test. The session processes must have ended by then.
pub struct RealHome {
    home: PathBuf,
    pub model: FakeAnthropic,
}

impl RealHome {
    /// Nothing where the caller is itself sandboxed, so that no sandbox can be started: such a test
    /// has nothing to say and passes, outside CI only.
    pub fn new(script: impl IntoIterator<Item = Reply>) -> io::Result<Option<Self>> {
        if !can_sandbox()? {
            return Ok(None);
        }
        // Short, because a socket below it may have 104 bytes at most. On Linux not in `/tmp`: the
        // sandbox has one of its own, which would hide a hole.
        let random = RandomState::new().hash_one(0_u8) >> 32;
        let place = if cfg!(target_os = "linux") {
            "/var/tmp".into()
        } else {
            std::env::temp_dir()
        };
        let home = fs::canonicalize(place)?.join(format!("pc{random:08x}"));
        fs::create_dir(&home)?;
        let made = Self {
            home,
            model: FakeAnthropic::start_tls(script)?,
        };
        fs::create_dir(made.workspace())?;
        made.git(&["init", "-q", "-b", "main"])?;
        fs::write(made.workspace().join("README"), "하나\n둘\n")?;
        made.git(&["add", "."])?;
        made.git(&["commit", "-q", "-m", "처음"])?;
        fs::create_dir(made.home.join("bin"))?;
        let program = built("examples/made-up-world")?;
        for name in ["piecrust-session", "piecrust-inside"] {
            fs::copy(&program, made.home.join("bin").join(name))?;
        }
        let certificate = made.model.root().iter().map(|byte| format!("{byte:02x}"));
        let world = format!(
            "{} {}",
            made.model.address(),
            certificate.collect::<String>()
        );
        fs::write(made.home.join("world"), world)?;
        // For a session that a failed test leaves behind.
        fs::write(made.home.join("world.unattended"), "60000")?;
        Ok(Some(made))
    }

    /// For `HOME`.
    pub fn path(&self) -> &Path {
        &self.home
    }

    pub fn workspace(&self) -> PathBuf {
        self.home.join("ws")
    }

    pub fn config(&self) -> Config {
        Config {
            program: self.home.join("bin/piecrust-session"),
            home: self.home.clone(),
        }
    }

    /// The user's own git in the workspace, with no setting of the machine.
    pub fn git(&self, arguments: &[&str]) -> io::Result<String> {
        #[expect(clippy::disallowed_methods, reason = "plays the user's git")]
        let answer = Command::new("/usr/bin/git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args(arguments)
            .current_dir(self.workspace())
            .env("HOME", &self.home)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .envs(NO_MAINTENANCE)
            .output()?;
        if !answer.status.success() {
            let said = String::from_utf8_lossy(&answer.stderr).into_owned();
            return Err(io::Error::other(said));
        }
        String::from_utf8(answer.stdout).map_err(io::Error::other)
    }

    /// From now on the workspace has an `origin` that is on GitHub, with its `main`, and its
    /// policy lets a push there be asked about. Call it before the first session starts.
    pub fn on_github(&self) -> io::Result<FakeGitHub> {
        let server = self.home.join(SERVER).display().to_string();
        self.git(&["clone", "-q", "--bare", ".", &server])?;
        self.git(&["remote", "add", "origin", GITHUB])?;
        let github = FakeGitHub::start(self.home.join("server"), |_| Fate::Answered)?;
        fs::write(self.home.join("world.github"), github.address().to_string())?;
        self.policy("git_repositories = ['github.com/owner/name']")?;
        Ok(github)
    }

    /// The policy of the workspace, as the user writes it.
    pub fn policy(&self, listed: &str) -> io::Result<()> {
        let policy = Places::new(&self.home).policy(&self.workspace());
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&policy)?;
        fs::write(policy.join("policy.toml"), listed)
    }

    /// The folder that PieCrust keeps its own files in.
    pub fn kept(&self) -> PathBuf {
        Places::new(&self.home).kept().to_path_buf()
    }

    /// The commit that `main` is on, on GitHub and in the workspace.
    pub fn main(&self) -> io::Result<[String; 2]> {
        let server = self.home.join(SERVER).display().to_string();
        Ok([
            self.git(&["--git-dir", &server, "rev-parse", "main"])?,
            self.git(&["rev-parse", "main"])?,
        ])
    }

    /// The program of a UI, beside the programs that it looks for. `name` as cargo builds it.
    pub fn product(&self, name: &str) -> io::Result<PathBuf> {
        let copy = self.home.join("bin").join(name);
        // Once: macOS kills a program at its start if its file was written again since it last ran.
        if !copy.exists() {
            fs::copy(built(name)?, &copy)?;
        }
        Ok(copy)
    }

    /// Waits for a file that a program outside makes in the home.
    pub fn until_there(&self, file: &str) -> io::Result<()> {
        until(|| Ok(self.home.join(file).exists()))
    }

    /// Every session process of this home is gone at once, as after a crash, but not before it has
    /// written down a conversation with this text. That comes a little after a UI shows it.
    pub fn kill_sessions(&self, kept: &str) -> io::Result<()> {
        let written = || -> io::Result<bool> {
            let sessions = fs::read_dir(Places::new(&self.home).sessions())?;
            let views = sessions
                .flatten()
                .map(|session| session.path().join("view.json"));
            // One that is not there yet has no text.
            Ok(views
                .filter_map(|view| fs::read_to_string(view).ok())
                .any(|view| view.contains(kept)))
        };
        until(written)?;
        #[expect(clippy::disallowed_methods, reason = "a test kills what it started")]
        let killed = Command::new("/usr/bin/pkill")
            // The name of the home is in no other command line.
            .args(["-KILL", "-f"])
            .arg(self.home.join("bin/piecrust-session"))
            .status()?;
        let failed = || io::Error::other("no session process runs");
        killed.success().then_some(()).ok_or_else(failed)
    }

    /// Another build from now on. What runs goes on with the old one.
    pub fn rebuild(&self) -> io::Result<()> {
        let program = self.home.join("bin/piecrust-session");
        let new = self.home.join("bin/new");
        fs::copy(&program, &new)?;
        if cfg!(target_os = "linux") {
            // One more byte makes another file.
            let mut new = fs::OpenOptions::new().append(true).open(&new)?;
            new.write_all(b"\n")?;
        } else {
            // So does another signature, and macOS still starts it.
            #[expect(clippy::disallowed_methods, reason = "signs a program of this test")]
            let signed = Command::new("/usr/bin/codesign")
                .args(["--force", "--sign", "-", "--identifier", "other"])
                .arg(&new)
                .stderr(Stdio::null())
                .status()?;
            let failed = || io::Error::other("codesign failed");
            signed.success().then_some(()).ok_or_else(failed)?;
        }
        // In its place, because the running one keeps its file.
        fs::rename(new, program)
    }
}

impl Drop for RealHome {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.home));
    }
}

fn until(holds: impl Fn() -> io::Result<bool>) -> io::Result<()> {
    let until = Instant::now() + PATIENCE;
    while !holds()? {
        if Instant::now() > until {
            return Err(io::Error::other("a file never came"));
        }
        #[expect(
            clippy::disallowed_methods,
            reason = "a file does not say when it changes"
        )]
        thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

/// Something that cargo has built for this profile.
fn built(name: &str) -> io::Result<PathBuf> {
    let own = std::env::current_exe()?;
    let found = own.ancestors().map(|above| above.join(name));
    let found = found.into_iter().find(|program| program.is_file());
    found.ok_or_else(|| {
        let how = "Build it first: cargo build --workspace --all-targets";
        io::Error::other(format!("{name} is not there. {how}"))
    })
}

#[expect(
    clippy::disallowed_methods,
    reason = "asks this machine for a sandbox, and whether it is in CI"
)]
fn can_sandbox() -> io::Result<bool> {
    let (program, arguments, remedy) = if cfg!(target_os = "macos") {
        (
            "/usr/bin/sandbox-exec",
            &["-p", "(version 1)(allow default)"][..],
            "this process is itself sandboxed. Run scripts/gate.sh full outside a sandbox",
        )
    } else {
        (
            "/usr/bin/bwrap",
            &["--unshare-user", "--unshare-net", "--ro-bind", "/", "/"][..],
            "bwrap is missing or blocked. The README says what to install",
        )
    };
    let nested = Command::new(program)
        .args(arguments)
        .arg("/usr/bin/true")
        .stderr(Stdio::null())
        .status();
    if nested.is_ok_and(|status| status.success()) {
        return Ok(true);
    }
    if std::env::var_os("CI").is_some() {
        let problem = format!("{program} cannot start a sandbox here, and CI must");
        return Err(io::Error::other(problem));
    }
    writeln!(
        io::stderr(),
        "\n!!! TEST SKIPPED, NOTHING was tested: {remedy}. !!!\n"
    )?;
    Ok(false)
}
