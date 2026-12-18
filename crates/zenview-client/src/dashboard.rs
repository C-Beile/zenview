//! Dashboard im Stream: oben mittig sitzt eine kleine Statuskapsel („● 60 fps · 12 ms“).
//! Ein **Klick** darauf (oder Strg+Alt+D) klappt sie weich zum Panel auf – Hovern öffnet nichts.
//! Im Panel: Schnellschalter (Ton, Mikro, Kamera, Steuern, Vollbild), Lautstärke in Prozent,
//! Bildrate/Bandbreite/Auflösung, Monitore (auch virtuelle anlegen) und Trennen.
//!
//! Eigenes GDI-Fenster (kein Fokusklau, Tastatur geht weiter an den Host). Aufbau und Klicklogik stehen
//! plattformunabhängig in `dash_layout`; hier wird nur gezeichnet und Maus/Fenster verwaltet.

use crate::dash_layout::{self as lay, Action, Kind, Layout, MonView, View};
use crate::gdi::*;
use crate::registry;
use crate::state::Shared;
use crate::{DashAction, UserEvent};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::*;
use winit::event_loop::EventLoopProxy;
use zenview_proto::theme::{self, BAD, OK, TEXT, WARN};

pub struct DashInfo {
    pub shared: Arc<Shared>,
    pub proxy: EventLoopProxy<UserEvent>,
    pub video: isize,
    pub host: String,
    /// Monitor, den dieses Fenster zeigt
    pub current: u8,
    /// Laufende Bild-Einstellungen dieser Sitzung
    pub fps: u8,
    pub bitrate_mbps: u32,
    pub height: u32,
}

struct Dash {
    info: DashInfo,
    /// Panel offen gehalten (Klick / Strg+Alt+D)
    pinned: AtomicBool,
    stop: AtomicBool,
    inner: Mutex<Inner>,
}

struct Inner {
    /// 0 = Kapsel, 1 = ganz geöffnet (weich nachgeführt)
    open: f32,
    hover: Option<usize>,
    flash: Vec<(usize, Instant)>,
    /// gewählte, noch nicht übernommene Bild-Einstellungen
    pend: (u8, u32, u32),
    drag: bool,
    ml: f32,
    ol: f32,
    announced_open: bool,
    /// Wann zuletzt Maus im Panel war (für das automatische Einklappen)
    last_inside: Instant,
    /// Zeit, seit der die Kapsel gedrückt gehalten wird (Klick-Erkennung)
    capsule_hover: bool,
}

static DASH: Mutex<Option<Arc<Dash>>> = Mutex::new(None);

pub struct Dashboard {
    d: Arc<Dash>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Dashboard {
    pub fn start(info: DashInfo) -> Dashboard {
        let pend = (info.fps, info.bitrate_mbps, info.height);
        let d = Arc::new(Dash {
            info,
            pinned: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            inner: Mutex::new(Inner { open: 0.0, hover: None, flash: Vec::new(), pend, drag: false, ml: 0.0, ol: 0.0, announced_open: false, last_inside: Instant::now(), capsule_hover: false }),
        });
        let d2 = d.clone();
        let thread = std::thread::Builder::new().name("dashboard".into()).spawn(move || unsafe { run(d2) }).ok();
        Dashboard { d, thread }
    }

    /// Ist das Panel (gewollt) offen?
    pub fn is_open(&self) -> bool {
        self.d.pinned.load(Ordering::SeqCst)
    }

    /// Strg+Alt+D: Panel fest öffnen bzw. wieder einklappen.
    pub fn toggle_pin(&self) {
        let p = !self.d.pinned.load(Ordering::SeqCst);
        self.d.pinned.store(p, Ordering::SeqCst);
        if p {
            self.d.inner.lock().unwrap().last_inside = Instant::now();
        }
    }
}

impl Drop for Dashboard {
    fn drop(&mut self) {
        self.d.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

// ---------------------------------------------------------------------------
// Zustand → Ansicht

fn view(d: &Dash) -> View {
    let sh = &d.info.shared;
    let st = sh.stats.lock().unwrap().clone();
    let (ml, ol, pend) = {
        let g = d.inner.lock().unwrap();
        (g.ml, g.ol, g.pend)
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
    let host_note = sh.note.split("; ").find(|p| p.contains("irtuelle Monitore")).unwrap_or("").to_string();
    let vdisplay_note = if busy {
        "Warte auf den Host (er muss das evtl. bestätigen) …".to_string()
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
        new_fps: pend.0,
        new_bitrate: pend.1,
        new_height: pend.2,
        monitors: mons,
        vdisplay: sh.vdisplay && !busy,
        vdisplay_note,
    }
}

fn layout_for(d: &Dash, hwnd: HWND) -> Layout {
    let s = scale_of(hwnd);
    let mut rc = RECT::default();
    unsafe {
        let _ = GetWindowRect(HWND(d.info.video as *mut _), &mut rc);
    }
    lay::build(&view(d), rc.right - rc.left, s)
}

// ---------------------------------------------------------------------------
// Zeichnen

fn rc(r: lay::R) -> RECT {
    RECT { left: r.l, top: r.t, right: r.r, bottom: r.b }
}

unsafe fn paint(hwnd: HWND, d: &Dash) {
    let s = scale_of(hwnd);
    let px = |v: f32| (v * s).round() as i32;
    let (open, hover, flash, drag) = {
        let g = d.inner.lock().unwrap();
        (g.open, g.hover, g.flash.clone(), g.drag)
    };
    let capsule_hot = d.inner.lock().unwrap().capsule_hover;
    let v = view(d);
    let layout = if open >= 0.5 { Some(layout_for(d, hwnd)) } else { None };

    buffered(hwnd, |hdc, r| {
        let (w, h) = (r.right, r.bottom);
        fill_round(hdc, r, theme::border(), px(18.0));
        let inner = RECT { left: 1, top: 1, right: w - 1, bottom: h - 1 };
        fill_round(hdc, &inner, theme::surface(), px(17.0));

        let f_title = font(px(15.0), 700, w!("Segoe UI"));
        let f_text = font(px(13.0), 600, w!("Segoe UI"));
        let f_small = font(px(12.0), 400, w!("Segoe UI"));
        let f_icon = font(px(22.0), 400, w!("Segoe MDL2 Assets"));
        let old = SelectObject(hdc, f_text.into());

        if open < 0.5 {
            // Kapsel
            let a = 1.0 - open / 0.5;
            let cy = h / 2;
            fill_circle(hdc, px(16.0), cy, px(4.0), mix(theme::surface(), if v.live { OK } else { WARN }, a.max(0.3)));
            let label = if v.live { format!("{:.0} fps · {:.0} ms", v.fps, v.latency_ms) } else { "verbinde …".to_string() };
            let mut rr = RECT { left: px(28.0), top: 0, right: w - px(24.0), bottom: h };
            text(hdc, &label, &mut rr, mix(theme::surface(), if capsule_hot { TEXT } else { theme::muted() }, a), DT_LEFT | DT_END_ELLIPSIS);
            let mut rr = RECT { left: w - px(26.0), top: 0, right: w - px(8.0), bottom: h };
            text(hdc, "▾", &mut rr, mix(theme::surface(), theme::muted(), a), DT_CENTER);
        } else if let Some(l) = &layout {
            let a = ((open - 0.5) / 0.5).clamp(0.0, 1.0);
            // Kopf
            let head = rc(l.head);
            fill_circle(hdc, head.left + px(5.0), (head.top + head.bottom) / 2, px(4.0), mix(theme::surface(), if v.live { OK } else { WARN }, a));
            SelectObject(hdc, f_title.into());
            let head_txt = if v.live { format!("Verbunden mit {}", v.host) } else { format!("Warte auf Bild von {} …", v.host) };
            let mut rr = RECT { left: head.left + px(18.0), top: head.top, right: head.right - px(170.0), bottom: head.bottom };
            text(hdc, &head_txt, &mut rr, mix(theme::surface(), TEXT, a), DT_LEFT | DT_END_ELLIPSIS);
            SelectObject(hdc, f_small.into());
            let stats = format!("{:.0} fps · {:.0} ms · {:.1} Mbit/s", v.fps, v.latency_ms, v.mbps);
            let mut rr = RECT { left: head.right - px(230.0), top: head.top, right: head.right, bottom: head.bottom };
            text(hdc, &stats, &mut rr, mix(theme::surface(), theme::muted(), a), DT_RIGHT);

            for (i, it) in l.items.iter().enumerate() {
                let delay = (i as f32 * 0.012).min(0.4);
                let ka = ((a - delay) / (1.0 - delay)).clamp(0.0, 1.0);
                if ka <= 0.0 {
                    continue;
                }
                let lift = ((1.0 - ease_out_cubic(ka)) * px(8.0) as f32) as i32;
                let mut r = rc(it.rect);
                r.top += lift;
                r.bottom += lift;
                let hot = hover == Some(i) && it.enabled && it.action != Action::None;
                let flashed = flash.iter().any(|(fi, at)| *fi == i && at.elapsed() < Duration::from_millis(180));
                let fade = |c: Rgb| mix(theme::surface(), c, ka);
                match it.kind {
                    Kind::Heading => {
                        SelectObject(hdc, f_small.into());
                        if it.label.is_empty() {
                            let mut t = r;
                            text(hdc, &it.sub, &mut t, fade(WARN), DT_LEFT | DT_END_ELLIPSIS);
                        } else {
                            let mut t = r;
                            text(hdc, &it.label, &mut t, fade(theme::muted()), DT_LEFT | DT_END_ELLIPSIS);
                            if !it.sub.is_empty() {
                                let mut t2 = r;
                                SelectObject(hdc, f_text.into());
                                text(hdc, &it.sub, &mut t2, fade(TEXT), DT_RIGHT);
                            }
                        }
                    }
                    Kind::Tile => {
                        let base = if flashed { mix(theme::card_hot(), theme::accent(), 0.4) } else if hot { theme::card_hot() } else { theme::card() };
                        fill_round(hdc, &r, fade(base), px(12.0));
                        let ic = if !it.enabled { mix(base, theme::muted(), 0.6) } else if it.on { mix(TEXT, theme::accent(), 0.35) } else { theme::muted() };
                        SelectObject(hdc, f_icon.into());
                        let mut ri = RECT { left: r.left + px(10.0), top: r.top + px(6.0), right: r.left + px(40.0), bottom: r.top + px(32.0) };
                        text(hdc, it.icon, &mut ri, fade(ic), DT_LEFT);
                        if it.value >= 0.0 {
                            let track = RECT { left: r.left + px(42.0), top: r.top + px(16.0), right: r.right - px(10.0), bottom: r.top + px(21.0) };
                            fill_round(hdc, &track, fade(mix(base, theme::bg(), 0.6)), px(3.0));
                            let fw = ((track.right - track.left) as f32 * it.value.clamp(0.0, 1.0)) as i32;
                            if fw > px(3.0) {
                                let f = RECT { right: track.left + fw, ..track };
                                fill_round(hdc, &f, fade(theme::accent()), px(3.0));
                            }
                        }
                        SelectObject(hdc, f_text.into());
                        let mut rt = RECT { left: r.left + px(10.0), top: r.top + px(33.0), right: r.right - px(6.0), bottom: r.top + px(48.0) };
                        text(hdc, &it.label, &mut rt, fade(if it.enabled { TEXT } else { theme::muted() }), DT_LEFT | DT_END_ELLIPSIS);
                        SelectObject(hdc, f_small.into());
                        let mut rs = RECT { left: r.left + px(10.0), top: r.top + px(46.0), right: r.right - px(6.0), bottom: r.top + px(60.0) };
                        text(hdc, &it.sub, &mut rs, fade(theme::muted()), DT_LEFT | DT_END_ELLIPSIS);
                        if it.on {
                            let bar = RECT { left: r.left + px(10.0), top: r.bottom - px(3.0), right: r.right - px(10.0), bottom: r.bottom - px(1.0) };
                            fill_round(hdc, &bar, fade(theme::accent()), px(1.0));
                        }
                    }
                    Kind::Chip => {
                        let base = if it.on { theme::accent_dim() } else if flashed { mix(theme::card_hot(), theme::accent(), 0.4) } else if hot { theme::card_hot() } else { theme::card() };
                        if it.on {
                            fill_round(hdc, &r, fade(theme::accent()), px(10.0));
                            let inner = RECT { left: r.left + 1, top: r.top + 1, right: r.right - 1, bottom: r.bottom - 1 };
                            fill_round(hdc, &inner, fade(base), px(10.0));
                        } else {
                            fill_round(hdc, &r, fade(base), px(10.0));
                        }
                        let col = if !it.enabled && !it.on { theme::muted() } else { TEXT };
                        SelectObject(hdc, f_text.into());
                        if it.sub.is_empty() || it.action == Action::Close {
                            let mut t = r;
                            text(hdc, &it.label, &mut t, fade(col), DT_CENTER);
                        } else {
                            let mut t = RECT { top: r.top + px(5.0), bottom: r.top + (r.bottom - r.top) / 2 + px(2.0), ..r };
                            text(hdc, &it.label, &mut t, fade(col), DT_CENTER);
                            SelectObject(hdc, f_small.into());
                            let mut t2 = RECT { top: r.top + (r.bottom - r.top) / 2, bottom: r.bottom - px(3.0), ..r };
                            text(hdc, &it.sub, &mut t2, fade(theme::muted()), DT_CENTER);
                        }
                    }
                    Kind::Slider => {
                        let cy = (r.top + r.bottom) / 2;
                        let knob = px(9.0);
                        let (a0, b0) = (r.left + knob, r.right - knob);
                        let track = RECT { left: a0, top: cy - px(3.0), right: b0, bottom: cy + px(3.0) };
                        fill_round(hdc, &track, fade(theme::border()), px(3.0));
                        let x = a0 + ((b0 - a0) as f32 * it.value.clamp(0.0, 1.0)) as i32;
                        if x > a0 + px(2.0) {
                            fill_round(hdc, &RECT { right: x, ..track }, fade(if it.enabled { theme::accent() } else { theme::muted() }), px(3.0));
                        }
                        fill_circle(hdc, x, cy, if drag { knob } else { knob - px(1.0) }, fade(if it.enabled { TEXT } else { theme::muted() }));
                    }
                    Kind::Button => {
                        let base = if !it.enabled { theme::card() } else if hot { theme::accent() } else { theme::accent_dim() };
                        fill_round(hdc, &r, fade(base), px(10.0));
                        SelectObject(hdc, f_text.into());
                        let mut t = r;
                        text(hdc, &it.label, &mut t, fade(if it.enabled { TEXT } else { theme::muted() }), DT_CENTER);
                        if !it.sub.is_empty() {
                            SelectObject(hdc, f_small.into());
                            let mut t2 = RECT { left: r.left + px(12.0), ..r };
                            text(hdc, &it.sub, &mut t2, fade(mix(base, TEXT, 0.7)), DT_LEFT | DT_END_ELLIPSIS);
                        }
                    }
                    Kind::Danger => {
                        let base = mix(theme::card(), BAD, if hot { 0.55 } else { 0.3 });
                        fill_round(hdc, &r, fade(base), px(10.0));
                        SelectObject(hdc, f_text.into());
                        let mut t = r;
                        text(hdc, &it.label, &mut t, fade(TEXT), DT_CENTER);
                    }
                }
            }
        }

        SelectObject(hdc, old);
        let _ = DeleteObject(f_title.into());
        let _ = DeleteObject(f_text.into());
        let _ = DeleteObject(f_small.into());
        let _ = DeleteObject(f_icon.into());
    });
}

// ---------------------------------------------------------------------------
// Bedienung

fn lparam_xy(lp: LPARAM) -> (i32, i32) {
    ((lp.0 & 0xFFFF) as i16 as i32, ((lp.0 >> 16) & 0xFFFF) as i16 as i32)
}

/// Lautstärke setzen (und Stummschaltung aufheben, wenn lauter gestellt wird).
fn set_volume(d: &Dash, v: u8) {
    let sh = &d.info.shared;
    sh.volume.store(v, Ordering::SeqCst);
    if v > 0 {
        sh.muted.store(false, Ordering::SeqCst);
    }
}

fn save_volume(d: &Dash) {
    let v = d.info.shared.volume.load(Ordering::Relaxed);
    std::thread::spawn(move || {
        if let Ok(mut st) = zenview_proto::settings::ClientSettings::load() {
            st.volume = v;
            let _ = st.save();
        }
    });
}

fn activate(d: &Dash, action: Action, idx: usize) {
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
        Action::SetFps(f) => d.inner.lock().unwrap().pend.0 = f,
        Action::SetBitrate(b) => d.inner.lock().unwrap().pend.1 = b,
        Action::SetHeight(h) => d.inner.lock().unwrap().pend.2 = h,
        Action::Apply => {
            let (f, b, h) = d.inner.lock().unwrap().pend;
            send(DashAction::Relaunch { fps: f, bitrate: b, height: h });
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

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let d = DASH.lock().unwrap().clone();
    match msg {
        WM_PAINT => {
            if let Some(d) = &d {
                paint(hwnd, d);
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            if let Some(d) = &d {
                let (x, y) = lparam_xy(lp);
                let open = d.inner.lock().unwrap().open;
                if open < 0.5 {
                    d.inner.lock().unwrap().capsule_hover = true;
                } else {
                    let l = layout_for(d, hwnd);
                    let dragging = d.inner.lock().unwrap().drag;
                    if dragging {
                        if let Some(sl) = l.items.iter().find(|i| i.action == Action::Volume) {
                            set_volume(d, lay::slider_value(sl.rect, x));
                        }
                    }
                    let t = lay::hit(&l, x, y);
                    let mut g = d.inner.lock().unwrap();
                    g.hover = t;
                    g.last_inside = Instant::now();
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            if let Some(d) = &d {
                if d.inner.lock().unwrap().open >= 0.5 {
                    let (x, y) = lparam_xy(lp);
                    let l = layout_for(d, hwnd);
                    if let Some(i) = lay::hit(&l, x, y) {
                        let it = &l.items[i];
                        if it.action == Action::Volume && it.enabled {
                            d.inner.lock().unwrap().drag = true;
                            let _ = SetCapture(hwnd);
                            set_volume(d, lay::slider_value(it.rect, x));
                        }
                    }
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if let Some(d) = &d {
                let (x, y) = lparam_xy(lp);
                let was_drag = std::mem::replace(&mut d.inner.lock().unwrap().drag, false);
                if was_drag {
                    let _ = ReleaseCapture();
                    save_volume(d);
                } else if d.inner.lock().unwrap().open < 0.5 {
                    // Klick auf die Kapsel: Panel öffnen
                    d.pinned.store(true, Ordering::SeqCst);
                    d.inner.lock().unwrap().last_inside = Instant::now();
                } else {
                    let l = layout_for(d, hwnd);
                    if let Some(i) = lay::hit(&l, x, y) {
                        let it = &l.items[i];
                        if it.enabled {
                            activate(d, it.action, i);
                        }
                    }
                }
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            if let Some(d) = &d {
                if d.inner.lock().unwrap().open >= 0.5 && d.info.shared.primary && d.info.shared.audio_available {
                    let delta = ((wp.0 >> 16) & 0xFFFF) as i16 as i32;
                    let cur = if d.info.shared.muted.load(Ordering::Relaxed) { 0 } else { d.info.shared.volume.load(Ordering::Relaxed) };
                    set_volume(d, lay::wheel_volume(cur, delta));
                    save_volume(d);
                }
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            // Rechtsklick: Panel wieder einklappen
            if let Some(d) = &d {
                d.pinned.store(false, Ordering::SeqCst);
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if let Some(d) = &d {
                tick(hwnd, d);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

fn lerp(a: i32, b: i32, t: f32) -> i32 {
    (a as f32 + (b - a) as f32 * t).round() as i32
}

/// Ein Animationsschritt (≈ 16 ms): Größe, Position, Deckkraft, Pegel; automatisches Einklappen.
unsafe fn tick(hwnd: HWND, d: &Dash) {
    if d.stop.load(Ordering::SeqCst) || d.info.shared.stopped() {
        let _ = DestroyWindow(hwnd);
        return;
    }
    let video = HWND(d.info.video as *mut _);
    let mut vr = RECT::default();
    if !IsWindow(Some(video)).as_bool() {
        let _ = DestroyWindow(hwnd);
        return;
    }
    if IsIconic(video).as_bool() || !IsWindowVisible(video).as_bool() || GetWindowRect(video, &mut vr).is_err() {
        let _ = ShowWindow(hwnd, SW_HIDE);
        return;
    }
    // Nur zeigen, wenn schon Bild da war (sonst steht dort die Start-Animation).
    if d.info.shared.last_frame_ms.load(Ordering::Relaxed) == 0 {
        let _ = ShowWindow(hwnd, SW_HIDE);
        return;
    }
    let s = scale_of(hwnd);
    let px = |v: f32| (v * s).round() as i32;

    let mut cur = POINT::default();
    let _ = GetCursorPos(&mut cur);
    let mut wr = RECT::default();
    let _ = GetWindowRect(hwnd, &mut wr);
    let inside = cur.x >= wr.left && cur.x < wr.right && cur.y >= wr.top && cur.y < wr.bottom && IsWindowVisible(hwnd).as_bool();

    let (open, newly_open, newly_closed) = {
        let mut g = d.inner.lock().unwrap();
        if inside {
            g.last_inside = Instant::now();
        } else {
            g.capsule_hover = false;
            g.hover = None;
        }
        // Automatisch einklappen, wenn die Maus das Panel länger verlassen hat (nicht beim Regler-Ziehen)
        if d.pinned.load(Ordering::SeqCst) && !g.drag && !inside && g.last_inside.elapsed() > Duration::from_millis(3500) {
            d.pinned.store(false, Ordering::SeqCst);
        }
        let target = if d.pinned.load(Ordering::SeqCst) { 1.0 } else { 0.0 };
        g.open += (target - g.open) * 0.22;
        if (g.open - target).abs() < 0.004 {
            g.open = target;
        }
        let sh = &d.info.shared;
        let (ml, ol) = (sh.mic_level.load(Ordering::Relaxed) as f32 / 1000.0, sh.out_level.load(Ordering::Relaxed) as f32 / 1000.0);
        g.ml = if ml > g.ml { ml } else { g.ml * 0.88 };
        g.ol = if ol > g.ol { ol } else { g.ol * 0.88 };
        g.flash.retain(|(_, at)| at.elapsed() < Duration::from_millis(400));
        let newly = g.open > 0.5 && !g.announced_open;
        let newly_closed = g.open < 0.2 && g.announced_open;
        if g.open < 0.2 {
            g.announced_open = false;
            g.pend = (d.info.fps, d.info.bitrate_mbps, d.info.height);
        }
        if newly {
            g.announced_open = true;
        }
        (g.open, newly, newly_closed)
    };
    if newly_open {
        // Maus nicht mehr gefangen, damit man klicken kann.
        let _ = d.info.proxy.send_event(UserEvent::Dash(DashAction::Opened));
    }

    if newly_closed {
        // Immersiv: Maus wieder fangen
        let _ = d.info.proxy.send_event(UserEvent::Dash(DashAction::Closed));
    }

    // Geometrie: Kapsel ↔ Panel
    let vw = vr.right - vr.left;
    let (pw, ph) = (px(160.0), px(28.0));
    let (gw, gh) = if open > 0.01 {
        let l = lay::build(&view(d), vw, s);
        (l.w, l.h)
    } else {
        (pw, ph)
    };
    let e = ease_out_cubic(open);
    let w = lerp(pw, gw, e);
    let h = lerp(ph, gh, e);
    let x = vr.left + (vw - w) / 2;
    let y = vr.top + if (vr.bottom - vr.top) > px(300.0) { px(10.0) } else { 2 };
    let _ = SetWindowPos(hwnd, None, x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOZORDER);
    let rgn = CreateRoundRectRgn(0, 0, w + 1, h + 1, px(18.0), px(18.0));
    SetWindowRgn(hwnd, Some(rgn), false);
    // Kapsel dezent, Panel gut lesbar
    let alpha = (170.0 + 78.0 * e) as u8;
    let _ = SetLayeredWindowAttributes(hwnd, rgb((0, 0, 0)), alpha, LWA_ALPHA);
    let _ = InvalidateRect(Some(hwnd), None, false);
}

unsafe fn run(d: Arc<Dash>) {
    *DASH.lock().unwrap() = Some(d.clone());
    let Ok(hinst) = GetModuleHandleW(None) else { return };
    let class = w!("ZenviewDashboard");
    let wc = WNDCLASSW {
        lpfnWndProc: Some(wndproc),
        hInstance: hinst.into(),
        lpszClassName: class,
        hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
        ..Default::default()
    };
    RegisterClassW(&wc);
    let owner = HWND(d.info.video as *mut _);
    let Ok(hwnd) = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, class, w!("Zenview Dashboard"), WS_POPUP, 0, 0, 160, 28, Some(owner), None, Some(hinst.into()), None) else {
        return;
    };
    let _ = SetLayeredWindowAttributes(hwnd, rgb((0, 0, 0)), 0, LWA_ALPHA);
    SetTimer(Some(hwnd), 1, 16, None);
    let mut msg = MSG::default();
    while GetMessageW(&mut msg, None, 0, 0).as_bool() {
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    *DASH.lock().unwrap() = None;
    let _ = UnregisterClassW(class, Some(hinst.into()));
}
