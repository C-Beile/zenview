//! Virtuelle Monitore für Zenview.
//!
//! Zenview bringt **keinen eigenen Treiber** mit, sondern nutzt den quelloffenen, signierten
//! „Virtual Display Driver“ (MikeTheTech / VirtualDrivers, MIT-Lizenz; Signatur: SignPath Foundation).
//! Dieses Crate steuert ihn: Einstellungen schreiben (Anzahl, Auflösungen, Bildraten), Befehle über
//! seine Pipe senden, ihn einmalig installieren/entfernen (Admin, optional) und virtuelle Monitore erkennen.
//!
//! Der reine Teil (Einstellungsdatei patchen) ist plattformunabhängig und wird auf Linux getestet.

pub mod xml;
pub use xml::{patch_settings, Mode};

#[cfg(windows)]
mod win;
#[cfg(windows)]
pub use win::*;

/// Hardware-ID des Treibers (aus dessen INF).
pub const HWID: &str = "Root\\MttVDD";
/// Bezeichnung des Treibers in Windows (aus dessen INF, `DeviceName`).
pub const DEVICE_NAME: &str = "Virtual Display Driver";
/// Befehls-Pipe des Treibers (für alle Benutzer beschreibbar).
pub const PIPE: &str = r"\\.\pipe\MTTVirtualDisplayPipe";
/// Ordner mit der Einstellungsdatei des Treibers (fest im Treiber verdrahtet).
pub const CONF_DIR: &str = r"C:\VirtualDisplayDriver";
pub const CONF_FILE: &str = "vdd_settings.xml";
/// Mehr als so viele virtuelle Monitore legt Zenview nicht an.
pub const MAX_VIRTUAL: u8 = 4;

/// Zustand des Treibers auf diesem PC.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    /// Kein Windows
    Unsupported,
    /// Treiber nicht installiert; `bundled` = Treiberpaket liegt neben der Zenview.exe bereit
    NotInstalled { bundled: bool },
    /// Installiert und ansprechbar
    Ready,
    /// Installiert, aber die Befehls-Pipe antwortet nicht (Treiber startet gerade oder ist deaktiviert)
    NotResponding,
}

/// Erlaubte Auflösung/Bildrate prüfen (Grenzen des Treibers und vernünftige Werte).
pub fn validate_mode(m: Mode) -> Result<Mode, String> {
    if !(640..=7680).contains(&m.width) || !(480..=4320).contains(&m.height) {
        return Err(format!("Auflösung {}×{} liegt außerhalb 640×480 … 7680×4320", m.width, m.height));
    }
    if m.width % 2 != 0 || m.height % 2 != 0 {
        return Err("Breite und Höhe müssen gerade sein".into());
    }
    if !(24..=240).contains(&m.hz) {
        return Err(format!("{} Hz liegt außerhalb 24 … 240 Hz", m.hz));
    }
    Ok(m)
}

/// Gängige Voreinstellungen für die Oberfläche.
pub const PRESETS: &[Mode] = &[
    Mode { width: 1280, height: 720, hz: 60 },
    Mode { width: 1920, height: 1080, hz: 60 },
    Mode { width: 1920, height: 1080, hz: 120 },
    Mode { width: 2560, height: 1440, hz: 60 },
    Mode { width: 2560, height: 1440, hz: 144 },
    Mode { width: 3840, height: 2160, hz: 60 },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_validation() {
        assert!(validate_mode(Mode { width: 1920, height: 1080, hz: 60 }).is_ok());
        assert!(validate_mode(Mode { width: 100, height: 100, hz: 60 }).is_err());
        assert!(validate_mode(Mode { width: 1921, height: 1080, hz: 60 }).is_err());
        assert!(validate_mode(Mode { width: 1920, height: 1080, hz: 500 }).is_err());
        for p in PRESETS {
            assert!(validate_mode(*p).is_ok(), "{p:?}");
        }
    }
}
