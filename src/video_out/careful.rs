//! Encoding on the processor with x264 and SVT-AV1 (`crate::codecs`). Much slower
//! than a graphics card, and much better at the same size.

use std::path::Path;

use super::file::File;
use super::{Packet, Rate, Settings, KEY_SECS};
use crate::codecs::{Coded, Encoder, Kind, Pass, Setup};
use crate::config::VideoCodec;

pub(super) struct CarefulSink {
    enc: Encoder,
    /// None while a first pass only looks.
    file: Option<File>,
    /// When each picture shows; the encoder only knows their numbers.
    times: Vec<i64>,
    done: Vec<Coded>,
}

/// How thorough each encoder works, so that it ends in about three minutes. For
/// x264 6 ("slow") down to 2 ("veryfast"), for SVT-AV1 6 up to 10, the quickest,
/// and down to 4 while that is done in time too: 2 of 100 points better.
fn effort(kind: Kind, pixels: f64, cores: usize) -> i32 {
    const PATIENCE: f64 = 180.0;
    // Pixels in a second that one core of a laptop from 2021 gets done with 6.
    let speed = if kind == Kind::H264 { 7.9e6 } else { 4.9e6 };
    let secs = pixels / speed / cores.clamp(1, 16) as f64;
    // Only for what is quick anyway: nobody waits longer than for the usual clip.
    if kind == Kind::Av1 && secs * 1.55 <= PATIENCE / 2.0 {
        return if secs * 1.55 * 1.55 <= PATIENCE / 2.0 { 4 } else { 5 };
    }
    // Each step is about 1.4 times as fast as the one before.
    let steps = ((secs / PATIENCE).max(1.0).ln() / 1.4_f64.ln()).ceil().min(4.0) as i32;
    if kind == Kind::H264 { 6 - steps } else { 6 + steps }
}

impl CarefulSink {
    pub(super) fn open(path: &Path, s: &Settings, pass: Pass) -> Result<Self, String> {
        let kind = match s.codec {
            VideoCodec::H264 => Kind::H264,
            VideoCodec::Av1 => Kind::Av1,
            VideoCodec::Hevc => return Err("no HEVC encoder for the processor".to_owned()),
        };
        let (bps, crf) = match s.rate {
            Rate::Bitrate(bps) => (bps, 0),
            Rate::Quality(crf) => (0, crf),
        };
        let cores = crate::limits::cores();
        let pixels = f64::from(s.width) * f64::from(s.height) * s.fps * s.secs;
        let effort = effort(kind, pixels, cores);
        // The quicker ways lose a little more at the same number.
        let crf = if kind == Kind::Av1 { crf.saturating_sub((effort - 6).max(0) as u8) } else { crf };
        let setup = Setup { kind, width: s.width, height: s.height, fps: s.fps, bps, crf, key_secs: key_secs(kind), effort, cores, pass };
        let mut enc = Encoder::open(setup)?;
        let file = match pass {
            Pass::Look(_) => None,
            _ => Some(File::create(path, s, &enc.header()?)?),
        };
        Ok(Self { enc, file, times: Vec::new(), done: Vec::new() })
    }

    pub(super) fn push_audio(&mut self, pcm: &[u8]) {
        if let Some(f) = &mut self.file {
            f.push_audio(pcm);
        }
    }

    /// NV12 of the very size, rows without gaps.
    pub(super) fn write_nv12(&mut self, nv12: &[u8], stride: usize, pts_100ns: i64) -> Result<(), String> {
        self.times.push(pts_100ns);
        self.enc.frame(nv12, stride, &mut self.done)?;
        self.write_ready()
    }

    fn write_ready(&mut self) -> Result<(), String> {
        for c in self.done.drain(..) {
            let pts_100ns = *self.times.get(c.n).ok_or("the encoder made up a picture")?;
            if let Some(f) = &mut self.file {
                f.write(&Packet { data: c.data, pts_100ns, key: c.key })?;
            }
        }
        Ok(())
    }

    pub(super) fn finish(mut self, last: i64) -> Result<u64, String> {
        self.enc.finish(&mut self.done)?;
        self.write_ready()?;
        self.file.map_or(Ok(0), |f| f.finish(last))
    }
}

/// Full pictures cost AV1 the most when there are few bits. It is only for
/// copies, which are cut less often.
fn key_secs(kind: Kind) -> f64 {
    if kind == Kind::Av1 { KEY_SECS * 2.0 } else { KEY_SECS }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video_out::{Backend, VideoOut};

    /// B-frames come out in another order than they are shown in.
    #[test]
    fn every_picture_keeps_its_time() {
        if !crate::codecs::there() {
            return assert!(std::env::var_os("CI").is_none());
        }
        let (w, h) = (320_u32, 180_u32);
        for codec in [VideoCodec::H264, VideoCodec::Av1] {
            let path = std::env::temp_dir().join(format!("fastrec-careful-{codec:?}-{}.mp4", std::process::id()));
            let settings = Settings { width: w, height: h, fps: 30.0, codec, rate: Rate::Bitrate(300_000), audio_bps: 0, secs: 3.0, tune: None };
            let mut out = VideoOut::open(&path, settings, Backend::Careful, None).unwrap();
            // Twice as large as wanted, and with a gap like a clip of a busy game.
            let times: Vec<i64> = (0..90).filter(|n| !(40..43).contains(n)).map(|n| n * 333_333).collect();
            for t in &times {
                let shift = (t / 166_666) as usize;
                let picture: Vec<u8> = (0..(w * h * 4) as usize)
                    .flat_map(|i| [((i % (w as usize * 2) + shift) ^ (i / (w as usize * 2))) as u8; 3].into_iter().chain([255]))
                    .collect();
                out.push_bgra(&picture, w as usize * 8, w * 2, h * 2, *t).unwrap();
            }
            assert_eq!(out.finish().unwrap().frames, times.len() as u64);
            let meta = crate::remuxer::probe_mp4_metadata(&path).unwrap();
            assert_eq!((meta.width, meta.height), (w, h));
            let shown = crate::remuxer::probe_mp4_frame_times(&path);
            assert_eq!(shown.len(), times.len(), "{codec:?}");
            assert!(shown.iter().zip(&times).all(|(a, b)| (f64::from(*a as f32) - *b as f64 / 1e7).abs() < 0.002), "{codec:?}: {shown:?}");
            if std::env::var_os("FASTREC_TEST_KEEP").is_none() {
                std::fs::remove_file(&path).unwrap();
            }
        }
    }

    #[test]
    fn long_clips_do_not_take_for_ever() {
        let two_minutes = |w: f64, h: f64, fps: f64, cores| effort(Kind::Av1, w * h * fps * 120.0, cores);
        assert_eq!(two_minutes(1920.0, 1080.0, 30.0, 12), 6);
        assert_eq!(two_minutes(1920.0, 1080.0, 60.0, 12), 8);
        assert_eq!(two_minutes(1920.0, 1080.0, 30.0, 4), 9);
        assert_eq!(two_minutes(3840.0, 2160.0, 60.0, 4), 10);
        // Half a minute is done in time with more care.
        assert_eq!(effort(Kind::Av1, 1920.0 * 1080.0 * 30.0 * 70.0, 12), 6);
        assert_eq!(effort(Kind::Av1, 1920.0 * 1080.0 * 30.0 * 30.0, 12), 4);
        assert_eq!(effort(Kind::H264, 1920.0 * 1080.0 * 30.0 * 120.0, 12), 6);
        assert_eq!(effort(Kind::H264, 1920.0 * 1080.0 * 30.0 * 1800.0, 12), 2);
    }
}
