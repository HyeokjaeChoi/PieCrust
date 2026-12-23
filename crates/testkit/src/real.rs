//! Everything that a UI needs to run for real, but for the world outside: the session process, pi
//! and the sandbox are the real ones, and the home, the key and the model are made up.
//!
//! The session process is the example `made-up-world` of `piecrust-session`. A UI finds its
//! programs beside itself, so a copy of the UI beside that example runs as the user would run it,
//! and the product needs no switch for tests.

use std::fs;
use std::hash::{BuildHasher, RandomState};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use piecrust_client::Config;

use crate::{FakeAnthropic, Reply};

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
        // Short, because a socket below it may have 104 bytes at most.
        let random = RandomState::new().hash_one(0_u8) >> 32;
        let home = fs::canonicalize(std::env::temp_dir())?.join(format!("pc{random:08x}"));
        fs::create_dir(&home)?;
        let made = Self {
            home,
            model: FakeAnthropic::start_tls(script)?,
        };
        fs::create_dir(made.workspace())?;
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

    /// The program of a UI, beside the programs that it looks for. `name` as cargo builds it.
    pub fn product(&self, name: &str) -> io::Result<PathBuf> {
        let copy = self.home.join("bin").join(name);
        fs::copy(built(name)?, &copy)?;
        Ok(copy)
    }

    /// Every session process of this home is gone at once, as after a crash.
    pub fn kill_sessions(&self) -> io::Result<()> {
        #[expect(clippy::disallowed_methods, reason = "a test kills what it started")]
        let killed = Command::new("/usr/bin/pkill")
            // The name of the home is in no other command line.
            .args(["-KILL", "-f"])
            .arg(self.home.join("bin/piecrust-session"))
            .status()?;
        let failed = || io::Error::other("no session process runs");
        killed.success().then_some(()).ok_or_else(failed)
    }

    /// Session processes of another build from now on.
    pub fn rebuild(&self) -> io::Result<()> {
        // What is appended to a program changes nothing but its bytes. The running one keeps its
        // file, so the new one takes its place.
        let program = self.home.join("bin/piecrust-session");
        let mut bytes = fs::read(&program)?;
        bytes.push(0);
        let new = self.home.join("bin/new");
        fs::copy(&program, &new)?;
        fs::write(&new, bytes)?;
        fs::rename(new, program)
    }
}

impl Drop for RealHome {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.home));
    }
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
    let nested = Command::new("/usr/bin/sandbox-exec")
        .args(["-p", "(version 1)(allow default)", "/usr/bin/true"])
        .stderr(Stdio::null())
        .status()?;
    if nested.success() {
        return Ok(true);
    }
    if std::env::var_os("CI").is_some() {
        return Err(io::Error::other(
            "sandbox-exec cannot start a sandbox here, and CI must",
        ));
    }
    writeln!(
        io::stderr(),
        "\n!!! TEST SKIPPED: this process is itself sandboxed, so sandbox-exec cannot start a \
         sandbox. NOTHING was tested. Run scripts/gate.sh full outside a sandbox. !!!\n"
    )?;
    Ok(false)
}
