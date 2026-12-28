//! Noise reduction for the microphone: RNNoise, a small neural network that
//! runs on the CPU. What it leaves over between words, like the click of a key,
//! is turned down as well.

use std::collections::VecDeque;

use nnnoiseless::DenoiseState;

use super::limiter::to_i16;

/// Frames the network works on at a time: 10 ms.
const PIECE: usize = DenoiseState::FRAME_SIZE;
/// From here on the network counts as sure of a voice. It says 0.9 and more
/// for speech and hardly ever 0.3 for keys, but laughing is somewhere between.
const VOICE: f32 = 0.3;
/// Pieces it looks ahead, so that no word loses its start.
const AHEAD: usize = 6;
/// Pieces it waits after a voice, so that none loses its end.
const AFTER: usize = 40;
/// Between words: 20 dB down, within 0.2 s, and back up in 20 ms.
const BETWEEN: f32 = 0.1;
const DOWN: f32 = 1.0 / 9_600.0;
const UP: f32 = 1.0 / 960.0;
/// From the sound as it came to the clean one, and back: 20 ms.
const SWITCH: f32 = 1.0 / 960.0;

type Frame = [f32; 2];

pub(super) struct Denoise {
    net: Box<DenoiseState<'static>>,
    /// Not enough for a piece yet.
    waiting: Vec<Frame>,
    /// The piece the network got last. It is done with it one piece later.
    last: Option<Vec<Frame>>,
    /// As they came and clean, until it is known what follows.
    done: VecDeque<(Vec<Frame>, Vec<f32>)>,
    /// Pieces until it counts as a pause.
    voice_for: usize,
    level: f32,
    /// How much of the clean sound is heard: 0 to 1.
    share: f32,
}

impl Denoise {
    pub(super) fn new() -> Self {
        Self {
            net: DenoiseState::new(),
            waiting: Vec::new(),
            last: None,
            done: VecDeque::new(),
            voice_for: AHEAD + AFTER,
            level: 1.0,
            share: 0.0,
        }
    }

    /// Frames that went in and did not come out yet.
    pub(super) fn held(&self) -> usize {
        (self.done.len() + usize::from(self.last.is_some())) * PIECE + self.waiting.len()
    }

    /// 48 kHz, stereo, 16 bit. The result is the same sound, a little later.
    /// While it is not `on`, it goes back to the sound as it came.
    pub(super) fn process(&mut self, pcm: &[u8], on: bool) -> Vec<u8> {
        self.waiting.extend(pcm.as_chunks::<4>().0.iter().map(|f| {
            [i16::from_le_bytes([f[0], f[1]]), i16::from_le_bytes([f[2], f[3]])].map(f32::from)
        }));
        let mut out = Vec::with_capacity(pcm.len());
        let mut waiting = std::mem::take(&mut self.waiting);
        let full = waiting.len() / PIECE * PIECE;
        for piece in waiting[..full].chunks_exact(PIECE) {
            self.clean(piece);
            if self.done.len() > AHEAD {
                self.give(&mut out, on);
            }
        }
        waiting.drain(..full);
        self.waiting = waiting;
        out
    }

    /// It is not needed any more: nothing of the clean sound is heard.
    pub(super) fn is_over(&self) -> bool {
        self.share == 0.0
    }

    /// All that is left, as it came.
    pub(super) fn rest(self) -> Vec<u8> {
        let done = self.done.into_iter().flat_map(|(dry, _)| dry);
        done.chain(self.last.into_iter().flatten()).chain(self.waiting).flat_map(bytes).collect()
    }

    fn clean(&mut self, piece: &[Frame]) {
        let mono: Vec<f32> = piece.iter().map(|f| (f[0] + f[1]) * 0.5).collect();
        let mut clean = vec![0.0; PIECE];
        let sure = self.net.process_frame(&mut clean, &mono);
        self.voice_for = if sure >= VOICE { AHEAD + AFTER } else { self.voice_for.saturating_sub(1) };
        // Before the first piece there was nothing: only an artefact comes out.
        if let Some(dry) = self.last.replace(piece.to_vec()) {
            self.done.push_back((dry, clean));
        }
    }

    fn give(&mut self, out: &mut Vec<u8>, on: bool) {
        let Some((dry, clean)) = self.done.pop_front() else { return };
        let level = if self.voice_for > 0 { 1.0 } else { BETWEEN };
        let share = if on { 1.0 } else { 0.0 };
        for (dry, clean) in dry.into_iter().zip(clean) {
            self.level += (level - self.level).clamp(-DOWN, UP);
            self.share += (share - self.share).clamp(-SWITCH, SWITCH);
            let clean = clean * self.level;
            out.extend(bytes(dry.map(|v| v + (clean - v) * self.share)));
        }
    }
}

fn bytes(frame: Frame) -> [u8; 4] {
    let [l, r] = frame.map(|v| to_i16(v).to_le_bytes());
    [l[0], l[1], r[0], r[1]]
}
