//! Text in der System-Zwischenablage. Einträge, die ein Programm als geheim markiert hat
//! (Passwortmanager), werden nie gelesen.

use std::sync::Mutex;
use std::time::Duration;
use zenview_proto::clipboard::{for_this_system, normalize, ClipSync, MAX_TEXT};
use zenview_proto::control::ClipPart;

#[cfg(windows)]
mod imp {
    use windows::core::w;
    use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
    use windows::Win32::System::DataExchange::*;
    use windows::Win32::System::Memory::*;

    const CF_UNICODETEXT: u32 = 13;

    struct Open;
    impl Open {
        /// Andere Programme halten die Zwischenablage manchmal kurz offen → ein paar Versuche.
        fn new() -> Option<Open> {
            for _ in 0..10 {
                if unsafe { OpenClipboard(None) }.is_ok() {
                    return Some(Open);
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            None
        }
    }
    impl Drop for Open {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseClipboard();
            }
        }
    }

    pub fn seq() -> u64 {
        unsafe { GetClipboardSequenceNumber() as u64 }
    }

    pub fn text(max: usize) -> Option<String> {
        let _o = Open::new()?;
        unsafe {
            for secret in [w!("ExcludeClipboardContentFromMonitorProcessing"), w!("Clipboard Viewer Ignore")] {
                let f = RegisterClipboardFormatW(secret);
                if f != 0 && IsClipboardFormatAvailable(f).is_ok() {
                    return None;
                }
            }
            let h = GetClipboardData(CF_UNICODETEXT).ok()?;
            let g = HGLOBAL(h.0);
            let units = GlobalSize(g) / 2;
            if units == 0 || units > max * 2 {
                return None;
            }
            let p = GlobalLock(g) as *const u16;
            if p.is_null() {
                return None;
            }
            let s = std::slice::from_raw_parts(p, units);
            let end = s.iter().position(|c| *c == 0).unwrap_or(units);
            let out = String::from_utf16_lossy(&s[..end]);
            let _ = GlobalUnlock(g);
            Some(out)
        }
    }

    pub fn set(text: &str) -> bool {
        let Some(_o) = Open::new() else { return false };
        let w: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            if EmptyClipboard().is_err() {
                return false;
            }
            let Ok(g) = GlobalAlloc(GMEM_MOVEABLE, w.len() * 2) else { return false };
            let p = GlobalLock(g) as *mut u16;
            if p.is_null() {
                let _ = GlobalFree(Some(g));
                return false;
            }
            std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
            let _ = GlobalUnlock(g);
            if SetClipboardData(CF_UNICODETEXT, Some(HANDLE(g.0))).is_err() {
                let _ = GlobalFree(Some(g)); // nur bei Fehler: sonst gehört der Speicher jetzt Windows
                return false;
            }
        }
        true
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use objc2::rc::autoreleasepool;
    use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
    use objc2_foundation::{ns_string, NSString};

    pub fn seq() -> u64 {
        autoreleasepool(|_| NSPasteboard::generalPasteboard().changeCount() as u64)
    }

    pub fn text(max: usize) -> Option<String> {
        autoreleasepool(|_| {
            let pb = NSPasteboard::generalPasteboard();
            // Vereinbarung von Passwortmanagern, siehe nspasteboard.org
            if let Some(types) = pb.types() {
                for secret in [ns_string!("org.nspasteboard.ConcealedType"), ns_string!("org.nspasteboard.TransientType")] {
                    if types.containsObject(secret) {
                        return None;
                    }
                }
            }
            let s = pb.stringForType(unsafe { NSPasteboardTypeString })?;
            (s.len() <= max).then(|| s.to_string())
        })
    }

    pub fn set(text: &str) -> bool {
        autoreleasepool(|_| {
            let pb = NSPasteboard::generalPasteboard();
            pb.clearContents();
            pb.setString_forType(&NSString::from_str(text), unsafe { NSPasteboardTypeString })
        })
    }
}

/// Ohne System-Zwischenablage (Linux, nur für Tests): ein Text im Speicher.
#[cfg(not(any(windows, target_os = "macos")))]
mod imp {
    use std::sync::Mutex;
    static MEM: Mutex<(u64, Option<String>)> = Mutex::new((0, None));

    pub fn seq() -> u64 {
        MEM.lock().unwrap().0
    }
    pub fn text(max: usize) -> Option<String> {
        MEM.lock().unwrap().1.clone().filter(|t| t.len() <= max)
    }
    pub fn set(text: &str) -> bool {
        let mut m = MEM.lock().unwrap();
        m.0 += 1;
        m.1 = Some(text.to_string());
        true
    }
}

/// Aktueller Text (mit LF-Zeilenenden) oder `None` (leer, kein Text, zu groß, als geheim markiert).
pub fn text() -> Option<String> {
    imp::text(MAX_TEXT).map(|t| normalize(&t)).filter(|t| !t.is_empty())
}

pub fn set_text(t: &str) -> bool {
    let ok = imp::set(&for_this_system(t));
    if !ok {
        log::warn!("Zwischenablage konnte nicht gesetzt werden");
    }
    ok
}

/// Beobachtet die Zwischenablage, bis `stop` wahr wird oder `send` scheitert. Was schon vor dem Start darin lag,
/// wird nicht gesendet. `active`: nur dann senden (Client: solange sein Fenster im Vordergrund ist).
pub fn watch(sync: &Mutex<ClipSync>, stop: &dyn Fn() -> bool, active: &dyn Fn() -> bool, send: &mut dyn FnMut(ClipPart) -> bool) {
    let mut seen = imp::seq(); // nur der Zähler: der alte Inhalt wird nicht einmal gelesen
    while !stop() {
        std::thread::sleep(Duration::from_millis(200));
        let now = imp::seq();
        if now == seen || !active() {
            continue;
        }
        seen = now;
        let Some(t) = text() else { continue };
        let parts = sync.lock().unwrap().local(&t);
        for p in parts {
            if !send(p) {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Läuft auf Windows und macOS (CI) gegen die echte Zwischenablage.
    #[test]
    fn roundtrip_and_watch() {
        let before = imp::seq();
        assert!(set_text("Zenview-Test: äöü €\nzweite Zeile"));
        assert_ne!(imp::seq(), before);
        assert_eq!(text().as_deref(), Some("Zenview-Test: äöü €\nzweite Zeile"));

        let sync = Mutex::new(ClipSync::default());
        let got = Mutex::new(Vec::new());
        let start = std::time::Instant::now();
        std::thread::scope(|s| {
            s.spawn(|| {
                watch(&sync, &|| start.elapsed() > Duration::from_secs(2), &|| true, &mut |p| {
                    got.lock().unwrap().push(String::from_utf8(p.data).unwrap());
                    true
                })
            });
            std::thread::sleep(Duration::from_millis(500));
            set_text("neu kopiert");
        });
        assert_eq!(*got.lock().unwrap(), vec!["neu kopiert".to_string()], "nur Neues, genau einmal");
    }
}
