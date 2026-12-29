//! Pretendard for text and Monoplex KR for code. Linux and WSL2 may have no Korean font at all,
//! and in Monoplex KR a Hangul character is as wide as two Latin ones.

use std::collections::BTreeMap;

use rune_font::{Cmap, FontRef, GlyphScratch, OutlineSink};

pub(crate) const FILES: &[&[u8]] = &[
    include_bytes!("../../../fonts/Pretendard-Regular.otf"),
    include_bytes!("../../../fonts/Pretendard-Medium.otf"),
    include_bytes!("../../../fonts/Pretendard-SemiBold.otf"),
    include_bytes!("../../../fonts/MonoplexKR-Text.ttf"),
];

/// Text and code, as CSS lists.
pub(crate) const FAMILIES: (&str, &str) = (
    "Pretendard",
    "Monoplex KR, ui-monospace, monospace, Pretendard",
);

/// The characters of a text that our own files do not draw, in order, each as often as it is
/// there. Another font of the system may draw them. On Linux and WSL2 there may be none, and then
/// each is the same empty box.
pub(crate) fn not_ours(text: &str) -> Vec<char> {
    // Most of what is shown is ASCII, and that is in every font.
    if text.is_ascii() {
        return Vec::new();
    }
    let fonts = FILES.iter().map(|file| {
        let font = FontRef::from_data(file).ok()?;
        Some((font, font.cmap().ok()?))
    });
    let fonts: Vec<_> = fonts.collect();
    let mut known = BTreeMap::new();
    let missing = text.chars().filter(|&sign| {
        !(sign.is_whitespace() || *known.entry(sign).or_insert_with(|| draws(&fonts, sign)))
    });
    missing.collect()
}

/// The last file is for code and stands alone. Text needs all the others: it has their weights.
fn draws(fonts: &[Option<(FontRef<'_>, Cmap<'_>)>], sign: char) -> bool {
    let has = |font: &Option<(FontRef<'_>, Cmap<'_>)>| {
        let Some((font, cmap)) = font else {
            return false;
        };
        // One that is there and has no outline is as good as none.
        cmap.map(sign).is_some_and(|glyph| {
            let scratch = &mut GlyphScratch::default();
            let drawn = font.outline_glyph(glyph, &[], scratch, &mut Nowhere);
            glyph.0 != 0 && drawn.is_ok_and(|drawn| drawn.bbox.is_some())
        })
    };
    fonts
        .split_last()
        .is_some_and(|(code, text)| has(code) || text.iter().all(has))
}

/// Whether there is an outline is all that counts.
struct Nowhere;

impl OutlineSink for Nowhere {
    fn move_to(&mut self, _: f32, _: f32) {}
    fn line_to(&mut self, _: f32, _: f32) {}
    fn quad_to(&mut self, _: f32, _: f32, _: f32, _: f32) {}
    fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32) {}
    fn close(&mut self) {}
}
