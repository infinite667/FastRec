//! `FastRec-Codecs.dll`: x264, SVT-AV1 and dav1d, made by `codecs/build.sh` and
//! loaded only when something needs them. Everything here goes back to what
//! Windows has when the file is missing. `codecs/fastrec_codecs.h` is the other
//! side of this interface.

use std::ffi::{c_char, c_void, CString};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use windows::core::{PCSTR, PCWSTR};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};

pub mod av1_for_windows;

const VERSION: i32 = 1;
const FILE: &str = "FastRec-Codecs.dll";

#[repr(C)]
struct RawSetup {
    codec: i32,
    width: i32,
    height: i32,
    fps_num: i32,
    fps_den: i32,
    kbps: i32,
    quality: i32,
    key_frames: i32,
    effort: i32,
    cores: i32,
    pass: i32,
    notes: *const c_char,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct RawPicture {
    width: i32,
    height: i32,
    time: i64,
    bt601: i32,
    full_range: i32,
}

type Out = unsafe extern "C" fn(*mut c_void, *const u8, usize, i64, i32);

macro_rules! functions {
    ($($name:ident: $as:literal, fn($($arg:ty),*) $(-> $back:ty)?;)*) => {
        struct Api { $($name: unsafe extern "C" fn($($arg),*) $(-> $back)?,)* }

        impl Api {
            /// # Safety
            /// `dll` is a library with this very interface.
            unsafe fn of(dll: windows::Win32::Foundation::HMODULE) -> Option<Self> {
                Some(Self { $($name: std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "C" fn($($arg),*) $(-> $back)?>(
                    GetProcAddress(dll, PCSTR(concat!($as, "\0").as_ptr()))?
                ),)* })
            }
        }
    };
}

functions! {
    version: "frc_version", fn() -> i32;
    open: "frc_open", fn(*const RawSetup, *mut *mut c_void) -> i32;
    header: "frc_header", fn(*mut c_void, Out, *mut c_void) -> i32;
    frame: "frc_frame", fn(*mut c_void, *const u8, *const u8, usize, Out, *mut c_void) -> i32;
    finish: "frc_finish", fn(*mut c_void, Out, *mut c_void) -> i32;
    close: "frc_close", fn(*mut c_void);
    decoder_open: "frc_decoder_open", fn(i32, *mut *mut c_void) -> i32;
    give: "frc_give", fn(*mut c_void, *const u8, usize, i64) -> i32;
    look: "frc_look", fn(*mut c_void, i32, *mut RawPicture) -> i32;
    take: "frc_take", fn(*mut c_void, *mut u8, *mut u8, usize) -> i32;
    flush: "frc_flush", fn(*mut c_void);
    decoder_close: "frc_decoder_close", fn(*mut c_void);
}

/// Next to the program. Tests lie in folders below it.
fn file() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?;
    program.ancestors().skip(1).take(if cfg!(test) { 6 } else { 1 }).map(|dir| dir.join(FILE)).find(|f| f.is_file())
}

/// Whether the file is there. Does not load it.
pub fn there() -> bool {
    static THERE: OnceLock<bool> = OnceLock::new();
    *THERE.get_or_init(|| file().is_some())
}

fn api() -> Result<&'static Api, String> {
    static API: OnceLock<Result<Api, String>> = OnceLock::new();
    API.get_or_init(|| {
        let result = file().ok_or_else(|| format!("{FILE} is missing")).and_then(|f| load(&f));
        if let Err(e) = &result {
            crate::log::warn("codecs", e);
        }
        result
    })
    .as_ref()
    .map_err(Clone::clone)
}

fn load(file: &Path) -> Result<Api, String> {
    let wide = crate::win_ffi::to_wide_null(&file.to_string_lossy());
    // SAFETY: a full path, so no other file of that name is taken; the interface is
    // checked by its version before anything else is called.
    unsafe {
        let dll = LoadLibraryExW(PCWSTR(wide.as_ptr()), None, LOAD_LIBRARY_SEARCH_SYSTEM32).map_err(|e| format!("{FILE}: {e}"))?;
        let api = Api::of(dll).ok_or_else(|| format!("{FILE} is of another version"))?;
        let version = (api.version)();
        if version != VERSION {
            return Err(format!("{FILE} is of version {version}, not {VERSION}"));
        }
        Ok(api)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    H264 = 0,
    Av1 = 1,
}

/// In two passes the first one only looks at the pictures and writes down what
/// it saw, so that the second one spends the bits where they count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pass<'a> {
    Only,
    Look(&'a Path),
    Write(&'a Path),
}

#[derive(Debug, Clone, Copy)]
pub struct Setup<'a> {
    pub kind: Kind,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    /// Average bits per second. 0 = whatever `crf` takes.
    pub bps: u32,
    /// Constant quality, lower is better: about 18 to 28 for x264, 25 to 45 for SVT-AV1.
    pub crf: u8,
    pub key_secs: f64,
    pub effort: i32,
    pub cores: usize,
    pub pass: Pass<'a>,
}

/// Deletes what a first pass wrote down.
pub fn forget_notes(notes: &Path) {
    let _ = std::fs::remove_file(notes);
    // The second file x264 makes.
    let mut more = notes.as_os_str().to_owned();
    more.push(".mbtree");
    let _ = std::fs::remove_file(PathBuf::from(more));
}

/// One encoded picture: its bytes, its number and whether playing can start there.
pub struct Coded {
    pub data: Vec<u8>,
    pub n: usize,
    pub key: bool,
}

pub struct Encoder {
    api: &'static Api,
    raw: *mut c_void,
    rows: usize,
}

// SAFETY: used by one thread at a time, whichever that is.
unsafe impl Send for Encoder {}

unsafe extern "C" fn keep(to: *mut c_void, data: *const u8, size: usize, n: i64, key: i32) {
    // SAFETY: `to` is the list given with the call; the bytes are valid during it.
    let (list, data) = unsafe { (&mut *to.cast::<Vec<Coded>>(), std::slice::from_raw_parts(data, size)) };
    list.push(Coded { data: data.to_vec(), n: usize::try_from(n).unwrap_or(0), key: key != 0 });
}

fn ok(code: i32, what: &str) -> Result<(), String> {
    if code == 0 { Ok(()) } else { Err(format!("{what} failed ({code})")) }
}

impl Encoder {
    pub fn open(s: Setup) -> Result<Self, String> {
        let api = api()?;
        let (pass, notes) = match s.pass {
            Pass::Only => (0, None),
            Pass::Look(p) => (1, Some(p)),
            Pass::Write(p) => (2, Some(p)),
        };
        let notes = notes.map(|p| CString::new(p.to_string_lossy().as_bytes())).transpose().map_err(|e| e.to_string())?;
        let setup = RawSetup {
            codec: s.kind as i32,
            width: s.width as i32,
            height: s.height as i32,
            fps_num: (s.fps * 1000.0).round() as i32,
            fps_den: 1000,
            kbps: if s.bps > 0 { (s.bps / 1000).max(1) as i32 } else { 0 },
            quality: i32::from(s.crf) * 10,
            key_frames: (s.key_secs * s.fps).round().max(1.0) as i32,
            effort: s.effort,
            cores: s.cores as i32,
            pass,
            notes: notes.as_ref().map_or(std::ptr::null(), |n| n.as_ptr()),
        };
        let mut raw = std::ptr::null_mut();
        // SAFETY: `setup` and the path in it outlive the call.
        ok(unsafe { (api.open)(&setup, &mut raw) }, "opening the encoder")?;
        Ok(Self { api, raw, rows: s.height as usize })
    }

    /// What a player has to know before the first picture.
    pub fn header(&mut self) -> Result<Vec<u8>, String> {
        let mut out: Vec<Coded> = Vec::new();
        // SAFETY: `keep` gets the list it expects.
        ok(unsafe { (self.api.header)(self.raw, keep, (&raw mut out).cast()) }, "the video's header")?;
        out.pop().map(|c| c.data).ok_or_else(|| "no video header".to_owned())
    }

    /// Gives it the next picture: NV12, the colours right behind the rows of light.
    pub fn frame(&mut self, nv12: &[u8], stride: usize, done: &mut Vec<Coded>) -> Result<(), String> {
        let light = stride * self.rows;
        if nv12.len() < light + stride * (self.rows / 2) {
            return Err("the picture is too small".to_owned());
        }
        // SAFETY: both planes are as large as was just checked.
        ok(unsafe { (self.api.frame)(self.raw, nv12.as_ptr(), nv12.as_ptr().add(light), stride, keep, (done as *mut Vec<Coded>).cast()) }, "encoding")
    }

    pub fn finish(&mut self, done: &mut Vec<Coded>) -> Result<(), String> {
        // SAFETY: `keep` gets the list it expects.
        ok(unsafe { (self.api.finish)(self.raw, keep, (done as *mut Vec<Coded>).cast()) }, "finishing the video")
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        // SAFETY: opened by `open`, closed once.
        unsafe { (self.api.close)(self.raw) }
    }
}

/// A picture that waits in the decoder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Waiting {
    pub width: u32,
    pub height: u32,
    pub time: i64,
    pub bt601: bool,
    pub full_range: bool,
}

/// Decodes AV1.
pub struct Decoder {
    api: &'static Api,
    raw: *mut c_void,
}

// SAFETY: used by one thread at a time, whichever that is.
unsafe impl Send for Decoder {}

impl Decoder {
    pub fn open(cores: usize) -> Result<Self, String> {
        let api = api()?;
        let mut raw = std::ptr::null_mut();
        // SAFETY: room for its answer.
        ok(unsafe { (api.decoder_open)(cores as i32, &mut raw) }, "opening the decoder")?;
        Ok(Self { api, raw })
    }

    /// False when it is full: take its pictures first.
    pub fn give(&mut self, data: &[u8], time: i64) -> Result<bool, String> {
        // SAFETY: the bytes are copied during the call.
        match unsafe { (self.api.give)(self.raw, data.as_ptr(), data.len(), time) } {
            0 => Ok(true),
            1 => Ok(false),
            e => Err(format!("decoding failed ({e})")),
        }
    }

    /// The next picture, if one is ready. `all`: nothing more comes, so also those
    /// it is still working on.
    pub fn look(&mut self, all: bool) -> Result<Option<Waiting>, String> {
        let mut p = RawPicture::default();
        // SAFETY: room for its answer.
        match unsafe { (self.api.look)(self.raw, i32::from(all), &mut p) } {
            0 => Ok(Some(Waiting {
                width: p.width as u32,
                height: p.height as u32,
                time: p.time,
                bt601: p.bt601 != 0,
                full_range: p.full_range != 0,
            })),
            1 => Ok(None),
            e => Err(format!("decoding failed ({e})")),
        }
    }

    /// Writes the picture that [`Self::look`] told of as NV12, its colours after
    /// `rows` rows.
    pub fn take(&mut self, of: Waiting, to: &mut [u8], stride: usize, rows: usize) -> Result<(), String> {
        let (w, h) = (of.width as usize, of.height as usize);
        if stride < w.next_multiple_of(2) || rows < h || to.len() < stride * (rows + h.div_ceil(2)) {
            return Err("no room for the picture".to_owned());
        }
        // SAFETY: both planes are as large as was just checked.
        ok(unsafe { (self.api.take)(self.raw, to.as_mut_ptr(), to.as_mut_ptr().add(stride * rows), stride) }, "taking the picture")
    }

    /// Forgets everything, for a jump.
    pub fn flush(&mut self) {
        // SAFETY: a plain call.
        unsafe { (self.api.flush)(self.raw) }
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: opened by `open`, closed once.
        unsafe { (self.api.decoder_close)(self.raw) }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    const W: usize = 320;
    const H: usize = 192;

    /// GitHub always makes the file before the tests.
    pub fn missing() -> bool {
        assert!(there() || std::env::var_os("CI").is_none(), "{FILE} is not here");
        !there()
    }

    /// Stripes that wander, and a colour that changes.
    pub fn picture(n: usize) -> Vec<u8> {
        let mut p: Vec<u8> = (0..W * H).map(|i| ((i % W + n * 2) ^ (i / W)) as u8 / 2 + 40).collect();
        p.extend((0..W * H / 2).map(|i| if i % 2 == 0 { 90 + n as u8 } else { 160 }));
        p
    }

    pub fn encode(kind: Kind, bps: u32, pass: Pass, frames: usize) -> (Vec<u8>, Vec<Coded>) {
        let setup = Setup { kind, width: W as u32, height: H as u32, fps: 30.0, bps, crf: 0, key_secs: 1.0, effort: if kind == Kind::Av1 { 10 } else { 2 }, cores: 2, pass };
        let mut e = Encoder::open(setup).unwrap();
        let header = e.header().unwrap();
        let mut done = Vec::new();
        (0..frames).for_each(|n| e.frame(&picture(n), W, &mut done).unwrap());
        e.finish(&mut done).unwrap();
        (header, done)
    }

    #[test]
    fn av1_comes_back_as_it_went_in() {
        if missing() {
            return;
        }
        let (header, coded) = encode(Kind::Av1, 3_000_000, Pass::Only, 70);
        assert!(!header.is_empty() && coded[0].key);
        assert_eq!(coded.iter().map(|c| c.n).collect::<Vec<_>>(), (0..70).collect::<Vec<_>>());
        assert_eq!(coded.iter().filter(|c| c.key).map(|c| c.n).collect::<Vec<_>>(), [0, 30, 60]);
        let mut d = Decoder::open(2).unwrap();
        let mut seen = Vec::new();
        let mut take = |d: &mut Decoder, all| {
            while let Some(p) = d.look(all).unwrap() {
                assert_eq!((p.width, p.height, p.bt601, p.full_range), (W as u32, H as u32, false, false));
                let mut to = vec![0; W * H * 3 / 2];
                d.take(p, &mut to, W, H).unwrap();
                let off: u64 = to.iter().zip(picture(p.time as usize)).map(|(a, b)| u64::from(a.abs_diff(b))).sum();
                assert!(off < to.len() as u64 * 6, "picture {}: {}", p.time, off as f64 / to.len() as f64);
                seen.push(p.time);
            }
        };
        for c in &coded {
            while !d.give(&c.data, c.n as i64).unwrap() {
                take(&mut d, false);
            }
            take(&mut d, false);
        }
        take(&mut d, true);
        assert_eq!(seen, (0..70).collect::<Vec<_>>());
        // After a jump it goes on from a key frame.
        d.flush();
        assert_eq!(d.look(true).unwrap(), None);
        assert!(d.give(&coded[30].data, 30).unwrap());
    }

    #[test]
    fn two_passes_meet_the_size() {
        if missing() {
            return;
        }
        let notes = std::env::temp_dir().join(format!("fastrec-n\u{f6}tes-{}", std::process::id()));
        for kind in [Kind::H264, Kind::Av1] {
            let (_, none) = encode(kind, 60_000, Pass::Look(&notes), 150);
            assert!(none.is_empty(), "the first pass only looks");
            let (header, coded) = encode(kind, 60_000, Pass::Write(&notes), 150);
            assert!(!header.is_empty());
            assert_eq!(coded.len(), 150);
            let bps = coded.iter().map(|c| c.data.len()).sum::<usize>() as f64 * 8.0 / 5.0;
            assert!((35_000.0..90_000.0).contains(&bps), "{kind:?}: {bps}");
        }
        forget_notes(&notes);
        assert!(!notes.exists());
    }

    #[test]
    fn it_can_stop_in_the_middle() {
        if missing() {
            return;
        }
        for kind in [Kind::H264, Kind::Av1] {
            let setup = Setup { kind, width: W as u32, height: H as u32, fps: 30.0, bps: 500_000, crf: 0, key_secs: 2.0, effort: 6, cores: 0, pass: Pass::Only };
            let mut e = Encoder::open(setup).unwrap();
            let mut done = Vec::new();
            (0..20).for_each(|n| e.frame(&picture(n), W, &mut done).unwrap());
            drop(e);
            // Nor does one that got nothing hang.
            drop(Encoder::open(setup).unwrap());
        }
    }
}
