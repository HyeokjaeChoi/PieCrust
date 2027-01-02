//! NanumHuman for text and Monoplex KR for code. Linux and WSL2 may have no Korean font at all,
//! and in Monoplex KR a Hangul character is as wide as two Latin ones. NanumHuman has neither the
//! signs of the keys (⌘ ⇧) nor `�` nor the rare Hangul syllables, which Monoplex KR has.

use std::collections::BTreeMap;

use rune_font::{Cmap, FontRef, GlyphScratch, OutlineSink};

pub(crate) const FILES: &[&[u8]] = &[
    include_bytes!("../../../fonts/NanumHumanRegular.otf"),
    include_bytes!("../../../fonts/NanumHumanBold.otf"),
    include_bytes!("../../../fonts/MonoplexKR-Text.ttf"),
];

/// Text and code, as CSS lists.
pub(crate) const FAMILIES: (&str, &str) = (
    "NanumHuman OTF, Monoplex KR",
    "Monoplex KR, ui-monospace, monospace, NanumHuman OTF",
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
        outlined(font, cmap, sign) == Some(true)
    };
    fonts
        .split_last()
        .is_some_and(|(code, text)| has(code) || text.iter().all(has))
}

/// Whether the font has an outline for it. `None` if it does not say that it has it at all.
fn outlined(font: &FontRef<'_>, cmap: &Cmap<'_>, sign: char) -> Option<bool> {
    let glyph = cmap.map(sign).filter(|glyph| glyph.0 != 0)?;
    let drawn = font.outline_glyph(glyph, &[], &mut GlyphScratch::default(), &mut Nowhere);
    Some(drawn.is_ok_and(|drawn| drawn.bbox.is_some()))
}

/// What a file says that it has and does not draw. No other font is asked for it, so it is a gap in
/// a text.
#[cfg(test)]
pub(crate) fn gaps() -> Vec<char> {
    let fonts = FILES.iter().map(|file| {
        let font = FontRef::from_data(file).unwrap();
        (font, font.cmap().unwrap())
    });
    let fonts: Vec<_> = fonts.collect();
    let signs = '\0'..=char::MAX;
    let signs = signs.filter(|sign| !sign.is_whitespace() && !sign.is_control());
    let is_gap = |sign: &char| {
        fonts
            .iter()
            .any(|(font, cmap)| outlined(font, cmap, *sign) == Some(false))
    };
    signs.filter(is_gap).collect()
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
