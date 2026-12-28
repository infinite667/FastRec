//! The microphone switch and push to talk. They work where the sound comes in:
//! nothing said before the key went down gets any further, however late the
//! recorder gets to it. Must never jump the level: it fades.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Frames from silent to open: 10 ms.
const FADE: usize = 480;
const STEP: f32 = 1.0 / FADE as f32;

/// Read live, so muting does not wait for the settings to come round.
static MIC_ON: AtomicBool = AtomicBool::new(true);

pub fn set_mic_on(on: bool) {
    MIC_ON.store(on, Ordering::Relaxed);
}

pub(super) fn is_mic_on() -> bool {
    MIC_ON.load(Ordering::Relaxed)
}

/// Whether somebody talks: the key is down, or push to talk is off. Asked each
/// time sound comes in, on the thread that takes it from the microphone.
pub type Talks = Arc<dyn Fn() -> bool + Send + Sync>;

pub(super) struct Gate {
    talks: Talks,
    level: f32,
}

impl Gate {
    pub(super) fn new(talks: Talks) -> Self {
        Self { talks, level: 0.0 }
    }

    /// For all that has just come in. If that took a while, most of it may be
    /// from before it was opened, so only the last 10 ms are let through then.
    pub(super) fn apply(&mut self, samples: &mut [f32], channels: usize) {
        let open = (self.talks)() && is_mic_on();
        let opens = open && self.level <= 0.0;
        let before = if opens { samples.len().saturating_sub(FADE * channels) } else { 0 };
        let (before, now) = samples.split_at_mut(before);
        before.fill(0.0);
        self.fade(now, channels, open);
    }

    fn fade(&mut self, samples: &mut [f32], channels: usize, open: bool) {
        if open && self.level >= 1.0 {
            return;
        }
        for frame in samples.chunks_exact_mut(channels) {
            self.level = if open { (self.level + STEP).min(1.0) } else { (self.level - STEP).max(0.0) };
            frame.iter_mut().for_each(|v| *v *= self.level);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_fades_instead_of_jumping() {
        for channels in [1, 2] {
            let mut gate = Gate::new(Arc::new(|| true));
            let mut piece = |open| {
                let mut sound = vec![0.5; 600 * channels];
                gate.fade(&mut sound, channels, open);
                sound
            };
            let (opens, stays, shuts, shut) = (piece(true), piece(true), piece(false), piece(false));
            for (sound, from, to) in [(&opens, 0.0, 0.5), (&stays, 0.5, 0.5), (&shuts, 0.5, 0.0), (&shut, 0.0, 0.0)] {
                assert!((sound[0] - from).abs() < 0.01 && *sound.last().unwrap() == to, "{from} to {to}");
                assert!(sound.windows(2).all(|w| (w[0] - w[1]).abs() < 0.002));
            }
        }
    }

    #[test]
    fn it_opens_only_while_somebody_talks() {
        let talks = Arc::new(AtomicBool::new(false));
        let asked = talks.clone();
        let mut gate = Gate::new(Arc::new(move || asked.load(Ordering::Relaxed)));
        let mut heard = |talking| {
            talks.store(talking, Ordering::Relaxed);
            let mut sound = vec![0.5; 480];
            gate.apply(&mut sound, 1);
            sound.iter().sum::<f32>()
        };
        assert_eq!(heard(false), 0.0, "not even at the start");
        assert!(heard(true) > 100.0);
        assert!(heard(false) > 0.0, "fades out");
        assert_eq!(heard(false), 0.0);
    }

    #[test]
    fn what_waited_since_before_it_opened_is_not_heard() {
        let talks = Arc::new(AtomicBool::new(false));
        let asked = talks.clone();
        let mut gate = Gate::new(Arc::new(move || asked.load(Ordering::Relaxed)));
        let mut late = |talking| {
            talks.store(talking, Ordering::Relaxed);
            let mut sound = vec![0.5; 2 * 48 * 300];
            gate.apply(&mut sound, 2);
            sound
        };
        late(false);
        let (opens, stays) = (late(true), late(true));
        let (before, last) = opens.split_at(opens.len() - 2 * FADE);
        assert!(before.iter().all(|v| *v == 0.0) && last.ends_with(&[0.5; 2]));
        assert!(last.windows(3).all(|w| (w[2] - w[0]).abs() < 0.002));
        assert!(stays.iter().all(|v| *v == 0.5), "it was open all along");
    }
}
