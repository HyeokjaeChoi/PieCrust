use piecrust_core::{Source, Sourced, Text};
use serde::{Deserialize, Serialize};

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
}

impl Environment {
    pub fn sections(&self) -> Vec<Section> {
        let shown = |texts: &[Text]| texts.iter().map(|text| text.as_str().to_owned()).collect();
        let write = [std::slice::from_ref(&self.workspace), &self.write].concat();
        let ports = self.ports.iter().map(|port| format!("localhost:{port}"));
        let programs = self.programs.iter();
        let programs =
            programs.map(|(name, version)| format!("{} {}", name.as_str(), version.as_str()));
        let section = |title, lines, note| Section { title, lines, note };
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
                "운영체제, 개발 도구, node와 pi도 읽습니다. 홈 폴더의 나머지는 읽지 못합니다.",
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
            section(
                "GitHub 저장소",
                shown(&self.repositories),
                "여기 있는 저장소만 fetch하고 push합니다. push는 할 때마다 묻습니다.",
            ),
            section(
                "이 컴퓨터의 port",
                ports.collect(),
                "정책 파일에 적은 port만 열립니다.",
            ),
            section(
                "프로그램",
                programs.collect(),
                "세션을 시작할 때의 버전입니다.",
            ),
        ]
    }
}
