//! Opening a pull request and reading its CI. Only the user causes any of it, and the session
//! process does it out here ([ADR 0023]).
//!
//! What the agent has proposed comes with its call of the tool
//! [`PROPOSE`], in the conversation like any other. It is a draft for the form and sends nothing.
//!
//! [ADR 0023]: https://github.com/HyeokjaeChoi/PieCrust/blob/main/docs/adr/0023-pull-requests.md

use piecrust_core::{Source, Sourced, Text};
use serde::{Deserialize, Serialize};

/// The tool with which the agent proposes a title and a body. It does nothing.
pub const PROPOSE: &str = "propose_pull_request";

/// Seconds from one [`PullAsk::Checks`] to the next while the screen is there to be seen.
pub const LOOK_AGAIN: u64 = 30;

/// A repository and a branch are those of a [`Push`](crate::git::Push) of this session that is
/// [`Done`](crate::git::Pushed::Done). Nothing is asked for any other.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum PullAsk {
    /// What the form shows before the user fills it in.
    Form { repository: Text, branch: Text },
    /// Opens it. The user has pressed the button of a screen that had shown all of these words, as
    /// they are and not as Markdown, and the sentences of [`Form::notices`]. One form opens one at
    /// most, however often this comes.
    Open(Box<Wanted>),
    /// The CI of the branch. Ask only while somebody can see the answer, every [`LOOK_AGAIN`]
    /// seconds as long as [`Checks::goes_on`], or when the user has `pressed`.
    Checks {
        repository: Text,
        branch: Text,
        pressed: bool,
    },
    /// The end of the log of a [`Job`] that was shown, because the user wants to give it to the
    /// agent.
    Log {
        repository: Text,
        branch: Text,
        job: u64,
    },
}

/// What the user wants to open. The words are sent as they are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wanted {
    /// [`Form::id`].
    pub form: String,
    pub base: String,
    pub title: String,
    pub body: String,
    pub draft: bool,
}

/// The answer to the [`PullAsk`] of the same name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum PullFound {
    Form(Result<Box<Form>, Trouble>),
    Open(Opening),
    Checks(Result<Box<Checks>, Trouble>),
    /// For the input of the user, who reads it, changes it and sends it or not. It says itself
    /// whose words it has.
    Log(Result<String, Trouble>),
}

impl PullFound {
    pub(crate) fn failed(ask: &PullAsk, why: Text) -> Self {
        let trouble = Trouble {
            why,
            token_page: None,
            pull_page: None,
            until: None,
        };
        match ask {
            PullAsk::Form { .. } => Self::Form(Err(trouble)),
            // Whoever fails here does not know how far it has come.
            PullAsk::Open(_) => Self::Open(Opening::Unknown { page: None }),
            PullAsk::Checks { .. } => Self::Checks(Err(trouble)),
            PullAsk::Log { .. } => Self::Log(Err(trouble)),
        }
    }
}

/// Why there is nothing to show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trouble {
    /// A sentence for the user.
    pub why: Text,
    /// Where the user makes a token with all rights, if another one may help. A constant.
    pub token_page: Option<String>,
    /// Where the user opens the pull request in their own browser, with no token at all.
    pub pull_page: Option<String>,
    /// The second since 1970 before which GitHub wants no request.
    pub until: Option<u64>,
}

/// What the user has to see beside the words that they write.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Form {
    pub id: String,
    pub repository: Text,
    pub branch: Text,
    /// The default branch of the repository, which the user can change. Empty if it has a name that
    /// cannot be used here.
    pub base: Text,
    /// Everybody can read the repository.
    pub public: bool,
    /// Where the branch is on GitHub now. A pull request names the branch, not the commit.
    pub commit: Text,
    /// Where this session has pushed it, if that is another commit.
    pub pushed: Option<Text>,
    /// It has an open pull request. Show that in the place of the form.
    pub open: Option<Pull>,
}

impl Sourced for Form {
    const SOURCE: Source = Source::Outside;
}

/// Stands where a pull request can be opened.
pub const ONLY_GITHUB: &str = "github.com의 저장소만 됩니다. GitHub Enterprise Server, ghe.com, \
    GitLab은 지원하지 않습니다. fork에서 원본으로 가는 PR은 브라우저에서 여세요.";

impl Form {
    /// Everything that the user has to read before they press the button.
    pub fn notices(&self) -> Vec<String> {
        let seen_by = match self.public {
            true => "누구나 봅니다",
            false => "이 저장소를 볼 수 있는 사람이 모두 봅니다",
        };
        let mut notices = vec![format!(
            "`{}`에 PR이 열리고, {seen_by}.",
            self.repository.as_str()
        )];
        notices.extend(self.other_commit());
        notices.extend(
            [
                "본문의 `@이름`은 그 사람에게 알림을 보냅니다. `Closes #번호`는 병합될 때 그 이슈를 \
                 닫습니다.",
                "PR이 열리면 이 저장소의 workflow가 돌 수 있습니다.",
                "PieCrust는 커밋의 내용을 확인하지 않았습니다.",
            ]
            .map(str::to_owned),
        );
        notices
    }

    /// The line about a branch that is not where this session has left it.
    pub fn other_commit(&self) -> Option<String> {
        other_commit(&self.commit, self.pushed.as_ref())
    }
}

fn other_commit(commit: &Text, pushed: Option<&Text>) -> Option<String> {
    let (now, ours) = (commit.as_str(), pushed?.as_str());
    Some(format!(
        "이 브랜치는 지금 GitHub에서 {now}에 있고, 이 세션이 push한 것은 {ours}입니다."
    ))
}

/// An open pull request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pull {
    pub number: u64,
    pub title: Text,
    pub base: Text,
    pub draft: bool,
    /// It can open without a question: it is of this repository.
    pub page: String,
}

/// What became of a pull request that the user wanted to open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Opening {
    /// Nothing was sent.
    NotSent(Trouble),
    /// Nothing was sent, because the branch is not as the user has seen it. This is how it is, and
    /// their words are still good.
    Changed(Box<Form>),
    Opened {
        pull: Pull,
        /// Its commit is not the one that the user saw: the branch has moved in between.
        moved: bool,
    },
    /// GitHub has not opened it.
    Refused(Trouble),
    /// It may be open. Nothing sends it again but the user, with a new form, which shows it if it
    /// is there by then.
    Unknown {
        /// The pull requests of the repository, for the user to look.
        page: Option<String>,
    },
}

impl Opening {
    /// What to tell the user beside what is in it.
    pub fn words(&self) -> String {
        match self {
            Self::NotSent(why) => format!("보내지 않았습니다. {}", why.why.as_str()),
            Self::Changed(form) if form.open.is_some() => {
                "보내지 않았습니다. 이 브랜치에는 열린 PR이 이미 있습니다.".to_owned()
            }
            Self::Changed(_) => {
                "보내지 않았습니다. 그사이에 브랜치가 움직였습니다. 바뀐 커밋을 보고 \
                                 다시 보내세요."
                    .to_owned()
            }
            Self::Opened { pull, moved: false } => format!("PR을 열었습니다: #{}.", pull.number),
            Self::Opened { pull, moved: true } => format!(
                "PR을 열었습니다: #{}. 그사이에 브랜치가 움직여서, 본 것과 다른 커밋이 들어 있습니다.",
                pull.number
            ),
            Self::Refused(why) => format!("열리지 않았습니다. {}", why.why.as_str()),
            Self::Unknown { .. } => {
                "열렸는지 모릅니다. 아직 보이지 않습니다. 늦게 나타날 수 있습니다. \
                                     양식을 다시 열면 GitHub에 있는지 먼저 봅니다."
                    .to_owned()
            }
        }
    }
}

/// The CI of a branch. Every word in it but the sentences was chosen by whoever may write to the
/// repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Checks {
    /// The commit that all of this is about, where the branch is on GitHub.
    pub commit: Text,
    /// Where this session has pushed it, if that is another commit.
    pub pushed: Option<Text>,
    pub open: Result<Option<Pull>, Trouble>,
    pub actions: Result<Actions, Trouble>,
    pub statuses: Result<Statuses, Trouble>,
    /// The second since 1970 at which it was read.
    pub at: u64,
    /// Nothing is read before this second, because GitHub wants a pause.
    pub paused: Option<u64>,
    /// Whether to ask again after a while.
    pub goes_on: bool,
}

impl Sourced for Checks {
    const SOURCE: Source = Source::Outside;
}

impl Checks {
    /// The line about a branch that is not where this session has left it.
    pub fn other_commit(&self) -> Option<String> {
        other_commit(&self.commit, self.pushed.as_ref())
    }
}

/// The workflows of GitHub Actions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Actions {
    /// How many there are of each kind, and that there can be others. It never says that all is
    /// well. Show the whole of it.
    pub line: Text,
    /// The newest first.
    pub runs: Vec<Run>,
    /// What was not read, as a sentence for the user.
    pub left_out: Option<Text>,
}

/// What a colour may say. The word beside it says more.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Mark {
    Good,
    Bad,
    /// It still runs, waits, was left out, or nobody here knows what it is.
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Run {
    pub name: Text,
    pub standing: Text,
    pub mark: Mark,
    /// It can open without a question: it is of this repository.
    pub page: String,
    /// Those that have failed, if they were read.
    pub failed: Result<Vec<Job>, Trouble>,
}

/// A job that has failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Job {
    /// For [`PullAsk::Log`].
    pub id: u64,
    pub name: Text,
    /// The step that has failed. Without one there is no log to give.
    pub step: Option<Text>,
    /// It can open without a question: it is of this repository.
    pub page: String,
}

/// What apps have said about the commit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Statuses {
    pub line: Text,
    pub all: Vec<Status>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Status {
    pub name: Text,
    pub standing: Text,
    pub mark: Mark,
    pub about: Text,
    /// An address anywhere. Show the whole of it and ask before it opens.
    pub link: Option<String>,
}
