//! What the panel for git shows: where the user's repository is, and what became of the commits
//! and pushes of this session.

use std::fmt;

use piecrust_core::{Source, Sourced, Text};
use serde::{Deserialize, Serialize};

/// All of it is what the session process finds in the user's repository and in the journal of the
/// approvals, but for [`Wrote`]. Nothing of it needs a network.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Git {
    /// The branch that is checked out, or `None` if HEAD is on none.
    pub branch: Option<Text>,
    /// The commit at HEAD, if there is one yet.
    pub head: Option<Text>,
    pub upstream: Option<Upstream>,
    /// Those that the repository did not have when this session was opened, the newest first.
    pub commits: Vec<Commit>,
    /// Why there are more commits than these, as a sentence for the user.
    pub cut: Option<Text>,
    /// Why the last commits could not be brought out, if they could not.
    pub stuck: Option<Text>,
    /// The refs under which commits are kept and that are not merged yet, the newest first.
    pub kept: Vec<Kept>,
    /// How many more of them there are.
    pub more_kept: u32,
    /// The last ones of this session, the newest first.
    pub pushes: Vec<Push>,
}

impl Sourced for Git {
    const SOURCE: Source = Source::Outside;
}

/// Over the kept commits.
pub const KEPT: &str = "먼저 살펴보고 저장소에서 가져오는 명령을 실행하세요. 샌드박스가 막는 \
    파일이 들어 있을 수 있습니다.";

impl Git {
    /// Where the repository is: one line about the branch, and one about its upstream.
    pub fn standing(&self) -> Vec<String> {
        let head = self.head.as_ref().map(short);
        let Some(branch) = &self.branch else {
            let head = head.unwrap_or("모름");
            return vec![format!("브랜치 없이 {head}에 있습니다 (detached HEAD)")];
        };
        let branch = branch.as_str();
        let at = match head {
            Some(head) => format!("{branch} · {head}"),
            None => format!("{branch} · 아직 커밋이 없습니다"),
        };
        let upstream = match &self.upstream {
            None => "따라가는 원격 브랜치가 없습니다".to_owned(),
            Some(Upstream { name, apart }) => {
                let apart = match apart {
                    None => "이제 없습니다".to_owned(),
                    Some((0, 0)) => "같습니다".to_owned(),
                    Some((ahead, 0)) => format!("{ahead}개 앞섬"),
                    Some((0, behind)) => format!("{behind}개 뒤처짐"),
                    Some((ahead, behind)) => format!("{ahead}개 앞섬, {behind}개 뒤처짐"),
                };
                format!("{}: {apart} (마지막 fetch 기준)", name.as_str())
            }
        };
        vec![at, upstream]
    }

    /// Where the rest of the kept commits is.
    pub fn rest(&self) -> Option<String> {
        let more = self.more_kept;
        (more > 0).then(|| format!("{more}개 더 있습니다: git for-each-ref refs/piecrust/"))
    }
}

/// The beginning of an id, for a line that is no command.
fn short(id: &Text) -> &str {
    id.as_str().get(..10).unwrap_or(id.as_str())
}

/// The branch that the user's branch follows, as the last fetch of the user left it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Upstream {
    pub name: Text,
    /// Commits that only the branch has, and that only the upstream has. `None` if the upstream
    /// is gone.
    pub apart: Option<(u32, u32)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Commit {
    pub id: Text,
    pub place: Place,
    /// A push that GitHub has confirmed took it along.
    pub pushed: bool,
    pub wrote: Wrote,
}

/// Where a commit of the session is now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Place {
    /// On the user's branch.
    Branch,
    /// Under a ref of `PieCrust`, for this reason if it can be told.
    Kept(Option<Text>),
    /// In the repository, and no branch or ref of the two leads to it.
    Loose,
    /// Only in the session's own git directory. It is still to be brought out.
    Session,
}

impl fmt::Display for Commit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} · {}", short(&self.id), self.place)?;
        f.write_str(if self.pushed { " · push됨" } else { "" })
    }
}

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Branch => "브랜치에 있음",
            Self::Kept(_) => "따로 보관됨",
            Self::Loose => "브랜치에 없음",
            Self::Session => "아직 저장소로 옮기지 않음",
        })
    }
}

/// What a commit says of itself. Whoever made it chose every word, the time too.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wrote {
    pub subject: Text,
    /// Seconds since 1970.
    pub time: u64,
    /// The first of the files that it changes.
    pub files: Vec<Text>,
    pub more_files: u32,
}

impl Sourced for Wrote {
    const SOURCE: Source = Source::Inside;
}

impl Wrote {
    /// The files that it changes, in one line.
    pub fn changed(&self) -> String {
        let files: Vec<&str> = self.files.iter().map(Text::as_str).collect();
        let files = files.join(", ");
        match (files.is_empty(), self.more_files) {
            (true, _) => "바뀐 파일 없음".to_owned(),
            (false, 0) => files,
            (false, more) => format!("{files} 외 {more}개"),
        }
    }

    /// How long ago that was at this second since 1970.
    pub fn age(&self, now: u64) -> String {
        age(self.time, now)
    }
}

/// How long ago one second since 1970 was at another.
pub(crate) fn age(time: u64, now: u64) -> String {
    let minutes = now.saturating_sub(time) / 60;
    match minutes {
        0 => "방금".to_owned(),
        1..60 => format!("{minutes}분 전"),
        60..1440 => format!("{}시간 전", minutes / 60),
        _ => format!("{}일 전", minutes / 1440),
    }
}

/// A ref under `refs/piecrust/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Kept {
    /// The whole id. It is made of hexadecimal digits.
    pub id: Text,
    /// Of this session, or of an earlier one.
    pub ours: bool,
    /// Uncommitted work that a session has put aside.
    pub stash: bool,
    /// What [`take`](Kept::take) would change of the user's that nobody expects: files that a
    /// sandbox closes, and files of the user in the way. A sentence for the user. It is found
    /// out anew for every look, whichever process has kept the commit.
    pub warning: Option<Text>,
    /// The files are all that `take` brings, and not those of the last commit alone.
    pub wrote: Wrote,
}

impl fmt::Display for Kept {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let whose = if self.ours {
            "이 세션"
        } else {
            "이전 세션"
        };
        write!(f, "{} · {whose}", short(&self.id))?;
        f.write_str(if self.stash { " · stash" } else { "" })
    }
}

impl Kept {
    /// What to look at first: all that [`take`](Self::take) brings. A log would leave out what a
    /// merge has changed. Where git could show only a part, because the two have more than one
    /// commit in common to begin with, it says so and shows nothing.
    pub fn look(&self) -> String {
        match self.stash {
            true => format!("git stash show -p -u {}", self.id.as_str()),
            false => format!("git diff --merge-base HEAD {}", self.id.as_str()),
        }
    }

    /// What brings them into the branch that is checked out. It names the commit and not the ref:
    /// the session chose the end of that name, and a shell obeys some that git takes. With the
    /// option git does not replace an ignored file, but only where the branch just moves forward:
    /// what else would be replaced is in the [`warning`](Self::warning).
    pub fn take(&self) -> String {
        match self.stash {
            true => format!("git stash apply {}", self.id.as_str()),
            false => format!("git merge --no-overwrite-ignore {}", self.id.as_str()),
        }
    }
}

/// A push that the user approved. One that nobody approved was never sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Push {
    pub repository: Text,
    pub branch: Text,
    pub id: Text,
    pub ended: Pushed,
}

impl fmt::Display for Push {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (repository, branch) = (self.repository.as_str(), self.branch.as_str());
        let id = short(&self.id);
        write!(f, "{} · {id} · {repository} · {branch}", self.ended)
    }
}

/// What the journal of the approvals says about a push.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Pushed {
    /// It is on its way.
    Running,
    /// GitHub has confirmed it.
    Done,
    /// GitHub has not moved the branch.
    Refused,
    /// It was stopped before it was sent.
    NotSent,
    /// It may have arrived or not.
    Unknown,
}

impl fmt::Display for Pushed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Running => "보내는 중",
            Self::Done => "완료",
            Self::Refused => "거부됨",
            Self::NotSent => "보내지 않음",
            Self::Unknown => "결과를 모름",
        })
    }
}

/// What the two buttons put into the input. The user may change it, and sends it or not.
pub const ASK_FOR_A_COMMIT: &str =
    "지금까지 바꾼 것을 살펴보고, 알맞은 단위로 나눠 커밋해 줘. push는 하지 마.";
pub const ASK_FOR_A_PR: &str = "이 브랜치의 커밋을 읽고 PR 제목과 본문을 써 줘. 무엇을 왜 \
    바꿨는지와 어떻게 확인했는지를 짧게 적어 줘. PR을 만들거나 push하지는 마.";
