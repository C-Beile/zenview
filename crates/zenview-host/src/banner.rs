//! Sichtbare Leiste am Host, solange eine Verbindung besteht. Immer im Vordergrund, nicht
//! schließbar, per Maus verschiebbar und in der Größe änderbar. Selbst gezeichnet (GDI),
//! damit Text sauber gekürzt wird und das Aussehen zur App passt.
//!
//! Bedienung: „Eingaben sperren“ (Gast sieht weiter zu, darf aber nichts mehr steuern)
//! und „Trennen“ (beendet die Sitzung sofort).

use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::Instant;
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::WindowsAndMessaging::*;

static STOP: AtomicBool = AtomicBool::new(false);
static DISCONNECT: AtomicBool = AtomicBool::new(false);
static INPUT_BLOCKED: AtomicBool = AtomicBool::new(false);
/// 0 = nichts, 1 = „Eingaben“-Schalter, 2 = „Trennen“
static HOVER: AtomicI32 = AtomicI32::new(0);
static WHO: Mutex<String> = Mutex::new(String::new());
static START: Mutex<Option<Instant>> = Mutex::new(None);
static _ONCE: OnceLock<()> = OnceLock::new();

const WM_MOUSELEAVE: u32 = 0x02A3;

type Rgb = (u8, u8, u8);
const BG: Rgb = (24, 28, 48);
const BORDER: Rgb = (94, 234, 190);
const TEXT: Rgb = (236, 240, 255);
const GREEN: Rgb = (74, 222, 128);
const RED: Rgb = (244, 90, 110);
const RED_HOVER: Rgb = (255, 120, 138);
const AMBER: Rgb = (251, 191, 36);
const BTN: Rgb = (52, 60, 96);
const BTN_HOVER: Rgb = (74, 84, 130);

pub struct Banner {
    thread: Option<JoinHandle<()>>,
    pub disconnect_requested: Arc<AtomicBool>,
}

impl Banner {
    /// `who` = „Freund (Gerät)“.
    pub fn show(who: String) -> Banner {
        STOP.store(false, Ordering::SeqCst);
        DISCONNECT.store(false, Ordering::SeqCst);
        INPUT_BLOCKED.store(false, Ordering::SeqCst);
        HOVER.store(0, Ordering::SeqCst);
        *WHO.lock().unwrap() = who;
        *START.lock().unwrap() = Some(Instant::now());
        let flag = Arc::new(AtomicBool::new(false));
        let f2 = flag.clone();
        let thread = std::thread::Builder::new().name("banner".into()).spawn(move || unsafe { run(f2) }).ok();
        Banner { thread, disconnect_requested: flag }
    }

    /// Hat der Host „Eingaben sperren“ gedrückt?
    pub fn input_blocked(&self) -> bool {
        INPUT_BLOCKED.load(Ordering::Relaxed)
    }
}

impl Drop for Banner {
    fn drop(&mut self) {
        STOP.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn rgb(c: Rgb) -> COLORREF {
    COLORREF(c.0 as u32 | (c.1 as u32) << 8 | (c.2 as u32) << 16)
}

fn scale_of(hwnd: HWND) -> f32 {
    let d = unsafe { GetDpiForWindow(hwnd) };
    if d == 0 {
        1.0
    } else {
        d as f32 / 96.0
    }
}

/// Aufteilung der Leiste: (Eingaben-Schalter, Trennen-Knopf, Text darf lang sein)
fn layout(w: i32, h: i32, s: f32) -> (RECT, RECT, bool) {
    let px = |v: f32| (v * s).round() as i32;
    let bh = (h - px(16.0)).clamp(px(22.0), px(34.0));
    let top = (h - bh) / 2;
    let disc_w = px(92.0);
    let wide = w >= px(520.0);
    let inp_w = if wide { px(150.0) } else { px(104.0) };
    let disc = RECT { left: w - px(10.0) - disc_w, top, right: w - px(10.0), bottom: top + bh };
    let inp = RECT { left: disc.left - px(8.0) - inp_w, top, right: disc.left - px(8.0), bottom: top + bh };
    (inp, disc, wide)
}

fn contains(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

unsafe fn fill_round(hdc: HDC, r: &RECT, c: Rgb, radius: i32) {
    let brush = CreateSolidBrush(rgb(c));
    let old_b = SelectObject(hdc, brush.into());
    let old_p = SelectObject(hdc, GetStockObject(NULL_PEN));
    let _ = RoundRect(hdc, r.left, r.top, r.right + 1, r.bottom + 1, radius, radius);
    SelectObject(hdc, old_p);
    SelectObject(hdc, old_b);
    let _ = DeleteObject(brush.into());
}

unsafe fn text(hdc: HDC, s: &str, r: &mut RECT, c: Rgb, flags: DRAW_TEXT_FORMAT) {
    SetTextColor(hdc, rgb(c));
    let mut v: Vec<u16> = s.encode_utf16().collect();
    DrawTextW(hdc, &mut v, r, flags | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX);
}

unsafe fn paint(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
    if w <= 0 || h <= 0 {
        let _ = EndPaint(hwnd, &ps);
        return;
    }
    let s = scale_of(hwnd);
    let px = |v: f32| (v * s).round() as i32;

    let mem = CreateCompatibleDC(Some(hdc));
    let bmp = CreateCompatibleBitmap(hdc, w, h);
    let old = SelectObject(mem, bmp.into());
    SetBkMode(mem, TRANSPARENT);

    // Rahmen + Hintergrund
    fill_round(mem, &rc, BORDER, px(18.0));
    let inner = RECT { left: rc.left + px(2.0), top: rc.top + px(2.0), right: rc.right - px(2.0), bottom: rc.bottom - px(2.0) };
    fill_round(mem, &inner, BG, px(16.0));

    let font = CreateFontW(-px(15.0), 0, 0, 0, 600, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, w!("Segoe UI"));
    let old_font = SelectObject(mem, font.into());

    let (inp, disc, wide) = layout(w, h, s);
    let hover = HOVER.load(Ordering::Relaxed);
    let blocked = INPUT_BLOCKED.load(Ordering::Relaxed);

    // Statuspunkt + Text
    let dot = px(10.0);
    let cy = h / 2;
    let dot_rect = RECT { left: px(16.0), top: cy - dot / 2, right: px(16.0) + dot, bottom: cy + dot / 2 };
    fill_round(mem, &dot_rect, if blocked { AMBER } else { GREEN }, dot);
    let who = WHO.lock().unwrap().clone();
    let secs = START.lock().unwrap().map(|t| t.elapsed().as_secs()).unwrap_or(0);
    let label = if wide { format!("{who} steuert diesen PC  ·  {}:{:02}", secs / 60, secs % 60) } else { who };
    let mut tr = RECT { left: dot_rect.right + px(10.0), top: 0, right: inp.left - px(10.0), bottom: h };
    if tr.right > tr.left {
        text(mem, &label, &mut tr, TEXT, DT_LEFT | DT_END_ELLIPSIS);
    }

    // Knöpfe
    fill_round(mem, &inp, if hover == 1 { BTN_HOVER } else { BTN }, px(12.0));
    let mut r = inp;
    let l = if blocked {
        if wide { "Eingaben: gesperrt" } else { "gesperrt" }
    } else if wide {
        "Eingaben sperren"
    } else {
        "Sperren"
    };
    text(mem, l, &mut r, if blocked { AMBER } else { TEXT }, DT_CENTER);
    fill_round(mem, &disc, if hover == 2 { RED_HOVER } else { RED }, px(12.0));
    let mut r = disc;
    text(mem, "Trennen", &mut r, (255, 255, 255), DT_CENTER);

    SelectObject(mem, old_font);
    let _ = DeleteObject(font.into());
    let _ = BitBlt(hdc, 0, 0, w, h, Some(mem), 0, 0, SRCCOPY);
    SelectObject(mem, old);
    let _ = DeleteObject(bmp.into());
    let _ = DeleteDC(mem);
    let _ = EndPaint(hwnd, &ps);
}

fn lo(lp: LPARAM) -> i32 {
    (lp.0 & 0xFFFF) as i16 as i32
}
fn hi(lp: LPARAM) -> i32 {
    ((lp.0 >> 16) & 0xFFFF) as i16 as i32
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        // Rahmen komplett selbst zeichnen: Client-Bereich = ganzes Fenster.
        WM_NCCALCSIZE if wp.0 != 0 => LRESULT(0),
        WM_GETMINMAXINFO => {
            let s = scale_of(hwnd);
            let mmi = lp.0 as *mut MINMAXINFO;
            (*mmi).ptMinTrackSize = POINT { x: (250.0 * s) as i32, y: (44.0 * s) as i32 };
            (*mmi).ptMaxTrackSize = POINT { x: (1400.0 * s) as i32, y: (90.0 * s) as i32 };
            LRESULT(0)
        }
        WM_SIZE => {
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let r = (18.0 * scale_of(hwnd)) as i32;
            let rgn = CreateRoundRectRgn(0, 0, rc.right + 1, rc.bottom + 1, r, r);
            SetWindowRgn(hwnd, Some(rgn), true);
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_NCHITTEST => {
            let mut p = POINT { x: lo(lp), y: hi(lp) };
            let _ = ScreenToClient(hwnd, &mut p);
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let s = scale_of(hwnd);
            let edge = (7.0 * s) as i32;
            let (l, r, t, b) = (p.x < edge, p.x >= rc.right - edge, p.y < edge, p.y >= rc.bottom - edge);
            let code = match (l, r, t, b) {
                (true, _, true, _) => HTTOPLEFT,
                (_, true, true, _) => HTTOPRIGHT,
                (true, _, _, true) => HTBOTTOMLEFT,
                (_, true, _, true) => HTBOTTOMRIGHT,
                (true, ..) => HTLEFT,
                (_, true, ..) => HTRIGHT,
                (_, _, true, _) => HTTOP,
                (_, _, _, true) => HTBOTTOM,
                _ => {
                    let (inp, disc, _) = layout(rc.right, rc.bottom, s);
                    if contains(&inp, p.x, p.y) || contains(&disc, p.x, p.y) {
                        HTCLIENT
                    } else {
                        HTCAPTION
                    }
                }
            };
            LRESULT(code as isize)
        }
        WM_MOUSEMOVE => {
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let (inp, disc, _) = layout(rc.right, rc.bottom, scale_of(hwnd));
            let (x, y) = (lo(lp), hi(lp));
            let h = if contains(&inp, x, y) {
                1
            } else if contains(&disc, x, y) {
                2
            } else {
                0
            };
            if HOVER.swap(h, Ordering::Relaxed) != h {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            let mut t = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
            let _ = TrackMouseEvent(&mut t);
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            HOVER.store(0, Ordering::Relaxed);
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let (inp, disc, _) = layout(rc.right, rc.bottom, scale_of(hwnd));
            let (x, y) = (lo(lp), hi(lp));
            if contains(&disc, x, y) {
                DISCONNECT.store(true, Ordering::SeqCst);
            } else if contains(&inp, x, y) {
                let b = !INPUT_BLOCKED.load(Ordering::SeqCst);
                INPUT_BLOCKED.store(b, Ordering::SeqCst);
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if STOP.load(Ordering::SeqCst) {
                let _ = DestroyWindow(hwnd);
            } else {
                let _ = InvalidateRect(Some(hwnd), None, false); // Laufzeit aktualisieren
            }
            LRESULT(0)
        }
        WM_CLOSE => LRESULT(0), // Leiste lässt sich nicht wegklicken
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe fn run(flag: Arc<AtomicBool>) {
    let hinst = match GetModuleHandleW(None) {
        Ok(h) => h,
        Err(_) => return,
    };
    let class = w!("ZenviewBanner");
    let wc = WNDCLASSW {
        lpfnWndProc: Some(wndproc),
        hInstance: hinst.into(),
        lpszClassName: class,
        hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
        ..Default::default()
    };
    RegisterClassW(&wc);

    let screen_w = GetSystemMetrics(SM_CXSCREEN);
    let (w_px, h_px) = (560.min(screen_w - 40), 56);
    let hwnd = match CreateWindowExW(
        WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
        class,
        w!("Zenview – Verbindung"),
        WS_POPUP | WS_THICKFRAME | WS_VISIBLE,
        (screen_w - w_px) / 2,
        10,
        w_px,
        h_px,
        None,
        None,
        Some(hinst.into()),
        None,
    ) {
        Ok(h) => h,
        Err(_) => return,
    };
    // Auf hochauflösenden Bildschirmen größer starten.
    let s = scale_of(hwnd);
    if s > 1.01 {
        let _ = SetWindowPos(hwnd, None, 0, 0, (w_px as f32 * s) as i32, (h_px as f32 * s) as i32, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
    SetTimer(Some(hwnd), 1, 500, None);

    let mut msg = MSG::default();
    while GetMessageW(&mut msg, None, 0, 0).as_bool() {
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
        if DISCONNECT.load(Ordering::SeqCst) {
            flag.store(true, Ordering::SeqCst);
        }
    }
    let _ = UnregisterClassW(class, Some(hinst.into()));
}
