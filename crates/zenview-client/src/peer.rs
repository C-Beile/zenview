//! Kleine prozessübergreifende Verbindung zwischen den Monitor-Fenstern desselben Hosts:
//! jedes Fenster veröffentlicht sein Fensterhandle und einen Zähler in einem benannten Speicherbereich;
//! will ein anderes Fenster die Maus übergeben, holt es das Fenster nach vorn und erhöht den Zähler.
//! (Benannte Speicherbereiche im eigenen Benutzerbereich – keine Administratorrechte nötig.)

use crate::registry::name_for;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, INVALID_HANDLE_VALUE};
use windows::Win32::System::Memory::*;
use windows::Win32::UI::WindowsAndMessaging::{IsWindow, SetForegroundWindow, ShowWindow, SW_RESTORE, IsIconic};

#[repr(C)]
struct Block {
    hwnd: AtomicU64,
    take: AtomicU32,
}

/// Eigener Bereich dieses Fensters.
pub struct Slot {
    handle: HANDLE,
    view: *mut Block,
    seen: u32,
}
unsafe impl Send for Slot {}

impl Drop for Slot {
    fn drop(&mut self) {
        unsafe {
            let _ = UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: self.view as *mut _ });
            let _ = CloseHandle(self.handle);
        }
    }
}

impl Slot {
    /// Legt den Bereich an und trägt das Fensterhandle ein.
    pub fn publish(host: &str, monitor: u8, hwnd: isize) -> Option<Slot> {
        let n = name_for("ho", host, monitor);
        unsafe {
            let handle = CreateFileMappingW(INVALID_HANDLE_VALUE, None, PAGE_READWRITE, 0, std::mem::size_of::<Block>() as u32, PCWSTR(n.as_ptr())).ok()?;
            let view = MapViewOfFile(handle, FILE_MAP_ALL_ACCESS, 0, 0, std::mem::size_of::<Block>());
            if view.Value.is_null() {
                let _ = CloseHandle(handle);
                return None;
            }
            let b = view.Value as *mut Block;
            (*b).hwnd.store(hwnd as u64, Ordering::SeqCst);
            let seen = (*b).take.load(Ordering::SeqCst);
            Some(Slot { handle, view: b, seen })
        }
    }

    /// Hat ein anderes Fenster die Maus an uns übergeben? (einmalig pro Übergabe wahr)
    pub fn taken(&mut self) -> bool {
        let t = unsafe { (*self.view).take.load(Ordering::SeqCst) };
        if t != self.seen {
            self.seen = t;
            true
        } else {
            false
        }
    }
}

/// Übergibt die Maus an das Fenster von `monitor`: bringt es nach vorn und löst dort die Übernahme aus.
/// `false`, wenn es kein solches Fenster gibt.
pub fn hand_to(host: &str, monitor: u8) -> bool {
    let n = name_for("ho", host, monitor);
    unsafe {
        let Ok(handle) = OpenFileMappingW(FILE_MAP_ALL_ACCESS.0, false, PCWSTR(n.as_ptr())) else { return false };
        let view = MapViewOfFile(handle, FILE_MAP_ALL_ACCESS, 0, 0, std::mem::size_of::<Block>());
        let mut ok = false;
        if !view.Value.is_null() {
            let b = view.Value as *mut Block;
            let hwnd = HWND((*b).hwnd.load(Ordering::SeqCst) as *mut _);
            if !hwnd.0.is_null() && IsWindow(Some(hwnd)).as_bool() {
                if IsIconic(hwnd).as_bool() {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                }
                let _ = SetForegroundWindow(hwnd);
                (*b).take.fetch_add(1, Ordering::SeqCst);
                ok = true;
            }
            let _ = UnmapViewOfFile(view);
        }
        let _ = CloseHandle(handle);
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_roundtrip_between_two_handles() {
        let host = format!("peer-test-{}", std::process::id());
        let mut slot = Slot::publish(&host, 1, 0).expect("Bereich anlegen");
        assert!(!slot.taken());
        // ohne gültiges Fenster (hwnd 0) wird nicht übergeben
        assert!(!hand_to(&host, 1));
        assert!(!hand_to(&host, 2), "unbekannter Monitor");
        assert!(!slot.taken());
    }
}
