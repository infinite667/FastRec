//! The sound test in Settings and in the first start: records some seconds of
//! the microphone and of what the PC plays, then plays them the way a clip
//! would sound, over and over, while the volumes can still be changed. It has
//! streams of its own, so the recorder is never touched, and it ends by itself
//! when nobody has looked at it for a moment (the page was closed).

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use super::limiter::{self, Limiter};
use super::mic_fx::MicFx;
use super::out::PcmOut;
use super::SoundStream;

/// How long the test records.
pub const SECS: f32 = 6.0;
const IDLE_AFTER: Duration = Duration::from_millis(1500);
const STEP: Duration = Duration::from_millis(20);
const RATE: usize = 48_000;
/// Frames mixed at once, and how far ahead of what is heard: changes of the
/// volume are heard after that.
const PIECE: usize = 960;
const AHEAD: usize = 4 * PIECE;
/// The recording of the PC may be this much behind before it counts as a pause.
const LATE: usize = RATE / 5;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Hear {
    #[default]
    Both,
    Mic,
    Pc,
}

/// Read live while it plays.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Wishes {
    /// Factors: 1.0 is as it was recorded.
    pub mic: f32,
    pub pc: f32,
    pub reduce_noise: bool,
    pub hear: Hear,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Phase {
    /// The devices are being opened.
    #[default]
    Opening,
    /// Seconds left.
    Recording(f32),
    /// How far it is, 0 to 1.
    Playing(f32),
    Ended,
    /// The microphone could not be opened, or was unplugged.
    Failed,
}

/// Loudest moment of right now, before the volumes. 1.0 is the most there is.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Levels {
    pub mic: f32,
    pub pc: f32,
}

/// How loud both were in the test, in dB, before the volumes. `None` if there
/// was nothing to hear.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Loudness {
    pub mic: Option<f32>,
    pub pc: Option<f32>,
}

#[derive(Default)]
struct State {
    phase: Phase,
    levels: Levels,
    loudness: Option<Loudness>,
    wishes: Wishes,
    looked_at: Option<Instant>,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    stop: AtomicBool,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn goes_on(&self) -> bool {
        let seen = self.lock().looked_at.is_some_and(|at| at.elapsed() < IDLE_AFTER);
        seen && !self.stop.load(Ordering::Relaxed)
    }
}

pub struct SoundCheck {
    shared: Arc<Shared>,
}

impl SoundCheck {
    /// Starts with these devices (names from the device lists).
    pub fn start(microphone: &str, output: &str, wishes: Wishes) -> Self {
        let shared = Arc::new(Shared::default());
        {
            let mut s = shared.lock();
            (s.wishes, s.looked_at) = (wishes, Some(Instant::now()));
        }
        let (s, microphone, output) = (shared.clone(), microphone.to_owned(), output.to_owned());
        std::thread::spawn(move || {
            let end = match record(&s, &microphone, &output) {
                Some(take) => {
                    s.lock().loudness = Some(take.loudness());
                    play(&s, &take);
                    Phase::Ended
                }
                None if s.stop.load(Ordering::Relaxed) => Phase::Ended,
                None => Phase::Failed,
            };
            let mut s = s.lock();
            (s.phase, s.levels) = (end, Levels::default());
        });
        Self { shared }
    }

    /// Tells what is wanted, and that somebody is still looking.
    pub fn look(&self, wishes: Wishes) -> (Phase, Levels) {
        let mut s = self.shared.lock();
        (s.wishes, s.looked_at) = (wishes, Some(Instant::now()));
        (s.phase, s.levels)
    }

    pub fn loudness(&self) -> Option<Loudness> {
        self.shared.lock().loudness
    }
}

impl Drop for SoundCheck {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
    }
}

/// What was recorded: 48 kHz, stereo, 16 bit.
#[derive(Default)]
struct Take {
    mic: Vec<i16>,
    /// The same with the noise reduction.
    clean: Vec<i16>,
    pc: Vec<i16>,
}

fn samples(pcm: &[u8]) -> impl Iterator<Item = i16> + '_ {
    pcm.as_chunks::<2>().0.iter().map(|v| i16::from_le_bytes(*v))
}

fn peak(sound: &[i16]) -> f32 {
    f32::from(sound.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0)) / 32_768.0
}

/// Up at once, down smoothly.
fn fall(level: &mut f32, now: f32) {
    *level = now.max(*level * 0.85);
}

fn record(s: &Shared, microphone: &str, output: &str) -> Option<Take> {
    let mut mic = SoundStream::of_chosen_microphone(microphone)?;
    // Without it the microphone can still be heard.
    let mut pc = SoundStream::of_chosen_output(output);
    let mut take = Take::default();
    let mut effects = MicFx::default();
    let wanted = (SECS * RATE as f32) as usize;
    let started = Instant::now();
    let mut levels = Levels::default();
    while take.mic.len() / 2 < wanted {
        if !s.goes_on() {
            s.stop.store(true, Ordering::Relaxed);
            return None;
        }
        let from = take.mic.len();
        take.clean.extend(samples(&effects.process(mic.read(1.0).0, true)));
        take.mic.extend(samples(mic.last()));
        if mic.lost {
            return None;
        }
        let pc_from = take.pc.len();
        if let Some(pc) = &mut pc {
            take.pc.extend(samples(pc.read(1.0).0));
        }
        fall(&mut levels.mic, peak(&take.mic[from..]));
        fall(&mut levels.pc, peak(&take.pc[pc_from..]));
        // Nothing comes while nothing plays.
        let now = (started.elapsed().as_secs_f32() * RATE as f32) as usize;
        let at_least = now.saturating_sub(LATE) * 2;
        if take.pc.len() < at_least {
            take.pc.resize(at_least, 0);
        }
        let mut state = s.lock();
        state.phase = Phase::Recording((SECS - take.mic.len() as f32 / 2.0 / RATE as f32).max(0.0));
        state.levels = levels;
        drop(state);
        // A microphone that gives nothing at all.
        if now > wanted + 3 * RATE {
            return None;
        }
        std::thread::sleep(STEP);
    }
    // The noise reduction is a little behind.
    let rest = vec![0; effects.held() * 4];
    take.clean.extend(samples(&effects.process(&rest, true)));
    for track in [&mut take.mic, &mut take.clean, &mut take.pc] {
        track.resize(wanted * 2, 0);
    }
    Some(take)
}

impl Take {
    fn mix(&self, wishes: &Wishes, from: usize, to: usize) -> Vec<f32> {
        let mic = if wishes.hear == Hear::Pc { 0.0 } else { wishes.mic };
        let pc = if wishes.hear == Hear::Mic { 0.0 } else { wishes.pc };
        let voice = if wishes.reduce_noise { &self.clean } else { &self.mic };
        let end = |track: &[i16]| track[(from * 2).min(track.len())..(to * 2).min(track.len())].to_vec();
        end(voice).iter().zip(end(&self.pc)).map(|(m, p)| f32::from(*m) * mic + f32::from(p) * pc).collect()
    }

    fn levels(&self, wishes: &Wishes, from: usize) -> Levels {
        let voice = if wishes.reduce_noise { &self.clean } else { &self.mic };
        let part = |track: &[i16]| peak(&track[(from * 2).min(track.len())..((from + PIECE) * 2).min(track.len())]);
        Levels { mic: part(voice), pc: part(&self.pc) }
    }

    fn loudness(&self) -> Loudness {
        Loudness { mic: loudness_of(&self.clean), pc: loudness_of(&self.pc) }
    }
}

/// The average of the louder moments, so that pauses do not count.
fn loudness_of(sound: &[i16]) -> Option<f32> {
    let power = |piece: &[i16]| piece.iter().map(|v| (f64::from(*v) / 32_768.0).powi(2)).sum::<f64>() / piece.len() as f64;
    let mut moments: Vec<f64> = sound.chunks(RATE / 10).map(power).collect();
    moments.sort_by(|a, b| b.total_cmp(a));
    moments.truncate((moments.len() / 3).max(1));
    let mean = moments.iter().sum::<f64>() / moments.len().max(1) as f64;
    let db = 10.0 * mean.max(1e-12).log10() as f32;
    (db > -60.0).then_some(db)
}

fn play(s: &Shared, take: &Take) {
    let out = PcmOut::open(Arc::new(AtomicU32::new(1.0_f32.to_bits())));
    let length = take.mic.len() / 2;
    let mut limiter = Limiter::default();
    let mut queued = 0;
    while s.goes_on() && length > 0 {
        let heard = out.played_bytes() as usize / 4;
        while queued < heard + AHEAD {
            let wishes = s.lock().wishes;
            let at = queued % length;
            let to = (at + PIECE).min(length);
            let mut piece = take.mix(&wishes, at, to + limiter::AHEAD);
            limiter.run(&mut piece, to - at);
            let pcm: Vec<u8> = piece[..(to - at) * 2].iter().flat_map(|v| limiter::to_i16(*v).to_le_bytes()).collect();
            out.push_pcm(&pcm);
            queued += to - at;
        }
        let at = heard % length;
        let mut state = s.lock();
        state.phase = Phase::Playing(at as f32 / length as f32);
        let now = take.levels(&state.wishes, at);
        fall(&mut state.levels.mic, now.mic);
        fall(&mut state.levels.pc, now.pc);
        drop(state);
        std::thread::sleep(STEP);
    }
    out.flush();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(level: f32, frames: usize) -> Vec<i16> {
        (0..frames * 2).map(|i| ((i / 2) as f32 * 0.05).sin() * level * 32_000.0).map(|v| v as i16).collect()
    }

    #[test]
    fn only_what_is_wanted_is_heard_and_as_loud_as_wanted() {
        let take = Take { mic: vec![100; 200], clean: vec![10; 200], pc: vec![1_000; 200] };
        let mix = |wishes| take.mix(&wishes, 0, 100)[0];
        let both = Wishes { mic: 2.0, pc: 0.5, ..Default::default() };
        assert_eq!(mix(both), 700.0);
        assert_eq!(mix(Wishes { hear: Hear::Mic, ..both }), 200.0);
        assert_eq!(mix(Wishes { hear: Hear::Pc, ..both }), 500.0);
        assert_eq!(mix(Wishes { reduce_noise: true, hear: Hear::Mic, ..both }), 20.0);
        assert_eq!(take.mix(&both, 90, 300).len(), 20, "not past its end");
    }

    #[test]
    fn pauses_do_not_make_a_voice_quieter() {
        let all = loudness_of(&tone(0.5, RATE * 3)).unwrap();
        assert!((all + 9.2).abs() < 0.3, "{all}");
        let mut spoken = tone(0.5, RATE);
        spoken.resize(RATE * 6, 0);
        let with_pauses = loudness_of(&spoken).unwrap();
        assert!((with_pauses - all).abs() < 0.3, "{with_pauses}");
        assert_eq!(loudness_of(&vec![0; RATE]), None);
    }
}
