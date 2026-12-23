//! The words that rune says by itself, in Korean.

use rune::Label;

pub(crate) fn speak_korean() {
    rune::set_labels(|label| korean(&label));
    rune::labels::set_locale("ko");
}

fn korean(label: &Label<'_>) -> Option<String> {
    let words = match label {
        Label::Cut => "잘라내기",
        Label::Copy => "복사",
        Label::Paste => "붙여넣기",
        Label::SelectAll => "모두 선택",
        Label::Undo => "실행 취소",
        Label::Redo => "다시 실행",
        Label::Menu("Edit") => "편집",
        Label::Menu("Window") => "윈도우",
        Label::Minimize => "최소화",
        Label::Maximize => "최대화",
        Label::Restore => "이전 크기로",
        Label::Zoom => "확대/축소",
        Label::Close => "닫기",
        Label::BringAllToFront => "모두 앞으로 가져오기",
        Label::StartDictation => "받아쓰기 시작…",
        Label::EmojiAndSymbols => "이모티콘 및 기호",
        Label::SpellingAndGrammar => "맞춤법 및 문법",
        Label::CheckSpellingWhileTyping => "입력하는 동안 맞춤법 검사",
        Label::Substitutions => "대체",
        Label::SmartQuotes => "스마트 인용 부호",
        Label::SmartDashes => "스마트 대시",
        Label::TextReplacement => "텍스트 대치",
        Label::LearnSpelling => "맞춤법 학습",
        Label::NoGuesses => "추천 단어 없음",
        Label::Spellcheck => "맞춤법 검사",
        Label::SpellcheckLanguages => "맞춤법 검사 언어",
        Label::Services => "서비스",
        Label::HideOthers => "기타 가리기",
        Label::ShowAll => "모두 보기",
        Label::OpenLink => "링크 열기",
        Label::CopyLink => "링크 복사",
        Label::Clear => "지우기",
        Label::Loading => "불러오는 중",
        Label::ContextMenu => "메뉴",
        Label::Cancel => "취소",
        Label::TextInput => "글 입력",
        Label::Search(None) => "찾기",
        Label::PreviousMatch => "위로",
        Label::NextMatch => "아래로",
        Label::NoMatches => "없습니다",
        Label::MatchCount(at, count) => return Some(format!("{count}개 중 {at}번째")),
        Label::About(app) => return Some(format!("{app}에 관하여")),
        Label::Hide(app) => return Some(format!("{app} 가리기")),
        Label::Quit(app) => return Some(format!("{app} 종료")),
        Label::MoreNestedLines(lines) => return Some(format!("안쪽에 {lines}줄 더 있음")),
        // The rest belongs to parts that this app does not use.
        _ => return None,
    };
    Some(words.into())
}
