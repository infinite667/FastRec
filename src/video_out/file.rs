//! The MP4 that encoders outside of Media Foundation write into, with its sound.

use std::collections::VecDeque;
use std::path::Path;

use super::{Packet, Settings};
use crate::remuxer::{AacEncoder, Mp4Writer, AAC_FRAME};

pub(super) struct File {
    mp4: Mp4Writer,
    aac: Option<AacEncoder>,
    /// AAC packets waiting for the video to catch up.
    sound: VecDeque<Vec<u8>>,
    fresh: Vec<Vec<u8>>,
}

impl File {
    pub(super) fn create(path: &Path, s: &Settings, header: &[u8]) -> Result<Self, String> {
        let frames = (s.secs * s.fps).ceil() as u64 + 8;
        let packets = if s.audio_bps > 0 { (s.secs * 48_000.0) as u64 / AAC_FRAME + 4 } else { 0 };
        let mut mp4 = Mp4Writer::create(path, s.codec, s.width, s.height, frames, packets)?;
        mp4.set_header(header);
        let aac = match s.audio_bps {
            0 => None,
            bps => Some(AacEncoder::new(bps / 8).ok_or("no AAC encoder")?),
        };
        if let Some(a) = &aac {
            mp4.set_audio_config(&a.config);
        }
        Ok(Self { mp4, aac, sound: VecDeque::new(), fresh: Vec::new() })
    }

    pub(super) fn push_audio(&mut self, pcm: &[u8]) {
        if let Some(a) = &mut self.aac {
            a.push(pcm, &mut self.fresh);
            self.sound.extend(self.fresh.drain(..));
        }
    }

    /// Writes a finished frame, after the sound that belongs before it.
    pub(super) fn write(&mut self, p: &Packet) -> Result<(), String> {
        while self.mp4.audio_secs() <= p.pts_100ns as f64 / 1e7 {
            let Some(a) = self.sound.pop_front() else { break };
            self.mp4.write_audio(&a)?;
        }
        self.mp4.write_video(&p.data, p.pts_100ns, p.key)
    }

    /// After the last frame, which shows for `last` (100 ns). Gives the file's size.
    pub(super) fn finish(mut self, last: i64) -> Result<u64, String> {
        if let Some(a) = &mut self.aac {
            a.finish(&mut self.fresh);
            self.sound.extend(self.fresh.drain(..));
        }
        for p in std::mem::take(&mut self.sound) {
            self.mp4.write_audio(&p)?;
        }
        self.mp4.finish(last)
    }
}
