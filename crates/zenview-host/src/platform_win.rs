//! Windows: DXGI-Desktop-Duplication → D3D11-Videoprozessor → NVENC; Eingaben über SendInput.

pub use crate::banner::Banner;
pub use crate::gfx::cursor_pos;
use crate::gfx::{self, Acquired, Capture, ToNv12};
use crate::nvenc::Encoder;
use crate::{CursorUpdate, Encoded, VideoParams};
use anyhow::{anyhow, Context, Result};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use zenview_proto::control::{InputEvent, MonitorInfo};

pub fn monitors() -> Result<Vec<MonitorInfo>> {
    Ok(gfx::enumerate_monitors()?.iter().map(|m| MonitorInfo { index: m.index, name: m.name.clone(), width: m.width(), height: m.height(), refresh_hz: m.refresh_hz, x: m.rect.left, y: m.rect.top, virt: m.virt }).collect())
}

/// Größe des aufgenommenen Bildes in Pixeln.
pub fn capture_size(m: &MonitorInfo) -> (u32, u32) {
    (m.width, m.height)
}

pub struct VideoSource {
    mon: gfx::Monitor,
    dev: ID3D11Device,
    ctx: ID3D11DeviceContext,
    bgra: ID3D11Texture2D,
    conv: ToNv12,
    encoder: Encoder,
    capture: Option<Capture>,
    interval: Duration,
    next_slot: Instant,
    dirty: bool,
    have_any: bool,
    captured_at: Instant,
}
// Wird von genau einem Thread benutzt, darf aber dorthin verschoben werden.
unsafe impl Send for VideoSource {}

impl VideoSource {
    pub fn open(m: &MonitorInfo, p: VideoParams) -> Result<VideoSource> {
        let mon = gfx::enumerate_monitors()?.into_iter().find(|x| x.index == m.index).ok_or_else(|| anyhow!("Monitor {} existiert nicht mehr", m.index))?;
        log::info!("Schritt: D3D11-Gerät auf dem Adapter des Monitors");
        let (dev, ctx) = gfx::create_device(&mon.adapter).context("Grafikgerät (Direct3D 11) konnte nicht erstellt werden")?;
        log::info!("Schritt: Capture-Textur");
        let bgra = gfx::create_texture(&dev, mon.width(), mon.height(), DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_BIND_SHADER_RESOURCE | D3D11_BIND_RENDER_TARGET).context("Capture-Textur konnte nicht erstellt werden")?;
        log::info!("Schritt: NV12-Konverter (VideoProcessor)");
        let conv = ToNv12::new(&dev, &ctx, &bgra, mon.width(), mon.height(), p.width, p.height).context("Farbkonverter (D3D11 VideoProcessor) konnte nicht erstellt werden")?;
        log::info!("Schritt: NVENC-Encoder");
        let encoder = Encoder::new(&dev, &conv.nv12, p.width, p.height, p.fps, p.bitrate_kbps)
            .context("NVENC-Encoder konnte nicht gestartet werden (NVIDIA-Grafikkarte und Treiber mind. 531.61 nötig; der Monitor muss an der NVIDIA-GPU hängen)")?;
        let now = Instant::now();
        Ok(VideoSource { mon, dev, ctx, bgra, conv, encoder, capture: None, interval: Duration::from_micros(1_000_000 / p.fps as u64), next_slot: now, dirty: false, have_any: false, captured_at: now })
    }

    /// Wartet kurz auf ein neues Bild. `can_send` = es gibt einen Empfänger; `force` = Keyframe nötig.
    pub fn poll(&mut self, can_send: bool, force: bool, cu: &mut CursorUpdate) -> Result<Option<Encoded>> {
        // Duplication (neu) aufbauen, falls nötig.
        if self.capture.is_none() {
            match Capture::new(&self.mon, &self.dev) {
                Ok(c) => self.capture = Some(c),
                Err(e) => {
                    log::debug!("Capture noch nicht möglich: {e:#}");
                    std::thread::sleep(Duration::from_millis(250));
                    return Ok(None);
                }
            }
        }
        // Liegt schon ein Bild bereit, nur bis zum nächsten Sendezeitpunkt warten (sonst bis zu 4 ms Zusatzlatenz).
        let wait = if self.dirty && can_send { self.next_slot.saturating_duration_since(Instant::now()).as_millis().min(4) as u32 } else { 4 };
        match self.capture.as_mut().unwrap().acquire(wait, &self.bgra, &self.ctx, cu) {
            Acquired::Frame => {
                self.dirty = true;
                self.have_any = true;
                self.captured_at = Instant::now();
            }
            Acquired::Lost => {
                self.capture = None;
                return Ok(None);
            }
            Acquired::CursorOnly | Acquired::Timeout => {}
        }
        let now = Instant::now();
        if !can_send || !((self.dirty || force) && self.have_any && now >= self.next_slot) {
            return Ok(None);
        }
        if !self.dirty {
            self.captured_at = now; // statisches Bild neu senden
        }
        let t0 = Instant::now();
        self.conv.convert()?;
        let enc = self.encoder.encode(force)?;
        self.dirty = false;
        self.next_slot = (self.next_slot + self.interval).max(now);
        Ok(Some(Encoded { data: enc.data, keyframe: enc.keyframe, captured_at: self.captured_at, encode_us: t0.elapsed().as_micros() as u32 }))
    }
}

pub struct Injector(crate::input::Injector);

impl Injector {
    pub fn new(m: &MonitorInfo, allow_input: bool, allow_gamepad: bool) -> Injector {
        let r = RECT { left: m.x, top: m.y, right: m.x + m.width as i32, bottom: m.y + m.height as i32 };
        Injector(crate::input::Injector::new(r, allow_input, allow_gamepad))
    }
    pub fn apply(&mut self, ev: &InputEvent) {
        self.0.apply(ev)
    }
    pub fn set_blocked(&mut self, b: bool) {
        self.0.set_blocked(b)
    }
    pub fn release_all(&mut self) {
        self.0.release_all()
    }
}

/// Hält Bildschirm und Computer wach, solange der Wert lebt (gilt für den Thread, der ihn anlegt und fallen lässt).
pub struct Awake;

impl Awake {
    pub fn new(display: bool) -> Awake {
        use windows::Win32::System::Power::*;
        let f = ES_CONTINUOUS | ES_SYSTEM_REQUIRED | if display { ES_DISPLAY_REQUIRED } else { EXECUTION_STATE(0) };
        unsafe { SetThreadExecutionState(f) };
        Awake
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        use windows::Win32::System::Power::*;
        unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
    }
}

/// Hinweis für den Gast, falls Steuern hier (noch) nicht geht.
pub fn control_note() -> Option<String> {
    None
}
