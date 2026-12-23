use super::*;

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
    assert_eq!(ui.sent(), [Command::OpenSession("b".into())]);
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
    assert_eq!(ui.sent(), [Command::OpenSession("c".into())]);
    // The conversation comes back with the session.
    ui.update(Update::Attached {
        workspace: Text::new("~/work/parser"),
        session: Box::default(),
    });
    assert_eq!(inputs(&ui), ["메시지"]);
}

#[test]
fn cp12_gui_diff_shows_other_lines_than_git() {
    let mut ui = Ui::new(WIDE);
    ui.click("button", "바뀐 내용");
    assert_eq!(ui.sent(), [Command::ShowDiff]);
    assert!(ui.shows("바뀐 내용을 불러오는 중입니다"));
    ui.update(Update::Diff(Text::new(&fixtures::large_diff(2, 3))));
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

    ui.update(Update::Diff(Text::new("")));
    assert!(ui.shows("바뀐 것이 없습니다"));
}

#[test]
fn cp12_gui_window_of_some_size_hides_the_way_back() {
    for width in [480.0, 640.0, 799.0, 800.0, 1199.0, 1200.0, 3840.0] {
        let mut ui = Ui::after((width, 520.0), fixtures::short_session());
        ui.open_all();
        assert!(ui.shows("src/file0.rs"), "{width}");
        let covered = inputs(&ui).is_empty();
        assert_eq!(covered, width < 1200.0, "{width}");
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

/// Tab reaches every control, and each says in Korean what it is.
#[test]
fn cp12_gui_control_has_no_name_or_no_way_to_it_without_a_mouse() {
    let mut ui = Ui::after(WIDE, fixtures::short_session());
    ui.open_all();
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
        "세션 목록",
        "파서를 고쳐 줘, 실행 중, 5분 전",
        "도움말",
        "바뀐 내용",
        "대화 기록",
        "생각",
        "메시지",
        "보내기",
        "다시 읽기",
        "바뀐 줄",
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
        let mut events = fixtures::short_session();
        events.push(Event::Problem("안 됐습니다".into()));
        events.push(Event::Notice("알립니다".into()));
        for event in events {
            piecrust_core::step(&mut session, event);
        }
        let mut ui = Ui::with(WIDE, dark, session);
        ui.open_all();
        let elements = ui.window.elements();
        // Everything below, from the window up. Its tints are translucent.
        let ground = |path: &str| {
            let mut below: Vec<_> = elements
                .iter()
                .filter(|other| path == other.path || path.starts_with(&format!("{}/", other.path)))
                .collect();
            below.sort_by_key(|other| other.path.len());
            below
                .into_iter()
                .map(|other| other.fill)
                .reduce(over)
                .unwrap()
        };
        let (mut checked, mut faint) = (0, Vec::new());
        for element in elements.iter().filter(|element| element.text.is_some()) {
            let ratio = contrast(element.text_color.unwrap(), ground(&element.path));
            if ratio < 4.5 {
                faint.push((ratio, &element.path, &element.text));
            }
            checked += 1;
        }
        assert!(checked > 40);
        assert!(faint.is_empty(), "dark {dark}: {faint:#?}");
        // The frame of the input has its role too, and the border.
        let edges: Vec<f32> = elements
            .iter()
            .filter(|element| element.role == "textbox")
            .filter_map(|element| Some(contrast(element.border_color?, ground(&element.path))))
            .collect();
        assert!(
            !edges.is_empty() && edges.iter().all(|edge| *edge >= 3.0),
            "{edges:?}"
        );
    }
}

/// The input is the only one with this name. Its frame has the role too.
fn inputs(ui: &Ui) -> Vec<String> {
    let names = ui.names("textbox");
    names.into_iter().filter(|name| !name.is_empty()).collect()
}

fn over(below: Color, top: Color) -> Color {
    let mix = |below: f32, top_lane: f32| below + (top_lane - below) * top.a;
    Color {
        r: mix(below.r, top.r),
        g: mix(below.g, top.g),
        b: mix(below.b, top.b),
        a: 1.0,
    }
}

fn contrast(a: Color, b: Color) -> f32 {
    let luminance = |color: Color| 0.2126 * color.r + 0.7152 * color.g + 0.0722 * color.b;
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}
