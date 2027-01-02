//! The user's own Chrome, started outside the sandbox to show pages. It brings a sandbox of its
//! own, which does not come up inside this one.
//!
//! Whoever starts it speaks with it over two pipes and over nothing else: there is no port that
//! another program could find. It ends by itself when they close, however this process dies.

use std::ffi::OsStr;
use std::io::{self, Read};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use crate::os;

/// Puts the pipes where Chrome looks for them: it reads from 3 and writes to 4. The third one
/// nobody writes to, and it closes once Chrome is gone. The shell becomes Chrome, so that the
/// process that is waited for is Chrome itself.
const HAND_OVER: &str = r#"exec "$@" 3<&0 4>&1 5>&2 </dev/null >/dev/null 2>&1"#;
/// How long it may take to end by itself. It took 0.2 seconds, and it then takes its folder in the
/// system's directory for temporary files with it. After SIGTERM it leaves that behind.
const LAST_WORDS: Duration = Duration::from_secs(3);
/// How often to look whether its other processes are gone. Nothing tells.
const LOOK: Duration = Duration::from_millis(10);

/// A Chrome that runs. It goes on when this is dropped, until its pipes close.
#[derive(Debug)]
pub struct Browser {
    chrome: Child,
    lives: Option<ChildStderr>,
}

impl Browser {
    /// Starts `program`. `home` is the directory that takes the place of the user's, for whatever
    /// Chrome keeps outside its profile. Nothing of this process's environment goes with it.
    pub fn start<S: AsRef<OsStr>>(
        program: &Path,
        arguments: impl IntoIterator<Item = S>,
        home: &Path,
    ) -> io::Result<(Self, ChildStdin, ChildStdout)> {
        #[expect(
            clippy::disallowed_methods,
            reason = "the one place that starts the user's browser"
        )]
        let mut shell = Command::new("/bin/sh");
        shell
            .args(["-c", HAND_OVER, "sh"])
            .arg(program)
            .args(arguments)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("LANG", "en_US.UTF-8")
            .env("HOME", home)
            // On Linux Chrome makes a socket in it, whose whole path may have 107 bytes and no more.
            // It keeps to the directory that it is started in.
            .env(
                "TMPDIR",
                if cfg!(target_os = "linux") {
                    Path::new(".")
                } else {
                    home
                },
            )
            // macOS asks the system for the home, and the variable alone does not change it.
            .env("CFFIXED_USER_HOME", home)
            .current_dir(home)
            // Its other processes stay in it, so that none is left behind.
            .process_group(0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut chrome = shell.spawn()?;
        let lives = chrome.stderr.take();
        match (chrome.stdin.take(), chrome.stdout.take()) {
            (Some(to), Some(from)) => Ok((Self { chrome, lives }, to, from)),
            _ => Err(io::ErrorKind::BrokenPipe.into()),
        }
    }

    /// Waits until it is gone, and kills it if it does not go by itself. What was written to it
    /// has to be closed before, or it stays until it is killed.
    pub fn end(mut self) -> io::Result<()> {
        let (gone, end) = mpsc::sync_channel(1);
        if let Some(mut lives) = self.lives.take() {
            let wait = move || {
                let _closed = lives.read(&mut [0]);
                let _late = gone.send(());
            };
            // Without a thread it is killed at once.
            drop(thread::Builder::new().spawn(wait));
        }
        let _killed_then = end.recv_timeout(LAST_WORDS);
        // Before it is waited for: until then nobody else gets its number.
        let group = i32::try_from(self.chrome.id()).map_err(io::Error::other)?;
        let _all_gone = os::signal(-group, libc::SIGKILL);
        self.chrome.wait()?;
        // A process that still lives would write into the directory that is taken away next.
        let until = Instant::now() + LAST_WORDS;
        while os::signal(-group, 0).is_ok() {
            if until < Instant::now() {
                return Err(io::ErrorKind::TimedOut.into());
            }
            #[expect(
                clippy::disallowed_methods,
                reason = "nothing tells when they are gone"
            )]
            thread::sleep(LOOK);
        }
        Ok(())
    }
}
