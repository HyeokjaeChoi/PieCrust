//! Pretendard for text, because Linux and WSL2 may have no Korean font at all. Code uses the
//! system's fixed-width font and falls back to Pretendard for Korean.

pub(crate) const FILES: &[&[u8]] = &[
    include_bytes!("../../../fonts/Pretendard-Regular.otf"),
    include_bytes!("../../../fonts/Pretendard-SemiBold.otf"),
];

/// Text and code, as CSS lists.
pub(crate) const FAMILIES: (&str, &str) = ("Pretendard", "ui-monospace, monospace, Pretendard");
