//! [`Throttle`]: at most one log line a while for what may go wrong on
//! every frame, so a failing camera does not flood the app's log.

use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

/// How long after a line a throttled message is logged again.
pub(crate) const EVERY: Duration = Duration::from_secs(10);

/// Lets a message through at most once in each `every`, and counts the
/// ones held back meanwhile.
pub(crate) struct Throttle {
    every: Duration,
    state: Mutex<State>,
}

struct State {
    /// When a message was last let through; `None` before the first.
    last: Option<Instant>,
    /// The messages held back since.
    held: u64,
}

impl Throttle {
    /// A throttle letting one message through in each `every`.
    pub(crate) const fn new(every: Duration) -> Self {
        Self {
            every,
            state: Mutex::new(State {
                last: None,
                held: 0,
            }),
        }
    }

    /// Whether the message at `now` is let through: with the number of
    /// messages held back since the last one, or `None` when it is held
    /// back too.
    pub(crate) fn pass(&self, now: Instant) -> Option<u64> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match state.last {
            Some(last) if now.saturating_duration_since(last) < self.every => {
                state.held += 1;
                None
            }
            _ => {
                state.last = Some(now);
                Some(std::mem::take(&mut state.held))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_message_passes_and_the_next_ones_wait() {
        let throttle = Throttle::new(EVERY);
        let start = Instant::now();
        assert_eq!(throttle.pass(start), Some(0));
        assert_eq!(throttle.pass(start + Duration::from_secs(1)), None);
        assert_eq!(throttle.pass(start + Duration::from_secs(9)), None);
        assert_eq!(throttle.pass(start + EVERY), Some(2));
        assert_eq!(throttle.pass(start + EVERY + Duration::from_secs(1)), None);
    }
}
