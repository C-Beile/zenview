//! Merkt prozessübergreifend, welche Host-Monitore gerade in einem Fenster geöffnet sind
//! (benannte Windows-Mutexe, verschwinden automatisch, wenn das Fenster/der Prozess endet; ohne Adminrechte).

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows::Win32::System::Threading::{CreateMutexW, OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};

pub(crate) fn name_for(prefix: &str, host: &str, monitor: u8) -> Vec<u16> {
    // FNV-1a über den Host-Namen: kurz und frei von Sonderzeichen.
    let mut h: u64 = 0xcbf29ce484222325;
    for b in host.to_lowercase().bytes() {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    format!("Local\\zenview-{prefix}-{h:016x}-{monitor}\0").encode_utf16().collect()
}

fn name(host: &str, monitor: u8) -> Vec<u16> {
    name_for("win", host, monitor)
}

/// Hält die Belegung eines Monitors, solange das Objekt lebt.
pub struct Claim(HANDLE);
unsafe impl Send for Claim {}

impl Drop for Claim {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// Belegt (host, monitor). `None`, wenn dafür schon ein Fenster offen ist.
pub fn claim(host: &str, monitor: u8) -> Option<Claim> {
    let n = name(host, monitor);
    unsafe {
        let h = CreateMutexW(None, false, PCWSTR(n.as_ptr())).ok()?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(h);
            return None;
        }
        Some(Claim(h))
    }
}

pub fn is_open(host: &str, monitor: u8) -> bool {
    let n = name(host, monitor);
    unsafe {
        match OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, PCWSTR(n.as_ptr())) {
            Ok(h) => {
                let _ = CloseHandle(h);
                true
            }
            Err(_) => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claim_is_exclusive_and_visible() {
        let host = format!("testhost-{}", std::process::id());
        assert!(!is_open(&host, 3));
        let c = claim(&host, 3).expect("erste Belegung klappt");
        assert!(is_open(&host, 3));
        assert!(claim(&host, 3).is_none(), "zweite Belegung desselben Monitors wird abgelehnt");
        assert!(claim(&host, 4).is_some(), "anderer Monitor ist frei");
        drop(c);
        assert!(!is_open(&host, 3));
    }
}
