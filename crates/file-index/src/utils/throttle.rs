//! Keeps long work to a share of one core: after each piece of work, sleep long enough that
//! the work took no more than that share of the time, as Spotlight's indexer stays out of the
//! way of what the person does.

use std::time::{Duration, Instant};

/// The longest single pause, so that the work still makes progress in steps.
const LONGEST_PAUSE: Duration = Duration::from_millis(500);

pub struct Throttle {
    /// The share of the time the work may use, above 0 and at most 1.
    share: f32,
    resumed: Instant,
}

impl Throttle {
    pub fn new(share: f32) -> Self {
        Self {
            share: share.clamp(0.01, 1.0),
            resumed: Instant::now(),
        }
    }

    /// No pause at all: for tests and for work that must finish soon.
    pub fn unlimited() -> Self {
        Self::new(1.0)
    }

    /// Sleeps after a piece of work, then starts timing the next.
    pub fn pause(&mut self) {
        let busy = self.resumed.elapsed();
        let rest = busy.mul_f32(1.0 / self.share - 1.0).min(LONGEST_PAUSE);
        if !rest.is_zero() {
            std::thread::sleep(rest);
        }
        self.resumed = Instant::now();
    }
}
