use piecrust_client::approval::{Ending, Event as Decision};
use std::borrow::Cow;

use piecrust_client::browser::{Asks, Browser, Engine, Watched};
use piecrust_client::git::{ASK_FOR_A_COMMIT, ASK_FOR_A_PR, Git};
use piecrust_client::memory::Remember;
use piecrust_client::parts::Part;
use piecrust_client::plugins::Manage;
use piecrust_client::{Mcp, Server, mcp_servers};
use piecrust_core::status::{Effort, Model, Order, Report, Retry};
use piecrust_testkit::replay::{checks, found};

use super::*;
use crate::shared::kit::{ElementInfo, KitEnv, theme};
use piecrust_core::{Source, step};
use piecrust_testkit::{FakeVoice, fixtures};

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
            "파서를 고쳐 줘, 열려 있음, 5분 전",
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
    assert_eq!(open(&ui), ["고쳐 줘, 지금 열린 세션, 2분 전"]);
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
fn cp16_gui_narrow_window_loses_the_folder_or_the_reasoning_effort() {
    let mut ui = Ui::new(SMALL);
    ui.events(fixtures::status());
    // The name of the folder stays, and the effort moves to the menu of the model.
    assert!(ui.shows("work"), "{:?}", ui.names("button"));
    assert!(
        !ui.names("button")
            .iter()
            .any(|name| name.starts_with("추론"))
    );
    ui.click("button", "모델, Claude Sonnet 4.6");
    // The menu is longer than the room below the input, and goes on to its end.
    ui.press(Key::End);
    assert_eq!(ui.keyboard(), "추론 높음");
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), [Command::Order(Order::Effort(Effort::High))]);
}

#[test]
fn cp16_gui_row_below_the_input_lays_one_thing_over_another() {
    let long = "Claude Sonnet 4.6 아주 긴 이름을 가진 미리보기 모델 2026-12-01";
    let uses = Event::Reported(Report::Uses {
        model: Some(Model {
            id: Text::new("claude-sonnet-4-6"),
            name: Text::new(long),
        }),
        effort: Effort::Medium,
    });
    for size in [SMALL, (640.0, 520.0), USUAL] {
        for runs in [false, true] {
            let mut session = fixtures::status();
            session.push(uses.clone());
            if runs {
                session.extend(fixtures::stream_without_breaks(1));
            }
            let ui = Ui::after(size, session);
            let case = format!("{}, runs {runs}", size.0);
            let elements = ui.window.elements();
            let input = elements
                .iter()
                .find(|element| element.key.as_deref() == Some("input"));
            let [left, top, _, height] = input.unwrap().rect;
            // The last button of the input ends where both rows have to.
            let sends = if runs { "중단" } else { "보내기" };
            let [send, lower, wide, tall] = named(&ui, "button", sends).rect;
            let (right, lower) = (send + wide, lower + tall);
            let row: Vec<(&str, [f32; 4])> = elements
                .iter()
                .filter(|element| !element.exiting && element.rect[1] >= top + height)
                .filter(|element| element.rect[0] >= left - 1.0)
                .filter_map(|element| Some((element.text.as_deref()?, element.rect)))
                .filter(|(_, rect)| rect[2] > 0.0)
                .collect();
            for (at, (words, [x, y, wide, _])) in row.iter().enumerate() {
                let ends = if *y < lower { send } else { right + theme::S2 };
                assert!(x + wide <= ends, "{case}: {words} sticks out: {row:?}");
                for (others, [other, below, broad, _]) in &row[at + 1..] {
                    let apart = x + wide <= other + 0.5
                        || other + broad <= x + 0.5
                        || (*y < lower) != (*below < lower);
                    assert!(apart, "{case}: {words} and {others} overlap: {row:?}");
                }
            }
            for stays in ["Claude Sonnet", "샌드박스 안"] {
                let found = row.iter().find(|(words, _)| words.starts_with(stays));
                let wide = found.map_or(0.0, |(_, rect)| rect[2]);
                assert!(wide > 40.0, "{case}: {stays} is {wide} wide: {row:?}");
            }
        }
    }
}

#[test]
fn cp12_gui_diff_shows_other_lines_than_git() {
    let mut ui = Ui::new(WIDE);
    ui.click("button", "바뀐 내용");
    assert_eq!(ui.sent(), asked_for_the_diff());
    assert!(ui.shows("바뀐 내용을 읽는 중입니다"));
    ui.changes(&fixtures::large_diff(2, 3));
    assert!(ui.shows("파일 2개 · 추가 10줄 · 삭제 10줄"));
    assert!(ui.shows("샌드박스 안에서 온 내용입니다. 승인할 때는 믿지 마세요."));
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
        hidden: Some(1),
        ..fixtures::changes("")
    };
    ui.update(Update::Found(Ask::Changes, Found::Changes(Ok(hides))));
    ui.click("button", "표시하지 않은 항목 1개");
    assert!(ui.shows("새 파일이나 폴더: 1개"));
}

#[test]
fn cp13_gui_what_the_diff_leaves_out_is_not_said() {
    use piecrust_core::Sourced;

    let mut ui = Ui::new(WIDE);
    ui.click("button", "바뀐 내용");
    ui.update(Update::Found(
        Ask::Changes,
        Found::Changes(Ok(Changes {
            hidden: Some(2),
            ..fixtures::changes(&fixtures::large_diff(1, 3))
        })),
    ));
    // Whose words these are, and how much the session hid, are in sight while the rest is not.
    assert!(ui.shows(Changes::SOURCE.words()) && ui.shows("표시하지 않은 항목 2개"));
    assert!(!ui.shows(Changes::LEFT_OUT) && !ui.shows(".gitignore"));
    ui.click("button", "표시하지 않은 항목 2개");
    assert!(ui.shows(Changes::LEFT_OUT) && ui.shows("새 파일이나 폴더: 2개"));
    ui.click("button", "표시하지 않은 항목 2개");
    assert!(!ui.shows(Changes::LEFT_OUT) && ui.shows(Changes::SOURCE.words()));
}

#[test]
fn cp12_gui_diff_hides_that_something_is_missing() {
    let mut ui = Ui::new(WIDE);
    ui.click("button", "바뀐 내용");
    ui.update(Update::Found(
        Ask::Changes,
        Found::Changes(Ok(Changes {
            cut: Some(Text::new("너무 깁니다. 여기까지만")),
            hidden: None,
            ..fixtures::changes(&fixtures::large_diff(1, 3))
        })),
    ));
    assert!(ui.shows("너무 깁니다. 여기까지만"));
    ui.click("button", "표시하지 않은 항목");
    assert!(ui.shows(Changes::LEFT_OUT));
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

    // Files of 40 hunks each, whose heads are higher than rune takes them for: the one that is
    // picked still goes to the top, with the head of its first hunk right under its own.
    let hunked: String = (0..9).map(|file| hunked(file, 40)).collect();
    ui.changes(&hunked);
    for file in [2, 8, 6] {
        ui.click("button", &format!("src/file{file}.rs"));
        let elements = ui.window.elements();
        let top = |role: &str, words: &str| {
            let found = elements.iter().find(|element| {
                let name = element.accessible_name.as_deref().unwrap_or_default();
                element.role == role && name.contains(words)
            });
            found.unwrap_or_else(|| panic!("no {role} {words}")).rect[1]
        };
        let line = top("listitem", &format!("그대로: {file}.0"));
        let below = line - top("group", "바뀐 줄");
        assert!(
            (below - 2.0 * theme::HUNK_HEAD).abs() < 1.0,
            "file {file}: {below}"
        );
    }

    // The same count of other files.
    ui.changes(&fixtures::large_diff(9, 30).replace("src/file", "src/other"));
    assert!(files(&ui).is_empty(), "{:#?}", files(&ui));
    // Too narrow for both.
    let mut ui = Ui::new(SMALL);
    ui.open_all();
    ui.changes(&fixtures::large_diff(9, 3));
    assert!(!ui.names("navigation").contains(&"바뀐 파일".into()));
}

/// One file with this many hunks, each with lines left out before it.
fn hunked(file: usize, hunks: usize) -> String {
    let mut diff = format!(
        "diff --git a/src/file{file}.rs b/src/file{file}.rs\nindex 1111111..2222222 100644\n\
         --- a/src/file{file}.rs\n+++ b/src/file{file}.rs\n"
    );
    for hunk in 0..hunks {
        let (old, new) = (10 * hunk + 5, 11 * hunk + 5);
        diff += &format!("@@ -{old},1 +{new},2 @@\n {file}.{hunk}\n+더한 줄\n");
    }
    diff
}

/// One hunk begins at line 1, the next one touches it, and lines are left out before the two
/// others, the last of which has a long name of a function. A file without lines follows.
fn four_hunks() -> String {
    format!(
        "diff --git a/a.rs b/a.rs\nindex 1111111..2222222 100644\n--- a/a.rs\n+++ b/a.rs\n\
         @@ -1,2 +1,2 @@\n one\n-two\n+TWO\n@@ -3,2 +3,2 @@\n three\n-four\n+FOUR\n\
         @@ -12,1 +12,1 @@\n-twelve\n+TWELVE\n@@ -20,1 +20,2 @@ {}\n twenty\n+more\n\
         diff --git a/p.png b/p.png\nindex 1111111..2222222 100644\n\
         Binary files a/p.png and b/p.png differ\n",
        "pub fn long_name ".repeat(30)
    )
}

/// The first element of this role whose name has these words.
pub(super) fn named(ui: &Ui, role: &str, words: &str) -> ElementInfo {
    let mut elements = ui.window.elements().into_iter();
    let found = elements.find(|element| {
        let name = element.accessible_name.as_ref().or(element.label.as_ref());
        element.role == role && name.is_some_and(|name| name.contains(words))
    });
    found.unwrap_or_else(|| panic!("no {role} {words}"))
}

pub(super) fn press_at(ui: &mut Ui, [x, y, width, height]: [f32; 4]) {
    let (x, y) = (x + width / 2.0, y + height / 2.0);
    ui.window.pointer_move(x, y);
    ui.window.pointer_down(x, y);
    ui.window.pointer_up(x, y);
    ui.settle();
}

#[test]
fn cp12_gui_hunk_and_its_buttons_are_apart() {
    let firsts = [
        "1번째 줄, 그대로: one",
        "3번째 줄, 그대로: three",
        "12번째 줄, 삭제: twelve",
        "20번째 줄, 그대로: twenty",
    ];
    // Two columns need the room that the panel has where it covers the conversation.
    for (size, two_columns) in [(WIDE, false), (USUAL, true)] {
        let mut ui = Ui::new(size);
        ui.click("button", "바뀐 내용");
        ui.changes(&four_hunks());
        if two_columns {
            ui.click("button", "두 열로 보기");
        }
        drop(ui.sent());
        let heads = |ui: &Ui| -> Vec<ElementInfo> {
            let elements = ui.window.elements().into_iter();
            let heads = elements.filter(|element| {
                let name = element.accessible_name.as_deref().unwrap_or_default();
                element.role == "group" && name.starts_with("묶음 ")
            });
            heads.collect()
        };
        let found = heads(&ui);
        let names: Vec<&str> = found
            .iter()
            .map(|head| head.accessible_name.as_deref().unwrap())
            .collect();
        // All of it, once for each hunk.
        assert_eq!(
            names[..3],
            [
                "묶음 1/4, @@ -1,2 +1,2 @@",
                "묶음 2/4, @@ -3,2 +3,2 @@",
                "묶음 3/4, 바뀌지 않은 7줄 뒤, @@ -12 +12 @@",
            ]
        );
        let last = "묶음 4/4, 바뀌지 않은 7줄 뒤, @@ -20 +20,2 @@ pub fn long_name ";
        assert!(names.len() == 4 && names[3].starts_with(last), "{names:#?}");
        assert!(ui.shows("앞의 7줄은 그대로"));
        let list = named(&ui, "group", "바뀐 줄").rect;
        let buttons = |name: &str| -> Vec<[f32; 4]> {
            let elements = ui.window.elements().into_iter();
            let named = elements.filter(|element| element.label.as_deref() == Some(name));
            named.map(|element| element.rect).collect()
        };
        let (marks, bins) = (buttons("봤음으로 표시"), buttons("이 묶음 버리기"));
        assert_eq!((marks.len(), bins.len()), (4, 4));
        for (nth, head) in found.iter().enumerate() {
            let [x, y, width, height] = head.rect;
            assert_eq!((x, width, height), (list[0], list[2], theme::HUNK_HEAD));
            // Directly above its first line, and its buttons within it.
            let line = named(&ui, "listitem", firsts[nth]).rect;
            assert!((line[1] - y - height).abs() < 0.5, "{nth}: {line:?}");
            for [_, top, _, tall] in [marks[nth], bins[nth]] {
                assert!(top >= y && top + tall <= y + height, "{nth}: {top}");
            }
        }
        // The long name is cut before the buttons.
        let mut texts = ui.window.elements().into_iter();
        let section = texts.find(|element| {
            let text = element.text.as_deref();
            text.is_some_and(|text| text.starts_with("pub fn"))
        });
        let [x, _, width, _] = section.unwrap().rect;
        assert!(x + width <= marks[3][0], "{x} {width}");

        // With the keyboard: the mark, the bin, then those of the next hunk. The ring of a button
        // lies within its head.
        let focused = |ui: &mut Ui| -> ElementInfo {
            ui.press(Key::Tab);
            let mut elements = ui.window.elements().into_iter();
            elements.find(|element| element.focus_visible).unwrap()
        };
        let before = outlines(&ui);
        let mut order = Vec::new();
        for _ in 0..30 {
            let element = focused(&mut ui);
            let name = element.accessible_name.clone().unwrap_or_default();
            if name == "이 묶음 버리기" && order.len() == 1 {
                let rings: Vec<_> = outlines(&ui)
                    .into_iter()
                    .filter(|outline| !before.contains(outline))
                    .collect();
                assert!(!rings.is_empty());
                for ([_, top, _, tall], _) in rings {
                    let [_, y, _, height] = found[0].rect;
                    assert!(top >= y && top + tall <= y + height, "ring: {top} {tall}");
                }
            }
            if name == "봤음으로 표시" || name == "이 묶음 버리기" {
                order.push((name, element.rect[1]));
            }
            if order.len() == 4 {
                break;
            }
        }
        let at = |nth: usize, button: [f32; 4]| (nth, button[1]);
        let expected = [
            at(0, marks[0]),
            at(1, bins[0]),
            at(0, marks[1]),
            at(1, bins[1]),
        ];
        for ((name, top), (nth, y)) in order.iter().zip(expected) {
            assert_eq!(
                (name.as_str(), *top),
                (["봤음으로 표시", "이 묶음 버리기"][nth], y)
            );
        }
        assert_eq!(order.len(), 4);

        // The buttons of a head act on the hunk below it.
        press_at(&mut ui, marks[1]);
        assert_eq!(
            heads(&ui)[1].accessible_name.as_deref(),
            Some("묶음 2/4 · 봤음, @@ -3,2 +3,2 @@")
        );
        press_at(&mut ui, bins[2]);
        match <[Command; 1]>::try_from(ui.sent()) {
            Ok([Command::Ask(Ask::Review(Review::Discard(discard)))]) => {
                assert_eq!(discard.hunk.map(|hunk| hunk.old), Some((12, 1)));
            }
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn cp12_gui_diff_has_colours_or_faces_that_are_not_ours() {
    for dark in [false, true] {
        let k = theme::build(&KitEnv::new(dark));
        let mut ui = Ui::with(WIDE, dark, Session::default());
        ui.click("button", "바뀐 내용");
        ui.changes(&four_hunks());
        let same = |a: Color, b: Color| {
            [a.r - b.r, a.g - b.g, a.b - b.b]
                .iter()
                .all(|part| part.abs() < 0.002)
        };
        let fill = |ui: &Ui, words: &str| ground(ui, &named(ui, "listitem", words).path);
        let page = fill(&ui, "그대로: one");
        for words in ["삭제: two", "추가: TWO"] {
            // The tint says it too.
            let ratio = contrast(fill(&ui, words), page);
            assert!(ratio > 1.05, "{words}, dark {dark}: {ratio}");
            // No bar of another colour at the side.
            let line = named(&ui, "listitem", words).rect;
            let elements = ui.window.elements();
            let cell = |left: f32, width: Option<f32>| {
                let mut cells = elements.iter().filter(|element| {
                    let [x, y, w, _] = element.rect;
                    (x, y) == (left, line[1]) && width.is_none_or(|width| w == width)
                });
                ground(&ui, &cells.next().unwrap().path)
            };
            let bar = cell(line[0], Some(3.0));
            let number = cell(line[0] + 3.0, None);
            assert!(
                same(bar, number),
                "{words}, dark {dark}: {bar:?} {number:?}"
            );
        }
        // The button for a comment is the accent of the window.
        let plus = named(&ui, "button", "이 줄에 의견 쓰기");
        assert!(
            same(ground(&ui, &plus.path), k.bg.accent_solid.rest),
            "{dark}"
        );
        // The words that rune writes itself are in the face of the window: Korean is wider in
        // that of the code.
        let elements = ui.window.elements();
        let note = elements
            .iter()
            .find(|element| element.text.as_deref() == Some("이진 파일이라 보이지 않습니다"));
        let [width, _] = note.unwrap().text_size.unwrap();
        // 13 Hangul letters and 3 spaces are 29 columns of the code.
        assert!(width < 0.9 * 29.0 * 0.528 * 12.0, "{width}");
        // A line that is selected has a grey of the window, which is warm, not a blue.
        let [x, y, _, height] = named(&ui, "listitem", "그대로: one").rect;
        press_at(&mut ui, [x + 3.0, y, 16.0, height]);
        let chosen = fill(&ui, "그대로: one");
        assert!(
            contrast(chosen, page) > 1.05 && chosen.b <= chosen.r,
            "dark {dark}: {chosen:?}"
        );
    }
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
    let mut looks = asked_for_the_diff().to_vec();
    looks.push(Command::Ask(Ask::Commands));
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
    // The closed panel needs no word of what can be got back.
    let closed = [Command::Ask(Ask::Changes), Command::Ask(Ask::Commands)];
    assert_eq!(ui.sent(), closed);
    ui.changes(&fixtures::large_diff(12, 3));
    // The number is in the words of the icon, which has only a dot.
    assert!(!ui.shows("9+"));
    ui.click("button", "바뀐 내용, 파일 12개");
    assert!(ui.shows("src/file0.rs"));
    ui.update(attached(2, "~/work/site", Session::default()));
    assert!(!ui.shows("src/file0.rs"));
}

/// A section reads as one block: air above its name, and little below it.
#[test]
fn cp12_gui_sections_of_a_panel_run_into_each_other() {
    // Each panel with the first and the last of its sections and how many there are, so that
    // none passes for want of a section.
    for (name, key, ask, sections) in [
        ("할 일", 'l', None, ("계획 모드", "에이전트의 할 일", 3)),
        (
            "작업",
            'j',
            Some(Ask::Commands),
            ("안에서 돌린 작업", "승인한 호스트 명령", 2),
        ),
        (
            "실행 환경",
            'g',
            Some(Ask::Environment),
            ("밖으로 나가는 것", "실행", 6),
        ),
        (
            "브랜치",
            'b',
            Some(Ask::Git),
            ("이 세션의 커밋", "따로 보관한 커밋", 3),
        ),
        (
            "지침과 기억",
            'i',
            Some(Ask::Instructions),
            ("에이전트가 받은 지침", "스킬", 3),
        ),
    ] {
        // High enough to build all of it.
        let mut ui = Ui::after((WIDE.0, 3000.0), fixtures::planning_session());
        ui.events([fixtures::jobs()]);
        let mods = Mods {
            shift: true,
            ..COMMAND
        };
        ui.chord(Key::Command(key), mods);
        if let Some(ask) = ask {
            ui.update(Update::Found(ask.clone(), found(&ask)));
        }
        let [left, _, width, _] = ui.region(name);
        let words: Vec<ElementInfo> = ui
            .window
            .elements()
            .into_iter()
            .filter(|element| !element.exiting && element.text.is_some())
            .filter(|element| element.rect[0] >= left && element.rect[0] < left + width)
            .collect();
        // Only the sections (level 2), not the panel's name (1) or a file inside a skill (3).
        let headings: Vec<&ElementInfo> = words
            .iter()
            .filter(|element| element.role == "heading" && element.level == Some(2))
            .collect();
        let text = |at: Option<&&ElementInfo>| at.and_then(|heading| heading.text.clone());
        let seen = (
            text(headings.first()),
            text(headings.last()),
            headings.len(),
        );
        let (first, last, count) = sections;
        assert_eq!(
            seen,
            (Some(first.into()), Some(last.into()), count),
            "{name}"
        );
        for (at, heading) in headings.into_iter().enumerate() {
            let [_, y, _, height] = heading.rect;
            let above = words.iter().map(|other| other.rect[1] + other.rect[3]);
            let above = above.filter(|end| *end <= y + 0.5).fold(0.0, f32::max);
            let below = words.iter().map(|other| other.rect[1]);
            let below = below.filter(|start| *start >= y + height - 0.5);
            let below = below.fold(f32::MAX, f32::min) - (y + height);
            let text = &heading.text;
            // Under the bar of the panel the first section has the space of the panel.
            assert!(
                at == 0 || y - above >= 23.0,
                "{text:?}: {} above",
                y - above
            );
            assert!((3.5..=10.5).contains(&below), "{text:?}: {below} below");
        }
    }
}

#[test]
fn cp15_gui_environment_is_not_there_or_out_of_date() {
    let found = |found| Update::Found(Ask::Environment, Found::Environment(found));
    let mut ui = Ui::new(WIDE);
    ui.open_panel("실행 환경");
    assert_eq!(ui.sent(), [Command::Ask(Ask::Environment)]);
    assert!(ui.shows("읽는 중"));
    ui.update(found(Err(Text::new("정책을 잃었습니다"))));
    assert!(ui.shows("정책을 잃었습니다") && !ui.shows("밖에서 확인한"));
    let known = fixtures::environment();
    ui.update(found(Ok(Box::new(known.clone()))));
    assert!(ui.shows("밖에서 확인한"));
    // Each place with what it is for: who may write there, and whose word opened it.
    let kinds = [
        (std::slice::from_ref(&known.workspace), "쓰기"),
        (&known.write, "쓰기"),
        (&known.read, "읽기"),
        (&known.domains, "정책"),
        (&known.approved, "이 세션"),
        (&known.repositories, "저장소"),
    ];
    let mut rows: Vec<(&str, &str)> = Vec::new();
    for (places, kind) in kinds {
        rows.extend(places.iter().map(|place| (place.as_str(), kind)));
    }
    rows.push(("localhost:5432", "포트"));
    rows.push(("샌드박스", known.sandbox.as_str()));
    let programs = known.programs.iter();
    rows.extend(programs.map(|(name, version)| (name.as_str(), version.as_str())));
    rows.push(("마지막 모델", known.models[0].as_str()));
    let texts = ui.texts();
    let mut rest = texts.iter();
    for (name, kind) in rows {
        assert!(rest.any(|text| text == name), "{name}: {texts:#?}");
        assert_eq!(rest.next().map(String::as_str), Some(kind), "{name}");
    }
    // What has left is there in the agent's words, apart from ours.
    for words in [
        "winnow 1.0 migration",
        "a small flat icon of a parser, two colors",
    ] {
        assert!(texts.iter().any(|text| text == words), "{words}");
    }
    assert!(ui.shows("검색한 모델이 바꾼 말: winnow 1.0 guide"));
    assert!(ui.shows("OpenAI에 보냄") && ui.shows("약 $0.04"));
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
    // The other notes wait below, for whoever asks for them.
    let note = "세션이 끝나면 다시 묻습니다.";
    let core = ui.window.core_mut();
    core.wheel(WIDE.0 - 100.0, WIDE.1 / 2.0, -2000.0);
    ui.settle();
    assert!(!ui.shows(note));
    ui.click("button", "자세히");
    assert!(ui.shows(note));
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
    assert!(ui.shows("만든 커밋이 없습니다") && ui.shows("승인한 push가 없습니다"));

    let mut known = fixtures::git();
    known.stuck = Some(Text::new("submodule link"));
    known.cut = Some(Text::new("커밋이 더 있습니다"));
    known.more_kept = 251;
    ui.update(git(Ok(Box::new(known.clone()))));
    // All the commands of the kept commits, each shown with a press on its own.
    let commands = known.kept.iter().flat_map(|kept| {
        ui.click(
            "button",
            &format!("가져오는 방법: {}", kept.wrote.subject.as_str()),
        );
        let commands = [kept.look(), kept.take()];
        for command in &commands {
            assert!(ui.shows(command), "{command}: {:#?}", ui.texts());
        }
        commands
    });
    let commands: Vec<String> = commands.collect();
    ui.click(
        "button",
        &format!("가져오는 방법: {}", known.kept[0].wrote.subject.as_str()),
    );
    let seen = ui.texts();
    let first = commands.iter().take(2).cloned();
    let lines = known.standing().into_iter().skip(1);
    for line in lines.chain(first).chain(known.rest()) {
        assert!(seen.contains(&line), "{line}: {seen:#?}");
    }
    // A row says all of it to who cannot see it, and shows the id and what tells it from others.
    let wrote = known.commits.iter().map(|commit| {
        let subject = commit.wrote.subject.as_str().to_owned();
        (commit.to_string(), &commit.id, subject)
    });
    let pushes = known.pushes.iter().map(|push| {
        assert!(
            seen.contains(&push.repository.as_str().to_owned()),
            "{seen:#?}"
        );
        (push.to_string(), &push.id, push.ended.to_string())
    });
    let kept = known.kept.iter().map(|kept| {
        let subject = kept.wrote.subject.as_str().to_owned();
        (kept.to_string(), &kept.id, subject)
    });
    for (row, id, words) in wrote.chain(pushes).chain(kept) {
        let whole = ui.rect_of("group", &row);
        let [x, y, w, h] = whole.unwrap_or_else(|| panic!("{row}: {:#?}", ui.names("group")));
        let inside = |element: &ElementInfo| {
            let [left, top, ..] = element.rect;
            (x..x + w).contains(&left) && (y..y + h).contains(&top)
        };
        let shown = ui.window.elements().into_iter().filter(inside);
        let shown = shown.filter_map(|element| element.text);
        let shown: Vec<String> = shown.map(|text| text.replace('\u{2060}', "")).collect();
        let id = id.as_str().get(..10).unwrap();
        for wanted in [id, words.as_str()] {
            assert!(shown.contains(&wanted.to_owned()), "{wanted}: {shown:?}");
        }
    }
    for words in [
        "main",
        "세션 안에만 있음",
        "따로 보관됨",
        "브랜치에 없음",
        "push됨",
    ] {
        assert!(seen.contains(&words.to_owned()), "{words}: {seen:#?}");
    }
    // The few words about who says what carry the whole sentence.
    use piecrust_core::Sourced;
    let notes = ui.names("note");
    for source in [Git::SOURCE, piecrust_client::git::Wrote::SOURCE] {
        assert!(notes.contains(&source.words().to_owned()), "{notes:?}");
    }
    // What taking it would replace stands before the command that takes it.
    let warning = known.kept[0].warning.as_ref().unwrap().as_str();
    let at = |words: &str| seen.iter().position(|line| line == words);
    assert!(at(warning).unwrap() < at(&known.kept[0].take()).unwrap());
    for part in ["submodule link", "커밋이 더 있습니다", "보관한 까닭"] {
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
        let mut ui = Ui::with((WIDE.0, 1400.0), dark, Session::default());
        let clipboard = clipboard::memory();
        ui.window.use_clipboard(&clipboard);
        ui.click("button", "브랜치");
        ui.update(git(Ok(Box::new(known.clone()))));
        ui.click("button", "가져오는 방법: 다른 방법을 시험한다");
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
    const USAGE: &str = "토큰, 컨텍스트 24%";
    let mut ui = Ui::new(USUAL);
    assert!(!ui.shows("Claude"));
    ui.events(fixtures::status());
    // Before the first message there is nothing to count.
    assert!(!ui.shows("컨텍스트"));
    ui.events(fixtures::short_session());
    ui.sent();
    ui.click("button", USAGE);
    assert!(ui.shows("안의 내용") && ui.shows("입력 1.2k, 출력 9.8k"));
    ui.press(Key::Escape);
    assert!(!ui.shows("입력 1.2k"));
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
    assert_eq!(ui.sent(), [Command::Abort(1)]);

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
    // From the pointer: what a key does to a panel is done at once anyway. Every place of every
    // sheet, from the first frame on. What fades instead may stay a moment.
    let slides = |reduced_motion| {
        let mut ui = Ui::after(USUAL, fixtures::long_session(12));
        ui.window.set_system_reduced_motion(reduced_motion);
        let cases = [
            ("open", "작업"),
            ("change", "할 일"),
            ("close", "할 일"),
            ("sidebar out", "세션"),
            ("sidebar in", "세션"),
        ];
        cases.map(|(what, name)| {
            let lefts = |ui: &Ui| {
                let sheets = sheets(ui).into_iter();
                sheets.map(|(left, _)| left).collect::<Vec<_>>()
            };
            let before = lefts(&ui);
            ui.press_panel(name);
            let mut places = Vec::new();
            for _ in 0..40 {
                ui.window.frame(FRAME);
                places.extend(lefts(&ui));
            }
            ui.settle();
            // Where it was, and where it is to be.
            let there = [before, lefts(&ui)].concat();
            (what, places.iter().any(|left| !there.contains(left)))
        })
    };
    for (what, slid) in slides(true) {
        assert!(!slid, "{what}");
    }
    // Otherwise this test shows nothing.
    for (what, slid) in slides(false) {
        assert!(slid || what == "change", "{what}");
    }
}

/// Pressed again on its way, a sheet goes back from where it is.
#[test]
fn cp12_gui_sheet_jumps_when_it_is_turned_around() {
    // Closed at first, then open: each is turned on the way there.
    for (name, open) in [("작업", false), ("세션", true)] {
        for open in [open, !open] {
            let mut ui = Ui::after(USUAL, fixtures::long_session(12));
            let at_first = open == (name == "세션");
            if !at_first {
                ui.click("button", name);
            }
            let case = format!("{name}, from open: {open}");
            let at = |ui: &Ui| sheets(ui).first().map(|(left, _)| *left);
            let (before, start) = (conversation(&ui), at(&ui));
            ui.press_panel(name);
            for _ in 0..4 {
                ui.window.frame(FRAME);
            }
            let turned = at(&ui).unwrap();
            ui.press_panel(name);
            ui.window.frame(FRAME);
            let page = conversation(&ui);
            assert_eq!(page, before, "{case}");
            let mut way = vec![turned];
            for frame in 0..40 {
                way.extend(at(&ui));
                assert_eq!(conversation(&ui), page, "{case}: frame {frame}");
                ui.window.frame(FRAME);
            }
            ui.settle();
            assert_eq!(at(&ui), start, "{case}: {way:?}");
            // One way only, and no step longer than the fastest one of a whole way. The frame of
            // the press still carries it on, by no more than a frame of the way there.
            assert!((way[1] - way[0]).abs() <= 40, "{case}: {way:?}");
            let steps: Vec<i32> = way[1..].windows(2).map(|two| two[1] - two[0]).collect();
            let back = if steps.iter().sum::<i32>() < 0 { -1 } else { 1 };
            assert!(
                steps.iter().all(|step| (0..=90).contains(&(step * back))),
                "{case}: {way:?}"
            );
            assert!(way.len() > 3, "{case}: {way:?}");
        }
    }
}

/// The edge of a panel and the size of the window are followed in the same frame.
#[test]
fn cp12_gui_conversation_lags_behind_the_grip_or_the_window() {
    let mut ui = Ui::after(WIDE, fixtures::long_session(12));
    ui.click("button", "작업");
    let seen = |ui: &Ui| (conversation(ui), sheets(ui));
    let same_frame = |ui: &mut Ui, case: &str| {
        ui.window.frame(FRAME);
        let at_once = seen(ui);
        ui.settle();
        assert_eq!(at_once, seen(ui), "{case}");
    };
    for (name, by) in [("작업 너비", -60.0), ("세션 너비", 60.0)] {
        let mut elements = ui.window.elements().into_iter();
        let grip = elements.find(|element| {
            element.role == "separator" && element.accessible_name.as_deref() == Some(name)
        });
        let [x, y, width, height] = grip.unwrap().rect;
        let (x, y) = (x + width / 2.0, y + height / 2.0);
        ui.window.pointer_move(x, y);
        ui.window.pointer_down(x, y);
        for step in [0.5, 1.0] {
            let before = seen(&ui);
            ui.window.pointer_move(x + by * step, y);
            same_frame(&mut ui, name);
            assert_ne!(before, seen(&ui), "{name}");
        }
        ui.window.pointer_up(x + by, y);
        ui.settle();
    }
    for size in [(1900.0, 1000.0), USUAL] {
        let before = seen(&ui);
        ui.window.set_viewport(size, 1.0);
        same_frame(&mut ui, &format!("{size:?}"));
        assert_ne!(before, seen(&ui), "{size:?}");
    }
}

/// A row that gets narrow by it has no less room above the input than before.
#[test]
fn cp12_gui_conversation_moves_up_when_a_panel_opens() {
    let mut ui = Ui::after(USUAL, fixtures::long_session(12));
    let up = |ui: &Ui| conversation(ui)[0].1;
    let [_, y, _, height] = up(&ui);
    for open in [true, false] {
        ui.open_panel("작업");
        let now = up(&ui);
        assert_eq!([now[1], now[3]], [y, height], "{open}: {now:?}");
    }
}

#[test]
fn cp12_gui_stream_shakes_while_a_panel_opens() {
    let mut events = fixtures::long_session(12);
    events.extend(fixtures::stream_without_breaks(1));
    let mut ui = Ui::after(USUAL, events);
    let grow = |ui: &mut Ui| {
        let text = "조각 ".repeat(4);
        let grown = Update::Event(Event::BlockGrew { block: 0, text });
        ui.updates.try_send(Some(grown)).unwrap();
        ui.frame(PresentedOutcome::Presented(None));
    };
    // The old rows against each other, and the end of the new one against the end of the view.
    let seen = |ui: &Ui| {
        let old = conversation(ui);
        let (log, last) = (old[0].1, old.last().unwrap().1[1]);
        let rows: Vec<_> = old[2..]
            .iter()
            .map(|(name, [x, y, width, height])| (name.clone(), [*x, *y - last, *width, *height]))
            .collect();
        let elements = ui.window.elements().into_iter();
        let mut new = elements.filter_map(|element| {
            let text = element.text.filter(|text| text.starts_with('조'))?;
            Some((text.len(), element.rect))
        });
        let (_, [_, y, _, height]) = new.next().unwrap();
        (rows, log, (log[1] + log[3]) - (y + height).round() as i32)
    };
    for press in ["open", "close"] {
        ui.window.click_by_role("button", "작업");
        grow(&mut ui);
        let first = seen(&ui);
        for frame in 0..40 {
            grow(&mut ui);
            let now = seen(&ui);
            // Rows that leave at the top are no longer built.
            let still = now.0.iter().rev().zip(first.0.iter().rev());
            // Within the point that rounding can give.
            let still = still.take(3).all(|((name, rect), (was, at))| {
                name == was && rect.iter().zip(at).all(|(now, was)| (now - was).abs() <= 1)
            });
            assert!(
                still && now.1 == first.1,
                "{press}: {frame}: {now:?} {first:?}"
            );
            // The line of its buttons is kept free while it grows.
            assert!((0..=72).contains(&now.2), "{press}: {frame}: {now:?}");
        }
    }
}

#[test]
fn cp12_gui_narrow_window_moves_what_covers_it() {
    let mut ui = Ui::after(SMALL, fixtures::long_session(12));
    // What is in sight. What is scrolled out of it is built as it is needed.
    let places = |ui: &Ui| {
        let elements = ui.window.elements().into_iter();
        let shown = elements.filter(|element| {
            let [_, y, _, height] = element.rect;
            !element.exiting && y + height > 0.0 && y < SMALL.1
        });
        shown
            .map(|element| (element.path, element.rect.map(|edge| edge.round() as i32)))
            .collect::<Vec<_>>()
    };
    let shift = Mods {
        shift: true,
        ..COMMAND
    };
    for case in ["세션", "Esc", "⇧⌘J", "Esc"] {
        let before = places(&ui);
        match case {
            "세션" => ui.window.click_by_role("button", case),
            "Esc" => ui.window.key(KeyEvent {
                key: Key::Escape,
                mods: Mods::NONE,
            }),
            _ => ui.window.key(KeyEvent {
                key: Key::Command('j'),
                mods: shift,
            }),
        }
        ui.window.frame(FRAME);
        let at_once = places(&ui);
        assert!(sheets(&ui).is_empty(), "{case}");
        ui.settle();
        assert_ne!(before, places(&ui), "{case}");
        for (path, rect) in places(&ui) {
            let was = at_once.iter().find(|(was, _)| *was == path);
            assert_eq!(was.map(|(_, rect)| *rect), Some(rect), "{case}: {path}");
        }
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
    // The last one is the second tab of its panel.
    for (letter, name) in [('d', "바뀐 내용"), ('b', "브랜치"), ('m', "지침과 기억")] {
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

    // A panel that closes and the sidebar, with the conversation beside them.
    let mut ui = Ui::after(USUAL, fixtures::long_session(12));
    let cases = [('j', shift), ('j', shift), ('b', COMMAND), ('b', COMMAND)];
    for (nth, (letter, mods)) in cases.into_iter().enumerate() {
        let seen = |ui: &Ui| (conversation(ui), above(ui), sheets(ui));
        let before = seen(&ui);
        ui.window.key(KeyEvent {
            key: Key::Command(letter),
            mods,
        });
        ui.window.frame(FRAME);
        let at_once = seen(&ui);
        ui.settle();
        assert_eq!(at_once, seen(&ui), "{nth}");
        assert_ne!(before, seen(&ui), "{nth}");
    }
}

#[test]
fn cp12_gui_window_of_some_size_hides_the_way_back() {
    for width in [480.0, 640.0, 799.0, 800.0, 1159.0, 1160.0, 3840.0] {
        let mut ui = Ui::after((width, 520.0), fixtures::short_session());
        ui.open_all();
        assert!(ui.shows("src/file0.rs"), "{width}");
        let covered = inputs(&ui).is_empty();
        assert_eq!(covered, width < 1160.0, "{width}");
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
        "파서를 고쳐 줘, 열려 있음, 5분 전",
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
            step(&mut session, event);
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
        for color in [k.fg.subtle, k.fg.link] {
            assert!(contrast(color, open) >= 4.5, "dark {dark}");
        }
        // Any words may come to lie on any of these.
        let grounds = [
            k.bg.basement,
            k.bg.default,
            k.bg.floating,
            k.bg.neutral_weak,
        ];
        for (nth, ground) in grounds.into_iter().enumerate() {
            let [rest, hover, pressed] = [ground.rest, ground.hover, ground.pressed];
            for ink in [k.fg.neutral, k.fg.muted, k.fg.subtle] {
                for ground in [rest, hover, pressed] {
                    assert!(contrast(ink, ground) >= 4.5, "dark {dark}, ground {nth}");
                }
            }
            for ink in [k.fg.critical, k.fg.warning, k.fg.positive, k.fg.link] {
                for ground in [rest, hover] {
                    assert!(contrast(ink, ground) >= 4.5, "dark {dark}, ground {nth}");
                }
            }
        }
        // A button with a ground of its own, under the pointer and pressed too.
        for (ink, ground) in [
            (k.fg.on_accent, k.bg.accent_solid),
            (Color::WHITE, k.bg.critical_solid),
        ] {
            for ground in [ground.rest, ground.hover, ground.pressed] {
                assert!(contrast(ink, ground) >= 4.5, "dark {dark}");
            }
        }
        // Where a control with an outline may lie.
        for ground in [k.bg.basement, k.bg.default, k.bg.floating] {
            assert!(
                contrast(k.stroke.contrast, ground.rest) >= 3.0,
                "dark {dark}"
            );
        }
        // The menu takes the names from what is under it.
        ui.click("button", "더 보기");
        assert!(ui.texts().len() > 40);
        assert_eq!(faint(&ui), [""; 0], "dark {dark}");
        // The only text box here is the composer's, which has a test of its own.
        assert_eq!(edged_fields(&ui, 3.0), 0);
    }
}

/// How many text fields there are. Each has an edge of this contrast on both sides of it, except
/// two with a test of their own: the composer and the search of the sessions.
fn edged_fields(ui: &Ui, least: f32) -> usize {
    let elements = ui.window.elements();
    let boxes: Vec<&ElementInfo> = elements
        .iter()
        .filter(|element| element.role == "textbox")
        .collect();
    let within = |inner: &ElementInfo, outer: &ElementInfo| {
        inner.path.starts_with(&format!("{}/", outer.path))
    };
    let mut fields = 0;
    // A field is the box around its editor, and draws the edge.
    for field in boxes
        .iter()
        .filter(|field| !boxes.iter().any(|outer| within(field, outer)))
    {
        let excepted = boxes.iter().any(|inner| {
            let name = inner.accessible_name.as_deref();
            (inner.path == field.path || within(inner, field))
                && matches!(name, Some("메시지" | "모든 세션에서 찾기"))
        });
        if excepted {
            continue;
        }
        // The field of a find bar has its box in the bar.
        let bar = elements
            .iter()
            .find(|bar| bar.role == "search" && within(field, bar));
        let field = bar.unwrap_or(field);
        let Some(edge) = field.border_color else {
            panic!("no edge: {field:#?}");
        };
        let (around, _) = field.path.rsplit_once('/').unwrap();
        for side in [ground(ui, &field.path), ground(ui, around)] {
            let ratio = contrast(over(edge, side), side);
            assert!(ratio >= least, "{}: {ratio}", field.path);
        }
        fields += 1;
    }
    fields
}

/// What is wide gets smaller by a distance, not by a share of itself, and a row keeps its ground.
#[test]
fn cp12_gui_press_moves_the_ground_of_a_row_or_too_far() {
    // How far an end of it moves, in points.
    for (width, height) in [
        (0.0, theme::BUTTON),
        (0.0, theme::QUIET),
        (256.0, theme::SIDE_ROW),
        (theme::FILES, theme::SIDE_ROW),
        (theme::MEASURE, theme::TOOL_ROW),
        (theme::MEASURE, theme::SIDE_ROW),
    ] {
        let end = width.max(height) * (1.0 - theme::pressed_scale(width, height)) / 2.0;
        // A button, whose edge is what is seen to move, moves about a point.
        let most = if width == 0.0 { 1.5 } else { 4.01 };
        assert!((0.5..=most).contains(&end), "{width} x {height}: {end}");
    }

    for reduced in [false, true] {
        let mut ui = Ui::after(WIDE, fixtures::short_session());
        ui.window.set_system_reduced_motion(reduced);
        ui.settle();
        for name in ["새 세션", "작업 3단계, 실패 1"] {
            let row = |ui: &Ui| {
                let found = ui.window.find_all_by_role("button", name);
                found.into_iter().next().unwrap()
            };
            let inside = |ui: &Ui| {
                let under = format!("{}/", row(ui).path);
                let mut elements = ui.window.elements();
                elements.retain(|element| element.path.starts_with(&under));
                elements
            };
            let rest = row(&ui);
            let [x, y, width, height] = rest.rect;
            ui.window.pointer_move(x + width / 2.0, y + height / 2.0);
            ui.window.pointer_down(x + width / 2.0, y + height / 2.0);
            ui.seconds(1);
            let held = row(&ui);
            assert!(held.press > 0.0, "{name} is not pressed");
            assert_eq!((held.rect, held.scale), (rest.rect, rest.scale), "{name}");
            assert_ne!(held.effective_fill, rest.effective_fill, "{name}");
            let smaller = inside(&ui).iter().any(|element| element.scale < 1.0);
            assert_eq!(smaller, !reduced, "{name}, reduced motion {reduced}");
            // Off it, so that nothing happens.
            ui.window.pointer_move(0.0, 0.0);
            ui.window.pointer_up(0.0, 0.0);
            ui.settle();
        }
    }
}

/// Everything below, from the window up. Its tints are translucent.
pub(super) fn ground(ui: &Ui, path: &str) -> Color {
    let elements = ui.window.elements();
    let Some(pos) = elements.iter().position(|other| other.path == path) else {
        panic!("no element at {path}");
    };
    let target = &elements[pos];
    let (cx, cy) = (
        target.rect[0] + target.rect[2] / 2.0,
        target.rect[1] + target.rect[3] / 2.0,
    );
    let covers = |other: &ElementInfo| {
        let [x, y, w, h] = other.visible;
        w > 0.0 && h > 0.0 && cx >= x && cx <= x + w && cy >= y && cy <= y + h
    };
    let mut below = Vec::new();
    for other in &elements[..=pos] {
        if path == other.path || path.starts_with(&format!("{}/", other.path)) {
            below.push((other.path.len(), other.fill));
            continue;
        }
        // A sibling painted before it (such as a segmented indicator) can sit underneath it too.
        let parent = other.path.rsplit_once('/').map(|(parent, _)| parent);
        let sibling = parent.is_some_and(|parent| path.starts_with(&format!("{parent}/")));
        if sibling && !other.exiting && other.opacity > 0.0 && covers(other) {
            let mut fill = other.fill;
            fill.a *= other.opacity;
            let depth = parent.map_or(0, str::len) + 1;
            below.push((depth, fill));
        }
    }
    below.sort_by_key(|(depth, _)| *depth);
    below
        .into_iter()
        .map(|(_, fill)| fill)
        .reduce(|below, top| over(top, below))
        .unwrap()
}

/// The words that are hard to read on what is under them.
pub(super) fn faint(ui: &Ui) -> Vec<String> {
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
pub(super) fn inputs(ui: &Ui) -> Vec<String> {
    let names = ui.names("textbox");
    names.into_iter().filter(|name| name == "메시지").collect()
}

pub(super) fn contrast(a: Color, b: Color) -> f32 {
    let luminance = |color: Color| 0.2126 * color.r + 0.7152 * color.g + 0.0722 * color.b;
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// A window, or what was read of it once: reading it costs more than a frame does, so what looks
/// at many things of one frame reads it once.
pub(super) trait Read {
    fn read(&self) -> Cow<'_, [ElementInfo]>;
}

impl Read for Ui {
    fn read(&self) -> Cow<'_, [ElementInfo]> {
        Cow::Owned(self.window.elements())
    }
}

impl Read for Vec<ElementInfo> {
    fn read(&self) -> Cow<'_, [ElementInfo]> {
        Cow::Borrowed(self)
    }
}

/// What is seen of the conversation and of the composer: each text and where it is.
pub(super) fn conversation(ui: &impl Read) -> Vec<(String, [i32; 4])> {
    let elements = ui.read();
    let by_key = |key: &str| {
        let found = elements
            .iter()
            .find(|element| element.key.as_deref() == Some(key));
        found.unwrap()
    };
    let log = by_key("transcript");
    let seen = |element: &&ElementInfo| {
        let [_, y, _, height] = element.rect;
        let inside = element.path.starts_with(&log.path);
        inside && y + height > log.rect[1] && y < log.rect[1] + log.rect[3]
    };
    let texts = elements.iter().filter(seen);
    let texts = texts.filter_map(|element| Some((element.text.as_ref()?, element.rect)));
    // The messages, by their first letters: the number of each is among them.
    let texts = texts.filter(|(text, _)| text.starts_with(['답', '질']));
    let texts = texts.map(|(text, rect)| (text.chars().take(12).collect::<String>(), rect));
    let around = [("", log.rect), ("", by_key("input").rect)];
    let around = around.map(|(name, rect)| (name.to_owned(), rect));
    let all = around.into_iter().chain(texts);
    all.map(|(name, rect)| (name, rect.map(|edge| edge.round() as i32)))
        .collect()
}

/// What is in the bar above the conversation, where each thing is and how strong.
fn above(ui: &impl Read) -> Vec<(String, [i32; 4], i32)> {
    let elements = ui.read();
    let by_key = |key: &str| {
        let found = elements
            .iter()
            .find(|element| element.key.as_deref() == Some(key));
        found.unwrap()
    };
    let (page, log) = (by_key("conversation"), by_key("transcript"));
    let in_bar = elements.iter().filter(|element| {
        element.path.starts_with(&page.path)
            && !element.path.starts_with(&log.path)
            && element.rect[1] + element.rect[3] <= log.rect[1]
    });
    let named = in_bar.filter_map(|element| {
        let name = element.text.clone();
        Some((name.or_else(|| element.accessible_name.clone())?, element))
    });
    named
        .map(|(name, element)| {
            let rect = element.rect.map(|edge| edge.round() as i32);
            (name, rect, (element.opacity * 100.0).round() as i32)
        })
        .collect()
}

/// What is below the top of the input, where each thing is, how strong, and whether it is on its
/// way out.
fn below(ui: &impl Read) -> Vec<(String, [i32; 4], i32, bool)> {
    let elements = ui.read();
    // The field of the search has the same key and comes first.
    let by_key = |key: &str| {
        let found = elements
            .iter()
            .rfind(|element| element.key.as_deref() == Some(key));
        found.unwrap()
    };
    let (page, top) = (by_key("conversation"), by_key("input").rect[1]);
    let under = elements
        .iter()
        .filter(|element| element.path.starts_with(&page.path) && element.rect[1] >= top)
        // Of the conversation there are more rows than are seen.
        .filter(|element| !element.path.contains("/transcript/"));
    under
        .filter_map(|element| {
            let name = element.text.clone();
            let name = name.or_else(|| element.accessible_name.clone())?;
            let rect = element.rect.map(|edge| edge.round() as i32);
            let opacity = (element.opacity * 100.0).round() as i32;
            Some((name, rect, opacity, element.exiting))
        })
        .collect()
}

/// The left edges of the sheets of both sides, also of one that is leaving, and how opaque each
/// is in hundredths.
pub(super) fn sheets(ui: &impl Read) -> Vec<(i32, i32)> {
    let elements = ui.read();
    let elements = elements.iter();
    let sheets = elements.filter(|element| element.key.as_deref() == Some("sheet"));
    sheets
        .map(|sheet| {
            let opacity = (sheet.opacity * 100.0).round() as i32;
            (sheet.rect[0].round() as i32, opacity)
        })
        .collect()
}

/// A ring is for the keyboard. The input shows where writing goes and has none.
fn ringed(ui: &impl Read) -> Vec<String> {
    let elements = ui.read();
    let elements = elements.iter();
    let ringed = elements.filter(|element| element.focus_visible && element.role != "textbox");
    ringed
        .map(|element| {
            element
                .accessible_name
                .as_ref()
                .unwrap_or(&element.path)
                .clone()
        })
        .collect()
}

// One test for each way of reading and each kind of window, so that each ends in its time on a
// busy machine. In the narrow ones a panel leaves the row below the input no room for all of its
// buttons, and in them one panel takes the place of another with the row narrow before and after.
const NARROW: &[(f32, f32)] = &[(1000.0, 760.0), USUAL];
const WIDER: &[(f32, f32)] = &[WIDE];

#[test]
fn cp12_gui_conversation_moves_while_a_panel_opens() {
    panel_opens("at the end", NARROW);
}

#[test]
fn cp12_gui_conversation_moves_while_a_panel_opens_in_a_wide_window() {
    panel_opens("at the end", WIDER);
}

#[test]
fn cp12_gui_place_scrolled_to_is_lost_while_a_panel_opens() {
    panel_opens("scrolled up", NARROW);
}

#[test]
fn cp12_gui_place_scrolled_to_is_lost_while_a_panel_opens_in_a_wide_window() {
    panel_opens("scrolled up", WIDER);
}

#[test]
fn cp12_gui_place_found_is_lost_while_a_panel_opens() {
    panel_opens("searching", NARROW);
}

#[test]
fn cp12_gui_place_found_is_lost_while_a_panel_opens_in_a_wide_window() {
    panel_opens("searching", WIDER);
}

/// Only the sheet of a panel moves. The conversation is laid out once, in the frame of the press.
fn panel_opens(reading: &str, sizes: &[(f32, f32)]) {
    let mut wrong = Vec::new();
    for &size in sizes {
        let scrolled = reading != "at the end";
        let mut ui = Ui::after(size, fixtures::long_session(12));
        ui.events(fixtures::status());
        if reading == "scrolled up" {
            ui.press(Key::PageUp);
        }
        if reading == "searching" {
            ui.chord(Key::Command('f'), COMMAND);
            ui.write("질문");
            for _ in 0..3 {
                ui.press(Key::Enter);
            }
            let in_sight = conversation(&ui);
            assert!(!in_sight.iter().any(|(words, _)| words.starts_with("답 11")));
        }
        let cases = [
            ("open", "작업"),
            ("change", "할 일"),
            ("close", "할 일"),
            ("sidebar out", "세션"),
            ("sidebar in", "세션"),
        ];
        for (what, name) in cases {
            let case = format!("{what}, {reading}, {}", size.0);
            let before = conversation(&ui);
            ui.press_panel(name);
            // Below the input nothing waits for a second frame.
            let under = below(&ui);
            ui.window.frame(FRAME);
            let seen = ui.window.elements();
            let first = conversation(&seen);
            let bar = above(&seen);
            // The placeholder is not among the elements: rune does not tell it.
            for part in ["추론", "샌드박스 안"] {
                let there = under.iter().any(|(name, ..)| name.contains(part));
                // A narrow row has the effort in the menu of the model.
                assert!(there || part == "추론", "{case}: no {part} in {under:?}");
            }
            if !ringed(&seen).is_empty() {
                wrong.push(format!("{case}: ring on {:?}", ringed(&seen)));
            }
            let mut way = vec![sheets(&seen)];
            for frame in 0..40 {
                ui.window.frame(FRAME);
                let seen = ui.window.elements();
                way.push(sheets(&seen));
                if conversation(&seen) != first {
                    wrong.push(format!("{case}: moves in frame {}", frame + 2));
                    break;
                }
                if above(&seen) != bar {
                    let now = above(&seen);
                    wrong.push(format!(
                        "{case}: the bar changes in frame {}: {bar:?} then {now:?}",
                        frame + 2
                    ));
                    break;
                }
                if below(&seen) != under {
                    let now = below(&seen);
                    wrong.push(format!(
                        "{case}: below the input changes in frame {}: {under:?} then {now:?}",
                        frame + 2
                    ));
                    break;
                }
            }
            ui.settle();
            way.push(sheets(&ui));
            way.dedup();
            if way.iter().flatten().any(|(_, opacity)| *opacity != 100) {
                wrong.push(format!("{case}: the sheet lets through, {way:?}"));
            }
            // The sheet is on its way, or this test shows nothing. A change moves no sheet.
            if what != "change" && way.len() < 3 {
                wrong.push(format!("{case}: no sheet moves, {way:?}"));
            }
            // Scrolled up, what is at the top of the view keeps its place there, and at the
            // end it stays at the end.
            // Also where the column gets another width and its words wrap anew. The first two
            // of what is seen are the list and the input, and the third its first row.
            let kept = if scrolled {
                let (words, rect) = &before[2];
                let (now, is) = &first[2];
                now == words && (is[1] - rect[1]).abs() <= 1
            } else {
                let end = |seen: &[(String, [i32; 4])]| {
                    let [_, y, _, height] = seen.last().unwrap().1;
                    seen[0].1[1] + seen[0].1[3] - (y + height)
                };
                (end(&before) - end(&first)).abs() <= 1
            };
            if !kept {
                let top = |seen: &[(String, [i32; 4])]| {
                    seen.iter().skip(2).take(3).cloned().collect::<Vec<_>>()
                };
                wrong.push(format!(
                    "{case}: not where it was: {:?} then {:?}",
                    top(&before),
                    top(&first)
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn cp12_gui_mcp_panel_leaves_out_a_server_or_what_became_of_it() {
    let mut ui = Ui::new(USUAL);
    ui.open_panel("MCP 서버");
    assert_eq!(ui.sent(), [Command::Ask(Ask::Mcp)]);
    assert!(ui.shows("읽는 중"));
    let mcp = |mcp: Mcp| Update::Found(Ask::Mcp, Found::Mcp(Ok(Box::new(mcp))));
    let known = fixtures::mcp();
    ui.update(mcp(Mcp {
        servers: Vec::new(),
        not_read: Vec::new(),
        ..known.clone()
    }));
    assert!(ui.shows("MCP 서버가 없습니다") && !ui.shows(".cursor/mcp.json"));
    ui.events(fixtures::status());
    ui.update(mcp(known.clone()));
    let mut session = Session::default();
    for event in fixtures::status() {
        step(&mut session, event);
    }
    for server in mcp_servers(&known, session.status()) {
        assert!(ui.shows(&server.name) && ui.shows(&server.state));
        if !server.tools.is_empty() {
            ui.click("button", &format!("{}의 도구", server.name));
        }
        assert!(ui.shows(&server.how), "{}: {:#?}", server.how, ui.texts());
        for tool in &server.tools {
            assert!(ui.shows(&tool.name), "{}: {:#?}", tool.name, ui.texts());
        }
    }
    assert!(ui.shows(".cursor/mcp.json") && ui.shows("EPERM"));
    // What is said of the names is prose, and its sign has the color of a warning.
    let elements = ui.window.elements();
    let said = elements.iter().find(|element| {
        let text = element.text.as_deref();
        text == Some("설정의 allow에 적은 도구가 서버에 없습니다: get_isue")
    });
    let said = said.unwrap_or_else(|| panic!("{:#?}", ui.texts()));
    let k = theme::build(&KitEnv::new(false));
    assert_eq!(said.text_color, Some(k.fg.neutral), "{said:#?}");
    let beside = |element: &&ElementInfo| {
        let [x, y, ..] = element.rect;
        element.role == "icon" && x < said.rect[0] && (y - said.rect[1]).abs() < 8.0
    };
    let sign = elements.iter().rfind(beside);
    assert_eq!(sign.and_then(|sign| sign.text_color), Some(k.fg.warning));
    let size = said.text_style.as_ref().map(|style| style.size);
    assert_eq!(size, Some(theme::NOTE.size), "{said:#?}");
}

/// What is seen of a card's words outside of it.
fn fallen(ui: &Ui, case: &str) {
    let elements = ui.window.elements();
    let card = elements
        .iter()
        .position(|element| !element.exiting && matches!(element.role, "dialog" | "alertdialog"));
    let card = card.unwrap_or_else(|| panic!("{case}: no card"));
    let [x, y, width, height] = elements[card].rect;
    assert!(
        y >= 0.0 && y + height <= ui.size.1 + 0.5,
        "{case}: {y} {height}"
    );
    let inside = |mut at: usize| {
        while let Some(parent) = elements[at].parent {
            if parent == card {
                return true;
            }
            at = parent;
        }
        false
    };
    let words = elements
        .iter()
        .enumerate()
        .filter(|(at, element)| element.text.is_some() && !element.exiting && inside(*at));
    let mut seen = 0;
    for (_, element) in words {
        let [left, top, wide, tall] = element.visible;
        if wide <= 0.0 || tall <= 0.0 {
            continue;
        }
        seen += 1;
        assert!(
            left >= x - 0.5
                && top >= y - 0.5
                && left + wide <= x + width + 0.5
                && top + tall <= y + height + 0.5,
            "{case}: {:?} at {:?}, card {:?}",
            element.text,
            element.visible,
            elements[card].rect
        );
    }
    assert!(seen > 0, "{case}: nothing is read");
}

#[test]
fn cp12_gui_words_of_a_card_are_outside_of_it() {
    let link = format!("https://example.com/{}", "a".repeat(3000));
    for size in [SMALL, USUAL] {
        let case = |name: &str| format!("{name} at {}", size.0);
        let mut ui = Ui::after(size, fixtures::images_and_links(&link));
        for name in ["도움말과 단축키", "설정"] {
            ui.choose(name);
            fallen(&ui, &case(name));
            ui.press(Key::Escape);
        }
        ui.choose("진단");
        fallen(&ui, &case("waits"));
        ui.update(Update::Diagnosis(checks()));
        fallen(&ui, &case("diagnosis"));
        ui.press(Key::Escape);
        ui.choose("세션 끝내기…");
        fallen(&ui, &case("end"));
        ui.press(Key::Escape);
        // In a window of its own, as the long addresses would push the link out of sight.
        let answer = Block::Answer(format!("[링크]({link})"));
        let mut linked = Ui::after(size, fixtures::message(&[answer]));
        linked.click("link", "링\u{2060}크");
        fallen(&linked, &case("link"));
        let (question, _) = fixtures::questions()[0].clone();
        ui.update(Update::Approval(Decision::Asked(question)));
        fallen(&ui, &case("approval"));
        ui.update(Update::Approval(Decision::Over));
        ui.update(Update::Sessions(sessions()));
        if size == SMALL {
            ui.chord(Key::Command('b'), COMMAND);
        }
        ui.click("button", "파서를 고쳐 줘 메뉴");
        ui.click("menuitem", "이름 바꾸기…");
        fallen(&ui, &case("name"));
        ui.press(Key::Escape);
        ui.update(Update::OtherBuild);
        fallen(&ui, &case("restart"));
    }
}

/// The lines that are drawn around something: where, and in which colour.
pub(super) fn outlines(ui: &Ui) -> Vec<([f32; 4], [f32; 4])> {
    let instances = ui.window.instances.iter();
    let lines = instances.filter(|i| i.fill == [0.0; 4] && i.border[3] > 0.0);
    lines.map(|i| (i.rect, i.border)).collect()
}

/// An instance holds its colour as the screen takes it.
fn shade([r, g, b, a]: [f32; 4]) -> Color {
    let linear = |c: f32| {
        // It is also multiplied by how opaque it is.
        let c = c / a;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    Color {
        r: linear(r),
        g: linear(g),
        b: linear(b),
        a,
    }
}

#[test]
fn cp12_gui_composer_looks_focused_while_another_field_or_a_button_is() {
    let mut ui = Ui::new(WIDE);
    ui.update(Update::Sessions(sessions()));
    // The edge that says that the keyboard is in the composer: a line around its frame.
    let edged = |ui: &Ui| {
        let editor = named(ui, "textbox", "메시지").path;
        let path = editor.strip_suffix("/scroll/input").unwrap().to_owned();
        let mut elements = ui.window.elements().into_iter();
        let [x, y, width, height] = elements.find(|element| element.path == path).unwrap().rect;
        let around = [x, y, width, height];
        outlines(ui).iter().any(|(rect, _)| {
            let apart = rect.iter().zip(around).map(|(a, b)| (a - b).abs());
            apart.fold(0.0, f32::max) < 3.0
        })
    };
    // Tabs until the keyboard is on this.
    let reach = |ui: &mut Ui, role: &str, name: &str| {
        for _ in 0..40 {
            ui.press(Key::Tab);
            let on_it = |element: &ElementInfo| {
                let named = element.accessible_name.as_ref().or(element.label.as_ref());
                element.focus_visible && element.role == role && named.is_some_and(|n| n == name)
            };
            if ui.window.elements().iter().any(on_it) {
                return;
            }
        }
        panic!("no way to {name}");
    };
    ui.write("말");
    reach(&mut ui, "textbox", "메시지");
    assert!(edged(&ui), "the composer has the keyboard");
    reach(&mut ui, "button", "보내기");
    assert!(!edged(&ui), "a button in it has the keyboard");

    ui.click("button", "파서를 고쳐 줘 메뉴");
    ui.click("menuitem", "이름 바꾸기…");
    reach(&mut ui, "textbox", "세션 이름");
    assert!(!edged(&ui), "the name of a session has the keyboard");
    ui.press(Key::Escape);

    let mods = Mods {
        shift: true,
        ..COMMAND
    };
    ui.chord(Key::Command('f'), mods);
    reach(&mut ui, "textbox", "파일 이름 찾기");
    assert!(!edged(&ui), "the search of the files has the keyboard");
}

/// The composer has no dark outline at rest. Its surface, its words and its buttons set it off,
/// and the outline comes with the keyboard or with increased contrast.
#[test]
fn cp12_gui_composer_cannot_be_told_from_its_ground_or_has_no_edge_when_needed() {
    let composer = |ui: &Ui| {
        let found = ui.window.find_all_by_role("textbox", "메시지");
        found.into_iter().next().unwrap()
    };
    // The frame around the editor, which draws the ground and the edge.
    let frame = |ui: &Ui| {
        let path = composer(ui).path;
        let path = path.strip_suffix("/scroll/input").unwrap().to_owned();
        let mut elements = ui.window.elements().into_iter();
        elements.find(|element| element.path == path).unwrap()
    };
    for dark in [false, true] {
        let k = theme::build(&KitEnv::new(dark));
        // The words, the placeholder and the caret have the inks that rune's input takes.
        let readable = |ui: &Ui, when: &str| {
            let ground = ground(ui, &composer(ui).path);
            for (ink, least) in [
                (k.c.text_base, 4.5),
                (k.field_placeholder_color(), 4.5),
                // The caret.
                (k.c.text_base, 3.0),
            ] {
                let ratio = contrast(ink, ground);
                assert!(ratio >= least, "{when}, dark {dark}: {ratio}");
            }
        };
        let mut ui = Ui::begin(WIDE, dark, Some(Open::Existing(id(9))));
        readable(&ui, "connecting");
        ui.update(attached(9, "~/work", Session::default()));
        readable(&ui, "empty");
        ui.lose_link();
        readable(&ui, "lost");

        // Its buttons: idle with words, and at work with and without them.
        let glyphs = |ui: &mut Ui, names: &[&str]| {
            for name in names {
                let button = ui.window.find_all_by_role("button", name);
                let button = button.into_iter().next().unwrap();
                let [x, y, width, height] = button.rect;
                for hovered in [false, true] {
                    if hovered {
                        ui.window.pointer_move(x + width / 2.0, y + height / 2.0);
                    } else {
                        ui.window.pointer_move(0.0, 0.0);
                    }
                    ui.settle();
                    let elements = ui.window.elements();
                    let under = format!("{}/", button.path);
                    let glyph = elements.iter().find(|element| {
                        element.path.starts_with(&under) && element.text_color.is_some()
                    });
                    let glyph = glyph.unwrap();
                    let ratio = contrast(glyph.text_color.unwrap(), ground(ui, &glyph.path));
                    assert!(
                        ratio >= 3.0,
                        "{name}, dark {dark}, hovered {hovered}: {ratio}"
                    );
                }
            }
            ui.window.pointer_move(0.0, 0.0);
            ui.settle();
        };
        let voice = FakeVoice::new("gui-composer", "말");
        let mut ui = Ui::with(WIDE, dark, Session::default());
        ui.window.state.listens(Some(voice.dictation()));
        ui.write("글");
        glyphs(&mut ui, &["받아쓰기", "파일 첨부", "보내기"]);
        assert_eq!(composer(&ui).text_color, Some(k.c.text_base));
        ui.events(fixtures::prompt("고쳐 줘"));
        glyphs(&mut ui, &["지금 방향 바꾸기", "이 작업 뒤에 이어서 보내기"]);
        let mut ui = Ui::with(WIDE, dark, Session::default());
        ui.events(fixtures::prompt("고쳐 줘"));
        glyphs(&mut ui, &["작업 중단"]);

        // What the keyboard came to has an edge that is seen against both sides of it.
        let mut ui = Ui::with(WIDE, dark, Session::default());
        let before = outlines(&ui);
        ui.press(Key::Tab);
        ui.chord(
            Key::Tab,
            Mods {
                shift: true,
                ..Mods::default()
            },
        );
        ui.settle();
        assert!(composer(&ui).focus_visible);
        let new: Vec<_> = outlines(&ui)
            .into_iter()
            .filter(|outline| !before.contains(outline))
            .collect();
        assert!(!new.is_empty(), "no edge for the keyboard, dark {dark}");
        let frame_path = frame(&ui).path;
        let (around, _) = frame_path.rsplit_once('/').unwrap();
        for (_, edge) in new {
            let edge = shade(edge);
            for side in [ground(&ui, &frame_path), ground(&ui, around)] {
                let ratio = contrast(over(edge, side), side);
                assert!(ratio >= 3.0, "keyboard, dark {dark}: {ratio}");
            }
        }

        // With increased contrast the edge is there at rest.
        let mut ui = Ui::with(WIDE, dark, Session::default());
        ui.window.set_system_increased_contrast(true);
        ui.settle();
        let frame = frame(&ui);
        let (around, _) = frame.path.rsplit_once('/').unwrap();
        for side in [ground(&ui, &frame.path), ground(&ui, around)] {
            let ratio = contrast(over(frame.border_color.unwrap(), side), side);
            assert!(ratio >= 3.0, "increased contrast, dark {dark}: {ratio}");
        }
    }
}

#[test]
fn cp12_gui_field_has_no_edge_to_be_found_by() {
    let command_shift = Mods {
        shift: true,
        ..COMMAND
    };
    // A light edge at rest, and a dark one for who has asked the system for more contrast.
    let cases = [(false, 1.2), (true, 3.0)];
    let cases = cases.map(|case| [(false, case), (true, case)]);
    for (dark, (strong, least)) in cases.into_iter().flatten() {
        let new = |events: Vec<Event>| {
            let mut ui = Ui::with(WIDE, dark, Session::default());
            ui.window.set_system_increased_contrast(strong);
            ui.events(events);
            ui
        };
        // The search of the files.
        let mut ui = new(Vec::new());
        ui.chord(Key::Command('f'), command_shift);
        assert_eq!(edged_fields(&ui, least), 1, "files, dark {dark}");
        // The limit of the costs.
        let mut ui = new(vec![Event::Costs(fixtures::costs())]);
        ui.chord(Key::Command('e'), command_shift);
        assert_eq!(edged_fields(&ui, least), 1, "costs, dark {dark}");
        // The name of a session.
        let mut ui = new(fixtures::short_session());
        ui.update(Update::Sessions(sessions()));
        ui.click("button", "파서를 고쳐 줘 메뉴");
        ui.click("menuitem", "이름 바꾸기…");
        assert_eq!(edged_fields(&ui, least), 1, "name, dark {dark}");
        // A comment on a line of the diff.
        let mut ui = new(Vec::new());
        ui.click("button", "바뀐 내용");
        ui.changes(&fixtures::large_diff(1, 3));
        let mut marks = ui
            .window
            .elements()
            .into_iter()
            .filter(|element| element.label.as_deref() == Some("이 줄에 의견 쓰기"));
        let [x, y, width, height] = marks.next_back().unwrap().rect;
        let (x, y) = (x + width / 2.0, y + height / 2.0);
        ui.window.pointer_move(x, y);
        ui.window.pointer_down(x, y);
        ui.window.pointer_up(x, y);
        ui.settle();
        assert_eq!(edged_fields(&ui, least), 1, "comment, dark {dark}");
        // What is looked for in the conversation.
        let mut ui = new(fixtures::short_session());
        ui.chord(Key::Command('f'), COMMAND);
        assert_eq!(edged_fields(&ui, least), 1, "find, dark {dark}");
    }
}

/// The buttons with words that have a ground at rest and are not the one solid button or the red
/// one, by name. Rows, which are as wide as what they stand in, are no such buttons.
fn grey_buttons(ui: &Ui, k: &theme::Kit) -> Vec<String> {
    let elements = ui.window.elements();
    let solid = [k.bg.accent_solid.rest, k.bg.critical_solid.rest];
    let words = |button: &ElementInfo| {
        let under = format!("{}/", button.path);
        let mut inside = elements.iter();
        inside.any(|other| other.text.is_some() && other.path.starts_with(&under))
    };
    let buttons = elements
        .iter()
        .filter(|element| element.role == "button" && !element.exiting && element.rect[2] < 200.0);
    let buttons = buttons.filter(|button| words(button));
    let grey = buttons.filter(|button| {
        let around = button.path.rsplit_once('/').unwrap().0;
        let filled = contrast(over(button.fill, ground(ui, around)), ground(ui, around)) > 1.01;
        filled && !solid.contains(&button.fill)
    });
    grey.map(|button| button.accessible_name.clone().unwrap_or_default())
        .collect()
}

fn team() -> Vec<Part> {
    let parts = fixtures::team().into_iter();
    parts
        .map(|(title, text)| Part::new(&title, &text))
        .collect()
}

/// A part says where it comes from, or the bar says it of all that do not. Where a panel has no such
/// word in its bar, what stands above a part says it.
#[test]
fn cp10_gui_part_of_a_panel_loses_where_it_comes_from() {
    use Source::{Inside, Outside};
    let marks = |ui: &Ui| -> Vec<(Source, f32)> {
        let elements = ui.window.elements().into_iter();
        let notes = elements.filter(|element| element.role == "note" && !element.exiting);
        let marks = notes.filter_map(|note| {
            let name = note.accessible_name?;
            let source = [Inside, Outside]
                .into_iter()
                .find(|it| it.words() == name)?;
            let [_, y, _, height] = note.rect;
            Some((source, y + height / 2.0))
        });
        marks.collect()
    };
    let parts = |letter, events: Vec<Event>, ask: Option<Ask>, parts: &[(&str, Source)]| {
        let mut ui = Ui::with((WIDE.0, 3000.0), false, Session::default());
        ui.events(events);
        let mods = Mods {
            shift: true,
            ..COMMAND
        };
        ui.chord(Key::Command(letter), mods);
        if let Some(ask) = ask {
            ui.update(Update::Found(ask.clone(), found(&ask)));
        }
        let marks = marks(&ui);
        let bar = marks.iter().find(|(_, y)| *y < theme::BAR);
        for (part, source) in parts {
            let elements = ui.window.elements();
            let named = |element: &&ElementInfo| {
                let words = element
                    .text
                    .as_deref()
                    .or(element.accessible_name.as_deref());
                words == Some(*part) && element.rect[0] > WIDE.0 / 2.0 && element.rect[3] < 40.0
            };
            let heading = elements.iter().find(named);
            let [_, y, _, height] = heading.unwrap_or_else(|| panic!("no {part}")).rect;
            let own = marks.iter().find(|(_, at)| (y..=y + height).contains(at));
            let above = marks.iter().rfind(|(_, at)| *at < y);
            let said = own.or(bar).or(above).map(|(source, _)| *source);
            assert_eq!(said, Some(*source), "{letter} {part}: {marks:?}");
            // Once is enough.
            assert!(own.is_none() || bar.is_none() || own.map(|it| it.0) != bar.map(|it| it.0));
        }
    };
    let git = [
        ("main", Outside),
        ("이 세션의 커밋", Inside),
        ("이 세션의 push", Outside),
        ("따로 보관한 커밋", Inside),
    ];
    parts('b', fixtures::short_session(), Some(Ask::Git), &git);
    let jobs = [
        ("안에서 돌린 작업", Inside),
        ("승인한 호스트 명령", Outside),
    ];
    parts('j', vec![fixtures::jobs()], Some(Ask::Commands), &jobs);
    let mcp = [("로컬", Inside), ("원격", Outside)];
    parts('k', fixtures::status(), Some(Ask::Mcp), &mcp);
    let team = [
        ("제안한 파트", Inside),
        ("시작할 세션", Outside),
        ("시작하면", Outside),
    ];
    let asked = Ask::Parts(self::team());
    parts('p', fixtures::team_session(), Some(asked), &team);
    let steps = [("에이전트의 할 일", Inside)];
    parts('l', fixtures::planning_session(), None, &steps);
    let goal = [("에이전트가 사용자에게 바라는 것", Inside)];
    let stuck = fixtures::goal_session(2, Some(fixtures::STUCK));
    parts('o', stuck, None, &goal);
    let given = [("에이전트가 받은 지침", Inside)];
    parts('i', Vec::new(), Some(Ask::Instructions), &given);
    let saved = [("저장한 기억", Inside)];
    let list = Some(Ask::Memory(Remember::List));
    parts('m', fixtures::remembering_session(), list, &saved);
}

/// Words from elsewhere stand behind a line, and ours below them without it, on the same edge.
#[test]
fn cp12_gui_line_under_a_title_from_inside_stands_out_of_its_edge() {
    let places = [
        ('m', Ask::Memory(Remember::List), "테스트는 ", "2025년 12월"),
        ('g', Ask::Environment, "winnow 1.0 migration", "검색한 모델"),
        ('g', Ask::Environment, "a small flat", "방금 · OpenAI"),
        ('j', Ask::Commands, "줄 나누기를 바꾼 것을", "내 에이전트 "),
        ('i', Ask::Instructions, "검토자", "도구: read"),
    ];
    for width in [WIDE.0, SMALL.0] {
        for (letter, ask, title, below) in &places {
            let mut ui = Ui::new((width, 3000.0));
            ui.events([fixtures::explorers()]);
            let mods = Mods {
                shift: true,
                ..COMMAND
            };
            ui.chord(Key::Command(*letter), mods);
            ui.update(Update::Found(ask.clone(), found(ask)));
            let elements = ui.window.elements();
            let edge = |words: &str| {
                let begins = |one: &&ElementInfo| {
                    let text = one.text.as_deref().unwrap_or_default();
                    text.replace('\u{2060}', "").starts_with(words)
                };
                let found = elements.iter().rfind(begins);
                found
                    .unwrap_or_else(|| panic!("{words}: {:#?}", ui.texts()))
                    .rect[0]
            };
            let (title, below) = (edge(title), edge(below));
            assert!(
                (title - below).abs() < 0.5,
                "{letter} {width}: {title} {below}"
            );
        }
    }
}

/// One button of a surface is solid. The others are words, with an edge where they stand alone.
#[test]
fn cp12_gui_button_with_words_lies_on_grey_at_rest() {
    for dark in [false, true] {
        let k = theme::build(&KitEnv::new(dark));
        let mut buttons = 0;
        let mut look = |ui: &Ui, what: &str| {
            assert_eq!(grey_buttons(ui, &k), [""; 0], "{what}, dark {dark}");
            buttons += ui.names("button").len();
        };
        let new = |events: Vec<Event>| {
            let mut ui = Ui::with((WIDE.0, 3000.0), dark, Session::default());
            ui.events(events);
            ui
        };
        for (letter, events, ask) in [
            ('e', vec![Event::Costs(fixtures::costs())], None),
            ('o', fixtures::goal_session(2, None), None),
            ('o', fixtures::goal_session(2, Some(fixtures::STUCK)), None),
            ('l', fixtures::planning_session(), None),
            ('j', vec![fixtures::jobs()], Some(Ask::Commands)),
            ('g', Vec::new(), Some(Ask::Environment)),
            ('b', fixtures::short_session(), Some(Ask::Git)),
            ('i', Vec::new(), Some(Ask::Instructions)),
            (
                'm',
                fixtures::remembering_session(),
                Some(Ask::Memory(Remember::List)),
            ),
            ('k', fixtures::status(), Some(Ask::Mcp)),
            ('p', fixtures::team_session(), Some(Ask::Parts(team()))),
        ] {
            let mut ui = new(events);
            let mods = Mods {
                shift: true,
                ..COMMAND
            };
            ui.chord(Key::Command(letter), mods);
            if let Some(ask) = ask {
                ui.update(Update::Found(ask.clone(), found(&ask)));
            }
            look(&ui, &letter.to_string());
        }
        // A pull request, from the branch to its words.
        let mut ui = new(fixtures::proposing("파서를 고칩니다", "본문"));
        ui.open_panel("브랜치");
        ui.update(Update::Found(Ask::Git, found(&Ask::Git)));
        drop(ui.sent());
        ui.click("button", "PR 열기: main");
        for asked in ui.sent() {
            if let Command::Ask(ask @ Ask::Pull(_)) = asked {
                let found = found(&ask);
                ui.update(Update::Found(ask, found));
            }
        }
        look(&ui, "PR");
        ui.click("button", "에이전트가 쓴 글 넣기");
        ui.click("button", "보낼 내용 보기");
        look(&ui, "보낼 내용");
        let mut ui = new(Vec::new());
        ui.open_all();
        ui.changes(&fixtures::large_diff(1, 3));
        look(&ui, "바뀐 내용");
        ui.click("button", "src/file0.rs의 바뀐 것 모두 버리기");
        look(&ui, "버리기");
        // The servers, and a page that asks and wanted to go elsewhere.
        let mut ui = new(Vec::new());
        ui.open_servers();
        let server = |port, address: Option<&str>| Server {
            port,
            running: true,
            address: address.map(str::to_owned),
        };
        let servers = [
            server(3000, None),
            server(3001, Some("http://localhost:4000/")),
        ];
        ui.update(Update::Servers(servers.into_iter().collect()));
        look(&ui, "서버");
        ui.update(Update::Browser(Box::new(Browser {
            engine: Engine::Failed(Text::new("Chrome을 찾지 못했습니다")),
            watched: Watched::Here,
            ..Browser::default()
        })));
        look(&ui, "Chrome 없음");
        let mut browser = super::browser_page::running();
        browser.blocked = vec![Text::new("cdn.example.com")];
        browser.errors = vec![Text::new("TypeError")];
        browser.elsewhere = Some(Text::new("https://example.com/"));
        browser.asks = Some(Asks {
            number: 1,
            choice: true,
            field: Some(Text::new("")),
            text: Text::new("이름을 알려 주세요"),
        });
        ui.update(Update::Browser(Box::new(browser)));
        for list in ["막은 곳 1", "오류 1"] {
            ui.click("button", list);
            look(&ui, list);
        }
        let mut ui = new(fixtures::status());
        ui.chord(
            Key::Command('i'),
            Mods {
                shift: true,
                ..COMMAND
            },
        );
        ui.click("tab", "훅");
        let list = Ask::Plugins(Manage::List);
        ui.update(Update::Found(list.clone(), found(&list)));
        look(&ui, "훅");
        let mut ui = new(Vec::new());
        ui.choose("설정");
        look(&ui, "설정");
        // Before the yes counts and after.
        for (question, _) in fixtures::questions() {
            let mut ui = new(Vec::new());
            ui.asks(&question);
            look(&ui, "승인");
            ui.seconds(3);
            look(&ui, "승인 뒤");
        }
        assert!(buttons > 100, "{buttons}");
    }
}

/// The search of the sessions looks like the rows around it. Its words and its icon set it off,
/// an edge comes with the keyboard, and one is there with increased contrast.
#[test]
fn cp12_gui_search_of_sessions_cannot_be_seen_or_has_no_edge_when_needed() {
    const SEARCH: &str = "모든 세션에서 찾기";
    let search = |ui: &Ui| {
        let found = ui.window.find_all_by_role("textbox", SEARCH);
        found.into_iter().next().unwrap()
    };
    // The box around the editor.
    let frame = |ui: &Ui| {
        let inner = search(ui).path;
        let mut elements = ui.window.elements().into_iter();
        let frame = elements.find(|element| {
            element.role == "textbox" && inner.starts_with(&format!("{}/", element.path))
        });
        frame.unwrap()
    };
    for dark in [false, true] {
        let k = theme::build(&KitEnv::new(dark));
        let mut ui = Ui::with(WIDE, dark, Session::default());
        ui.update(Update::Sessions(sessions()));
        let rest = frame(&ui);
        let under = ground(&ui, &rest.path);
        for (ink, least) in [(k.c.text_base, 4.5), (k.field_placeholder_color(), 4.5)] {
            let ratio = contrast(ink, under);
            assert!(ratio >= least, "words, dark {dark}: {ratio}");
        }
        let within = format!("{}/", rest.path);
        let elements = ui.window.elements();
        let icon = elements
            .iter()
            .find(|element| element.role == "icon" && element.path.starts_with(&within));
        let icon = icon.unwrap();
        let ratio = contrast(icon.text_color.unwrap(), ground(&ui, &icon.path));
        assert!(ratio >= 3.0, "icon, dark {dark}: {ratio}");

        let before = outlines(&ui);
        ui.click("textbox", SEARCH);
        ui.write("파서");
        assert_eq!(search(&ui).text_color, Some(k.c.text_base));
        let new: Vec<_> = outlines(&ui)
            .into_iter()
            .filter(|outline| !before.contains(outline))
            .collect();
        assert!(!new.is_empty(), "no edge with the keyboard, dark {dark}");
        let path = frame(&ui).path;
        let (around, _) = path.rsplit_once('/').unwrap();
        for (_, edge) in new {
            for side in [ground(&ui, &path), ground(&ui, around)] {
                let ratio = contrast(over(shade(edge), side), side);
                assert!(ratio >= 3.0, "keyboard, dark {dark}: {ratio}");
            }
        }

        let mut ui = Ui::with(WIDE, dark, Session::default());
        ui.update(Update::Sessions(sessions()));
        ui.window.set_system_increased_contrast(true);
        ui.settle();
        let frame = frame(&ui);
        let (around, _) = frame.path.rsplit_once('/').unwrap();
        for side in [ground(&ui, &frame.path), ground(&ui, around)] {
            let edge = frame.border_color.expect("no edge with increased contrast");
            let ratio = contrast(over(edge, side), side);
            assert!(ratio >= 3.0, "increased contrast, dark {dark}: {ratio}");
        }
    }
}

/// With increased contrast, what its ground alone sets apart has an edge too.
#[test]
fn cp12_gui_what_increased_contrast_asks_for_has_no_edge() {
    for dark in [false, true] {
        // The open session is one of the list, and a run of it asks.
        let mut ui = Ui::with(WIDE, dark, Session::default());
        ui.update(attached(1, "~/work/parser", Session::default()));
        ui.update(Update::Sessions(sessions()));
        ui.events(fixtures::stream_without_breaks(1));
        ui.events([Event::Asked {
            id: "q1".into(),
            question: "어느 쪽으로 할까요?".into(),
            choices: vec!["하나".into()],
        }]);
        let find = |ui: &Ui, role: &str, words: &str| {
            let mut elements = ui.window.elements().into_iter();
            let found = elements.find(|element| {
                let name = element.accessible_name.as_ref().or(element.label.as_ref());
                element.role == role && name.is_some_and(|name| name.contains(words))
            });
            found.unwrap_or_else(|| panic!("no {role} {words}"))
        };
        let row = |ui: &Ui| find(ui, "button", "지금 열린 세션");
        let card = |ui: &Ui| find(ui, "group", "에이전트의 질문");
        // The line around what has this rect.
        let around = |ui: &Ui, [x, y, width, height]: [f32; 4]| {
            let near = |line: [f32; 4]| {
                let ends = [line[0] - x, line[1] - y, line[2] - width, line[3] - height];
                ends.iter().all(|end| end.abs() <= 1.5)
            };
            outlines(ui).into_iter().find(|(rect, _)| near(*rect))
        };
        let (was_row, was_card) = (row(&ui).rect, card(&ui).rect);
        assert!(
            around(&ui, was_row).is_none(),
            "a line at rest, dark {dark}"
        );

        ui.window.set_system_increased_contrast(true);
        ui.settle();
        // Nothing moves.
        assert_eq!((row(&ui).rect, card(&ui).rect), (was_row, was_card));
        let edge = |ui: &Ui, path: &str, color: Color| {
            let (outer, _) = path.rsplit_once('/').unwrap();
            for side in [ground(ui, path), ground(ui, outer)] {
                let ratio = contrast(over(color, side), side);
                assert!(
                    ratio >= 3.0,
                    "{path}, dark {dark}: {ratio} {color:?} {side:?}"
                );
            }
        };
        let (_, line) = around(&ui, was_row).expect("no edge on the chosen session");
        edge(&ui, &row(&ui).path, shade(line));
        let card = card(&ui);
        edge(
            &ui,
            &card.path,
            card.border_color.expect("no edge on the question"),
        );
        // The chosen icon of the rail.
        ui.click("button", "바뀐 내용");
        let elements = ui.window.elements();
        let chosen = elements
            .iter()
            .find(|element| element.key.as_deref() == Some("chosen"));
        let chosen = chosen.unwrap();
        let (_, line) = around(&ui, chosen.rect).expect("no edge on the chosen icon");
        edge(&ui, &chosen.path, shade(line));
        // A menu.
        ui.click("button", "더 보기");
        let elements = ui.window.elements();
        let menu = elements.iter().find(|element| element.role == "menu");
        let menu = menu.unwrap();
        edge(
            &ui,
            &menu.path,
            menu.border_color.expect("no edge on a menu"),
        );
    }
}

#[test]
fn cp12_gui_bar_does_not_say_which_session_is_open() {
    let listed = |name: Option<&str>| {
        let mut session = entry(9, "~/work/parser", "파서를 고쳐 줘", 5, true);
        session.name = name.map(Text::new);
        Update::Sessions(vec![session])
    };
    // What the heading of the bar shows, and what it is called.
    let heading = |ui: &Ui| {
        let mut elements = ui.window.elements().into_iter();
        let title = elements.find(|element| element.key.as_deref() == Some("title"));
        let title = title.unwrap();
        let shown = title.text.unwrap().replace('\u{2060}', "");
        (shown, title.accessible_name.unwrap())
    };
    let said = |name: &str| (name.to_owned(), name.to_owned());
    let mut ui = Ui::new(WIDE);
    // One without a name and a message is the page itself, which says where it works.
    assert!(ui.shows("에서 무엇을 할까요?") && ui.names("heading").len() == 1);
    ui.events([Event::UserMessage("파서를 고쳐 줘".into())]);
    ui.update(listed(None));
    // What was asked first, then where it works, once: nothing below the input.
    assert_eq!(heading(&ui), said("파서를 고쳐 줘"));
    assert_eq!(
        ui.texts()
            .iter()
            .filter(|text| text.as_str() == "work")
            .count(),
        1
    );
    ui.update(listed(Some("파서 손보기")));
    assert_eq!(heading(&ui), said("파서 손보기"));
}

#[test]
fn cp12_gui_question_touches_the_conversation() {
    // A window without margins gives it one of its own.
    for size in [SMALL, WIDE] {
        let mut ui = Ui::new(size);
        ui.events(fixtures::stream_without_breaks(1));
        ui.events([Event::Asked {
            id: "q1".into(),
            question: "어느 쪽으로 할까요?".into(),
            choices: vec!["하나".into()],
        }]);
        let elements = ui.window.elements();
        let above = elements
            .iter()
            .find(|element| element.path.ends_with("/chat/above the input"));
        let [_, y, _, height] = above.unwrap().rect;
        let apart = named(&ui, "group", "에이전트의 질문").rect[1] - y - height;
        assert!(apart >= theme::S2 - 0.5, "{size:?}: {apart}");
    }
}

#[test]
fn cp12_gui_hint_of_the_field_breaks_in_a_narrow_window() {
    for size in [SMALL, (800.0, 700.0)] {
        let height = |ui: &Ui| named(ui, "textbox", "메시지").rect[3];
        let mut ui = Ui::new(size);
        let one_line = height(&ui);
        ui.events([Event::UserMessage("고쳐 줘".into()), Event::RunStarted]);
        // A second line would be as tall again as the first.
        assert!(height(&ui) < 1.5 * one_line, "{size:?}: {}", height(&ui));
    }
}

#[test]
fn cp12_gui_icon_of_the_rail_is_out_of_reach() {
    // A window manager may make a window lower than the smallest one that it asks for.
    let low = (theme::TWO_COLUMNS, 360.0);
    let mut ui = Ui::new(low);
    // With one of the menu open the column is at its longest.
    let mods = Mods {
        shift: true,
        ..COMMAND
    };
    ui.chord(Key::Command('l'), mods);
    let icons = |ui: &Ui| {
        let elements = ui.window.elements().into_iter();
        elements.filter(|element| element.role == "button" && element.path.contains("/rail/"))
    };
    let all = icons(&ui).count();
    let mut reached = std::collections::BTreeSet::new();
    for _ in 0..100 {
        ui.press(Key::Tab);
        if let Some(icon) = icons(&ui).find(|icon| icon.focus_visible) {
            let [_, y, _, height] = icon.rect;
            assert!(y >= 0.0 && y + height <= low.1, "{icon:#?}");
            reached.insert(icon.accessible_name);
        }
    }
    assert!(all == 8 && reached.len() == all, "{all}: {reached:#?}");

    // Below the icons the column still moves the window.
    let mut ui = Ui::new(USUAL);
    assert!(ui.window.core_mut().take_titlebar_action().is_none());
    let (x, y) = (USUAL.0 - theme::RAIL / 2.0, USUAL.1 - theme::RAIL);
    ui.window.pointer_down(x, y);
    // Some systems wait for the pointer to move before they call it a drag.
    ui.window.pointer_move(x + 2.0 * theme::RAIL, y);
    assert!(ui.window.core_mut().take_titlebar_action().is_some());
}

#[test]
fn cp12_gui_menu_below_the_input_covers_it() {
    for size in [SMALL, USUAL] {
        let mut ui = Ui::new(size);
        ui.events(fixtures::status());
        ui.events([Event::UserMessage("고쳐 줘".into())]);
        for button in ["모델, Claude Sonnet 4.6", "토큰, 컨텍스트 24%"] {
            ui.click("button", button);
            let elements = ui.window.elements();
            let menu = elements.iter().find(|element| element.role == "menu");
            let [_, y, _, height] = menu.unwrap().rect;
            let input = named(&ui, "textbox", "메시지").rect[1];
            assert!(
                y + height <= input,
                "{size:?} {button}: {} {input}",
                y + height
            );
            ui.press(Key::Escape);
        }
    }
}

#[test]
fn cp12_gui_tooltip_of_a_button_above_the_code_covers_it() {
    let mut ui = Ui::new(USUAL);
    ui.click("button", "바뀐 내용");
    ui.changes(&four_hunks());
    // The buttons of a hunk have theirs beside them, which ends where the button does.
    for (name, beside) in [
        ("봤음으로 표시", true),
        ("이 묶음 버리기", true),
        ("의 바뀐 것 모두 버리기", false),
    ] {
        ui.window.pointer_move(0.0, 0.0);
        ui.seconds(2);
        let before = ui.window.drawn_above("바뀐 내용");
        let [x, y, width, height] = named(&ui, "button", name).rect;
        ui.window.pointer_move(x + width / 2.0, y + height / 2.0);
        ui.seconds(2);
        let mut tips = ui.window.drawn_above("바뀐 내용");
        tips.retain(|tip| !before.contains(tip));
        assert!(!tips.is_empty(), "{name}: no tooltip");
        for tip in tips {
            let [_, top, _, tall] = tip.rect;
            let end = if beside { y + height } else { y };
            assert!(top + tall <= end + 0.5, "{name}: {top}+{tall} over {end}");
        }
    }
}

#[test]
fn cp12_gui_place_is_lost_when_the_sidebar_comes_back_by_its_key() {
    // The column is as wide with the sidebar as without it, so no line wraps anew.
    for size in [USUAL, WIDE] {
        let mut ui = Ui::after(size, fixtures::long_session(12));
        ui.press(Key::PageUp);
        let before = conversation(&ui);
        ui.chord(Key::Command('b'), COMMAND);
        ui.chord(Key::Command('b'), COMMAND);
        assert_eq!(conversation(&ui), before, "{size:?}");
        // The keyboard goes with what came.
        let elements = ui.window.elements();
        let focused = elements.iter().find(|element| element.focused).unwrap();
        assert_eq!(focused.accessible_name.as_deref(), Some("세션"), "{size:?}");
        assert!(focused.focus_visible, "{focused:#?}");
    }
}

/// A row that is measured above what is read does not push it, and none is missing where the wheel
/// has just come.
#[test]
fn cp12_gui_conversation_moves_after_a_page_was_turned() {
    let last = |ui: &Ui| conversation(ui).pop();
    for pages in 1..8 {
        let mut ui = Ui::after(USUAL, fixtures::long_session(12));
        for _ in 0..pages {
            ui.press(Key::PageUp);
        }
        let before = last(&ui);
        ui.press(Key::Tab);
        assert_eq!(last(&ui), before, "{pages} pages");
    }
    let mut ui = Ui::after(USUAL, fixtures::long_session(12));
    let (width, height) = USUAL;
    for _ in 0..30 {
        ui.window.core_mut().wheel(width / 2.0, height / 2.0, 170.0);
        ui.window.frame(FRAME);
        let rows = conversation(&ui);
        // Between two messages of this conversation there is never so much room.
        let first = rows.iter().skip(2).map(|(_, rect)| rect[1]).min();
        assert!(first.is_some_and(|top| top < 56 + 200), "{rows:?}");
    }
}

#[test]
fn cp12_gui_place_that_is_read_is_lost_when_tab_comes_to_the_conversation() {
    // At the newest of it, and scrolled far up.
    for (size, up) in [(USUAL, 0), (USUAL, 2), (SMALL, 0)] {
        let mut ui = Ui::after(size, fixtures::long_session(12));
        for _ in 0..up {
            ui.press(Key::PageUp);
        }
        let before = conversation(&ui);
        let there = |ui: &Ui| {
            let elements = ui.window.elements();
            elements.iter().any(|element| {
                element.focused && element.accessible_name.as_deref() == Some("대화 기록")
            })
        };
        for _ in 0..40 {
            if !there(&ui) {
                ui.press(Key::Tab);
            }
        }
        assert!(there(&ui), "{size:?}");
        assert_eq!(conversation(&ui), before, "{size:?} {up}");
    }
}

#[test]
fn cp12_gui_tooltip_of_a_hunk_button_covers_the_counted_lines() {
    let mut ui = Ui::new(WIDE);
    ui.click("button", "바뀐 내용");
    ui.changes(&fixtures::large_diff(2, 30));
    for name in ["봤음으로 표시", "이 묶음 버리기"] {
        ui.window.pointer_move(0.0, 0.0);
        ui.seconds(2);
        let [x, y, width, height] = named(&ui, "button", name).rect;
        ui.window.pointer_move(x + width / 2.0, y + height / 2.0);
        ui.seconds(2);
        let [left, top, wide, tall] = ui.window.help_tooltip().expect(name).1;
        // What the head of the first file counts.
        for count in ["+32", "−32"] {
            let elements = ui.window.elements();
            let it = elements.iter().find(|it| it.text.as_deref() == Some(count));
            let [x, y, width, height] = it.expect(count).rect;
            let apart =
                x + width <= left || left + wide <= x || y + height <= top || top + tall <= y;
            assert!(apart, "{name}: {count} under {:?}", [left, top, wide, tall]);
        }
    }
}
