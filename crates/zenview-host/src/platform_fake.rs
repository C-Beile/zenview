//! Attrappe für Systeme ohne echten Host (Linux): erfundene Bilder, Eingaben landen in einer Liste.
//! Damit laufen Koppeln, Sitzung, UDP-Bildweg, Eingaben, Zwischenablage und Neuaufbau als Test durch.

use crate::{CursorUpdate, Encoded, VideoParams};
use anyhow::Result;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use zenview_proto::control::{CursorShape, InputEvent, MonitorInfo};

/// Was `Injector` ausgeführt hätte.
pub static INPUTS: Mutex<Vec<InputEvent>> = Mutex::new(Vec::new());
/// Aktuelle Größe des erfundenen Monitors (Tests ändern sie).
pub static SIZE: Mutex<(u32, u32)> = Mutex::new((1920, 1080));

pub fn monitors() -> Result<Vec<MonitorInfo>> {
    let (width, height) = *SIZE.lock().unwrap();
    Ok(vec![MonitorInfo { index: 0, name: "Attrappe".into(), width, height, refresh_hz: 60, x: 0, y: 0, virt: false }])
}

pub fn capture_size(m: &MonitorInfo) -> (u32, u32) {
    (m.width, m.height)
}

pub fn cursor_pos() -> Option<(i32, i32)> {
    Some((5, 7))
}

pub struct VideoSource {
    p: VideoParams,
    next: Instant,
    n: u32,
}

impl VideoSource {
    pub fn open(_m: &MonitorInfo, p: VideoParams) -> Result<VideoSource> {
        Ok(VideoSource { p, next: Instant::now(), n: 0 })
    }

    pub fn poll(&mut self, can_send: bool, force: bool, cu: &mut CursorUpdate) -> Result<Option<Encoded>> {
        std::thread::sleep(self.next.saturating_duration_since(Instant::now()).min(Duration::from_millis(4)));
        if !can_send || Instant::now() < self.next {
            return Ok(None);
        }
        self.next += Duration::from_micros(1_000_000 / self.p.fps as u64);
        if self.n == 0 {
            cu.visible = Some(true);
            cu.shape = Some(CursorShape { width: 256, height: 256, hot_x: 0, hot_y: 0, bgra: vec![1; 256 * 256 * 4] });
        }
        self.n += 1;
        // Kopf: Bildnummer, dann Muster – groß genug für viele Pakete.
        let mut data = self.n.to_be_bytes().to_vec();
        data.extend((0..if force { 60_000u32 } else { 9_000 }).map(|i| (i.wrapping_mul(self.n) >> 3) as u8));
        Ok(Some(Encoded { data, keyframe: force, captured_at: Instant::now(), encode_us: 1 }))
    }
}

pub struct Injector {
    allow: bool,
    blocked: bool,
}

impl Injector {
    pub fn new(_m: &MonitorInfo, allow_input: bool, _allow_gamepad: bool) -> Injector {
        Injector { allow: allow_input, blocked: false }
    }
    pub fn apply(&mut self, ev: &InputEvent) {
        if self.allow && !self.blocked {
            INPUTS.lock().unwrap().push(ev.clone());
        }
    }
    pub fn set_blocked(&mut self, b: bool) {
        self.blocked = b;
    }
    pub fn release_all(&mut self) {}
}

pub struct Banner {
    pub disconnect_requested: Arc<AtomicBool>,
    blocked: AtomicBool,
}

impl Banner {
    pub fn show(_who: String) -> Banner {
        Banner { disconnect_requested: Arc::new(AtomicBool::new(false)), blocked: AtomicBool::new(false) }
    }
    pub fn input_blocked(&self) -> bool {
        self.blocked.load(Ordering::Relaxed)
    }
}

pub struct Awake;
impl Awake {
    pub fn new(_display: bool) -> Awake {
        Awake
    }
}

pub fn control_note() -> Option<String> {
    None
}
