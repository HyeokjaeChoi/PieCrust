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
    /// The session of a notification that was clicked, the first one until the window has seen it.
    clicked: (SyncSender<String>, Receiver<String>),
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
        let clicked = sync_channel(1);
        let inbox = Self {
            updates,
            waker,
            clicked,
        };
        (inbox, forward)
    }

    /// Takes the clicks on the notifications, on whatever thread the system hands them over.
    pub(crate) fn clicks(&self) -> impl Fn(String) + Send + Sync + 'static {
        let (clicked, waker) = (self.clicked.0.clone(), Arc::clone(&self.waker));
        move |session| {
            // The window has one already.
            drop(clicked.try_send(session));
            if let Some(waker) = waker.get() {
                waker();
            }
        }
    }

    /// Wakes the window, from whatever thread.
    pub(crate) fn wakes(&self) -> impl Fn() + Send + 'static {
        let waker = Arc::clone(&self.waker);
        move || {
            if let Some(waker) = waker.get() {
                waker();
            }
        }
    }

    pub(crate) fn take_click(&self) -> Option<String> {
        self.clicked.1.try_recv().ok()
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
