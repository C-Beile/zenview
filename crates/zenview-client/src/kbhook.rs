//! Windows-Tastatur-Hook für den Immersiv-Modus (WH_KEYBOARD_LL).
//!
//! Läuft nur, solange das Stream-Fenster den Fokus hat und Immersiv an ist. Er verschluckt
//! Windows-Taste, Alt+Tab, Alt+Esc, Strg+Esc und Alt+F4 (siehe `immersive::Filter`) und gibt sie
//! stattdessen an den Host weiter. Er braucht keine Adminrechte; der Rückruf läuft im
//! Nachrichtenfluss des Fenster-Threads und tut nur das Nötigste (Zeitlimit von Windows: ~300 ms).

use crate::immersive::Filter;
use std::sync::Mutex;
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL};
use windows::Win32::UI::WindowsAndMessaging::{CallNextHookEx, SetWindowsHookExW, UnhookWindowsHookEx, HHOOK, KBDLLHOOKSTRUCT, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP};

/// Eine abgefangene Taste, so wie sie an den Host geschickt wird.
#[derive(Clone, Copy, Debug)]
pub struct HookKey {
    pub scancode: u16,
    pub extended: bool,
    pub down: bool,
}

type Sink = Box<dyn Fn(HookKey) + Send>;

struct State {
    hook: isize,
    filter: Filter,
    sink: Sink,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

const LLKHF_EXTENDED: u32 = 0x01;
const LLKHF_INJECTED: u32 = 0x10;
const LLKHF_ALTDOWN: u32 = 0x20;

unsafe extern "system" fn proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let k = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        // Selbst eingespeiste Tasten (z. B. andere Programme) nie anfassen.
        if k.flags.0 & LLKHF_INJECTED == 0 {
            let msg = wparam.0 as u32;
            let down = matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN);
            let up = matches!(msg, WM_KEYUP | WM_SYSKEYUP);
            if down || up {
                let alt = k.flags.0 & LLKHF_ALTDOWN != 0;
                let ctrl = unsafe { GetAsyncKeyState(VK_CONTROL.0 as i32) } as u16 & 0x8000 != 0;
                // try_lock: nie blockieren, sonst friert die ganze Tastatur ein.
                if let Ok(mut g) = STATE.try_lock() {
                    if let Some(st) = g.as_mut() {
                        if st.filter.decide(k.vkCode, down, alt, ctrl) {
                            (st.sink)(HookKey { scancode: (k.scanCode & 0xFF) as u16, extended: k.flags.0 & LLKHF_EXTENDED != 0, down });
                            return LRESULT(1);
                        }
                    }
                }
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

pub fn is_installed() -> bool {
    STATE.lock().map(|g| g.is_some()).unwrap_or(false)
}

/// Hook einschalten (idempotent). `sink` bekommt jede abgefangene Taste.
pub fn install(sink: impl Fn(HookKey) + Send + 'static) -> Result<(), String> {
    let mut g = STATE.lock().map_err(|_| "Hook-Zustand gesperrt".to_string())?;
    if g.is_some() {
        return Ok(());
    }
    let module = unsafe { GetModuleHandleW(None) }.map_err(|e| e.to_string())?;
    let hook = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(proc), Some(module.into()), 0) }.map_err(|e| e.to_string())?;
    *g = Some(State { hook: hook.0 as isize, filter: Filter::default(), sink: Box::new(sink) });
    Ok(())
}

/// Hook ausschalten (idempotent).
pub fn uninstall() {
    if let Ok(mut g) = STATE.lock() {
        if let Some(st) = g.take() {
            unsafe {
                let _ = UnhookWindowsHookEx(HHOOK(st.hook as *mut _));
            }
        }
    }
}
