//! Sichtbarer Hinweis am Host, solange eine Verbindung besteht (nicht schließbar,
//! nur über „Trennen“ beendbar).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

static STOP: AtomicBool = AtomicBool::new(false);
static DISCONNECT: AtomicBool = AtomicBool::new(false);

pub struct Banner {
    thread: Option<JoinHandle<()>>,
    pub disconnect_requested: Arc<AtomicBool>,
}

impl Banner {
    pub fn show(text: String) -> Banner {
        STOP.store(false, Ordering::SeqCst);
        DISCONNECT.store(false, Ordering::SeqCst);
        let flag = Arc::new(AtomicBool::new(false));
        let f2 = flag.clone();
        let thread = std::thread::Builder::new()
            .name("banner".into())
            .spawn(move || unsafe { run(text, f2) })
            .ok();
        Banner { thread, disconnect_requested: flag }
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

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND if (wp.0 & 0xFFFF) == 1 => {
            DISCONNECT.store(true, Ordering::SeqCst);
            LRESULT(0)
        }
        WM_TIMER => {
            if STOP.load(Ordering::SeqCst) {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_CLOSE => LRESULT(0), // Banner lässt sich nicht wegklicken
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe fn run(text: String, flag: Arc<AtomicBool>) {
    let hinst = match GetModuleHandleW(None) {
        Ok(h) => h,
        Err(_) => return,
    };
    let class = w!("ZenviewBanner");
    let wc = WNDCLASSW {
        lpfnWndProc: Some(wndproc),
        hInstance: hinst.into(),
        lpszClassName: class,
        hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH((windows::Win32::Graphics::Gdi::COLOR_WINDOW.0 + 1) as isize as *mut _),
        hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
        ..Default::default()
    };
    RegisterClassW(&wc);

    let (w_px, h_px) = (460, 56);
    let screen_w = GetSystemMetrics(SM_CXSCREEN);
    let wtext: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let hwnd = match CreateWindowExW(
        WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
        class,
        PCWSTR(wtext.as_ptr()),
        WS_POPUP | WS_BORDER | WS_VISIBLE,
        (screen_w - w_px) / 2,
        8,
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
    let _ = CreateWindowExW(
        Default::default(),
        w!("STATIC"),
        PCWSTR(wtext.as_ptr()),
        WS_CHILD | WS_VISIBLE,
        12,
        18,
        w_px - 130,
        24,
        Some(hwnd),
        None,
        Some(hinst.into()),
        None,
    );
    let _ = CreateWindowExW(
        Default::default(),
        w!("BUTTON"),
        w!("Trennen"),
        WS_CHILD | WS_VISIBLE | WINDOW_STYLE(BS_PUSHBUTTON as u32),
        w_px - 110,
        12,
        96,
        30,
        Some(hwnd),
        Some(HMENU(std::ptr::dangling_mut())),
        Some(hinst.into()),
        None,
    );
    SetTimer(Some(hwnd), 1, 100, None);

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
