use piecrust_client::approval::{Ending, Event as Decision};
use piecrust_client::git::{ASK_FOR_A_COMMIT, ASK_FOR_A_PR, Git};
use piecrust_core::status::{Effort, Order, Report, Retry};

use super::*;
use crate::shared::kit::{ElementInfo, KitEnv, theme};

#[test]
fn cp12_gui_session_cannot_be_found_or_another_one_opens() {
    let mut ui = Ui::new(USUAL);
    ui.update(Update::Sessions(sessions()));
    let entries: Vec<String> = ui
        .names("button")
        .into_iter()
        .filter(|name| name.contains("전"))
        .collect();
    assert_eq!(
        entries,
        [
            "파서를 고쳐 줘, 실행 중, 5분 전",
            "(빈 대화), 끝남, 2일 전",
            "문구를 다듬어 줘, 끝남, 3시간 전",
        ]
    );
    ui.click("button", "문구를 다듬어 줘, 끝남, 3시간 전");
    assert_eq!(ui.sent(), [Command::Open(Open::Existing(id(2)))]);
}

#[test]
fn cp12_gui_open_session_looks_like_the_others() {
    let open = |ui: &Ui| -> Vec<String> {
        let names = ui.names("button").into_iter();
        names.filter(|name| name.contains("지금 열린")).collect()
    };
    let mut ui = Ui::new(USUAL);
    // The same but for the id.
    let twins = |running| (1..4).map(move |n| entry(n, "~/work", "고쳐 줘", n, n == running));
    ui.update(Update::Sessions(twins(2).collect()));
    assert_eq!(open(&ui), Vec::<String>::new());
    ui.update(attached(2, "~/work", Session::default()));
    assert_eq!(open(&ui), ["고쳐 줘, 지금 열린 세션, 실행 중, 2분 전"]);
    ui.update(Update::Sessions(twins(3).collect()));
    assert_eq!(open(&ui), ["고쳐 줘, 지금 열린 세션, 끝남, 2분 전"]);
}

#[test]
fn cp12_gui_narrow_window_has_no_way_to_another_session() {
    let mut ui = Ui::new(SMALL);
    ui.update(Update::Sessions(sessions()));
    assert!(!ui.shows("파서를 고쳐 줘"));
    ui.chord(Key::Command('b'), COMMAND);
    assert_eq!(ui.sent(), [Command::ListSessions]);
    // Two entries down with the arrow, and in.
    ui.press(Key::Down);
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), [Command::Open(Open::Existing(id(3)))]);
    // The conversation comes back with the session.
    ui.update(attached(3, "~/work/parser", Session::default()));
    assert_eq!(inputs(&ui), ["메시지"]);
}

#[test]
fn cp12_gui_diff_shows_other_lines_than_git() {
    let mut ui = Ui::new(WIDE);
    ui.click("button", "바뀐 내용");
    assert_eq!(ui.sent(), [Command::Ask(Ask::Changes)]);
    assert!(ui.shows("바뀐 내용을 읽는 중입니다"));
    ui.changes(&fixtures::large_diff(2, 3));
    assert!(ui.shows("파일 2개 · 추가 10줄 · 삭제 10줄"));
    assert!(ui.shows("샌드박스 안에서 온 내용입니다. 승인의 근거가 아닙니다."));
    let lines = ui.names("listitem");
    for expected in [
        "1번째 줄, 그대로: 그대로 0",
        "2번째 줄, 삭제: -- 지운 주석 0",
        "2번째 줄, 추가: ++ 더한 주석 0",
        "3번째 줄, 삭제: 옛 줄 0.0",
        "5번째 줄, 추가: 새 줄 0.2",
        "6번째 줄, 삭제: 짧은 끝 0",
    ] {
        assert!(lines.contains(&expected.into()), "{expected}: {lines:#?}");
    }
    // It came in three pieces and is one line again.
    let long = format!("6번째 줄, 추가: {}끝0", "긴 줄 ".repeat(2000));
    assert!(lines.contains(&long));

    ui.changes("");
    assert!(ui.shows("바뀐 것이 없습니다") && !ui.shows(".gitignore"));
    // A session that hides its only new file does not look like one that changed nothing.
    let hides = Changes {
        diff: Text::new(""),
        cut: None,
        hidden: Some(1),
    };
    ui.update(Update::Found(Ask::Changes, Found::Changes(Ok(hides))));
    assert!(ui.shows("새 파일이나 폴더: 1개"));
}

#[test]
fn cp12_gui_diff_hides_that_something_is_missing() {
    let mut ui = Ui::new(WIDE);
    ui.click("button", "바뀐 내용");
    ui.update(Update::Found(
        Ask::Changes,
        Found::Changes(Ok(Changes {
            diff: Text::new(&fixtures::large_diff(1, 3)),
            cut: Some(Text::new("너무 깁니다. 여기까지만")),
            hidden: None,
        })),
    ));
    assert!(ui.shows("너무 깁니다. 여기까지만") && ui.shows(Changes::LEFT_OUT));
    assert!(ui.shows("다 확인하지 못했습니다"));
    // There is none, and that does not look like a workspace without a change.
    ui.update(Update::Found(
        Ask::Changes,
        Found::Changes(Err(Text::new("git이\u{1b}[2J 없습니다"))),
    ));
    assert!(ui.shows("git이␛[2J 없습니다"));
    assert!(!ui.shows("바뀐 것이 없습니다") && !ui.shows("너무 깁니다. 여기까지만"));
    // Nobody can be asked.
    ui.lose_link();
    ui.click("button", "바뀐 내용");
    ui.click("button", "바뀐 내용");
    assert!(ui.shows("연결이 끊겼습니다. 다시 연결하면 보낼 수 있습니다"));
}

#[test]
fn cp12_gui_changed_file_cannot_be_picked_from_the_list() {
    let files = |ui: &Ui| -> Vec<String> {
        let names = ui.names("button").into_iter();
        names.filter(|name| name.starts_with("src/file")).collect()
    };
    let mut ui = Ui::new(WIDE);
    ui.click("button", "바뀐 내용");
    ui.changes(&fixtures::large_diff(8, 30));
    let few = files(&ui).len();
    ui.changes(&fixtures::large_diff(9, 30));
    assert_eq!(files(&ui).len(), few + 9, "{:#?}", ui.names("button"));
    assert!(files(&ui).contains(&"src/file0.rs, 지금 보는 파일".into()));
    assert!(!ui.shows("짧은 끝 5"));

    ui.click("button", "src/file6.rs");
    assert!(files(&ui).contains(&"src/file6.rs, 지금 보는 파일".into()));
    assert!(
        ui.names("listitem")
            .iter()
            .any(|line| line.contains("그대로 6"))
    );
    // No name of a file runs into the lines beside it.
    let elements = ui.window.elements();
    let of = |role: &str, name: &str| {
        let mut found = elements.iter().filter(|element| {
            element.role == role && element.accessible_name.as_deref() == Some(name)
        });
        found.next().unwrap().rect
    };
    let ([x, _, w, _], [lines, ..]) = (of("navigation", "바뀐 파일"), of("list", "바뀐 줄"));
    assert!((w - 200.0).abs() < 0.5 && (x + w - lines).abs() < 0.5);

    // The same count of other files.
    ui.changes(&fixtures::large_diff(9, 30).replace("src/file", "src/other"));
    assert!(files(&ui).is_empty(), "{:#?}", files(&ui));
    // Too narrow for both.
    let mut ui = Ui::new(SMALL);
    ui.open_all();
    ui.changes(&fixtures::large_diff(9, 3));
    assert!(!ui.names("navigation").contains(&"바뀐 파일".into()));
}

#[test]
fn cp12_gui_diff_tells_added_from_removed_only_by_color() {
    // One column, then two.
    for two_columns in [false, true] {
        let mut ui = Ui::new(USUAL);
        ui.click("button", "바뀐 내용");
        ui.changes(&fixtures::large_diff(1, 3));
        if two_columns {
            ui.click("button", "두 열로 보기");
        }
        let elements = ui.window.elements();
        let tops = |sign: &str| -> Vec<f32> {
            let signs = elements
                .iter()
                .filter(|element| element.text.as_deref() == Some(sign));
            signs.map(|element| element.rect[1].floor()).collect()
        };
        let line = |words: &str| {
            let found = elements.iter().find(|element| {
                let name = element.accessible_name.as_deref().unwrap_or_default();
                element.role == "listitem" && name.contains(words)
            });
            let [_, y, _, h] = found
                .unwrap_or_else(|| panic!("{words}: {elements:#?}"))
                .rect;
            y..y + h
        };
        let beside = |sign: &str, words: &str| tops(sign).iter().any(|y| line(words).contains(y));
        assert!(beside("−", "삭제: 옛 줄 0.0"));
        assert!(beside("+", "추가: 새 줄 0.2"));
        assert!(!beside("−", "그대로: 그대로 0") && !beside("+", "그대로: 그대로 0"));
        assert_eq!((tops("−").len(), tops("+").len()), (5, 5));
    }
}

#[test]
fn cp12_gui_open_diff_stays_behind_the_run() {
    let mut ui = Ui::after(WIDE, fixtures::prompt("고쳐 줘"));
    ui.open_all();
    assert!(ui.shows("src/file0.rs"));
    // The run may have changed the files again.
    ui.events([Event::RunSettled]);
    let looks = [Command::Ask(Ask::Changes), Command::Ask(Ask::Commands)];
    assert_eq!(ui.sent(), looks);
    assert!(ui.shows("src/file0.rs") && ui.shows("다시 읽는 중"));
    ui.changes(&fixtures::large_diff(1, 3));
    assert!(!ui.shows("다시 읽는 중") && !ui.shows("src/file1.rs"));
    // The icon says how many files changed, while the panel is closed too.
    ui.click("button", "바뀐 내용, 파일 1개");
    assert!(!ui.shows("src/file0.rs"));
    ui.events(fixtures::prompt("더 고쳐 줘"));
    drop(ui.sent());
    ui.events([Event::RunSettled]);
    assert_eq!(ui.sent(), looks);
    ui.changes(&fixtures::large_diff(12, 3));
    assert!(ui.shows("9+"));
    ui.click("button", "바뀐 내용, 파일 12개");
    assert!(ui.shows("src/file0.rs"));
    ui.update(attached(2, "~/work/site", Session::default()));
    assert!(!ui.shows("src/file0.rs"));
}

#[test]
fn cp15_gui_environment_is_not_there_or_out_of_date() {
    let found = |found| Update::Found(Ask::Environment, Found::Environment(found));
    let mut ui = Ui::new(WIDE);
    ui.click("button", "실행 환경");
    assert_eq!(ui.sent(), [Command::Ask(Ask::Environment)]);
    assert!(ui.shows("읽는 중"));
    ui.update(found(Err(Text::new("정책을 잃었습니다"))));
    assert!(ui.shows("정책을 잃었습니다") && !ui.shows("밖에서 확인한"));
    let known = fixtures::environment();
    ui.update(found(Ok(Box::new(known.clone()))));
    assert!(ui.shows("밖에서 확인한"));
    for section in known.sections(None) {
        assert!(ui.shows(section.title), "{}", section.title);
        for line in section.lines {
            assert!(ui.shows(&line), "{line}");
        }
    }
    // An approval may have opened something, and the run may have.
    let ended = Decision::Ended {
        id: fixtures::questions()[0].0.id.clone(),
        ending: Ending::Done,
    };
    ui.update(Update::Approval(ended));
    assert!(ui.sent().contains(&Command::Ask(Ask::Environment)));
    ui.events([Event::RunSettled]);
    assert!(ui.sent().contains(&Command::Ask(Ask::Environment)));
    // The requests named another model than the one that pi says it uses.
    assert!(!ui.shows("다릅니다"));
    ui.events(fixtures::status());
    assert!(ui.shows("다릅니다"));
    // It is of one session.
    ui.update(attached(2, "~/work/site", Session::default()));
    assert!(!ui.shows("macOS Seatbelt"));
}

fn git(found: Result<Box<Git>, Text>) -> Update {
    Update::Found(Ask::Git, Found::Git(found))
}

/// A push is on this page as it is in the journal, whatever a commit calls itself.
#[test]
fn cp03_gui_git_panel_hides_a_result_or_shows_an_old_one() {
    // High enough to build all of it.
    let mut ui = Ui::new((WIDE.0, 3000.0));
    ui.chord(
        Key::Command('b'),
        Mods {
            shift: true,
            ..COMMAND
        },
    );
    assert_eq!(ui.sent(), [Command::Ask(Ask::Git)]);
    assert!(ui.shows("읽는 중"));
    ui.update(git(Err(Text::new("git 저장소가 아닙니다"))));
    assert!(ui.shows("git 저장소가 아닙니다"));
    assert!(!ui.names("button").contains(&"커밋 요청".into()));
    ui.update(git(Ok(Box::default())));
    assert!(ui.shows("만든 commit이 없습니다") && ui.shows("승인한 push가 없습니다"));

    let mut known = fixtures::git();
    known.stuck = Some(Text::new("submodule link"));
    known.cut = Some(Text::new("commit이 더 있습니다"));
    known.more_kept = 251;
    ui.update(git(Ok(Box::new(known.clone()))));
    let mut lines = known.standing();
    lines.extend(known.commits.iter().map(ToString::to_string));
    lines.extend(known.pushes.iter().map(ToString::to_string));
    lines.extend(
        known
            .kept
            .iter()
            .flat_map(|kept| [kept.look(), kept.take()]),
    );
    lines.extend(known.rest());
    let seen = ui.texts();
    for line in lines {
        assert!(seen.contains(&line), "{line}: {seen:#?}");
    }
    // What taking it would replace stands before the command that takes it.
    let warning = known.kept[0].warning.as_ref().unwrap().as_str();
    let at = |words: &str| seen.iter().position(|line| line == words);
    assert!(at(warning).unwrap() < at(&known.kept[0].take()).unwrap());
    for part in ["submodule link", "commit이 더 있습니다", "보관한 까닭"] {
        assert!(seen.iter().any(|line| line.contains(part)), "{part}");
    }
    assert_eq!(ui.sent(), []);
    // What the run made comes out after it, and only then says PieCrust so.
    for event in [Event::RunSettled, Event::Announced("꺼냈습니다".into())] {
        ui.events([event]);
        assert!(ui.sent().contains(&Command::Ask(Ask::Git)));
    }
    ui.update(attached(2, "~/work/site", Session::default()));
    assert!(!ui.shows("origin/main"));
}

#[test]
fn cp12_gui_button_of_the_git_panel_sends_or_loses_something() {
    for size in [WIDE, SMALL] {
        let mut ui = Ui::new(size);
        ui.write("쓰던 글");
        for (name, prompt) in [
            ("커밋 요청", ASK_FOR_A_COMMIT),
            ("PR에 쓸 글 요청", ASK_FOR_A_PR),
        ] {
            // Beside the conversation it is still open.
            if !ui.names("button").contains(&name.into()) {
                ui.chord(
                    Key::Command('b'),
                    Mods {
                        shift: true,
                        ..COMMAND
                    },
                );
                ui.update(git(Ok(Box::new(fixtures::git()))));
            }
            drop(ui.sent());
            ui.click("button", name);
            // It is there to be changed, behind what was there, and the keyboard is with it.
            ui.write("!");
            let draft = format!("쓰던 글\n{prompt}!");
            assert!(ui.shows(&draft), "{:#?}", ui.texts());
            assert_eq!(ui.sent(), []);
            ui.chord(Key::Command('a'), COMMAND);
            ui.write("쓰던 글");
        }
    }
}

/// What the user runs is what the page shows.
#[test]
fn cp04_gui_copies_another_command_than_the_shown_one() {
    let mut known = fixtures::git();
    known.commits.clear();
    known.kept.truncate(1);
    for dark in [false, true] {
        let mut ui = Ui::with(WIDE, dark, Session::default());
        let clipboard = clipboard::memory();
        ui.window.use_clipboard(&clipboard);
        ui.click("button", "브랜치");
        ui.update(git(Ok(Box::new(known.clone()))));
        assert_eq!(faint(&ui), [""; 0], "dark {dark}");
        for (name, command) in [
            ("살펴보는 명령 복사", known.kept[0].look()),
            ("가져오는 명령 복사", known.kept[0].take()),
        ] {
            ui.click("button", name);
            assert_eq!(clipboard.text().unwrap().as_str(), command);
        }
    }
}

#[test]
fn cp16_gui_model_or_cost_cannot_be_seen_or_chosen() {
    const USAGE: &str = "토큰과 비용, 컨텍스트 24%";
    let mut ui = Ui::new(USUAL);
    assert!(!ui.shows("Claude"));
    ui.events(fixtures::status());
    ui.click("button", USAGE);
    assert!(ui.shows("안에서 온 내용") && ui.shows("비용 $0.41"));
    ui.press(Key::Escape);
    assert!(!ui.shows("비용 $"));
    ui.click("button", "모델, Claude Sonnet 4.6");
    ui.click("menuitemradio", "Claude Opus 5.5");
    let opus = Order::Model("claude-opus-5-5".into());
    assert_eq!(ui.sent(), [Command::Order(opus)]);
    assert!(!ui.shows("Opus"));
    ui.click("button", "추론 강도, 추론 중간");
    ui.click("menuitemradio", "높음");
    let high = Order::Effort(Effort::High);
    assert_eq!(ui.sent(), [Command::Order(high)]);

    ui.click("button", USAGE);
    ui.click("menuitem", "대화 압축");
    assert_eq!(ui.sent(), [Command::Order(Order::Compact)]);
    ui.events([Event::Ordered(Order::Compact)]);
    assert!(ui.shows("요약하는 중"));
    // Nothing that is written now is lost, or taken for a part of the old conversation.
    ui.click("textbox", "메시지");
    ui.write("다음 일");
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), []);
    assert_eq!(ui.window.state.draft(), "다음 일");
    ui.press(Key::Escape);
    assert_eq!(ui.sent(), [Command::Abort(0)]);

    let mut ui = Ui::after(USUAL, fixtures::prompt("시작"));
    ui.events(fixtures::status());
    let retry = Retry {
        attempt: 2,
        most: 3,
        reason: Text::new("529"),
    };
    ui.events([Event::Reported(Report::Retrying(retry))]);
    assert!(ui.shows("다시 묻는 중 2/3"));
    // A compaction would end the run.
    ui.click("button", USAGE);
    ui.click("menuitem", "대화 압축");
    assert_eq!(ui.sent(), []);
}

#[test]
fn cp12_gui_escape_stops_work_that_is_out_of_sight() {
    for size in [USUAL, SMALL] {
        let mut ui = Ui::after(size, fixtures::stream_without_breaks(3));
        ui.open_all();
        assert!(inputs(&ui).is_empty());
        ui.press(Key::Escape);
        assert_eq!(ui.sent(), []);
        assert_eq!(inputs(&ui), ["메시지"]);
        ui.press(Key::Escape);
        assert_eq!(ui.sent(), [Command::Abort(0)]);
    }
}

#[test]
fn cp12_gui_wish_for_less_motion_is_ignored() {
    // From the pointer: what a key does to a panel is done at once anyway.
    let width_at_once = |reduced_motion, opener: &str| {
        let mut ui = Ui::new(WIDE);
        ui.window.set_system_reduced_motion(reduced_motion);
        ui.window.click_by_role("button", opener);
        ui.window.frame(FRAME);
        ui.window.frame(FRAME);
        let input = |ui: &Ui| {
            let elements = ui.window.elements().into_iter();
            let mut inputs = elements.filter(|element| element.role == "main");
            inputs.next().unwrap().rect
        };
        let at_once = input(&ui);
        ui.settle();
        at_once == input(&ui)
    };
    // The column of the sessions closes, and a panel opens.
    for opener in ["세션", "바뀐 내용"] {
        assert!(width_at_once(true, opener), "{opener}");
        // Otherwise this test shows nothing.
        assert!(!width_at_once(false, opener), "{opener}");
    }
}

#[test]
fn cp12_gui_panel_from_the_keyboard_is_waited_for() {
    let mut ui = Ui::new(WIDE);
    let shift = Mods {
        shift: true,
        ..COMMAND
    };
    // It opens, another one takes its place, and Esc leaves it in a window where it covers.
    for (letter, name) in [('d', "바뀐 내용"), ('b', "브랜치")] {
        ui.window.key(KeyEvent {
            key: Key::Command(letter),
            mods: shift,
        });
        ui.window.frame(FRAME);
        let at_once = ui.region(name);
        ui.settle();
        assert_eq!(at_once, ui.region(name), "{name}");
    }
    // From the pointer it moves, or this test shows nothing.
    ui.window.click_by_role("button", "바뀐 내용");
    ui.window.frame(FRAME);
    let at_once = ui.region("바뀐 내용");
    ui.settle();
    assert_ne!(at_once, ui.region("바뀐 내용"));
}

#[test]
fn cp12_gui_window_of_some_size_hides_the_way_back() {
    for width in [480.0, 640.0, 799.0, 800.0, 1143.0, 1144.0, 3840.0] {
        let mut ui = Ui::after((width, 520.0), fixtures::short_session());
        ui.open_all();
        assert!(ui.shows("src/file0.rs"), "{width}");
        let covered = inputs(&ui).is_empty();
        assert_eq!(covered, width < 1144.0, "{width}");
        if covered {
            ui.click("button", "돌아가기");
        }
        assert_eq!(inputs(&ui), ["메시지"], "{width}");
        // Nothing leaves the window.
        for element in ui.window.elements() {
            let [x, _, w, _] = element.rect;
            assert!(x >= -0.5 && x + w <= width + 0.5, "{width}: {element:#?}");
        }
    }
}

#[test]
fn cp12_gui_panel_does_not_follow_its_icon_or_its_edge() {
    let page = |ui: &Ui| {
        let elements = ui.window.elements().into_iter();
        let mut pages = elements.filter(|element| element.role == "main");
        let [x, _, width, _] = pages.next().unwrap().rect;
        (x, x + width)
    };
    let mut ui = Ui::new(WIDE);
    let (left, right) = page(&ui);
    ui.click("button", "바뀐 내용");
    let beside = page(&ui);
    assert!(beside.0 == left && beside.1 < right);
    // The keyboard stays with the conversation. The arrows move the edge that has it.
    assert_eq!(inputs(&ui), ["메시지"]);
    let mut reach = |name: &str| {
        for _ in 0..100 {
            ui.press(Key::Tab);
            let elements = ui.window.elements();
            let focused = elements.into_iter().find(|element| element.focused);
            if focused
                .and_then(|element| element.accessible_name)
                .as_deref()
                == Some(name)
            {
                return;
            }
        }
        panic!("{name}");
    };
    reach("세션 너비");
    ui.press(Key::Right);
    assert!(page(&ui).0 > left);
    ui.press(Key::Left);
    assert_eq!(page(&ui), beside);
    // The same icon closes it.
    ui.click("button", "바뀐 내용");
    assert_eq!(page(&ui), (left, right));
    ui.click("button", "세션");
    assert!(page(&ui).0 < left);

    // Another session waits. The icon says so while the list is closed.
    let mut waiting = sessions();
    waiting[0].approvals = 1;
    ui.update(Update::Sessions(waiting));
    ui.click("button", "세션, 승인 대기 1");
    assert_eq!(page(&ui).0, left);
}

/// Tab reaches every control, and each says in Korean what it is.
#[test]
fn cp12_gui_control_has_no_name_or_no_way_to_it_without_a_mouse() {
    let mut ui = Ui::after(WIDE, fixtures::short_session());
    ui.open_all();
    ui.click("button", "작업 3단계, 실패 1");
    let mut reached = Vec::new();
    for _ in 0..100 {
        ui.press(Key::Tab);
        let elements = ui.window.elements();
        let focused = elements.into_iter().find(|element| element.focused);
        let focused = focused.expect("something has the keyboard");
        assert!(focused.focus_visible, "{focused:#?}");
        reached.push(focused.accessible_name.unwrap_or_default());
    }
    for name in [
        "세션",
        "파서를 고쳐 줘, 실행 중, 5분 전",
        "더 보기",
        "바뀐 내용, 파일 3개",
        "대화 기록",
        "생각",
        "메시지",
        "보내기",
        "작업 3단계, 실패 1",
        "새 세션",
        "바뀐 줄",
        "세션 너비",
        "바뀐 내용 너비",
    ] {
        assert!(reached.contains(&name.into()), "{name}: {reached:#?}");
    }
    for element in ui.window.elements() {
        let name = element.accessible_name.clone().unwrap_or_default();
        let korean = name.chars().any(|c| ('가'..='힣').contains(&c));
        let from_outside = name.contains("cargo") || name.contains("src/");
        assert!(!element.focusable || korean || from_outside, "{element:#?}");
    }
}

/// WCAG 2.2, 1.4.3 and 1.4.11, on what is drawn.
#[test]
fn cp12_gui_words_or_controls_cannot_be_told_from_their_ground() {
    for dark in [false, true] {
        let mut session = Session::default();
        let mut events = fixtures::prompt("파서를 고쳐 줘");
        events.extend(fixtures::short_session());
        events.push(Event::Problem("안 됐습니다".into()));
        events.push(Event::Notice("알립니다".into()));
        events.push(Event::Announced("PieCrust가 알립니다".into()));
        for event in events {
            piecrust_core::step(&mut session, event);
        }
        let mut ui = Ui::with(WIDE, dark, Session::default());
        ui.update(attached(1, "~/work/parser", session));
        ui.open_all();
        assert!(ui.shows("지금 열린 세션"));
        ui.click("button", "작업 3단계, 실패 1");
        // The ground of the open session is the strongest tint under any words. No link and
        // nothing faint need be on it now, and either may come to be.
        let elements = ui.window.elements();
        let open = elements.iter().find(|element| {
            let name = element.accessible_name.as_deref();
            name.is_some_and(|name| name.contains("지금 열린 세션"))
        });
        let open = ground(&ui, &open.unwrap().path);
        let k = theme::build(&KitEnv::new(dark));
        for color in [k.c.text_faint, k.c.text_accent] {
            assert!(contrast(color, open) >= 4.5, "dark {dark}");
        }
        // The menu takes the names from what is under it.
        ui.click("button", "더 보기");
        assert!(ui.texts().len() > 40);
        assert_eq!(faint(&ui), [""; 0], "dark {dark}");
        let elements = ui.window.elements();
        // The ground of the open session is the strongest tint under any words. No link and
        // nothing faint need be on it now, and either may come to be.
        // The frame of the input has its role too, and the border.
        let edges: Vec<f32> = elements
            .iter()
            .filter(|element| element.role == "textbox")
            .filter_map(|element| Some(contrast(element.border_color?, ground(&ui, &element.path))))
            .collect();
        assert!(
            !edges.is_empty() && edges.iter().all(|edge| *edge >= 3.0),
            "{edges:?}"
        );
    }
}

/// Everything below, from the window up. Its tints are translucent.
fn ground(ui: &Ui, path: &str) -> Color {
    let mut below = ui.window.elements();
    below.retain(|other| path == other.path || path.starts_with(&format!("{}/", other.path)));
    below.sort_by_key(|other| other.path.len());
    let fills = below.into_iter().map(|other| other.fill);
    fills.reduce(|below, top| over(top, below)).unwrap()
}

/// The words that are hard to read on what is under them.
fn faint(ui: &Ui) -> Vec<String> {
    let mut faint = Vec::new();
    for element in ui.window.elements() {
        let Some(text) = element.text else { continue };
        // A rolling number draws with the texts inside it, which are here too.
        if element.role == "text" && element.text_color.is_none() {
            continue;
        }
        let ratio = contrast(element.text_color.unwrap(), ground(ui, &element.path));
        if ratio < 4.5 {
            faint.push(format!("{ratio} {} {text}", element.path));
        }
    }
    faint
}

/// The input for a message, if it is there. The field above the sessions is another one.
fn inputs(ui: &Ui) -> Vec<String> {
    let names = ui.names("textbox");
    names.into_iter().filter(|name| name == "메시지").collect()
}

fn contrast(a: Color, b: Color) -> f32 {
    let luminance = |color: Color| 0.2126 * color.r + 0.7152 * color.g + 0.0722 * color.b;
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[test]
fn cp12_gui_conversation_wraps_anew_while_a_panel_opens() {
    let words = "바늘 ".repeat(60);
    let events = piecrust_testkit::fixtures::message(&[Block::Answer(words)]);
    let mut ui = Ui::after(WIDE, events);
    let answer = |ui: &Ui| {
        let mut elements = ui.window.elements().into_iter();
        let text =
            |element: &ElementInfo| element.text.as_deref().is_some_and(|t| t.starts_with('바'));
        elements.find(text).unwrap().rect
    };
    let input_end = |ui: &Ui| {
        let mut elements = ui.window.elements().into_iter();
        let input = elements.find(|element| element.key.as_deref() == Some("input"));
        let [x, _, w, _] = input.unwrap().rect;
        x + w
    };
    let before = input_end(&ui);
    let mut widths = vec![answer(&ui)[2]];
    ui.window.click_by_role("button", "바뀐 내용");
    ui.window.frame(FRAME);
    let (early, early_end) = (answer(&ui), input_end(&ui));
    for _ in 0..30 {
        widths.push(answer(&ui)[2]);
        ui.window.frame(FRAME);
    }
    widths.dedup();
    assert_eq!(widths.len(), 2, "{widths:?}");
    // It was still on its way, or this test shows nothing.
    ui.settle();
    assert_ne!(early[0], answer(&ui)[0]);
    // The composer moves with the panel at both edges and does not take its new width at once.
    let way = before - input_end(&ui);
    assert!(before - early_end < way / 4.0, "{before} {early_end} {way}");
}
