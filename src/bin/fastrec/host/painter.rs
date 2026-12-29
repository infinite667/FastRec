//! Draws what egui made, with Direct3D 11. OpenGL would load a second graphics
//! driver of more than 100 MB, and flickers with some of them.

use std::collections::HashMap;
use std::mem::{offset_of, size_of};

use egui::epaint::{Mesh, Primitive, Vertex};
use egui::{ClippedPrimitive, Color32, ColorImage, ImageData, Rect, TextureFilter, TextureId, TextureOptions, TextureWrapMode, TexturesDelta};
use windows::core::{s, Interface, Result};
use windows::Win32::Foundation::{BOOL, E_FAIL, HMODULE, HWND, RECT};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_11_0,
    D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST,
};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R32G32_FLOAT, DXGI_FORMAT_R32_UINT, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGIDevice1, IDXGIDevice3, IDXGIFactory2, IDXGISwapChain1, DXGI_MWA_NO_ALT_ENTER, DXGI_MWA_NO_WINDOW_CHANGES, DXGI_PRESENT,
    DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG, DXGI_SWAP_EFFECT_DISCARD,
    DXGI_USAGE_RENDER_TARGET_OUTPUT,
};

/// Room for this many corners from the start, so that it rarely grows.
const FIRST_ROOM: usize = 16 * 1024;

type Buffer = ID3D11Buffer;

pub struct Painter {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    target: Target,
    screen: Buffer,
    corners: Growing,
    order: Growing,
    looks: HashMap<TextureOptions, ID3D11SamplerState>,
    pictures: HashMap<TextureId, Picture>,
}

/// Where the frame goes.
enum Target {
    Window { chain: IDXGISwapChain1, size: [u32; 2], view: Option<ID3D11RenderTargetView> },
    #[cfg(test)]
    Picture { texture: ID3D11Texture2D, size: [u32; 2], view: ID3D11RenderTargetView },
}

struct Picture {
    texture: ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
    size: [usize; 2],
    look: TextureOptions,
}

/// A buffer that is filled anew for each frame.
struct Growing {
    buffer: Buffer,
    bytes: usize,
    kind: D3D11_BIND_FLAG,
}

impl Painter {
    /// `size` in pixels.
    pub fn for_window(window: HWND, size: [u32; 2]) -> Result<Self> {
        let (device, context) = device()?;
        let chain = chain_for(&device, window, size)?;
        Self::new(device, context, Target::Window { chain, size: size.map(|side| side.max(1)), view: None })
    }

    fn new(device: ID3D11Device, context: ID3D11DeviceContext, target: Target) -> Result<Self> {
        let screen = buffer(&device, 16, D3D11_BIND_CONSTANT_BUFFER)?;
        let corners = Growing::new(&device, FIRST_ROOM * size_of::<Vertex>(), D3D11_BIND_VERTEX_BUFFER)?;
        let order = Growing::new(&device, FIRST_ROOM * 2 * size_of::<u32>(), D3D11_BIND_INDEX_BUFFER)?;
        set_up(&device, &context, &screen)?;
        Ok(Self { device, context, target, screen, corners, order, looks: HashMap::new(), pictures: HashMap::new() })
    }

    /// The longest side a picture may have on this card.
    pub fn longest_side(&self) -> usize {
        // SAFETY: a plain question.
        if unsafe { self.device.GetFeatureLevel() } == D3D_FEATURE_LEVEL_11_0 { 16384 } else { 8192 }
    }

    /// Draws one frame. The window shows it only after [`Self::show`].
    pub fn paint(&mut self, size: [u32; 2], pixels_per_point: f32, clear: Color32, shapes: &[ClippedPrimitive], changes: &TexturesDelta) -> Result<()> {
        self.take_pictures(changes)?;
        self.draw(size, pixels_per_point, clear, shapes)?;
        self.let_go(changes);
        Ok(())
    }

    /// For a frame nobody sees. egui sends a picture only once, and what the
    /// window showed last has to stay for its preview in the taskbar.
    pub fn skip(&mut self, changes: &TexturesDelta) -> Result<()> {
        self.take_pictures(changes)?;
        self.let_go(changes);
        Ok(())
    }

    fn take_pictures(&mut self, changes: &TexturesDelta) -> Result<()> {
        changes.set.iter().try_for_each(|(id, change)| self.set_picture(*id, change))
    }

    fn let_go(&mut self, changes: &TexturesDelta) {
        for id in &changes.free {
            self.pictures.remove(id);
        }
    }

    fn draw(&mut self, size: [u32; 2], pixels_per_point: f32, clear: Color32, shapes: &[ClippedPrimitive]) -> Result<()> {
        let view = self.view(size)?;
        let meshes: Vec<(&Mesh, RECT)> = shapes
            .iter()
            .filter_map(|shape| match &shape.primitive {
                Primitive::Mesh(mesh) => Some((mesh, cut(shape.clip_rect, pixels_per_point, size)?)),
                Primitive::Callback(_) => None,
            })
            .filter(|(mesh, _)| !mesh.indices.is_empty())
            .collect();
        self.corners.fill(&self.device, &self.context, meshes.iter().map(|(mesh, _)| mesh.vertices.as_slice()))?;
        self.order.fill(&self.device, &self.context, meshes.iter().map(|(mesh, _)| mesh.indices.as_slice()))?;
        let scale = size.map(|side| 2.0 * pixels_per_point / side as f32);
        fill(&self.context, &self.screen, [[scale[0], scale[1], 0.0, 0.0].as_slice()].into_iter())?;

        // SAFETY: all of it belongs to this device and outlives the calls.
        // The ranges drawn are the ones just filled.
        unsafe {
            let context = &self.context;
            context.OMSetRenderTargets(Some(&[Some(view.clone())]), None);
            context.ClearRenderTargetView(&view, &clear.to_normalized_gamma_f32());
            context.RSSetViewports(Some(&[D3D11_VIEWPORT { Width: size[0] as f32, Height: size[1] as f32, MaxDepth: 1.0, ..Default::default() }]));
            let (stride, start) = (size_of::<Vertex>() as u32, 0);
            context.IASetVertexBuffers(0, 1, Some(&Some(self.corners.buffer.clone())), Some(&stride), Some(&start));
            context.IASetIndexBuffer(&self.order.buffer, DXGI_FORMAT_R32_UINT, 0);
            let (mut first_corner, mut first) = (0, 0);
            let mut bound = None;
            for (mesh, cut) in meshes {
                let (corner, at) = (first_corner, first);
                first_corner += mesh.vertices.len() as i32;
                first += mesh.indices.len() as u32;
                let Some(picture) = self.pictures.get(&mesh.texture_id) else { continue };
                if bound.replace(mesh.texture_id) != Some(mesh.texture_id) {
                    context.PSSetShaderResources(0, Some(&[Some(picture.view.clone())]));
                    context.PSSetSamplers(0, Some(&[self.looks.get(&picture.look).cloned()]));
                }
                context.RSSetScissorRects(Some(&[cut]));
                context.DrawIndexed(mesh.indices.len() as u32, at, corner);
            }
        }
        Ok(())
    }

    /// Puts the frame on the screen, and waits for it if `in_step`.
    pub fn show(&mut self, in_step: bool) -> Result<()> {
        match &self.target {
            // SAFETY: a plain call on our own chain.
            Target::Window { chain, .. } => unsafe { chain.Present(u32::from(in_step), DXGI_PRESENT(0)) }.ok(),
            #[cfg(test)]
            Target::Picture { .. } => Ok(()),
        }
    }

    /// Lets the driver give back what it only holds for later.
    pub fn rest(&self) {
        // SAFETY: plain calls. What is needed again is made again.
        unsafe {
            self.context.Flush();
            if let Ok(device) = self.device.cast::<IDXGIDevice3>() {
                device.Trim();
            }
        }
    }

    /// What `paint` drew last. Has to come before [`Self::show`].
    pub fn read(&self) -> Result<ColorImage> {
        let texture: ID3D11Texture2D = match &self.target {
            // SAFETY: the first picture is the one drawn to.
            Target::Window { chain, .. } => unsafe { chain.GetBuffer(0) }?,
            #[cfg(test)]
            Target::Picture { texture, .. } => texture.clone(),
        };
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: the copy has the size of the original, and each row read
        // lies within what was mapped.
        unsafe {
            texture.GetDesc(&mut desc);
            let copy_desc = D3D11_TEXTURE2D_DESC {
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                MiscFlags: 0,
                ..desc
            };
            let mut copy = None;
            self.device.CreateTexture2D(&copy_desc, None, Some(&mut copy))?;
            let copy = copy.ok_or(E_FAIL)?;
            self.context.CopyResource(&copy, &texture);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            self.context.Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            let (width, height) = (desc.Width as usize, desc.Height as usize);
            let mut pixels = Vec::with_capacity(width * height);
            for row in 0..height {
                let start = mapped.pData.cast::<u8>().add(row * mapped.RowPitch as usize);
                let row = std::slice::from_raw_parts(start, width * 4);
                pixels.extend(row.chunks_exact(4).map(|p| Color32::from_rgb(p[2], p[1], p[0])));
            }
            self.context.Unmap(&copy, 0);
            Ok(ColorImage { size: [width, height], pixels })
        }
    }

    /// The picture to draw to, in this size.
    fn view(&mut self, wanted: [u32; 2]) -> Result<ID3D11RenderTargetView> {
        match &mut self.target {
            Target::Window { chain, size, view } => {
                if *size != wanted {
                    *view = None;
                    // SAFETY: nothing may hold the old pictures while they are
                    // replaced; ours was dropped, and this takes the context's.
                    unsafe {
                        self.context.OMSetRenderTargets(None, None);
                        chain.ResizeBuffers(0, wanted[0], wanted[1], Default::default(), DXGI_SWAP_CHAIN_FLAG(0))?;
                    }
                    *size = wanted;
                }
                if let Some(view) = view {
                    return Ok(view.clone());
                }
                // SAFETY: COM calls with checked results.
                let new = view_of(&self.device, &unsafe { chain.GetBuffer::<ID3D11Texture2D>(0) }?)?;
                *view = Some(new.clone());
                Ok(new)
            }
            #[cfg(test)]
            Target::Picture { size, view, .. } => {
                assert_eq!(*size, wanted);
                Ok(view.clone())
            }
        }
    }

    fn set_picture(&mut self, id: TextureId, change: &egui::epaint::ImageDelta) -> Result<()> {
        let size = change.image.size();
        let pixels: std::borrow::Cow<'_, [Color32]> = match &change.image {
            ImageData::Color(image) => image.pixels.as_slice().into(),
            ImageData::Font(image) => image.srgba_pixels(None).collect::<Vec<_>>().into(),
        };
        if size.contains(&0) || pixels.len() != size[0] * size[1] {
            return Ok(());
        }
        let look = change.options;
        if !self.looks.contains_key(&look) {
            self.looks.insert(look, sampler(&self.device, look)?);
        }
        let at = change.pos.unwrap_or([0, 0]);
        let fits = |old: &Picture| match change.pos {
            Some(_) => at[0] + size[0] <= old.size[0] && at[1] + size[1] <= old.size[1],
            None => old.size == size && old.look.mipmap_mode.is_some() == look.mipmap_mode.is_some(),
        };
        if !self.pictures.get(&id).is_some_and(fits) {
            if change.pos.is_some() {
                return Ok(());
            }
            // The old one goes first: both at once would take twice the room.
            self.pictures.remove(&id);
            self.pictures.insert(id, Picture::new(&self.device, size, look)?);
        }
        let Some(picture) = self.pictures.get_mut(&id) else { return Ok(()) };
        picture.look = look;
        let area = D3D11_BOX {
            left: at[0] as u32,
            top: at[1] as u32,
            front: 0,
            right: (at[0] + size[0]) as u32,
            bottom: (at[1] + size[1]) as u32,
            back: 1,
        };
        // SAFETY: the area lies within the picture, and there are as many
        // pixels as it has. Both were looked at above.
        unsafe {
            self.context.UpdateSubresource(&picture.texture, 0, Some(&area), pixels.as_ptr().cast(), (size[0] * 4) as u32, 0);
            if look.mipmap_mode.is_some() {
                self.context.GenerateMips(&picture.view);
            }
        }
        Ok(())
    }
}

impl Picture {
    fn new(device: &ID3D11Device, size: [usize; 2], look: TextureOptions) -> Result<Self> {
        let small_ones = look.mipmap_mode.is_some();
        let bind = if small_ones { D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0 } else { D3D11_BIND_SHADER_RESOURCE.0 };
        let desc = D3D11_TEXTURE2D_DESC {
            Width: size[0] as u32,
            Height: size[1] as u32,
            MipLevels: u32::from(!small_ones),
            ArraySize: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: bind as u32,
            MiscFlags: if small_ones { D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32 } else { 0 },
            ..Default::default()
        };
        let (mut texture, mut view) = (None, None);
        // SAFETY: COM calls with checked results.
        unsafe {
            device.CreateTexture2D(&desc, None, Some(&mut texture))?;
            let texture: ID3D11Texture2D = texture.ok_or(E_FAIL)?;
            device.CreateShaderResourceView(&texture, None, Some(&mut view))?;
            Ok(Self { texture, view: view.ok_or(E_FAIL)?, size, look })
        }
    }
}

impl Growing {
    fn new(device: &ID3D11Device, bytes: usize, kind: D3D11_BIND_FLAG) -> Result<Self> {
        Ok(Self { buffer: buffer(device, bytes, kind)?, bytes, kind })
    }

    fn fill<'a, T: Copy + 'a>(&mut self, device: &ID3D11Device, context: &ID3D11DeviceContext, parts: impl Iterator<Item = &'a [T]> + Clone) -> Result<()> {
        let bytes: usize = parts.clone().map(size_of_val).sum();
        if bytes > self.bytes {
            *self = Self::new(device, bytes.next_power_of_two(), self.kind)?;
        }
        fill(context, &self.buffer, parts)
    }
}

/// Copies the parts into the buffer, one behind the other. They have to fit.
fn fill<'a, T: Copy + 'a>(context: &ID3D11DeviceContext, buffer: &Buffer, parts: impl Iterator<Item = &'a [T]>) -> Result<()> {
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    // SAFETY: the callers made the buffer large enough, and it is written to
    // only while mapped.
    unsafe {
        context.Map(buffer, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped))?;
        let mut to = mapped.pData.cast::<T>();
        for part in parts {
            std::ptr::copy_nonoverlapping(part.as_ptr(), to, part.len());
            to = to.add(part.len());
        }
        context.Unmap(buffer, 0);
    }
    Ok(())
}

fn buffer(device: &ID3D11Device, bytes: usize, kind: D3D11_BIND_FLAG) -> Result<Buffer> {
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: bytes as u32,
        Usage: D3D11_USAGE_DYNAMIC,
        BindFlags: kind.0 as u32,
        CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
        ..Default::default()
    };
    let mut buffer = None;
    // SAFETY: a COM call with a checked result.
    unsafe { device.CreateBuffer(&desc, None, Some(&mut buffer)) }?;
    buffer.ok_or_else(|| E_FAIL.into())
}

/// On the card the screen is on, or drawn by the processor where there is none.
/// Only the window's thread uses it, so the driver needs no threads for it.
fn device() -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let on = |kind| {
        let (mut device, mut context) = (None, None);
        // SAFETY: COM calls with checked results.
        unsafe {
            D3D11CreateDevice(
                None,
                kind,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_SINGLETHREADED | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS,
                Some(&[D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_10_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
        }
        Ok((device.ok_or(E_FAIL)?, context.ok_or(E_FAIL)?))
    };
    on(D3D_DRIVER_TYPE_HARDWARE).or_else(|_: windows::core::Error| on(D3D_DRIVER_TYPE_WARP))
}

fn chain_for(device: &ID3D11Device, window: HWND, size: [u32; 2]) -> Result<IDXGISwapChain1> {
    let desc = DXGI_SWAP_CHAIN_DESC1 {
        Width: size[0].max(1),
        Height: size[1].max(1),
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
        BufferCount: 1,
        // The older way, on purpose. What the newer one (flip) shows can become
        // a layer of its own on the screen, next to all other windows. Windows
        // and the driver switch that on and off when something comes above it,
        // like the taskbar, and with some drivers the screen flickers then.
        SwapEffect: DXGI_SWAP_EFFECT_DISCARD,
        ..Default::default()
    };
    // SAFETY: COM calls with checked results, for a window of this thread.
    unsafe {
        let dxgi: IDXGIDevice1 = device.cast()?;
        // One frame ahead at most, so that the pointer feels direct.
        let _ = dxgi.SetMaximumFrameLatency(1);
        let factory: IDXGIFactory2 = dxgi.GetAdapter()?.GetParent()?;
        let chain = factory.CreateSwapChainForHwnd(device, window, &desc, None, None)?;
        let _ = factory.MakeWindowAssociation(window, DXGI_MWA_NO_WINDOW_CHANGES | DXGI_MWA_NO_ALT_ENTER);
        Ok(chain)
    }
}

fn view_of(device: &ID3D11Device, texture: &ID3D11Texture2D) -> Result<ID3D11RenderTargetView> {
    let mut view = None;
    // SAFETY: a COM call with a checked result.
    unsafe { device.CreateRenderTargetView(texture, None, Some(&mut view)) }?;
    view.ok_or_else(|| E_FAIL.into())
}

/// What stays the same for every frame.
fn set_up(device: &ID3D11Device, context: &ID3D11DeviceContext, screen: &Buffer) -> Result<()> {
    let (vertex, pixel) = (include_bytes!("ui_vs.cso"), include_bytes!("ui_ps.cso"));
    let part = |name, format, offset: usize| D3D11_INPUT_ELEMENT_DESC {
        SemanticName: name,
        Format: format,
        AlignedByteOffset: offset as u32,
        InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
        ..Default::default()
    };
    let corner = [
        part(s!("POSITION"), DXGI_FORMAT_R32G32_FLOAT, offset_of!(Vertex, pos)),
        part(s!("TEXCOORD"), DXGI_FORMAT_R32G32_FLOAT, offset_of!(Vertex, uv)),
        part(s!("COLOR"), DXGI_FORMAT_R8G8B8A8_UNORM, offset_of!(Vertex, color)),
    ];
    let mut blend = D3D11_BLEND_DESC::default();
    // Colours come multiplied with their alpha.
    blend.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
        BlendEnable: true.into(),
        SrcBlend: D3D11_BLEND_ONE,
        DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
        BlendOp: D3D11_BLEND_OP_ADD,
        SrcBlendAlpha: D3D11_BLEND_INV_DEST_ALPHA,
        DestBlendAlpha: D3D11_BLEND_ONE,
        BlendOpAlpha: D3D11_BLEND_OP_ADD,
        RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
    };
    let sides = D3D11_RASTERIZER_DESC {
        FillMode: D3D11_FILL_SOLID,
        CullMode: D3D11_CULL_NONE,
        DepthClipEnable: BOOL(1),
        ScissorEnable: BOOL(1),
        ..Default::default()
    };
    let flat = D3D11_DEPTH_STENCIL_DESC::default();
    let (mut vs, mut ps, mut layout, mut blending, mut raster, mut depth) = (None, None, None, None, None, None);
    // SAFETY: COM calls with checked results; the context keeps what it is given.
    unsafe {
        device.CreateVertexShader(vertex, None, Some(&mut vs))?;
        device.CreatePixelShader(pixel, None, Some(&mut ps))?;
        device.CreateInputLayout(&corner, vertex, Some(&mut layout))?;
        device.CreateBlendState(&blend, Some(&mut blending))?;
        device.CreateRasterizerState(&sides, Some(&mut raster))?;
        device.CreateDepthStencilState(&flat, Some(&mut depth))?;
        context.VSSetShader(vs.as_ref(), None);
        context.PSSetShader(ps.as_ref(), None);
        context.IASetInputLayout(layout.as_ref());
        context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        context.OMSetBlendState(blending.as_ref(), None, u32::MAX);
        context.OMSetDepthStencilState(depth.as_ref(), 0);
        context.RSSetState(raster.as_ref());
        context.VSSetConstantBuffers(0, Some(&[Some(screen.clone())]));
    }
    Ok(())
}

fn sampler(device: &ID3D11Device, look: TextureOptions) -> Result<ID3D11SamplerState> {
    use TextureFilter::{Linear, Nearest};
    let wrap = match look.wrap_mode {
        TextureWrapMode::ClampToEdge => D3D11_TEXTURE_ADDRESS_CLAMP,
        TextureWrapMode::Repeat => D3D11_TEXTURE_ADDRESS_WRAP,
        TextureWrapMode::MirroredRepeat => D3D11_TEXTURE_ADDRESS_MIRROR,
    };
    let filter = match (look.minification, look.magnification, look.mipmap_mode.unwrap_or(Nearest)) {
        (Nearest, Nearest, Nearest) => D3D11_FILTER_MIN_MAG_MIP_POINT,
        (Nearest, Nearest, Linear) => D3D11_FILTER_MIN_MAG_POINT_MIP_LINEAR,
        (Nearest, Linear, Nearest) => D3D11_FILTER_MIN_POINT_MAG_LINEAR_MIP_POINT,
        (Nearest, Linear, Linear) => D3D11_FILTER_MIN_POINT_MAG_MIP_LINEAR,
        (Linear, Nearest, Nearest) => D3D11_FILTER_MIN_LINEAR_MAG_MIP_POINT,
        (Linear, Nearest, Linear) => D3D11_FILTER_MIN_LINEAR_MAG_POINT_MIP_LINEAR,
        (Linear, Linear, Nearest) => D3D11_FILTER_MIN_MAG_LINEAR_MIP_POINT,
        (Linear, Linear, Linear) => D3D11_FILTER_MIN_MAG_MIP_LINEAR,
    };
    let desc = D3D11_SAMPLER_DESC {
        Filter: filter,
        AddressU: wrap,
        AddressV: wrap,
        AddressW: wrap,
        ComparisonFunc: D3D11_COMPARISON_NEVER,
        MaxLOD: if look.mipmap_mode.is_some() { f32::MAX } else { 0.0 },
        ..Default::default()
    };
    let mut sampler = None;
    // SAFETY: a COM call with a checked result.
    unsafe { device.CreateSamplerState(&desc, Some(&mut sampler)) }?;
    sampler.ok_or_else(|| E_FAIL.into())
}

/// The pixels a shape may touch, or `None` if there are none.
fn cut(clip: Rect, pixels_per_point: f32, size: [u32; 2]) -> Option<RECT> {
    let px = |at: f32, side: u32| (at * pixels_per_point).round().clamp(0.0, side as f32) as i32;
    let cut = RECT { left: px(clip.min.x, size[0]), top: px(clip.min.y, size[1]), right: px(clip.max.x, size[0]), bottom: px(clip.max.y, size[1]) };
    (cut.left < cut.right && cut.top < cut.bottom).then_some(cut)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::epaint::ImageDelta;
    use egui::{pos2, vec2};

    const SIZE: [u32; 2] = [40, 20];

    fn on_a_picture() -> Painter {
        let (device, context) = device().unwrap();
        let mut desc = D3D11_TEXTURE2D_DESC {
            Width: SIZE[0],
            Height: SIZE[1],
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            ..Default::default()
        };
        desc.SampleDesc.Count = 1;
        let mut texture = None;
        unsafe { device.CreateTexture2D(&desc, None, Some(&mut texture)) }.unwrap();
        let texture = texture.unwrap();
        let view = view_of(&device, &texture).unwrap();
        Painter::new(device, context, Target::Picture { texture, size: SIZE, view }).unwrap()
    }

    fn block(rect: Rect, clip: Rect, id: TextureId, color: Color32) -> ClippedPrimitive {
        let mut mesh = Mesh::with_texture(id);
        mesh.add_rect_with_uv(rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), color);
        ClippedPrimitive { clip_rect: clip, primitive: Primitive::Mesh(mesh) }
    }

    fn change(id: u64, image: ColorImage, pos: Option<[usize; 2]>, look: TextureOptions) -> TexturesDelta {
        let delta = ImageDelta { image: image.into(), options: look, pos };
        TexturesDelta { set: vec![(TextureId::Managed(id), delta)], free: vec![] }
    }

    fn near(a: Color32, b: Color32) -> bool {
        a.to_array().iter().zip(b.to_array()).all(|(a, b)| a.abs_diff(b) <= 1)
    }

    #[test]
    fn shapes_keep_their_place_colour_and_edges() {
        let mut painter = on_a_picture();
        let all = Rect::from_min_size(pos2(0.0, 0.0), vec2(20.0, 10.0));
        let picture = TextureId::Managed(1);
        // Two pixels for each point.
        let left = block(Rect::from_min_size(pos2(1.0, 1.0), vec2(4.0, 4.0)), all, picture, Color32::from_rgb(200, 100, 50));
        let half = block(all, Rect::from_min_max(pos2(10.0, 5.0), pos2(20.0, 10.0)), picture, Color32::from_rgba_premultiplied(0, 0, 100, 128));
        let white = change(1, ColorImage::new([2, 2], Color32::WHITE), None, TextureOptions::LINEAR);
        painter.paint(SIZE, 2.0, Color32::from_rgb(20, 40, 60), &[left, half], &white).unwrap();
        let image = painter.read().unwrap();
        let at = |x: usize, y: usize| image[(x, y)];
        for (x, y) in [(2, 2), (9, 9)] {
            assert!(near(at(x, y), Color32::from_rgb(200, 100, 50)), "{:?}", at(x, y));
        }
        for (x, y) in [(1, 5), (10, 5), (5, 1), (5, 10), (19, 15), (25, 9)] {
            assert!(near(at(x, y), Color32::from_rgb(20, 40, 60)), "{:?}", at(x, y));
        }
        assert!(near(at(20, 10), Color32::from_rgb(10, 20, 130)), "{:?}", at(20, 10));
    }

    /// The noise against steps in shadows must not show in them.
    #[test]
    fn dark_pictures_stay_dark() {
        let mut painter = on_a_picture();
        let all = Rect::from_min_size(pos2(0.0, 0.0), vec2(40.0, 20.0));
        for dark in [Color32::BLACK, Color32::from_rgb(1, 0, 1), Color32::from_black_alpha(1), Color32::TRANSPARENT] {
            let picture = change(1, ColorImage::new([40, 20], dark), None, TextureOptions::LINEAR);
            painter.paint(SIZE, 1.0, Color32::BLACK, &[block(all, all, TextureId::Managed(1), Color32::WHITE)], &picture).unwrap();
            let image = painter.read().unwrap();
            assert!(image.pixels.iter().all(|&dot| near(dot, Color32::from_rgb(1, 0, 1))), "{dark:?}");
        }
    }

    #[test]
    fn a_picture_can_change_in_parts_and_go() {
        let mut painter = on_a_picture();
        let all = Rect::from_min_size(pos2(0.0, 0.0), vec2(40.0, 20.0));
        let shape = || block(all, all, TextureId::Managed(1), Color32::WHITE);
        let red = change(1, ColorImage::new([4, 2], Color32::RED), None, TextureOptions::NEAREST);
        painter.paint(SIZE, 1.0, Color32::BLACK, &[shape()], &red).unwrap();
        // One beyond the edge must do nothing, a right one only its part.
        for (pos, size) in [([3, 0], [2, 2]), ([2, 0], [2, 2])] {
            let part = change(1, ColorImage::new(size, Color32::BLUE), Some(pos), TextureOptions::NEAREST);
            painter.paint(SIZE, 1.0, Color32::BLACK, &[shape()], &part).unwrap();
        }
        let image = painter.read().unwrap();
        assert!(near(image[(19, 10)], Color32::RED) && near(image[(20, 10)], Color32::BLUE));
        let gone = TexturesDelta { set: vec![], free: vec![TextureId::Managed(1)] };
        // It can still be seen in the frame that lets it go.
        painter.paint(SIZE, 1.0, Color32::BLACK, &[shape()], &gone).unwrap();
        assert!(near(painter.read().unwrap()[(0, 0)], Color32::RED));
        painter.paint(SIZE, 1.0, Color32::BLACK, &[shape()], &TexturesDelta::default()).unwrap();
        assert!(near(painter.read().unwrap()[(0, 0)], Color32::BLACK));
    }

    #[test]
    fn a_skipped_frame_leaves_the_last_one_and_keeps_its_pictures() {
        let mut painter = on_a_picture();
        let all = Rect::from_min_size(pos2(0.0, 0.0), vec2(40.0, 20.0));
        let of = |id| block(all, all, TextureId::Managed(id), Color32::WHITE);
        painter.paint(SIZE, 1.0, Color32::BLACK, &[of(1)], &change(1, ColorImage::new([1, 1], Color32::RED), None, TextureOptions::LINEAR)).unwrap();
        painter.skip(&change(2, ColorImage::new([1, 1], Color32::GREEN), None, TextureOptions::LINEAR)).unwrap();
        assert!(near(painter.read().unwrap()[(5, 5)], Color32::RED));
        painter.paint(SIZE, 1.0, Color32::BLACK, &[of(2)], &TexturesDelta::default()).unwrap();
        assert!(near(painter.read().unwrap()[(5, 5)], Color32::GREEN));
    }

    #[test]
    fn small_versions_mix_the_whole_picture() {
        let mut painter = on_a_picture();
        let all = Rect::from_min_size(pos2(0.0, 0.0), vec2(40.0, 20.0));
        let mut fine = ColorImage::new([320, 160], Color32::BLACK);
        for (at, pixel) in fine.pixels.iter_mut().enumerate() {
            // Every eighth pixel of eight: without small versions, all black.
            *pixel = if at % 8 < 4 { Color32::BLACK } else { Color32::WHITE };
        }
        let look = TextureOptions { mipmap_mode: Some(TextureFilter::Linear), ..TextureOptions::LINEAR };
        painter.paint(SIZE, 1.0, Color32::BLACK, &[block(all, all, TextureId::Managed(1), Color32::WHITE)], &change(1, fine, None, look)).unwrap();
        let grey = painter.read().unwrap()[(20, 10)].r();
        assert!((110..=145).contains(&grey), "{grey}");
    }

    #[test]
    fn many_shapes_make_more_room() {
        let mut painter = on_a_picture();
        let all = Rect::from_min_size(pos2(0.0, 0.0), vec2(40.0, 20.0));
        let mut shapes = vec![block(all, all, TextureId::Managed(1), Color32::RED); FIRST_ROOM];
        shapes.push(block(all, all, TextureId::Managed(1), Color32::GREEN));
        let white = change(1, ColorImage::new([1, 1], Color32::WHITE), None, TextureOptions::LINEAR);
        painter.paint(SIZE, 1.0, Color32::BLACK, &shapes, &white).unwrap();
        assert!(near(painter.read().unwrap()[(39, 19)], Color32::GREEN));
    }

    #[test]
    fn shapes_outside_are_left_out() {
        let rect = |a: f32, b: f32| Rect::from_min_max(pos2(a, a), pos2(b, b));
        assert_eq!(cut(rect(-5.0, 5.0), 2.0, SIZE), Some(RECT { left: 0, top: 0, right: 10, bottom: 10 }));
        assert_eq!(cut(Rect::EVERYTHING, 1.5, SIZE), Some(RECT { left: 0, top: 0, right: 40, bottom: 20 }));
        for outside in [rect(30.0, 50.0), rect(-9.0, -1.0), rect(4.0, 4.0), Rect::NOTHING] {
            assert_eq!(cut(outside, 1.0, SIZE), None, "{outside:?}");
        }
    }

    /// Not a test: writes the programs for the card, see `ui.hlsl`.
    #[test]
    #[ignore = "writes files of the source"]
    fn make_shaders() {
        use windows::Win32::Graphics::Direct3D::Fxc::{D3DCompile, D3DCOMPILE_OPTIMIZATION_LEVEL3};
        let code = include_str!("ui.hlsl");
        let folder = std::env::var_os("FASTREC_SHADERS_TO").map_or_else(|| concat!(env!("CARGO_MANIFEST_DIR"), "/src/bin/fastrec/host").into(), std::path::PathBuf::from);
        for (main, kind, file) in [(s!("vertex_main"), s!("vs_4_0"), "ui_vs.cso"), (s!("pixel_main"), s!("ps_4_0"), "ui_ps.cso")] {
            let (mut made, mut messages) = (None, None);
            let result = unsafe {
                D3DCompile(code.as_ptr().cast(), code.len(), None, None, None, main, kind, D3DCOMPILE_OPTIMIZATION_LEVEL3, 0, &mut made, Some(&mut messages))
            };
            let bytes = |blob: windows::Win32::Graphics::Direct3D::ID3DBlob| unsafe {
                std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize()).to_vec()
            };
            assert!(result.is_ok(), "{}", messages.map(bytes).map_or_else(String::new, |text| String::from_utf8_lossy(&text).into_owned()));
            std::fs::write(folder.join(file), bytes(made.unwrap())).unwrap();
        }
    }
}
