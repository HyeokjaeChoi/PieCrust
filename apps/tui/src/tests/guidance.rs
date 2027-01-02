use crossterm::event::KeyCode;
use piecrust_client::instructions::{Agent, Instructions, Part, Skill, Trust};
use piecrust_client::{Ask, Command, Found, Update, slash};
use piecrust_core::status::{self, CommandOrigin, Order, Report};
use piecrust_core::{Event, Text};
use piecrust_testkit::{fixtures, replay};

use super::{NONE, Ui};

impl Ui {
    fn planning() -> Self {
        Ui::after(80, 40, fixtures::planning_session())
    }

    pub(super) fn command(&mut self, name: &str) {
        self.write(name);
        self.key(KeyCode::Enter, NONE);
    }
}

/// The panel of the instructions, with this in it.
fn panel(width: u16, height: u16, change: impl FnOnce(&mut Instructions)) -> Ui {
    let mut shown = fixtures::instructions();
    change(&mut shown);
    let mut ui = Ui::new(width, height);
    ui.command("/지침");
    let found = Found::Instructions(Ok(Box::new(shown)));
    ui.update(Update::Found(Ask::Instructions, found));
    ui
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
        "보장이 아닙니다",
        "에이전트가 제안한 계획",
        "lines()",
        "완료  실패하는 테스트 확인",
        "지금  줄 나누기 고치기",
        "남음  테스트 다시 돌리기",
        "안의 내용",
    ] {
        assert!(screen.contains(line), "{line}:\n{screen}");
    }
    let off = Command::Order(Order::Plan(false));
    ui.key(KeyCode::Char(' '), NONE);
    assert_eq!(ui.sent(), std::slice::from_ref(&off));
    ui.wait();
    ui.key(KeyCode::Backspace, NONE);
    assert_eq!(ui.sent(), [Command::Order(Order::RefusePlan)]);
    // Taken as it is: the mode goes off before the model hears of it.
    ui.key(KeyCode::Enter, NONE);
    let go = Command::Submit("제안한 계획대로 진행해 주세요.".into());
    assert_eq!(ui.sent(), [off.clone(), go]);

    let mut ui = Ui::planning();
    ui.command("/할 일");
    ui.wait();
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
    let mut ui = Ui::new(80, 80);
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
        "안의 내용",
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
        "\"release-notes\" · 내 스킬",
        "\"deploy\" · 이 폴더의 스킬",
        "`scripts/ship.sh`를 돌린다.",
        "\"assets/logo.png\" · 내용을 보일 수 없음, 47 KiB",
        "\"scripts/old.sh\" · 글이 아닌 바이트 1개",
        "# caf\\xe9",
        "\"scripts/ship.sh\" · 실행 파일",
        "cargo build --release",
        "scp target/release/x host:",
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
    // With what they would not have seen, right there.
    let picked = screen.split("› \"deploy\" · 이 폴더의 스킬").nth(1);
    let after: Vec<&str> = picked.unwrap().lines().skip(1).take(2).collect();
    assert!(after[0].contains("꺼짐"), "{screen}");
    let unseen = "내용을 보일 수 없는 파일 1개도 함께 켜집니다: \"assets/logo.png\"";
    assert!(after[1].contains(unseen), "{screen}");
    ui.wait();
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
    // A command of the user's own with that name neither takes its place nor stands beside it.
    let review = status::Command {
        name: Text::new("review"),
        about: Text::new("내 것"),
        origin: CommandOrigin::MyCommand,
    };
    let reported = Event::Reported(Report::Commands(vec![review]));
    let mut ui = Ui::after(80, 24, [reported.clone()]);
    ui.write("/rev");
    let screen = ui.screen();
    let ours = screen
        .matches("이 세션에서 바뀐 것을 에이전트가 검토")
        .count();
    assert_eq!(ours, 1, "{screen}");
    assert!(!screen.contains("내 명령"), "{screen}");
    let mut ui = Ui::after(80, 24, [reported]);
    ui.command("/review");
    assert_eq!(ui.sent(), [Command::Submit(slash::REVIEW.to_owned())]);
}

#[test]
fn cp12_way_back_is_missing_in_a_narrow_panel() {
    // With the longest words for the picked skill.
    let mut ui = panel(40, 24, |shown| {
        let skills = shown.skills.iter_mut();
        skills.for_each(|skill| skill.trust = Trust::Changed);
    });
    ui.key(KeyCode::Tab, NONE);
    let last = ui.rows().pop().unwrap();
    for word in ["Space", "Esc", "돌아가기"] {
        assert!(last.contains(word), "{word}: {last}");
    }
}

#[test]
fn cp10_file_of_a_skill_speaks_for_piecrust() {
    // Words of PieCrust in both files of a skill and in a name, on lines that go on too.
    let forged = format!("\"mine\" · 내 스킬\n\n켜짐\n{}\n", "켜짐 ".repeat(40));
    for width in [80, 40] {
        let ui = panel(width, 100, |shown| {
            shown.skills.retain(|skill| skill.name.as_str() == "deploy");
            let skill = shown.skills.first_mut().unwrap();
            skill.text = Text::new(&forged);
            skill.others = vec![Part {
                path: Text::new(&format!("{} 켜짐", "a".repeat(80))),
                runs: false,
                size: 9,
                strange: 0,
                text: Some(Text::new(&forged)),
            }];
        });
        let rows = ui.rows();
        let theirs = rows.iter();
        let theirs = theirs.filter(|row| row.contains("mine") || row.contains("켜짐"));
        let theirs: Vec<&String> = theirs.collect();
        // Both files, and the end of the name.
        assert!(theirs.len() >= 7, "{}", ui.screen());
        for row in theirs {
            assert!(row.starts_with("    "), "{row:?}:\n{}", ui.screen());
        }
    }
}

/// Without blanks and breaks, so that a wrapped text is found.
fn packed(text: &str) -> String {
    text.split_whitespace().collect()
}

#[test]
fn cp12_tui_tools_of_an_own_agent_are_not_shown() {
    for width in [80, 40] {
        let ui = panel(width, 100, |_| {});
        let screen = packed(&ui.screen());
        // In this order, above the skills. What one can do stands right under its name.
        let mut rest = screen.clone();
        for part in [
            Agent::ABOUT,
            "\"검토자\" 도구: read, grep, web_search · 모델: Claude Haiku 4.5",
            "바뀐 코드를 읽고 빠진 것을 찾는다.",
            "\"테스트-고치기\" 도구: read, bash, edit · 모델: 부른 에이전트와 같음",
            "실패하는 테스트를 고치고 다시 돌린다.",
            Skill::ABOUT,
        ] {
            let at = rest.find(&packed(part));
            let at = at.unwrap_or_else(|| panic!("{width}: {part}:\n{}", ui.screen()));
            rest = rest.split_off(at + packed(part).len());
        }
        assert_eq!(screen.matches(&packed(Agent::ABOUT)).count(), 1);
    }
}

#[test]
fn cp12_tui_section_of_own_agents_is_there_without_one() {
    let ui = panel(80, 100, |shown| shown.agents.clear());
    let screen = ui.screen();
    assert!(screen.contains("PieCrust가 덧붙인 설명"), "{screen}");
    for words in ["내 에이전트", "도구:", "모델:"] {
        assert!(!screen.contains(words), "{words}:\n{screen}");
    }
}

/// The user may have copied the file of an agent from a stranger.
#[test]
fn cp10_tui_description_of_an_own_agent_speaks_for_piecrust() {
    let forged = "mine\n\"mine\"\n도구: mine\n".to_owned() + &"mine ".repeat(30);
    for width in [80, 40] {
        let ui = panel(width, 100, |shown| {
            shown.agents[0].about = Text::new(&forged);
        });
        let rows = ui.rows();
        let theirs: Vec<&String> = rows.iter().filter(|row| row.contains("mine")).collect();
        assert!(theirs.len() >= 4, "{}", ui.screen());
        for row in theirs {
            assert!(row.starts_with("    "), "{row:?}:\n{}", ui.screen());
        }
    }
}

/// The agent proposes when it likes, also another plan while the user reads one.
#[test]
fn cp19_key_from_before_a_plan_answers_it() {
    let off = Command::Order(Order::Plan(false));
    let go = Command::Submit("제안한 계획대로 진행해 주세요.".into());
    let refused = Command::Order(Order::RefusePlan);
    let keys = [
        (KeyCode::Enter, vec![off.clone(), go]),
        (KeyCode::Backspace, vec![refused]),
        (KeyCode::Tab, vec![off]),
    ];
    for (code, sends) in keys {
        let mut ui = Ui::planning();
        ui.command("/할 일");
        ui.press_too_early(code);
        let other = Report::Note {
            key: "plan".into(),
            text: Some("모두 지웁니다.".into()),
        };
        ui.events([Event::Reported(other)]);
        assert!(ui.screen().contains("모두 지웁니다."), "{}", ui.screen());
        ui.press_too_early(code);
        ui.key(code, NONE);
        assert_eq!(ui.sent(), sends);
    }
}

#[test]
fn cp12_skill_is_turned_on_by_a_key_from_before_it() {
    let space = KeyCode::Char(' ');
    let yes = [Command::Ask(Ask::Skill(Text::new("deploy"), true))];
    let mut ui = panel(80, 60, |_| {});
    ui.sent();
    ui.wait();
    ui.key(KeyCode::Tab, NONE);
    ui.press_too_early(space);
    // Another list comes when a run is over.
    let mut other = fixtures::instructions();
    other.skills.retain(|skill| skill.name.as_str() == "deploy");
    let found = Found::Instructions(Ok(Box::new(other)));
    ui.update(Update::Found(Ask::Instructions, found));
    ui.press_too_early(space);
    ui.key(space, NONE);
    assert_eq!(ui.sent(), yes);
}
