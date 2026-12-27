//! Where the status that a panel shows comes from.

/// A panel shows [`words`](Self::words) or [`label`](Self::label) with everything that it shows as the state of something.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The session process knows it by itself, whatever runs in the sandbox.
    Outside,
    /// Something in the sandbox said so, and code there can say anything. Nothing is allowed, and
    /// nothing is called safe or done, because of it.
    Inside,
}

impl Source {
    /// Where there is no room for [`words`](Self::words).
    pub fn label(self) -> &'static str {
        match self {
            Self::Outside => "샌드박스 밖에서 확인",
            Self::Inside => "샌드박스 안의 내용",
        }
    }

    pub fn words(self) -> &'static str {
        match self {
            Self::Outside => "PieCrust가 샌드박스 밖에서 확인한 내용입니다.",
            Self::Inside => "샌드박스 안에서 온 내용입니다. 승인할 때는 믿지 마세요.",
        }
    }
}

/// What a panel shows as the state of something. The type says where all of it comes from, so what
/// would mix the two is two types, and two sections of the panel.
pub trait Sourced {
    const SOURCE: Source;
}
