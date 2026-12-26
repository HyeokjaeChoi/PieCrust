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
                format!("{git_dir}에서 일하던 지난 세션이 갑자기 끝났습니다. {brought}")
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
                "세션이 워크스페이스에 git 저장소를 만들었거나 고쳤습니다. git은 거기 적힌 명령을 \
                 돌리므로 {from}의 이름을 {to}로 바꿨습니다. 믿는 저장소라면 이름을 되돌리세요."
            )
        });
        let unchecked = self.unchecked.iter().map(|place| {
            let place = quoted(place);
            format!(
                "세션이 {place}에 저장소를 남겼는지 확인하지 못했습니다. 거기서 git을 쓰기 전에 \
                 살펴보세요."
            )
        });
        let mut lines: Vec<String> = renamed.take(LINES).collect();
        if let Some(more @ 1..) = self.renamed.len().checked_sub(LINES) {
            lines.push(format!(
                "{more}개를 더 바꿨습니다. 새 이름에 \".piecrust-\"가 들어 있습니다."
            ));
        }
        lines.extend(unchecked.take(LINES));
        if let Some(more @ 1..) = self.unchecked.len().checked_sub(LINES) {
            lines.push(format!("확인하지 못한 곳이 {more}개 더 있습니다."));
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
                "끝난 세션의 새 commit을 저장소로 옮기지 못했습니다: {why}. {directory}에 남아 \
                 있고, 다음 세션을 시작할 때 다시 옮깁니다."
            ),
            Stays::Record(why) => write!(
                f,
                "끝난 세션의 마지막 대화를 저장하지 못했습니다: {why}. {directory}에 남아 있고, \
                 다음 세션을 시작할 때 다시 저장합니다."
            ),
            Stays::Files(why) => write!(
                f,
                "끝난 세션의 파일을 {directory}에서 지우지 못했습니다: {why}. 다음 세션을 시작할 \
                 때 다시 지웁니다."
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
                "commit하지 않은 변경이 {reference}에 있습니다: {because}. 되살리려면 그 이름으로 \
                 `git stash apply`를 하세요.",
                reference = quoted(reference)
            ),
            Landed::Moved => write!(
                f,
                "branch {branch}를 세션의 commit {commit}으로 옮겼습니다."
            ),
            Landed::Kept { reference, because } => write!(
                f,
                "세션이 {branch}에 만든 commit은 {reference}에 있습니다. 사용자의 branch는 그대로 \
                 두었습니다: {because}.",
                reference = quoted(reference)
            ),
        }
    }
}

impl fmt::Display for Kept {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AnotherBranch => f.write_str("세션이 시작한 branch가 아닙니다"),
            Self::Stash => f.write_str("세션이 `git stash`로 치워 두었습니다"),
            Self::CheckedOutAnother => {
                f.write_str("세션을 시작할 때와 다른 branch가 checkout되어 있습니다")
            }
            Self::OtherWorktree => f.write_str("다른 worktree가 이 branch를 checkout했습니다"),
            Self::MovedMeanwhile => f.write_str("세션에 없는 commit이 branch에 있습니다"),
            Self::MovedBack => f.write_str(
                "그사이 branch를 되돌렸으므로, 옮기면 버린 것이 돌아올 수 있습니다. 필요하면 그 \
                 이름을 merge하세요",
            ),
            Self::NotAhead => f.write_str("branch에 있는 commit을 세션이 고쳐 썼습니다"),
            Self::Staged => f.write_str("stage해 둔 변경과 부딪칩니다"),
            Self::Locked => f.write_str(
                "저장소에서 다른 git이 일하고 있거나, 강제로 끝난 git이 index.lock이나 branch의 \
                 .lock 파일을 남겼습니다",
            ),
            Self::ClosedFile(path) => write!(
                f,
                "세션에 닫힌 파일이나 워크스페이스의 폴더인 {}을 더하거나 바꿉니다. 거기 든 것을 먼저 \
                 살펴보세요. merge하거나 apply하면 git이 사용자의 것을 그것으로 바꾸고, 폴더라면 안에 \
                 든 것까지 모두 바꿉니다",
                quoted(path)
            ),
        }
    }
}

impl fmt::Display for NotBrought {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SubmoduleLink(commit) => {
                write!(f, "commit {commit}이 submodule link를 더하거나 바꿉니다")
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

impl WithoutGit {
    pub(crate) const PREFIX: &str = "이 세션에서는 git을 쓸 수 없습니다: ";
}

impl fmt::Display for WithoutGit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(Self::PREFIX)?;
        match self {
            Self::NotTheRoot => f.write_str(
                "폴더가 git 저장소의 뿌리가 아닙니다. 뿌리에서 시작하거나 여기서 먼저 `git init`을 \
                 하세요",
            ),
            Self::Sparse => f.write_str("저장소가 sparse checkout입니다"),
            Self::OldGit(version) => write!(
                f,
                "이 git은 {}입니다. 세션의 commit을 꺼내려면 git 2.34 이상이 필요합니다. git을, \
                 macOS에서는 Command Line Tools를 업데이트하세요",
                quoted(version)
            ),
            Self::Borrows(store) => write!(
                f,
                "저장소가 {}에서 object를 빌립니다. 믿는 저장소라면 정책의 read_paths에 그 폴더를 \
                 더하세요",
                quoted(&store.to_string_lossy())
            ),
        }
    }
}
