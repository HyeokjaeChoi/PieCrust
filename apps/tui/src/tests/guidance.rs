use crossterm::event::KeyCode;
use piecrust_client::{Ask, Command, Update, slash};
use piecrust_core::Text;
use piecrust_core::status::Order;
use piecrust_testkit::{fixtures, replay};

use super::{NONE, Ui};

impl Ui {
    fn planning() -> Self {
        Ui::after(80, 40, fixtures::planning_session())
    }

    fn command(&mut self, name: &str) {
        self.write(name);
        self.key(KeyCode::Enter, NONE);
    }
}

#[test]
fn cp12_plan_or_list_of_steps_is_not_shown_or_its_keys_do_another_thing() {
    // One line above the composer says it while the page is closed.
    let mut ui = Ui::planning();
    let (aim, _) = ui.find("계획 모드 · 제안한 계획이 기다립니다").unwrap();
    assert!(aim < ui.cursor().0, "{}", ui.screen());
    assert!(ui.screen().contains("지금: 줄"), "{}", ui.screen());
    assert!(ui.find("/할 일").is_some(), "{}", ui.screen());

    ui.command("/할 일");
    let screen = ui.screen();
    for line in [
        "계획 모드: 켜짐",
        "라 보장이",
        "에이전트가 제안한 계획",
        "lines()",
        "완료  실패하는 테스트 확인",
        "지금  줄 나누기 고치기",
        "남음  테스트 다시 돌리기",
        "안에서 온 내용",
    ] {
        assert!(screen.contains(line), "{line}:\n{screen}");
    }
    let off = Command::Order(Order::Plan(false));
    ui.key(KeyCode::Char(' '), NONE);
    assert_eq!(ui.sent(), std::slice::from_ref(&off));
    ui.key(KeyCode::Backspace, NONE);
    assert_eq!(ui.sent(), [Command::Order(Order::RefusePlan)]);
    // Taken as it is: the mode goes off before the model hears of it.
    ui.key(KeyCode::Enter, NONE);
    let go = Command::Submit("제안한 계획대로 진행해 주세요.".into());
    assert_eq!(ui.sent(), [off.clone(), go]);

    let mut ui = Ui::planning();
    ui.command("/할 일");
    ui.key(KeyCode::Tab, NONE);
    assert_eq!(ui.sent(), std::slice::from_ref(&off));
    let screen = ui.screen();
    assert!(screen.contains("아래 계획대로 진행해 주세요."), "{screen}");
    assert!(screen.contains("CRLF 테스트"), "{screen}");

    let mut ui = Ui::planning();
    ui.command("/계획");
    assert_eq!(ui.sent(), [off]);
    let mut ui = Ui::new(80, 24);
    ui.command("/계획");
    assert_eq!(ui.sent(), [Command::Order(Order::Plan(true))]);
}

#[test]
fn cp12_instructions_are_not_shown_as_the_model_got_them() {
    let mut ui = Ui::new(80, 60);
    ui.command("/지침");
    assert_eq!(ui.sent(), [Command::Ask(Ask::Instructions)]);
    assert!(ui.screen().contains("지침을 읽는 중입니다"));
    let found = replay::found(&Ask::Instructions);
    ui.update(Update::Found(Ask::Instructions, found));
    let screen = ui.screen();
    for line in [
        "AGENTS.md · 내 전역",
        "CLAUDE.md · 이 폴더 · 바뀜",
        "+ - unwrap을 쓰지 않는다.",
        "PieCrust가 덧붙인 설명",
        "You run in a sandbox",
        "안에서 온 내용",
    ] {
        assert!(screen.contains(line), "{line}:\n{screen}");
    }
}

#[test]
fn cp12_skill_of_the_workspace_cannot_be_confirmed_after_reading_it() {
    let mut ui = Ui::new(80, 60);
    ui.command("/지침");
    ui.update(Update::Found(
        Ask::Instructions,
        replay::found(&Ask::Instructions),
    ));
    let screen = ui.screen();
    for line in [
        "release-notes · 내 스킬",
        "deploy · 이 폴더의 스킬",
        "`scripts/ship.sh`를 돌린다.",
        "함께 든 파일: scripts/ship.sh",
        "파일이 64개보다 많아",
    ] {
        assert!(screen.contains(line), "{line}:\n{screen}");
    }
    drop(ui.sent());
    // Nothing is turned on that the user has not been taken to.
    ui.key(KeyCode::Char(' '), NONE);
    assert_eq!(ui.sent(), []);
    // The first Tab marks the only one that the user can say something about.
    ui.key(KeyCode::Tab, NONE);
    let screen = ui.screen();
    assert!(screen.contains("› deploy · 이 폴더의 스킬"), "{screen}");
    ui.key(KeyCode::Char(' '), NONE);
    let yes = Ask::Skill(Text::new("deploy"), true);
    assert_eq!(ui.sent(), [Command::Ask(yes)]);
}

#[test]
fn cp12_menu_hides_who_wrote_a_command_or_review_is_not_sent() {
    let mut ui = Ui::after(80, 40, fixtures::status());
    ui.write("/s");
    let screen = ui.screen();
    for line in ["내 스킬. ", "이 폴더의 스킬. "] {
        assert!(screen.contains(line), "{line}:\n{screen}");
    }
    let mut ui = Ui::after(80, 40, fixtures::status());
    ui.write("/fix");
    assert!(ui.screen().contains("내 명령. "), "{}", ui.screen());
    for (written, prompt) in [("/검토", slash::REVIEW), ("/init", slash::INIT)] {
        let mut ui = Ui::new(80, 24);
        ui.command(written);
        assert_eq!(ui.sent(), [Command::Submit(prompt.to_owned())]);
    }
}
