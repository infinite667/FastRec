//! Runs a compression: picks an encoder, encodes, checks the size and corrects
//! it once from what was measured. Decoding, sound, planning and encoding live
//! in their own modules.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;

use super::plan::{self, Plan};
use super::sound::{Sound, Stems};
use super::source::{self, Info, Picker, Pixels, Source};
use super::{KEEP, CompressCodec, CompressOptions, CompressSource};
use crate::codecs::{forget_notes, Pass};
use crate::config::VideoCodec;
use crate::remuxer::{add_stems, edit_mp4_lossless, ClipEditSpec};
use crate::video_out::{attempts, careful_attempts, Backend, Gpu, MediaFoundation, Rate, Settings, Tune, VideoOut};

const CANCELLED: &str = "Cancelled";
/// Shortest stretch in seconds, as when trimming a clip.
const SHORTEST: f32 = 0.2;
/// Encodes at most this often: the first try and corrections.
const PASSES: u32 = 5;

/// A file that is deleted unless it is kept.
struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

impl Temp {
    fn new(out: &Path) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        Self(out.with_extension(format!("{}-{n}.tmp.mp4", std::process::id())))
    }
}

/// For developer checks: encoder settings and the first encoder to try.
#[derive(Clone, Copy, Default)]
pub(crate) struct Force {
    pub tune: Option<Tune>,
    pub backend: Option<Backend>,
    /// Decode without the GPU too.
    pub cpu_frames: bool,
}

pub(super) struct Job<'a> {
    pub src: &'a Path,
    pub out: &'a Path,
    pub options: CompressOptions,
    pub trim: Option<(f32, f32)>,
    pub secs_hint: f32,
    pub progress: &'a Arc<AtomicU32>,
    pub cancel: &'a AtomicBool,
    pub stem_gains: Option<&'a [(usize, f32)]>,
    pub force: Force,
    /// The result takes the place of the clip: it keeps the separate sound
    /// tracks, behind the mix, and the size of the picture.
    pub stays: bool,
}

/// The part of the clip to encode, in seconds.
struct Part {
    start: f64,
    end: f64,
    /// Frames that will be encoded per second of it, on average.
    fps: f64,
}

/// What a first pass saw, for the second one, and at which size of the picture.
struct Notes {
    file: PathBuf,
    of: Option<(u32, u32, u32)>,
}

impl Drop for Notes {
    fn drop(&mut self) {
        forget_notes(&self.file);
    }
}

impl Job<'_> {
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Acquire)
    }

    pub fn run(&self) -> Result<(PathBuf, u64), String> {
        if !self.src.is_file() {
            return Err("The clip file does not exist".to_owned());
        }
        if self.cancelled() {
            return Err(CANCELLED.to_owned());
        }
        if let Some(dir) = self.out.parent() {
            fs::create_dir_all(dir).map_err(|e| format!("create folder: {e}"))?;
        }
        self.progress.store(1, Ordering::Release);
        let _mf = MediaFoundation::start()?;
        let info = source::probe(self.src, self.secs_hint)?;
        let full = info.secs.max(0.5);
        let (start, end) = match self.trim {
            Some((s, e)) if e > s => {
                let s = s.clamp(0.0, (full - SHORTEST).max(0.0));
                (s, e.clamp((s + SHORTEST).min(full), full))
            }
            _ => (0.0, full),
        };
        let bytes = fs::metadata(self.src).map_or(0, |m| m.len());
        let clip = CompressSource {
            width: info.width,
            height: info.height,
            fps: info.fps,
            secs: end - start,
            bytes,
            full_secs: full,
        };

        let whole = start < 0.02 && end > full - 0.02;
        let copy = if whole && self.fits_already(&info, bytes) { self.copy_as_mp4(full)? } else { None };
        let temp = match copy {
            Some(copy) => copy,
            None if self.stays && whole => {
                let stems = Stems::of(self.src, &info.sound, 0.0, f64::from(end), &|| self.cancelled());
                let small = self.encode_any(&info, clip, f64::from(start), f64::from(end), stems.bytes())?;
                let all = Temp::new(self.out);
                add_stems(&small.0, &all.0, &stems.mix, &stems.tracks)?;
                all
            }
            None => self.encode_any(&info, clip, f64::from(start), f64::from(end), 0)?,
        };
        if self.cancelled() {
            return Err(CANCELLED.to_owned());
        }
        let size = fs::metadata(&temp.0).map_err(|e| format!("read result: {e}"))?.len();
        let _ = fs::remove_file(self.out);
        fs::rename(&temp.0, self.out).map_err(|e| format!("save result: {e}"))?;
        self.progress.store(100, Ordering::Release);
        Ok((self.out.to_path_buf(), size))
    }

    /// A clip below the limit that needs no change is only copied: encoding
    /// it again could only lose quality.
    fn fits_already(&self, info: &Info, bytes: u64) -> bool {
        let o = self.options;
        let codec = crate::remuxer::probe_mp4_metadata(self.src).map(|m| m.codec).unwrap_or_default();
        let codec_ok = match o.codec {
            CompressCodec::Auto => codec == "HEVC" || codec == "H.264",
            CompressCodec::Hevc => codec == "HEVC",
            CompressCodec::H264 => codec == "H.264",
            CompressCodec::Av1 => codec == "AV1",
        };
        // Whether it fits shows only once it is made.
        self.options.max_mb != KEEP
            && codec_ok
            && self.stem_gains.is_none()
            && (o.height == 0 || o.height >= info.width.min(info.height))
            && (o.fps == 0 || o.fps >= info.fps)
            && self.is_small_enough(bytes)
    }

    fn is_small_enough(&self, bytes: u64) -> bool {
        self.options.max_mb == KEEP || bytes as f64 <= plan::limit_bytes(self.options.max_mb) as f64 * plan::CEILING
    }

    /// The clip with its pictures and sound as they are. An MKV is packed anew,
    /// because the result is called `.mp4`. `None` if that does not work.
    fn copy_as_mp4(&self, secs: f32) -> Result<Option<Temp>, String> {
        let temp = Temp::new(self.out);
        if crate::remuxer::is_mkv(self.src) {
            // A little too long, so rounding does not cost the last picture.
            let spec = ClipEditSpec { end_secs: secs + 1.0, cancel: Some(self.cancel), ..Default::default() };
            if let Err(e) = edit_mp4_lossless(self.src, &temp.0, &spec) {
                crate::log::warn("transcode", &format!("the MKV cannot be packed anew: {e}"));
                return Ok(None);
            }
            if !fs::metadata(&temp.0).is_ok_and(|m| self.is_small_enough(m.len())) {
                return Ok(None);
            }
        } else {
            fs::copy(self.src, &temp.0).map_err(|e| format!("copy clip: {e}"))?;
        }
        crate::log::info("transcode", "the clip already fits, copied as it is");
        Ok(Some(temp))
    }

    /// Goes down the list of encoders until one delivers. `taken` bytes of the
    /// limit are for something else.
    fn encode_any(&self, info: &Info, clip: CompressSource, start: f64, end: f64, taken: u64) -> Result<Temp, String> {
        let wanted = match self.options.codec.chosen(crate::capture::plays_hevc()) {
            CompressCodec::H264 => VideoCodec::H264,
            CompressCodec::Av1 => VideoCodec::Av1,
            _ => VideoCodec::Hevc,
        };
        let gpu = match Gpu::new() {
            Ok(g) => Some(g),
            Err(e) => {
                crate::log::warn("transcode", &format!("no GPU: {e}"));
                None
            }
        };
        let mut last = "No video encoder available".to_owned();
        let quick = self.options.codec == CompressCodec::Auto;
        let list = if quick { attempts(wanted) } else { careful_attempts(wanted) };
        for (backend, codec) in list {
            if self.force.backend.is_some_and(|b| backend < b) {
                continue;
            }
            // Decoding on the GPU first; the plain way if that breaks.
            for gpu_frames in [true, false] {
                if gpu_frames && (gpu.is_none() || self.force.cpu_frames) {
                    continue;
                }
                let device = if gpu_frames { gpu.as_ref() } else { None };
                match self.encode_to_size(info, clip, start, end, taken, backend, codec, device) {
                    Ok(t) => return Ok(t),
                    Err(_) if self.cancelled() => return Err(CANCELLED.to_owned()),
                    Err(e) => {
                        let from = if gpu_frames { "GPU" } else { "memory" };
                        crate::log::warn("transcode", &format!("{backend:?} {codec:?} from {from} frames failed: {e}"));
                        last = e;
                    }
                }
            }
        }
        Err(last)
    }

    #[allow(clippy::too_many_arguments)]
    fn encode_to_size(&self, info: &Info, clip: CompressSource, start: f64, end: f64, taken: u64, backend: Backend, codec: VideoCodec, gpu: Option<&Gpu>) -> Result<Temp, String> {
        let options = CompressOptions {
            codec: match codec {
                VideoCodec::H264 => CompressCodec::H264,
                VideoCodec::Hevc => CompressCodec::Hevc,
                VideoCodec::Av1 => CompressCodec::Av1,
            },
            ..self.options
        };
        if options.max_mb == KEEP {
            return self.encode_kept(info, clip, start, end, backend, options, codec, gpu);
        }
        // A little is always left for the picture, however short the rest is.
        let whole = plan::limit_bytes(options.max_mb) as f64;
        let limit = (whole - taken as f64).max(whole * 0.25);
        let sound = !info.sound.is_empty();
        let (mut plan, limit) = if self.stays {
            plan::make_full_size(clip, options, sound, limit)
        } else {
            (plan::make_to_share(clip, options, sound, limit), limit)
        };
        let part = Part { start, end, fps: average_fps(info, start, end, plan.fps) };
        // x264 meets the size with a quick look at everything first. SVT-AV1 gains
        // next to nothing by it, so it aims a little lower instead.
        let mut notes = Notes { file: self.out.with_extension(format!("{}.tmp.notes", std::process::id())), of: None };
        let two = backend == Backend::Careful && codec == VideoCodec::H264;
        let slow = matches!(backend, Backend::Careful | Backend::Software);
        if backend == Backend::Careful && codec == VideoCodec::Av1 {
            plan.video_bps = (f64::from(plan.video_bps) * 0.985) as u32;
        }
        let mut best: Option<(Temp, f64)> = None;
        let mut grown = 0;
        for pass in 0..PASSES {
            let temp = Temp::new(self.out);
            let mut span = if pass == 0 { (1, 94) } else { (94 + pass, 95 + pass) };
            let size_now = (plan.width, plan.height, plan.fps);
            if two && notes.of != Some(size_now) {
                forget_notes(&notes.file);
                let look = (span.0, span.0 + (span.1 - span.0) / 3);
                self.encode_once(info, &part, plan, backend, codec, gpu, &temp.0, look, Pass::Look(&notes.file))?;
                notes.of = Some(size_now);
                span.0 = look.1;
            }
            let how = if two { Pass::Write(&notes.file) } else { Pass::Only };
            self.encode_once(info, &part, plan, backend, codec, gpu, &temp.0, span, how)?;
            let size = fs::metadata(&temp.0).map_err(|e| format!("read result: {e}"))?.len() as f64;
            crate::log::info(
                "transcode",
                &format!("pass {}: {}x{}@{} {} kbps -> {:.2} MB, {:.1}% of the limit", pass + 1, plan.width, plan.height, plan.fps, plan.video_bps / 1000, size / 1_048_576.0, size / limit * 100.0),
            );
            let fits = size <= limit * plan::CEILING;
            if fits && best.as_ref().is_none_or(|b| size > b.1) {
                best = Some((temp, size));
            }
            // Another try takes as long as the first one.
            if slow && pass > 0 && best.is_some() {
                break;
            }
            // Too big must be redone; too small is tried again once, or
            // twice when far off (short clips of still pictures).
            let Some(bps) = plan::corrected(&plan, size, limit) else { break };
            // These are slow: good enough will do.
            if fits && slow && size > plan.aim * if backend == Backend::Careful { 0.92 } else { 0.85 } {
                break;
            }
            if fits {
                if grown == 2 || grown == 1 && size > plan.aim * 0.93 {
                    break;
                }
                grown += 1;
            }
            plan.video_bps = bps;
            // An encoder can only leave out so much. What is still too much for
            // it a second time needs a smaller picture. Not after one that did fit: then
            // the next bitrate was only too high.
            if best.is_none() && pass > 0 && self.options.height == 0 && !self.stays {
                (plan.width, plan.height) = plan::smaller(plan.width, plan.height);
            }
        }
        best.map(|b| b.0).ok_or_else(|| format!("The clip does not fit into {} MB", options.max_mb))
    }

    /// In one go: the size is what the picture needs. A clip that would grow by it
    /// stays as it is.
    #[allow(clippy::too_many_arguments)]
    fn encode_kept(&self, info: &Info, clip: CompressSource, start: f64, end: f64, backend: Backend, options: CompressOptions, codec: VideoCodec, gpu: Option<&Gpu>) -> Result<Temp, String> {
        let plan = plan::make_kept(clip, options, !info.sound.is_empty(), backend == Backend::Careful);
        let part = Part { start, end, fps: average_fps(info, start, end, plan.fps) };
        let temp = Temp::new(self.out);
        self.encode_once(info, &part, plan, backend, codec, gpu, &temp.0, (1, 99), Pass::Only)?;
        let size = fs::metadata(&temp.0).map_err(|e| format!("read result: {e}"))?.len();
        crate::log::info(
            "transcode",
            &format!("{}x{}@{} quality {} -> {:.2} MB", plan.width, plan.height, plan.fps, plan.crf.unwrap_or(0), size as f64 / 1_048_576.0),
        );
        let whole = clip.secs > clip.full_secs - 0.04 && self.stem_gains.is_none();
        let same = crate::remuxer::probe_mp4_metadata(self.src).is_ok_and(|m| m.codec == "H.264" || codec == VideoCodec::Av1 && m.codec == "AV1");
        if whole && same && size >= clip.bytes {
            if let Some(copy) = self.copy_as_mp4(clip.full_secs)? {
                return Ok(copy);
            }
        }
        Ok(temp)
    }

    #[allow(clippy::too_many_arguments)]
    fn encode_once(&self, info: &Info, part: &Part, p: Plan, backend: Backend, codec: VideoCodec, gpu: Option<&Gpu>, to: &Path, span: (u32, u32), pass: Pass) -> Result<(), String> {
        let mut src = Source::open(self.src, info, gpu, part.start)?;
        // Frames and sound both count from the first frame that is kept.
        let from = ((part.start - 0.4 / f64::from(info.fps)) * 1e7) as i64;
        let until = (part.end * 1e7) as i64;
        let first = loop {
            if self.cancelled() {
                return Err(CANCELLED.to_owned());
            }
            match src.next()? {
                Some(f) if f.pts_100ns >= from => break f,
                Some(_) => {}
                None => return Err("No video frames in this part of the clip".to_owned()),
            }
        };
        let base = first.pts_100ns;
        let secs = (until - base).max(1) as f64 / 1e7;
        let looks = matches!(pass, Pass::Look(_));
        let mut sound = if p.audio_bps > 0 && !looks { Sound::open(self.src, &info.sound, base, secs, self.stem_gains) } else { None };
        let settings = Settings {
            width: p.width,
            height: p.height,
            fps: part.fps,
            codec,
            rate: p.crf.map_or(Rate::Bitrate(p.video_bps), Rate::Quality),
            audio_bps: if sound.is_some() { p.audio_bps } else { 0 },
            secs,
            tune: self.force.tune,
        };
        // Without a GPU device the software encoder takes frames from memory;
        // the others make their own device.
        let mut out = VideoOut::open_pass(to, settings, backend, gpu, pass)?;
        let mut picker = Picker::new(info.fps, p.fps);
        let mut sound_secs = 0.0;
        let mut next = Some(first);
        while let Some(f) = next {
            if self.cancelled() {
                return Err(CANCELLED.to_owned());
            }
            if f.pts_100ns >= until {
                break;
            }
            let at = f.pts_100ns - base;
            if picker.keep(at as f64 / 1e7) {
                // Keep the sound half a second ahead of the picture.
                while sound_secs < at as f64 / 1e7 + 0.5 {
                    let Some(pcm) = sound.as_mut().and_then(|s| s.read(24_000)) else {
                        sound = None;
                        break;
                    };
                    sound_secs += 0.5;
                    out.push_audio(&pcm)?;
                }
                match src.pixels(&f)? {
                    Pixels::Texture(t, slice, pic) => out.push_texture(&t, slice, pic, at)?,
                    Pixels::Memory(data, w, h) => out.push_nv12(&data, w as usize, w, h, at)?,
                }
                let pct = span.0 + (f64::from(span.1 - span.0) * (at as f64 / 1e7 / secs).clamp(0.0, 1.0)) as u32;
                self.progress.fetch_max(pct, Ordering::AcqRel);
            }
            next = src.next()?;
        }
        while let Some(pcm) = sound.as_mut().and_then(|s| s.read(24_000)) {
            out.push_audio(&pcm)?;
        }
        out.finish()?;
        Ok(())
    }
}

/// Frames per second that will really be encoded: clips have dropped frames,
/// and the encoder spreads its bits by this number.
fn average_fps(info: &Info, start: f64, end: f64, fps: u32) -> f64 {
    let mut picker = Picker::new(info.fps, fps);
    let reach = 0.4 / f64::from(info.fps.max(1));
    let part: Vec<f64> = info.times.iter().copied().filter(|t| (start - reach..end).contains(t)).collect();
    let nominal = f64::from(fps.min(info.fps)).max(1.0);
    let Some(&first) = part.first() else { return nominal };
    let count = part.iter().filter(|t| picker.keep(**t - first)).count();
    let real = count as f64 / (end - first).max(0.05);
    // An odd index must not derail the encoder.
    if real > nominal * 0.1 && real < nominal * 1.5 { real } else { nominal }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ContainerFormat;
    use crate::remuxer::{is_mkv, probe_mp4_frame_times, save_packets};
    use crate::ring_buffer::{EncodedPacket, PacketTrack, StreamFormat};

    /// One second of H.264 that nobody could decode, which nothing here does.
    fn clip(path: &Path, container: ContainerFormat) {
        let key: Vec<u8> = [&[0, 0, 0, 1, 0x67, 0x64, 0, 42, 1][..], &[0, 0, 0, 1, 0x68, 1, 2], &[0, 0, 0, 1, 0x65, 9, 9]].concat();
        let packets: Vec<EncodedPacket> = (0..30_i64)
            .map(|n| EncodedPacket {
                track: PacketTrack::Video,
                pts_100ns: n * 333_333,
                dts_100ns: n * 333_333,
                duration_100ns: 333_333,
                is_idr_keyframe: n == 0,
                data: if n == 0 { key.clone() } else { vec![0, 0, 0, 1, 0x41, 9, 9] }.into(),
            })
            .collect();
        let format = StreamFormat { width: 640, height: 360, fps: 30, codec: VideoCodec::H264 };
        save_packets(path, &packets, format, container, None).unwrap();
    }

    #[test]
    fn an_mkv_that_fits_becomes_a_real_mp4() {
        let dir = std::env::temp_dir().join(format!("fastrec-fits-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let (progress, cancel, out) = (Arc::default(), AtomicBool::new(false), dir.join("small.mp4"));
        for container in [ContainerFormat::Mkv, ContainerFormat::Mp4] {
            let src = dir.join(if container == ContainerFormat::Mkv { "a.mkv" } else { "a.mp4" });
            clip(&src, container);
            assert_eq!(is_mkv(&src), container == ContainerFormat::Mkv);
            let job = Job {
                src: &src,
                out: &out,
                options: CompressOptions { max_mb: 10, height: 0, fps: 0, codec: CompressCodec::Auto },
                trim: None,
                secs_hint: 1.0,
                progress: &progress,
                cancel: &cancel,
                stem_gains: None,
                force: Force::default(),
                stays: false,
            };
            let copy = job.copy_as_mp4(1.0).unwrap().expect("a copy");
            assert!(!is_mkv(&copy.0));
            assert_eq!(probe_mp4_frame_times(&copy.0).len(), 30);
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    /// 12 seconds of noise with two sounds, encoded like any clip.
    fn noisy_clip(dir: &Path) -> PathBuf {
        let (plain, clip) = (dir.join("plain.mp4"), dir.join("clip.mp4"));
        let (w, h) = (640_u32, 360_u32);
        let settings = Settings { width: w, height: h, fps: 30.0, codec: VideoCodec::H264, rate: Rate::Bitrate(6_000_000), audio_bps: 192_000, secs: 12.0, tune: None };
        let mut out = VideoOut::open(&plain, settings, Backend::Software, None).unwrap();
        let tone = |hz: f32, level: f32| -> Vec<u8> {
            (0..12 * 48_000).flat_map(|i| (((i as f32 * hz * std::f32::consts::TAU / 48_000.0).sin() * level) as i16).to_le_bytes().repeat(2)).collect()
        };
        out.push_audio(&tone(440.0, 9000.0)).unwrap();
        let mut seed = 1_u32;
        let mut picture = vec![255_u8; (w * h * 4) as usize];
        for n in 0..360_i64 {
            // Eight different pictures a second: hard, but no worse than a wild game.
            for block in picture.chunks_mut(64).filter(|_| n % 4 == 0) {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                block.fill((seed >> 24) as u8);
            }
            out.push_bgra(&picture, w as usize * 4, w, h, n * 333_333).unwrap();
        }
        out.finish().unwrap();
        let stem = |name: &str, pcm: Vec<u8>| {
            let (mut encoder, mut packets) = (crate::remuxer::AacEncoder::new(12_000).unwrap(), Vec::new());
            encoder.push(&pcm, &mut packets);
            encoder.finish(&mut packets);
            crate::remuxer::Stem { name: name.into(), config: encoder.config.clone(), packets }
        };
        let stems = [stem("Game Audio", tone(440.0, 6000.0)), stem("Discord", vec![0; 12 * 192_000]), stem("Microphone", tone(1200.0, 3000.0))];
        add_stems(&plain, &clip, crate::remuxer::MIX_TRACK_NAME, &stems).unwrap();
        clip
    }

    #[test]
    fn a_copy_made_with_care_meets_the_size() {
        assert!(crate::codecs::there() || std::env::var_os("CI").is_none());
        let dir = std::env::temp_dir().join(format!("fastrec-care-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let _mf = MediaFoundation::start().unwrap();
        let clip = noisy_clip(&dir);
        // Pure noise, which no encoder meets a size with.
        for (codec, name) in [(CompressCodec::H264, "H.264"), (CompressCodec::Av1, "AV1")] {
            let (out, options) = (dir.join(format!("{name}.mp4")), CompressOptions { max_mb: 2, height: 0, fps: 0, codec });
            let part = Some((1.0, 11.0));
            let (_, size) = super::super::compress(&clip, &out, options, part, 12.0, &Arc::default(), &AtomicBool::new(false), None).unwrap();
            assert!(size < 2 << 20 && size > (2 << 20) * 6 / 10, "{name}: {size}");
            let meta = crate::remuxer::probe_mp4_metadata(&out).unwrap();
            assert_eq!((meta.codec.as_str(), meta.width, meta.height), (name, 640, 360));
            assert!((meta.duration_secs - 10.0).abs() < 0.2, "{name}: {}", meta.duration_secs);
            assert!(!crate::player::decode_audio_tracks_for_export(&out, 10.0).is_empty(), "{name} has no sound");
            // And once more from the copy, so it can be read.
            let again = dir.join("again.mp4");
            let options = CompressOptions { max_mb: 1, codec: CompressCodec::H264, ..options };
            super::super::compress(&out, &again, options, None, 10.0, &Arc::default(), &AtomicBool::new(false), None).unwrap();
        }
        // No size: smaller than the clip, and even noise looks the same.
        let (out, options) = (dir.join("kept.mp4"), CompressOptions { max_mb: KEEP, height: 0, fps: 0, codec: CompressCodec::H264 });
        let (_, size) = super::super::compress(&clip, &out, options, None, 12.0, &Arc::default(), &AtomicBool::new(false), None).unwrap();
        assert!(size < fs::metadata(&clip).unwrap().len(), "{size}");
        let start_of = |video: &Path| {
            let picture = dir.join("start.jpg");
            crate::player::extract_mp4_thumbnail_jpg(video, &picture, 0.0).unwrap();
            image::open(&picture).unwrap().into_luma8().into_raw()
        };
        let (was, is) = (start_of(&clip), start_of(&out));
        let error = was.iter().zip(&is).map(|(a, b)| (f64::from(*a) - f64::from(*b)).powi(2)).sum::<f64>() / was.len() as f64;
        assert!(was.len() == is.len() && error < 65.0, "30 dB or better: {error}");
        let left = fs::read_dir(&dir).unwrap().flatten().filter(|f| f.file_name().to_string_lossy().contains(".tmp.")).count();
        assert_eq!(left, 0, "nothing is left behind");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_clip_shrinks_and_keeps_its_sounds_apart() {
        let dir = std::env::temp_dir().join(format!("fastrec-shrink-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let _mf = MediaFoundation::start().unwrap();
        let clip = noisy_clip(&dir);
        let (before, out) = (fs::metadata(&clip).unwrap().len(), dir.join("small.mp4"));
        assert!(before > 3 << 20, "{before}");
        let mut options = CompressOptions { max_mb: 2, height: 0, fps: 0, codec: CompressCodec::Auto };
        let size = super::super::shrink(&clip, &out, options, &Arc::default(), &AtomicBool::new(false)).unwrap();
        assert!(size < 2 << 20 && size > 1 << 20, "{size}");
        assert_eq!(crate::remuxer::probe_mp4_metadata(&out).map(|m| (m.width, m.height)), Ok((640, 360)));
        assert_eq!(crate::remuxer::probe_mp4_audio_track_names(&out), ["FastRec Mix", "Game Audio", "Microphone"], "without the silent one");
        let meta = crate::remuxer::probe_mp4_metadata(&out).unwrap();
        assert!((meta.duration_secs - 12.0).abs() < 0.2, "{}", meta.duration_secs);
        let sounds = crate::player::decode_audio_tracks_for_export(&out, 12.0);
        let level = |pcm: &[u8]| pcm.as_chunks::<2>().0.iter().skip(96_000).take(96_000).map(|s| i32::from(i16::from_le_bytes(*s)).abs()).max().unwrap();
        let levels: Vec<(String, i32)> = sounds.iter().map(|(name, pcm)| (name.clone(), level(pcm))).collect();
        assert_eq!(levels.len(), 2, "{levels:?}");
        assert!((5000..7000).contains(&levels[0].1) && (2500..3500).contains(&levels[1].1), "{levels:?}");
        // Too tight for this picture: the limit gives way, not the picture.
        options.max_mb = 1;
        let size = super::super::shrink(&clip, &out, options, &Arc::default(), &AtomicBool::new(false)).unwrap();
        assert!(size < before, "{size}");
        assert_eq!(crate::remuxer::probe_mp4_metadata(&out).map(|m| (m.width, m.height)), Ok((640, 360)));
        fs::remove_dir_all(&dir).unwrap();
    }
}
