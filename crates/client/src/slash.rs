//! Commands that are written: a `/` at the start of a message, and a name. The menu of both UIs
//! offers them while the name is being written, their own first and then those of the harness.

use piecrust_core::Session;
use piecrust_core::status::Command;

/// What `/review` of both UIs says to the model. The changes are those of the session, in the
/// sandbox.
pub const REVIEW: &str = "이 세션에서 바뀐 것을 검토해 주세요. 세션을 시작한 commit과 견주어 git diff와 \
git status로 바뀐 곳을 모두 보고, 버그, 빠진 경우, 깨질 테스트를 파일과 줄을 들어 알려 주세요. 파일은 \
고치지 마세요.";
/// What `/init` says. The file that comes of it is a change like any other.
pub const INIT: &str = "이 저장소를 살펴보고 에이전트를 위한 AGENTS.md를 워크스페이스 뿌리에 써 주세요. \
빌드와 테스트 방법, 지켜야 할 규칙처럼 코드에서 확인한 것만 짧게 적고, 이미 있으면 고칠 곳만 바꾸세요.";

/// What a UI does itself.
pub trait Own {
    /// In Korean and in English.
    fn names(&self) -> [&'static str; 2];
}

#[derive(Debug, PartialEq, Eq)]
pub enum Offer<'own, 'a, T> {
    Own(&'own T),
    /// The harness puts something longer in its place. What it is comes from inside.
    Prompt(&'a Command),
}

/// Where the user is in the menu of what is written. With the next letter the menu is another
/// one: it is open again and begins at the top.
#[derive(Debug, Default)]
pub struct Menu {
    written: String,
    closed: bool,
    picked: usize,
}

impl Menu {
    /// Nothing if the user closed it.
    pub fn picked(&self, written: &str) -> Option<usize> {
        match self.written == written {
            true => (!self.closed).then_some(self.picked),
            false => Some(0),
        }
    }

    pub fn pick(&mut self, written: &str, picked: usize) {
        *self = Self {
            written: written.to_owned(),
            closed: false,
            picked,
        };
    }

    /// Without a `/` the next menu begins anew. Call it before each change of what is written.
    pub fn follow(&mut self, written: &str) {
        if !written.starts_with('/') {
            *self = Self::default();
        }
    }

    pub fn close(&mut self, written: &str) {
        self.pick(written, 0);
        self.closed = true;
    }
}

/// What fits a name that is being written. Nothing if there is none, or if something follows it:
/// no name goes on like that.
pub fn offers<'own, 'a, T: Own>(
    written: &str,
    own: &'own [T],
    session: &'a Session,
) -> Vec<Offer<'own, 'a, T>> {
    let Some(typed) = written.strip_prefix('/') else {
        return Vec::new();
    };
    let typed = strokes(typed);
    let fits = |name: &str| {
        let words = name.match_indices([' ', ':', '-']).map(|(at, _)| at + 1);
        let mut words = words.chain([0]).filter_map(|at| name.get(at..));
        words.any(|word| strokes(word).starts_with(&typed))
    };
    let commands = session.status().commands.iter();
    let prompts = commands.filter(|command| {
        let name = command.name.as_str();
        fits(name) && named(own, name).is_none()
    });
    let own = own.iter().filter(|own| names(*own).any(fits));
    let mut offers: Vec<_> = own
        .map(Offer::Own)
        .chain(prompts.map(Offer::Prompt))
        .collect();
    // Whoever writes a whole name means that one.
    offers.sort_by_key(|offer| match offer {
        Offer::Own(own) => !names(*own).any(|name| strokes(name) == typed),
        Offer::Prompt(command) => strokes(command.name.as_str()) != typed,
    });
    offers
}

/// Also what a panel was called before, for those who are used to it.
fn names(own: &impl Own) -> impl Iterator<Item = &'static str> {
    const BEFORE: [(&str, &str); 3] = [
        ("바뀐 내용", "변경"),
        ("세션", "세션 목록"),
        ("실행 환경", "환경"),
    ];
    let names = own.names();
    let before = BEFORE
        .into_iter()
        .filter(move |(now, _)| names.contains(now));
    names.into_iter().chain(before.map(|(_, before)| before))
}

/// None of the harness can take the name of one of these.
fn named<'a, T: Own>(own: &'a [T], name: &str) -> Option<&'a T> {
    let name = strokes(name);
    own.iter()
        .find(|own| names(*own).any(|own| strokes(own) == name))
}

#[derive(Debug, PartialEq, Eq)]
pub enum Meaning<'a, T> {
    /// For the harness, which knows the command if it begins with one.
    Prompt,
    Own(&'a T),
    /// The harness would send it to the model as it is.
    Unknown,
}

/// What a whole message asks for.
pub fn meaning<'a, T: Own>(written: &str, own: &'a [T], session: &Session) -> Meaning<'a, T> {
    let Some(whole) = written.trim_end().strip_prefix('/') else {
        return Meaning::Prompt;
    };
    let name = whole.split(char::is_whitespace).next().unwrap_or_default();
    if let Some(own) = named(own, whole) {
        return Meaning::Own(own);
    }
    let mut commands = session.status().commands.iter();
    let known = commands.any(|command| command.name.as_str() == name) && named(own, name).is_none();
    if known || name.contains('/') {
        Meaning::Prompt
    } else {
        Meaning::Unknown
    }
}

/// The keys that type a text on the usual Korean keyboard, in small letters. A syllable that is
/// being composed looks like another one: on the way to `도움말` there is `동`, and only the keys
/// say that it is the way there.
fn strokes(text: &str) -> String {
    const FIRST: [&str; 19] = [
        "ㄱ", "ㄲ", "ㄴ", "ㄷ", "ㄸ", "ㄹ", "ㅁ", "ㅂ", "ㅃ", "ㅅ", "ㅆ", "ㅇ", "ㅈ", "ㅉ", "ㅊ",
        "ㅋ", "ㅌ", "ㅍ", "ㅎ",
    ];
    const VOWELS: [&str; 21] = [
        "ㅏ", "ㅐ", "ㅑ", "ㅒ", "ㅓ", "ㅔ", "ㅕ", "ㅖ", "ㅗ", "ㅗㅏ", "ㅗㅐ", "ㅗㅣ", "ㅛ", "ㅜ",
        "ㅜㅓ", "ㅜㅔ", "ㅜㅣ", "ㅠ", "ㅡ", "ㅡㅣ", "ㅣ",
    ];
    const LAST: [&str; 28] = [
        "", "ㄱ", "ㄲ", "ㄱㅅ", "ㄴ", "ㄴㅈ", "ㄴㅎ", "ㄷ", "ㄹ", "ㄹㄱ", "ㄹㅁ", "ㄹㅂ", "ㄹㅅ",
        "ㄹㅌ", "ㄹㅍ", "ㄹㅎ", "ㅁ", "ㅂ", "ㅂㅅ", "ㅅ", "ㅆ", "ㅇ", "ㅈ", "ㅊ", "ㅋ", "ㅌ", "ㅍ",
        "ㅎ",
    ];
    let mut strokes = String::new();
    for c in text.chars() {
        let at = |first: char| (u32::from(c) - u32::from(first)) as usize;
        let key = |keys: &[&'static str], at: usize| keys.get(at).copied().unwrap_or_default();
        match c {
            '가'..='힣' => strokes.extend([
                key(&FIRST, at('가') / 588),
                key(&VOWELS, at('가') % 588 / 28),
                key(&LAST, at('가') % 28),
            ]),
            // Some terminals send a syllable as its parts.
            '\u{1100}'..='\u{1112}' => strokes.push_str(key(&FIRST, at('\u{1100}'))),
            '\u{1161}'..='\u{1175}' => strokes.push_str(key(&VOWELS, at('\u{1161}'))),
            '\u{11a8}'..='\u{11c2}' => strokes.push_str(key(&LAST, at('\u{11a7}'))),
            _ => strokes.extend(c.to_lowercase()),
        }
    }
    strokes
}

#[cfg(test)]
mod tests {
    use piecrust_core::status::{CommandOrigin, Report};
    use piecrust_core::{Event, Text, step};

    use super::*;

    #[derive(Debug, PartialEq)]
    struct Named([&'static str; 2]);

    impl Own for Named {
        fn names(&self) -> [&'static str; 2] {
            self.0
        }
    }

    const OWN: [Named; 4] = [
        Named(["실행 환경", "environment"]),
        Named(["새 창", "news"]),
        Named(["새로", "new"]),
        Named(["도움말", "help"]),
    ];

    fn session() -> Session {
        let command = |name: &str| Command {
            name: Text::new(name),
            about: Text::new("x"),
            origin: CommandOrigin::Harness,
        };
        let commands = ["skill:helper", "review", "Help", "new"]
            .map(command)
            .to_vec();
        let mut session = Session::default();
        drop(step(
            &mut session,
            Event::Reported(Report::Commands(commands)),
        ));
        session
    }

    /// The English names of ours, and those of the harness with their `/`.
    fn found(written: &str) -> Vec<String> {
        let session = session();
        let offers = offers(written, &OWN, &session);
        let name = |offer: &Offer<'_, '_, Named>| match offer {
            Offer::Own(own) => own.names()[1].to_owned(),
            Offer::Prompt(command) => format!("/{}", command.name.as_str()),
        };
        offers.iter().map(name).collect()
    }

    #[test]
    fn cp12_command_is_not_found_while_its_syllables_are_composed() {
        // Everything that the input shows while `도움말` is typed key by key.
        for typed in [
            "ㄷ",
            "도",
            "동",
            "도우",
            "도움",
            "도움ㅁ",
            "도움마",
            "도움말",
        ] {
            assert_eq!(found(&format!("/{typed}")), ["help"], "{typed}");
        }
        for typed in [
            "ㅎ", "호", "화", "환", "환ㄱ", "환겨", "환경", "실", "싫", "실해",
        ] {
            assert_eq!(found(&format!("/{typed}")), ["environment"], "{typed}");
        }
        assert_eq!(found("/돔"), Vec::<String>::new());
        let parts = "/\u{1103}\u{1169}\u{110b}\u{116e}\u{11b7}\u{1106}\u{1161}\u{11af}";
        assert_eq!(found(parts), ["help"]);
        let session = session();
        assert_eq!(meaning(parts, &OWN, &session), Meaning::Own(&OWN[3]));
    }

    #[test]
    fn cp12_menu_offers_something_else_than_what_is_written() {
        // `/Help` and `/new` of the harness would do what ours do.
        assert_eq!(found("/").len(), OWN.len() + 2);
        assert_eq!(found("/hel"), ["help", "/skill:helper"]);
        // The whole name is on top, and Enter takes it.
        assert_eq!(found("/ne"), ["news", "new"]);
        assert_eq!(found("/new"), ["new", "news"]);
        assert_eq!(found("/skill:h"), ["/skill:helper"]);
        assert_eq!(found("/실행 환"), ["environment"]);
        for written in ["", "new", " /new", "/new ", "/new x", "/new/x", "/\n"] {
            assert_eq!(found(written), Vec::<String>::new(), "{written:?}");
        }
    }

    #[test]
    fn cp12_message_does_something_else_than_it_says() {
        let session = session();
        let means = |written| meaning(written, &OWN, &session);
        // One of ours, whatever the harness calls the same.
        assert_eq!(means("/new"), Meaning::Own(&OWN[2]));
        assert_eq!(means("/HELP \n"), Meaning::Own(&OWN[3]));
        // Its name of before.
        assert_eq!(means("/환경"), Meaning::Own(&OWN[0]));
        for prompt in [
            "",
            "new",
            "/review",
            "/review src/a.rs",
            "/tmp/new",
            " /new",
        ] {
            assert_eq!(means(prompt), Meaning::Prompt, "{prompt:?}");
        }
        for unknown in ["/", "/ new", "/new x", "/revie", "/Review", "/도움"] {
            assert_eq!(means(unknown), Meaning::Unknown, "{unknown:?}");
        }
    }

    #[test]
    fn cp12_menu_picks_what_was_picked_for_other_letters() {
        let mut menu = Menu::default();
        assert_eq!((menu.picked(""), menu.picked("/")), (Some(0), Some(0)));
        menu.pick("/", 3);
        assert_eq!((menu.picked("/"), menu.picked("/n")), (Some(3), Some(0)));
        menu.close("/n");
        assert_eq!((menu.picked("/n"), menu.picked("/ne")), (None, Some(0)));
        menu.pick("/n", 1);
        menu.follow("/n");
        assert_eq!(menu.picked("/n"), Some(1));
        menu.close("/n");
        menu.follow("");
        assert_eq!(menu.picked("/n"), Some(0));
    }
}
