//! Immersiv am Mac: Systemkürzel (Cmd+Tab, Cmd+Leertaste, Mission Control …) gehen an das Stream-Fenster statt an
//! diesen Mac. Dafür gibt es keine öffentliche Schnittstelle ohne Sondererlaubnis; wie SDL (und damit viele Spiele)
//! nutzen wir den Schalter des Fenstersystems, der sie nur ausschaltet, solange wir es wollen. Fehlt er in einer
//! künftigen macOS-Version, bleibt alles andere funktionsfähig.

use std::sync::atomic::{AtomicBool, Ordering};

/// Gleiche Form wie unter Windows; hier kommen die Tasten aber ganz normal über das Fenster an.
#[derive(Clone, Copy, Debug)]
pub struct HookKey {
    pub scancode: u16,
    pub extended: bool,
    pub down: bool,
}

static ON: AtomicBool = AtomicBool::new(false);

extern "C" {
    fn dlsym(handle: *mut std::ffi::c_void, name: *const std::ffi::c_char) -> *mut std::ffi::c_void;
}
const RTLD_DEFAULT: *mut std::ffi::c_void = -2isize as *mut _;

fn set_mode(mode: i32) -> Result<(), String> {
    unsafe {
        let conn = dlsym(RTLD_DEFAULT, c"_CGSDefaultConnection".as_ptr());
        let set = dlsym(RTLD_DEFAULT, c"CGSSetGlobalHotKeyOperatingMode".as_ptr());
        if conn.is_null() || set.is_null() {
            return Err("diese macOS-Version bietet das nicht an".into());
        }
        let conn: extern "C" fn() -> i32 = std::mem::transmute(conn);
        let set: extern "C" fn(i32, i32) -> i32 = std::mem::transmute(set);
        match set(conn(), mode) {
            0 => Ok(()),
            e => Err(format!("Fehler {e}")),
        }
    }
}

pub fn is_installed() -> bool {
    ON.load(Ordering::SeqCst)
}

pub fn install(_sink: impl Fn(HookKey) + Send + 'static) -> Result<(), String> {
    ON.store(true, Ordering::SeqCst); // auch bei Misserfolg: nicht bei jedem Fokuswechsel erneut versuchen
    set_mode(1)
}

pub fn uninstall() {
    if ON.swap(false, Ordering::SeqCst) {
        let _ = set_mode(0);
    }
}
