//! Dashboard im Stream: oben mittig im Fenster sitzt eine kleine Statuskapsel („● 60 fps · 12 ms“).
//! Fährt man mit der Maus darauf (oder drückt Strg+Alt+D), klappt sie weich zu einem Panel auf:
//! Bild, Ton, Mikrofon, Steuerung, Monitore, Vollbild, Trennen – jeweils mit Zustand und Klick zum Umschalten.
//!
//! Eigenes GDI-Fenster (kein Fokusklau, Tastatur geht weiter an den Host). Rein Oberfläche: alles Wirken
//! läuft über `Shared` (Schalter) bzw. Ereignisse an das Hauptfenster.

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
use windows::Win32::UI::WindowsAndMessaging::*;
use winit::event_loop::EventLoopProxy;

const BG: Rgb = (22, 24, 42);
const CARD: Rgb = (38, 42, 72);
const CARD_HOT: Rgb = (54, 60, 100);
const TEXT: Rgb = (238, 241, 255);
const MUTED: Rgb = (140, 148, 184);
const GREEN: Rgb = (74, 222, 128);
const AMBER: Rgb = (251, 191, 36);
const RED: Rgb = (248, 90, 112);
const VIOLET: Rgb = (140, 112, 255);
const TEAL: Rgb = (45, 212, 191);

pub struct DashInfo {
    pub shared: Arc<Shared>,
    pub proxy: EventLoopProxy<UserEvent>,
    pub video: isize,
    pub host: String,
    /// (Index, Name) aller Host-Monitore
    pub monitors: Vec<(u8, String)>,
    pub current: u8,
}

struct Dash {
    info: DashInfo,
    pinned: AtomicBool,
    stop: AtomicBool,
    inner: Mutex<Inner>,
}

struct Inner {
    /// 0 = Kapsel, 1 = ganz geöffnet (weich nachgeführt)
    open: f32,
    leave_at: Option<Instant>,
    hover: Option<usize>,
    flash: Vec<(usize, Instant)>,
    /// Weich nachgeführte Zustandsfarben je Kachel (0 = aus, 1 = an)
    tint: [f32; TILE_COUNT],
    ml: f32,
    ol: f32,
    announced_open: bool,
    last_paint: Instant,
}

static DASH: Mutex<Option<Arc<Dash>>> = Mutex::new(None);

pub struct Dashboard {
    d: Arc<Dash>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Dashboard {
    pub fn start(info: DashInfo) -> Dashboard {
        let d = Arc::new(Dash {
            info,
            pinned: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            inner: Mutex::new(Inner { open: 0.0, leave_at: None, hover: None, flash: Vec::new(), tint: [0.0; TILE_COUNT], ml: 0.0, ol: 0.0, announced_open: false, last_paint: Instant::now() }),
        });
        let d2 = d.clone();
        let thread = std::thread::Builder::new().name("dashboard".into()).spawn(move || unsafe { run(d2) }).ok();
        Dashboard { d, thread }
    }

    /// Strg+Alt+D: Panel fest öffnen bzw. wieder einklappen.
    pub fn toggle_pin(&self) {
        let p = !self.d.pinned.load(Ordering::SeqCst);
        self.d.pinned.store(p, Ordering::SeqCst);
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
// Aufbau der Kacheln

const TILE_COUNT: usize = 8;
const T_VIDEO: usize = 0;
const T_SOUND: usize = 1;
const T_MIC: usize = 2;
const T_CAM: usize = 3;
const T_INPUT: usize = 4;
const T_MONS: usize = 5;
const T_FULL: usize = 6;
const T_QUIT: usize = 7;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Info,
    On,
    Off,
    Disabled,
    Danger,
}

struct Tile {
    icon: &'static str,
    title: String,
    sub: String,
    kind: Kind,
    /// 0..1: Pegelanzeige (Ton/Mikro) oder < 0 = keine
    level: f32,
    dots: Vec<bool>,
}

fn tiles(d: &Dash) -> Vec<Tile> {
    let sh = &d.info.shared;
    let st = sh.stats.lock().unwrap().clone();
    let live = sh.live();
    let (lat_kind, lat_txt) = if !live {
        (Kind::Off, "wartet …".to_string())
    } else if st.total_ms() < 40.0 {
        (Kind::On, format!("{:.0} ms · sehr flott", st.total_ms()))
    } else if st.total_ms() < 90.0 {
        (Kind::On, format!("{:.0} ms · gut", st.total_ms()))
    } else {
        (Kind::Danger, format!("{:.0} ms · zäh", st.total_ms()))
    };
    let mut v = Vec::new();
    v.push(Tile { icon: "🖥", title: if live { format!("{:.0} fps", st.fps) } else { "Bild".into() }, sub: format!("{lat_txt}"), kind: lat_kind, level: -1.0, dots: vec![] });

    // Ton
    if !sh.primary {
        v.push(Tile { icon: "🔈", title: "Ton".into(), sub: "im Hauptfenster".into(), kind: Kind::Disabled, level: -1.0, dots: vec![] });
    } else if !sh.audio_available {
        v.push(Tile { icon: "🔈", title: "Ton".into(), sub: "nicht verfügbar".into(), kind: Kind::Disabled, level: -1.0, dots: vec![] });
    } else if sh.muted.load(Ordering::Relaxed) {
        v.push(Tile { icon: "🔇", title: "Ton".into(), sub: "stumm".into(), kind: Kind::Off, level: -1.0, dots: vec![] });
    } else {
        v.push(Tile { icon: "🔊", title: "Ton".into(), sub: format!("{} %", sh.volume.load(Ordering::Relaxed)), kind: Kind::On, level: sh.out_level.load(Ordering::Relaxed) as f32 / 1000.0, dots: vec![] });
    }

    // Mikro
    let merr = sh.mic_error.lock().unwrap().clone();
    if !sh.primary {
        v.push(Tile { icon: "🎤", title: "Mikro".into(), sub: "im Hauptfenster".into(), kind: Kind::Disabled, level: -1.0, dots: vec![] });
    } else if !sh.mic_available {
        v.push(Tile { icon: "🎤", title: "Mikro".into(), sub: "Host nicht bereit".into(), kind: Kind::Disabled, level: -1.0, dots: vec![] });
    } else if sh.mic_on.load(Ordering::Relaxed) {
        v.push(Tile { icon: "🎤", title: "Mikro".into(), sub: "sendet".into(), kind: Kind::On, level: sh.mic_level.load(Ordering::Relaxed) as f32 / 1000.0, dots: vec![] });
    } else {
        v.push(Tile { icon: "🎤", title: "Mikro".into(), sub: if merr.is_empty() { "aus".into() } else { merr }, kind: Kind::Off, level: -1.0, dots: vec![] });
    }

    // Kamera
    let cerr = sh.cam_error.lock().unwrap().clone();
    if !sh.primary {
        v.push(Tile { icon: "📷", title: "Kamera".into(), sub: "im Hauptfenster".into(), kind: Kind::Disabled, level: -1.0, dots: vec![] });
    } else if !sh.cam_available {
        v.push(Tile { icon: "📷", title: "Kamera".into(), sub: "Host nicht bereit".into(), kind: Kind::Disabled, level: -1.0, dots: vec![] });
    } else if sh.cam_on.load(Ordering::Relaxed) {
        let fps = sh.cam_fps.load(Ordering::Relaxed);
        v.push(Tile { icon: "📷", title: "Kamera".into(), sub: if fps > 0 { format!("sendet · {fps} fps") } else { "startet …".into() }, kind: Kind::On, level: -1.0, dots: vec![] });
    } else {
        v.push(Tile { icon: "📷", title: "Kamera".into(), sub: if cerr.is_empty() { "aus".into() } else { cerr }, kind: Kind::Off, level: -1.0, dots: vec![] });
    }

    // Steuerung
    if sh.input_on.load(Ordering::Relaxed) {
        v.push(Tile { icon: "🖱", title: "Steuern".into(), sub: "Maus & Tasten".into(), kind: Kind::On, level: -1.0, dots: vec![] });
    } else {
        v.push(Tile { icon: "👁", title: "Zuschauen".into(), sub: "keine Eingaben".into(), kind: Kind::Off, level: -1.0, dots: vec![] });
    }

    // Monitore
    let open: Vec<bool> = d.info.monitors.iter().map(|(i, _)| *i == d.info.current || registry::is_open(&d.info.host, *i)).collect();
    let n_open = open.iter().filter(|x| **x).count();
    let all = n_open == open.len();
    v.push(Tile {
        icon: "🪟",
        title: "Monitore".into(),
        sub: if all { format!("alle {} offen", open.len()) } else { format!("{n_open}/{} offen · öffnen", open.len()) },
        kind: if all { Kind::On } else { Kind::Off },
        level: -1.0,
        dots: open,
    });
    v.push(Tile { icon: "⛶", title: "Vollbild".into(), sub: "Strg+Alt+F".into(), kind: Kind::Off, level: -1.0, dots: vec![] });
    v.push(Tile { icon: "⏻", title: "Trennen".into(), sub: "dieses Fenster".into(), kind: Kind::Danger, level: -1.0, dots: vec![] });
    v
}

/// Spalten/Zeilen für `n` Kacheln bei Breite `w` (reine Rechnung, getestet).
pub fn grid(w: i32, n: usize, tile_min: i32, gap: i32) -> (usize, usize) {
    let max_cols = (((w + gap) / (tile_min + gap)).max(1) as usize).min(n);
    // Zeilen zuerst, dann gleichmäßig verteilen (8 Kacheln → 4×2 statt 7+1)
    let rows = n.div_ceil(max_cols);
    (n.div_ceil(rows), rows)
}

struct Geo {
    w: i32,
    h: i32,
    head: RECT,
    tiles: Vec<RECT>,
    foot: RECT,
}

fn geometry(video_w: i32, s: f32) -> Geo {
    let px = |v: f32| (v * s).round() as i32;
    let w = (video_w - px(24.0)).clamp(px(300.0), px(800.0));
    let pad = px(14.0);
    let gap = px(8.0);
    let (cols, rows) = grid(w - 2 * pad, TILE_COUNT, px(92.0), gap);
    let th = px(82.0);
    let tw = (w - 2 * pad - gap * (cols as i32 - 1)) / cols as i32;
    let head_h = px(34.0);
    let foot_h = px(28.0);
    let h = pad + head_h + rows as i32 * th + (rows as i32 - 1) * gap + px(8.0) + foot_h;
    let head = RECT { left: pad, top: pad, right: w - pad, bottom: pad + head_h };
    let mut tiles = Vec::new();
    for i in 0..TILE_COUNT {
        let (c, r) = ((i % cols) as i32, (i / cols) as i32);
        let left = pad + c * (tw + gap);
        let top = head.bottom + r * (th + gap);
        tiles.push(RECT { left, top, right: left + tw, bottom: top + th });
    }
    let foot = RECT { left: pad, top: h - foot_h - px(4.0), right: w - pad, bottom: h - px(4.0) };
    Geo { w, h, head, tiles, foot }
}

// ---------------------------------------------------------------------------
// Zeichnen

unsafe fn paint(hwnd: HWND, d: &Dash) {
    let s = scale_of(hwnd);
    let px = |v: f32| (v * s).round() as i32;
    let (open, hover, flash, tint, announced) = {
        let g = d.inner.lock().unwrap();
        (g.open, g.hover, g.flash.clone(), g.tint, g.announced_open)
    };
    let _ = announced;
    let tl = if open >= 0.55 { tiles(d) } else { Vec::new() };
    let sh = &d.info.shared;
    let st = sh.stats.lock().unwrap().clone();
    let live = sh.live();

    buffered(hwnd, |hdc, rc| {
        let (w, h) = (rc.right, rc.bottom);
        fill_round(hdc, rc, mix(BG, VIOLET, 0.35), px(20.0));
        let inner = RECT { left: 1, top: 1, right: w - 1, bottom: h - 1 };
        fill_round(hdc, &inner, BG, px(19.0));

        let f_title = font(px(15.0), 700, w!("Segoe UI"));
        let f_small = font(px(12.0), 400, w!("Segoe UI"));
        let f_icon = font(px(24.0), 400, w!("Segoe UI Emoji"));
        let f_pill = font(px(14.0), 600, w!("Segoe UI"));
        let old = SelectObject(hdc, f_pill.into());

        if open < 0.55 {
            // Kapsel
            let a = 1.0 - open / 0.55;
            let cy = h / 2;
            let dot = if live { GREEN } else { AMBER };
            fill_circle(hdc, px(18.0), cy, px(5.0), mix(BG, dot, a.max(0.3)));
            let label = if live { format!("{:.0} fps · {:.0} ms", st.fps, st.total_ms()) } else { "verbinde …".to_string() };
            let mut r = RECT { left: px(32.0), top: 0, right: w - px(26.0), bottom: h };
            text(hdc, &label, &mut r, mix(BG, TEXT, a), DT_LEFT | DT_END_ELLIPSIS);
            let mut r = RECT { left: w - px(28.0), top: 0, right: w - px(8.0), bottom: h };
            text(hdc, "▾", &mut r, mix(BG, MUTED, a), DT_CENTER);
        } else {
            let a = ((open - 0.55) / 0.45).clamp(0.0, 1.0);
            let geo = geometry(w + px(24.0), s);
            // Kopfzeile
            let dot = if live { GREEN } else { AMBER };
            fill_circle(hdc, geo.head.left + px(8.0), (geo.head.top + geo.head.bottom) / 2, px(5.0), dot);
            SelectObject(hdc, f_title.into());
            let head_txt = if live { format!("Verbunden mit {}", d.info.host) } else { format!("Warte auf Bild von {} …", d.info.host) };
            let mut r = RECT { left: geo.head.left + px(22.0), top: geo.head.top, right: geo.head.right - px(150.0), bottom: geo.head.bottom };
            text(hdc, &head_txt, &mut r, mix(BG, TEXT, a), DT_LEFT | DT_END_ELLIPSIS);
            SelectObject(hdc, f_small.into());
            let via = format!("{}  ·  {:.1} Mbit/s", if sh.via_link { "Zenview-Netz" } else { "Direkt" }, st.mbps);
            let mut r = RECT { left: geo.head.right - px(260.0), top: geo.head.top, right: geo.head.right, bottom: geo.head.bottom };
            text(hdc, &via, &mut r, mix(BG, MUTED, a), DT_RIGHT);

            for (i, t) in tl.iter().enumerate() {
                let Some(rc) = geo.tiles.get(i) else { continue };
                // Einblend-Staffelung: Kacheln erscheinen nacheinander
                let delay = i as f32 * 0.07;
                let ka = ((a - delay) / (1.0 - delay * 0.7)).clamp(0.0, 1.0);
                if ka <= 0.0 {
                    continue;
                }
                let lift = ((1.0 - ease_out_cubic(ka)) * px(10.0) as f32) as i32;
                let r = RECT { left: rc.left, top: rc.top + lift, right: rc.right, bottom: rc.bottom + lift };
                let is_hover = hover == Some(i) && t.kind != Kind::Disabled && t.kind != Kind::Info;
                let flashed = flash.iter().any(|(fi, at)| *fi == i && at.elapsed() < Duration::from_millis(180));
                let accent = match t.kind {
                    Kind::Danger => RED,
                    Kind::Disabled => MUTED,
                    _ => mix(MUTED, if i == T_VIDEO { TEAL } else { GREEN }, tint[i]),
                };
                let base = if flashed { mix(CARD_HOT, accent, 0.45) } else if is_hover { CARD_HOT } else { CARD };
                fill_round(hdc, &r, mix(BG, base, ka), px(14.0));
                if matches!(t.kind, Kind::On) || t.kind == Kind::Danger {
                    // dezenter Zustandsstrich am unteren Rand
                    let bar = RECT { left: r.left + px(14.0), top: r.bottom - px(5.0), right: r.right - px(14.0), bottom: r.bottom - px(3.0) };
                    fill_round(hdc, &bar, mix(base, accent, ka * if t.kind == Kind::Danger { 0.55 } else { tint[i] }), px(2.0));
                }
                // Icon
                SelectObject(hdc, f_icon.into());
                let mut ri = RECT { left: r.left + px(10.0), top: r.top + px(4.0), right: r.left + px(46.0), bottom: r.top + px(40.0) };
                text(hdc, t.icon, &mut ri, mix(BG, if t.kind == Kind::Disabled { MUTED } else { accent }, ka), DT_CENTER);
                // Monitor-Punkte
                if !t.dots.is_empty() {
                    let mut x = r.right - px(12.0);
                    for on in t.dots.iter().rev() {
                        fill_circle(hdc, x - px(4.0), r.top + px(22.0), px(4.0), mix(base, if *on { GREEN } else { MUTED }, ka));
                        x -= px(13.0);
                    }
                }
                // Pegel
                if t.level >= 0.0 {
                    let bw = r.right - r.left - px(24.0) - px(36.0);
                    let track = RECT { left: r.right - px(12.0) - bw, top: r.top + px(20.0), right: r.right - px(12.0), bottom: r.top + px(26.0) };
                    fill_round(hdc, &track, mix(base, BG, 0.6), px(3.0));
                    let fillw = (bw as f32 * (if i == T_SOUND { d.inner.lock().unwrap().ol } else { d.inner.lock().unwrap().ml }).clamp(0.0, 1.0)) as i32;
                    if fillw > px(4.0) {
                        let f = RECT { left: track.left, top: track.top, right: track.left + fillw, bottom: track.bottom };
                        fill_round(hdc, &f, mix(GREEN, AMBER, ((fillw as f32 / bw as f32) - 0.7).max(0.0) * 3.0), px(3.0));
                    }
                }
                SelectObject(hdc, f_title.into());
                let mut rt = RECT { left: r.left + px(12.0), top: r.top + px(40.0), right: r.right - px(8.0), bottom: r.top + px(60.0) };
                text(hdc, &t.title, &mut rt, mix(BG, if t.kind == Kind::Disabled { MUTED } else { TEXT }, ka), DT_LEFT | DT_END_ELLIPSIS);
                SelectObject(hdc, f_small.into());
                let mut rs = RECT { left: r.left + px(12.0), top: r.top + px(58.0), right: r.right - px(8.0), bottom: r.top + px(76.0) };
                text(hdc, &t.sub, &mut rs, mix(BG, MUTED, ka), DT_LEFT | DT_END_ELLIPSIS);
            }

            // Fußzeile: Hinweis des Hosts oder Tastenkürzel
            SelectObject(hdc, f_small.into());
            let note = sh.note.clone();
            let (foot, col) = if hover == Some(T_MIC) && !sh.mic_available && !note.is_empty() {
                (format!("Mikrofon: {note}"), AMBER)
            } else if hover == Some(T_CAM) && !sh.cam_available && note.contains("Kamera") {
                let part = note.split("; ").find(|p| p.contains("Kamera")).unwrap_or(&note).to_string();
                (part, AMBER)
            } else {
                ("Strg+Alt + M Maus · F Vollbild · D Dashboard · S Ton · K Mikro · V Kamera · 1…9 Monitor · Q Trennen".to_string(), MUTED)
            };
            let mut r = geo.foot;
            text(hdc, &foot, &mut r, mix(BG, col, a), DT_LEFT | DT_END_ELLIPSIS);
        }

        SelectObject(hdc, old);
        let _ = DeleteObject(f_title.into());
        let _ = DeleteObject(f_small.into());
        let _ = DeleteObject(f_icon.into());
        let _ = DeleteObject(f_pill.into());
    });
}

// ---------------------------------------------------------------------------
// Klicks

fn tile_at(d: &Dash, hwnd: HWND, x: i32, y: i32) -> Option<usize> {
    let s = scale_of(hwnd);
    let mut rc = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut rc);
    }
    let geo = geometry(rc.right + (24.0 * s) as i32, s);
    if d.inner.lock().unwrap().open < 0.9 {
        return None;
    }
    geo.tiles.iter().position(|t| contains(t, x, y))
}

fn activate(d: &Dash, i: usize) {
    let sh = &d.info.shared;
    match i {
        T_SOUND if sh.primary && sh.audio_available => {
            let m = !sh.muted.load(Ordering::SeqCst);
            sh.muted.store(m, Ordering::SeqCst);
        }
        T_MIC if sh.primary && sh.mic_available => {
            let on = !sh.mic_on.load(Ordering::SeqCst);
            sh.mic_error.lock().unwrap().clear();
            sh.mic_on.store(on, Ordering::SeqCst);
        }
        T_CAM if sh.primary && sh.cam_available => {
            let on = !sh.cam_on.load(Ordering::SeqCst);
            sh.cam_error.lock().unwrap().clear();
            sh.cam_on.store(on, Ordering::SeqCst);
        }
        T_INPUT => {
            let on = !sh.input_on.load(Ordering::SeqCst);
            sh.input_on.store(on, Ordering::SeqCst);
            let _ = d.info.proxy.send_event(UserEvent::Dash(DashAction::InputChanged));
        }
        T_MONS => {
            let _ = d.info.proxy.send_event(UserEvent::Dash(DashAction::OpenAll));
        }
        T_FULL => {
            let _ = d.info.proxy.send_event(UserEvent::Dash(DashAction::Fullscreen));
        }
        T_QUIT => {
            let _ = d.info.proxy.send_event(UserEvent::Dash(DashAction::Disconnect));
        }
        _ => return,
    }
    d.inner.lock().unwrap().flash.push((i, Instant::now()));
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
                let (x, y) = ((lp.0 & 0xFFFF) as i16 as i32, ((lp.0 >> 16) & 0xFFFF) as i16 as i32);
                let t = tile_at(d, hwnd, x, y);
                let mut g = d.inner.lock().unwrap();
                if g.hover != t {
                    g.hover = t;
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if let Some(d) = &d {
                let (x, y) = ((lp.0 & 0xFFFF) as i16 as i32, ((lp.0 >> 16) & 0xFFFF) as i16 as i32);
                if let Some(i) = tile_at(d, hwnd, x, y) {
                    activate(d, i);
                } else if d.inner.lock().unwrap().open < 0.5 {
                    // Klick auf die Kapsel: fest öffnen
                    d.pinned.store(true, Ordering::SeqCst);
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

/// Ein Animationsschritt (≈ 16 ms): Position, Größe, Deckkraft, Zustandsfarben.
unsafe fn tick(hwnd: HWND, d: &Dash) {
    if d.stop.load(Ordering::SeqCst) || d.info.shared.stopped() {
        let _ = DestroyWindow(hwnd);
        return;
    }
    let video = HWND(d.info.video as *mut _);
    let mut vr = RECT::default();
    if IsWindow(Some(video)).as_bool() == false {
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

    let (open, newly_open, fullscreen_hide) = {
        let mut g = d.inner.lock().unwrap();
        let pinned = d.pinned.load(Ordering::SeqCst);
        let want_open = pinned || inside || g.leave_at.map(|t| t.elapsed() < Duration::from_millis(900)).unwrap_or(false);
        if inside {
            g.leave_at = Some(Instant::now());
        }
        let target = if want_open { 1.0 } else { 0.0 };
        // weich nachführen (kritisch gedämpft, ~180 ms)
        let k = 0.22;
        g.open += (target - g.open) * k;
        if (g.open - target).abs() < 0.004 {
            g.open = target;
        }
        // Zustandsfarben
        let sh = &d.info.shared;
        let goal = [
            if sh.live() { 1.0 } else { 0.0 },
            if sh.audio_available && !sh.muted.load(Ordering::Relaxed) { 1.0 } else { 0.0 },
            if sh.mic_on.load(Ordering::Relaxed) { 1.0 } else { 0.0 },
            if sh.cam_on.load(Ordering::Relaxed) { 1.0 } else { 0.0 },
            if sh.input_on.load(Ordering::Relaxed) { 1.0 } else { 0.0 },
            0.0,
            0.0,
            0.0,
        ];
        debug_assert_eq!(goal.len(), TILE_COUNT);
        for i in 0..TILE_COUNT {
            g.tint[i] += (goal[i] - g.tint[i]) * 0.2;
        }
        // Pegel: schnell hoch, langsam runter
        let (ml, ol) = (sh.mic_level.load(Ordering::Relaxed) as f32 / 1000.0, sh.out_level.load(Ordering::Relaxed) as f32 / 1000.0);
        g.ml = if ml > g.ml { ml } else { g.ml * 0.88 };
        g.ol = if ol > g.ol { ol } else { g.ol * 0.88 };
        g.flash.retain(|(_, at)| at.elapsed() < Duration::from_millis(400));
        let newly = g.open > 0.5 && !g.announced_open;
        if g.open < 0.2 {
            g.announced_open = false;
        }
        if newly {
            g.announced_open = true;
        }
        (g.open, newly, false)
    };
    let _ = fullscreen_hide;
    if newly_open {
        // Maus nicht mehr gefangen, damit man klicken kann.
        let _ = d.info.proxy.send_event(UserEvent::Dash(DashAction::Opened));
    }

    // Geometrie: Kapsel ↔ Panel
    let vw = vr.right - vr.left;
    let geo = geometry(vw, s);
    let (pw, ph) = (px(168.0), px(30.0));
    let e = ease_out_cubic(open);
    let w = lerp(pw, geo.w, e);
    let h = lerp(ph, geo.h, e);
    let x = vr.left + (vw - w) / 2;
    let y = vr.top + if (vr.bottom - vr.top) > px(300.0) { px(10.0) } else { 2 };
    let _ = SetWindowPos(hwnd, None, x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOZORDER);
    let rgn = CreateRoundRectRgn(0, 0, w + 1, h + 1, px(20.0), px(20.0));
    SetWindowRgn(hwnd, Some(rgn), false);
    // Kapsel dezent, Panel kräftig; ganz sanft ein-/ausblenden
    let alpha = (150.0 + 100.0 * e) as u8;
    let _ = SetLayeredWindowAttributes(hwnd, rgb((0, 0, 0)), alpha, LWA_ALPHA);
    let _ = InvalidateRect(Some(hwnd), None, false);
    d.inner.lock().unwrap().last_paint = Instant::now();
}

fn lerp(a: i32, b: i32, t: f32) -> i32 {
    (a as f32 + (b - a) as f32 * t).round() as i32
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
    let Ok(hwnd) = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, class, w!("Zenview Dashboard"), WS_POPUP, 0, 0, 168, 30, Some(owner), None, Some(hinst.into()), None) else {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_wraps_when_narrow() {
        assert_eq!(grid(800, 7, 92, 8), (7, 1));
        let (c, r) = grid(400, 7, 92, 8);
        assert!(c < 7 && c * r >= 7, "{c}x{r}");
        assert_eq!(grid(50, 7, 92, 8), (1, 7));
        // 8 Kacheln: nie 7+1 – gleichmäßig 4×2
        assert_eq!(grid(772, 8, 92, 8), (4, 2));
        assert_eq!(grid(1400, 8, 92, 8), (8, 1));
    }

    #[test]
    fn geometry_has_a_rect_for_every_tile_inside_the_panel() {
        for vw in [420, 700, 1280, 2500] {
            let g = geometry(vw, 1.0);
            assert_eq!(g.tiles.len(), TILE_COUNT);
            for t in &g.tiles {
                assert!(t.left >= 0 && t.right <= g.w && t.top >= g.head.bottom && t.bottom <= g.foot.top + 4, "{vw}: {t:?} in {}x{}", g.w, g.h);
            }
        }
    }
}
