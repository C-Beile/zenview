//! Geteilter Zustand eines Stream-Fensters: wird von Netz-/Audio-Threads geschrieben und
//! vom Dashboard (Anzeige + Schalter) und vom Fenster gelesen.

use std::net::UdpSocket;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};
use std::sync::Mutex;
use std::time::Instant;

#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub fps: f32,
    pub mbps: f32,
    pub host_ms: f32,
    pub net_ms: f32,
    pub client_ms: f32,
    pub lost: u32,
}

impl Stats {
    pub fn total_ms(&self) -> f32 {
        self.host_ms + self.net_ms + self.client_ms
    }
}

pub struct Shared {
    pub stop: AtomicBool,
    pub started: Instant,
    pub stats: Mutex<Stats>,
    /// Zeitpunkt (ms seit Start) des letzten dargestellten Bildes; 0 = noch keins.
    pub last_frame_ms: AtomicU32,
    /// Ton: der Host sendet, wir spielen ab.
    pub audio_available: bool,
    pub volume: AtomicU8,
    pub muted: AtomicBool,
    /// Mikrofon: der Host nimmt an (Gerät vorhanden) …
    pub mic_available: bool,
    /// … und der Nutzer hat es eingeschaltet.
    pub mic_on: AtomicBool,
    pub mic_error: Mutex<String>,
    /// Pegel 0..1000 (für die Anzeige).
    pub mic_level: AtomicU32,
    pub out_level: AtomicU32,
    /// Kamera: der Host stellt die „Zenview Kamera“ bereit (nur im Hauptfenster) …
    pub cam_available: bool,
    /// … und der Nutzer hat sie eingeschaltet.
    pub cam_on: AtomicBool,
    pub cam_error: Mutex<String>,
    /// Gesendete Kamerabilder pro Sekunde (Anzeige), 0 = keine.
    pub cam_fps: AtomicU32,
    /// Tastatur/Maus/Gamepad an den Host senden (aus = nur zuschauen).
    pub input_on: AtomicBool,
    /// Immersiv-Modus (Maus gefangen, Windows-Taste zum Host)
    pub immersive: AtomicBool,
    /// Fenster ist im Vordergrund (nur dann wird die Zwischenablage gesendet)
    pub focused: AtomicBool,
    /// Zwischenablage mit dem Host ausgehandelt
    pub clip_available: AtomicBool,
    pub clip: Mutex<zenview_proto::clipboard::ClipSync>,
    /// Der Host ist ein Mac (dann bleibt Cmd immer Cmd)
    pub host_is_mac: AtomicBool,
    /// Letzte Nachricht des Hosts (ms seit Start), zum Erkennen einer toten Leitung
    pub last_host_ms: AtomicU32,
    pub sock: Mutex<Option<UdpSocket>>,
    /// Hinweis des Hosts, warum eine Funktion fehlt.
    pub note: String,
    pub host_name: String,
    pub via_link: bool,
    pub primary: bool,
    /// Letzte vom Host gemeldete Mausposition (Desktop-Pixel).
    pub host_cursor: Mutex<Option<(i32, i32)>>,
    /// Monitorliste des Hosts (wird bei virtuellen Monitoren aktualisiert).
    pub monitors: Mutex<Vec<zenview_proto::control::MonitorInfo>>,
    /// Darf dieses Fenster virtuelle Monitore anlegen (Host erlaubt es)?
    pub vdisplay: bool,
    /// Letzte Rückmeldung des Hosts zu virtuellen Monitoren (leer = keine) und ob eine Anfrage läuft.
    pub vd_note: Mutex<String>,
    pub vd_busy: AtomicBool,
}

impl Shared {
    pub fn new(host_name: String, via_link: bool, primary: bool, audio_available: bool, mic_available: bool, note: String, volume: u8, mic_on: bool) -> Shared {
        Shared {
            stop: AtomicBool::new(false),
            started: Instant::now(),
            stats: Mutex::new(Stats::default()),
            last_frame_ms: AtomicU32::new(0),
            audio_available,
            volume: AtomicU8::new(volume),
            muted: AtomicBool::new(false),
            mic_available,
            mic_on: AtomicBool::new(mic_on && mic_available),
            mic_error: Mutex::new(String::new()),
            mic_level: AtomicU32::new(0),
            out_level: AtomicU32::new(0),
            cam_available: false,
            cam_on: AtomicBool::new(false),
            cam_error: Mutex::new(String::new()),
            cam_fps: AtomicU32::new(0),
            input_on: AtomicBool::new(true),
            immersive: AtomicBool::new(false),
            focused: AtomicBool::new(false),
            clip_available: AtomicBool::new(false),
            clip: Mutex::new(Default::default()),
            host_is_mac: AtomicBool::new(false),
            last_host_ms: AtomicU32::new(0),
            sock: Mutex::new(None),
            note,
            host_name,
            via_link,
            primary,
            host_cursor: Mutex::new(None),
            monitors: Mutex::new(Vec::new()),
            vdisplay: false,
            vd_note: Mutex::new(String::new()),
            vd_busy: AtomicBool::new(false),
        }
    }

    pub fn with_monitors(mut self, mons: Vec<zenview_proto::control::MonitorInfo>, vdisplay: bool) -> Shared {
        self.monitors = Mutex::new(mons);
        self.vdisplay = vdisplay;
        self
    }

    /// Kamera-Zustand setzen (nach `new`): `on` wirkt nur, wenn der Host sie bereitstellt.
    pub fn with_camera(mut self, available: bool, on: bool) -> Shared {
        self.cam_available = available;
        self.cam_on = AtomicBool::new(on && available);
        self
    }

    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// Wirksame Lautstärke (0 bei Stummschaltung).
    pub fn effective_volume(&self) -> u8 {
        if self.muted.load(Ordering::Relaxed) {
            0
        } else {
            self.volume.load(Ordering::Relaxed)
        }
    }

    /// Kommt gerade Bild an? (letztes Bild jünger als 2 s)
    pub fn live(&self) -> bool {
        let last = self.last_frame_ms.load(Ordering::Relaxed);
        last != 0 && (self.started.elapsed().as_millis() as u32).saturating_sub(last) < 2000
    }

    /// Der Host hat sich gemeldet.
    pub fn mark_host(&self) {
        self.last_host_ms.store(self.started.elapsed().as_millis() as u32, Ordering::Relaxed);
    }

    /// Seit wann (ms) schweigt der Host? Er beantwortet jeden Ping, also zweimal pro Sekunde.
    pub fn host_silent_ms(&self) -> u32 {
        (self.started.elapsed().as_millis() as u32).saturating_sub(self.last_host_ms.load(Ordering::Relaxed))
    }

    pub fn mark_frame(&self) {
        self.last_frame_ms.store((self.started.elapsed().as_millis() as u32).max(1), Ordering::Relaxed);
    }
}

/// Wunsch-Fensterrechteck (l, t, r, b) in Bildschirmpixeln: etwa 1280 px breit (DPI-skaliert), nie größer als
/// ~78 % des Bildschirms, mittig, weitere Fenster treppenförmig versetzt.
pub fn plan_rect(slot: usize, aspect: f32, scale: f32, screen: (i32, i32)) -> (i32, i32, i32, i32) {
    let aspect = if aspect.is_finite() && aspect > 0.2 && aspect < 6.0 { aspect } else { 16.0 / 9.0 };
    let (sw, sh) = (screen.0 as f32, screen.1 as f32);
    let (max_w, max_h) = (sw * 0.78, sh * 0.78);
    let mut w = (1280.0 * scale).min(max_w);
    let mut h = w / aspect;
    if h > max_h {
        h = max_h;
        w = h * aspect;
    }
    let off = (slot % 6) as f32 * 42.0 * scale;
    let x = ((sw - w) / 2.0 + off).clamp(0.0, (sw - w).max(0.0));
    let y = ((sh - h) / 2.0 + off).clamp(0.0, (sh - h).max(0.0));
    (x as i32, y as i32, (x + w) as i32, (y + h) as i32)
}

/// Spitzenpegel eines Pakets als 0..1000.
pub fn peak_level(samples: &[i16]) -> u32 {
    let p = samples.iter().map(|s| (*s as i32).unsigned_abs()).max().unwrap_or(0);
    (p * 1000 / 32768).min(1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_rect_fits_screen_and_cascades() {
        let (l, t, r, b) = plan_rect(0, 16.0 / 9.0, 1.0, (1920, 1080));
        assert_eq!((r - l, b - t), (1280, 720));
        assert!(l > 0 && t > 0 && r < 1920 && b < 1080);
        // kleiner Bildschirm / sehr hohe Skalierung: nie größer als der Bildschirm
        let (l, t, r, b) = plan_rect(0, 16.0 / 9.0, 2.0, (1366, 768));
        assert!(r - l <= 1366 && b - t <= 768 && l >= 0 && t >= 0);
        // weitere Fenster werden versetzt, bleiben aber sichtbar
        let a = plan_rect(0, 16.0 / 9.0, 1.0, (1920, 1080));
        let c = plan_rect(2, 16.0 / 9.0, 1.0, (1920, 1080));
        assert_eq!((c.0 - a.0, c.1 - a.1), (84, 84));
        assert!(c.2 <= 1920 && c.3 <= 1080);
        // unsinniges Seitenverhältnis → 16:9
        let d = plan_rect(0, 0.0, 1.0, (1920, 1080));
        assert_eq!(d, a);
    }

    #[test]
    fn levels_and_volume() {
        assert_eq!(peak_level(&[0, 0]), 0);
        assert_eq!(peak_level(&[-32768, 5]), 1000);
        let s = Shared::new("h".into(), false, true, true, true, String::new(), 80, true);
        assert_eq!(s.effective_volume(), 80);
        s.muted.store(true, Ordering::Relaxed);
        assert_eq!(s.effective_volume(), 0);
        assert!(!s.live());
        s.mark_frame();
        assert!(s.live());
        let s2 = Shared::new("h".into(), false, true, false, false, String::new(), 100, true);
        assert!(!s2.mic_on.load(Ordering::Relaxed), "ohne Host-Unterstützung bleibt das Mikrofon aus");
        let c = Shared::new("h".into(), false, true, false, false, String::new(), 100, false).with_camera(false, true);
        assert!(!c.cam_on.load(Ordering::Relaxed), "ohne Host-Unterstützung bleibt die Kamera aus");
        let c = Shared::new("h".into(), false, true, false, false, String::new(), 100, false).with_camera(true, true);
        assert!(c.cam_on.load(Ordering::Relaxed) && c.cam_available);
    }
}
