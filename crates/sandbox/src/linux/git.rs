//! Runs the host's git without a hook, without a setting of the machine or the user, and
//! without a way to reach a network or start a helper.

use std::fmt::Display;
use std::io;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use super::read_all;

const GIT: &str = "/usr/bin/git";
/// Enough to index the largest bundle that is accepted.
const TIME: Duration = Duration::from_mins(10);
/// The listing of an index with some millions of files.
const ANSWER_LIMIT: u64 = 512 << 20;
/// For every run. The command line wins over every file, so the repository's own settings, or
/// a file in the workspace that they include, cannot name a program for these.
const SETTINGS: [&str; 5] = [
    "core.hooksPath=/dev/null",
    "core.fsmonitor=false",
    "gc.auto=0",
    "maintenance.auto=false",
    "fetch.fsckObjects=true",
];

/// What git answered.
pub(super) struct Answer {
    pub(super) code: Option<i32>,
    pub(super) stdout: Vec<u8>,
    /// The beginning of what it wrote to stderr.
    pub(super) said: String,
}

impl Answer {
    /// The one line that a command which succeeded has written.
    pub(super) fn line(self) -> Result<String, String> {
        if self.code != Some(0) {
            return Err(self.said);
        }
        let text = String::from_utf8(self.stdout).map_err(|error| error.to_string())?;
        Ok(text.trim_end_matches('\n').to_owned())
    }
}

/// Runs git on this repository, in `directory`. The repository is named, never looked for:
/// looking for one would find whatever has been planted on the way.
pub(super) fn git(directory: &Path, git_dir: &Path, arguments: &[&str]) -> io::Result<Answer> {
    #[expect(
        clippy::disallowed_methods,
        reason = "git is the only program that reads a repository as the user's git does"
    )]
    let mut command = Command::new(GIT);
    command
        .arg("--git-dir")
        .arg(git_dir)
        .args(SETTINGS.iter().flat_map(|setting| ["-c", setting]))
        .args(arguments)
        .env_clear()
        .envs([
            ("PATH", "/usr/bin:/bin"),
            ("LC_ALL", "C"),
            ("GIT_CONFIG_NOSYSTEM", "1"),
            ("GIT_CONFIG_GLOBAL", "/dev/null"),
            ("GIT_ATTR_NOSYSTEM", "1"),
            // A bundle on disk counts as `file`. Every other protocol is closed, also to a
            // repository that would fetch a missing object by itself.
            ("GIT_ALLOW_PROTOCOL", "file"),
            ("GIT_NO_LAZY_FETCH", "1"),
            ("GIT_NO_REPLACE_OBJECTS", "1"),
            ("GIT_OPTIONAL_LOCKS", "0"),
            ("GIT_TERMINAL_PROMPT", "0"),
            // For the reflog of a branch that is moved.
            ("GIT_COMMITTER_NAME", "PieCrust"),
            ("GIT_COMMITTER_EMAIL", "piecrust@localhost"),
        ])
        .current_dir(directory)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn()?;
    let read = read_all(
        child.stdout.take(),
        child.stderr.take(),
        Vec::new(),
        ANSWER_LIMIT,
        TIME,
    );
    if read.is_err() {
        // It may still be running, and nobody reads what it writes.
        child.kill()?;
    }
    let status = child.wait()?;
    let (stdout, said) = read?;
    Ok(Answer {
        code: status.code(),
        stdout,
        said: said.trim().to_owned(),
    })
}

/// For the sentence that tells the user what git said.
pub(super) fn problem(error: impl Display) -> String {
    format!("git: {error}")
}
