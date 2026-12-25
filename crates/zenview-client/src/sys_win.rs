//! Windows-Teil des Stream-Fensters: Decoder (Media Foundation) und Anzeige (D3D11), Tasten, Bildschirmdaten.

use crate::decode::{self, Decoder};
use crate::render::{self, Renderer};
use anyhow::{anyhow, Result};
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::HWND;
use winit::event_loop::EventLoopBuilder;
use winit::keyboard::PhysicalKey;
use winit::platform::scancode::PhysicalKeyExtScancode;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

/// Name der Windows-Taste in Hinweistexten.
pub const META_KEY: &str = "Windows-Taste";

pub fn init_process() {
    // Damit Fenstermaße und Mausposition stimmen, vor allem anderen DPI-bewusst werden.
    use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

pub fn configure_event_loop<T>(_b: &mut EventLoopBuilder<T>) {}

/// (Skalierung, Größe des Hauptbildschirms in Pixeln)
pub fn screen_info() -> (f32, (i32, i32)) {
    use windows::Win32::UI::HiDpi::GetDpiForSystem;
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
    unsafe {
        let dpi = GetDpiForSystem();
        let scale = if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 };
        (scale, (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)))
    }
}

pub fn window_id(w: &Window) -> Result<isize> {
    match w.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => Ok(h.hwnd.get()),
        _ => Err(anyhow!("kein Win32-Fensterhandle")),
    }
}

/// Taste → (Scancode, erweitert)
pub fn scancode(key: PhysicalKey, _cmd_as_ctrl: bool) -> Option<(u16, bool)> {
    let sc = key.to_scancode()?;
    Some(((sc & 0xFF) as u16, sc & 0xE000 == 0xE000))
}

/// Scrollen mit dem Touchpad (Pixel) → Einheiten von 1/120 Raste.
pub fn wheel_units_per_pixel(_scale: f64) -> f64 {
    3.0
}

/// Das Bild im Fenster; wird vom Video-Thread und beim Ändern der Fenstergröße benutzt.
#[derive(Clone)]
pub struct VideoOut(Arc<Mutex<Renderer>>);

impl VideoOut {
    pub fn new(w: &Window, stream: (u32, u32), size: (u32, u32), vsync: bool) -> Result<VideoOut> {
        let (dev, ctx) = render::create_device()?;
        Ok(VideoOut(Arc::new(Mutex::new(Renderer::new(dev, ctx, HWND(window_id(w)? as *mut _), stream, size, vsync)?))))
    }

    pub fn resize(&self, w: u32, h: u32, _scale: f64) {
        if let Err(e) = self.0.lock().unwrap().resize(w, h) {
            log::warn!("Fenstergröße: {e:#}");
        }
    }
}

/// Decoder + Anzeige, gehört dem Video-Thread.
pub struct Sink {
    out: VideoOut,
    dec: Decoder,
}

impl Sink {
    pub fn new(out: VideoOut, stream: (u32, u32)) -> Result<Sink> {
        decode::init_thread()?;
        let dev = out.0.lock().unwrap().dev.clone();
        let dec = Decoder::new(&dev, stream.0, stream.1)?;
        Ok(Sink { out, dec })
    }

    /// Nach Verlust: alles verwerfen, das nächste Bild ist ein Keyframe.
    pub fn flush(&mut self) {
        let _ = self.dec.flush();
    }

    /// Decodiert ein Bild und zeigt es. `Err` = Decoder braucht ein Keyframe; `Ok(Err)` = nur die Anzeige klappte nicht.
    pub fn show(&mut self, data: &[u8]) -> Result<Option<Result<()>>> {
        let list = self.dec.decode(data)?;
        Ok(list.last().map(|f| self.out.0.lock().unwrap().present(f)))
    }
}
