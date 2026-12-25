//! The two values that stand between a person's yes and an action. Both have private fields and
//! no `Clone`, so this file is all there is to read about who can make one.

use super::{Answer, RequestId};

/// A person's yes to one request. The start that it allows uses it up.
#[derive(Debug)]
pub(super) struct Grant(());

impl Grant {
    pub(super) fn given_by(answer: Answer) -> Option<Self> {
        match answer {
            Answer::Approve => Some(Self(())),
            Answer::Deny => None,
        }
    }
}

/// Permission to do one thing once: exactly this value, approved under this ID, and reported to
/// have its intent on the disk. A function that acts outside the sandbox has to take one of these
/// by value. Nothing makes it do so but whoever writes and reviews it, and a caller of
/// [`step`](super::step) that sends false events gets one for them.
#[derive(Debug, PartialEq, Eq)]
#[must_use]
pub struct Approved<T> {
    id: RequestId,
    value: T,
}

impl<T> Approved<T> {
    pub(super) fn new(_used_up: Grant, id: RequestId, value: T) -> Self {
        Self { id, value }
    }

    /// Under which it was approved. To look at this and at the value uses up nothing.
    pub fn id(&self) -> RequestId {
        self.id
    }

    pub fn value(&self) -> &T {
        &self.value
    }

    /// Uses up the permission. The ID is for the report, [`ActionFinished`].
    ///
    /// [`ActionFinished`]: super::Event::ActionFinished
    pub fn into_parts(self) -> (RequestId, T) {
        (self.id, self.value)
    }
}
