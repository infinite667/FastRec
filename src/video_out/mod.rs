//! Encodes pictures and sound into an MP4. Used by Compress; made to be used by
//! anything that renders video (give it D3D11 textures or BGRA pictures with
//! their times, and 48 kHz stereo s16 sound).
//!
//! For copies of a size `careful` comes first (x264 and SVT-AV1 on the processor,
//! see [`careful_attempts`]). Else three ways to encode, tried in this order: `nvenc` (NVIDIA's own interface,
//! everything stays on the GPU), `mf` with the GPU maker's encoder (AMD, Intel,
//! older NVIDIA) and `mf` with the Windows software encoder. `gpu` scales and
//! converts. Every fallback is logged.
//!
//! ```ignore
//! let _mf = MediaFoundation::start()?;
//! let mut out = VideoOut::open_any(path, settings, None)?;
//! out.push_audio(&pcm)?;                     // any amount, at any time
//! out.push_texture(&tex, 0, picture, time)?; // or push_bgra
//! let done = out.finish()?;
//! ```

use std::path::Path;

use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;

use crate::codecs::Pass;
use crate::config::VideoCodec;

mod careful;
#[cfg(test)]
mod checks;
/// A crate of its own, so that it can be built for speed.
pub use fastrec_picture as cpu;
mod file;
pub mod gpu;
mod mf;
mod nvenc;
mod nvenc_api;

pub use crate::mf::MediaFoundation;
pub use gpu::Gpu;
pub use nvenc::Tune;


#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Backend {
    /// x264 or SVT-AV1 on the processor: slow, and the best for its size.
    Careful,
    /// NVIDIA's own encoder interface.
    Nvenc,
    /// The GPU maker's encoder through Media Foundation.
    Hardware,
    /// Windows' H.264 encoder on the CPU.
    Software,
}

/// From one full picture to the next. Longer saves a few bits, but a clip can
/// only be cut there without making it anew.
const KEY_SECS: f64 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Rate {
    /// Average video bits per second, for a file of a known size.
    Bitrate(u32),
    /// Constant quality like x264's CRF: lower is better, about 18..30.
    Quality(u8),
}

#[derive(Debug, Clone, Copy)]
pub struct Settings {
    /// Both even.
    pub width: u32,
    pub height: u32,
    /// Average frame rate. Frames may come at any times; this steers the
    /// bitrate, so it should be the real number of frames per second.
    pub fps: f64,
    pub codec: VideoCodec,
    pub rate: Rate,
    /// 96000, 128000, 160000 or 192000; 0 = no sound.
    pub audio_bps: u32,
    /// Length. Reserves space for the index and, with [`Rate::Bitrate`],
    /// steers the file to its planned size.
    pub secs: f64,
    /// NVIDIA encoder settings; `None` = the best ones.
    pub tune: Option<Tune>,
}

/// Which part of a texture is the picture, and its colours. For RGB textures
/// `bt709` and `full_range` are ignored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PictureIn {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub bt709: bool,
    pub full_range: bool,
}

impl PictureIn {
    pub fn whole(width: u32, height: u32) -> Self {
        Self { x: 0, y: 0, width, height, bt709: true, full_range: false }
    }
}

/// One encoded frame.
pub struct Packet {
    data: Vec<u8>,
    pts_100ns: i64,
    key: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct Done {
    /// Size of the finished file.
    pub bytes: u64,
    pub frames: u64,
}

enum Sink {
    Nvenc(Box<NvencSink>),
    Mf(mf::MfSink),
    Careful(Box<careful::CarefulSink>),
}

struct NvencSink {
    enc: nvenc::Nvenc,
    file: file::File,
    packets: Vec<Packet>,
    budget: Option<Budget>,
}

/// Steers a bitrate so that a file of known length gets the planned size.
struct Budget {
    /// Bytes and frames of the whole video.
    total: f64,
    frames: f64,
    fps: f64,
    /// Bytes and frames that came out so far.
    used: f64,
    done: f64,
    /// Bitrate set at the start and now.
    base: f64,
    rate: f64,
    /// Frame count at which to look again.
    next: f64,
}

impl Budget {
    /// `None` for clips too short to steer.
    fn new(bps: u32, fps: f64, secs: f64, depth: usize) -> Option<Self> {
        let (bps, frames) = (f64::from(bps), fps * secs);
        (frames > depth as f64 * 4.0).then(|| Self {
            total: bps * secs / 8.0,
            frames,
            fps,
            used: 0.0,
            done: 0.0,
            base: bps,
            rate: bps,
            next: frames * 0.4,
        })
    }

    /// Counts a finished frame. `inside` are still in the encoder at the
    /// current rate. Returns a new bitrate when the size is drifting off.
    fn frame(&mut self, bytes: usize, inside: f64) -> Option<u32> {
        self.used += bytes as f64;
        self.done += 1.0;
        let left = self.frames - self.done - inside;
        if self.done < self.next || left < self.fps * 0.1 {
            return None;
        }
        self.next = self.done + self.fps * 0.5;
        let bytes_left = self.total - self.used - inside * self.rate / 8.0 / self.fps;
        let rate = (bytes_left * 8.0 * self.fps / left).clamp(self.base * 0.5, self.base * 1.6);
        if (rate / self.rate - 1.0).abs() < 0.005 {
            return None;
        }
        self.rate = rate;
        Some(rate as u32)
    }
}

pub struct VideoOut {
    sink: Sink,
    gpu: Option<Gpu>,
    converter: gpu::Converter,
    settings: Settings,
    backend: Backend,
    frames: u64,
    last_pts: i64,
}

/// Encoder and codec pairs worth trying for a codec, best first.
pub fn attempts(codec: VideoCodec) -> Vec<(Backend, VideoCodec)> {
    let mut v = Vec::new();
    if codec == VideoCodec::Av1 {
        // Media Foundation's AV1 files carry a wrong picture size (1934x1088
        // for 1280x720), so AV1 needs NVENC; HEVC comes closest without it.
        v.push((Backend::Nvenc, VideoCodec::Av1));
    }
    if codec != VideoCodec::H264 {
        v.extend([(Backend::Nvenc, VideoCodec::Hevc), (Backend::Hardware, VideoCodec::Hevc)]);
    }
    v.extend([(Backend::Nvenc, VideoCodec::H264), (Backend::Hardware, VideoCodec::H264), (Backend::Software, VideoCodec::H264)]);
    v
}

/// The same for a copy that has to look its best at a size and may take a while.
/// Where AV1 can't be made, H.264 comes next: that plays everywhere.
pub fn careful_attempts(codec: VideoCodec) -> Vec<(Backend, VideoCodec)> {
    let mut v = match codec {
        VideoCodec::Av1 => vec![(Backend::Careful, VideoCodec::Av1), (Backend::Nvenc, VideoCodec::Av1), (Backend::Careful, VideoCodec::H264)],
        VideoCodec::H264 => vec![(Backend::Careful, VideoCodec::H264)],
        VideoCodec::Hevc => Vec::new(),
    };
    v.extend(attempts(if codec == VideoCodec::Av1 { VideoCodec::H264 } else { codec }));
    v
}

impl VideoOut {
    /// Opens one particular encoder. Needs [`MediaFoundation`] on this thread.
    /// `gpu` must be given when textures of an existing device are pushed.
    pub fn open(path: &Path, settings: Settings, backend: Backend, gpu: Option<&Gpu>) -> Result<Self, String> {
        Self::open_pass(path, settings, backend, gpu, Pass::Only)
    }

    /// The same for one of two passes, which only [`Backend::Careful`] makes. The
    /// first one writes no video.
    pub fn open_pass(path: &Path, settings: Settings, backend: Backend, gpu: Option<&Gpu>, pass: Pass) -> Result<Self, String> {
        let s = settings;
        if s.width < 16 || s.height < 16 || s.width % 2 + s.height % 2 != 0 || !(1.0..=1000.0).contains(&s.fps) {
            return Err(format!("cannot encode {}x{} at {}", s.width, s.height, s.fps));
        }
        let gpu = match gpu {
            Some(g) => Some(g.clone()),
            None if matches!(backend, Backend::Software | Backend::Careful) => None,
            None => Gpu::new().map_err(|e| crate::log::warn("video_out", &format!("no GPU: {e}"))).ok(),
        };
        let sink = if backend == Backend::Nvenc {
            let g = gpu.as_ref().ok_or("no GPU")?;
            let tune = s.tune.unwrap_or_else(Tune::best);
            let enc = nvenc::Nvenc::open(g, s.codec, s.width, s.height, s.fps, s.rate, tune)?;
            let budget = match s.rate {
                Rate::Bitrate(bps) => Budget::new(bps, s.fps, s.secs, enc.depth()),
                Rate::Quality(_) => None,
            };
            let file = file::File::create(path, &s, &enc.header()?)?;
            Sink::Nvenc(Box::new(NvencSink {
                enc,
                file,
                packets: Vec::new(),
                budget,
            }))
        } else if backend == Backend::Careful {
            Sink::Careful(Box::new(careful::CarefulSink::open(path, &s, pass)?))
        } else {
            Sink::Mf(mf::MfSink::open(path, &s, backend == Backend::Hardware, gpu.as_ref())?)
        };
        Ok(Self { sink, gpu, converter: gpu::Converter::default(), settings, backend, frames: 0, last_pts: -1 })
    }

    pub fn backend(&self) -> Backend {
        self.backend
    }

    pub fn codec(&self) -> VideoCodec {
        self.settings.codec
    }

    fn frame_100ns(&self) -> i64 {
        (10_000_000.0 / self.settings.fps) as i64
    }

    /// False for a frame that is not later than the one before.
    fn next_time(&mut self, pts_100ns: i64) -> bool {
        let ok = pts_100ns > self.last_pts;
        if ok {
            self.last_pts = pts_100ns;
            self.frames += 1;
        }
        ok
    }

    /// Adds a frame from a D3D11 texture (BGRA, NV12 or P010) of the device
    /// this was opened with. The texture can be reused right after the call.
    /// Times are in 100 ns units, start near 0 and must rise.
    pub fn push_texture(&mut self, tex: &ID3D11Texture2D, slice: u32, pic: PictureIn, pts_100ns: i64) -> Result<(), String> {
        if !self.next_time(pts_100ns) {
            return Ok(());
        }
        let gpu = self.gpu.as_ref().ok_or("no GPU for textures")?;
        let out = (self.settings.width, self.settings.height);
        let frame = self.frame_100ns();
        match &mut self.sink {
            Sink::Nvenc(n) => {
                let dst = n.enc.next_texture(&mut n.packets)?;
                self.converter.draw(gpu, tex, slice, pic, &dst, out)?;
                n.enc.encode(pts_100ns)?;
                n.write_ready()
            }
            Sink::Mf(m) => {
                if let Some((sample, dst)) = m.next_texture()? {
                    self.converter.draw(gpu, tex, slice, pic, &dst, out)?;
                    return m.write(&sample, pts_100ns, frame);
                }
                let dst = gpu.nv12_texture(out.0, out.1)?;
                self.converter.draw(gpu, tex, slice, pic, &dst, out)?;
                m.write_nv12(&gpu.read_nv12(&dst, out.0, out.1)?, pts_100ns, frame)
            }
            Sink::Careful(c) => {
                let dst = gpu.nv12_texture(out.0, out.1)?;
                self.converter.draw(gpu, tex, slice, pic, &dst, out)?;
                c.write_nv12(&gpu.read_nv12(&dst, out.0, out.1)?, out.0 as usize, pts_100ns)
            }
        }
    }

    /// Adds a frame from system memory, BGRA rows from top to bottom.
    pub fn push_bgra(&mut self, data: &[u8], stride: usize, width: u32, height: u32, pts_100ns: i64) -> Result<(), String> {
        self.push_memory(data, stride, width, height, false, pts_100ns)
    }

    /// Adds a BT.709 TV range NV12 frame from system memory; the colour plane
    /// follows directly after `height` rows.
    pub fn push_nv12(&mut self, data: &[u8], stride: usize, width: u32, height: u32, pts_100ns: i64) -> Result<(), String> {
        self.push_memory(data, stride, width, height, true, pts_100ns)
    }

    fn push_memory(&mut self, data: &[u8], stride: usize, w: u32, h: u32, nv12: bool, pts_100ns: i64) -> Result<(), String> {
        if let Some(gpu) = &self.gpu {
            let tex = gpu.upload(data, stride, w, h, nv12)?;
            return self.push_texture(&tex, 0, PictureIn::whole(w, h), pts_100ns);
        }
        if !self.next_time(pts_100ns) {
            return Ok(());
        }
        let (w, h) = (w as usize, h as usize);
        let mut own = Vec::new();
        let (src, stride) = if nv12 {
            (data, stride)
        } else {
            cpu::nv12_from_bgra(&cpu::Picture { bytes: data, stride, rows: h, size: (w, h) }, &mut own);
            (own.as_slice(), w)
        };
        let (ow, oh) = (self.settings.width as usize, self.settings.height as usize);
        let frame = self.frame_100ns();
        let mut scaled = Vec::new();
        let ready = if (w, h, stride) == (ow, oh, ow) {
            &src[..(ow * oh * 3 / 2).min(src.len())]
        } else {
            scaled.resize(ow * oh * 3 / 2, 0);
            cpu::resize_nv12(&cpu::Picture { bytes: src, stride, rows: h, size: (w, h) }, (ow, oh), &mut scaled);
            &scaled
        };
        match &mut self.sink {
            Sink::Mf(m) => m.write_nv12(ready, pts_100ns, frame),
            Sink::Careful(c) => c.write_nv12(ready, ow, pts_100ns),
            Sink::Nvenc(_) => Err("no GPU".to_owned()),
        }
    }

    /// Adds sound: 48 kHz stereo s16, following what was pushed before.
    pub fn push_audio(&mut self, pcm: &[u8]) -> Result<(), String> {
        match &mut self.sink {
            Sink::Nvenc(n) => {
                n.file.push_audio(pcm);
                Ok(())
            }
            Sink::Careful(c) => {
                c.push_audio(pcm);
                Ok(())
            }
            Sink::Mf(m) => m.push_audio(pcm),
        }
    }

    /// Completes the file. Dropping a `VideoOut` instead leaves a broken one.
    pub fn finish(mut self) -> Result<Done, String> {
        if self.frames == 0 {
            return Err("no video frames".to_owned());
        }
        let last = self.frame_100ns();
        let bytes = match self.sink {
            Sink::Nvenc(mut n) => {
                n.enc.finish(&mut n.packets)?;
                n.write_ready()?;
                n.file.finish(last)?
            }
            Sink::Mf(ref mut m) => m.finish()?,
            Sink::Careful(c) => c.finish(last)?,
        };
        Ok(Done { bytes, frames: self.frames })
    }
}

impl NvencSink {
    /// Writes finished frames, and steers the size by them.
    fn write_ready(&mut self) -> Result<(), String> {
        let mut inside = (self.enc.depth() + self.packets.len()) as f64;
        let mut rate = None;
        for p in self.packets.drain(..) {
            inside -= 1.0;
            rate = self.budget.as_mut().and_then(|b| b.frame(p.data.len(), inside)).or(rate);
            self.file.write(&p)?;
        }
        if let Some(bps) = rate {
            self.enc.set_bitrate(bps)?;
        }
        Ok(())
    }
}

