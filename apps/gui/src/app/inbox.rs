//! Updates arrive on a channel, and the window sleeps until somebody wakes it. A thread waits for
//! them in its place.

use std::sync::mpsc::{Receiver, sync_channel};
use std::thread;

use crate::shared::kit::Waker;
use crate::shared::link::Update;

/// Updates that wait for the next frame. The thread, and after it the session process, wait when
/// the window is behind.
const WAITING: usize = 256;

pub(crate) enum Inbox {
    /// Before the window is there.
    Closed(Receiver<Update>),
    /// Nothing in place of an update: the connection is lost.
    Open(Receiver<Option<Update>>),
    Lost,
}

impl Inbox {
    pub(crate) fn new(updates: Receiver<Update>) -> Self {
        Self::Closed(updates)
    }

    pub(crate) fn open(&mut self, waker: Waker) {
        if !matches!(self, Self::Closed(_)) {
            return;
        }
        let Self::Closed(updates) = std::mem::replace(self, Self::Lost) else {
            return;
        };
        let (forward, inbox) = sync_channel(WAITING);
        *self = Self::Open(inbox);
        thread::spawn(move || {
            loop {
                let update = updates.recv().ok();
                let lost = update.is_none();
                // The window is gone.
                if forward.send(update).is_err() {
                    return;
                }
                waker();
                if lost {
                    return;
                }
            }
        });
    }

    /// The next update, or nothing in its place if there will be no more.
    pub(crate) fn next(&mut self) -> Option<Option<Update>> {
        let Self::Open(inbox) = self else {
            return None;
        };
        let next = inbox.try_recv().ok()?;
        if next.is_none() {
            *self = Self::Lost;
        }
        Some(next)
    }
}
