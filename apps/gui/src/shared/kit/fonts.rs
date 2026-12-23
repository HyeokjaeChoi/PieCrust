//! NanumSquareRound for text and D2Coding for code. Linux and WSL2 may have no Korean font at all,
//! and in D2Coding a Hangul character is as wide as two Latin ones.

pub(crate) const FILES: &[&[u8]] = &[
    include_bytes!("../../../fonts/NanumSquareRoundOTFR.otf"),
    include_bytes!("../../../fonts/NanumSquareRoundOTFB.otf"),
    include_bytes!("../../../fonts/D2Coding.ttf"),
];

/// Text and code, as CSS lists.
pub(crate) const FAMILIES: (&str, &str) = (
    "NanumSquareRoundOTF",
    "D2Coding, ui-monospace, monospace, NanumSquareRoundOTF",
);
