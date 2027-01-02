//! Markdown from the model.

use std::ops::Range;

use rune::{El, Tx};
use rune_kit::markdown::{Highlight, InputEdit, InputTransform};
use rune_kit::{Markdown, MarkdownStyle, MissingImage};
use rune_markdown::{Event, Options, Parser, Tag, TagEnd};

use super::code;
use super::theme::{self, Kit};

/// rune breaks a line between any two Hangul syllables and has no `word-break: keep-all`. A word
/// joiner between the letters of a word keeps it whole. [`copies_words`] takes them out again.
const JOINER: &str = "\u{2060}";

/// Draws `source` so that it reaches nothing by itself: a picture is only its alternative text,
/// HTML is text, and a link only calls `link`. The places in `found` are marked, and the one that
/// the user is at gets the key `here`.
pub(crate) fn prose<S: 'static>(
    k: &Kit,
    key: &str,
    source: &str,
    grows: bool,
    found: Vec<(Range<usize>, bool)>,
    here: &str,
    link: impl Fn(&mut S, &str, &mut Tx) + 'static,
) -> El {
    let found = found.into_iter().map(|(range, is_here)| {
        let mark = Highlight::new().current_match(is_here);
        (range, if is_here { mark.key(here) } else { mark })
    });
    let style = MarkdownStyle::from_kit(k)
        .body_font(theme::BODY)
        .inline_code_bg(k.bg.neutral_weak.rest)
        // Mono looks larger and heavier than the words around it at their size.
        .inline_code_font(0.85, 400.0)
        .link_underline(k.fg.link);
    let words = Markdown::new(source)
        .key(key)
        .style(style)
        // The ranges of `found` and of the parser stay those of the source.
        .input_transform(InputTransform::new(keep_words))
        .highlights(found)
        .streaming(grows)
        // The text itself is the news. Nothing else moves while it arrives.
        .streaming_motion(false)
        .windowed(true)
        .selectable(true)
        .html_as_text(true)
        .wrap_code(true)
        .wrap_anywhere(true)
        .missing_image(MissingImage::AltText)
        // Its menu would open the address without asking.
        .link_menu(false)
        .on_link_tx(link)
        .on_link_key(());
    // While it grows, each new part of a block would be plain for a frame.
    let words = if grows {
        words
    } else {
        words.highlighter(code::highlighter(k))
    };
    words
        .build(k)
        // A part of the whole conversation, so that a selection goes on into the next message.
        .selection_group(false)
        .w_full()
}

/// What is selected in this part is copied as it was written, without the joiners. Plain text
/// only: rune writes the other form from what it drew.
pub(crate) fn copies_words(conversation: El) -> El {
    conversation
        .selection_copy(|selection| Some(selection.text().replace(JOINER, "")))
        .selection_copy_html(|_| None)
}

fn options() -> Options {
    Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS
}

/// The words without the marks of inline code, and where the code is in them. Everything else of
/// Markdown stays as it was written.
pub(crate) fn unmarked(source: &str) -> (String, Vec<Range<usize>>) {
    let (mut words, mut code, mut next) = (String::new(), Vec::new(), 0);
    for (event, range) in Parser::new_ext(source, options()).into_offset_iter() {
        if let Event::Code(part) = event {
            words.push_str(source.get(next..range.start).unwrap_or_default());
            code.push(words.len()..words.len() + part.len());
            words.push_str(&part);
            next = range.end;
        }
    }
    words.push_str(source.get(next..).unwrap_or_default());
    (words, code)
}

/// Where the joiners go: in the words that are shown, not in code, not in an address and not in
/// what is only syntax.
fn keep_words(source: &str) -> Vec<InputEdit> {
    let mut edits = Vec::new();
    // The words are found once: a long one may come as thousands of pieces of text.
    let words = words(source);
    // The letter that is shown just before, also over the marks of bold text or of code.
    let mut before = None;
    let mut in_code = false;
    for (event, range) in Parser::new_ext(source, options()).into_offset_iter() {
        match event {
            Event::Text(_) if !in_code => {
                let at = range.start;
                join(part(source, range), at, &words, &mut before, &mut edits);
            }
            Event::Code(code) => before = code.chars().next_back(),
            Event::Start(Tag::Emphasis | Tag::Strong | Tag::Strikethrough | Tag::Link { .. })
            | Event::End(
                TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link,
            ) => {}
            Event::Start(Tag::CodeBlock(_)) => (in_code, before) = (true, None),
            Event::End(TagEnd::CodeBlock) => in_code = false,
            _ => before = None,
        }
    }
    edits
}

/// A line of the conversation holds about 48 Hangul letters. A word of more than this is broken
/// inside as it is, and joiners in it would only cost: each is one more run to draw.
const LONGEST_WORD: usize = 64;

/// The words of `source`: where each starts, and from which end on a piece of it gets no joiners,
/// because the word is then too long or is seen to be an address, which rune makes a link of and a
/// joiner would break.
fn words(source: &str) -> Vec<(usize, usize)> {
    let mut at = 0;
    part(source, 0..source.len())
        .split_inclusive(char::is_whitespace)
        .map(|word| {
            let www = word.starts_with("www.").then_some(4);
            let scheme = word.find("://").map(|found| found + 3);
            let over = word.trim_end().char_indices().nth(LONGEST_WORD);
            let long = over.map(|(found, _)| found + 1);
            let kept = www.into_iter().chain(scheme).chain(long).min();
            let start = at;
            at += word.len();
            (start, kept.map_or(usize::MAX, |kept| start + kept))
        })
        .collect()
}

/// The joiners in the piece of text `shown`, which is at `at` in the source.
fn join(
    shown: &str,
    at: usize,
    words: &[(usize, usize)],
    before: &mut Option<char>,
    edits: &mut Vec<InputEdit>,
) {
    let end = at + shown.len();
    // The word that the piece starts in.
    let mut next = words
        .partition_point(|&(start, _)| start <= at)
        .saturating_sub(1);
    let mut unjoined = false;
    for (offset, letter) in shown.char_indices() {
        let here = at + offset;
        while let Some(&(start, from)) = words.get(next)
            && start <= here
        {
            unjoined = from <= end;
            next += 1;
        }
        if !unjoined && before.is_some_and(|before| joined(before, letter)) {
            edits.push(InputEdit::insert(here, JOINER));
        }
        *before = Some(letter);
    }
}

/// Every read of the source by the joiners goes through here, and a test counts them.
fn part(source: &str, range: Range<usize>) -> &str {
    let part = source.get(range).unwrap_or_default();
    #[cfg(test)]
    tests::READ.set(tests::READ.get() + part.len());
    part
}

/// Whether rune may break between the two, and `keep-all` would not.
fn joined(before: char, after: char) -> bool {
    let hangul = |letter| matches!(letter, '가'..='힣' | 'ᄀ'..='ᇿ' | 'ㄱ'..='ㆎ');
    before.is_alphanumeric() && after.is_alphanumeric() && (hangul(before) || hangul(after))
}

#[cfg(test)]
mod tests {
    use super::{JOINER, LONGEST_WORD, keep_words, unmarked};

    thread_local! {
        /// The bytes of the source that the joiners have read.
        pub(super) static READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// Not in seconds. Each joiner is one more run for rune to draw, and a line of 20,000
    /// letters without a space took 300 ms a frame with them, and 26 ms without.
    #[test]
    fn budget_gui_line_without_spaces_takes_a_joiner_between_all_letters() {
        assert_eq!(keep_words(&"가".repeat(20_000)).len(), 0);
        // A word that can still fit a line is kept whole.
        assert_eq!(
            keep_words(&"가".repeat(LONGEST_WORD)).len(),
            LONGEST_WORD - 1
        );
        assert_eq!(keep_words(&"가".repeat(LONGEST_WORD + 1)).len(), 0);
        let three = format!("{0} {0}\n{0}", "가".repeat(LONGEST_WORD));
        assert_eq!(keep_words(&three).len(), 3 * (LONGEST_WORD - 1));
    }

    #[test]
    fn cp12_gui_inline_code_keeps_its_marks_or_loses_other_words() {
        for (source, words, code) in [
            (
                "테스트는 `cargo test`로",
                "테스트는 cargo test로",
                vec!["cargo test"],
            ),
            ("``a`b`` *c* [d](e)", "a`b *c* [d](e)", vec!["a`b"]),
            ("1. `가`\n2. `나`", "1. 가\n2. 나", vec!["가", "나"]),
            // No code for the conversation either.
            ("하나뿐인 ` 표", "하나뿐인 ` 표", vec![]),
            ("```\n`x`\n```", "```\n`x`\n```", vec![]),
        ] {
            let (shown, at) = unmarked(source);
            assert_eq!(shown, words, "{source:?}");
            let parts: Vec<&str> = at.into_iter().map(|at| shown.get(at).unwrap()).collect();
            assert_eq!(parts, code, "{source:?}");
        }
    }

    /// Not in seconds. `[` is a piece of text by itself, and 50,000 of them took five seconds.
    #[test]
    fn budget_gui_word_of_many_pieces_is_read_again_for_each() {
        let source = "[".repeat(10_000);
        keep_words(&source);
        let read = READ.get();
        assert!(
            read <= 2 * source.len(),
            "{read} bytes for {}",
            source.len()
        );
    }

    /// With a `·` where the line must not break.
    fn marked(source: &str) -> String {
        let mut marked = source.to_owned();
        for edit in keep_words(source).iter().rev() {
            assert_eq!(edit.replacement, JOINER);
            marked.insert(edit.range.start, '·');
        }
        marked
    }

    #[test]
    fn cp12_gui_korean_word_breaks_in_the_middle_or_code_is_changed() {
        for (source, expected) in [
            ("파서를 고칩니다. ok", "파·서·를 고·칩·니·다. ok"),
            ("API를 2번", "API·를 2·번"),
            ("`foo`를 **중요**합니다", "`foo`·를 **중·요**·합·니·다"),
            ("이것은**강조**", "이·것·은**·강·조**"),
            (
                "`한글코드`\n\n```\n한글코드\n```\n\n    들여쓴코드",
                "`한글코드`\n\n```\n한글코드\n```\n\n    들여쓴코드",
            ),
            (
                "[문서](https://a.example/한글) www.한글.kr 참고",
                "[문·서](https://a.example/한글) www.한글.kr 참·고",
            ),
            ("| 이름 |\n|---|\n| 값 |", "| 이·름 |\n|---|\n| 값 |"),
            // Another line or another block is another word.
            ("가\n나\n\n- 다\n- 라", "가\n나\n\n- 다\n- 라"),
        ] {
            assert_eq!(marked(source), expected, "{source:?}");
        }
    }
}
