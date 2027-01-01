//! Reads of attached files that wait until the test lets them go on, in place of a sleep that
//! hopes.

use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use piecrust_client::attach::{Folders, ReadFile, pick};

/// The reads that have begun, in their order.
pub struct HeldReads(Receiver<(String, SyncSender<()>)>);

impl HeldReads {
    /// The way to read, and the hold on each read.
    pub fn new() -> (ReadFile, Self) {
        let (begins, began) = sync_channel::<(String, SyncSender<()>)>(64);
        let begins = Mutex::new(begins);
        let read = move |path: &Path, folders: &Folders, _: &AtomicBool| {
            let (lets, waits) = sync_channel::<()>(1);
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let begins = begins
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            // Nobody holds it any more: it goes on.
            begins.send((name.into_owned(), lets)).ok();
            waits.recv().ok();
            pick(path, folders)
        };
        (Arc::new(read), Self(began))
    }

    /// Waits for the next read to begin, which is to be of `name`. It goes on when what comes
    /// back is dropped or sent to. `None` if it does not begin.
    pub fn begins(&self, name: &str) -> Option<SyncSender<()>> {
        let (began, lets) = self.0.recv_timeout(Duration::from_secs(30)).ok()?;
        (began == name).then_some(lets)
    }
}
