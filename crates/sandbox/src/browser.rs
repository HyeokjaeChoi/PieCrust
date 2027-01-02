//! The user's own Chrome, started outside the sandbox to show pages. It brings a sandbox of its
//! own, which does not come up inside this one.
//!
//! Whoever starts it speaks with it over two pipes and over nothing else: there is no port that
//! another program could find. It ends by itself when they close, however this process dies.

use std::ffi::OsStr;
use std::io::{self, Read};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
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
    /// The home, by the name it was given and by the one without links.
    homes: Vec<PathBuf>,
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
        let mut homes = vec![home.to_owned()];
        homes.extend(home.canonicalize().ok().filter(|real| real != home));
        match (chrome.stdin.take(), chrome.stdout.take()) {
            (Some(to), Some(from)) => {
                let it = Self {
                    chrome,
                    lives,
                    homes,
                };
                Ok((it, to, from))
            }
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
        end_handlers(&self.homes, LAST_WORDS)
    }
}

/// Chrome's crash handler leaves Chrome's group, and goes by itself a moment after Chrome. Waits
/// for those of these homes, and kills what is still there after `patience`.
fn end_handlers(homes: &[PathBuf], patience: Duration) -> io::Result<()> {
    let begun = Instant::now();
    loop {
        // Listed right before the signal, so that a number that went to another is not hit.
        let left = handlers(homes)?;
        if left.is_empty() {
            return Ok(());
        }
        if begun.elapsed() > patience * 2 {
            return Err(io::ErrorKind::TimedOut.into());
        }
        if begun.elapsed() > patience {
            for handler in left {
                let _gone_already = os::signal(handler, libc::SIGKILL);
            }
        }
        #[expect(
            clippy::disallowed_methods,
            reason = "nothing tells when they are gone"
        )]
        thread::sleep(LOOK);
    }
}

/// The crash handlers of this user whose database is in one of these homes.
fn handlers(homes: &[PathBuf]) -> io::Result<Vec<i32>> {
    #[expect(
        clippy::disallowed_methods,
        reason = "no other way to find what has left the group"
    )]
    let mut ps = Command::new("/bin/ps");
    // `x` without `a`: the processes of this user and of nobody else.
    let list = ps
        .args(["xww", "-o", "pid=,command="])
        .env_clear()
        .output()?;
    if !list.status.success() {
        return Err(io::Error::other("ps failed"));
    }
    let databases: Vec<String> = homes
        .iter()
        .map(|home| format!(" --database={}/", home.display()))
        .collect();
    let handler = |line: &str| {
        let (number, command) = line.trim_start().split_once(' ')?;
        // The path of the program may have spaces in it; its first argument begins with a dash.
        let program = command.split(" -").next()?;
        let ours = program.ends_with("/chrome_crashpad_handler")
            && databases.iter().any(|it| command.contains(it));
        number.parse().ok().filter(|_| ours)
    };
    Ok(String::from_utf8_lossy(&list.stdout)
        .lines()
        .filter_map(handler)
        .collect())
}

#[cfg(test)]
mod tests {
    use std::hash::{BuildHasher, RandomState};

    use super::*;

    /// A process with this name and this argument, which stays as long as its input is open.
    fn stays(name: &str, argument: &str) -> Child {
        #[expect(clippy::disallowed_methods, reason = "the processes to tell apart")]
        let mut shell = Command::new("/bin/sh");
        shell.arg0(name).args(["-s", "--", argument]);
        shell.stdin(Stdio::piped()).spawn().unwrap()
    }

    #[test]
    fn cp24_end_of_the_browser_kills_a_process_that_is_not_surely_its_own() {
        let home = format!("/nowhere/pc {:016x}", RandomState::new().hash_one(0_u8));
        let handler = "/Apps/Some Chrome.app/chrome_crashpad_handler";
        let database = format!("--database={home}/Crashpad");
        let mut ours = stays(handler, &database);
        let mut foreign = [
            stays(handler, &format!("--database={home}-other/Crashpad")),
            stays(handler, &format!("--metrics-dir={home}/Crashpad")),
            stays("/bin/another", &database),
        ];
        let homes = [PathBuf::from(home)];
        let number = i32::try_from(ours.id()).unwrap();
        // It takes a moment until a process goes by its own name.
        let until = Instant::now() + Duration::from_secs(10);
        while handlers(&homes).unwrap() != [number] {
            assert!(Instant::now() < until, "not found");
        }
        // It does not go by itself, so it is killed. Nobody else is.
        let open = ours.stdin.take();
        let reap = thread::spawn(move || ours.wait().unwrap());
        end_handlers(&homes, Duration::from_millis(100)).unwrap();
        assert!(!reap.join().unwrap().success());
        drop(open);
        for other in &mut foreign {
            assert!(other.try_wait().unwrap().is_none(), "{other:?}");
            other.kill().unwrap();
            other.wait().unwrap();
        }
    }
}
