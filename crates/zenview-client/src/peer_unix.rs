//! Mausübergabe zwischen den Monitor-Fenstern desselben Hosts (macOS/Linux): jedes Fenster lauscht auf einem
//! lokalen Socket im privaten Temp-Ordner; eine Nachricht dorthin heißt „übernimm die Maus“.

use crate::registry::path_for;
use std::os::unix::net::UnixDatagram;
use std::path::PathBuf;

pub struct Slot {
    sock: UnixDatagram,
    path: PathBuf,
}

impl Drop for Slot {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

impl Slot {
    pub fn publish(host: &str, monitor: u8, _window: isize) -> Option<Slot> {
        let path = path_for("ho", host, monitor);
        let _ = std::fs::remove_file(&path); // Rest eines abgestürzten Fensters (der Monitor gehört jetzt uns)
        let sock = UnixDatagram::bind(&path).ok()?;
        sock.set_nonblocking(true).ok()?;
        Some(Slot { sock, path })
    }

    /// Hat ein anderes Fenster die Maus an uns übergeben? (einmalig pro Übergabe wahr)
    pub fn taken(&mut self) -> bool {
        let mut got = false;
        while self.sock.recv(&mut [0u8; 8]).is_ok() {
            got = true;
        }
        got
    }
}

/// Übergibt die Maus an das Fenster von `monitor`. `false`, wenn es keins gibt.
pub fn hand_to(host: &str, monitor: u8) -> bool {
    UnixDatagram::unbound().and_then(|s| s.send_to(b"take", path_for("ho", host, monitor))).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handover_reaches_only_the_right_window() {
        let host = format!("peer-test-{}", std::process::id());
        assert!(!hand_to(&host, 1), "noch kein Fenster");
        let (mut a, mut b) = (Slot::publish(&host, 1, 0).unwrap(), Slot::publish(&host, 2, 0).unwrap());
        assert!(!a.taken());
        assert!(hand_to(&host, 1) && hand_to(&host, 1));
        assert!(a.taken());
        assert!(!a.taken(), "nur einmal melden");
        assert!(!b.taken());
        drop(a);
        assert!(!hand_to(&host, 1));
    }
}
