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
    /// Call it with every key that is pressed, and with the time of the press. Returns whether the
    /// keys have paused before this one, so that it was meant for what is on the screen now.
    pub fn press(&mut self, key: K, now: Duration) -> bool {
        let paused = self.0.as_ref().is_none_or(|(last, at)| {
            let pause = if *last == key { HELD } else { PAUSE };
            now.saturating_sub(*at) >= pause
        });
        self.0 = Some((key, now));
        paused
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cp13_held_key_is_taken_for_a_new_one() {
        let mut pause = Pause::default();
        let mut press = |key, at| pause.press(key, Duration::from_millis(at));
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
}
