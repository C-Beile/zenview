//! Darstellung: D3D11-Swapchain (Flip-Modell, optional Tearing) und GPU-Farbkonvertierung
//! NV12 → BGRA über den D3D11-Video-Prozessor, mit Letterboxing.

use crate::decode::Decoded;
use anyhow::{anyhow, Context, Result};
use windows::core::Interface;
use windows::Win32::Foundation::{HMODULE, HWND, RECT};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;

pub struct Renderer {
    pub dev: ID3D11Device,
    ctx: ID3D11DeviceContext,
    swap: IDXGISwapChain1,
    vdev: ID3D11VideoDevice,
    vctx: ID3D11VideoContext,
    enumr: ID3D11VideoProcessorEnumerator,
    proc: ID3D11VideoProcessor,
    nv12: ID3D11Texture2D,
    src_size: (u32, u32),
    win_size: (u32, u32),
    tearing: bool,
    vsync: bool,
}

pub fn create_device() -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let mut dev = None;
    let mut ctx = None;
    unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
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
    // Media Foundation greift aus eigenen Threads auf das Gerät zu.
    let mt: ID3D11Multithread = ctx.cast()?;
    unsafe {
        let _ = mt.SetMultithreadProtected(true);
    }
    Ok((dev, ctx))
}

impl Renderer {
    pub fn new(dev: ID3D11Device, ctx: ID3D11DeviceContext, hwnd: HWND, src: (u32, u32), win: (u32, u32), vsync: bool) -> Result<Renderer> {
        unsafe {
            let dxgi_dev: IDXGIDevice1 = dev.cast()?;
            let _ = dxgi_dev.SetMaximumFrameLatency(1);
            let adapter = dxgi_dev.GetAdapter()?;
            let factory: IDXGIFactory2 = adapter.GetParent()?;

            let mut allow = windows::core::BOOL(0);
            if let Ok(f5) = factory.cast::<IDXGIFactory5>() {
                let _ = f5.CheckFeatureSupport(DXGI_FEATURE_PRESENT_ALLOW_TEARING, &mut allow as *mut _ as *mut _, 4);
            }
            let tearing = allow.as_bool() && !vsync;

            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: win.0.max(1),
                Height: win.1.max(1),
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                Stereo: false.into(),
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                Flags: if tearing { DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING.0 as u32 } else { 0 },
            };
            let swap = factory.CreateSwapChainForHwnd(&dev, hwnd, &desc, None, None).context("CreateSwapChainForHwnd")?;
            let _ = factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER);

            let vdev: ID3D11VideoDevice = dev.cast()?;
            let vctx: ID3D11VideoContext = ctx.cast()?;
            let (enumr, proc) = Self::make_processor(&vdev, src)?;
            let nv12 = Self::make_nv12(&dev, src)?;
            Ok(Renderer { dev, ctx, swap, vdev, vctx, enumr, proc, nv12, src_size: src, win_size: win, tearing, vsync })
        }
    }

    unsafe fn make_processor(vdev: &ID3D11VideoDevice, size: (u32, u32)) -> Result<(ID3D11VideoProcessorEnumerator, ID3D11VideoProcessor)> {
        let cd = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: DXGI_RATIONAL { Numerator: 60, Denominator: 1 },
            InputWidth: size.0,
            InputHeight: size.1,
            OutputFrameRate: DXGI_RATIONAL { Numerator: 60, Denominator: 1 },
            OutputWidth: size.0,
            OutputHeight: size.1,
            Usage: D3D11_VIDEO_USAGE_OPTIMAL_SPEED,
        };
        let en = vdev.CreateVideoProcessorEnumerator(&cd)?;
        let p = vdev.CreateVideoProcessor(&en, 0)?;
        Ok((en, p))
    }

    unsafe fn make_nv12(dev: &ID3D11Device, size: (u32, u32)) -> Result<ID3D11Texture2D> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: size.0,
            Height: size.1,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_NV12,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let mut t = None;
        dev.CreateTexture2D(&desc, None, Some(&mut t))?;
        t.ok_or_else(|| anyhow!("NV12-Textur"))
    }

    pub fn resize(&mut self, w: u32, h: u32) -> Result<()> {
        if w == 0 || h == 0 || (w, h) == self.win_size {
            return Ok(());
        }
        unsafe {
            self.ctx.ClearState();
            let flags = if self.tearing { DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING.0 as u32 } else { 0 };
            self.swap.ResizeBuffers(0, w, h, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(flags as i32)).context("ResizeBuffers")?;
        }
        self.win_size = (w, h);
        Ok(())
    }

    /// Zielrechteck des Videos im Fenster (Seitenverhältnis erhalten) in Fensterpixeln.
    pub fn video_rect(&self) -> RECT {
        letterbox(self.src_size, self.win_size)
    }

    pub fn present(&mut self, frame: &Decoded) -> Result<()> {
        unsafe {
            // Quellgröße geändert (neuer Stream)? Prozessor neu aufbauen.
            let src = (frame.width, frame.height);
            if src != self.src_size {
                let (e, p) = Self::make_processor(&self.vdev, src)?;
                self.enumr = e;
                self.proc = p;
                self.nv12 = Self::make_nv12(&self.dev, src)?;
                self.src_size = src;
            }
            // Decoder-Textur (Array-Slice) in eigene NV12-Textur kopieren.
            self.ctx.CopySubresourceRegion(&self.nv12, 0, 0, 0, 0, &frame.texture, frame.subresource, None);

            let iv = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
                FourCC: 0,
                ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_VPIV { MipSlice: 0, ArraySlice: 0 } },
            };
            let mut in_view = None;
            self.vdev.CreateVideoProcessorInputView(&self.nv12, &self.enumr, &iv, Some(&mut in_view))?;
            let in_view = in_view.ok_or_else(|| anyhow!("Input-View"))?;

            let back: ID3D11Texture2D = self.swap.GetBuffer(0)?;
            let ov = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 } },
            };
            let mut out_view = None;
            self.vdev.CreateVideoProcessorOutputView(&back, &self.enumr, &ov, Some(&mut out_view))?;
            let out_view = out_view.ok_or_else(|| anyhow!("Output-View"))?;

            // Hintergrund (Letterbox-Balken) schwarz.
            let mut rtv = None;
            self.dev.CreateRenderTargetView(&back, None, Some(&mut rtv))?;
            if let Some(rtv) = rtv {
                self.ctx.ClearRenderTargetView(&rtv, &[0.0, 0.0, 0.0, 1.0]);
            }

            let dest = self.video_rect();
            let srcr = RECT { left: 0, top: 0, right: src.0 as i32, bottom: src.1 as i32 };
            let full = RECT { left: 0, top: 0, right: self.win_size.0 as i32, bottom: self.win_size.1 as i32 };
            self.vctx.VideoProcessorSetStreamSourceRect(&self.proc, 0, true, Some(&srcr));
            self.vctx.VideoProcessorSetStreamDestRect(&self.proc, 0, true, Some(&dest));
            self.vctx.VideoProcessorSetOutputTargetRect(&self.proc, true, Some(&full));
            if let Ok(v1) = self.vctx.cast::<ID3D11VideoContext1>() {
                v1.VideoProcessorSetStreamColorSpace1(&self.proc, 0, DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709);
                v1.VideoProcessorSetOutputColorSpace1(&self.proc, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709);
            }

            let mut stream = D3D11_VIDEO_PROCESSOR_STREAM {
                Enable: true.into(),
                pInputSurface: std::mem::ManuallyDrop::new(Some(in_view)),
                ..Default::default()
            };
            let r = self.vctx.VideoProcessorBlt(&self.proc, &out_view, 0, std::slice::from_ref(&stream));
            std::mem::ManuallyDrop::drop(&mut stream.pInputSurface);
            r.context("VideoProcessorBlt")?;

            let (sync, flags) = if self.vsync { (1, DXGI_PRESENT(0)) } else if self.tearing { (0, DXGI_PRESENT_ALLOW_TEARING) } else { (0, DXGI_PRESENT(0)) };
            let hr = self.swap.Present(sync, flags);
            if hr.is_err() && hr.0 != 0x087A0001 {
                return Err(anyhow!("Present fehlgeschlagen: {hr:?}"));
            }
        }
        Ok(())
    }
}

pub fn letterbox(src: (u32, u32), win: (u32, u32)) -> RECT {
    let (sw, sh) = (src.0.max(1) as f64, src.1.max(1) as f64);
    let (ww, wh) = (win.0.max(1) as f64, win.1.max(1) as f64);
    let scale = (ww / sw).min(wh / sh);
    let (dw, dh) = ((sw * scale).round() as i32, (sh * scale).round() as i32);
    let left = (win.0 as i32 - dw) / 2;
    let top = (win.1 as i32 - dh) / 2;
    RECT { left, top, right: left + dw, bottom: top + dh }
}
