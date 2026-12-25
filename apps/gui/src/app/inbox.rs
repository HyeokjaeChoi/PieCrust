//! Updates arrive on a channel, and the window sleeps until somebody wakes it. A thread for each
//! link waits for them in its place.

use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, OnceLock};
use std::thread;

use piecrust_client::{Commands, Link, Update};

use crate::shared::kit::Waker;

/// Updates that wait for the next frame. The thread, and after it the session process, wait when
/// the window is behind.
const WAITING: usize = 256;

pub(crate) struct Inbox {
    /// Nothing in place of an update: the link has ended.
    pub(crate) updates: Receiver<Option<Update>>,
    /// Comes with the window.
    waker: Arc<OnceLock<Waker>>,
}

impl Inbox {
    pub(crate) fn new() -> (Self, Forward) {
        let (forward, updates) = sync_channel(WAITING);
        Self::of(forward, updates)
    }

    pub(crate) fn of(
        forward: SyncSender<Option<Update>>,
        updates: Receiver<Option<Update>>,
    ) -> (Self, Forward) {
        let waker = Arc::default();
        let forward = Forward {
            updates: forward,
            waker: Arc::clone(&waker),
        };
        (Self { updates, waker }, forward)
    }

    pub(crate) fn open(&self, waker: Waker) {
        let waker = self.waker.get_or_init(|| waker);
        // What came before nobody has heard of.
        waker();
    }
}

/// The other end of an [`Inbox`].
#[derive(Clone)]
pub(crate) struct Forward {
    updates: SyncSender<Option<Update>>,
    waker: Arc<OnceLock<Waker>>,
}

impl Forward {
    /// Passes on what the link brings, until it ends.
    /// `lives` goes with it.
    pub(crate) fn follow(&self, link: Link, lives: SyncSender<()>) -> Commands {
        let Link { updates, commands } = link;
        let forward = self.clone();
        thread::spawn(move || {
            let _lives = lives;
            loop {
                let update = updates.recv().ok();
                let lost = update.is_none();
                let gone = forward.updates.send(update).is_err();
                if let Some(waker) = forward.waker.get() {
                    waker();
                }
                if gone {
                    // The link still writes the last commands, for as long as somebody listens.
                    updates.iter().for_each(drop);
                }
                if gone || lost {
                    return;
                }
            }
        });
        commands
    }
}
