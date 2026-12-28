//! Microphones that use only one of their two sides, like one that is plugged
//! into the first input of an audio interface. The other side has nothing but a
//! little noise, so what the used one hears is put on both.

use super::limiter::to_i16;

/// Frames looked at together: 10 ms.
const WINDOW: usize = 480;
/// Peaks below this are no voice and tell nothing: -40 dB.
const VOICE: u16 = 320;
/// A side is unused if it is this many times quieter than the other.
const UNUSED: u16 = 20;
/// It is used after all if it is only this many times quieter, and louder than
/// the noise of an open input (-46 dB).
const USED: u16 = 8;
const NOISE: u16 = 160;
/// Windows with a voice that have to agree before a side is copied.
const AGREED: u8 = 3;
/// 20 ms from one way to the other.
const STEP: f32 = 1.0 / 960.0;

pub(super) struct Sides {
    /// The side that is used, if only one is.
    only: Option<usize>,
    /// The side that seemed to be, and in how many windows in a row.
    seems: (usize, u8),
    takes: u8,
    /// The side that is copied, and how much of it: 0 = as it came, 1 = all.
    from: usize,
    copied: f32,
}

impl Default for Sides {
    fn default() -> Self {
        // The first word decides at once.
        Self { only: None, seems: (0, 0), takes: 1, from: 0, copied: 0.0 }
    }
}

impl Sides {
    /// 48 kHz, stereo, 16 bit.
    pub(super) fn even_out(&mut self, pcm: &mut [u8]) {
        for window in pcm.chunks_mut(WINDOW * 4) {
            let window = window.as_chunks_mut::<4>().0;
            self.look_at(window);
            self.copy(window);
        }
    }

    fn look_at(&mut self, window: &[[u8; 4]]) {
        let mut peaks = [0_u16; 2];
        for frame in window {
            for (peak, v) in peaks.iter_mut().zip(frame.as_chunks::<2>().0) {
                *peak = (*peak).max(i16::from_le_bytes(*v).unsigned_abs());
            }
        }
        let louder = usize::from(peaks[1] > peaks[0]);
        let (loud, quiet) = (peaks[louder], peaks[1 - louder]);
        if loud < VOICE {
            return;
        }
        // Somebody on the other side is let through at once.
        if quiet >= NOISE.max(loud / USED) || self.only == Some(1 - louder) {
            self.only = None;
            self.seems.1 = 0;
        }
        if quiet < loud / UNUSED {
            let before = if self.seems.0 == louder { self.seems.1 } else { 0 };
            self.seems = (louder, before.saturating_add(1));
            if self.seems.1 >= self.takes {
                self.only = Some(louder);
            }
        }
        self.takes = AGREED;
    }

    fn copy(&mut self, window: &mut [[u8; 4]]) {
        if self.copied == 0.0 {
            let Some(only) = self.only else { return };
            self.from = only;
        }
        let goal = if self.only == Some(self.from) { 1.0 } else { 0.0 };
        let (from, to) = (self.from * 2, 2 - self.from * 2);
        for frame in window {
            self.copied += (goal - self.copied).clamp(-STEP, STEP);
            let side = |at: usize| f32::from(i16::from_le_bytes([frame[at], frame[at + 1]]));
            let v = side(to) + (side(from) - side(to)) * self.copied;
            frame[to..to + 2].copy_from_slice(&to_i16(v).to_le_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Half a second at a time: a tone on each side.
    fn sound(left: f32, right: f32) -> Vec<u8> {
        let side = |level: f32, i: usize| ((i as f32 * 0.05).sin() * level) as i16;
        (0..24_000).flat_map(|i| [side(left, i).to_le_bytes(), side(right, i).to_le_bytes()].concat()).collect()
    }

    fn samples(pcm: &[u8]) -> Vec<[i16; 2]> {
        pcm.as_chunks::<4>().0.iter().map(|f| [i16::from_le_bytes([f[0], f[1]]), i16::from_le_bytes([f[2], f[3]])]).collect()
    }

    /// In pieces of 10 ms and more, as Windows delivers it.
    fn even(sides: &mut Sides, mut pcm: Vec<u8>) -> Vec<[i16; 2]> {
        let mut at = 0;
        for piece in [480, 960, 441, 1_440].iter().cycle().map(|n| n * 4) {
            let end = (at + piece).min(pcm.len());
            sides.even_out(&mut pcm[at..end]);
            at = end;
            if at == pcm.len() {
                break;
            }
        }
        samples(&pcm)
    }

    #[test]
    fn a_microphone_on_one_side_is_heard_on_both() {
        for unused in [0.0, 1.0, 3.0, 40.0] {
            let mut sides = Sides::default();
            let out = even(&mut sides, sound(4_000.0, unused));
            assert!(out[960..].iter().all(|f| f[0] == f[1]), "noise of {unused}");
            // Quiet words, pauses and noise in them change nothing.
            for (used, unused) in [(200.0, unused), (0.0, unused), (30.0, 100.0), (900.0, unused)] {
                assert!(even(&mut sides, sound(used, unused)).iter().all(|f| f[0] == f[1]), "{used} and {unused}");
            }
        }
        let out = even(&mut Sides::default(), sound(0.0, 4_000.0));
        assert!(out[960..].iter().all(|f| f[0] == f[1]) && out.iter().any(|f| f[0] > 3_900));
    }

    #[test]
    fn it_begins_without_a_click() {
        let out = even(&mut Sides::default(), sound(4_000.0, 0.0));
        assert!(out.windows(2).all(|f| (f[1][1] - f[0][1]).abs() < 230));
    }

    #[test]
    fn real_stereo_stays_as_it_is() {
        for (left, right) in [(4_000.0, 4_000.0), (4_000.0, 900.0), (300.0, 4_000.0), (100.0, 0.0)] {
            let pcm = sound(left, right);
            assert_eq!(even(&mut Sides::default(), pcm.clone()), samples(&pcm), "{left} and {right}");
        }
    }

    #[test]
    fn a_second_microphone_on_the_other_side_is_never_lost() {
        let mut sides = Sides::default();
        even(&mut sides, sound(4_000.0, 10.0));
        let second = sound(10.0, 4_000.0);
        let out = even(&mut sides, second.clone());
        let as_it_came = samples(&second);
        assert!(out[960..].iter().zip(&as_it_came[960..]).all(|(a, b)| a[1] == b[1]), "back within 20 ms");
        assert!(out.windows(2).all(|f| (f[1][1] - f[0][1]).abs() < 230), "and without a click");
        // Both at once are both kept.
        let both = sound(3_000.0, 2_000.0);
        assert_eq!(even(&mut sides, both.clone())[1_920..], samples(&both)[1_920..]);
    }
}
