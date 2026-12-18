//! D3D11/DXGI-Grundlagen: Monitore auflisten, Gerät auf dem passenden Adapter erzeugen,
//! Desktop-Duplication und BGRA→NV12-Konvertierung auf der GPU.

use anyhow::{anyhow, Context, Result};
use std::mem::ManuallyDrop;
use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::{HMODULE, RECT};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::{EnumDisplaySettingsW, DEVMODEW, ENUM_CURRENT_SETTINGS};

pub struct Monitor {
    pub index: u8,
    pub name: String,
    pub adapter: IDXGIAdapter1,
    pub output: IDXGIOutput,
    /// Position/Größe auf dem virtuellen Desktop (physische Pixel, DPI-aware).
    pub rect: RECT,
    pub refresh_hz: u32,
    /// Virtueller Monitor (Zenview-Treiber für virtuelle Bildschirme)
    pub virt: bool,
}

impl Monitor {
    pub fn width(&self) -> u32 {
        (self.rect.right - self.rect.left) as u32
    }
    pub fn height(&self) -> u32 {
        (self.rect.bottom - self.rect.top) as u32
    }
}

pub fn enumerate_monitors() -> Result<Vec<Monitor>> {
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.context("CreateDXGIFactory1")?;
    let mut list = Vec::new();
    let mut ai = 0;
    while let Ok(adapter) = unsafe { factory.EnumAdapters1(ai) } {
        ai += 1;
        let adapter_name = unsafe { adapter.GetDesc1() }
            .map(|d| {
                let end = d.Description.iter().position(|&c| c == 0).unwrap_or(d.Description.len());
                String::from_utf16_lossy(&d.Description[..end])
            })
            .unwrap_or_default();
        let mut oi = 0;
        while let Ok(output) = unsafe { adapter.EnumOutputs(oi) } {
            oi += 1;
            let desc = unsafe { output.GetDesc() }?;
            if !desc.AttachedToDesktop.as_bool() {
                continue;
            }
            let end = desc.DeviceName.iter().position(|&c| c == 0).unwrap_or(desc.DeviceName.len());
            let name = String::from_utf16_lossy(&desc.DeviceName[..end]);
            let mut dm = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, ..Default::default() };
            let hz = unsafe {
                if EnumDisplaySettingsW(PCWSTR(desc.DeviceName.as_ptr()), ENUM_CURRENT_SETTINGS, &mut dm).as_bool() {
                    dm.dmDisplayFrequency
                } else {
                    60
                }
            };
            list.push(Monitor {
                index: list.len() as u8,
                name,
                adapter: adapter.clone(),
                output,
                rect: desc.DesktopCoordinates,
                refresh_hz: hz.max(1),
                virt: crate::vdd::is_virtual_output(&name, &adapter_name),
            });
        }
    }
    if list.is_empty() {
        return Err(anyhow!("keine aktiven Monitore gefunden"));
    }
    Ok(list)
}

/// Aktuelle Mausposition auf dem Desktop (physische Pixel).
pub fn cursor_pos() -> Option<(i32, i32)> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut p = POINT::default();
    unsafe { GetCursorPos(&mut p) }.ok()?;
    Some((p.x, p.y))
}

pub fn create_device(adapter: &IDXGIAdapter1) -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let mut dev = None;
    let mut ctx = None;
    unsafe {
        D3D11CreateDevice(
            adapter,
            D3D_DRIVER_TYPE_UNKNOWN,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
            Some(&[D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0]),
            D3D11_SDK_VERSION,
            Some(&mut dev),
            None,
            Some(&mut ctx),
        )
    }
    .context("D3D11CreateDevice")?;
    let dev = dev.ok_or_else(|| anyhow!("kein D3D11-Gerät"))?;
    let ctx = ctx.ok_or_else(|| anyhow!("kein D3D11-Kontext"))?;
    if let Ok(mt) = ctx.cast::<ID3D11Multithread>() {
        unsafe {
            let _ = mt.SetMultithreadProtected(true);
        }
    }
    Ok((dev, ctx))
}

// ---------------------------------------------------------------------------

pub enum Acquired {
    /// Neues Desktopbild wurde in `dst` kopiert.
    Frame,
    /// Nur der Mauszeiger hat sich bewegt/geändert.
    CursorOnly,
    Timeout,
    /// Duplication ungültig (Auflösungswechsel, UAC, Sperrbildschirm …) – neu erzeugen.
    Lost,
}

#[derive(Default)]
pub struct CursorUpdate {
    pub shape: Option<zenview_proto::control::CursorShape>,
    pub visible: Option<bool>,
}

pub struct Capture {
    dupl: IDXGIOutputDuplication,
    pointer_visible: Option<bool>,
}

impl Capture {
    pub fn new(mon: &Monitor, dev: &ID3D11Device) -> Result<Capture> {
        let out1: IDXGIOutput1 = mon.output.cast()?;
        let dupl = unsafe { out1.DuplicateOutput(dev) }.context("DuplicateOutput (Zugriff verweigert? Sperrbildschirm/UAC/Exklusiv-Vollbild?)")?;
        Ok(Capture { dupl, pointer_visible: None })
    }

    pub fn acquire(&mut self, timeout_ms: u32, dst: &ID3D11Texture2D, ctx: &ID3D11DeviceContext, cursor: &mut CursorUpdate) -> Acquired {
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut res: Option<IDXGIResource> = None;
        if let Err(e) = unsafe { self.dupl.AcquireNextFrame(timeout_ms, &mut info, &mut res) } {
            return if e.code() == DXGI_ERROR_WAIT_TIMEOUT { Acquired::Timeout } else { Acquired::Lost };
        }

        // Mauszeiger (Position wird nicht gebraucht: der Client zeigt sein eigenes Cursor-Symbol).
        if info.LastMouseUpdateTime != 0 {
            let vis = info.PointerPosition.Visible.as_bool();
            if self.pointer_visible != Some(vis) {
                self.pointer_visible = Some(vis);
                cursor.visible = Some(vis);
            }
        }
        if info.PointerShapeBufferSize > 0 {
            cursor.shape = self.read_shape(info.PointerShapeBufferSize);
        }

        let mut result = Acquired::CursorOnly;
        if info.LastPresentTime != 0 {
            if let Some(tex) = res.as_ref().and_then(|r| r.cast::<ID3D11Texture2D>().ok()) {
                unsafe { ctx.CopyResource(dst, &tex) };
                result = Acquired::Frame;
            }
        }
        unsafe {
            let _ = self.dupl.ReleaseFrame();
        }
        result
    }

    fn read_shape(&self, size: u32) -> Option<zenview_proto::control::CursorShape> {
        let mut buf = vec![0u8; size as usize];
        let mut needed = 0u32;
        let mut si = DXGI_OUTDUPL_POINTER_SHAPE_INFO::default();
        unsafe { self.dupl.GetFramePointerShape(size, buf.as_mut_ptr() as *mut _, &mut needed, &mut si) }.ok()?;
        use zenview_proto::cursor::*;
        let (w, h) = (si.Width, si.Height);
        let bgra = match DXGI_OUTDUPL_POINTER_SHAPE_TYPE(si.Type as i32) {
            DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME => {
                // Höhe in si.Height ist die doppelte (AND+XOR).
                let real_h = h / 2;
                return Some(zenview_proto::control::CursorShape {
                    width: w,
                    height: real_h,
                    hot_x: si.HotSpot.x.max(0) as u32,
                    hot_y: si.HotSpot.y.max(0) as u32,
                    bgra: mono_to_bgra(w, real_h, si.Pitch, &buf),
                });
            }
            DXGI_OUTDUPL_POINTER_SHAPE_TYPE_COLOR => color_to_bgra(w, h, si.Pitch, &buf),
            DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MASKED_COLOR => masked_to_bgra(w, h, si.Pitch, &buf),
            _ => return None,
        };
        if w == 0 || h == 0 || w > 256 || h > 256 {
            return None;
        }
        Some(zenview_proto::control::CursorShape { width: w, height: h, hot_x: si.HotSpot.x.max(0) as u32, hot_y: si.HotSpot.y.max(0) as u32, bgra })
    }
}

// ---------------------------------------------------------------------------

pub fn create_texture(dev: &ID3D11Device, w: u32, h: u32, format: DXGI_FORMAT, bind: D3D11_BIND_FLAG) -> Result<ID3D11Texture2D> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: w,
        Height: h,
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: bind.0 as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let mut tex = None;
    unsafe { dev.CreateTexture2D(&desc, None, Some(&mut tex)) }.context("CreateTexture2D")?;
    tex.ok_or_else(|| anyhow!("Textur nicht erzeugt"))
}

/// BGRA (sRGB-Vollbereich, BT.709) → NV12 (BT.709, Studio-Range) auf der GPU.
pub struct ToNv12 {
    vctx: ID3D11VideoContext,
    proc: ID3D11VideoProcessor,
    in_view: ID3D11VideoProcessorInputView,
    out_view: ID3D11VideoProcessorOutputView,
    pub nv12: ID3D11Texture2D,
}

impl ToNv12 {
    pub fn new(dev: &ID3D11Device, ctx: &ID3D11DeviceContext, src: &ID3D11Texture2D, in_w: u32, in_h: u32, w: u32, h: u32) -> Result<ToNv12> {
        let vdev: ID3D11VideoDevice = dev.cast()?;
        let vctx: ID3D11VideoContext = ctx.cast()?;
        let cd = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: DXGI_RATIONAL { Numerator: 60, Denominator: 1 },
            InputWidth: in_w,
            InputHeight: in_h,
            OutputFrameRate: DXGI_RATIONAL { Numerator: 60, Denominator: 1 },
            OutputWidth: w,
            OutputHeight: h,
            Usage: D3D11_VIDEO_USAGE_OPTIMAL_SPEED,
        };
        let en = unsafe { vdev.CreateVideoProcessorEnumerator(&cd) }?;
        let proc = unsafe { vdev.CreateVideoProcessor(&en, 0) }?;
        let nv12 = create_texture(dev, w, h, DXGI_FORMAT_NV12, D3D11_BIND_RENDER_TARGET)?;

        let iv = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
            FourCC: 0,
            ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_VPIV { MipSlice: 0, ArraySlice: 0 } },
        };
        let mut in_view = None;
        unsafe { vdev.CreateVideoProcessorInputView(src, &en, &iv, Some(&mut in_view)) }?;
        let ov = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
            ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 } },
        };
        let mut out_view = None;
        unsafe { vdev.CreateVideoProcessorOutputView(&nv12, &en, &ov, Some(&mut out_view)) }?;

        if let Ok(vctx1) = vctx.cast::<ID3D11VideoContext1>() {
            unsafe {
                vctx1.VideoProcessorSetStreamColorSpace1(&proc, 0, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709);
                vctx1.VideoProcessorSetOutputColorSpace1(&proc, DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709);
            }
        }
        Ok(ToNv12 {
            vctx,
            proc,
            in_view: in_view.ok_or_else(|| anyhow!("Input-View"))?,
            out_view: out_view.ok_or_else(|| anyhow!("Output-View"))?,
            nv12,
        })
    }

    pub fn convert(&self) -> Result<()> {
        let mut stream = D3D11_VIDEO_PROCESSOR_STREAM {
            Enable: true.into(),
            pInputSurface: ManuallyDrop::new(Some(self.in_view.clone())),
            ..Default::default()
        };
        let r = unsafe { self.vctx.VideoProcessorBlt(&self.proc, &self.out_view, 0, std::slice::from_ref(&stream)) };
        unsafe { ManuallyDrop::drop(&mut stream.pInputSurface) };
        r.context("VideoProcessorBlt")
    }
}
