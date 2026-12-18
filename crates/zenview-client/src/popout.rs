//! Start-Animation: Eine farbige Karte „blopt“ an der Stelle des Mauszeigers auf, wächst auf Fenstergröße,
//! zeigt „Verbinde …“ mit pulsierenden Punkten und blendet aus, sobald das echte Fenster sein erstes Bild hat.
//!
//! Rein kosmetisch: eigenes, durchklickbares GDI-Fenster (kein Einfluss auf Video/Eingaben). Geht etwas schief,
//! läuft der Stream trotzdem normal weiter.

use crate::gdi::*;
use zenview_proto::theme::{self, TEXT};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

const GROW_MS: f32 = 320.0;
const FADE_MS: f32 = 240.0;
const ABORT_MS: f32 = 200.0;

const PHASE_LOADING: u8 = 0;
const PHASE_FINISH: u8 = 1;
const PHASE_ABORT: u8 = 2;

struct Ctl {
    phase: AtomicU8,
    label: String,
    target: RECT,
    origin: POINT,
    t0: Instant,
    /// Zeitpunkt des Phasenwechsels (ms seit t0)
    phase_at: Mutex<f32>,
}

static CTL: Mutex<Option<Arc<Ctl>>> = Mutex::new(None);

pub struct Popout {
    ctl: Option<Arc<Ctl>>,
}

impl Popout {
    /// Startet die Animation. `target` = grobe Zielfläche in Bildschirmpixeln (l, t, r, b).
    pub fn start(label: String, target: (i32, i32, i32, i32)) -> Popout {
        let mut origin = POINT::default();
        unsafe {
            if GetCursorPos(&mut origin).is_err() {
                origin = POINT { x: (target.0 + target.2) / 2, y: (target.1 + target.3) / 2 };
            }
        }
        let ctl = Arc::new(Ctl {
            phase: AtomicU8::new(PHASE_LOADING),
            label,
            target: RECT { left: target.0, top: target.1, right: target.2, bottom: target.3 },
            origin,
            t0: Instant::now(),
            phase_at: Mutex::new(0.0),
        });
        let c2 = ctl.clone();
        let ok = std::thread::Builder::new().name("popout".into()).spawn(move || unsafe { run(c2) }).is_ok();
        Popout { ctl: ok.then_some(ctl) }
    }

    fn set_phase(&self, p: u8) {
        if let Some(c) = &self.ctl {
            if c.phase.load(Ordering::SeqCst) == PHASE_LOADING {
                *c.phase_at.lock().unwrap() = c.t0.elapsed().as_secs_f32() * 1000.0;
                c.phase.store(p, Ordering::SeqCst);
            }
        }
    }

    /// Das echte Fenster ist bereit: Karte blendet aus.
    pub fn finish(&self) {
        self.set_phase(PHASE_FINISH);
    }

    /// Verbindung fehlgeschlagen: Karte schrumpft zurück.
    pub fn abort(&self) {
        self.set_phase(PHASE_ABORT);
    }
}


fn lerp(a: i32, b: i32, t: f32) -> i32 {
    (a as f32 + (b - a) as f32 * t).round() as i32
}

/// Aktuelles Rechteck und Deckkraft (0..255) zum Zeitpunkt `ms`.
fn frame_state(c: &Ctl, ms: f32) -> (RECT, u8, bool) {
    let small = RECT { left: c.origin.x - 40, top: c.origin.y - 26, right: c.origin.x + 40, bottom: c.origin.y + 26 };
    let t = c.target;
    let mix_rect = |a: &RECT, b: &RECT, k: f32| RECT { left: lerp(a.left, b.left, k), top: lerp(a.top, b.top, k), right: lerp(a.right, b.right, k), bottom: lerp(a.bottom, b.bottom, k) };
    let phase = c.phase.load(Ordering::SeqCst);
    let at = *c.phase_at.lock().unwrap();
    match phase {
        PHASE_LOADING => {
            let k = ease_out_back(ms / GROW_MS);
            let alpha = (ms / 90.0).clamp(0.0, 1.0) * 255.0;
            // Nach dem Wachsen leicht „atmen“.
            let pulse = if ms > GROW_MS { ((ms - GROW_MS) / 380.0).sin() * 6.0 } else { 0.0 };
            (mix_rect(&small, &t, k.max(0.0)), (alpha - pulse.abs()).clamp(0.0, 255.0) as u8, false)
        }
        PHASE_FINISH => {
            let k = ((ms - at) / FADE_MS).clamp(0.0, 1.0);
            let grow = ease_out_cubic(k) * 0.025; // dehnt sich beim Verschwinden leicht
            let (w, h) = ((t.right - t.left) as f32, (t.bottom - t.top) as f32);
            let r = RECT { left: t.left - (w * grow) as i32, top: t.top - (h * grow) as i32, right: t.right + (w * grow) as i32, bottom: t.bottom + (h * grow) as i32 };
            (r, ((1.0 - k) * 255.0) as u8, k >= 1.0)
        }
        _ => {
            let k = ((ms - at) / ABORT_MS).clamp(0.0, 1.0);
            (mix_rect(&t, &small, ease_out_cubic(k)), ((1.0 - k) * 255.0) as u8, k >= 1.0)
        }
    }
}

unsafe fn paint(hwnd: HWND, c: &Ctl, ms: f32) {
    buffered(hwnd, |hdc, rc| {
        let (w, h) = (rc.right, rc.bottom);
        // ruhiger, fast schwarzer Verlauf mit einem Hauch Violett
        let mut y = 0;
        while y < h {
            let band = RECT { left: 0, top: y, right: w, bottom: (y + 6).min(h) };
            fill_rect(hdc, &band, mix(theme::surface(), theme::bg(), y as f32 / h.max(1) as f32));
            y += 6;
        }
        let s = (h as f32 / 560.0).clamp(0.5, 1.3);
        let (cx, cy) = (w / 2, h / 2);
        let loading = c.phase.load(Ordering::SeqCst) == PHASE_LOADING;

        // Kleines Logo: Bildschirm-Umriss in Violett mit Wiedergabe-Dreieck
        let (lw, lh) = ((56.0 * s) as i32, (38.0 * s) as i32);
        let logo = RECT { left: cx - lw / 2, top: cy - lh / 2 - (28.0 * s) as i32, right: cx + lw / 2, bottom: cy + lh / 2 - (28.0 * s) as i32 };
        fill_round(hdc, &logo, theme::accent(), (10.0 * s) as i32);
        let inner = RECT { left: logo.left + 2, top: logo.top + 2, right: logo.right - 2, bottom: logo.bottom - 2 };
        fill_round(hdc, &inner, theme::card(), (9.0 * s) as i32);
        let (tx, ty, tr) = ((logo.left + logo.right) / 2, (logo.top + logo.bottom) / 2, (8.0 * s) as i32);
        let tri = [POINT { x: tx - tr / 2, y: ty - tr }, POINT { x: tx - tr / 2, y: ty + tr }, POINT { x: tx + tr, y: ty }];
        let br = CreateSolidBrush(rgb(mix(TEXT, theme::accent(), 0.3)));
        let old_b = SelectObject(hdc, br.into());
        let old_p = SelectObject(hdc, GetStockObject(NULL_PEN));
        let _ = Polygon(hdc, &tri);
        SelectObject(hdc, old_p);
        SelectObject(hdc, old_b);
        let _ = DeleteObject(br.into());

        // Text
        let f1 = font((22.0 * s) as i32, 600, w!("Segoe UI"));
        let f2 = font((15.0 * s) as i32, 400, w!("Segoe UI"));
        let old = SelectObject(hdc, f1.into());
        let mut r1 = RECT { left: 0, top: logo.bottom + (18.0 * s) as i32, right: w, bottom: logo.bottom + (18.0 * s) as i32 + (34.0 * s) as i32 };
        text(hdc, &c.label, &mut r1, TEXT, DT_CENTER | DT_END_ELLIPSIS);
        SelectObject(hdc, f2.into());
        let dots = ((ms / 280.0) as usize) % 4;
        let sub = if loading { format!("Verbinde{}", ".".repeat(dots)) } else { "Verbunden".to_string() };
        let mut r2 = RECT { left: 0, top: r1.bottom, right: w, bottom: r1.bottom + (26.0 * s) as i32 };
        text(hdc, &sub, &mut r2, theme::muted(), DT_CENTER);
        SelectObject(hdc, old);
        let _ = DeleteObject(f1.into());
        let _ = DeleteObject(f2.into());
    });
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            let ctl = CTL.lock().unwrap().clone();
            if let Some(c) = ctl {
                paint(hwnd, &c, c.t0.elapsed().as_secs_f32() * 1000.0);
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_TIMER => {
            let ctl = CTL.lock().unwrap().clone();
            let Some(c) = ctl else {
                let _ = DestroyWindow(hwnd);
                return LRESULT(0);
            };
            let ms = c.t0.elapsed().as_secs_f32() * 1000.0;
            let (r, alpha, done) = frame_state(&c, ms);
            if done || ms > 25_000.0 {
                let _ = DestroyWindow(hwnd);
                return LRESULT(0);
            }
            let (w, h) = ((r.right - r.left).max(2), (r.bottom - r.top).max(2));
            let rad = ((28.0 * (h as f32 / 560.0).clamp(0.4, 1.2)) as i32).max(10);
            let rgn = CreateRoundRectRgn(0, 0, w + 1, h + 1, rad * 2, rad * 2);
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), r.left, r.top, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
            SetWindowRgn(hwnd, Some(rgn), false);
            let _ = SetLayeredWindowAttributes(hwnd, rgb((0, 0, 0)), alpha, LWA_ALPHA);
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe fn run(ctl: Arc<Ctl>) {
    *CTL.lock().unwrap() = Some(ctl.clone());
    let Ok(hinst) = GetModuleHandleW(None) else { return };
    let class = w!("ZenviewPopout");
    let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: hinst.into(), lpszClassName: class, ..Default::default() };
    RegisterClassW(&wc);
    let o = ctl.origin;
    let Ok(hwnd) = CreateWindowExW(
        WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
        class,
        w!("Zenview"),
        WS_POPUP,
        o.x - 40,
        o.y - 26,
        80,
        52,
        None,
        None,
        Some(hinst.into()),
        None,
    ) else {
        return;
    };
    let _ = SetLayeredWindowAttributes(hwnd, rgb((0, 0, 0)), 0, LWA_ALPHA);
    SetTimer(Some(hwnd), 1, 16, None);
    let mut msg = MSG::default();
    while GetMessageW(&mut msg, None, 0, 0).as_bool() {
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    *CTL.lock().unwrap() = None;
    let _ = UnregisterClassW(class, Some(hinst.into()));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctl() -> Ctl {
        Ctl {
            phase: AtomicU8::new(PHASE_LOADING),
            label: "x".into(),
            target: RECT { left: 100, top: 100, right: 900, bottom: 600 },
            origin: POINT { x: 50, y: 50 },
            t0: Instant::now(),
            phase_at: Mutex::new(0.0),
        }
    }

    #[test]
    fn grows_from_cursor_to_target_then_fades() {
        let c = ctl();
        let (r0, a0, done0) = frame_state(&c, 0.0);
        assert_eq!((r0.right - r0.left, r0.bottom - r0.top), (80, 52));
        assert_eq!(a0, 0);
        assert!(!done0);
        let (r1, a1, _) = frame_state(&c, GROW_MS);
        assert_eq!((r1.left, r1.top, r1.right, r1.bottom), (100, 100, 900, 600));
        assert!(a1 > 240);
        // Fertig melden → blendet aus und endet
        *c.phase_at.lock().unwrap() = 1000.0;
        c.phase.store(PHASE_FINISH, Ordering::SeqCst);
        let (_, mid, d_mid) = frame_state(&c, 1000.0 + FADE_MS / 2.0);
        assert!(mid > 0 && mid < 255 && !d_mid);
        let (_, end, d_end) = frame_state(&c, 1000.0 + FADE_MS + 1.0);
        assert_eq!(end, 0);
        assert!(d_end);
    }

    #[test]
    fn abort_shrinks_back() {
        let c = ctl();
        *c.phase_at.lock().unwrap() = 500.0;
        c.phase.store(PHASE_ABORT, Ordering::SeqCst);
        let (r, a, done) = frame_state(&c, 500.0 + ABORT_MS + 5.0);
        assert_eq!((r.right - r.left, r.bottom - r.top), (80, 52));
        assert_eq!(a, 0);
        assert!(done);
    }
}
