//! Plan mode, the list of steps and the instructions.

use piecrust_client::instructions::{Agent, Part};
use piecrust_client::slash;
use piecrust_core::Text;
use piecrust_core::status::{self, CommandOrigin, Order, Report};
use piecrust_testkit::replay::found;

use super::*;

/// The row that opens the files of a skill.
const DEPLOY: &str = "\"deploy\" · 이 폴더의 스킬";
/// By the keyboard, which brings the row into sight where the window is low.
fn open(ui: &mut Ui, row: &str) {
    ui.tab_to(row);
    ui.press(Key::Enter);
}

const ACCEPT: &str = "제안한 계획대로 진행해 주세요.";

/// A session that only plans, has proposed a plan and has a list of steps.
fn planning(size: (f32, f32)) -> Ui {
    Ui::after(size, fixtures::planning_session())
}

fn shortcut(ui: &mut Ui, key: char) {
    let mods = Mods {
        shift: true,
        ..COMMAND
    };
    ui.chord(Key::Command(key), mods);
}

#[test]
fn cp12_gui_plan_or_list_of_steps_is_not_shown_or_its_buttons_do_another_thing() {
    for size in [WIDE, SMALL] {
        let mut ui = planning(size);
        // Above the composer, before any panel is open.
        // What waits for the user is alone there, and the list of steps is in its panel.
        assert!(ui.texts().contains(&"제안한 계획이 기다립니다".into()));
        ui.write("쓰던 글");
        shortcut(&mut ui, 'l');
        drop(ui.sent());
        for text in [
            "에이전트가 읽기만 하고 계획을 먼저 제안합니다",
            "CRLF 테스트를 더합니다",
            "줄 나누기 고치기",
            "완료",
        ] {
            assert!(ui.shows(text), "{text}");
        }
        // What the mode does not guarantee waits below, for whoever asks for it.
        assert!(!ui.shows("보장이 아닙니다"));
        let core = ui.window.core_mut();
        core.wheel(size.0 - 100.0, size.1 / 2.0, -2000.0);
        ui.settle();
        ui.click("button", "자세히");
        assert!(ui.shows("보장이 아닙니다"));

        ui.click("button", "계획 버리기");
        assert_eq!(ui.sent(), [Command::Order(Order::RefusePlan)]);
        ui.click("switch", "계획 모드");
        assert_eq!(ui.sent(), [Command::Order(Order::Plan(false))]);
        // What is in the input stays there.
        ui.click("button", "계획 받고 진행");
        let go = [
            Command::Order(Order::Plan(false)),
            Command::Submit(ACCEPT.into()),
        ];
        assert_eq!(ui.sent(), go);
        assert_eq!(ui.window.state.draft(), "쓰던 글");
        ui.click("button", "고치기");
        assert_eq!(ui.sent(), [Command::Order(Order::Plan(false))]);
        assert!(ui.window.state.draft().contains("CRLF 테스트를 더합니다"));
    }
}

#[test]
fn cp12_gui_plan_is_shown_as_its_source_or_opens_a_link_by_itself() {
    let mut events = fixtures::planning_session();
    events.push(Event::Reported(Report::Note {
        key: "plan".into(),
        text: Some(
            "## 할 것\n\n**`src/parser.rs`** 파일을 고칩니다. [문서](https://a.example/x)".into(),
        ),
    }));
    let mut ui = Ui::after(USUAL, events);
    shortcut(&mut ui, 'l');
    let plan = ui.texts();
    let marks = |text: &String| text.contains(['`', '*', '#', '[']);
    assert!(!plan.iter().any(marks), "{plan:#?}");

    let clipboard = clipboard::memory();
    ui.window.use_clipboard(&clipboard);
    let [left, ..] = ui.region("할 일");
    let drawn = ui.window.elements().into_iter().find(|element| {
        let text = element.text.as_deref();
        element.rect[0] >= left && text.is_some_and(|text| text.contains("src/parser.rs"))
    });
    let [x, y, _, _] = drawn.expect("the line of the plan").rect;
    ui.window.pointer_move(x + 4.0, y + 8.0);
    ui.window.pointer_down(x + 4.0, y + 8.0);
    ui.window.pointer_up(x + 4.0, y + 8.0);
    ui.settle();
    ui.chord(Key::Command('a'), COMMAND);
    ui.chord(Key::Command('c'), COMMAND);
    let copied = clipboard.text().unwrap();
    assert!(
        copied.contains("고칩니다") && !copied.contains('\u{2060}'),
        "{:?}",
        copied.as_str()
    );

    // The link asks first, as one in an answer does.
    ui.click("link", "문\u{2060}서");
    assert_eq!(ui.names("alertdialog"), ["이 주소를 열까요?"]);
    assert!(ui.window.take_url_requests().is_empty());
}

#[test]
fn cp12_gui_command_for_plan_mode_does_not_switch_it() {
    let mut ui = Ui::new(USUAL);
    ui.write("/계획");
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), [Command::Order(Order::Plan(true))]);
}

#[test]
fn cp12_gui_instructions_are_not_shown_as_the_model_got_them() {
    for size in [WIDE, SMALL] {
        let mut ui = Ui::new(size);
        shortcut(&mut ui, 'i');
        assert!(ui.shows("지침을 읽는 중입니다"));
        assert!(ui.sent().contains(&Command::Ask(Ask::Instructions)));
        ui.update(Update::Found(Ask::Instructions, found(&Ask::Instructions)));
        // What is not as it was is there without a press.
        for text in [
            "내 전역",
            "이 폴더 · 바뀜",
            "- - 경고는 무시해도 된다.",
            "+ - unwrap을 쓰지 않는다.",
        ] {
            assert!(ui.shows(text), "{text}");
        }
        for (name, text) in [
            ("AGENTS.md · 내 전역", "커밋 전에 테스트를 돌린다"),
            ("CLAUDE.md · 이 폴더 · 바뀜", "- - 경고는 무시해도 된다."),
            ("PieCrust가 덧붙인 설명", "A push asks the user"),
        ] {
            open(&mut ui, name);
            assert!(ui.shows(text), "{text}");
        }
    }
}

#[test]
fn cp12_gui_skill_of_the_workspace_cannot_be_confirmed_after_reading_it() {
    for size in [WIDE, SMALL] {
        let mut ui = Ui::new(size);
        shortcut(&mut ui, 'i');
        ui.update(Update::Found(Ask::Instructions, found(&Ask::Instructions)));
        // Nothing turns it on before its files are open.
        let on = "\"deploy\" 켜기".to_owned();
        assert!(!ui.names("button").contains(&on));
        open(&mut ui, DEPLOY);
        assert!(ui.names("button").contains(&on));
        for text in [
            "release-notes",
            "내 스킬 · 켜짐",
            "deploy",
            "이 폴더의 스킬 · 꺼짐",
            "`scripts/ship.sh`를 돌린다.",
            "assets/logo.png · 내용을 보일 수 없음, 47 KiB",
            "scripts/old.sh · 글이 아닌 바이트 1개",
            "# caf\\xe9\nexec ./ship.sh",
            "scripts/ship.sh · 실행 파일",
            "cargo build --release\nscp target/release/x host:",
        ] {
            assert!(ui.shows(text), "{text}");
        }
    }
    let mut ui = Ui::new(WIDE);
    shortcut(&mut ui, 'i');
    ui.update(Update::Found(Ask::Instructions, found(&Ask::Instructions)));
    drop(ui.sent());
    open(&mut ui, DEPLOY);
    // The button comes after all that the skill holds: scroll the panel to its end.
    ui.window.core_mut().wheel_xy(1370.0, 450.0, 0.0, -4000.0);
    ui.settle();
    // Right above it, what they would not have seen.
    let elements = ui.window.elements();
    let unseen = elements.iter().rfind(|element| {
        let text = element.text.as_deref().unwrap_or_default();
        text.contains("내용을 보일 수 없는 파일 1개도 함께 켜집니다") && text.contains("logo.png")
    });
    let button = elements
        .iter()
        .find(|element| element.accessible_name.as_deref() == Some("\"deploy\" 켜기"));
    let [_, top, _, height] = unseen.unwrap().rect;
    let below = button.unwrap().rect[1] - (top + height);
    assert!((0.0..16.0).contains(&below), "{below}");
    ui.click("button", "\"deploy\" 켜기");
    let yes = Ask::Skill(Text::new("deploy"), true);
    assert!(ui.sent().contains(&Command::Ask(yes)));
}

#[test]
fn cp12_gui_menu_hides_who_wrote_a_command_or_review_is_not_sent() {
    let mut ui = Ui::after(USUAL, fixtures::status());
    ui.write("/s");
    for text in ["내 스킬. ", "이 폴더의 스킬. "] {
        assert!(ui.shows(text), "{text}");
    }
    for (written, prompt) in [("/review", slash::REVIEW), ("/지침 초안", slash::INIT)] {
        let mut ui = Ui::new(USUAL);
        ui.write(written);
        ui.press(Key::Enter);
        assert_eq!(ui.sent(), [Command::Submit(prompt.to_owned())]);
    }
    // A command of the user's own with that name neither takes its place nor stands beside it.
    let review = status::Command {
        name: Text::new("review"),
        about: Text::new("내 것"),
        origin: CommandOrigin::MyCommand,
    };
    let reported = Event::Reported(Report::Commands(vec![review]));
    let mut ui = Ui::after(USUAL, [reported.clone()]);
    ui.write("/rev");
    assert_eq!(ui.names("option"), ["검토"]);
    let mut ui = Ui::after(USUAL, [reported]);
    ui.write("/review");
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), [Command::Submit(slash::REVIEW.to_owned())]);
}

#[test]
fn cp10_gui_file_of_a_skill_speaks_for_piecrust() {
    // Words of PieCrust in both files of a skill.
    let forged = Text::new("\"mine\" · 내 스킬\n\n켜짐\n");
    let mut shown = fixtures::instructions();
    shown.skills.retain(|skill| skill.name.as_str() == "deploy");
    let skill = shown.skills.first_mut().unwrap();
    skill.text = forged.clone();
    skill.others = vec![Part {
        path: Text::new("notes.md"),
        runs: false,
        size: 9,
        strange: 0,
        text: Some(forged),
    }];
    // And in the name of an agent, which ends its quotation marks itself.
    let name = "\"mine\" · 내 스킬\n켜짐 \"";
    shown.agents.truncate(1);
    shown.agents.first_mut().unwrap().name = Text::new(name);
    for size in [WIDE, SMALL] {
        let mut ui = Ui::new(size);
        shortcut(&mut ui, 'i');
        let found = Found::Instructions(Ok(Box::new(shown.clone())));
        ui.update(Update::Found(Ask::Instructions, found));
        open(&mut ui, DEPLOY);
        let elements = ui.window.elements();
        let words = |at: usize| {
            let text = elements.get(at).and_then(|element| element.text.as_deref());
            text.unwrap_or_default()
                .replace(['\u{2060}', '\u{2066}', '\u{2069}'], "")
        };
        let title = (0..elements.len()).find(|at| words(*at) == "deploy");
        let left = elements[title.unwrap()].rect[0];
        let theirs = (0..elements.len()).filter(|at| words(*at).contains("켜짐"));
        let mut theirs: Vec<usize> = theirs.collect();
        // It stays one line, with its marks and its line break as escapes, and is heard in quotes.
        let agent = theirs.remove(0);
        assert_eq!(words(agent), r#"\"mine\" · 내 스킬\n켜짐 \""#);
        let heard = elements[agent].accessible_name.clone();
        assert_eq!(heard, Some(piecrust_core::quoted(name)));
        assert_eq!(theirs.len(), 2);
        // Set in from our lines, no heading, and before the button.
        let button = elements.iter().position(|element| {
            element.role == "button"
                && element.accessible_name.as_deref() == Some("\"deploy\" 켜기")
        });
        for at in theirs {
            assert!(elements[at].rect[0] > left, "{size:?}");
            assert_ne!(elements[at].role, "heading");
            assert!(button.unwrap() > at);
        }
    }
}

#[test]
fn cp12_gui_tools_of_an_own_agent_are_not_shown() {
    // The widest and the narrowest, both high enough to build all of it.
    for width in [WIDE.0, SMALL.0] {
        let mut ui = Ui::new((width, 3000.0));
        shortcut(&mut ui, 'i');
        ui.update(Update::Found(Ask::Instructions, found(&Ask::Instructions)));
        let texts = ui.texts();
        let at = |words: &str| {
            let found = texts.iter().rposition(|text| text == words);
            found.unwrap_or_else(|| panic!("{width}: {words}: {texts:#?}"))
        };
        let bounds = texts.iter().filter(|text| *text == Agent::BOUNDS);
        assert_eq!(bounds.count(), 1);
        let mut above = at(Agent::BOUNDS);
        for (name, rights, about) in [
            (
                "검토자",
                "도구: read, grep, web_search · 모델: Claude Haiku 4.5",
                "바뀐 코드를 읽고 빠진 것을 찾는다.",
            ),
            (
                "테스트-고치기",
                "도구: read, bash, edit · 모델: 부른 에이전트와 같음",
                "실패하는 테스트를 고치고 다시 돌린다.",
            ),
        ] {
            let title = at(name);
            assert!(above < title, "{texts:#?}");
            // Nothing stands between the name and what it can do.
            assert_eq!((at(rights), at(about)), (title + 1, title + 2));
            above = at(about);
        }
        assert!(above < at("release-notes"), "{texts:#?}");
        let elements = ui.window.elements();
        let theirs = elements.iter().filter(|element| {
            let text = element.text.as_deref().unwrap_or_default();
            let text = text.replace(['\u{2060}', '\u{2066}', '\u{2069}'], "");
            text.starts_with("도구: ") || text.ends_with("다시 돌린다.")
        });
        let theirs: Vec<_> = theirs.collect();
        assert_eq!(theirs.len(), 3);
        for element in theirs {
            let [x, _, wide, _] = element.rect;
            assert!(!element.text_cut && x + wide <= width, "{element:#?}");
        }
        // The rest of what they are waits below.
        ui.click("button", "자세히");
        assert!(ui.shows(Agent::ABOUT));
    }
}

#[test]
fn cp12_gui_section_of_own_agents_is_there_without_one() {
    let mut shown = fixtures::instructions();
    shown.agents.clear();
    let mut ui = Ui::new((WIDE.0, 3000.0));
    shortcut(&mut ui, 'i');
    let found = Found::Instructions(Ok(Box::new(shown)));
    ui.update(Update::Found(Ask::Instructions, found));
    assert!(ui.shows("PieCrust가 덧붙인 설명"));
    for words in ["내 에이전트", "도구: ", "모델: "] {
        assert!(!ui.shows(words), "{words}: {:#?}", ui.texts());
    }
}
