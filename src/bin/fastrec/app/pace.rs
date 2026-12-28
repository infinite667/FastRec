//! How often the window draws.

use std::time::{Duration, Instant};

use fastrec::screen;

/// While the rate of the screen is unknown.
const ANY_SCREEN: u32 = 240;
/// This much faster than the screen, so that where V-Sync works it alone sets
/// the pace.
const FASTER: f32 = 1.1;
/// So many frames may follow early on a late one.
const SLACK: u32 = 1;

/// V-Sync normally holds a frame back until the screen shows it. Switched off
/// in the graphics driver, a playing clip would draw the window a thousand
/// times a second and leave little for the rest of the PC.
#[derive(Default)]
pub struct Limit {
    due: Option<Instant>,
}

impl Limit {
    /// At the start of each frame.
    pub fn wait(&mut self) {
        let hz = screen::set_to_hz().unwrap_or(ANY_SCREEN).max(30);
        let early = self.early_by(Instant::now(), Duration::from_secs_f32(1.0 / (hz as f32 * FASTER)));
        if !early.is_zero() {
            std::thread::sleep(early);
        }
    }

    /// How much too early a frame at `now` is, with this much time for each.
    fn early_by(&mut self, now: Instant, each: Duration) -> Duration {
        let slack = now.checked_sub(each * SLACK).unwrap_or(now);
        let due = self.due.map_or(now, |due| due.max(slack));
        self.due = Some(due + each);
        due.saturating_duration_since(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EACH: Duration = Duration::from_millis(10);

    /// Frames a second when each takes `work` and the limit is kept to.
    fn frames(work: Duration) -> usize {
        let (mut limit, start) = (Limit::default(), Instant::now());
        let (mut now, mut count) = (start, 0);
        while now - start < Duration::from_secs(1) {
            now += limit.early_by(now, EACH) + work;
            count += 1;
        }
        count
    }

    #[test]
    fn it_holds_back_only_what_is_too_fast() {
        assert!((100..=102).contains(&frames(Duration::from_micros(500))));
        assert_eq!(frames(Duration::from_millis(11)), 91);
    }

    #[test]
    fn a_late_frame_is_made_up_for() {
        let (mut limit, start) = (Limit::default(), Instant::now());
        assert_eq!(limit.early_by(start, EACH), Duration::ZERO);
        // However late one is, only the next one may come right after it.
        for late in [start + EACH * 3, start + Duration::from_secs(5)] {
            let waits: Vec<Duration> = (0..4).map(|_| limit.early_by(late, EACH)).collect();
            assert_eq!(waits, [Duration::ZERO, Duration::ZERO, EACH, EACH * 2]);
        }
    }
}
