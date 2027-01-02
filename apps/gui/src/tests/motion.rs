//! What moves, frame by frame, and what must not.

use piecrust_client::jobs::{Commands, Job, State};
use piecrust_client::{Ask, Found, Update};
use piecrust_core::status::Report;
use piecrust_core::{Block, Text};

use super::*;
use crate::shared::kit::{ClipboardContent, ClipboardImage, ElementInfo};

/// What a frame shows, from the frame of the change on.
fn frames<T>(ui: &mut Ui, count: usize, read: impl Fn(&Ui) -> T) -> Vec<T> {
    let next = |_| {
        ui.window.frame(FRAME);
        read(ui)
    };
    (0..count).map(next).collect()
}

/// What arrives, without the frames after it.
fn arrives(ui: &Ui, update: Update) {
    ui.updates.try_send(Some(update)).unwrap();
}

fn note(key: &str, text: String) -> Update {
    Update::Event(Event::Reported(Report::Note {
        key: key.into(),
        text: Some(text),
    }))
}

fn steps(text: &str) -> Update {
    note("todo", text.into())
}

/// Jobs inside, by their numbers, the newest first. All of them run.
fn jobs(ids: &[u32]) -> Update {
    let job = |id: &u32| {
        format!(
            r#"{{"id":{id},"command":"job {id}","state":"Running","since":1,"until":null,"output":[]}}"#
        )
    };
    let all: Vec<String> = ids.iter().map(job).collect();
    note("jobs", format!("[{}]", all.join(",")))
}

fn host_commands(names: &[&str]) -> Update {
    let job = |name: &&str| Job {
        command: Text::new(name),
        state: State::Exited(0),
        since: None,
        until: None,
        output: Text::new(""),
    };
    let commands = names.iter().map(job).collect();
    Update::Found(
        Ask::Commands,
        Found::Commands(Ok(Commands { commands, more: 0 })),
    )
}

fn element(ui: &Ui, of: impl Fn(&ElementInfo) -> bool) -> Option<ElementInfo> {
    let mut all = ui.window.elements().into_iter();
    all.find(|element| of(element))
}

fn called(ui: &Ui, name: &str) -> Option<ElementInfo> {
    element(ui, |element| {
        element.accessible_name.as_deref() == Some(name)
    })
}

pub(super) fn keyed(ui: &Ui, key: &str) -> Option<ElementInfo> {
    element(ui, |element| element.key.as_deref() == Some(key))
}

/// The first element that has these words.
fn says(ui: &Ui, words: &str) -> Option<ElementInfo> {
    element(ui, |element| {
        let text = element.text.as_ref();
        text.is_some_and(|text| {
            text.replace(['\u{2060}', '\u{2066}', '\u{2069}'], "")
                .contains(words)
        })
    })
}

fn top(ui: &Ui, name: &str) -> f32 {
    called(ui, name).unwrap().rect[1]
}

/// Goes from where it was to where it is to be without a jump.
fn glides(way: &[f32], from: f32) -> bool {
    let to = *way.last().unwrap();
    let all: Vec<f32> = [from].into_iter().chain(way.iter().copied()).collect();
    let step = (to - from).abs() / 2.0;
    all.windows(2).all(|pair| {
        let moved = pair[1] - pair[0];
        moved.abs() <= step && moved * (to - from) >= -0.5
    })
}

#[test]
fn cp12_gui_step_says_where_it_is_only_by_how_it_looks() {
    let mut ui = Ui::after(USUAL, fixtures::planning_session());
    ui.open_panel("할 일");
    let mut items = ui.names("listitem");
    // Those of the plan's text have no name of their own.
    items.retain(|name| !name.is_empty());
    assert_eq!(
        items,
        [
            "완료, 실패하는 테스트 확인",
            "지금, 줄 나누기 고치기",
            "남음, 테스트 다시 돌리기"
        ]
    );
    let signs = |ui: &Ui| {
        let all = ui.window.elements().into_iter();
        let signs = all.filter_map(|element| Some((element.key?, element.scale, element.exiting)));
        let signs = signs.filter(|(key, ..)| key.starts_with("step-"));
        signs.collect::<Vec<_>>()
    };
    let shapes: Vec<String> = signs(&ui).into_iter().map(|(key, ..)| key).collect();
    assert_eq!(shapes, ["step-done", "step-now", "step-open"]);
    // The next one is done: its sign crosses over.
    arrives(
        &ui,
        steps("x 실패하는 테스트 확인\nx 줄 나누기 고치기\n> 테스트 다시 돌리기"),
    );
    let first = frames(&mut ui, 1, signs).remove(0);
    assert!(
        first
            .iter()
            .any(|(key, scale, exiting)| key == "step-done" && *scale < 1.0 && !exiting),
        "{first:?}"
    );
}

#[test]
fn cp12_gui_row_of_a_list_jumps_to_its_place() {
    let mut ui = Ui::after(USUAL, fixtures::short_session());
    ui.click("button", "작업");
    ui.update(jobs(&[2, 1]));
    ui.update(host_commands(&["one"]));
    let read = |ui: &Ui| {
        let new = called(ui, "job 3").map(|job| job.opacity);
        (top(ui, "job 2"), top(ui, "job 1"), top(ui, "one"), new)
    };
    // One more comes above, and all below it make room.
    let before = read(&ui);
    arrives(&ui, jobs(&[3, 2, 1]));
    let way = frames(&mut ui, 40, read);
    assert!(way[0].3.unwrap() < 0.5, "{:?}", way[0]);
    assert!((way[39].3.unwrap() - 1.0).abs() < 0.01);
    for (name, from, way) in [
        (
            "job 2",
            before.0,
            way.iter().map(|at| at.0).collect::<Vec<_>>(),
        ),
        ("job 1", before.1, way.iter().map(|at| at.1).collect()),
        ("host", before.2, way.iter().map(|at| at.2).collect()),
    ] {
        assert!(way[39] > from + 30.0, "{name}");
        assert!(glides(&way, from), "{name}: {from} {way:?}");
    }
    // It goes, and they close the gap.
    ui.settle();
    let before = read(&ui);
    arrives(&ui, jobs(&[2, 1]));
    let way = frames(&mut ui, 40, read);
    // It is gone at once: it may be taller than the rows that move over its place.
    assert!(way.iter().all(|at| at.3.is_none()), "{way:?}");
    let way: Vec<f32> = way.iter().map(|at| at.0).collect();
    assert!(glides(&way, before.0), "{} {way:?}", before.0);
    // Another host command is there, and it is a new row: it fades in.
    ui.settle();
    arrives(&ui, host_commands(&["two", "one"]));
    let way = frames(&mut ui, 2, |ui| called(ui, "two").map(|row| row.opacity));
    assert!(way[0].unwrap() < 0.5, "{way:?}");
}

#[test]
fn cp12_gui_wish_for_less_motion_leaves_rows_and_messages_moving() {
    for reduced in [true, false] {
        let mut ui = Ui::after(USUAL, fixtures::planning_session());
        ui.window.set_system_reduced_motion(reduced);
        ui.click("button", "작업");
        ui.update(jobs(&[1]));
        let of_job = |ui: &Ui| top(ui, "job 1");
        arrives(&ui, jobs(&[2, 1]));
        let way = frames(&mut ui, 40, of_job);
        assert_eq!((way[0] - way[39]).abs() < 0.5, reduced, "row: {way:?}");

        ui.open_panel("할 일");
        // The least of the signs that stay.
        let sign = |ui: &Ui| {
            let all = ui.window.elements().into_iter();
            let done = all
                .filter(|element| element.key.as_deref() == Some("step-done") && !element.exiting);
            done.map(|sign| sign.scale).fold(1.0, f32::min)
        };
        arrives(
            &ui,
            steps("x 실패하는 테스트 확인\nx 줄 나누기 고치기\n> 테스트 다시 돌리기"),
        );
        let way = frames(&mut ui, 40, sign);
        assert_eq!(way[0] > 0.99, reduced, "sign: {way:?}");

        arrives(&ui, Update::Event(Event::UserMessage("보낸 말".into())));
        let message = |ui: &Ui| says(ui, "보낸 말").map(|message| message.rect[1]);
        let way = frames(&mut ui, 40, message);
        let at = |frame: usize| way[frame].unwrap();
        assert_eq!((at(0) - at(39)).abs() < 0.5, reduced, "message: {way:?}");
    }
}

#[test]
fn cp12_gui_sent_message_does_not_come_from_the_input() {
    let mut ui = Ui::after(USUAL, fixtures::long_session(3));
    let read = |ui: &Ui| {
        let top = |words| says(ui, words).map(|element| element.rect[1]);
        (top("보낸 말"), top("받은 답"), top("답 2.0"))
    };
    let before = read(&ui).2.unwrap();
    arrives(&ui, Update::Event(Event::UserMessage("보낸 말".into())));
    let way = frames(&mut ui, 40, read);
    let rises = |at: &(Option<f32>, Option<f32>, Option<f32>)| at.0.unwrap() - at.2.unwrap();
    let from = rises(&way[0]) - rises(&way[39]);
    assert!((10.0..=16.5).contains(&from), "from {from}");
    // What was above goes up by the new row, one way, as it did before.
    let above: Vec<f32> = way.iter().map(|at| at.2.unwrap()).collect();
    assert!(
        above.windows(2).all(|pair| pair[1] <= pair[0] + 0.5),
        "{above:?}"
    );
    assert!(above[39] < before);
    // An answer comes up from less far.
    ui.settle();
    ui.updates
        .try_send(Some(Update::Event(Event::BlockStarted {
            block: 0,
            content: Block::Answer(String::new()),
        })))
        .unwrap();
    arrives(
        &ui,
        Update::Event(Event::BlockGrew {
            block: 0,
            text: "받은 답".into(),
        }),
    );
    let way = frames(&mut ui, 40, read);
    let rises = |at: &(Option<f32>, Option<f32>, Option<f32>)| at.1.unwrap() - at.2.unwrap();
    let from = rises(&way[0]) - rises(&way[39]);
    assert!(from <= 6.5, "from {from}");
}

#[test]
fn cp12_gui_state_of_a_tool_changes_without_being_seen() {
    let mut ui = Ui::after(USUAL, fixtures::prompt("빌드해 줘"));
    ui.events([Event::ToolStarted {
        call: "1".into(),
        name: "bash".into(),
        input: r#"{"command":"cargo build"}"#.into(),
    }]);
    let states = |ui: &Ui| {
        let all = ui.window.elements().into_iter();
        let states = all.filter(|element| {
            let key = element.key.as_deref().unwrap_or_default();
            ["실행 중", "실패"].contains(&key)
        });
        let states = states.map(|element| (element.key.unwrap_or_default(), element.opacity));
        states.collect::<Vec<_>>()
    };
    assert_eq!(states(&ui), [("실행 중".to_owned(), 1.0)]);
    arrives(
        &ui,
        Update::Event(Event::ToolFinished {
            call: "1".into(),
            output: String::new(),
            failed: true,
        }),
    );
    // The old word is gone at once, and the new one fades in.
    let first = frames(&mut ui, 1, states).remove(0);
    assert_eq!(first.len(), 1, "{first:?}");
    assert!(first[0].0 == "실패" && first[0].1 < 0.5, "{first:?}");
}

// Ten cases that cost seconds each, so that each half has a test of its own.
#[test]
fn cp12_gui_notice_makes_the_conversation_jump() {
    notice_comes(false);
}

#[test]
fn cp12_gui_notice_makes_the_conversation_jump_where_it_was_scrolled_to() {
    notice_comes(true);
}

fn notice_comes(scrolled: bool) {
    let queued = [
        Event::Submit("다음에 할 일".into()),
        Event::PromptAnswered(0, PromptAnswer::Queued),
    ];
    let asked = Event::Asked {
        id: "q1".into(),
        question: "어느 쪽을 고칠까요?".into(),
        choices: vec!["파서".into(), "읽는 곳".into()],
    };
    type Comes = Box<dyn Fn(&mut Ui)>;
    let told = |events: Vec<Event>| -> Comes {
        Box::new(move |ui: &mut Ui| {
            for event in events.clone() {
                let event = fixtures::numbered(&mut ui.answers, event);
                arrives(ui, Update::Event(event));
            }
        })
    };
    // What a run goes on with, what comes, and words of it.
    let cases: [(bool, Comes, &str); 5] = [
        (false, told(vec![Event::HarnessExited]), "끝난 세션입니다"),
        (true, told(queued.to_vec()), "다음에 할 일"),
        (true, told(vec![asked]), "어느 쪽을 고칠까요"),
        (
            false,
            Box::new(|ui: &mut Ui| {
                let clipboard = clipboard::memory();
                ui.window.use_clipboard(&clipboard);
                let image = ClipboardImage::from_png(super::chat::PIXEL.to_vec()).unwrap();
                clipboard.set_content(ClipboardContent::default().with_image(image));
                let paste = KeyEvent {
                    key: Key::Command('v'),
                    mods: COMMAND,
                };
                ui.window.key(paste);
            }),
            "붙여넣은 그림.png",
        ),
        (
            false,
            Box::new(|ui: &mut Ui| ui.window.ime(Ime::Commit("!".into()))),
            "샌드박스 안에서 바로 실행",
        ),
    ];
    for (runs, comes, shown) in cases {
        let mut session = fixtures::long_session(12);
        if runs {
            session.extend(fixtures::stream_without_breaks(1));
        }
        let mut ui = Ui::after(USUAL, session);
        if scrolled {
            ui.press(Key::PageUp);
        }
        let case = format!("{shown}, scrolled {scrolled}");
        // The messages in sight, and where the view ends.
        let read = |ui: &Ui| {
            // Once for each frame: reading the window costs more than the frame does.
            let all = ui.window.elements();
            let log = all
                .iter()
                .find(|element| element.key.as_deref() == Some("transcript"));
            let [_, y, _, height] = log.unwrap().rect;
            let all = all.into_iter();
            let messages = all.filter(|element| {
                let text = element.text.as_deref().unwrap_or_default();
                let [_, top, _, tall] = element.rect;
                text.starts_with('답') && top + tall > y && top < y + height
            });
            let messages = messages.map(|element| (element.text, element.rect));
            (messages.collect::<Vec<_>>(), y + height)
        };
        let before = read(&ui);
        comes(&mut ui);
        let way = frames(&mut ui, 40, read);
        assert!(ui.shows(shown), "{case}");
        let (first, last) = (before.1, way[39].1);
        assert!(last < first - 20.0, "{case}: nothing takes room");
        assert!(
            way.iter().any(|at| at.1 < first - 1.0 && at.1 > last + 1.0),
            "{case}: it comes at once"
        );
        let (words, rect) = before.0.last().unwrap();
        for (frame, (messages, end)) in way.iter().enumerate() {
            let found = messages.iter().find(|(text, _)| text == words);
            if scrolled {
                // The last one in sight may leave at the lower edge. Nothing moves.
                for (text, place) in &before.0 {
                    let now = messages.iter().find(|(other, _)| other == text);
                    assert!(
                        now.is_none_or(|(_, now)| now == place),
                        "{case}: {text:?} in frame {frame}"
                    );
                }
            } else {
                let now = found.unwrap().1;
                assert!(
                    (now[2] - rect[2]).abs() < 0.5 && (now[3] - rect[3]).abs() < 0.5,
                    "{case}: wraps anew in frame {frame}"
                );
                assert!(
                    ((end - now[1]) - (before.1 - rect[1])).abs() <= 1.0,
                    "{case}: off the end in frame {frame}"
                );
            }
        }
    }
}

/// The button to the newest text, if it is there.
fn way_down(ui: &Ui) -> Option<ElementInfo> {
    element(ui, |element| {
        element.role == "button"
            && !element.exiting
            && element.accessible_name.as_deref() == Some("맨 아래로")
    })
}

/// As the pointer does it: `click` would first finish all motion, and for rune that includes what
/// the press starts.
fn pointer_press(ui: &mut Ui, role: &str, name: &str) {
    let found = element(ui, |element| {
        element.role == role && !element.exiting && element.accessible_name.as_deref() == Some(name)
    });
    let [x, y, w, h] = found.unwrap().rect;
    let (x, y) = (x + w / 2.0, y + h / 2.0);
    ui.window.pointer_move(x, y);
    // The pointer is there a while before it presses. rune lands what a frame with a new hover
    // changes at once.
    ui.window.frame(FRAME);
    ui.window.pointer_down(x, y);
    ui.window.pointer_up(x, y);
}

/// Where the newest answer of the long conversation ends, if it is in sight.
fn newest(ui: &Ui) -> Option<i32> {
    let last = says(ui, "답 499.11")?;
    let [_, y, _, height] = keyed(ui, "transcript")?.rect;
    let top = last.rect[1];
    (top < y + height).then(|| (top - y - height).round() as i32)
}

#[test]
fn cp12_gui_way_to_the_end_is_a_jump_or_misses_it() {
    let mut ui = Ui::after(USUAL, fixtures::long_session(500));
    let end = newest(&ui).unwrap();
    assert!(way_down(&ui).is_none());
    // It comes a little smaller, and far enough up that the way is cut short.
    ui.window.key(KeyEvent {
        key: Key::PageUp,
        mods: Mods::NONE,
    });
    let comes = frames(&mut ui, 40, |ui| way_down(ui).map(|button| button.rect[2]));
    let comes: Vec<f32> = comes.into_iter().flatten().collect();
    let came = comes.first().unwrap();
    for _ in 0..8 {
        ui.press(Key::PageUp);
    }
    assert_eq!(newest(&ui), None);
    let full = way_down(&ui).unwrap().rect[2];
    assert!(*came < full - 1.0, "{came} {full}");

    pointer_press(&mut ui, "button", "맨 아래로");
    let way = frames(&mut ui, 90, |ui| (newest(ui), way_down(ui).is_some()));
    assert_eq!(way[89], (Some(end), false), "{:?}", newest(&ui));
    // It takes several frames, and the button does not come back on the way.
    assert!(way[0].0 != Some(end) && way[2].0 != Some(end));
    let gone = way.iter().position(|(_, button)| !button).unwrap();
    assert!(way[gone..].iter().all(|(_, button)| !button), "{way:?}");

    // Taken back on the way, the button is still there.
    for _ in 0..8 {
        ui.press(Key::PageUp);
    }
    pointer_press(&mut ui, "button", "맨 아래로");
    frames(&mut ui, 2, |_| ());
    for _ in 0..6 {
        ui.window.core_mut().wheel(400.0, 300.0, 600.0);
        ui.window.frame(FRAME);
    }
    ui.settle();
    assert_eq!(newest(&ui), None);
    assert!(
        way_down(&ui).is_some(),
        "no way down after a way taken back"
    );

    // From the keyboard it is there at once.
    let shift = Mods {
        shift: true,
        ..Mods::NONE
    };
    for _ in 0..80 {
        ui.chord(Key::Tab, shift);
        if way_down(&ui).is_some_and(|button| button.focused) {
            break;
        }
    }
    assert!(way_down(&ui).unwrap().focused);
    ui.window.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::NONE,
    });
    let way = frames(&mut ui, 2, newest);
    assert_eq!(way[1], Some(end));
}

/// What git says of a session with one commit that is kept apart.
pub(super) fn one_kept() -> Update {
    let mut git = fixtures::git();
    git.commits.clear();
    git.pushes.clear();
    git.kept.truncate(1);
    Update::Found(Ask::Git, Found::Git(Ok(Box::new(git))))
}

#[test]
fn cp04_gui_copy_is_not_seen_to_be_done() {
    let mut ui = Ui::with(WIDE, false, Session::default());
    let clipboard = clipboard::memory();
    ui.window.use_clipboard(&clipboard);
    ui.click("button", "브랜치");
    ui.update(one_kept());
    ui.click("button", "가져오는 방법: 다른 방법을 시험한다");
    assert!(called(&ui, "복사했습니다").is_none());
    let name = "살펴보는 명령 복사";
    ui.click("button", name);
    assert!(!clipboard.text().unwrap().is_empty());
    let done = called(&ui, "복사했습니다").unwrap();
    let other = "가져오는 명령 복사";
    assert!(
        called(&ui, other).is_some(),
        "the other button keeps its own"
    );
    let inside = |ui: &Ui, key: &str| {
        let sign = element(ui, |element| {
            element.key.as_deref() == Some(key)
                && !element.exiting
                && element.path.starts_with(&done.path)
        });
        sign.is_some()
    };
    assert!(inside(&ui, "kit-check"), "{}", done.path);
    // It waits without drawing, for one moment of the clock.
    assert!(!ui.window.animating());
    let next = ui.window.next_wake().unwrap();
    assert!(next <= Duration::from_secs_f64(1.6), "{next:?}");
    ui.window.frame(2.0);
    ui.settle();
    assert!(called(&ui, "복사했습니다").is_none());
    assert_eq!(ui.window.next_wake(), None);
}

#[test]
fn cp12_gui_dialog_is_there_without_a_word_of_where_from() {
    let mut ui = Ui::after(USUAL, fixtures::short_session());
    ui.click("button", "더 보기");
    pointer_press(&mut ui, "menuitem", "도움말과 단축키");
    let read = |ui: &Ui| {
        let dialog = element(ui, |element| element.role == "dialog")?;
        Some((dialog.scale, dialog.opacity))
    };
    let way = frames(&mut ui, 40, read);
    let (scale, opacity) = way[0].unwrap();
    assert!((0.975..1.0).contains(&scale), "{way:?}");
    assert!(opacity < 1.0, "{way:?}");
    assert_eq!(way[39], Some((1.0, 1.0)));
}

/// The rows of the conversation are held at their width while a panel moves. What opens inside one
/// still opens, and what arrives with a panel is there in it.
#[test]
fn cp12_gui_part_of_a_held_row_or_of_an_opening_panel_jumps() {
    let thought = "따져 볼 것이 있습니다.\n\n하나씩 봅니다.\n\n다 봤습니다.";
    let mut events = fixtures::prompt("생각해 봐");
    events.extend(fixtures::message(&[
        Block::Thinking(thought.into()),
        Block::Answer("끝냈습니다.".into()),
    ]));
    let mut ui = Ui::after(USUAL, events);
    let answer = |ui: &Ui| says(ui, "끝냈습니다").unwrap().rect[1];
    let before = answer(&ui);
    pointer_press(&mut ui, "button", "생각");
    let way = frames(&mut ui, 40, answer);
    assert!((way[39] - before).abs() > 20.0, "{before} {way:?}");
    let (low, high) = (before.min(way[39]) + 1.0, before.max(way[39]) - 1.0);
    assert!(
        way.iter().any(|y| *y > low && *y < high),
        "{before} {way:?}"
    );

    ui.settle();
    ui.updates.try_send(Some(jobs(&[1]))).unwrap();
    pointer_press(&mut ui, "button", "작업");
    let way = frames(&mut ui, 40, |ui| {
        let job = called(ui, "job 1").unwrap();
        (job.rect[0], job.rect[1], job.opacity)
    });
    assert!(way[0].0 > way[39].0 + 1.0, "no sheet slides: {way:?}");
    for (_, y, opacity) in &way {
        assert!((y - way[39].1).abs() < 0.5 && *opacity > 0.99, "{way:?}");
    }
}

/// A height in the conversation is final in the frame it comes. What is new may rise into its
/// place; nothing is pushed there, and nothing is unrolled.
#[test]
fn cp12_gui_message_or_line_is_pushed_or_unrolled_into_place() {
    const AT: [usize; 4] = [0, 2, 8, 14];
    let said = ["보낸 말", "첫째 줄", "둘째 줄", "셋째 줄"];
    for session in [fixtures::prompt("시작"), fixtures::long_session(12)] {
        let long = session.len() > 4;
        let mut ui = Ui::after(USUAL, session);
        let old = if long { "답 11.11" } else { "시작" };
        let read = |ui: &Ui| {
            let at = |words| says(ui, words).map(|found| (found.rect, found.opacity));
            (at(old).unwrap().0[1], said.map(at))
        };
        let before = read(&ui).0;
        let grown = |text: &str| {
            Update::Event(Event::BlockGrew {
                block: 0,
                text: text.into(),
            })
        };
        let mut way = Vec::new();
        for frame in 0..60 {
            if frame == AT[0] {
                arrives(&ui, Update::Event(Event::UserMessage(said[0].into())));
            } else if frame == AT[1] {
                let started = Event::BlockStarted {
                    block: 0,
                    content: Block::Answer(String::new()),
                };
                ui.updates.try_send(Some(Update::Event(started))).unwrap();
                arrives(&ui, grown(said[1]));
            } else if let Some(at) = AT.iter().position(|at| *at == frame) {
                arrives(&ui, grown(&format!("\n\n{}", said[at])));
            }
            way.extend(frames(&mut ui, 1, read));
        }
        let (end, last) = *way.last().unwrap();
        // What was there moves only as something comes, by all of it.
        for (frame, pair) in way.windows(2).enumerate() {
            let moved = (pair[1].0 - pair[0].0).abs() > 0.5;
            assert!(
                !moved || AT.contains(&(frame + 1)),
                "long {long}: what was there moves in frame {}",
                frame + 1
            );
        }
        assert!(long == (end < before - 20.0), "long {long}: {before} {end}");
        for (which, words) in said.iter().enumerate() {
            let rise = if which == 0 { 16.5 } else { 6.5 };
            let [x, y, w, h] = last[which].unwrap().0;
            let mut low = f32::MAX;
            for (frame, (there, all)) in way.iter().enumerate().skip(AT[which]) {
                let case = format!("long {long}: {words} in frame {frame}");
                let (rect, opacity) = all[which].expect(&case);
                // How far below its final place, as seen from what was there.
                let below = (rect[1] - there) - (y - end);
                assert!(
                    (-0.5..=rise).contains(&below) && below <= low + 0.5,
                    "{case}: {below} below its place"
                );
                low = below;
                assert!(
                    [rect[0] - x, rect[2] - w, rect[3] - h]
                        .iter()
                        .all(|off| off.abs() < 0.5),
                    "{case}: {rect:?}"
                );
                if which == 0 && frame == AT[0] + 1 {
                    assert!(opacity > way[AT[0]].1[0].unwrap().1, "{case}: {opacity}");
                }
            }
        }
    }
}

#[test]
fn cp12_gui_plan_that_goes_fades_under_the_steps() {
    let mut events = fixtures::planning_session();
    let plan = |text: Option<&str>| {
        Event::Reported(Report::Note {
            key: "plan".into(),
            text: text.map(Into::into),
        })
    };
    events.push(plan(Some("버릴 계획입니다.\n\n둘째 문단입니다.")));
    let mut ui = Ui::after(USUAL, events);
    ui.open_panel("할 일");
    let step = |ui: &Ui| keyed(ui, "step 0").unwrap().rect[1];
    let before = step(&ui);
    arrives(&ui, Update::Event(plan(None)));
    let way = frames(&mut ui, 40, |ui| {
        let left = ["버릴 계획", "계획 받고 진행"].map(|words| says(ui, words).is_some());
        (step(ui), left)
    });
    assert!(way.iter().all(|at| at.1 == [false; 2]), "{way:?}");
    let way: Vec<f32> = way.iter().map(|at| at.0).collect();
    assert!(
        way[39] < before - 40.0 && glides(&way, before),
        "{before} {way:?}"
    );
}

#[test]
fn cp12_gui_button_is_past_the_edge_of_the_input_on_its_way() {
    let mut ui = Ui::after(USUAL, fixtures::stream_without_breaks(1));
    // The buttons of the input end where this one does.
    let [x, y, width, height] = called(&ui, "작업 중단").unwrap().rect;
    let past = |ui: &Ui| {
        let all = ui.window.elements().into_iter();
        let past = all.filter(|element| {
            let [left, top, wide, tall] = element.rect;
            // Of the size of a button, and beside those of the input.
            wide <= 2.0 * width
                && tall <= 2.0 * height
                && top < y + height
                && y < top + tall
                && left + wide > x + width + 0.5
                && element.opacity > 0.0
        });
        past.map(|element| (element.role, element.rect))
            .collect::<Vec<_>>()
    };
    let none = |way: Vec<Vec<_>>, case: &str| {
        for (frame, found) in way.into_iter().enumerate() {
            assert!(found.is_empty(), "{case}, frame {frame}: {found:?}");
        }
    };
    ui.window.ime(Ime::Commit("다음은 README".into()));
    none(frames(&mut ui, 40, past), "empty to typed");
    ui.window.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::NONE,
    });
    none(frames(&mut ui, 40, past), "draft to sent");
    assert!(!ui.sent().is_empty());
    arrives(&ui, Update::Event(Event::RunSettled));
    none(frames(&mut ui, 40, past), "sent to stopped");
    assert!(called(&ui, "작업 중단").is_none());
}

#[test]
fn cp12_gui_words_below_a_panel_glide_over_what_arrives_first() {
    // The panels that ask for what they show and have explanations below it.
    for letter in ['j', 'g', 'i', 'k'] {
        let mut ui = Ui::after(USUAL, fixtures::prompt("빌드해 줘"));
        // The list of the jobs is there before the host commands are.
        ui.update(jobs(&[1]));
        drop(ui.sent());
        let mods = Mods {
            shift: true,
            ..COMMAND
        };
        ui.chord(Key::Command(letter), mods);
        for command in ui.sent() {
            let Command::Ask(ask) = command else { continue };
            let found = piecrust_testkit::replay::found(&ask);
            arrives(&ui, Update::Found(ask, found));
        }
        let at = |ui: &Ui| called(ui, "자세히").map(|words| words.rect);
        let way = frames(&mut ui, 40, at);
        assert!(way[39].is_some(), "{letter}");
        let first = way.iter().position(Option::is_some).unwrap();
        assert!(
            way[first..].iter().all(|place| *place == way[39]),
            "{letter}: {way:?}"
        );
    }
}

/// With the wish there is no cross-fade either: what a press does is there in the first frame.
#[test]
fn cp12_gui_wish_for_less_motion_is_answered_with_a_fade() {
    // Where everything is, and how much of it shows.
    fn shown(ui: &Ui) -> Vec<(String, [i32; 4], i32, i32)> {
        let elements = ui.window.elements().into_iter();
        let shown = elements.map(|element| {
            let rect = element.rect.map(|edge| edge.round() as i32);
            let opacity = (element.opacity * 100.0).round() as i32;
            let scale = (element.scale * 100.0).round() as i32;
            (element.path, rect, opacity, scale)
        });
        shown.collect()
    }
    fn press(ui: &mut Ui, role: &str, name: &str) {
        ui.window.click_by_role(role, name);
    }
    fn steps_of(ui: &mut Ui) {
        let mut elements = ui.window.elements().into_iter();
        let steps = elements.find(|element| {
            let name = element.accessible_name.as_deref().unwrap_or_default();
            element.role == "button" && name.starts_with("작업 ") && name.contains("단계")
        });
        let [x, y, width, height] = steps.expect("no steps").rect;
        ui.window.pointer_down(x + width / 2.0, y + height / 2.0);
        ui.window.pointer_up(x + width / 2.0, y + height / 2.0);
    }
    type Case = (&'static str, fn(&mut Ui));
    let cases: [Case; 10] = [
        ("panel opens", |ui| press(ui, "button", "작업")),
        ("row comes", |ui| arrives(ui, jobs(&[2, 1]))),
        ("panel changes", |ui| press(ui, "button", "파일")),
        ("panel closes", |ui| press(ui, "button", "파일")),
        ("sidebar goes", |ui| press(ui, "button", "세션")),
        ("sidebar comes", |ui| press(ui, "button", "세션")),
        ("menu opens", |ui| press(ui, "button", "더 보기")),
        ("dialog closes", |ui| {
            press(ui, "menuitem", "도움말과 단축키");
            // Or what lay under the dialog there comes under the pointer.
            ui.window.pointer_move(0.0, 0.0);
            ui.settle();
            ui.window.key(KeyEvent {
                key: Key::Escape,
                mods: Mods::NONE,
            });
        }),
        ("steps open", steps_of),
        ("message comes", |ui| {
            arrives(ui, Update::Event(Event::UserMessage("보낸 말".into())));
        }),
    ];
    for reduced in [true, false] {
        let mut ui = Ui::after(USUAL, fixtures::planning_session());
        ui.window.set_system_reduced_motion(reduced);
        let mut wrong = Vec::new();
        for (what, act) in cases {
            ui.settle();
            act(&mut ui);
            ui.window.frame(FRAME);
            let first = shown(&ui);
            ui.settle();
            // Without the wish it moves. Otherwise this test shows nothing.
            if (first == shown(&ui)) != reduced {
                wrong.push(what);
            }
        }
        assert!(wrong.is_empty(), "reduced {reduced}: {wrong:?}");
    }
}
