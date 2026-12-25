//! Zustand und Bedienlogik des Stream-Dashboards, gemeinsam für Windows (GDI) und macOS (AppKit).
//! Aufbau und Klickflächen stehen in `dash_layout`; gezeichnet wird je System in einer eigenen Datei.

use crate::dash_layout::{Action, MonView, View};
use crate::registry;
use crate::state::Shared;
use crate::{DashAction, UserEvent};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use winit::event_loop::EventLoopProxy;

pub struct DashInfo {
    pub shared: Arc<Shared>,
    pub proxy: EventLoopProxy<UserEvent>,
    pub video: isize,
    pub host: String,
    /// Monitor, den dieses Fenster zeigt
    pub current: u8,
    /// Laufende Qualität dieser Sitzung
    pub fps: u8,
    pub bitrate_mbps: u32,
    pub height: u32,
}

pub struct Dash {
    pub info: DashInfo,
    /// Panel offen gehalten (Klick / Strg+Alt+D)
    pub pinned: AtomicBool,
    pub stop: AtomicBool,
    pub inner: Mutex<Inner>,
}

pub struct Inner {
    /// 0 = Kapsel, 1 = ganz geöffnet (weich nachgeführt)
    pub open: f32,
    pub hover: Option<usize>,
    pub flash: Vec<(usize, Instant)>,
    pub drag: bool,
    pub ml: f32,
    pub ol: f32,
    pub announced_open: bool,
    /// Wann zuletzt Maus im Panel war (für das automatische Einklappen)
    pub last_inside: Instant,
    /// Zeit, seit der die Kapsel gedrückt gehalten wird (Klick-Erkennung)
    pub capsule_hover: bool,
}

impl Dash {
    pub fn new(info: DashInfo) -> Arc<Dash> {
        Arc::new(Dash {
            info,
            pinned: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            inner: Mutex::new(Inner { open: 0.0, hover: None, flash: Vec::new(), drag: false, ml: 0.0, ol: 0.0, announced_open: false, last_inside: Instant::now(), capsule_hover: false }),
        })
    }

    pub fn is_open(&self) -> bool {
        self.pinned.load(Ordering::SeqCst)
    }

    pub fn set_open(&self, on: bool) {
        self.pinned.store(on, Ordering::SeqCst);
        if on {
            self.inner.lock().unwrap().last_inside = Instant::now();
        }
    }

    /// Ein Animationsschritt (≈ 16 ms); `inside` = Maus über dem Panel. Liefert, wie weit es offen ist (0..1).
    pub fn step(&self, inside: bool) -> f32 {
        let (open, event) = {
            let mut g = self.inner.lock().unwrap();
            if inside {
                g.last_inside = Instant::now();
            } else {
                g.capsule_hover = false;
                g.hover = None;
            }
            // Automatisch einklappen, wenn die Maus das Panel länger verlassen hat (nicht beim Regler-Ziehen)
            if self.is_open() && !g.drag && !inside && g.last_inside.elapsed() > Duration::from_millis(3500) {
                self.pinned.store(false, Ordering::SeqCst);
            }
            let target = if self.is_open() { 1.0 } else { 0.0 };
            g.open += (target - g.open) * 0.22;
            if (g.open - target).abs() < 0.004 {
                g.open = target;
            }
            let sh = &self.info.shared;
            let (ml, ol) = (sh.mic_level.load(Ordering::Relaxed) as f32 / 1000.0, sh.out_level.load(Ordering::Relaxed) as f32 / 1000.0);
            g.ml = if ml > g.ml { ml } else { g.ml * 0.88 };
            g.ol = if ol > g.ol { ol } else { g.ol * 0.88 };
            g.flash.retain(|(_, at)| at.elapsed() < Duration::from_millis(400));
            let event = if g.open > 0.5 && !g.announced_open {
                g.announced_open = true;
                Some(DashAction::Opened) // Maus freigeben, damit man klicken kann
            } else if g.open < 0.2 && g.announced_open {
                g.announced_open = false;
                Some(DashAction::Closed) // Immersiv: Maus wieder fangen
            } else {
                None
            };
            (g.open, event)
        };
        if let Some(e) = event {
            let _ = self.info.proxy.send_event(UserEvent::Dash(e));
        }
        open
    }
}

pub fn view(d: &Dash) -> View {
    let sh = &d.info.shared;
    let st = sh.stats.lock().unwrap().clone();
    let (ml, ol) = {
        let g = d.inner.lock().unwrap();
        (g.ml, g.ol)
    };
    let mons: Vec<MonView> = sh
        .monitors
        .lock()
        .unwrap()
        .iter()
        .map(|m| MonView { index: m.index, name: m.name.clone(), size: format!("{}×{}", m.width, m.height), open: m.index == d.info.current || registry::is_open(&d.info.host, m.index), virt: m.virt })
        .collect();
    let busy = sh.vd_busy.load(Ordering::Relaxed);
    let vd_note = sh.vd_note.lock().unwrap().clone();
    let host_note = sh.note.split("; ").find(|p| p.contains("Steuern geht")).or_else(|| sh.note.split("; ").find(|p| p.contains("irtuelle Monitore"))).unwrap_or("").to_string();
    let vdisplay_note = if busy {
        "Warte auf den Host (evtl. muss dort jemand zustimmen) …".to_string()
    } else if !vd_note.is_empty() {
        vd_note
    } else if !sh.vdisplay {
        host_note
    } else {
        String::new()
    };
    View {
        host: d.info.host.clone(),
        live: sh.live(),
        fps: st.fps,
        latency_ms: st.total_ms(),
        mbps: st.mbps,
        primary: sh.primary,
        audio_available: sh.audio_available,
        muted: sh.muted.load(Ordering::Relaxed),
        volume: sh.volume.load(Ordering::Relaxed),
        out_level: ol,
        mic_available: sh.mic_available,
        mic_on: sh.mic_on.load(Ordering::Relaxed),
        mic_level: ml,
        mic_error: sh.mic_error.lock().unwrap().clone(),
        cam_available: sh.cam_available,
        cam_on: sh.cam_on.load(Ordering::Relaxed),
        cam_error: sh.cam_error.lock().unwrap().clone(),
        input_on: sh.input_on.load(Ordering::Relaxed),
        immersive: sh.immersive.load(Ordering::Relaxed),
        cur_fps: d.info.fps,
        cur_bitrate: d.info.bitrate_mbps,
        cur_height: d.info.height,
        monitors: mons,
        vdisplay: sh.vdisplay && !busy,
        vdisplay_note,
    }
}

/// Lautstärke setzen (und Stummschaltung aufheben, wenn lauter gestellt wird).
pub fn set_volume(d: &Dash, v: u8) {
    let sh = &d.info.shared;
    sh.volume.store(v, Ordering::SeqCst);
    if v > 0 {
        sh.muted.store(false, Ordering::SeqCst);
    }
}

pub fn save_volume(d: &Dash) {
    let v = d.info.shared.volume.load(Ordering::Relaxed);
    std::thread::spawn(move || {
        if let Ok(mut st) = zenview_proto::settings::ClientSettings::load() {
            st.volume = v;
            let _ = st.save();
        }
    });
}

pub fn activate(d: &Dash, action: Action, idx: usize) {
    let sh = &d.info.shared;
    let send = |a: DashAction| {
        let _ = d.info.proxy.send_event(UserEvent::Dash(a));
    };
    match action {
        Action::Close => d.pinned.store(false, Ordering::SeqCst),
        Action::ToggleSound => {
            let m = !sh.muted.load(Ordering::SeqCst);
            sh.muted.store(m, Ordering::SeqCst);
        }
        Action::ToggleMic => {
            let on = !sh.mic_on.load(Ordering::SeqCst);
            sh.mic_error.lock().unwrap().clear();
            sh.mic_on.store(on, Ordering::SeqCst);
        }
        Action::ToggleCam => {
            let on = !sh.cam_on.load(Ordering::SeqCst);
            sh.cam_error.lock().unwrap().clear();
            sh.cam_on.store(on, Ordering::SeqCst);
        }
        Action::ToggleInput => {
            let on = !sh.input_on.load(Ordering::SeqCst);
            sh.input_on.store(on, Ordering::SeqCst);
            send(DashAction::InputChanged);
        }
        Action::ToggleImmersive => {
            let on = !sh.immersive.load(Ordering::SeqCst);
            sh.immersive.store(on, Ordering::SeqCst);
            if let Ok(mut st) = zenview_proto::settings::ClientSettings::load() {
                let _ = st.set("immersive", if on { "an" } else { "aus" });
                let _ = st.save();
            }
            send(DashAction::ImmersiveChanged);
        }
        Action::Fullscreen => send(DashAction::Fullscreen),
        Action::Quality(i) => {
            let Some(p) = zenview_proto::settings::PRESETS.get(i as usize) else { return };
            send(DashAction::Relaunch { fps: p.fps, bitrate: p.bitrate_mbps, height: p.height });
        }
        Action::OpenMonitor(n) => send(DashAction::OpenMonitor(n)),
        Action::OpenAll => send(DashAction::OpenAll),
        Action::AddVirtual => {
            sh.vd_busy.store(true, Ordering::SeqCst);
            sh.vd_note.lock().unwrap().clear();
            send(DashAction::AddVirtual);
        }
        Action::RemoveVirtual => {
            sh.vd_busy.store(true, Ordering::SeqCst);
            sh.vd_note.lock().unwrap().clear();
            send(DashAction::RemoveVirtual);
        }
        Action::Disconnect => send(DashAction::Disconnect),
        Action::Volume | Action::None => return,
    }
    d.inner.lock().unwrap().flash.push((idx, Instant::now()));
}
