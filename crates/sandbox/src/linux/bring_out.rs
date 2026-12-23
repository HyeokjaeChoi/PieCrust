//! Brings the commits of a session from its private git directory into the user's repository.
//!
//! Everything in the private git directory was written by the program inside, its settings
//! too. So the git that reads it runs in a sandbox of its own, and only a bundle leaves that.
//! The host's git takes the bundle apart in an empty repository beside the policy file, with
//! none of its settings from anywhere that the sandbox writes. What passes the checks goes
//! into the user's repository under a name of its own first. Then the user's branch moves, if
//! nobody else has moved it. The files of the workspace are never written: the session worked
//! in them already, and what the user has there stays.
//!
//! Nothing here is about Linux but the sandbox that makes the bundle. The rest belongs in
//! `boundary` once a second system needs it.

use std::ffi::OsStr;
use std::fmt;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::git::{Answer, git, problem};
use super::options::Options;
use super::read_all;
use super::relay::SOCKETS;
use super::repository::{Repository, make};
use super::start::launch;
use crate::Ended;

/// The largest bundle that is taken, in bytes.
const BUNDLE_LIMIT: u64 = 2 << 30;
const BUNDLE_TIME: Duration = Duration::from_mins(10);
/// Branches that one session may bring.
const BRANCHES: usize = 64;

/// The commits that one session makes. See [`crate::Cleared::commits`].
#[derive(Debug, Clone)]
pub struct Commits {
    repository: Repository,
    helper: String,
    state_dir: PathBuf,
    tag: String,
}

/// One branch of the session that has new commits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Brought {
    /// Its full name, or `HEAD` for commits on no branch.
    pub branch: String,
    /// The last commit.
    pub commit: String,
    pub landed: Landed,
}

/// Where the commits are now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Landed {
    /// On the user's own branch, which moved forward.
    Moved,
    /// Under this ref in the user's repository, and no branch moved.
    Kept { reference: String, because: Kept },
}

/// Why the user's branch did not move.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kept {
    /// It is not the branch that the session started on.
    AnotherBranch,
    /// The user has another branch checked out now, or none.
    CheckedOutAnother,
    /// The branch moved outside the session meanwhile.
    MovedMeanwhile,
    /// The session rewrote commits that the user has.
    NotAhead,
    /// Changes that the user has staged are in the way. Holds what git said.
    Staged(String),
}

/// Why nothing was brought out. The commits are still in the session directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotBrought {
    /// A commit adds a link to another repository or changes one. Holds git's line about it.
    SubmoduleLink(String),
    Failed(String),
}

impl fmt::Display for Kept {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AnotherBranch => f.write_str("the session made this branch itself"),
            Self::CheckedOutAnother => {
                f.write_str("another branch is checked out than when the session started")
            }
            Self::MovedMeanwhile => f.write_str("the branch has moved since the session started"),
            Self::NotAhead => f.write_str("the session rewrote commits that the branch has"),
            Self::Staged(said) => write!(f, "staged changes are in the way: {said}"),
        }
    }
}

impl fmt::Display for NotBrought {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SubmoduleLink(line) => {
                write!(f, "a commit adds or changes a submodule link: {line}")
            }
            Self::Failed(said) => write!(f, "the commits could not be brought out: {said}"),
        }
    }
}

impl From<String> for NotBrought {
    fn from(said: String) -> Self {
        Self::Failed(said)
    }
}

/// The empty repository, removed when it is no longer needed.
struct Staging(PathBuf);

impl Drop for Staging {
    fn drop(&mut self) {
        // What stays behind holds the user's own commits, in a place that only they can read.
        drop(fs::remove_dir_all(&self.0));
    }
}

/// The answer of a git command that has to succeed.
fn succeeded(answer: io::Result<Answer>) -> Result<String, NotBrought> {
    Ok(answer.map_err(problem)?.line().map_err(problem)?)
}

/// git's line about the first link to another repository that these changes make.
///
/// `git log --raw -c` writes a colon for each parent, then the mode in each parent and the new
/// mode. Of a merge it lists only what differs from every parent.
fn submodule_link(changes: &str) -> Option<&str> {
    changes.lines().find(|line| {
        let modes = line.trim_start_matches(':');
        let parents = line.len() - modes.len();
        modes.split(' ').nth(parents) == Some("160000")
    })
}

impl Commits {
    pub(super) fn new(repository: Repository, helper: &str, state_dir: &Path, tag: String) -> Self {
        Self {
            repository,
            helper: helper.to_owned(),
            state_dir: state_dir.to_owned(),
            tag,
        }
    }

    /// Brings every new commit into the user's repository and says where each branch went. May
    /// be called again, during the session too: it then brings what is new since.
    ///
    /// Commits inside a submodule stay behind.
    pub fn bring_out(&mut self) -> Result<Vec<Brought>, NotBrought> {
        let staging = Staging(self.state_dir.join(format!("bring-out-{}", self.tag)));
        // Left by a call that was interrupted.
        match fs::remove_dir_all(&staging.0) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                return Err(NotBrought::Failed(error.to_string()));
            }
            _ => {}
        }
        make(&staging.0)?;
        let bundle = staging.0.join("in.bundle");
        if !self.bundle(&bundle)? {
            return Ok(Vec::new());
        }
        let checked = self.check(&staging.0)?;
        if checked.is_empty() {
            return Ok(Vec::new());
        }

        let host = &self.repository.host.git_dir;
        let mut arguments: Vec<String> = [
            "fetch",
            "--quiet",
            "--no-tags",
            "--no-prune",
            "--no-write-fetch-head",
            "--no-recurse-submodules",
            // Wins over a setting that names a program for this address.
            "--upload-pack=git-upload-pack",
            "--",
        ]
        .map(str::to_owned)
        .to_vec();
        arguments.push(staging.0.join("repo").display().to_string());
        arguments.extend(
            checked
                .iter()
                .enumerate()
                .map(|(index, (branch, _))| format!("+refs/in/{index}:{}", self.reference(branch))),
        );
        let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
        succeeded(git(&staging.0, host, &arguments))?;

        let mut brought = Vec::new();
        for (branch, commit) in checked {
            let reference = self.reference(&branch);
            let landed = match self.advance(&branch, &commit)? {
                None => {
                    succeeded(git(
                        Path::new("/"),
                        &self.repository.host.git_dir,
                        &["update-ref", "-d", &reference, &commit],
                    ))?;
                    self.repository.host.start = Some(commit.clone());
                    Landed::Moved
                }
                Some(because) => Landed::Kept { reference, because },
            };
            brought.push(Brought {
                branch,
                commit,
                landed,
            });
        }
        Ok(brought)
    }

    /// Where the commits of this branch are kept in the user's repository.
    fn reference(&self, branch: &str) -> String {
        let name = branch.strip_prefix("refs/").unwrap_or(branch);
        format!("refs/piecrust/{}/{name}", self.tag)
    }

    /// Writes the new commits of all branches into a file. `false` if there are none.
    fn bundle(&self, file: &Path) -> Result<bool, NotBrought> {
        // Branches and HEAD, whether or not HEAD is on one.
        let mut which = vec!["--exclude=refs/[!h]*", "--all"];
        let start = self.repository.host.start.as_ref();
        let known = start.map(|start| format!("^{start}"));
        which.extend(known.as_deref());

        let mut first = vec!["rev-list", "--max-count=1"];
        first.extend(&which);
        if self.confined(&first, Vec::new(), 4096)?.is_empty() {
            return Ok(false);
        }
        let mut all = vec!["bundle", "create", "--quiet", "-"];
        all.extend(&which);
        let sink = File::create_new(file).map_err(problem)?;
        self.confined(&all, sink, BUNDLE_LIMIT)?;
        Ok(true)
    }

    /// Runs git on the private git directory, in a sandbox that holds nothing else, and
    /// collects its answer.
    fn confined<S: io::Write + Send + 'static>(
        &self,
        arguments: &[&str],
        sink: S,
        limit: u64,
    ) -> Result<S, String> {
        let mut options = Options::new(None);
        if !Path::new(&self.helper).starts_with("/usr") {
            options.bind_read_only(&self.helper, &self.helper);
        }
        self.repository.show_for_reading(&mut options);
        let git_dir = format!("--git-dir={SOCKETS}/git");
        let mut words = vec![OsStr::new(&git_dir)];
        words.extend(arguments.iter().map(OsStr::new));
        let mut running = launch(
            &options.finish(Path::new("/")),
            &[],
            &self.helper,
            OsStr::new("/usr/bin/git"),
            &words,
            &[
                ("PATH", "/usr/bin:/bin"),
                ("LC_ALL", "C"),
                ("GIT_CONFIG_NOSYSTEM", "1"),
                ("GIT_CONFIG_GLOBAL", "/dev/null"),
                ("GIT_NO_LAZY_FETCH", "1"),
                ("GIT_NO_REPLACE_OBJECTS", "1"),
            ],
        )
        .map_err(problem)?;
        let read = read_all(
            running.stdout.take(),
            running.stderr.take(),
            sink,
            limit,
            BUNDLE_TIME,
        );
        let ended = running.end().map_err(problem)?;
        let (sink, said) = read.map_err(problem)?;
        if ended != Ended::Exited(0) {
            return Err(problem(said.trim()));
        }
        Ok(sink)
    }

    /// Unpacks the bundle in an empty repository and judges what is in it. Returns each branch
    /// with its last commit; the commit of the branch at place `n` is `refs/in/<n>` there.
    fn check(&self, staging: &Path) -> Result<Vec<(String, String)>, NotBrought> {
        let repo = staging.join("repo");
        self.repository.host.empty(&repo)?;
        let run = |arguments: &[&str]| git(staging, &repo, arguments);

        let listed = succeeded(run(&["bundle", "list-heads", "in.bundle"]))?;
        let mut branches: Vec<(&str, &str)> = Vec::new();
        let mut detached = None;
        for line in listed.lines() {
            match line.split_once(' ') {
                Some((commit, "HEAD")) => detached = Some(commit),
                Some((commit, name)) if name.starts_with("refs/heads/") => {
                    branches.push((name, commit));
                }
                // The other names that the filter lets through are of no use to the user.
                _ => {}
            }
        }
        if let Some(commit) = detached
            && !branches.iter().any(|(_, of_branch)| *of_branch == commit)
        {
            branches.push(("HEAD", commit));
        }
        if branches.len() > BRANCHES {
            return Err(NotBrought::Failed(format!(
                "the session made more than {BRANCHES} branches"
            )));
        }
        if branches.is_empty() {
            // Without a name `fetch` would choose one itself.
            return Ok(Vec::new());
        }
        let mut arguments = vec![
            "fetch",
            "--quiet",
            "--no-tags",
            "--no-write-fetch-head",
            "--no-recurse-submodules",
            "in.bundle",
        ];
        // git refuses a name that is none.
        let wanted: Vec<String> = branches
            .iter()
            .enumerate()
            .map(|(index, (name, _))| format!("{name}:refs/in/{index}"))
            .collect();
        arguments.extend(wanted.iter().map(String::as_str));
        succeeded(run(&arguments))?;

        let mut checked = Vec::new();
        for (index, (name, _)) in branches.iter().enumerate() {
            let reference = format!("refs/in/{index}");
            if succeeded(run(&["cat-file", "-t", &reference]))? != "commit" {
                return Err(NotBrought::Failed(format!("{name} is no commit")));
            }
            let commit = succeeded(run(&["rev-parse", "--verify", &reference]))?;
            checked.push(((*name).to_owned(), commit));
        }
        let mut arguments = vec![
            "log",
            "--raw",
            "-c",
            "--no-renames",
            "--no-abbrev",
            "--format=",
            "--glob=refs/in/*",
        ];
        let start = self.repository.host.start.as_ref();
        let known = start.map(|start| format!("^{start}"));
        arguments.extend(known.as_deref());
        match submodule_link(&succeeded(run(&arguments))?) {
            Some(line) => Err(NotBrought::SubmoduleLink(line.to_owned())),
            None => Ok(checked),
        }
    }

    /// Moves the user's branch forward, or says why it stays. The commit is in the repository.
    fn advance(&self, branch: &str, commit: &str) -> Result<Option<Kept>, NotBrought> {
        let host = &self.repository.host;
        let run = |arguments: &[&str]| git(Path::new("/"), &host.git_dir, arguments);
        if host.branch.as_deref() != Some(branch) {
            return Ok(Some(Kept::AnotherBranch));
        }
        let checked_out = run(&["symbolic-ref", "--quiet", "HEAD"]).map_err(problem)?;
        if checked_out.line().ok().as_deref() != Some(branch) {
            return Ok(Some(Kept::CheckedOutAnother));
        }
        let now = run(&["rev-parse", "--quiet", "--verify", branch]).map_err(problem)?;
        if now.line().ok() != host.start {
            return Ok(Some(Kept::MovedMeanwhile));
        }

        // The index goes first. If this is cut short in between, `git status` shows the new
        // commits as staged changes, and not as staged removals of them.
        let read = match &host.start {
            Some(start) => {
                let ahead = run(&["merge-base", "--is-ancestor", start, commit]);
                match ahead.map_err(problem)? {
                    Answer { code: Some(0), .. } => {}
                    Answer { code: Some(1), .. } => return Ok(Some(Kept::NotAhead)),
                    failed => return Err(NotBrought::Failed(problem(failed.said))),
                }
                // Keeps what is staged and fails if the commits touch it. `-i` leaves the
                // files of the workspace out of it.
                run(&["read-tree", "-i", "-m", start, commit])
            }
            // The first commits of a new repository.
            None if succeeded(run(&["ls-files"]))?.is_empty() => run(&["read-tree", commit]),
            None => {
                return Ok(Some(Kept::Staged(
                    "the repository has no commit".to_owned(),
                )));
            }
        };
        if let Err(said) = read.map_err(problem)?.line() {
            return Ok(Some(Kept::Staged(said)));
        }
        // Compares and swaps: all zeros mean that the branch may not exist.
        let before = host
            .start
            .clone()
            .unwrap_or_else(|| "0".repeat(commit.len()));
        let moved = run(&[
            "update-ref",
            "-m",
            "piecrust: commits of a session",
            branch,
            commit,
            &before,
        ]);
        if moved.map_err(problem)?.line().is_ok() {
            return Ok(None);
        }
        // Somebody was faster. Takes back the index alone.
        succeeded(match &host.start {
            Some(start) => run(&["read-tree", "-i", "-m", commit, start]),
            None => run(&["read-tree", "--empty"]),
        })?;
        Ok(Some(Kept::MovedMeanwhile))
    }
}

#[cfg(test)]
mod tests {
    use super::submodule_link;

    #[test]
    fn cp04_submodule_link_in_a_merge_is_overlooked() {
        let changes = ":000000 100644 0000 1111 A\tfile\n\
                       ::100644 100644 160000 1111 2222 3333 MM\tevil\n";
        let found = submodule_link(changes);
        assert_eq!(found, changes.lines().nth(1));
        // The twins: a link that is removed, and a file whose name looks like a mode.
        let twins = ":160000 000000 1111 0000 D\tgone\n\n:100644 100644 1 2 M\t 160000\n";
        assert_eq!(submodule_link(twins), None);
    }
}
