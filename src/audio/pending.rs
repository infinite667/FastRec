//! Several sounds for one track, added up to one. Their values are as high as
//! in 16 bit, but may well go beyond: only what is recorded has to fit.

use super::limiter::{to_i16, Limiter, AHEAD};
use super::track::{frames_in, length};

/// Values in a frame, and in a millisecond, of 48 kHz, stereo.
const SIDES: usize = 2;
const MS: usize = 48 * SIDES;
/// The most that waits: 10 s, as long as another stream may take to open.
const MOST: usize = 10_000 * MS;
/// Streams are this much apart without anything being wrong: they are taken
/// from Windows and fetched at different moments. In 100 ns.
const APART: i64 = 400_000;
/// When nothing new came for so long, the sound is over. In 100 ns.
const OVER: i64 = 500_000;

/// Sound of a stream that waits for the others to have as much.
#[derive(Default)]
pub(super) struct Pending {
    sound: Vec<f32>,
    /// When the last of it came, in 100 ns.
    ended: i64,
}

impl Pending {
    /// Sound that ended at that time. Of too much the oldest is let go.
    pub(super) fn add(&mut self, sound: impl Iterator<Item = f32>, ended: i64) {
        self.sound.extend(sound);
        self.ended = ended;
        let too_much = self.sound.len().saturating_sub(MOST);
        self.sound.drain(..too_much);
    }

    /// When the first of it came.
    fn began(&self) -> i64 {
        self.ended - length(self.sound.len() / SIDES)
    }

    /// Makes it begin at this time, unless it does already.
    fn begin_at(&mut self, time: i64) {
        let early = time - self.began();
        if early < -APART {
            self.sound.splice(..0, vec![0.0; frames_in(-early) * SIDES]);
        } else if early > APART {
            // The others went on without it, so it comes back out of silence.
            self.sound.drain(..(frames_in(early) * SIDES).min(self.sound.len()));
            self.fade_in();
        }
    }

    fn fade_in(&mut self) {
        const FADE: usize = 5 * MS;
        for (at, v) in self.sound.iter_mut().take(FADE).enumerate() {
            *v *= at as f32 / FADE as f32;
        }
    }
}

/// Adds up the sounds of a track.
#[derive(Default)]
pub(super) struct Mixer {
    limiter: Limiter,
    /// The time up to which it has done so, in 100 ns.
    until: i64,
    /// Nothing new came for a while, so nothing stays behind.
    pub(super) over: bool,
}

impl Mixer {
    /// Adds up what all have, and tells when that ended. One that is silent may
    /// deliver nothing at all; the others wait 30 ms for it at most. The last
    /// 10 ms stay behind, so that a loud place is seen before it is there.
    pub(super) fn mix(&mut self, pending: &mut [&mut Pending], now: i64) -> (Vec<u8>, i64) {
        self.line_up(pending);
        let least = pending.iter().map(|p| p.sound.len()).min().unwrap_or(0);
        let most = pending.iter().map(|p| p.sound.len()).max().unwrap_or(0);
        // It would turn up in front of the next sound, whenever that comes.
        self.over = pending.iter().all(|p| now - p.ended > OVER);
        let seen = if self.over { 0 } else { AHEAD * SIDES };
        let waits = least <= seen && most >= seen + 30 * MS;
        let all = if self.over || waits { most } else { least };
        let len = all.saturating_sub(seen);
        if len == 0 {
            return (Vec::new(), 0);
        }
        let mut sum = vec![0.0; all];
        for p in pending.iter() {
            sum.iter_mut().zip(&p.sound).for_each(|(sum, v)| *sum += v);
        }
        self.limiter.run(&mut sum, len / SIDES);
        for p in pending.iter_mut() {
            p.sound.drain(..p.sound.len().min(len));
        }
        // Of one that delivers nothing this is long ago.
        self.until = pending.iter().map(|p| p.began()).max().unwrap_or(0);
        (sum[..len].iter().flat_map(|v| to_i16(*v).to_le_bytes()).collect(), self.until)
    }

    /// Each stream begins when it is opened, and one can be held up. All go on
    /// from where the track is, or none would fit the others any more.
    fn line_up(&self, pending: &mut [&mut Pending]) {
        if pending.len() < 2 {
            return;
        }
        let heard = || pending.iter().filter(|p| !p.sound.is_empty());
        let Some(first) = heard().map(|p| p.began()).min() else { return };
        let last = heard().map(|p| p.ended).max().unwrap_or(first);
        let from = first.max(self.until).max(last - length(MOST / SIDES));
        pending.iter_mut().filter(|p| !p.sound.is_empty()).for_each(|p| p.begin_at(from));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// In 100 ns.
    const TEN_MS: i64 = 100_000;

    /// This many ms of the same value.
    fn even(v: f32, ms: usize) -> Vec<f32> {
        vec![v; ms * MS]
    }

    /// The same as it is recorded.
    fn pcm(v: i16, ms: usize) -> Vec<u8> {
        v.to_le_bytes().repeat(ms * MS)
    }

    fn samples(pcm: &[u8]) -> Vec<i16> {
        pcm.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b)).collect()
    }

    fn of(v: f32, ms: usize, ended: i64) -> Pending {
        Pending { sound: even(v, ms), ended }
    }

    /// While sound still comes.
    fn mix(mixer: &mut Mixer, pending: &mut [&mut Pending]) -> (Vec<u8>, i64) {
        let now = pending.iter().map(|p| p.ended).max().unwrap();
        mixer.mix(pending, now)
    }

    #[test]
    fn sounds_are_added_up_and_a_silent_one_does_not_hold_up_the_rest() {
        let mut mixer = Mixer::default();
        let (mut a, mut b) = (of(20_000.0, 30, 3 * TEN_MS), of(-300.0, 20, 2 * TEN_MS));
        assert_eq!(mix(&mut mixer, &mut [&mut a, &mut b]), (pcm(19_700, 10), TEN_MS));
        assert_eq!((a.sound.len(), b.sound.len()), (20 * MS, 10 * MS));

        let (mut mixer, mut a, mut none) = (Mixer::default(), of(5.0, 39, 39 * 10_000), Pending::default());
        assert!(mix(&mut mixer, &mut [&mut a, &mut none]).0.is_empty());
        a.add(even(5.0, 1).into_iter(), 4 * TEN_MS);
        assert_eq!(mix(&mut mixer, &mut [&mut a, &mut none]), (pcm(5, 30), 3 * TEN_MS));
        // A little that is left of it does not either.
        let mut rest = of(7.0, 3, 3 * TEN_MS);
        a.add(even(5.0, 30).into_iter(), 7 * TEN_MS);
        assert_eq!(samples(&mix(&mut mixer, &mut [&mut a, &mut rest]).0).len(), 30 * MS);
        assert!(rest.sound.is_empty());
    }

    #[test]
    fn it_tells_when_the_mix_ended() {
        let mut mixer = Mixer::default();
        // The second is fetched a little earlier.
        let (mut a, mut b) = (of(5.0, 40, 900_000), of(5.0, 30, 870_000));
        assert_eq!(mix(&mut mixer, &mut [&mut a, &mut b]), (pcm(10, 20), 770_000));
        b.add(even(5.0, 10).into_iter(), 970_000);
        assert_eq!(mix(&mut mixer, &mut [&mut a, &mut b]).1, 870_000);
    }

    #[test]
    fn one_alone_loses_nothing_that_waited_for_the_others() {
        let mut mixer = Mixer::default();
        let (mut a, mut b) = (of(5.0, 40, 4 * TEN_MS), of(5.0, 30, 4 * TEN_MS));
        mix(&mut mixer, &mut [&mut a, &mut b]);
        // The other program has ended.
        a.add(even(6.0, 10).into_iter(), 5 * TEN_MS);
        assert_eq!(mix(&mut mixer, &mut [&mut a]), (pcm(5, 20), 4 * TEN_MS));
        a.add(even(6.0, 10).into_iter(), 6 * TEN_MS);
        assert_eq!(mix(&mut mixer, &mut [&mut a]), (pcm(6, 10), 5 * TEN_MS));
        assert!(mix(&mut mixer, &mut [&mut a]).0.is_empty());
    }

    #[test]
    fn the_end_of_a_sound_does_not_wait_for_the_next_one() {
        for streams in [1, 2] {
            let mut mixer = Mixer::default();
            let mut all: Vec<Pending> = (0..streams).map(|_| of(3.0, 30, 3 * TEN_MS)).collect();
            let mut at = |now: i64, new: Option<f32>| {
                if let Some(v) = new {
                    all.iter_mut().for_each(|p| p.add(even(v, 20).into_iter(), now));
                }
                mixer.mix(&mut all.iter_mut().collect::<Vec<_>>(), now)
            };
            let v = 3 * streams;
            assert_eq!(at(3 * TEN_MS, None), (pcm(v, 20), 2 * TEN_MS));
            assert!(at(7 * TEN_MS, None).0.is_empty(), "it may only be late");
            assert_eq!(at(9 * TEN_MS, None), (pcm(v, 10), 3 * TEN_MS));
            assert!(at(20 * TEN_MS, None).0.is_empty());
            assert_eq!(at(500 * TEN_MS, Some(4.0)), (pcm(4 * streams, 10), 499 * TEN_MS));
        }
    }

    #[test]
    fn nobody_fetching_does_not_fill_the_memory() {
        let mut p = Pending::default();
        for i in 1..=30 {
            p.add(even(i as f32, 1_000).into_iter(), 0);
        }
        assert_eq!((p.sound.len(), p.sound[0]), (MOST, 21.0));
    }

    #[test]
    fn one_that_was_opened_later_fits_the_others() {
        // It took 300 ms, and meanwhile the first one went on.
        let mut mixer = Mixer::default();
        let mut first = Pending { sound: [even(1.0, 300), even(2.0, 20)].concat(), ended: 32 * TEN_MS };
        let mut second = of(50.0, 20, 32 * TEN_MS);
        let (mixed, ended) = mix(&mut mixer, &mut [&mut first, &mut second]);
        assert_eq!((mixed, ended), ([pcm(1, 300), pcm(52, 10)].concat(), 31 * TEN_MS));
        // It took 5 s. What the first one has comes a second at a time.
        let (mut mixer, mut first, mut second, mut all) = (Mixer::default(), Pending::default(), Pending::default(), Vec::new());
        for i in 1..=5 {
            first.add(even(i as f32, 1_000).into_iter(), 100 * i * TEN_MS);
            second.add(even(50.0, 20).into_iter(), (498 + 2 * i) * TEN_MS);
            all.extend(mixer.mix(&mut [&mut first, &mut second], 500 * TEN_MS).0);
        }
        assert_eq!(all, [pcm(1, 1_000), pcm(2, 1_000), pcm(3, 1_000), pcm(4, 1_000), pcm(5, 980), pcm(55, 10)].concat());
        // One that joins much later, and one that says nothing for a day.
        let day = 24 * 3_600 * 10_000_000;
        let (mut again, mut third) = (of(3.0, 10, 32 * TEN_MS), of(4.0, 60, day));
        let mixed = mix(&mut mixer, &mut [&mut again, &mut third]).0;
        assert!(mixed.len() <= MOST * 2 && mixed.ends_with(&pcm(4, 50)) && again.sound.is_empty());
    }

    #[test]
    fn one_that_was_held_up_is_back_in_time_without_a_click() {
        let wave = |from: usize, ms: usize| -> Vec<f32> {
            (from * 48..(from + ms) * 48).flat_map(|i| [((i as f32 * 0.03).sin() * 8_000.0).round(); 2]).collect()
        };
        let mut mixer = Mixer::default();
        let (mut punctual, mut late, mut all) = (Pending::default(), Pending::default(), Vec::new());
        for at in (0..1_000).step_by(20) {
            let now = (at + 20) as i64 * 10_000;
            punctual.add(even(0.0, 20).into_iter(), now);
            // Nothing for 200 ms, and then all of it.
            match at {
                0..400 | 600.. => late.add(wave(at, 20).into_iter(), now),
                580 => late.add(wave(400, 200).into_iter(), now),
                _ => {}
            }
            let (mixed, ended) = mixer.mix(&mut [&mut punctual, &mut late], now);
            all.extend(samples(&mixed));
            assert!(mixed.is_empty() || (now - ended) <= 5 * TEN_MS, "{} ms behind", (now - ended) / 10_000);
        }
        let expected: Vec<i16> = wave(0, 1_000).into_iter().map(to_i16).collect();
        assert_eq!(all[..380 * MS], expected[..380 * MS]);
        assert_eq!(all[620 * MS..], expected[620 * MS..all.len()], "in its place again");
        assert!(all[560 * MS..].windows(3).all(|w| (i32::from(w[2]) - i32::from(w[0])).abs() < 500));
    }

    #[test]
    fn what_is_too_loud_is_turned_down_and_not_cut() {
        // Two together, and one alone that goes beyond what fits.
        for streams in [2, 1] {
            let (mut mixer, mut out) = (Mixer::default(), Vec::new());
            let mut all: Vec<Pending> = (0..streams).map(|_| Pending::default()).collect();
            // Quiet, then loud from one piece to the next.
            for i in 1..=40 {
                let v = if (10..30).contains(&i) { 60_000.0 } else { 200.0 } / streams as f32;
                all.iter_mut().for_each(|p| p.add(even(v, 10).into_iter(), i * TEN_MS));
                out.extend(samples(&mixer.mix(&mut all.iter_mut().collect::<Vec<_>>(), i * TEN_MS).0));
            }
            let loud = &out[90 * MS..290 * MS];
            assert!(loud.iter().all(|v| (32_760..=32_767).contains(v)), "{:?}", loud.iter().min().zip(loud.iter().max()));
            assert_eq!(out[70 * MS], 200, "as it came before that");
            assert!((100..120).contains(&out[295 * MS]) && out[380 * MS] > out[295 * MS], "and slowly back up");
        }
    }

    #[test]
    fn nonsense_from_a_program_does_no_harm() {
        let mut mixer = Mixer::default();
        let mut p = Pending::default();
        p.add([f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e30].repeat(480).into_iter(), 2 * TEN_MS);
        mix(&mut mixer, &mut [&mut p]);
        for i in 3..200 {
            p.add(even(700.0, 10).into_iter(), i * TEN_MS);
            if i > 150 {
                assert_eq!(mix(&mut mixer, &mut [&mut p]).0, pcm(700, 10), "{i}");
            } else {
                mix(&mut mixer, &mut [&mut p]);
            }
        }
    }
}
