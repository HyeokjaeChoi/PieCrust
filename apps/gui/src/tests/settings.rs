//! Settings, the shortcuts that the user changed, notifications, the status line and the
//! diagnosis.

use piecrust_client::approval::Event as Decision;
use piecrust_client::{Check, Health, Notice, Settings};
use piecrust_core::makers::MAKERS;
use piecrust_core::status::{Effort, Model, Report};
use piecrust_testkit::replay::{Home, checks};

use super::pages::{contrast, faint, ground};
use super::*;

impl Ui {
    /// A window of this user, attached to a session.
    fn of(home: &Home) -> Self {
        let open = Some(Open::Existing(id(9)));
        let mut ui = Self::kept(USUAL, false, open, Some(home.settings("gui")));
        ui.update(attached(9, "~/work", Session::default()));
        drop(ui.sent());
        ui
    }

    /// A run from its prompt to its end.
    fn run_one(&mut self) {
        self.events([
            Event::Submit("secret words".into()),
            Event::PromptAnswered(0, PromptAnswer::Started),
            Event::RunSettled,
        ]);
    }

    fn told(&self) -> Vec<String> {
        std::mem::take(&mut self.outside.borrow_mut())
    }

    fn focus(&mut self, in_front: bool) {
        self.window.window_focus(in_front);
        self.settle();
    }

    /// The ground of the whole window.
    fn is_dark(&self) -> bool {
        let fill = self.window.elements().swap_remove(0).fill;
        fill.r + fill.g + fill.b < 1.5
    }
}

#[test]
fn cp12_gui_notification_comes_while_in_front_or_says_more_than_what_waits() {
    let mut ui = Ui::new(USUAL);
    let session = id(9);
    let told = |notice: Notice| format!("{session} {}", notice.words());
    let (question, _) = fixtures::questions()[0].clone();
    ui.run_one();
    ui.update(Update::Approval(Decision::Asked(question.clone())));
    ui.update(Update::Approval(Decision::Over));
    assert_eq!(ui.told(), [""; 0]);
    ui.focus(false);
    ui.run_one();
    assert_eq!(ui.told(), [told(Notice::Done)]);
    drop(ui.sent());
    ui.update(Update::Approval(Decision::Asked(question.clone())));
    assert_eq!(ui.told(), [told(Notice::Approval)]);
    // A notification answers nothing, and a question that is gone waits for nobody.
    assert_eq!(ui.sent(), []);
    ui.update(Update::Approval(Decision::Over));
    assert_eq!(ui.told(), [""; 0]);
    let asked = Event::Asked {
        id: "1".into(),
        question: "secret words".into(),
        choices: Vec::new(),
    };
    ui.events([
        Event::Submit("secret words".into()),
        Event::PromptAnswered(0, PromptAnswer::Started),
        Event::RunStarted,
        asked,
    ]);
    assert_eq!(ui.told(), [told(Notice::Question)]);
    // Back in front, and then switched off.
    ui.focus(true);
    ui.events([Event::RunSettled]);
    ui.run_one();
    assert_eq!(ui.told(), [""; 0]);
    ui.choose("설정");
    ui.click("switch", "창이 앞에 없을 때 알림");
    ui.focus(false);
    ui.run_one();
    ui.update(Update::Approval(Decision::Asked(question)));
    assert_eq!(ui.told(), [""; 0]);
}

#[test]
fn cp12_gui_click_on_a_notification_does_not_bring_its_session_to_the_front() {
    let mut ui = Ui::new(USUAL);
    (ui.clicks)(id(9));
    ui.settle();
    assert_eq!(ui.told(), ["front"]);
    // It is there already.
    assert_eq!(ui.sent(), []);
    (ui.clicks)(id(3));
    ui.settle();
    assert_eq!(ui.told(), ["front"]);
    assert_eq!(ui.sent(), [Command::Open(Open::Existing(id(3)))]);
}

/// The shortcuts are below the fold of the card.
fn to_the_shortcuts(ui: &mut Ui) {
    ui.click("tab", "단축키");
}

/// Why a key was refused stands right below the row with this button, not above all rows.
fn below_the_row(ui: &Ui, button: &str) {
    let elements = ui.window.elements();
    let alert = elements.iter().find(|element| element.role == "alert");
    let row = elements
        .iter()
        .find(|element| element.accessible_name.as_deref() == Some(button));
    let ([_, top, ..], [_, y, _, height]) = (alert.unwrap().rect, row.unwrap().rect);
    let below = top - y - height;
    assert!(
        (0.0..crate::shared::kit::theme::SETTING_ROW).contains(&below),
        "{below}"
    );
}

#[test]
fn cp13_gui_shortcut_takes_the_key_of_the_system_or_of_another_action() {
    let home = Home::default();
    let mut ui = Ui::of(&home);
    let shifted = Mods {
        shift: true,
        ..COMMAND
    };
    ui.choose("설정");
    to_the_shortcuts(&mut ui);
    ui.click("button", "바뀐 내용 바꾸기");
    // A letter alone is no shortcut, and the row waits on.
    ui.press(Key::Text("x".into()));
    assert!(ui.shows("명령 키와 글자를 함께 누르세요"));
    below_the_row(&ui, "바뀐 내용 그만두기");
    // Copy stays copy.
    ui.chord(Key::Command('c'), COMMAND);
    assert!(ui.shows("다른 일에 쓰는 키라서 바꿀 수 없습니다"));
    below_the_row(&ui, "바뀐 내용 바꾸기");
    ui.click("button", "바뀐 내용 바꾸기");
    ui.chord(Key::Command('f'), COMMAND);
    assert!(ui.shows("이미 '대화에서 찾기'에 쓰는 키입니다"));
    below_the_row(&ui, "바뀐 내용 바꾸기");
    // Esc ends the wait and leaves the card.
    ui.click("button", "바뀐 내용 바꾸기");
    ui.press(Key::Escape);
    assert!(ui.shows("대화와 창") && !ui.shows("새 키를 누르세요"));
    ui.click("button", "바뀐 내용 바꾸기");
    ui.chord(Key::Command('e'), COMMAND);
    assert!(ui.shows("바뀐 내용 원래대로"));
    // The system keeps M only without Shift, so the key of the notes can be given back.
    ui.click("button", "기억 바꾸기");
    ui.chord(Key::Command('u'), COMMAND);
    ui.click("button", "기억 원래대로");
    assert!(!ui.shows("기억 원래대로") && !ui.shows("다른 일에 쓰는 키라서"));
    ui.press(Key::Escape);
    drop(ui.sent());
    // The old keys do nothing, the new ones open it.
    ui.chord(Key::Command('d'), shifted);
    assert_eq!(ui.sent(), []);
    ui.chord(Key::Command('e'), COMMAND);
    assert_eq!(ui.sent(), asked_for_the_diff());
    // The next window of this user.
    let mut next = Ui::of(&home);
    next.chord(Key::Command('e'), COMMAND);
    assert_eq!(next.sent(), asked_for_the_diff());
    next.chord(Key::Command('e'), COMMAND);
    next.chord(Key::Command(','), COMMAND);
    to_the_shortcuts(&mut next);
    next.click("button", "바뀐 내용 원래대로");
    next.press(Key::Escape);
    next.chord(Key::Command('d'), shifted);
    assert!(!next.shows("바뀐 내용 원래대로"));
    assert_eq!(home.settings("gui").read().keys.len(), 0);
}

#[test]
fn cp12_gui_theme_or_status_line_is_not_what_was_chosen() {
    let home = Home::default();
    let mut ui = Ui::of(&home);
    ui.events(fixtures::status());
    ui.events(fixtures::short_session());
    ui.events([Event::Costs(fixtures::costs())]);
    let buttons = ui.names("button");
    assert!(buttons.iter().any(|name| name == "토큰, 컨텍스트 24%"));
    assert!(!buttons.iter().any(|name| name.contains("$1.23")));
    assert!(!ui.is_dark());
    ui.choose("설정");
    ui.click("radio", "다크");
    assert!(ui.is_dark());
    ui.click("switch", "비용");
    ui.click("switch", "모델");
    ui.click("switch", "컨텍스트");
    ui.press(Key::Escape);
    let buttons = ui.names("button");
    let has = |start: &str| buttons.iter().any(|name| name.starts_with(start));
    assert!(has("비용, 약 $1.23") && !has("토큰, "), "{buttons:#?}");
    assert!(!has("모델, "), "{buttons:#?}");
    assert!(has("추론 강도, "), "{buttons:#?}");
    // The rest of the costs is one click away, and nothing that is written is lost.
    ui.write("아직");
    ui.click("button", "비용, 약 $1.23");
    assert!(ui.shows("남은 금액") && ui.shows("$3.35") && ui.shows("아직"));
    ui.press(Key::Escape);
    ui.click("textbox", "메시지");
    ui.chord(Key::Command('a'), COMMAND);
    // Its command still opens the menu of the models.
    ui.write("/모델");
    ui.press(Key::Enter);
    let offered = ui.names("menuitemradio");
    assert!(
        offered.iter().any(|name| name == "Claude Opus 5.5"),
        "{offered:?}"
    );
    // Twice the price is no matter of taste.
    ui.press(Key::Escape);
    ui.events([Event::Reported(Report::Uses {
        model: Some(Model {
            id: Text::new("claude-opus-5-5"),
            name: Text::new("Claude Opus 5.5"),
        }),
        effort: Effort::Medium,
    })]);
    let fast = "모델, Claude Opus 5.5 · 빠른 모드".to_owned();
    assert!(ui.names("button").contains(&fast));
    // The next window of this user, on a light system.
    assert!(Ui::of(&home).is_dark());
}

/// WCAG 2.2, 1.4.3 and 1.4.11, on the two cards.
#[test]
fn cp12_gui_off_switch_or_words_of_a_card_cannot_be_told_from_their_ground() {
    for dark in [false, true] {
        let mut ui = Ui::with((1120.0, 1400.0), dark, Session::default());
        ui.choose("설정");
        assert_eq!(faint(&ui), [""; 0], "dark {dark}");
        let mut elements = ui.window.elements().into_iter();
        assert!(!elements.any(|element| element.text_cut), "words are cut");
        // The cost is off at first.
        let elements = ui.window.elements();
        let off = elements
            .iter()
            .find(|element| element.path.ends_with("/비용/control"));
        let off = off.unwrap();
        let below = ground(&ui, off.path.strip_suffix("/control").unwrap());
        // Its edge, as the track is light.
        let ratio = contrast(over(off.border_color.unwrap(), below), below);
        assert!(ratio >= 3.0, "dark {dark}: {ratio}");
        ui.press(Key::Escape);
        ui.choose("진단");
        ui.update(Update::Diagnosis(checks()));
        assert_eq!(faint(&ui), [""; 0], "dark {dark}");
    }
}

#[test]
fn cp12_gui_diagnosis_is_not_asked_for_or_shows_no_remedy() {
    // Tall enough for all of the settings.
    let mut ui = Ui::after((1120.0, 1400.0), []);
    let asks = [Command::Diagnose("~/work".to_owned())];
    ui.choose("진단");
    assert_eq!(ui.sent(), asks);
    assert!(ui.shows("확인하는 중입니다"));
    ui.update(Update::Diagnosis(checks()));
    let words = |start: &str| {
        let mut elements = ui.window.elements().into_iter();
        let found = elements.find(|element| {
            let text = element.text.as_deref().unwrap_or_default();
            text.replace('\u{2060}', "").starts_with(start)
        });
        found.unwrap_or_else(|| panic!("no {start}"))
    };
    // The sign of what was found stands before the name, in the same line.
    let elements = ui.window.elements();
    let sign = elements.iter().find(|element| {
        element.role == "img" && element.accessible_name.as_deref() == Some("문제")
    });
    let [left, top, _, tall] = sign.expect("no sign of what is wrong").rect;
    let [x, y, _, height] = words("API key").rect;
    assert!((y + height / 2.0 - top - tall / 2.0).abs() < 2.0 && left < x);
    // Only what is a command lies in a box for one, with a button that copies it beside it.
    let copied_from = |start: &str| {
        let [_, y, _, height] = words(start).rect;
        let elements = ui.window.elements();
        elements.iter().any(|element| {
            let [_, top, _, tall] = element.rect;
            element.accessible_name.as_deref() == Some("명령 복사")
                && (top + tall / 2.0 - y - height / 2.0).abs() < 2.0
        })
    };
    assert!(copied_from("xcode-select --install"));
    assert!(!copied_from("Anthropic의 API key가 없습니다"));
    assert!(!ui.shows("security add-generic-password"));
    ui.click("button", "터미널에서 넣기");
    assert!(ui.shows("security add-generic-password"));
    ui.click("button", "다시 확인");
    assert_eq!(ui.sent(), asks);
    // From the card of the settings too.
    ui.press(Key::Escape);
    ui.choose("설정");
    ui.click("button", "진단 열기");
    assert_eq!(ui.sent(), asks);
}

#[test]
fn cp12_gui_card_cuts_its_buttons_or_cannot_be_read_to_its_end_by_keys() {
    const LOW: (f32, f32) = (480.0, 360.0);
    let within = |ui: &Ui, name: &str| {
        let elements = ui.window.elements();
        let card = elements.iter().find(|element| element.role == "dialog");
        let [_, top, _, height] = card.unwrap().rect;
        let mut named = elements.iter().filter(|element| {
            let shown = element.accessible_name.as_deref();
            shown.or(element.text.as_deref()) == Some(name)
        });
        let [_, y, _, tall] = named.next_back().unwrap().rect;
        y >= top && y + tall <= top + height
    };
    let mut ui = Ui::after(LOW, []);
    ui.choose("진단");
    ui.update(Update::Diagnosis(checks()));
    assert!(within(&ui, "다시 확인"));
    // The help has no control among its lines, so the keys of the card read them.
    ui.press(Key::Escape);
    ui.choose("도움말과 단축키");
    assert!(!within(&ui, "도움말과 단축키"));
    for key in [Key::PageDown, Key::Down, Key::End] {
        ui.press(key);
    }
    assert!(within(&ui, "도움말과 단축키"));
    ui.press(Key::Home);
    assert!(!within(&ui, "도움말과 단축키"));
    for _ in 0..4 {
        ui.press(Key::PageDown);
    }
    assert!(within(&ui, "도움말과 단축키"));
}

#[test]
fn cp12_gui_card_from_the_keyboard_is_waited_for() {
    let mut ui = Ui::new(USUAL);
    // The settings, then the shortcuts: each is whole on the first frame.
    for letter in [',', '/'] {
        ui.window.key(KeyEvent {
            key: Key::Command(letter),
            mods: COMMAND,
        });
        ui.window.frame(FRAME);
        let elements = ui.window.elements();
        let card = elements.iter().find(|element| element.role == "dialog");
        let card = card.unwrap();
        assert_eq!((card.scale, card.opacity), (1.0, 1.0), "{letter}");
        ui.settle();
        ui.press(Key::Escape);
    }
}

#[test]
fn cp12_gui_theme_fades_over_instead_of_changing() {
    let mut ui = Ui::new(USUAL);
    ui.choose("설정");
    ui.window.click_by_role("radio", "다크");
    let ground = |ui: &Ui| ui.window.elements().swap_remove(0).fill;
    ui.window.frame(FRAME);
    let first = ground(&ui);
    ui.settle();
    assert_eq!(first, ground(&ui));
    assert!(ui.is_dark());
}

#[test]
fn cp12_gui_row_of_a_shortcut_changes_its_height() {
    let home = Home::default();
    // The new session has no shortcut: its own is reserved, and the search has its default.
    let file = home.settings("gui");
    let chosen = |settings: &mut Settings| {
        settings.keys.insert("new".into(), "cmd+c".into());
        settings.keys.insert("find".into(), "cmd+n".into());
    };
    file.change(chosen).unwrap();
    let mut ui = Ui::of(&home);
    ui.chord(Key::Command(','), COMMAND);
    to_the_shortcuts(&mut ui);
    let height = |ui: &Ui, id: &str| {
        let elements = ui.window.elements();
        let mut rows = elements.iter().filter(|element| !element.exiting);
        let row = rows.find(|element| element.key.as_deref() == Some(id));
        row.unwrap().rect[3]
    };
    assert!(ui.shows("없음"));
    let keys = height(&ui, "find");
    assert_eq!(height(&ui, "new"), keys, "no shortcut");
    // It is typed into, so nothing of it is on its way.
    let places = |ui: &Ui| {
        let elements = ui.window.elements().into_iter();
        let inside = elements.filter(|element| element.path.contains("/find/") && !element.exiting);
        inside
            .map(|element| (element.rect, element.opacity))
            .collect::<Vec<_>>()
    };
    ui.window.click_by_role("button", "대화에서 찾기 바꾸기");
    ui.window.frame(FRAME);
    let first = places(&ui);
    ui.settle();
    assert_eq!(first, places(&ui));
    assert!(!first.is_empty() && ui.shows("새 키를 누르세요"));
    assert_eq!(height(&ui, "find"), keys, "waits for a key");
}

#[test]
fn cp12_gui_checks_of_the_diagnosis_come_in_one_step() {
    let mut ui = Ui::new(USUAL);
    ui.choose("진단");
    ui.updates
        .try_send(Some(Update::Diagnosis(checks())))
        .unwrap();
    let opacity = |ui: &Ui| {
        let mut elements = ui.window.elements().into_iter();
        let found = elements.find(|element| element.key.as_deref() == Some("found"));
        found.unwrap().opacity
    };
    ui.window.frame(FRAME);
    let first = opacity(&ui);
    // What waited is not read under them.
    assert!(!ui.shows("확인하는 중입니다"));
    ui.settle();
    assert!(first < 1.0, "{first}");
    assert_eq!(opacity(&ui), 1.0);
}

#[test]
fn cp12_gui_keys_of_the_help_are_drawn_past_its_card() {
    for size in [USUAL, SMALL] {
        let mut ui = Ui::new(size);
        ui.choose("도움말과 단축키");
        let elements = ui.window.elements();
        let card = elements.iter().find(|element| element.role == "dialog");
        let [_, top, _, height] = card.unwrap().rect;
        let last = elements.iter().find(|element| {
            let text = element.text.as_deref().unwrap_or_default();
            text.replace('\u{2060}', "")
                .starts_with("작업 중에 창을 닫으면")
        });
        let [_, y, _, h] = last.unwrap().visible;
        assert!(h <= 0.0 || y >= top && y + h <= top + height, "{size:?}");
        // What is out of sight can be scrolled to.
        assert!(
            elements
                .iter()
                .any(|element| element.scroll_axes[1] && element.path.contains("shortcuts"))
        );
    }
}

#[test]
fn cp12_gui_command_of_a_missing_key_cannot_be_copied_or_is_lost_among_prose() {
    for maker in MAKERS {
        let account = maker.account();
        let command = format!("security add-generic-password -s PieCrust -a {account} -T \"\" -w");
        let command = command.as_str();
        let sentence = format!("{}의 API key가 없습니다", maker.name);
        let why = format!(
            "{sentence}. 터미널에서 이 명령을 실행하세요.\n{command}\n까닭: 항목이 없습니다."
        );
        let mut ui = Ui::begin(USUAL, false, Some(Open::New("/work".into())));
        let clipboard = clipboard::memory();
        ui.window.use_clipboard(&clipboard);
        ui.update(Update::Problem(Text::new(&why)));
        ui.lose_link();
        assert!(ui.shows(&sentence), "{:#?}", ui.texts());
        // First the field, and the command on its own only when asked for.
        assert!(!ui.texts().contains(&command.into()), "{:#?}", ui.texts());
        assert!(!ui.shows("까닭") && !ui.shows("터미널에서 이"));
        ui.click("button", "터미널에서 넣기");
        assert!(ui.texts().contains(&command.into()), "{:#?}", ui.texts());
        ui.click("button", "명령 복사");
        assert_eq!(clipboard.text().unwrap().as_str(), command);
        assert!(ui.shows("까닭"), "{:#?}", ui.texts());

        // The diagnosis draws it so, and says once that it is not there.
        let mut ui = Ui::new(USUAL);
        ui.choose("진단");
        ui.update(Update::Diagnosis(vec![Check {
            name: Text::new("API key"),
            health: Health::Fail,
            said: Text::new("없습니다"),
            fix: Some(Text::new(&why)),
        }]));
        let missing = ui
            .texts()
            .iter()
            .filter(|text| text.contains("없습니다."))
            .count();
        assert!(
            !ui.texts().contains(&"없습니다".into()),
            "{:#?}",
            ui.texts()
        );
        assert_eq!(missing, 1, "{:#?}", ui.texts());
        ui.click("button", "터미널에서 넣기");
        assert!(ui.texts().contains(&command.into()), "{:#?}", ui.texts());
        ui.click("button", "API key 넣기");
        assert_eq!(ui.names("dialog"), [format!("{}의 API key", maker.name)]);
    }
}

/// The user chose a model of another maker in an open session.
#[test]
fn cp12_gui_command_of_a_key_that_is_missing_later_cannot_be_copied() {
    let command = "security add-generic-password -s PieCrust -a minimax-api-key -T \"\" -w";
    let why = format!(
        "MiniMax의 API key가 없습니다. 터미널에서 이 명령을 실행하세요.\n{command}\n까닭: 항목이 없습니다."
    );
    let mut ui = Ui::after(USUAL, [Event::Announced(why.clone())]);
    let clipboard = clipboard::memory();
    ui.window.use_clipboard(&clipboard);
    assert!(
        ui.names("note").contains(&"PieCrust 알림".into()) && !ui.shows("까닭"),
        "{:#?}",
        ui.texts()
    );
    ui.click("button", "터미널에서 넣기");
    ui.click("button", "명령 복사");
    assert_eq!(clipboard.text().unwrap().as_str(), command);
    assert!(ui.shows("까닭"), "{:#?}", ui.texts());
    // The same words from anyone else are words.
    for events in [
        fixtures::prompt(&why),
        vec![Event::HarnessStderr(why.clone())],
    ] {
        let ui = Ui::after(USUAL, events);
        assert!(ui.shows("까닭"), "{:#?}", ui.texts());
        for name in ["명령 복사", "API key 넣기"] {
            assert!(!ui.names("button").contains(&name.into()), "{name}");
        }
    }
}

#[test]
fn cp12_gui_what_explains_a_missing_key_is_cut_off() {
    let missing = "Anthropic의 API key가 없습니다. 터미널에서 이 명령을 실행하세요.\n\
        security add-generic-password -s PieCrust -a anthropic-api-key -T \"\" -w\n\
        까닭: Keychain에 항목이 없습니다.\n\
        명령이 key를 물으면 붙여 넣고 Enter를 누르세요. 입력한 글자는 보이지 않습니다.\n\
        -T를 비워 두면 `security`까지 모든 프로그램이 key를 읽기 전에 사용자에게 묻습니다.";
    let refused = "Anthropic의 API key를 읽지 못했습니다: Keychain이 거부했습니다. 허용하지 않았다면 \
        다시 시도할 때 허용하세요. 다시 넣으려면 터미널에서 이 명령을 실행하세요.\n\
        security delete-generic-password -s PieCrust -a anthropic-api-key && \
        security add-generic-password -s PieCrust -a anthropic-api-key -T \"\" -w\n\
        명령이 key를 물으면 붙여 넣고 Enter를 누르세요. 입력한 글자는 보이지 않습니다.\n\
        -T를 비워 두면 `security`까지 모든 프로그램이 key를 읽기 전에 사용자에게 묻습니다.";
    let of = |size| [(size, missing), (size, refused)];
    for (size, why) in [USUAL, SMALL].into_iter().flat_map(of) {
        let mut ui = Ui::begin(size, false, Some(Open::New("/work".into())));
        ui.update(Update::Problem(Text::new(why)));
        ui.lose_link();
        // Closed, all of it is in sight, and nothing is there to scroll.
        let elements = ui.window.elements();
        let bar = elements
            .iter()
            .find(|element| element.path.ends_with("reason-scroll-area/scroll-bar"));
        let bar = bar.unwrap();
        assert_eq!(bar.rect[3], 0.0, "{size:?}: {bar:?}");
        ui.click("button", "터미널에서 넣기");
        ui.settle();
        let elements = ui.window.elements();
        let shown = elements
            .iter()
            .find(|element| element.key.as_deref() == Some("reason"))
            .unwrap();
        let rest = elements
            .iter()
            .find(|element| {
                let text = element.text.as_deref();
                text.is_some_and(|text| text.contains("입력한 글자는"))
            })
            .unwrap();
        // The ground of the line that opens reaches out on both sides of its words, and what
        // scrolls does not cut it. The command of one line is level with the button that copies.
        let named = |name: &str| {
            let found = elements.iter().find(|element| {
                element.role == "button" && element.accessible_name.as_deref() == Some(name)
            });
            found.unwrap().rect
        };
        let [x, _, width, _] = named("터미널에서 넣기");
        assert!(
            x >= shown.rect[0] && x + width <= shown.rect[0] + shown.rect[2],
            "{size:?}: {x} {width} in {:?}",
            shown.rect
        );
        let command = elements
            .iter()
            .find(|element| {
                let text = element.text.as_deref();
                text.is_some_and(|text| text.contains("add-generic-password"))
            })
            .unwrap()
            .rect;
        let copy = named("명령 복사");
        let middle = |rect: [f32; 4]| rect[1] + rect[3] / 2.0;
        assert!(
            (middle(command) - middle(copy)).abs() < 1.0,
            "{size:?}: {command:?} beside {copy:?}"
        );
        let bottom = |rect: [f32; 4]| rect[1] + rect[3];
        // All of it in the usual window. The smallest one has room for some lines, or for two
        // under the longer command, and the rest scrolls.
        let seen = bottom(shown.rect).min(bottom(rest.rect)) - rest.rect[1];
        let wanted = match size {
            USUAL => rest.rect[3],
            _ if why == missing => 100.0,
            _ => 44.0,
        };
        assert!(
            seen + 0.5 >= wanted,
            "{size:?}: {:?} in {:?}",
            rest.rect,
            shown.rect
        );
    }
}

#[test]
fn cp12_gui_command_of_a_remedy_has_nothing_that_copies_it() {
    let mut ui = Ui::after((1120.0, 1400.0), []);
    let clipboard = clipboard::memory();
    ui.window.use_clipboard(&clipboard);
    ui.choose("진단");
    let check = |fix: &str| Check {
        name: Text::new("git"),
        health: Health::Warn,
        said: Text::new("git version 2.30.1"),
        fix: Some(Text::new(fix)),
    };
    let why = "Command Line Tools를 설치하거나 업데이트하세요";
    let git = check(&format!("{why}: xcode-select --install"));
    ui.update(Update::Diagnosis(vec![git]));
    // What was found, why it is to be mended, and the command on its own.
    assert!(
        ui.shows("git version 2.30.1") && ui.shows(why),
        "{:#?}",
        ui.texts()
    );
    ui.click("button", "명령 복사");
    assert_eq!(clipboard.text().unwrap().as_str(), "xcode-select --install");
    // A remedy without a command has nothing to copy.
    ui.update(Update::Diagnosis(vec![check("그 파일을 옮기세요")]));
    let names = ui.names("button");
    assert!(!names.iter().any(|name| name.contains("복사")), "{names:?}");
}

#[test]
fn cp12_gui_help_ends_between_two_rows_as_if_it_were_whole() {
    // Heights a quarter of a row apart, so that no height is right by chance.
    let apart = |height: f32| [0.0, 7.0, 14.0, 21.0].map(|more| height + more);
    let small = apart(SMALL.1).map(|height| (SMALL.0, height));
    let usual = apart(USUAL.1).map(|height| (USUAL.0, height));
    // The last: every row fits and the lines under them do not.
    let tall = apart(1012.0).map(|height| (USUAL.0, height));
    let sizes = small.into_iter().chain(usual).chain(tall);
    // The first height at which all of it fits.
    for size in sizes.chain([(480.0, 360.0), (USUAL.0, 1068.0)]) {
        let mut ui = Ui::after(size, []);
        ui.choose("도움말과 단축키");
        let elements = ui.window.elements();
        let view = elements
            .iter()
            .find(|element| element.key.as_deref() == Some("dialog body"))
            .unwrap()
            .rect;
        let edge = view[1] + view[3];
        let at = |words: &str| {
            let found = elements
                .iter()
                .find(|element| element.text.as_deref() == Some(words));
            found.unwrap().rect
        };
        let column = at("보내기")[0];
        let rows: Vec<[f32; 4]> = elements
            .iter()
            .filter(|element| element.text.is_some() && element.rect[0] == column)
            .map(|element| element.rect)
            .collect();
        let under = elements
            .iter()
            .find(|element| {
                let text = element.text.as_deref();
                text.is_some_and(|text| text.starts_with("작업 중에 창을 닫으면"))
            })
            .unwrap()
            .rect;
        if size.1 == 1068.0 {
            // Where all of it fits, nothing is cut.
            assert!(under[1] + under[3] <= edge, "{under:?}, edge {edge}");
            continue;
        }
        let whole = rows.iter().filter(|row| row[1] + row[3] <= edge).count();
        let cut = rows
            .iter()
            .any(|row| row[1] + 5.0 < edge && edge < row[1] + row[3] - 5.0);
        assert!(
            cut && whole >= 1,
            "{size:?}: edge {edge}, view {view:?}, rows {:?}",
            &rows[rows.len().saturating_sub(16)..]
        );
    }
}
