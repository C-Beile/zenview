//! Darstellung: D3D11-Swapchain (Flip-Modell, optional Tearing) und GPU-Farbkonvertierung
//! NV12 → BGRA über den D3D11-Video-Prozessor, mit Letterboxing.

use crate::decode::Decoded;
use anyhow::{anyhow, Context, Result};
use windows::core::Interface;
use windows::Win32::Foundation::{HMODULE, HWND, RECT};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;

pub struct Renderer {
    pub dev: ID3D11Device,
    ctx: ID3D11DeviceContext,
    swap: IDXGISwapChain1,
    /// GPU-Farbkonvertierung; None, wenn dieses Gerät keinen Video-Prozessor hat (dann nur CPU-Weg).
    vp: Option<VideoProc>,
    src_size: (u32, u32),
    win_size: (u32, u32),
    tearing: bool,
    vsync: bool,
    mode: Mode,
    fails: u32,
    err_logs: u32,
    announced: Option<Mode>,
    /// Größe der Textur, für die Prozessor und Zwischentextur gebaut wurden.
    staging: Option<(ID3D11Texture2D, (u32, u32))>,
    cpu_buf: Vec<u8>,
}

struct VideoProc {
    vdev: ID3D11VideoDevice,
    vctx: ID3D11VideoContext,
    enumr: ID3D11VideoProcessorEnumerator,
    proc: ID3D11VideoProcessor,
    nv12: ID3D11Texture2D,
    /// Größe der Textur, für die Prozessor und Zwischentextur gebaut wurden.
    size: (u32, u32),
}

impl VideoProc {
    fn new(dev: &ID3D11Device, ctx: &ID3D11DeviceContext, size: (u32, u32)) -> Result<VideoProc> {
        unsafe {
            let vdev: ID3D11VideoDevice = dev.cast().context("Grafikgerät hat keinen Video-Prozessor (ID3D11VideoDevice)")?;
            let vctx: ID3D11VideoContext = ctx.cast().context("Grafikkontext hat keinen Video-Prozessor (ID3D11VideoContext)")?;
            let (enumr, proc) = Renderer::make_processor(&vdev, size)?;
            let nv12 = Renderer::make_nv12(dev, size)?;
            Ok(VideoProc { vdev, vctx, enumr, proc, nv12, size })
        }
    }
}

/// Anzeigewege, von schnell nach sicher. Bei Fehlern wird automatisch zum nächsten gewechselt.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    /// Decoder-Textur direkt in den Video-Prozessor (kein Kopieren).
    GpuDirect,
    /// Erst in eine eigene NV12-Textur kopieren, dann Video-Prozessor.
    GpuCopy,
    /// Auslesen, in Rust nach BGRA wandeln und direkt in den Swapchain schreiben.
    Cpu,
}

impl Mode {
    fn name(self) -> &'static str {
        match self {
            Mode::GpuDirect => "GPU direkt",
            Mode::GpuCopy => "GPU mit Kopie",
            Mode::Cpu => "CPU-Rückfall",
        }
    }
}

pub fn create_device() -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let (dev, ctx) = match create_device_with(D3D_DRIVER_TYPE_HARDWARE) {
        Ok(x) => x,
        Err(e) => {
            log::warn!("Anzeige: keine Hardware-D3D11-Grafik ({e:#}), nutze Software-Renderer (WARP, langsamer)");
            create_device_with(D3D_DRIVER_TYPE_WARP).context("weder Hardware- noch Software-Grafik verfügbar")?
        }
    };
    // Media Foundation greift aus eigenen Threads auf das Gerät zu.
    let mt: ID3D11Multithread = ctx.cast()?;
    unsafe {
        let _ = mt.SetMultithreadProtected(true);
    }
    Ok((dev, ctx))
}

fn create_device_with(driver: windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE) -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let mut dev = None;
    let mut ctx = None;
    unsafe {
        D3D11CreateDevice(
            None,
            driver,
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
    Ok((dev.ok_or_else(|| anyhow!("kein D3D11-Gerät"))?, ctx.ok_or_else(|| anyhow!("kein D3D11-Kontext"))?))
}

impl Renderer {
    /// Nur für Tests: Anzeigeweg erzwingen ("gpu", "copy", "cpu").
    #[cfg(test)]
    fn force_mode(&mut self, m: &str) {
        self.mode = match m {
            "cpu" => Mode::Cpu,
            "copy" => Mode::GpuCopy,
            _ => Mode::GpuDirect,
        };
        self.fails = 0;
        self.announced = None;
    }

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

            let vp = match VideoProc::new(&dev, &ctx, src) {
                Ok(vp) => {
                    // Diagnose: was kann der Video-Prozessor dieser GPU?
                    let fmt = |f: DXGI_FORMAT| vp.enumr.CheckVideoProcessorFormat(f).unwrap_or(0);
                    log::info!(
                        "Anzeige: Video-Prozessor NV12-Eingang={} BGRA-Ausgang={} (Bit0=Eingang, Bit1=Ausgang)",
                        fmt(DXGI_FORMAT_NV12),
                        fmt(DXGI_FORMAT_B8G8R8A8_UNORM)
                    );
                    Some(vp)
                }
                Err(e) => {
                    log::warn!("Anzeige: GPU-Konvertierung nicht verfügbar ({e:#}) – nutze den CPU-Weg");
                    None
                }
            };
            let mode = match std::env::var("ZENVIEW_RENDER").as_deref() {
                _ if vp.is_none() => Mode::Cpu,
                Ok("cpu") => Mode::Cpu,
                Ok("copy") => Mode::GpuCopy,
                _ => Mode::GpuDirect,
            };
            Ok(Renderer { dev, ctx, swap, vp, src_size: src, win_size: win, tearing, vsync, mode, fails: 0, err_logs: 0, announced: None, staging: None, cpu_buf: Vec::new() })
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

    /// Zeigt ein Bild. Schlägt ein Anzeigeweg zweimal hintereinander fehl, wird automatisch auf den
    /// nächsten (sichereren) gewechselt und das Bild sofort damit erneut versucht.
    pub fn present(&mut self, frame: &Decoded) -> Result<()> {
        let mut last: Option<anyhow::Error> = None;
        if self.announced.is_none() && self.err_logs == 0 {
            let mut d = D3D11_TEXTURE2D_DESC::default();
            unsafe { frame.texture.GetDesc(&mut d) };
            log::info!(
                "Anzeige: erste Decoder-Textur {}x{} Format={} Array={} Bind=0x{:x} Misc=0x{:x} Slice={} (Stream {}x{}), Fenster {}x{}",
                d.Width, d.Height, d.Format.0, d.ArraySize, d.BindFlags, d.MiscFlags, frame.subresource, frame.width, frame.height, self.win_size.0, self.win_size.1
            );
        }
        for _ in 0..4 {
            let r = match self.mode {
                Mode::GpuDirect => self.present_gpu(frame, true),
                Mode::GpuCopy => self.present_gpu(frame, false),
                Mode::Cpu => self.present_cpu(frame),
            };
            match r {
                Ok(()) => {
                    self.fails = 0;
                    if self.announced != Some(self.mode) {
                        self.announced = Some(self.mode);
                        log::info!("Anzeige: Modus „{}“ funktioniert", self.mode.name());
                    }
                    return Ok(());
                }
                Err(e) => {
                    self.fails += 1;
                    self.err_logs += 1;
                    if self.err_logs <= 5 || self.err_logs % 300 == 0 {
                        log::warn!("Anzeige ({}): {e:#}", self.mode.name());
                    }
                    last = Some(e);
                    let next = match self.mode {
                        Mode::GpuDirect if self.vp.is_none() => Some(Mode::Cpu),
                        Mode::GpuDirect => Some(Mode::GpuCopy),
                        Mode::GpuCopy => Some(Mode::Cpu),
                        Mode::Cpu => None,
                    };
                    match next {
                        Some(n) if self.fails >= 2 => {
                            log::warn!("Anzeige: wechsle von „{}“ auf „{}“", self.mode.name(), n.name());
                            self.mode = n;
                            self.fails = 0;
                        }
                        _ => break,
                    }
                }
            }
        }
        Err(last.unwrap_or_else(|| anyhow!("unbekannter Anzeigefehler")))
    }

    fn present_swap(&mut self) -> Result<()> {
        let (sync, flags) = if self.vsync { (1, DXGI_PRESENT(0)) } else if self.tearing { (0, DXGI_PRESENT_ALLOW_TEARING) } else { (0, DXGI_PRESENT(0)) };
        let hr = unsafe { self.swap.Present(sync, flags) };
        if hr.is_err() && hr.0 != 0x087A0001u32 as i32 {
            return Err(anyhow!("Present fehlgeschlagen: {hr:?}"));
        }
        Ok(())
    }

    fn present_gpu(&mut self, frame: &Decoded, direct: bool) -> Result<()> {
        let mut vp = self.vp.take().ok_or_else(|| anyhow!("Video-Prozessor nicht verfügbar"))?;
        let r = self.gpu_blt(&mut vp, frame, direct);
        self.vp = Some(vp);
        r?;
        self.present_swap()
    }

    fn gpu_blt(&mut self, vp: &mut VideoProc, frame: &Decoded, direct: bool) -> Result<()> {
        unsafe {
            let mut sdesc = D3D11_TEXTURE2D_DESC::default();
            frame.texture.GetDesc(&mut sdesc);
            // Prozessor und Zwischentextur passend zur tatsächlichen Texturgröße (kann z. B. 1088 statt 1080 hoch sein).
            let tex_size = (sdesc.Width, sdesc.Height);
            if tex_size != vp.size {
                *vp = VideoProc::new(&self.dev, &self.ctx, tex_size).context("Video-Prozessor neu erstellen")?;
            }
            let src = (frame.width.min(tex_size.0), frame.height.min(tex_size.1));
            self.src_size = src;

            let (input_tex, slice): (&ID3D11Texture2D, u32) = if direct {
                (&frame.texture, frame.subresource)
            } else {
                self.ctx.CopySubresourceRegion(&vp.nv12, 0, 0, 0, 0, &frame.texture, frame.subresource, None);
                (&vp.nv12, 0)
            };

            let iv = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
                FourCC: 0,
                ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_VPIV { MipSlice: 0, ArraySlice: slice } },
            };
            let mut in_view = None;
            vp.vdev
                .CreateVideoProcessorInputView(input_tex, &vp.enumr, &iv, Some(&mut in_view))
                .with_context(|| format!("Eingabe-Ansicht (Textur {}x{}, Bind=0x{:x}, Array={}, Slice={})", sdesc.Width, sdesc.Height, sdesc.BindFlags, sdesc.ArraySize, slice))?;
            let in_view = in_view.ok_or_else(|| anyhow!("Eingabe-Ansicht fehlt"))?;

            let back: ID3D11Texture2D = self.swap.GetBuffer(0).context("Swapchain-Buffer holen")?;
            let ov = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 } },
            };
            let mut out_view = None;
            vp.vdev.CreateVideoProcessorOutputView(&back, &vp.enumr, &ov, Some(&mut out_view)).context("Ausgabe-Ansicht (Swapchain)")?;
            let out_view = out_view.ok_or_else(|| anyhow!("Ausgabe-Ansicht fehlt"))?;

            // Hintergrund (Letterbox-Balken) schwarz.
            let mut rtv = None;
            self.dev.CreateRenderTargetView(&back, None, Some(&mut rtv)).context("Render-Target-Ansicht")?;
            if let Some(rtv) = rtv {
                self.ctx.ClearRenderTargetView(&rtv, &[0.0, 0.0, 0.0, 1.0]);
            }

            let dest = self.video_rect();
            let srcr = RECT { left: 0, top: 0, right: src.0 as i32, bottom: src.1 as i32 };
            let full = RECT { left: 0, top: 0, right: self.win_size.0 as i32, bottom: self.win_size.1 as i32 };
            vp.vctx.VideoProcessorSetStreamSourceRect(&vp.proc, 0, true, Some(&srcr));
            vp.vctx.VideoProcessorSetStreamDestRect(&vp.proc, 0, true, Some(&dest));
            vp.vctx.VideoProcessorSetOutputTargetRect(&vp.proc, true, Some(&full));
            if let Ok(v1) = vp.vctx.cast::<ID3D11VideoContext1>() {
                v1.VideoProcessorSetStreamColorSpace1(&vp.proc, 0, DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709);
                v1.VideoProcessorSetOutputColorSpace1(&vp.proc, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709);
            }

            let mut stream = D3D11_VIDEO_PROCESSOR_STREAM {
                Enable: true.into(),
                pInputSurface: std::mem::ManuallyDrop::new(Some(in_view)),
                ..Default::default()
            };
            let r = vp.vctx.VideoProcessorBlt(&vp.proc, &out_view, 0, std::slice::from_ref(&stream));
            std::mem::ManuallyDrop::drop(&mut stream.pInputSurface);
            r.context("VideoProcessorBlt")?;
        }
        Ok(())
    }

    /// Sicherer Rückfall: Bild auslesen, in Rust nach BGRA wandeln, skaliert direkt in den Swapchain-Buffer schreiben.
    fn present_cpu(&mut self, frame: &Decoded) -> Result<()> {
        unsafe {
            let mut sdesc = D3D11_TEXTURE2D_DESC::default();
            frame.texture.GetDesc(&mut sdesc);
            let size = (sdesc.Width, sdesc.Height);
            if self.staging.as_ref().map(|s| s.1) != Some(size) {
                let desc = D3D11_TEXTURE2D_DESC {
                    Width: size.0,
                    Height: size.1,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_NV12,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Usage: D3D11_USAGE_STAGING,
                    BindFlags: 0,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                    MiscFlags: 0,
                };
                let mut t = None;
                self.dev.CreateTexture2D(&desc, None, Some(&mut t)).context("Staging-Textur")?;
                self.staging = Some((t.ok_or_else(|| anyhow!("Staging-Textur fehlt"))?, size));
            }
            let staging = self.staging.as_ref().unwrap().0.clone();
            self.ctx.CopySubresourceRegion(&staging, 0, 0, 0, 0, &frame.texture, frame.subresource, None);

            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            self.ctx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped)).context("Staging-Textur auslesen")?;
            let pitch = mapped.RowPitch as usize;
            let total = pitch * size.1 as usize * 3 / 2;
            let data = std::slice::from_raw_parts(mapped.pData as *const u8, total);
            let (ww, wh) = (self.win_size.0.max(1) as usize, self.win_size.1.max(1) as usize);
            if self.cpu_buf.len() != ww * wh * 4 {
                self.cpu_buf = vec![0u8; ww * wh * 4];
            }
            let src = crate::convert::Nv12 {
                data,
                y_off: 0,
                uv_off: pitch * size.1 as usize,
                pitch,
                width: frame.width.min(size.0) as usize,
                height: frame.height.min(size.1) as usize,
            };
            self.src_size = (src.width as u32, src.height as u32);
            let r = self.video_rect();
            crate::convert::nv12_to_bgra_fit(&src, &mut self.cpu_buf, ww, wh, (r.left, r.top, r.right, r.bottom));
            self.ctx.Unmap(&staging, 0);

            let back: ID3D11Texture2D = self.swap.GetBuffer(0).context("Swapchain-Buffer holen")?;
            let mut bd = D3D11_TEXTURE2D_DESC::default();
            back.GetDesc(&mut bd);
            if (bd.Width as usize, bd.Height as usize) != (ww, wh) {
                return Err(anyhow!("Fenstergröße {ww}x{wh} passt nicht zum Swapchain {}x{}", bd.Width, bd.Height));
            }
            self.ctx.UpdateSubresource(&back, 0, None, self.cpu_buf.as_ptr() as *const _, (ww * 4) as u32, 0);
        }
        self.present_swap()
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

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::w;
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, WINDOW_EX_STYLE, WS_OVERLAPPED};

    fn nv12_texture(dev: &ID3D11Device, w: u32, h: u32, y: u8, u: u8, v: u8) -> ID3D11Texture2D {
        let mut data = vec![y; (w * h) as usize];
        for _ in 0..(w * h / 4) {
            data.push(u);
            data.push(v);
        }
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_NV12,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let init = D3D11_SUBRESOURCE_DATA { pSysMem: data.as_ptr() as *const _, SysMemPitch: w, SysMemSlicePitch: 0 };
        let mut t = None;
        unsafe { dev.CreateTexture2D(&desc, Some(&init), Some(&mut t)) }.expect("NV12-Textur");
        t.unwrap()
    }

    /// Führt jeden Anzeigeweg einmal aus und gibt das Ergebnis aus. Der CPU-Rückfall muss immer funktionieren;
    /// die GPU-Wege dürfen auf dem Software-Renderer der CI scheitern (das ist dann nur eine Information).
    #[test]
    fn anzeigewege() {
        let hwnd = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!("zenview-test"), WS_OVERLAPPED, 0, 0, 640, 360, None, None, None, None) }.expect("Fenster");
        let (dev, ctx) = match create_device() {
            Ok(x) => x,
            Err(e) => {
                eprintln!("ÜBERSPRUNGEN: keine D3D11-Grafik: {e:#}");
                return;
            }
        };
        let (w, h) = (320u32, 180u32);
        let mut r = match Renderer::new(dev.clone(), ctx, hwnd, (w, h), (640, 360), false) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("ÜBERSPRUNGEN: Renderer: {e:#}");
                return;
            }
        };
        let frame = Decoded { texture: nv12_texture(&dev, w, h, 120, 100, 160), subresource: 0, width: w, height: h };
        let mut results = Vec::new();
        for m in ["gpu", "copy", "cpu"] {
            r.force_mode(m);
            // Direkt den Weg testen, ohne automatischen Wechsel.
            let res = match m {
                "gpu" => r.present_gpu(&frame, true),
                "copy" => r.present_gpu(&frame, false),
                _ => r.present_cpu(&frame),
            };
            eprintln!("Anzeigeweg {m}: {}", match &res { Ok(()) => "OK".to_string(), Err(e) => format!("FEHLER {e:#}") });
            results.push((m, res.is_ok()));
        }
        assert!(results.iter().find(|(m, _)| *m == "cpu").unwrap().1, "der CPU-Rückfall muss funktionieren: {results:?}");
        // Gesamtweg mit automatischem Wechsel muss am Ende ein Bild liefern.
        r.force_mode("gpu");
        let mut ok = false;
        for _ in 0..6 {
            if r.present(&frame).is_ok() {
                ok = true;
                break;
            }
        }
        assert!(ok, "present() mit Rückfallkette muss irgendwann gelingen");
        eprintln!("Endgültiger Modus: {}", r.mode.name());
    }
}
