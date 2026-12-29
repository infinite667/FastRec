//! Reads a clip's sound for re-encoding, piece by piece and exact to the
//! sample: the ready-made mix, or the separate tracks at chosen volumes. Media
//! Foundation must be running on the thread that uses it.

use std::path::Path;

use windows::Win32::Media::MediaFoundation::*;

use super::source::{open_reader, seek};
use crate::remuxer::{is_mix_track_name, probe_mp4_audio_track_names, AacEncoder, Stem, MIX_TRACK_NAME};
use crate::audio::limiter::{to_i16, Limiter, AHEAD};

const RATE: i64 = 48_000;
/// The least that Windows' encoder knows. Plenty for one sound by itself.
const STEM_BYTES_PER_SEC: u32 = 12_000;
/// Below this nobody hears anything: -66 dB.
const SILENT: u16 = 16;

struct Track {
    reader: IMFSourceReader,
    stream: u32,
    gain: f32,
    /// Decoded, not yet used: interleaved stereo.
    ready: Vec<i16>,
    /// Position of the end of `ready`, in samples from the start point.
    end: i64,
    start: i64,
    done: bool,
}

/// The separate sounds of a clip, small, and what to call all of them together.
#[derive(Default)]
pub(crate) struct Stems {
    pub mix: String,
    pub tracks: Vec<Stem>,
}

impl Stems {
    /// Leaves out tracks in which nothing is heard. One that is left alone is
    /// the same as the mix, so then there is only that one.
    pub(crate) fn of(path: &Path, streams: &[u32], start_secs: f64, secs: f64, cancelled: &dyn Fn() -> bool) -> Self {
        let names = probe_mp4_audio_track_names(path);
        let has_mix = names.len() >= 2 && is_mix_track_name(&names[0]);
        let first = names.first().filter(|n| !n.is_empty()).cloned().unwrap_or_else(|| MIX_TRACK_NAME.to_owned());
        let apart = if has_mix { &names[1..] } else { &names[..] };
        if apart.len() < 2 {
            return Self { mix: apart.first().cloned().unwrap_or(first), tracks: Vec::new() };
        }
        let alone = |n: usize| (0..apart.len()).map(|i| (i, f32::from(u8::from(i == n)))).collect::<Vec<_>>();
        let mut tracks: Vec<Stem> = Vec::new();
        for (n, name) in apart.iter().enumerate() {
            let Some(mut sound) = Sound::open(path, streams, (start_secs * 1e7) as i64, secs, Some(&alone(n))) else { continue };
            let Some(mut encoder) = AacEncoder::new(STEM_BYTES_PER_SEC) else { continue };
            let (mut packets, mut heard) = (Vec::new(), false);
            while let Some(pcm) = sound.read(48_000) {
                if cancelled() {
                    return Self::default();
                }
                heard = heard || pcm.as_chunks::<2>().0.iter().any(|s| i16::from_le_bytes(*s).unsigned_abs() > SILENT);
                encoder.push(&pcm, &mut packets);
            }
            encoder.finish(&mut packets);
            if heard {
                tracks.push(Stem { name: name.clone(), config: encoder.config.clone(), packets });
            }
        }
        match tracks.len() {
            0 => Self { mix: MIX_TRACK_NAME.to_owned(), tracks },
            1 => Self { mix: tracks.remove(0).name, tracks },
            _ => Self { mix: MIX_TRACK_NAME.to_owned(), tracks },
        }
    }

    pub(crate) fn bytes(&self) -> u64 {
        self.tracks.iter().map(Stem::bytes).sum()
    }
}

pub struct Sound {
    tracks: Vec<Track>,
    left: i64,
    limiter: Limiter,
}

impl Sound {
    /// Sound of `path` for `secs` seconds from `start_100ns`. `streams` as
    /// listed by Media Foundation. With `stem_gains` (track number without the
    /// mix, volume) the separate tracks are mixed. `None` = nothing to hear.
    pub fn open(path: &Path, streams: &[u32], start_100ns: i64, secs: f64, stem_gains: Option<&[(usize, f32)]>) -> Option<Self> {
        let names = crate::remuxer::probe_mp4_audio_track_names(path);
        let has_mix = names.len() >= 2 && crate::remuxer::is_mix_track_name(&names[0]);
        // Media Foundation lists the sound streams of an MP4 last to first, those
        // of an MKV in order.
        let mut order = streams.to_vec();
        if !crate::remuxer::is_mkv(path) {
            order.reverse();
        }
        let picked: Vec<(usize, u32)> = match (has_mix, stem_gains) {
            (true, None) => order.into_iter().take(1).enumerate().collect(),
            (true, Some(_)) => order.into_iter().skip(1).enumerate().collect(),
            (false, _) => order.into_iter().enumerate().collect(),
        };
        let mut tracks = Vec::new();
        for (i, stream) in picked {
            let gain = stem_gains.and_then(|g| g.iter().find(|x| x.0 == i)).map_or(1.0, |x| x.1).clamp(0.0, crate::audio::loudness::MOST);
            if gain <= 0.001 {
                continue;
            }
            match Track::open(path, stream, start_100ns, gain) {
                Ok(t) => tracks.push(t),
                Err(e) => crate::log::warn("transcode", &format!("sound track {i}: {e}")),
            }
        }
        (!tracks.is_empty()).then(|| Self { tracks, left: (secs * RATE as f64) as i64, limiter: Limiter::default() })
    }

    /// The next `samples` stereo samples as s16 bytes; `None` at the end.
    pub fn read(&mut self, samples: usize) -> Option<Vec<u8>> {
        let n = (samples as i64).min(self.left) as usize;
        if n == 0 {
            return None;
        }
        // More than is asked for: the limiter wants to know what comes next.
        let mut sum = vec![0.0_f32; (n + AHEAD) * 2];
        let mut any = false;
        for t in &mut self.tracks {
            t.fill(n + AHEAD);
            for (s, v) in sum.iter_mut().zip(&t.ready) {
                *s += f32::from(*v) * t.gain;
            }
            let have = t.ready.len().min(n * 2);
            any |= have > 0 || !t.done;
            t.ready.drain(..have);
        }
        if !any {
            return None;
        }
        self.left -= n as i64;
        self.limiter.run(&mut sum, n);
        Some(sum[..n * 2].iter().flat_map(|v| to_i16(*v).to_le_bytes()).collect())
    }
}

impl Track {
    fn open(path: &Path, stream: u32, start_100ns: i64, gain: f32) -> Result<Self, String> {
        // SAFETY: COM calls with checked results.
        unsafe {
            let reader = open_reader(path, None)?;
            let _ = reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false);
            let set = || -> windows::core::Result<()> {
                reader.SetStreamSelection(stream, true)?;
                let t = MFCreateMediaType()?;
                t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                t.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
                t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
                t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE as u32)?;
                t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
                reader.SetCurrentMediaType(stream, None, &t)?;
                // Begin a little early: the first packet after a jump only
                // warms the decoder up.
                if start_100ns > 100_000 {
                    seek(&reader, (start_100ns - 1_000_000).max(0))?;
                }
                Ok(())
            };
            set().map_err(|e| e.to_string())?;
            Ok(Self {
                reader,
                stream,
                gain,
                ready: Vec::new(),
                end: 0,
                start: start_100ns * RATE / 10_000_000,
                done: false,
            })
        }
    }

    /// Decodes until `samples` stereo samples are ready or the track ends.
    fn fill(&mut self, samples: usize) {
        while !self.done && self.ready.len() < samples * 2 {
            let (mut flags, mut ts, mut sample) = (0_u32, 0_i64, None);
            // SAFETY: COM calls; the buffer is unlocked after copying.
            unsafe {
                let r = self.reader.ReadSample(self.stream, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample));
                if r.is_err() {
                    self.done = true;
                    return;
                }
                if let Some(buf) = sample.and_then(|s: IMFSample| s.ConvertToContiguousBuffer().ok()) {
                    let (mut p, mut len) = (std::ptr::null_mut(), 0_u32);
                    if buf.Lock(&mut p, None, Some(&mut len)).is_ok() {
                        self.place(std::slice::from_raw_parts(p, len as usize), ts);
                        let _ = buf.Unlock();
                    }
                }
            }
            self.done |= flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0;
        }
    }

    /// Adds decoded sound at its own time: cut where it begins too early,
    /// silence where there is a gap.
    fn place(&mut self, pcm: &[u8], ts: i64) {
        let at = (ts * RATE + 5_000_000).div_euclid(10_000_000) - self.start;
        let count = (pcm.len() / 4) as i64;
        // Rounded times wander by a sample or two; that is no gap.
        let gap = at - self.end;
        let at = if gap.abs() < 48 && self.end > 0 { self.end } else { at };
        let skip = (self.end - at).clamp(0, count);
        if at > self.end {
            let silence = (at - self.end).min(RATE * 600) as usize * 2;
            self.ready.resize(self.ready.len() + silence, 0);
        }
        self.ready.extend(pcm[skip as usize * 4..count as usize * 4].as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b)));
        self.end = self.end.max(at + count);
    }
}
