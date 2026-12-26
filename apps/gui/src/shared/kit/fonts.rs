//! Pretendard for text and Monoplex KR for code. Linux and WSL2 may have no Korean font at all,
//! and in Monoplex KR a Hangul character is as wide as two Latin ones.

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
