//! Merkt prozessübergreifend, welche Host-Monitore gerade in einem Fenster offen sind (macOS/Linux):
//! eine gesperrte Datei je Monitor. Endet der Prozess – auch durch Absturz –, fällt die Sperre von selbst.

use std::fs::{File, OpenOptions};
use std::path::PathBuf;

pub(crate) fn path_for(prefix: &str, host: &str, monitor: u8) -> PathBuf {
    // FNV-1a über den Host-Namen: kurz und frei von Sonderzeichen.
    let mut h: u64 = 0xcbf29ce484222325;
    for b in host.to_lowercase().bytes() {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    std::env::temp_dir().join(format!("zv-{prefix}-{h:016x}-{monitor}"))
}

/// Hält die Belegung eines Monitors, solange das Objekt lebt.
pub struct Claim(#[allow(dead_code)] File);

fn open(host: &str, monitor: u8) -> Option<File> {
    OpenOptions::new().create(true).truncate(false).write(true).read(true).open(path_for("win", host, monitor)).ok()
}

/// Belegt (host, monitor). `None`, wenn dafür schon ein Fenster offen ist.
pub fn claim(host: &str, monitor: u8) -> Option<Claim> {
    let f = open(host, monitor)?;
    for _ in 0..3 {
        if f.try_lock().is_ok() {
            return Some(Claim(f));
        }
        std::thread::sleep(std::time::Duration::from_millis(5)); // evtl. nur eine kurze Abfrage (`is_open`)
    }
    None
}

pub fn is_open(host: &str, monitor: u8) -> bool {
    match open(host, monitor) {
        Some(f) => f.try_lock_shared().is_err(),
        None => false,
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
        for m in [3, 4] {
            let _ = std::fs::remove_file(path_for("win", &host, m));
        }
    }
}
