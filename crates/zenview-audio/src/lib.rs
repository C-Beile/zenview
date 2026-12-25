//! Ton über WASAPI (Windows) bzw. CoreAudio (macOS): Aufnahme (Mikrofon oder „was der PC abspielt“) und Wiedergabe.
//!
//! Läuft ohne Treiber und ohne Adminrechte. Alles Format-Rechnerische (Wandlung, Puffer) liegt
//! plattformunabhängig und getestet in `zenview_proto::audio`; dieses Crate ist nur die dünne Geräteschicht.

#[cfg(windows)]
mod wasapi;
#[cfg(windows)]
pub use wasapi::*;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
pub use mac::*;
#[cfg(not(any(windows, target_os = "macos")))]
mod none;
#[cfg(not(any(windows, target_os = "macos")))]
pub use none::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Flow {
    /// Ausgabegeräte (Lautsprecher, Kopfhörer, virtuelle Kabel-Eingänge)
    Render,
    /// Eingabegeräte (Mikrofone)
    Capture,
}

/// Namen virtueller Audiokabel, die als „Mikrofon“ für den Host taugen (Eingang des Kabels = Ausgabegerät).
pub const VIRTUAL_CABLE_HINTS: &[&str] = &["cable input", "virtual audio", "vb-audio", "voicemeeter input", "blackhole", "zenview"];

/// Namen der aktiven Ausgabegeräte (leer, wenn keine Soundkarte).
pub fn output_devices() -> Vec<String> {
    list_devices(Flow::Render)
}

/// Namen der aktiven Eingabegeräte (Mikrofone, Headsets).
pub fn input_devices() -> Vec<String> {
    list_devices(Flow::Capture)
}

/// Findet unter den Ausgabegeräten ein bekanntes virtuelles Kabel.
pub fn pick_virtual_cable<'a>(devices: &'a [String]) -> Option<&'a String> {
    devices.iter().find(|d| {
        let l = d.to_lowercase();
        VIRTUAL_CABLE_HINTS.iter().any(|h| l.contains(h))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_virtual_cable() {
        let d = vec!["Lautsprecher (Realtek)".to_string(), "CABLE Input (VB-Audio Virtual Cable)".to_string()];
        assert_eq!(pick_virtual_cable(&d).map(|s| s.as_str()), Some("CABLE Input (VB-Audio Virtual Cable)"));
        assert!(pick_virtual_cable(&d[..1]).is_none());
    }
}
