//! Whether a key belongs to the ones before it.
//!
//! Something can take the keyboard from under the fingers: an approval that comes up over a shell,
//! or a terminal that goes because there is no room for it. The keys that follow at once were meant
//! for what was there, and so is one that is still held.

use std::time::Duration;

/// Whoever types leaves less than this between two keys.
const PAUSE: Duration = Duration::from_millis(500);
/// A key that is held comes again after up to two seconds, at the slowest that a system can be set
/// to. Few terminals say of a key that it is held.
const HELD: Duration = Duration::from_millis(2500);

/// The last key that was pressed, wherever it went. `K` is a key as the UI knows it.
#[derive(Debug)]
pub struct Pause<K>(Option<(K, Duration)>);

impl<K> Default for Pause<K> {
    fn default() -> Self {
        Self(None)
    }
}

impl<K: PartialEq> Pause<K> {
    /// Call it with every key that is pressed. It was pressed `at` that time or later, and not after
    /// `until`: what had to wait does not say more. Returns whether the keys have surely paused
    /// before this one, so that it was meant for what is on the screen now.
    pub fn press(&mut self, key: K, at: Duration, until: Duration) -> bool {
        let paused = self.0.as_ref().is_none_or(|(last, before)| {
            let pause = if *last == key { HELD } else { PAUSE };
            at.saturating_sub(*before) >= pause
        });
        self.0 = Some((key, until));
        paused
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cp13_held_key_is_taken_for_a_new_one() {
        let mut pause = Pause::default();
        let mut press = |key, at| {
            let at = Duration::from_millis(at);
            pause.press(key, at, at)
        };
        assert!(press('a', 0));
        assert!(!press('b', 499));
        assert!(press('c', 999));
        // As slow as macOS repeats: 1.8 seconds before the first time, and between the others.
        for step in 1..20 {
            assert!(!press('c', 999 + 1800 * step));
        }
        assert!(!press('d', 35_300));
        assert!(!press('d', 37_799));
        assert!(press('d', 40_299));
        // A clock that goes back is no pause.
        assert!(!press('e', 0));
    }

    /// What had to wait looks older than it may be, and the next one follows it at once.
    #[test]
    fn cp13_key_that_waited_makes_a_pause_before_the_next_one() {
        let mut pause = Pause::default();
        let mut press = |key, at, until| {
            let [at, until] = [at, until].map(Duration::from_millis);
            pause.press(key, at, until)
        };
        assert!(press('a', 5000, 9900));
        assert!(!press('b', 10_000, 10_000));
        assert!(!press('c', 10_499, 10_499));
        assert!(press('d', 10_999, 10_999));
    }
}
