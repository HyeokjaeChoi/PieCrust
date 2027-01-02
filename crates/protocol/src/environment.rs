use piecrust_core::cost::dollars;
use piecrust_core::{Source, Sourced, Text, images};
use serde::{Deserialize, Serialize};

use crate::git::age;

/// What the sandbox of the session opens, as the session process enforces it now, and what the
/// session runs with. No path of PieCrust's own is in it, and nothing about a key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Environment {
    /// What confines the session on this system.
    pub sandbox: Text,
    pub workspace: Text,
    /// What the policy opens for writing beyond the workspace.
    pub write: Vec<Text>,
    /// What it opens for reading alone.
    pub read: Vec<Text>,
    /// As the policy writes them: `*.host` is the names under the host.
    pub domains: Vec<Text>,
    /// Hosts that the user has approved, for this session.
    pub approved: Vec<Text>,
    pub repositories: Vec<Text>,
    /// Of this computer.
    pub ports: Vec<u16>,
    /// Names and versions.
    pub programs: Vec<(Text, Text)>,
    /// What the proxy has read in the requests to the LLM API that it has sent on since the session
    /// was opened: each model once, that of the last request first.
    pub models: Vec<Text>,
    /// Those that these requests let answer when the model that is asked refuses.
    #[serde(default)]
    pub instead: Vec<Text>,
    /// Every web search that was to leave in this session, the oldest one first. `None` if what an
    /// earlier process of it wrote down cannot be read: then no other one leaves.
    pub searches: Option<Vec<WebSearch>>,
    /// The same for every image. A session process that has none of them does not say so.
    #[serde(default = "no_images")]
    pub images: Option<Vec<NewImage>>,
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "`None` is a list that cannot be read"
)]
fn no_images() -> Option<Vec<NewImage>> {
    Some(Vec::new())
}

/// One web search, as it was written down before it left.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WebSearch {
    /// In seconds since 1970.
    pub at: u64,
    /// As they are sent.
    pub words: Text,
    /// Whether they have left, `None` if nobody knows.
    pub left: Option<bool>,
    /// What the answer says was searched for, where it is something else.
    pub instead: Vec<Text>,
}

/// One new image, as it was written down before its description left.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewImage {
    /// In seconds since 1970.
    pub at: u64,
    /// The description as it is sent.
    pub words: Text,
    /// The company that it was for.
    pub by: Text,
    /// Whether it has left, `None` if nobody knows.
    pub left: Option<bool>,
    /// In millionths of a dollar, `None` if nobody knows.
    pub cost: Option<u64>,
}

impl Sourced for Environment {
    const SOURCE: Source = Source::Outside;
}

/// One part of the panel, the same in every UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub title: &'static str,
    pub lines: Vec<String>,
    /// What else is true of it.
    pub note: &'static str,
    /// The note is something to act on, so it is not folded away with the others.
    pub stays: bool,
}

impl WebSearch {
    /// How long ago it was.
    pub fn age(&self, now: u64) -> String {
        age(self.at, now)
    }

    /// Whether the words have left, if that is not certain.
    pub const fn state(&self) -> Option<&'static str> {
        match self.left {
            Some(true) => None,
            Some(false) => Some("나가지 않음"),
            None => Some("나갔는지 모름"),
        }
    }

    fn line(&self, now: u64) -> String {
        // The state comes before the words, which are the agent's and may say the same.
        let state = self.state();
        let state = state.map_or_else(String::new, |state| format!(" · {state}"));
        let words = format!("{}{state} · {}", self.age(now), self.words.as_str());
        let instead: Vec<&str> = self.instead.iter().map(Text::as_str).collect();
        match &*instead {
            [] => words,
            _ => format!("{words} (검색한 모델이 바꾼 말: {})", instead.join(", ")),
        }
    }
}

impl NewImage {
    /// When it was, for whom and whether it has left.
    pub fn state(&self, now: u64) -> String {
        let state = match self.left {
            Some(true) => "보냄",
            Some(false) => "보내지 않음",
            None => "보냈는지 모름",
        };
        format!("{} · {}에 {state}", age(self.at, now), self.by.as_str())
    }

    /// What it costs, if it may have left.
    pub fn price(&self) -> Option<String> {
        (self.left != Some(false)).then(|| match self.cost {
            Some(cost) => format!("약 {}", dollars(cost)),
            None => "비용 모름".to_owned(),
        })
    }

    fn line(&self, now: u64) -> String {
        // The state comes before the words, which are the agent's and may say the same.
        let price = self.price();
        let price = price.map_or_else(String::new, |price| format!(" · {price}"));
        format!("{}{price} · {}", self.state(now), self.words.as_str())
    }
}

impl Environment {
    /// `chosen` is the model that the UI shows as the one in use. pi says which that is, and code
    /// inside can ask another one all the same. `now` is in seconds since 1970.
    pub fn sections(&self, chosen: Option<&Text>, now: u64) -> Vec<Section> {
        let shown = |texts: &[Text]| texts.iter().map(|text| text.as_str().to_owned()).collect();
        let write = [std::slice::from_ref(&self.workspace), &self.write].concat();
        let ports = self.ports.iter().map(|port| format!("localhost:{port}"));
        let programs = self.programs.iter();
        let programs =
            programs.map(|(name, version)| format!("{} {}", name.as_str(), version.as_str()));
        let models = self.models.iter().enumerate();
        let models = models.map(|(at, model)| match at {
            0 => format!("{} (마지막 요청)", model.as_str()),
            _ => model.as_str().to_owned(),
        });
        let instead = self.instead.iter();
        let instead = instead.map(|model| format!("{} (거부할 때 대신 답함)", model.as_str()));
        let other = |chosen| self.models.first().is_some_and(|last| last != chosen);
        let section = |title, lines, note| Section {
            title,
            lines,
            note,
            stays: false,
        };
        vec![
            section(
                "샌드박스",
                vec![self.sandbox.as_str().to_owned()],
                "에이전트와 그 명령은 모두 이 안에서 돕니다. 규칙이 지켜지는지 시작할 때 확인했습니다.",
            ),
            section(
                "쓸 수 있는 곳",
                shown(&write),
                ".git, .env, 정책이 닫은 곳은 여기 있어도 닫혀 있습니다.",
            ),
            section(
                "읽기만 하는 곳",
                shown(&self.read),
                "운영체제, 개발 도구, node와 pi, git에 설정한 이름과 이메일도 읽습니다. 홈 폴더의 나머지는 읽지 못합니다.",
            ),
            section(
                "허용한 도메인",
                shown(&self.domains),
                "다른 도메인은 열기 전에 묻습니다. 정책이 막은 도메인은 묻지 않고 거부합니다.",
            ),
            section(
                "이 세션에서 승인한 도메인",
                shown(&self.approved),
                "세션이 끝나면 다시 묻습니다.",
            ),
            Section {
                stays: self.searches.is_none(),
                ..section(
                    "웹 검색",
                    match &self.searches {
                        Some(searches) => {
                            let newest_first = searches.iter().rev();
                            newest_first.map(|search| search.line(now)).collect()
                        }
                        None => vec!["이 세션에서 검색한 목록을 읽지 못했습니다".to_owned()],
                    },
                    match &self.searches {
                        Some(_) => {
                            "나간 검색어는 나가기 전에 모두 여기 적습니다. 작업이 도는 동안 나간 것은 이 \
                             화면을 다시 열면 보입니다."
                        }
                        None => "그래서 더는 검색하지 않습니다. 새 세션에서는 할 수 있습니다.",
                    },
                )
            },
            Section {
                stays: self.images.is_none(),
                ..section(
                    images::NAME,
                    match &self.images {
                        Some(images) => images.iter().rev().map(|image| image.line(now)).collect(),
                        None => vec!["이 세션에서 만든 이미지의 목록을 읽지 못했습니다".to_owned()],
                    },
                    match &self.images {
                        Some(_) => {
                            "설명은 나가기 전에 모두 여기 적습니다. 작업이 도는 동안 나간 것은 이 \
                             화면을 다시 열면 보입니다."
                        }
                        None => "그래서 더는 만들지 않습니다. 새 세션에서는 할 수 있습니다.",
                    },
                )
            },
            section(
                "GitHub 저장소",
                shown(&self.repositories),
                "여기 있는 저장소만 fetch하고 push합니다. push는 할 때마다 묻습니다.",
            ),
            section(
                "이 컴퓨터의 포트",
                ports.collect(),
                "정책 파일에 적은 포트만 열립니다.",
            ),
            section(
                "프로그램",
                programs.collect(),
                "세션을 시작할 때의 버전입니다.",
            ),
            Section {
                stays: chosen.is_some_and(other),
                ..section(
                    "요청에 쓴 모델",
                    models.chain(instead).collect(),
                    match chosen.is_some_and(other) {
                        true => {
                            "마지막 요청의 모델이 지금 고른 모델과 다릅니다. 방금 바꿨다면 다음 요청부터 쓰입니다."
                        }
                        false => "세션을 연 뒤 프록시가 LLM API로 보낸 요청에서 읽었습니다.",
                    },
                )
            },
        ]
    }
}
