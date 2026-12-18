use super::{icon_pixels, Callbacks};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Mutex, OnceLock};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const WM_TRAY: u32 = WM_APP + 1;
const ID_OPEN: usize = 1;
const ID_HOSTING: usize = 2;
const ID_QUIT: usize = 3;

static CALLBACKS: Mutex<Option<Callbacks>> = Mutex::new(None);
static TASKBAR_CREATED: OnceLock<u32> = OnceLock::new();

pub struct Handle {
    hwnd: AtomicIsize,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Handle {
    pub fn stop(&mut self) {
        let h = self.hwnd.load(Ordering::SeqCst);
        if h != 0 {
            unsafe {
                let _ = PostMessageW(Some(HWND(h as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn cb() -> Option<Callbacks> {
    CALLBACKS.lock().ok().and_then(|g| g.clone())
}

fn make_icon() -> Option<HICON> {
    unsafe {
        let px = icon_pixels();
        let color = CreateBitmap(32, 32, 1, 32, Some(px.as_ptr().cast()));
        let mask = CreateBitmap(32, 32, 1, 1, None);
        if color.is_invalid() || mask.is_invalid() {
            return None;
        }
        let info = ICONINFO { fIcon: true.into(), xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
        let icon = CreateIconIndirect(&info).ok();
        let _ = DeleteObject(color.into());
        let _ = DeleteObject(mask.into());
        icon
    }
}

fn nid(hwnd: HWND, icon: HICON) -> NOTIFYICONDATAW {
    let mut d = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: WM_TRAY,
        hIcon: icon,
        ..Default::default()
    };
    let tip: Vec<u16> = "Zenview".encode_utf16().collect();
    d.szTip[..tip.len()].copy_from_slice(&tip);
    d
}

unsafe fn show_menu(hwnd: HWND) {
    let Some(c) = cb() else { return };
    let Ok(menu) = CreatePopupMenu() else { return };
    let _ = AppendMenuW(menu, MF_STRING, ID_OPEN, w!("Zenview öffnen"));
    let flags = if (c.hosting)() { MF_STRING | MF_CHECKED } else { MF_STRING };
    let _ = AppendMenuW(menu, flags, ID_HOSTING, w!("Verbindungen annehmen"));
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    let _ = AppendMenuW(menu, MF_STRING, ID_QUIT, w!("Beenden"));
    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let _ = SetForegroundWindow(hwnd); // sonst schließt das Menü nicht beim Klick daneben
    let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN, pt.x, pt.y, Some(0), hwnd, None).0 as usize;
    let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
    let _ = DestroyMenu(menu);
    match cmd {
        ID_OPEN => (c.open)(),
        ID_HOSTING => (c.set_hosting)(!(c.hosting)()),
        ID_QUIT => (c.quit)(),
        _ => {}
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TRAY => {
            match (lp.0 as u32) & 0xFFFF {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                    if let Some(c) = cb() {
                        (c.open)();
                    }
                }
                WM_RBUTTONUP | WM_CONTEXTMENU => show_menu(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        m if Some(&m) == TASKBAR_CREATED.get() => {
            // Explorer wurde neu gestartet: Symbol wieder anlegen
            if let Some(icon) = make_icon() {
                let d = nid(hwnd, icon);
                let _ = Shell_NotifyIconW(NIM_ADD, &d);
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

pub fn start(callbacks: Callbacks) -> Option<Handle> {
    *CALLBACKS.lock().ok()? = Some(callbacks);
    let (tx, rx) = std::sync::mpsc::channel::<isize>();
    let thread = std::thread::Builder::new()
        .name("tray".into())
        .spawn(move || unsafe {
            let class = w!("ZenviewTrayWindow");
            let hinst: HINSTANCE = GetModuleHandleW(None).map(|m| m.into()).unwrap_or_default();
            let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: hinst, lpszClassName: class, ..Default::default() };
            RegisterClassW(&wc);
            let _ = TASKBAR_CREATED.set(RegisterWindowMessageW(w!("TaskbarCreated")));
            let hwnd = match CreateWindowExW(WINDOW_EX_STYLE(0), class, w!("Zenview"), WINDOW_STYLE(0), 0, 0, 0, 0, None, None, Some(hinst), None) {
                Ok(h) => h,
                Err(e) => {
                    log::error!("Tray: Fenster nicht erstellt: {e}");
                    let _ = tx.send(0);
                    return;
                }
            };
            let Some(icon) = make_icon() else {
                log::error!("Tray: Symbol nicht erstellt");
                let _ = tx.send(0);
                return;
            };
            let d = nid(hwnd, icon);
            if !Shell_NotifyIconW(NIM_ADD, &d).as_bool() {
                log::error!("Tray: Symbol konnte nicht angezeigt werden");
                let _ = DestroyWindow(hwnd);
                let _ = tx.send(0);
                return;
            }
            let _ = tx.send(hwnd.0 as isize);
            let mut m = MSG::default();
            while GetMessageW(&mut m, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
            let _ = Shell_NotifyIconW(NIM_DELETE, &d);
            let _ = DestroyIcon(icon);
        })
        .ok()?;
    let h = rx.recv().ok()?;
    if h == 0 {
        let _ = thread.join();
        return None;
    }
    Some(Handle { hwnd: AtomicIsize::new(h), thread: Some(thread) })
}
