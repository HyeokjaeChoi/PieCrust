//! Looking at the disk where the editor or the model says.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::sync_channel;
use std::thread;
use std::time::Duration;

/// How long the disk may take. Meanwhile nothing else is heard.
const LIMIT: Duration = Duration::from_secs(3);
/// Looks that may hang at once. After those the answer is `None` at once.
const MOST_STUCK: usize = 8;

/// What this gives, or `None` if it takes too long: a path may lead to a network that does not
/// answer, and nothing can take such a look back.
pub(crate) fn within<T: Send + 'static>(look: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    static LOOKS: AtomicUsize = AtomicUsize::new(0);
    if LOOKS.fetch_add(1, Ordering::Relaxed) >= MOST_STUCK {
        LOOKS.fetch_sub(1, Ordering::Relaxed);
        return None;
    }
    let (tell, told) = sync_channel(1);
    thread::spawn(move || {
        let seen = look();
        LOOKS.fetch_sub(1, Ordering::Relaxed);
        drop(tell.send(seen));
    });
    told.recv_timeout(LIMIT).ok()
}

/// Runs this while no other look at the disk gets an answer.
#[cfg(all(test, unix))]
pub(crate) fn while_stuck(then: impl FnOnce()) {
    let ends: Vec<_> = (0..MOST_STUCK)
        .map(|_| {
            let (end, ends) = sync_channel::<()>(1);
            let (begin, begun) = sync_channel(1);
            thread::spawn(move || within(move || begin.send(()).is_ok() && ends.recv().is_ok()));
            assert!(begun.recv().is_ok(), "there was no room for it");
            end
        })
        .collect();
    then();
    drop(ends);
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    #[test]
    fn cp28_place_that_does_not_answer_holds_the_editor() {
        assert_eq!(within(|| 7), Some(7));
        let (hold, held) = sync_channel::<()>(1);
        let held = std::sync::Arc::new(std::sync::Mutex::new(held));
        let hangs = || {
            let held = held.clone();
            within(move || held.lock().map(|held| held.recv().is_ok()).is_ok())
        };
        let since = Instant::now();
        assert_eq!(hangs(), None);
        assert!(since.elapsed() >= LIMIT);
        let others: Vec<_> = (1..MOST_STUCK)
            .map(|_| {
                let held = held.clone();
                thread::spawn(move || within(move || drop(held.lock().map(|held| held.recv()))))
            })
            .collect();
        for other in others {
            assert_eq!(other.join().ok(), Some(None));
        }
        // No more threads, and no more waiting.
        let since = Instant::now();
        assert_eq!(within(|| 7), None);
        assert!(since.elapsed() < LIMIT);
        drop(hold);
    }
}
