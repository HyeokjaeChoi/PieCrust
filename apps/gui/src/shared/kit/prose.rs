//! Markdown from the model.

use std::ops::Range;

use rune::{El, Tx};
use rune_kit::markdown::{Highlight, InputEdit, InputTransform};
use rune_kit::{Markdown, MarkdownStyle, MissingImage};
use rune_markdown::{Event, Options, Parser, Tag, TagEnd};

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
        .link_underline(k.fg.link);
    Markdown::new(source)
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
        .on_link_key(())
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

/// Where the joiners go: in the words that are shown, not in code, not in an address and not in
/// what is only syntax.
fn keep_words(source: &str) -> Vec<InputEdit> {
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut edits = Vec::new();
    // The letter that is shown just before, also over the marks of bold text or of code.
    let mut before = None;
    let mut in_code = false;
    for (event, range) in Parser::new_ext(source, options).into_offset_iter() {
        match event {
            Event::Text(_) if !in_code => join(source, range, &mut before, &mut edits),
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

/// The joiners inside `range`, and before it if the word began earlier.
fn join(source: &str, range: Range<usize>, before: &mut Option<char>, edits: &mut Vec<InputEdit>) {
    // From the start of the word, to see whether it is an address.
    let head = source.get(..range.start).unwrap_or_default();
    let mut letters = head.char_indices().rev();
    let space = letters.find(|(_, letter)| letter.is_whitespace());
    let word_start = space.map_or(0, |(at, space)| at + space.len_utf8());
    let Some(words) = source.get(word_start..range.end) else {
        return;
    };
    let mut at = word_start;
    for word in words.split_inclusive(char::is_whitespace) {
        // rune makes a link of it, which a joiner would break.
        let address = word.contains("://") || word.starts_with("www.");
        for letter in word.chars() {
            if at >= range.start {
                if !address && before.is_some_and(|before| joined(before, letter)) {
                    edits.push(InputEdit::insert(at, JOINER));
                }
                *before = Some(letter);
            }
            at += letter.len_utf8();
        }
    }
}

/// Whether rune may break between the two, and `keep-all` would not.
fn joined(before: char, after: char) -> bool {
    let hangul = |letter| matches!(letter, '가'..='힣' | 'ᄀ'..='ᇿ' | 'ㄱ'..='ㆎ');
    before.is_alphanumeric() && after.is_alphanumeric() && (hangul(before) || hangul(after))
}

#[cfg(test)]
mod tests {
    use super::{JOINER, keep_words};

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
