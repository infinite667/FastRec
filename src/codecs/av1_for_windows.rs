//! Lets Media Foundation play AV1 in this process where Windows has no decoder
//! for it, as is usual without the extension from the Microsoft Store. So
//! everything that reads clips (player, thumbnails, editor, Compress) can do so
//! without knowing. Nothing is installed or changed in Windows.

use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, Once, PoisonError};

use windows::core::{implement, w, IUnknown, Interface, Result, GUID, HRESULT};
use windows::Win32::Foundation::{BOOL, CLASS_E_NOAGGREGATION, E_FAIL, E_INVALIDARG, E_NOTIMPL, E_POINTER};
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Device, ID3D11Texture2D, D3D11_BIND_RENDER_TARGET, D3D11_TEXTURE2D_DESC,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_NV12;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{IClassFactory, IClassFactory_Impl};

use super::{Decoder, Waiting};
use crate::mf::unpack;

const TAKES: MFT_REGISTER_TYPE_INFO = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_AV1 };
const GIVES: MFT_REGISTER_TYPE_INFO = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_NV12 };

/// Before a clip is opened: makes sure that AV1 can be read. Costs nothing for
/// other clips, and nothing twice.
pub fn ready_for(clip: &Path) {
    static READY: Once = Once::new();
    if READY.is_completed() || !super::there() {
        return;
    }
    if crate::remuxer::probe_mp4_metadata(clip).is_ok_and(|m| m.codec == "AV1") {
        READY.call_once(offer);
    }
}

fn offer() {
    // What is offered is gone when Media Foundation stops.
    crate::mf::keep_running();
    let any = MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_ASYNCMFT | MFT_ENUM_FLAG_HARDWARE;
    if !crate::mf::transforms(MFT_CATEGORY_VIDEO_DECODER, any, Some(TAKES), None).is_empty() {
        return;
    }
    let maker: IClassFactory = Maker.into();
    // SAFETY: a plain call; Media Foundation keeps the maker.
    let offered = unsafe {
        MFTRegisterLocal(&maker, &MFT_CATEGORY_VIDEO_DECODER, w!("FastRec AV1"), MFT_ENUM_FLAG_SYNCMFT.0 as u32, Some(&[TAKES]), Some(&[GIVES]))
    };
    match offered {
        Ok(()) => crate::log::info("codecs", "Windows has no AV1 decoder, so FastRec's own plays AV1"),
        Err(e) => crate::log::warn("codecs", &format!("AV1 cannot be played: {e}")),
    }
}

#[implement(IClassFactory)]
struct Maker;

impl IClassFactory_Impl for Maker_Impl {
    fn CreateInstance(&self, outer: Option<&IUnknown>, kind: *const GUID, to: *mut *mut c_void) -> Result<()> {
        if to.is_null() || kind.is_null() {
            return Err(E_POINTER.into());
        }
        if outer.is_some() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        let made: IMFTransform = Av1::new()?.into();
        // SAFETY: both pointers were checked.
        unsafe { made.query(kind, to).ok() }
    }

    fn LockServer(&self, _: BOOL) -> Result<()> {
        Ok(())
    }
}

/// What the pictures look like, as far as it matters to whoever shows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Look {
    width: u32,
    height: u32,
    bt601: bool,
    full_range: bool,
}

impl Look {
    fn of(p: &Waiting) -> Self {
        Self { width: p.width, height: p.height, bt601: p.bt601, full_range: p.full_range }
    }

    /// The size it is stored in: NV12 has one colour for two pixels each way.
    fn stored(self) -> (usize, usize) {
        (self.width.next_multiple_of(2) as usize, self.height.next_multiple_of(2) as usize)
    }

    fn bytes(self) -> usize {
        let (w, h) = self.stored();
        w * h * 3 / 2
    }
}

#[derive(Default)]
struct State {
    decoder: Option<Decoder>,
    input: Option<IMFMediaType>,
    output: Option<IMFMediaType>,
    look: Option<Look>,
    /// Frames per second as a fraction.
    rate: (u32, u32),
    /// Pictures go there as textures, if the reader has a graphics device.
    device: Option<ID3D11Device>,
    ending: bool,
    /// For the way to the card.
    picture: Vec<u8>,
}

#[implement(IMFTransform)]
struct Av1 {
    state: Mutex<State>,
    about: IMFAttributes,
    about_output: IMFAttributes,
}

// SAFETY for all below: COM calls with checked results.

fn attributes() -> Result<IMFAttributes> {
    let mut a = None;
    unsafe { MFCreateAttributes(&mut a, 4)? };
    a.ok_or_else(|| E_FAIL.into())
}

impl Av1 {
    fn new() -> Result<Self> {
        let about = attributes()?;
        unsafe { about.SetUINT32(&MF_SA_D3D11_AWARE, 1)? };
        Ok(Self { state: Mutex::default(), about, about_output: attributes()? })
    }
}

impl State {
    fn output_type(&self) -> Result<IMFMediaType> {
        let look = self.look.ok_or(MF_E_TRANSFORM_TYPE_NOT_SET)?;
        let (w, h) = look.stored();
        let both = |a: u32, b: u32| u64::from(a) << 32 | u64::from(b);
        unsafe {
            let t = MFCreateMediaType()?;
            t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
            t.SetUINT64(&MF_MT_FRAME_SIZE, both(w as u32, h as u32))?;
            t.SetUINT64(&MF_MT_FRAME_RATE, both(self.rate.0, self.rate.1))?;
            t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, both(1, 1))?;
            t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            t.SetUINT32(&MF_MT_DEFAULT_STRIDE, w as u32)?;
            t.SetUINT32(&MF_MT_SAMPLE_SIZE, look.bytes() as u32)?;
            t.SetUINT32(&MF_MT_FIXED_SIZE_SAMPLES, 1)?;
            t.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)?;
            let matrix = if look.bt601 { MFVideoTransferMatrix_BT601 } else { MFVideoTransferMatrix_BT709 };
            t.SetUINT32(&MF_MT_YUV_MATRIX, matrix.0 as u32)?;
            let range = if look.full_range { MFNominalRange_0_255 } else { MFNominalRange_16_235 };
            t.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, range.0 as u32)?;
            Ok(t)
        }
    }

    fn take_input(&mut self, t: Option<&IMFMediaType>, only_ask: bool) -> Result<()> {
        let Some(t) = t else {
            if !only_ask {
                *self = Self { device: self.device.take(), ..Self::default() };
            }
            return Ok(());
        };
        let (look, rate) = unsafe {
            if t.GetGUID(&MF_MT_MAJOR_TYPE)? != MFMediaType_Video || t.GetGUID(&MF_MT_SUBTYPE)? != MFVideoFormat_AV1 {
                return Err(MF_E_INVALIDMEDIATYPE.into());
            }
            let (width, height) = unpack(t.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0));
            if !(1..=16384).contains(&width) || !(1..=16384).contains(&height) {
                return Err(MF_E_INVALIDMEDIATYPE.into());
            }
            let look = Look {
                width,
                height,
                bt601: t.GetUINT32(&MF_MT_YUV_MATRIX).is_ok_and(|m| m == MFVideoTransferMatrix_BT601.0 as u32),
                full_range: t.GetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE).is_ok_and(|r| r == MFNominalRange_0_255.0 as u32),
            };
            let rate = unpack(t.GetUINT64(&MF_MT_FRAME_RATE).unwrap_or(0));
            (look, if rate.0 > 0 && rate.1 > 0 { rate } else { (60, 1) })
        };
        if !only_ask {
            self.input = Some(t.clone());
            (self.look, self.rate, self.output, self.decoder) = (Some(look), rate, None, None);
        }
        Ok(())
    }

    /// Copies the waiting picture into a sample of its own.
    fn sample(&mut self, p: Waiting, look: Look) -> Result<IMFSample> {
        let (w, h) = look.stored();
        let decoder = self.decoder.as_mut().ok_or(MF_E_TRANSFORM_TYPE_NOT_SET)?;
        let failed = |e: String| {
            crate::log::warn("codecs", &e);
            windows::core::Error::from(E_FAIL)
        };
        let buffer = unsafe {
            if let Some(device) = &self.device {
                self.picture.resize(look.bytes(), 0);
                decoder.take(p, &mut self.picture, w, h).map_err(failed)?;
                on_card(device, &self.picture, (w, h))?
            } else {
                let buffer = MFCreateMemoryBuffer(look.bytes() as u32)?;
                let mut to = std::ptr::null_mut();
                buffer.Lock(&mut to, None, None)?;
                let taken = decoder.take(p, std::slice::from_raw_parts_mut(to, look.bytes()), w, h);
                buffer.Unlock()?;
                taken.map_err(failed)?;
                buffer
            }
        };
        unsafe {
            buffer.SetCurrentLength(look.bytes() as u32)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(p.time)?;
            sample.SetSampleDuration(10_000_000 * i64::from(self.rate.1) / i64::from(self.rate.0))?;
            Ok(sample)
        }
    }
}

/// Like the pictures of a decoder on the graphics card, which is what players
/// and encoders there expect.
unsafe fn on_card(device: &ID3D11Device, nv12: &[u8], (w, h): (usize, usize)) -> Result<IMFMediaBuffer> {
    let desc = D3D11_TEXTURE2D_DESC { BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32, ..crate::gpu::texture_desc((w as u32, h as u32), DXGI_FORMAT_NV12) };
    let mut texture = None;
    device.CreateTexture2D(&desc, None, Some(&mut texture))?;
    let texture: ID3D11Texture2D = texture.ok_or(E_FAIL)?;
    device.GetImmediateContext()?.UpdateSubresource(&texture, 0, None, nv12.as_ptr().cast(), w as u32, nv12.len() as u32);
    MFCreateDXGISurfaceBuffer(&ID3D11Texture2D::IID, &texture, 0, false)
}

unsafe fn device_of(manager: usize) -> Result<Option<ID3D11Device>> {
    let raw = manager as *mut c_void;
    let Some(manager) = IUnknown::from_raw_borrowed(&raw) else { return Ok(None) };
    let manager: IMFDXGIDeviceManager = manager.cast()?;
    let handle = manager.OpenDeviceHandle()?;
    let mut device: Option<ID3D11Device> = None;
    let got = manager.GetVideoService(handle, &ID3D11Device::IID, (&raw mut device).cast());
    let _ = manager.CloseDeviceHandle(handle);
    got?;
    Ok(device)
}

impl Av1_Impl {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn first(stream: u32) -> Result<()> {
    if stream == 0 { Ok(()) } else { Err(MF_E_INVALIDSTREAMNUMBER.into()) }
}

fn no<T>(why: HRESULT) -> Result<T> {
    Err(why.into())
}

#[allow(clippy::not_unsafe_ptr_arg_deref)]
impl IMFTransform_Impl for Av1_Impl {
    fn GetStreamLimits(&self, in_min: *mut u32, in_max: *mut u32, out_min: *mut u32, out_max: *mut u32) -> Result<()> {
        for p in [in_min, in_max, out_min, out_max] {
            if p.is_null() {
                return no(E_POINTER);
            }
            // SAFETY: just checked.
            unsafe { *p = 1 };
        }
        Ok(())
    }

    fn GetStreamCount(&self, inputs: *mut u32, outputs: *mut u32) -> Result<()> {
        if inputs.is_null() || outputs.is_null() {
            return no(E_POINTER);
        }
        // SAFETY: just checked.
        unsafe { (*inputs, *outputs) = (1, 1) };
        Ok(())
    }

    fn GetStreamIDs(&self, _: u32, _: *mut u32, _: u32, _: *mut u32) -> Result<()> {
        no(E_NOTIMPL)
    }

    fn GetInputStreamInfo(&self, stream: u32, info: *mut MFT_INPUT_STREAM_INFO) -> Result<()> {
        first(stream)?;
        if info.is_null() {
            return no(E_POINTER);
        }
        let flags = MFT_INPUT_STREAM_WHOLE_SAMPLES.0 | MFT_INPUT_STREAM_SINGLE_SAMPLE_PER_BUFFER.0;
        // SAFETY: just checked.
        unsafe { *info = MFT_INPUT_STREAM_INFO { dwFlags: flags as u32, ..Default::default() } };
        Ok(())
    }

    fn GetOutputStreamInfo(&self, stream: u32) -> Result<MFT_OUTPUT_STREAM_INFO> {
        first(stream)?;
        let flags = MFT_OUTPUT_STREAM_WHOLE_SAMPLES.0
            | MFT_OUTPUT_STREAM_SINGLE_SAMPLE_PER_BUFFER.0
            | MFT_OUTPUT_STREAM_FIXED_SAMPLE_SIZE.0
            | MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0;
        let size = self.state().look.map_or(0, Look::bytes);
        Ok(MFT_OUTPUT_STREAM_INFO { dwFlags: flags as u32, cbSize: size as u32, cbAlignment: 0 })
    }

    fn GetAttributes(&self) -> Result<IMFAttributes> {
        Ok(self.about.clone())
    }

    fn GetInputStreamAttributes(&self, _: u32) -> Result<IMFAttributes> {
        no(E_NOTIMPL)
    }

    fn GetOutputStreamAttributes(&self, stream: u32) -> Result<IMFAttributes> {
        first(stream)?;
        Ok(self.about_output.clone())
    }

    fn DeleteInputStream(&self, _: u32) -> Result<()> {
        no(E_NOTIMPL)
    }

    fn AddInputStreams(&self, _: u32, _: *const u32) -> Result<()> {
        no(E_NOTIMPL)
    }

    fn GetInputAvailableType(&self, stream: u32, n: u32) -> Result<IMFMediaType> {
        first(stream)?;
        if n > 0 {
            return no(MF_E_NO_MORE_TYPES);
        }
        // SAFETY: COM calls with checked results.
        unsafe {
            let t = MFCreateMediaType()?;
            t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_AV1)?;
            Ok(t)
        }
    }

    fn GetOutputAvailableType(&self, stream: u32, n: u32) -> Result<IMFMediaType> {
        first(stream)?;
        if n > 0 { no(MF_E_NO_MORE_TYPES) } else { self.state().output_type() }
    }

    fn SetInputType(&self, stream: u32, t: Option<&IMFMediaType>, flags: u32) -> Result<()> {
        first(stream)?;
        self.state().take_input(t, flags & MFT_SET_TYPE_TEST_ONLY.0 as u32 != 0)
    }

    fn SetOutputType(&self, stream: u32, t: Option<&IMFMediaType>, flags: u32) -> Result<()> {
        first(stream)?;
        let mut state = self.state();
        if let Some(t) = t {
            let look = state.look.ok_or(MF_E_TRANSFORM_TYPE_NOT_SET)?;
            // SAFETY: plain calls.
            let (kind, size) = unsafe { (t.GetGUID(&MF_MT_SUBTYPE)?, t.GetUINT64(&MF_MT_FRAME_SIZE).map(unpack)) };
            let (w, h) = look.stored();
            if kind != MFVideoFormat_NV12 || size.is_ok_and(|s| s != (w as u32, h as u32)) {
                return no(MF_E_INVALIDMEDIATYPE);
            }
        }
        if flags & MFT_SET_TYPE_TEST_ONLY.0 as u32 == 0 {
            state.output = t.cloned();
        }
        Ok(())
    }

    fn GetInputCurrentType(&self, stream: u32) -> Result<IMFMediaType> {
        first(stream)?;
        self.state().input.clone().ok_or_else(|| MF_E_TRANSFORM_TYPE_NOT_SET.into())
    }

    fn GetOutputCurrentType(&self, stream: u32) -> Result<IMFMediaType> {
        first(stream)?;
        self.state().output.clone().ok_or_else(|| MF_E_TRANSFORM_TYPE_NOT_SET.into())
    }

    fn GetInputStatus(&self, stream: u32) -> Result<u32> {
        first(stream)?;
        Ok(MFT_INPUT_STATUS_ACCEPT_DATA.0 as u32)
    }

    fn GetOutputStatus(&self) -> Result<u32> {
        no(E_NOTIMPL)
    }

    fn SetOutputBounds(&self, _: i64, _: i64) -> Result<()> {
        no(E_NOTIMPL)
    }

    fn ProcessEvent(&self, _: u32, _: Option<&IMFMediaEvent>) -> Result<()> {
        no(E_NOTIMPL)
    }

    fn ProcessMessage(&self, what: MFT_MESSAGE_TYPE, with: usize) -> Result<()> {
        let mut state = self.state();
        match what {
            MFT_MESSAGE_SET_D3D_MANAGER => {
                // SAFETY: Media Foundation gives a device manager or nothing.
                state.device = unsafe { device_of(with)? };
            }
            MFT_MESSAGE_COMMAND_FLUSH => {
                state.ending = false;
                if let Some(d) = &mut state.decoder {
                    d.flush();
                }
            }
            MFT_MESSAGE_COMMAND_DRAIN => state.ending = true,
            _ => {}
        }
        Ok(())
    }

    fn ProcessInput(&self, stream: u32, sample: Option<&IMFSample>, _: u32) -> Result<()> {
        first(stream)?;
        let sample = sample.ok_or(E_INVALIDARG)?;
        let mut state = self.state();
        if state.input.is_none() || state.output.is_none() {
            return no(MF_E_TRANSFORM_TYPE_NOT_SET);
        }
        state.ending = false;
        if state.decoder.is_none() {
            let decoder = Decoder::open(crate::limits::cores()).map_err(|_| windows::core::Error::from(E_FAIL))?;
            state.decoder = Some(decoder);
        }
        let decoder = state.decoder.as_mut().ok_or(E_FAIL)?;
        // SAFETY: the data is read between locking and unlocking the buffer.
        let given = unsafe {
            let time = sample.GetSampleTime().unwrap_or(0);
            let buffer = sample.ConvertToContiguousBuffer()?;
            let (mut data, mut len) = (std::ptr::null_mut(), 0);
            buffer.Lock(&mut data, None, Some(&mut len))?;
            let given = if data.is_null() || len == 0 { Ok(true) } else { decoder.give(std::slice::from_raw_parts(data, len as usize), time) };
            let _ = buffer.Unlock();
            given
        };
        match given {
            Ok(true) => Ok(()),
            Ok(false) => no(MF_E_NOTACCEPTING),
            // One broken picture is no reason to stop: the next key frame is fine.
            Err(e) => {
                crate::log::warn("codecs", &e);
                Ok(())
            }
        }
    }

    fn ProcessOutput(&self, _: u32, count: u32, samples: *mut MFT_OUTPUT_DATA_BUFFER, status: *mut u32) -> Result<()> {
        if count == 0 || samples.is_null() {
            return no(E_INVALIDARG);
        }
        // SAFETY: the caller has room for one at least.
        let to = unsafe { &mut *samples };
        if !status.is_null() {
            // SAFETY: just checked.
            unsafe { *status = 0 };
        }
        let mut state = self.state();
        if state.output.is_none() {
            return no(MF_E_TRANSFORM_TYPE_NOT_SET);
        }
        let ending = state.ending;
        let waiting = match state.decoder.as_mut().map(|d| d.look(ending)) {
            Some(Ok(Some(p))) => p,
            Some(Err(e)) => {
                crate::log::warn("codecs", &e);
                return no(MF_E_TRANSFORM_NEED_MORE_INPUT);
            }
            _ => return no(MF_E_TRANSFORM_NEED_MORE_INPUT),
        };
        let look = Look::of(&waiting);
        if state.look != Some(look) {
            (state.look, state.output) = (Some(look), None);
            to.dwStatus = MFT_OUTPUT_DATA_BUFFER_FORMAT_CHANGE.0 as u32;
            return no(MF_E_TRANSFORM_STREAM_CHANGE);
        }
        to.pSample = ManuallyDrop::new(Some(state.sample(waiting, look)?));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{encode, missing, picture};
    use super::super::{Kind, Pass};
    use super::*;

    unsafe fn sample_of(data: &[u8], time: i64) -> IMFSample {
        let buffer = MFCreateMemoryBuffer(data.len() as u32).unwrap();
        let mut to = std::ptr::null_mut();
        buffer.Lock(&mut to, None, None).unwrap();
        std::ptr::copy_nonoverlapping(data.as_ptr(), to, data.len());
        buffer.Unlock().unwrap();
        buffer.SetCurrentLength(data.len() as u32).unwrap();
        let sample = MFCreateSample().unwrap();
        sample.AddBuffer(&buffer).unwrap();
        sample.SetSampleTime(time).unwrap();
        sample
    }

    /// The time and bytes of the next picture.
    unsafe fn next(t: &IMFTransform) -> std::result::Result<(i64, Vec<u8>), HRESULT> {
        let mut out = [MFT_OUTPUT_DATA_BUFFER::default()];
        t.ProcessOutput(0, &mut out, &mut 0).map_err(|e| e.code())?;
        let sample = ManuallyDrop::take(&mut out[0].pSample).unwrap();
        let buffer = sample.ConvertToContiguousBuffer().unwrap();
        let (mut data, mut len) = (std::ptr::null_mut(), 0);
        buffer.Lock(&mut data, None, Some(&mut len)).unwrap();
        let bytes = std::slice::from_raw_parts(data, len as usize).to_vec();
        buffer.Unlock().unwrap();
        Ok((sample.GetSampleTime().unwrap(), bytes))
    }

    #[test]
    fn it_decodes_like_one_of_windows() {
        if missing() {
            return;
        }
        crate::mf::keep_running();
        let (_, coded) = encode(Kind::Av1, 3_000_000, Pass::Only, 40);
        // SAFETY: COM calls with checked results.
        unsafe {
            let maker: IClassFactory = Maker.into();
            let t: IMFTransform = maker.CreateInstance(None).unwrap();
            assert_eq!(t.GetOutputAvailableType(0, 0).unwrap_err().code(), MF_E_TRANSFORM_TYPE_NOT_SET);
            let takes = t.GetInputAvailableType(0, 0).unwrap();
            // A wrong size in the file: the pictures know better.
            takes.SetUINT64(&MF_MT_FRAME_SIZE, 640 << 32 | 360).unwrap();
            t.SetInputType(0, &takes, 0).unwrap();
            t.SetOutputType(0, &t.GetOutputAvailableType(0, 0).unwrap(), 0).unwrap();
            let (mut seen, mut changes) = (Vec::new(), 0);
            let mut read = |all: bool| loop {
                match next(&t) {
                    Ok(p) => seen.push(p),
                    Err(MF_E_TRANSFORM_STREAM_CHANGE) => {
                        changes += 1;
                        let gives = t.GetOutputAvailableType(0, 0).unwrap();
                        assert_eq!(unpack(gives.GetUINT64(&MF_MT_FRAME_SIZE).unwrap()), (320, 192));
                        t.SetOutputType(0, &gives, 0).unwrap();
                    }
                    Err(e) => return assert_eq!(e, MF_E_TRANSFORM_NEED_MORE_INPUT, "{all}"),
                }
            };
            for c in &coded {
                let sample = sample_of(&c.data, c.n as i64 * 333_333);
                while let Err(e) = t.ProcessInput(0, &sample, 0) {
                    assert_eq!(e.code(), MF_E_NOTACCEPTING);
                    read(false);
                }
                read(false);
            }
            t.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0).unwrap();
            read(true);
            assert_eq!(changes, 1);
            assert_eq!(seen.iter().map(|s| s.0).collect::<Vec<_>>(), (0..40).map(|n| n * 333_333).collect::<Vec<_>>());
            for (n, (_, bytes)) in seen.iter().enumerate() {
                let off: u64 = bytes.iter().zip(picture(n)).map(|(a, b)| u64::from(a.abs_diff(b))).sum();
                assert!(off < bytes.len() as u64 * 6, "picture {n}");
            }
            // A jump back.
            t.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0).unwrap();
            t.ProcessInput(0, &sample_of(&coded[30].data, 5), 0).unwrap();
            t.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0).unwrap();
            assert_eq!(next(&t).map(|p| p.0), Ok(5));
        }
    }

    #[test]
    fn windows_finds_it() {
        if missing() {
            return;
        }
        offer();
        assert!(!crate::mf::transforms(MFT_CATEGORY_VIDEO_DECODER, MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_LOCALMFT, Some(TAKES), None).is_empty());
    }
}
