//! Colours for code. `piecrust-colour` says what a span is and this says which colour that is here,
//! for what rune draws code with. They stay muted: what was added and removed is told by the
//! ground of a line, and code must not be louder than that.

use std::ops::Range;
use std::rc::Rc;

use piecrust_colour::{Colourer, DiffLine, Diffed, Ink, here, of_tag};
use rune::Color;
use rune_kit::diff::{
    DiffHighlightProvider, FileDiff, LineKind, LineRef, ProvidedHighlights, Side,
};
use rune_kit::syntax::{Highlighter, Paint, Syntax, SyntaxTheme};

use super::theme::Kit;

pub(crate) const INKS: [Ink; 3] = [Ink::Keyword, Ink::Literal, Ink::Comment];

/// A muted violet, a muted ochre and the grey of quieter words.
pub(crate) fn ink(k: &Kit, ink: Ink) -> Color {
    let one = |light: u32, night: u32| Color::srgb(if k.dark { night } else { light });
    match ink {
        Ink::Keyword => one(0x524C78, 0xBFB9E8),
        Ink::Literal => one(0x654B1C, 0xD6C09A),
        // Not the quietest grey: a comment may stand on a word that was changed.
        Ink::Comment => k.fg.muted,
    }
}

fn kind(ink: Ink) -> Syntax {
    match ink {
        Ink::Keyword => Syntax::Keyword,
        Ink::Literal => Syntax::String,
        Ink::Comment => Syntax::Comment,
    }
}

/// For the diff, which takes the kinds of [`Diffed`] by way of this.
pub(crate) fn syntax_theme(k: &Kit) -> SyntaxTheme {
    INKS.into_iter()
        .fold(SyntaxTheme::from_kit(k), |theme, one| {
            theme.with(kind(one), ink(k, one))
        })
}

fn valid_spans<T>(
    code: &str,
    spans: impl IntoIterator<Item = (Range<usize>, Ink)>,
    mut paint: impl FnMut(Ink) -> Option<T>,
) -> Vec<(Range<usize>, T)> {
    spans
        .into_iter()
        .filter_map(|(range, of)| {
            if range.is_empty() || code.get(range.clone()).is_none() {
                return None;
            }
            Some((range, paint(of)?))
        })
        .collect()
}

/// For the code blocks of a document. A block that has no colours yet is plain.
pub(crate) fn highlighter(k: &Kit) -> Highlighter {
    let inks = INKS.map(|one| (one, ink(k, one)));
    let colourer = here();
    // rune keeps what a highlighter said, so what comes later is another one.
    let came = (colourer.came(), k.dark);
    Highlighter::new(move |tag, code| {
        let lang = tag.and_then(of_tag);
        let Some(spans) = lang.and_then(|lang| colourer.get(lang, code)) else {
            return Vec::new();
        };
        let paint = |of| inks.iter().find(|(one, _)| *one == of).map(|(_, c)| *c);
        valid_spans(code, spans.iter().cloned(), |of| {
            paint(of).map(Paint::Color)
        })
    })
    .key(came)
}

struct Provider {
    diffed: Diffed,
    colourer: Rc<Colourer>,
}

impl DiffHighlightProvider for Provider {
    fn line_version(&self, _file: usize, _at: LineRef) -> u64 {
        self.colourer.came()
    }

    fn line_highlights(&self, file: usize, at: LineRef, text: &str) -> ProvidedHighlights {
        let line = (file, at.side == Side::New, at.line);
        let spans = self.diffed.line(&self.colourer, line, text);
        let pending = spans.is_none();
        let runs = spans.unwrap_or_default().into_iter();
        ProvidedHighlights {
            runs: valid_spans(text, runs, |of| Some(Paint::Kind(kind(of)))),
            pending,
        }
    }
}

/// The colours of these files, for [`DiffState::set_highlight_provider`](rune_kit::diff::DiffState).
pub(crate) fn diff_colours(files: &[FileDiff]) -> Rc<dyn DiffHighlightProvider> {
    let mut diffed = Diffed::default();
    for (at, file) in files.iter().enumerate() {
        let path = file.new_path.as_deref().or(file.old_path.as_deref());
        let hunks = file.hunks.iter().map(|hunk| {
            hunk.lines.iter().map(|line| DiffLine {
                sign: match line.kind {
                    LineKind::Added => '+',
                    LineKind::Removed => '-',
                    _ => ' ',
                },
                old: line.number(Side::Old).unwrap_or_default(),
                new: line.number(Side::New).unwrap_or_default(),
                text: &line.text,
            })
        });
        diffed.file(at, path.unwrap_or_default(), hunks);
    }
    Rc::new(Provider {
        diffed,
        colourer: here(),
    })
}

#[cfg(test)]
mod tests {
    use rune_kit::KitEnv;
    use rune_kit::diff::parse;

    use super::super::theme::build;
    use super::*;

    const DIFF: &str = "diff --git a/a.rs b/a.rs\nindex 1111111..2222222 100644\n\
        --- a/a.rs\n+++ b/a.rs\n\
        @@ -1,2 +1,2 @@\n let kept = 1;\n-let gone = 2;\n+let come = \"3\";\n";

    /// As rune computes it: between two colours in OKLab.
    fn tint(base: Color, hue: Color, amount: f32) -> Color {
        let [a, b] = [base.to_oklab(), hue.to_oklab()];
        Color::from_oklab([0, 1, 2, 3].map(|i| a[i] + (b[i] - a[i]) * amount))
    }

    fn contrast(a: Color, b: Color) -> f32 {
        let luminance = |color: Color| 0.2126 * color.r + 0.7152 * color.g + 0.0722 * color.b;
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    fn chroma(color: Color) -> f32 {
        let [_, a, b, _] = color.to_oklab();
        a.hypot(b)
    }

    #[test]
    fn cp12_gui_code_cannot_be_read_or_is_louder_than_what_was_added_and_removed() {
        for dark in [false, true] {
            let k = build(&KitEnv::new(dark));
            let paper = k.bg.default.rest;
            let mut grounds = vec![
                paper,
                k.bg.basement.rest,
                k.bg.neutral_weak.rest,
                k.bg.neutral_weak.hover,
                k.bg.neutral_weak.pressed,
                k.bg.positive_weak,
                k.bg.critical_weak,
            ];
            // A changed line and a changed word in it, as rune tints them at most.
            let (line, word) = if dark { (0.13, 0.32) } else { (0.1, 0.27) };
            for hue in [k.fg.positive, k.fg.critical] {
                grounds.extend([tint(paper, hue, line), tint(paper, hue, word)]);
            }
            for one in INKS {
                let ink = ink(&k, one);
                for (nth, ground) in grounds.iter().enumerate() {
                    let ratio = contrast(ink, *ground);
                    assert!(ratio >= 4.5, "dark {dark} {one:?} on ground {nth}: {ratio}");
                }
                let signal = chroma(k.fg.positive).min(chroma(k.fg.critical));
                assert!(chroma(ink) < signal, "dark {dark} {one:?}");
            }
        }
    }

    #[test]
    fn cp12_gui_code_of_a_diff_or_a_block_is_left_plain() {
        let colours = diff_colours(&parse(DIFF));
        let kinds = |side, line, text: &'static str| {
            let found = colours.line_highlights(0, LineRef::new(side, line), text);
            assert!(!found.pending);
            found
                .runs
                .into_iter()
                .map(|(range, paint)| (text.get(range), paint))
        };
        let keyword = (Some("let"), Paint::Kind(Syntax::Keyword));
        assert!(kinds(Side::New, 1, "let kept = 1;").any(|run| run == keyword));
        assert!(kinds(Side::Old, 2, "let gone = 2;").any(|run| run == keyword));
        let string = (Some("\"3\""), Paint::Kind(Syntax::String));
        assert!(kinds(Side::New, 2, "let come = \"3\";").any(|run| run == string));

        let k = build(&KitEnv::new(false));
        let block = highlighter(&k);
        let found = block.highlight(Some("rust"), "let a = 1;");
        assert_eq!(
            found.first(),
            Some(&(0..3, Paint::Color(ink(&k, Ink::Keyword))))
        );
        assert!(block.highlight(Some("text"), "let a = 1;").is_empty());
        assert!(block.highlight(None, "let a = 1;").is_empty());
    }

    #[test]
    fn cp12_gui_rejects_invalid_or_mid_utf8_colour_ranges() {
        let code = "let 값 = 1;";
        let (hi, lo) = (5, 3);
        let bad = [
            (0..0, Ink::Keyword),
            (hi..lo, Ink::Keyword),
            (4..6, Ink::Literal), // inside 3-byte UTF-8 '값' (bytes 4..7)
            (0..99, Ink::Comment),
            (0..3, Ink::Keyword),
            (4..7, Ink::Literal),
        ];
        let kept = valid_spans(code, bad, |of| Some(kind(of)));
        assert_eq!(kept, vec![(0..3, Syntax::Keyword), (4..7, Syntax::String)]);
    }
}
