//! Zenview-Host: Bildschirm aufnehmen, H.264 codieren, Eingaben ausführen, Zugriff steuern.
//!
//! `server` ist auf allen Systemen gleich; alles Systemabhängige steckt in `platform`:
//! Windows (DXGI, NVENC, SendInput), macOS (ScreenCaptureKit, VideoToolbox, CGEvent) und eine
//! Attrappe für Linux, mit der die Tests den kompletten Ablauf durchspielen (keine echte Aufnahme).

pub mod server;

#[cfg(windows)]
pub mod banner;
#[cfg(windows)]
pub mod camhub;
#[cfg(windows)]
pub mod gfx;
#[cfg(windows)]
pub mod input;
#[cfg(windows)]
pub mod nvenc;
#[cfg(windows)]
pub mod nvenc_sys;
#[cfg(windows)]
pub mod vdisplay;

#[cfg(not(windows))]
#[path = "camhub_none.rs"]
pub mod camhub;
#[cfg(not(windows))]
#[path = "vdisplay_none.rs"]
pub mod vdisplay;

#[cfg(windows)]
#[path = "platform_win.rs"]
pub mod platform;
#[cfg(target_os = "macos")]
#[path = "platform_mac/mod.rs"]
pub mod platform;
#[cfg(not(any(windows, target_os = "macos")))]
#[path = "platform_fake.rs"]
pub mod platform;

/// Änderungen am Mauszeiger, die an den Client gehen.
#[derive(Default)]
pub struct CursorUpdate {
    pub shape: Option<zenview_proto::control::CursorShape>,
    pub visible: Option<bool>,
}

/// Ein fertig codiertes Bild (H.264, Annex B).
pub struct Encoded {
    pub data: Vec<u8>,
    pub keyframe: bool,
    /// Wann das Bild vom Bildschirm kam (für die Latenzanzeige).
    pub captured_at: std::time::Instant,
    pub encode_us: u32,
}

/// Wunsch des Clients, nach Prüfung durch den Host.
#[derive(Clone, Copy, Debug)]
pub struct VideoParams {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bitrate_kbps: u32,
}
