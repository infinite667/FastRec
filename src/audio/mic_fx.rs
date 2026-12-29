//! What happens to the microphone between the device and the recording: noise
//! reduction, and the end of it once the microphone is switched off. Works on
//! 48 kHz stereo s16. The switch itself is in `gate`.

use super::denoise::Denoise;
use super::limiter::{to_i16, Limiter};
use super::{gate, has_sound};

#[derive(Default)]
pub struct MicFx {
    denoise: Option<Denoise>,
    off: bool,
}

impl MicFx {
    /// Processes one batch. With noise reduction some of it stays behind for
    /// the next call: see `held`.
    pub fn process(&mut self, pcm: &[u8], reduce_noise: bool) -> Vec<u8> {
        self.run(pcm, reduce_noise, gate::is_mic_on())
    }

    /// Frames that went in and did not come out yet.
    pub fn held(&self) -> usize {
        self.denoise.as_ref().map_or(0, Denoise::held)
    }

    /// Switched off and faded out: nothing more to record.
    pub fn is_off(&self) -> bool {
        self.off
    }

    fn run(&mut self, pcm: &[u8], reduce_noise: bool, on: bool) -> Vec<u8> {
        // The gate lets no sound through while it is off.
        let over = !on && !has_sound(pcm);
        if over && self.off {
            return Vec::new();
        }
        self.off = over && !pcm.is_empty();
        if reduce_noise && self.denoise.is_none() {
            self.denoise = Some(Denoise::new());
        }
        let Some(mut denoise) = self.denoise.take() else { return pcm.to_vec() };
        if self.off {
            // Silence pushes out what is left.
            let pcm = [pcm, &vec![0; denoise.held() * 4]].concat();
            return denoise.process(&pcm, reduce_noise);
        }
        let mut out = denoise.process(pcm, reduce_noise);
        if !reduce_noise && denoise.is_over() {
            out.extend(denoise.rest());
        } else {
            self.denoise = Some(denoise);
        }
        out
    }
}

/// Turns the microphone up, by more than 100 %.
#[derive(Default)]
pub struct Louder(Limiter);

impl Louder {
    /// There is no looking ahead here: it would hold the sound back.
    pub fn run(&mut self, pcm: &mut [u8], gain: f32) {
        if gain <= 1.0 {
            return;
        }
        let pcm = pcm.as_chunks_mut::<2>().0;
        let mut sound: Vec<f32> = pcm.iter().map(|v| f32::from(i16::from_le_bytes(*v)) * gain).collect();
        let frames = sound.len() / 2;
        self.0.run(&mut sound, frames);
        for (to, v) in pcm.iter_mut().zip(sound) {
            *to = to_i16(v).to_le_bytes();
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn louder_stays_within_what_fits() {
        let pcm = |v: i16| v.to_le_bytes().repeat(9_600);
        let run = |v: i16, gain: f32| {
            let mut sound = pcm(v);
            Louder::default().run(&mut sound, gain);
            sound.as_chunks::<2>().0.iter().map(|v| i16::from_le_bytes(*v)).collect::<Vec<_>>()
        };
        assert!(run(1_000, 0.5).iter().all(|v| *v == 1_000), "quieter is done by the stream");
        assert!(run(1_000, 10.0).iter().all(|v| *v == 10_000));
        assert!(run(20_000, 10.0).iter().all(|v| *v > 32_000));
    }


    use super::super::limiter::to_i16;
    use super::*;

    const RATE: usize = 48_000;
    /// As the device delivers it.
    const BATCH: usize = 441 * 4;

    /// Something like a voice: a buzz through two formants, in syllables.
    fn voice(frames: usize) -> Vec<f32> {
        let mut phase = 0.0_f32;
        (0..frames)
            .map(|i| {
                let t = i as f32 / RATE as f32;
                let pitch = 130.0 + 12.0 * (t * 5.0).sin();
                phase = (phase + pitch / RATE as f32).fract();
                let buzz: f32 = (1..30)
                    .map(|k| {
                        let hz = pitch * k as f32;
                        let near = |at: f32, wide: f32| (-((hz - at) / wide).powi(2)).exp();
                        (near(550.0, 200.0) + 0.6 * near(1_500.0, 300.0) + 0.3 * near(2_600.0, 400.0) + 0.05) * (phase * k as f32 * std::f32::consts::TAU).sin()
                    })
                    .sum();
                buzz * 3_000.0 * (0.55 + 0.45 * (t * 25.0).sin())
            })
            .collect()
    }

    /// Low rumble, like a fan.
    fn fan(frames: usize) -> Vec<f32> {
        let (mut seed, mut low) = (12_345_u64, 0.0_f32);
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            low = low * 0.98 + ((seed >> 40) as f32 / (1_u64 << 23) as f32 - 1.0) * 200.0;
            low
        };
        (0..frames).map(|_| next()).collect()
    }

    fn pcm(mono: &[f32]) -> Vec<u8> {
        mono.iter().flat_map(|v| to_i16(*v).to_le_bytes().repeat(2)).collect()
    }

    fn left(pcm: &[u8]) -> Vec<f32> {
        pcm.as_chunks::<4>().0.iter().map(|f| f32::from(i16::from_le_bytes([f[0], f[1]]))).collect()
    }

    fn level(sound: &[f32]) -> f32 {
        (sound.iter().map(|v| v * v).sum::<f32>() / sound.len().max(1) as f32).sqrt()
    }

    #[test]
    fn steady_noise_is_reduced_and_nothing_gets_lost() {
        let noise = fan(RATE * 3);
        let mut fx = MicFx::default();
        let out: Vec<u8> = pcm(&noise).chunks(BATCH).flat_map(|c| fx.run(c, true, true)).collect();
        assert_eq!(out.len() / 4 + fx.held(), noise.len());
        assert!(fx.held() < RATE / 10);
        let out = left(&out);
        let half = out.len() / 2;
        let (after, before) = (level(&out[half..]), level(&noise[half..]));
        assert!(after < before * 0.03, "{before} -> {after}");
    }

    #[test]
    fn a_voice_stays_as_loud_and_where_it_was() {
        let said = voice(RATE * 2);
        let mut fx = MicFx::default();
        let out: Vec<u8> = pcm(&said).chunks(BATCH).flat_map(|c| fx.run(c, true, true)).collect();
        let out = left(&out);
        let from = RATE / 2;
        let louder = level(&out[from..]) / level(&said[from..out.len()]);
        assert!((0.85..1.1).contains(&louder), "{louder}");
        let fits = |late: usize| -> f32 { out[from + late..].iter().zip(&said[from..]).map(|(a, b)| a * b).sum() };
        let best = (0..960).step_by(8).max_by(|a, b| fits(*a).total_cmp(&fits(*b))).unwrap();
        assert!(best <= 24, "{best} frames late");
    }

    #[test]
    fn it_is_quiet_between_words_and_no_word_is_cut() {
        // A second of voice, two of rumble with keys, and a second of voice.
        let mut said = voice(RATE);
        said.extend(vec![0.0; RATE * 2]);
        said.extend(voice(RATE));
        let mut heard: Vec<f32> = said.iter().zip(fan(RATE * 4)).map(|(a, b)| a + b * 0.3).collect();
        for at in (RATE + 9_000..RATE * 3 - 9_000).step_by(9_000) {
            for i in 0..700 {
                heard[at + i] += (i as f32 * 0.55).sin() * (i as f32 * 1.7).sin() * 6_000.0 * (-(i as f32) / 120.0).exp();
            }
        }
        let run = |later: bool| {
            let mut fx = MicFx::default();
            let out: Vec<u8> = pcm(&heard).chunks(BATCH).flat_map(|c| fx.run(c, true, true)).collect();
            assert!(!later || fx.held() > 0);
            left(&out)
        };
        let out = run(true);
        let pause = level(&out[RATE * 2..RATE * 3 - 4_800]);
        assert!(pause < level(&heard[RATE * 2..RATE * 3 - 4_800]) * 0.01, "{pause}");
        for (what, at) in [("end", RATE - 4_800), ("start", RATE * 3)] {
            let kept = level(&out[at..at + 4_800]) / level(&said[at..at + 4_800]);
            assert!(kept > 0.7, "{what} of a word: {kept}");
        }
    }

    #[test]
    fn switched_on_and_off_it_goes_on_without_a_jump() {
        let said = voice(RATE * 3);
        let steepest = |x: &[f32]| x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        let mut fx = MicFx::default();
        let mut out = Vec::new();
        for (i, batch) in pcm(&said).chunks(BATCH).enumerate() {
            out.extend(fx.run(batch, (100..200).contains(&i), true));
        }
        assert_eq!((fx.held(), out.len() / 4), (0, said.len()), "nothing lost, nothing twice");
        let out = left(&out);
        assert!(steepest(&out) < steepest(&said) * 1.15);
        // As it came before, and again soon after.
        let same = |from: usize, to: usize| out[from..to].iter().zip(&said[from..to]).all(|(a, b)| (a - b).abs() <= 1.0);
        assert!(same(0, 100 * 441) && same(212 * 441, said.len()));
    }

    #[test]
    fn muting_lets_the_last_word_out_and_then_is_silent() {
        let said = voice(RATE);
        for reduce in [true, false] {
            let mut fx = MicFx::default();
            let mut out = Vec::new();
            for batch in pcm(&said).chunks(BATCH) {
                out.extend(fx.run(batch, reduce, true));
            }
            // Nothing for a moment is not the end yet.
            out.extend(fx.run(&[], reduce, false));
            assert!(!fx.is_off());
            for _ in 0..20 {
                out.extend(fx.run(&[0; BATCH], reduce, false));
            }
            assert!(fx.is_off() && fx.held() == 0);
            let (out, before) = (left(&out), said.len());
            assert!((before..before + 2 * 480).contains(&out.len()), "{}", out.len());
            assert!(level(&out[before - 2_400..before]) > level(&said[before - 2_400..]) * 0.7, "the end of the word");
            // On again it starts afresh, also if it is off again by now.
            for on in [true, false] {
                fx.run(&[0; BATCH], reduce, false);
                assert!(fx.is_off());
                fx.run(&pcm(&said[..441]), reduce, on);
                assert!(!fx.is_off());
            }
        }
    }
}
