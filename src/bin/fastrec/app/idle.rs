//! Freeing memory while nobody uses the window.

/// Then the pictures for the next frames go.
const QUIET_SECS: f64 = 4.0;
/// Then the graphics device goes, and all that the window only needed once.
const REST_SECS: f64 = 20.0;

#[derive(Default)]
pub struct Idle {
    last_use: f64,
    freed: Freed,
}

#[derive(Default, Clone, Copy, PartialEq)]
enum Freed {
    #[default]
    Nothing,
    Pictures,
    All,
}

#[derive(Debug, PartialEq)]
pub enum IdleStep {
    Nothing,
    LookAgainIn(f64),
    /// Comes once per quiet time, with the seconds until `Rest`.
    Free(f64),
    Rest,
}

impl Idle {
    pub fn step(&mut self, now: f64, used: bool, clip_open: bool) -> IdleStep {
        if used || clip_open {
            self.last_use = now;
            self.freed = Freed::Nothing;
        }
        if clip_open {
            return IdleStep::Nothing;
        }
        let quiet = now - self.last_use;
        match self.freed {
            Freed::Nothing if quiet < QUIET_SECS => IdleStep::LookAgainIn(QUIET_SECS - quiet),
            Freed::Nothing => {
                self.freed = Freed::Pictures;
                IdleStep::Free((REST_SECS - quiet).max(0.0))
            }
            Freed::Pictures if quiet < REST_SECS => IdleStep::LookAgainIn(REST_SECS - quiet),
            Freed::Pictures => {
                self.freed = Freed::All;
                IdleStep::Rest
            }
            Freed::All => IdleStep::Nothing,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frees_once_per_quiet_time() {
        let mut idle = Idle::default();
        assert_eq!(idle.step(1.0, true, false), IdleStep::LookAgainIn(4.0));
        assert_eq!(idle.step(4.0, false, false), IdleStep::LookAgainIn(1.0));
        assert_eq!(idle.step(5.0, false, false), IdleStep::Free(16.0));
        assert_eq!(idle.step(6.0, true, false), IdleStep::LookAgainIn(4.0));
        assert_eq!(idle.step(10.0, false, false), IdleStep::Free(16.0));
    }

    #[test]
    fn rests_once_and_again_after_the_next_use() {
        let mut idle = Idle::default();
        assert_eq!(idle.step(5.0, false, false), IdleStep::Free(15.0));
        assert_eq!(idle.step(12.0, false, false), IdleStep::LookAgainIn(8.0));
        assert_eq!(idle.step(20.0, false, false), IdleStep::Rest);
        assert_eq!(idle.step(900.0, false, false), IdleStep::Nothing);
        assert_eq!(idle.step(901.0, true, false), IdleStep::LookAgainIn(4.0));
        assert_eq!(idle.step(905.0, false, false), IdleStep::Free(16.0));
        assert_eq!(idle.step(921.0, false, false), IdleStep::Rest);
    }

    #[test]
    fn never_with_a_clip_open() {
        let mut idle = Idle::default();
        assert_eq!(idle.step(100.0, false, true), IdleStep::Nothing);
        // The quiet time starts when the clip is closed.
        assert_eq!(idle.step(101.0, false, false), IdleStep::LookAgainIn(3.0));
    }
}
