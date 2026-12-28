//! Freeing memory while nobody uses the window.

const QUIET_SECS: f64 = 4.0;

#[derive(Default)]
pub struct Idle {
    last_use: f64,
    freed: bool,
}

#[derive(Debug, PartialEq)]
pub enum IdleStep {
    Nothing,
    LookAgainIn(f64),
    Free,
}

impl Idle {
    /// `Free` comes once per quiet time.
    pub fn step(&mut self, now: f64, used: bool, clip_open: bool) -> IdleStep {
        if used || clip_open {
            self.last_use = now;
            self.freed = false;
        }
        if clip_open || self.freed {
            return IdleStep::Nothing;
        }
        let left = self.last_use + QUIET_SECS - now;
        if left > 0.0 {
            return IdleStep::LookAgainIn(left);
        }
        self.freed = true;
        IdleStep::Free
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
        assert_eq!(idle.step(5.0, false, false), IdleStep::Free);
        assert_eq!(idle.step(60.0, false, false), IdleStep::Nothing);
        assert_eq!(idle.step(61.0, true, false), IdleStep::LookAgainIn(4.0));
        assert_eq!(idle.step(65.0, false, false), IdleStep::Free);
    }

    #[test]
    fn never_with_a_clip_open() {
        let mut idle = Idle::default();
        assert_eq!(idle.step(100.0, false, true), IdleStep::Nothing);
        // The quiet time starts when the clip is closed.
        assert_eq!(idle.step(101.0, false, false), IdleStep::LookAgainIn(3.0));
    }
}
