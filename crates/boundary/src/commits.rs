//! What became of the commits of a session, and why a session has no git, in the words that the
//! user gets.
//!
//! These words are PieCrust's own. What the session has chosen, such as the name of a branch or of
//! a file, stands in quotes, with every character escaped that does not show or looks like a
//! space. So does what git says, which may hold such names.

use std::fmt;
use std::path::PathBuf;

use piecrust_policy::display::quoted;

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
    /// It is no branch but what the session has put aside with `git stash`.
    Stash,
    /// The user has another branch checked out now, or none.
    CheckedOutAnother,
    /// Another worktree has the branch checked out too, and its files would stay behind.
    OtherWorktree,
    /// The branch has commits that the session does not have.
    MovedMeanwhile,
    /// The user has taken commits off the branch, or the branch away, and what the session made
    /// after them could bring them back.
    MovedBack,
    /// The session rewrote commits that the user has.
    NotAhead,
    /// Changes that the user has staged are in the way.
    Staged,
    /// Another git holds the user's index or the branch.
    Locked,
    /// They add or change this file, which the sandbox closes: a `.env` file or one of the
    /// policy's `denied_paths`. The session cannot open it, so it has not simply edited it, and
    /// with the commit in place a `git commit -a` or `git checkout .` of the user would hand the
    /// file to the session or replace it. Or they put a file where the workspace has a folder:
    /// `git checkout .` would remove that with all that is in it, a closed file too.
    ClosedFile(String),
}

/// Why nothing was brought out. The commits are still in the session directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotBrought {
    /// This commit adds a link to another repository or changes one.
    SubmoduleLink(String),
    Failed(String),
}

/// What there is to say about a session that is over. Tell the user every line of it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Left {
    /// The user's git directory that the commits are in now, if another process ran the session
    /// and was killed. That may be the one of another workspace.
    pub cut_short: Option<PathBuf>,
    pub brought: Vec<Brought>,
    pub disarmed: Disarmed,
    pub not_removed: Option<NotRemoved>,
}

/// A name that was taken away from a repository, so that git does not see it any more.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Renamed {
    pub from: PathBuf,
    pub to: PathBuf,
}

/// What was done about the repositories that a session has left in the workspace.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Disarmed {
    pub renamed: Vec<Renamed>,
    /// Places that could not be looked at, or changed. A repository there still works.
    pub unchecked: Vec<PathBuf>,
}

/// Of each kind. A session can leave any number.
const LINES: usize = 10;

impl Left {
    /// The lines for the user.
    pub fn lines(&self) -> Vec<String> {
        let brought = self.brought.iter().map(|brought| match &self.cut_short {
            Some(git_dir) => {
                let git_dir = git_dir.display();
                format!("An earlier session on {git_dir} was cut short. {brought}")
            }
            None => brought.to_string(),
        });
        let not_removed = self.not_removed.iter().map(NotRemoved::to_string);
        brought
            .chain(self.disarmed.lines())
            .chain(not_removed)
            .collect()
    }
}

impl Disarmed {
    /// The lines for the user. The session chose the names of its folders, so they stand in
    /// quotes, with every odd character escaped.
    pub fn lines(&self) -> Vec<String> {
        let quoted = |path: &PathBuf| quoted(&path.to_string_lossy());
        let renamed = self.renamed.iter().map(|Renamed { from, to }| {
            let (from, to) = (quoted(from), quoted(to));
            format!(
                "A session has made a git repository in your workspace, or changed one. git would \
                 run what it names, so {from} is {to} now. Give it the old name back if you \
                 trust the repository."
            )
        });
        let unchecked = self.unchecked.iter().map(|place| {
            let place = quoted(place);
            format!(
                "PieCrust could not look for repositories that a session has left in {place}. \
                 Look there before you run git in it."
            )
        });
        let mut lines: Vec<String> = renamed.take(LINES).collect();
        if let Some(more @ 1..) = self.renamed.len().checked_sub(LINES) {
            lines.push(format!(
                "The same was done for {more} more. Their new names have \".piecrust-\" in them."
            ));
        }
        lines.extend(unchecked.take(LINES));
        if let Some(more @ 1..) = self.unchecked.len().checked_sub(LINES) {
            lines.push(format!("The same goes for {more} more places."));
        }
        lines
    }
}

/// The directory of a session that is over, still there. The next start tries again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotRemoved {
    pub directory: PathBuf,
    pub because: Stays,
}

/// Why a session directory stays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stays {
    /// It holds commits that are nowhere else.
    Commits(NotBrought),
    /// It holds the end of the conversation, which could not be saved.
    Record(String),
    /// Removing it did not work.
    Files(String),
}

impl fmt::Display for NotRemoved {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let directory = self.directory.display();
        match &self.because {
            Stays::Commits(why) => write!(
                f,
                "New commits of a session that is over are not in your repository: {why}. They \
                 stay in {directory}, and PieCrust tries again when the next session starts."
            ),
            Stays::Record(why) => write!(
                f,
                "The end of the conversation of a session that is over could not be saved: {why}. \
                 It stays in {directory}, and PieCrust tries again when the next session starts."
            ),
            Stays::Files(why) => write!(
                f,
                "The files of a session that is over could not be removed from {directory}: \
                 {why}. PieCrust tries again when the next session starts."
            ),
        }
    }
}

impl fmt::Display for Brought {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let branch = self
            .branch
            .strip_prefix("refs/heads/")
            .unwrap_or(&self.branch);
        let branch = quoted(branch);
        let commit = self.commit.get(..12).unwrap_or(&self.commit);
        match &self.landed {
            // It may hold the user's own changes: both work on the same files.
            Landed::Kept {
                reference,
                because: because @ Kept::Stash,
            } => write!(
                f,
                "Changes that are not in a commit are at {reference}: {because}. To get them \
                 back, run `git stash apply` with that name.",
                reference = quoted(reference)
            ),
            Landed::Moved => write!(f, "Your branch {branch} is at {commit} of the session now."),
            Landed::Kept { reference, because } => write!(
                f,
                "The commits of the session on {branch} are at {reference}, and your branches \
                 stay as they are: {because}.",
                reference = quoted(reference)
            ),
        }
    }
}

impl fmt::Display for Kept {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AnotherBranch => f.write_str("the session did not start on this branch"),
            Self::Stash => f.write_str("the session has put them aside with `git stash`"),
            Self::CheckedOutAnother => {
                f.write_str("another branch is checked out than when the session started")
            }
            Self::OtherWorktree => f.write_str("another worktree has the branch checked out"),
            Self::MovedMeanwhile => {
                f.write_str("the branch has commits that the session does not have")
            }
            Self::MovedBack => f.write_str(
                "you have moved the branch back since, and these could bring back what you took \
                 off. Merge that name if you want them",
            ),
            Self::NotAhead => f.write_str("the session rewrote commits that the branch has"),
            Self::Staged => f.write_str("changes that you have staged are in the way"),
            Self::Locked => f.write_str(
                "another git is at work in your repository, or one was killed and left index.lock \
                 or the .lock file of the branch",
            ),
            Self::ClosedFile(path) => write!(
                f,
                "they add or change {}, which is closed to the session or a folder in your \
                 workspace. Look at it in them first: if you merge or apply them, git puts their \
                 version in place of yours, also of a folder with all that is in it",
                quoted(path)
            ),
        }
    }
}

impl fmt::Display for NotBrought {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SubmoduleLink(commit) => {
                write!(f, "commit {commit} adds or changes a submodule link")
            }
            Self::Failed(said) => f.write_str(said),
        }
    }
}

impl From<String> for NotBrought {
    fn from(said: String) -> Self {
        Self::Failed(said)
    }
}

/// Why a session has no git, although it starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WithoutGit {
    /// The workspace has no `.git` of its own. A repository above it is not in the sandbox.
    NotTheRoot,
    /// Inside, every file that is left out would look deleted, and `commit -a` would delete
    /// them for good.
    Sparse,
    /// The repository borrows objects from this place, which the policy does not let the
    /// sandbox read. A repository that came from elsewhere may name any folder of the user.
    Borrows(PathBuf),
    /// This version of the host's git cannot do what bringing commits out needs.
    OldGit(String),
}

impl fmt::Display for WithoutGit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("This session has no git: ")?;
        match self {
            Self::NotTheRoot => f.write_str(
                "the folder is not the root of a git repository. Start in the root, or run \
                 `git init` here first",
            ),
            Self::Sparse => f.write_str("the repository is a sparse checkout"),
            Self::OldGit(version) => write!(
                f,
                "this git says {}, and PieCrust needs git 2.34 or later to bring out what a session \
                 has committed. Update git, on macOS the Command Line Tools",
                quoted(version)
            ),
            Self::Borrows(store) => write!(
                f,
                "the repository borrows objects from {}. Add that folder to read_paths in the \
                 policy if you trust the repository",
                quoted(&store.to_string_lossy())
            ),
        }
    }
}
