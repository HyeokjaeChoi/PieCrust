use std::sync::mpsc::sync_channel;
use std::thread;
use std::time::{Duration, Instant};

use super::*;

/// The text of each span, with what it is.
fn marked<'a>(lang: &str, code: &'a str) -> Vec<(&'a str, Ink)> {
    let spans = colour(of_tag(lang).unwrap(), code);
    let text = |range: Range<usize>| code.get(range).unwrap();
    spans
        .into_iter()
        .map(|(range, ink)| (text(range), ink))
        .collect()
}

#[test]
fn cp12_keyword_string_number_or_comment_of_code_is_left_plain() {
    let spans = marked("rs", "let name = \"값\"; // 설명\nreturn 42;");
    assert!(spans.contains(&("let", Ink::Keyword)), "{spans:?}");
    assert!(spans.contains(&("return", Ink::Keyword)), "{spans:?}");
    assert!(spans.contains(&("\"값\"", Ink::Literal)), "{spans:?}");
    assert!(spans.contains(&("42", Ink::Literal)), "{spans:?}");
    assert!(spans.contains(&("// 설명", Ink::Comment)), "{spans:?}");
}

#[test]
fn cp12_file_is_coloured_as_another_language() {
    let same = |path, tag| assert_eq!(of_path(path), of_tag(tag), "{path}");
    same("src/main.rs", "rust");
    same("a.b/app.test.tsx", "tsx");
    same("Dockerfile", "dockerfile");
    same("x.yml", "yaml");
    assert_eq!(of_path("notes.txt"), None);
    assert_eq!(of_path("LICENSE"), None);
    assert_eq!(of_tag("text"), None);
    assert_eq!(of_tag("no-such-language"), None);
}

#[test]
fn cp12_line_of_code_gets_the_colours_of_another_line() {
    let code = "a\n/* b\nc */ d";
    let spans = colour(of_tag("c").unwrap(), code);
    let second: Vec<_> = within(&spans, 2..6).collect();
    let third: Vec<_> = within(&spans, 7..13).collect();
    assert_eq!(second, [(0..4, Ink::Comment)]);
    assert_eq!(third, [(0..4, Ink::Comment)]);
    assert_eq!(within(&spans, 0..1).count(), 0);
}

#[test]
fn cp12_hostile_code_is_coloured_instead_of_left_plain() {
    let rust = of_tag("rs").unwrap();
    assert!(!colour(rust, "let a = 1;").is_empty());
    let long_line = format!("let a = \"{}\";", "x".repeat(MAX_LINE));
    let many_bytes = "let a = 1;\n".repeat(MAX_BYTES / 11 + 1);
    let control = "let a = 1; \u{1b}[31m";
    let c1_control = "let a = 1; \u{0085}x";
    let c1_csi = "let a = 1; \u{009b}31m";
    let no_text = String::from_utf8_lossy(b"let a = 1; \xff");
    for code in [
        &long_line,
        &many_bytes,
        control,
        c1_control,
        c1_csi,
        &no_text,
    ] {
        assert_eq!(colour(rust, code), [], "{:.40}", code);
        assert_eq!(*Colourer::default().get(rust, code).unwrap(), []);
    }
    let megabytes = "x".repeat(8 << 20);
    assert_eq!(*Colourer::default().get(rust, &megabytes).unwrap(), []);
}

/// Every language with what nests without end, and with what is opened and never closed.
fn hostile() -> impl Iterator<Item = String> {
    let opened = [
        "(",
        "[",
        "{",
        "<",
        "\"",
        "'",
        "`",
        "/*",
        "`${",
        "\"${",
        "#{",
        "${",
        "$(",
        "<a>",
        "<div {",
        "{{",
        "{%",
        "<!--",
        "if (a) {\n",
        "- ",
        "> ",
        "#if 1\n",
        "<<A\n",
        "r#\"",
        "({[<",
        "\\",
        "= ",
        "<%= ",
    ];
    let filled = |part: &str| {
        let mut code = String::new();
        let mut line = 0;
        while code.len() + part.len() < MAX_BYTES - 1 {
            code.push_str(part);
            line += part.len();
            if line + part.len() >= MAX_LINE {
                code.push('\n');
                line = 0;
            }
        }
        code
    };
    opened.into_iter().map(filled)
}

/// On a thread like the one that colours, where a lexer that goes too deep ends the process. The
/// slowest call of all of them is what the worker can be held up for.
#[test]
fn budget_hostile_code_holds_the_colours_up_or_ends_the_process() {
    let work = || {
        let mut slowest = (Duration::ZERO, "", String::new());
        for code in hostile() {
            for lang in Lang::all() {
                let start = Instant::now();
                colour(lang, &code);
                let took = start.elapsed();
                if took > slowest.0 {
                    slowest = (took, lang.name(), code.chars().take(8).collect());
                }
            }
        }
        slowest
    };
    let worker = thread::Builder::new().stack_size(STACK).spawn(work);
    let (took, lang, code) = worker.unwrap().join().unwrap();
    println!("slowest: {took:?}, {lang} on {code:?}");
    assert!(
        took < Duration::from_secs(1),
        "{took:?}: {lang} on {code:?}"
    );
}

#[test]
fn cp12_colours_never_come_from_the_thread() {
    let (woken, wake) = sync_channel(1);
    let colourer = Colourer::beside(move || woken.send(()).unwrap());
    let rust = of_tag("rs").unwrap();
    assert_eq!(colourer.get(rust, "let a = 1;"), None);
    // Asked once: the next frame does not ask again.
    assert_eq!(colourer.get(rust, "let a = 1;"), None);
    assert_eq!(colourer.came(), 0);
    wake.recv_timeout(Duration::from_secs(30)).unwrap();
    assert!(colourer.take());
    assert_eq!(colourer.came(), 1);
    let colours = colourer.get(rust, "let a = 1;").unwrap();
    assert_eq!(colours.first(), Some(&(0..3, Ink::Keyword)));
    assert!(wake.try_recv().is_err());
}

fn line(sign: char, old: u32, new: u32, text: &str) -> DiffLine<'_> {
    DiffLine {
        sign,
        old,
        new,
        text,
    }
}

#[test]
fn cp12_line_of_a_diff_is_coloured_without_the_lines_of_its_side() {
    let hunk = [
        line(' ', 1, 1, "/* 시작"),
        line('-', 2, 0, "old */ let a = 1;"),
        line('+', 0, 2, "new"),
        line('+', 0, 3, "*/ let b = 2;"),
    ];
    let mut diffed = Diffed::default();
    diffed.file(0, "a.rs", [hunk]);
    let colourer = Colourer::default();
    let of = |after, number, text| diffed.line(&colourer, (0, after, number), text).unwrap();
    // The comment goes on in each side for itself.
    assert_eq!(
        of(false, 2, "old */ let a = 1;").first(),
        Some(&(0..6, Ink::Comment))
    );
    assert_eq!(of(true, 2, "new"), [(0..3, Ink::Comment)]);
    assert_eq!(
        of(true, 3, "*/ let b = 2;").first(),
        Some(&(0..2, Ink::Comment))
    );
    assert!(of(true, 3, "*/ let b = 2;").contains(&(3..6, Ink::Keyword)));
    // A line that stays is the same from either side.
    assert_eq!(of(true, 1, "/* 시작"), of(false, 1, "/* 시작"));
    // Another text than the line has, and another file, get nothing rather than wrong colours.
    assert_eq!(of(true, 2, "newer"), []);
    assert_eq!(of(true, 9, "new"), []);
}

#[test]
fn cp12_big_file_of_a_diff_is_coloured_without_end() {
    let text = "let a = 1; //".to_owned() + &"x".repeat(3000);
    let numbered = |from: u32| (from..from + 40).map(|at| line('+', 0, at, &text));
    let mut diffed = Diffed::default();
    diffed.file(0, "a.rs", [numbered(1), numbered(41), numbered(81)]);
    let colourer = Colourer::default();
    let coloured = |number| {
        !diffed
            .line(&colourer, (0, true, number), &text)
            .unwrap()
            .is_empty()
    };
    assert!(coloured(1) && coloured(80));
    assert!(
        !coloured(81),
        "a third hunk of 120 KB goes past {MAX_BYTES}"
    );
}

#[test]
fn cp12_caught_lexer_panic_leaves_code_plain_and_keeps_worker_alive() {
    assert!(!is_lexing());
    let plain: Option<Spans> = caught(|| {
        assert!(is_lexing());
        panic!("simulated lexer trap");
    });
    assert!(plain.is_none());
    assert!(!is_lexing());

    let (woken, wake) = sync_channel(4);
    let colourer = Colourer::beside_with(
        move || {
            let _gone = woken.send(());
        },
        |_lang, code| {
            assert!(is_lexing());
            if code == "trap" {
                panic!("simulated worker lexer trap");
            }
            vec![(0..3, Ink::Keyword)]
        },
    );
    let rust = of_tag("rs").unwrap();
    assert_eq!(colourer.get(rust, "trap"), None);
    wake.recv_timeout(Duration::from_secs(30)).unwrap();
    assert!(colourer.take());
    assert_eq!(*colourer.get(rust, "trap").unwrap(), []);

    // Worker survived the trap and continues answering subsequent jobs.
    assert_eq!(colourer.get(rust, "let a = 1;"), None);
    wake.recv_timeout(Duration::from_secs(30)).unwrap();
    assert!(colourer.take());
    assert_eq!(
        *colourer.get(rust, "let a = 1;").unwrap(),
        [(0..3, Ink::Keyword)]
    );
}

#[test]
fn cp12_hostile_code_does_not_wake_worker() {
    let (woken, wake) = sync_channel(4);
    let colourer = Colourer::beside(move || {
        let _gone = woken.send(());
    });
    let rust = of_tag("rs").unwrap();
    let long_line = format!("let a = \"{}\";", "x".repeat(MAX_LINE));
    let many_bytes = "let a = 1;\n".repeat(MAX_BYTES / 11 + 1);
    let control = "let a = 1; \u{1b}[31m";
    let no_text = String::from_utf8_lossy(b"let a = 1; \xff");
    for code in [&long_line, &many_bytes, control, &no_text] {
        assert_eq!(*colourer.get(rust, code).unwrap(), []);
    }
    assert!(wake.try_recv().is_err());
    assert_eq!(colourer.came(), 0);
}
