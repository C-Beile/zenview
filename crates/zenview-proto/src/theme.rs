//! Gemeinsame Farbpalette aller Zenview-Oberflächen (Fenster im Stream, Host-Anzeige, Start-Animation).
//! Schlicht: fast schwarzer Grund mit leichtem Violettstich, ein gedämpftes Violett als einziger Akzent.
//! Die Web-Oberfläche (`zenview-ui/web/css/theme.css`) verwendet dieselben Werte; ein Test hält beide in Sync.

pub type Rgb = (u8, u8, u8);

/// Fenstergrund
pub const BG: Rgb = (14, 13, 20);
/// Flächen auf dem Grund (Panels)
pub const SURFACE: Rgb = (22, 20, 31);
/// Kacheln / Schaltflächen
pub const CARD: Rgb = (31, 28, 44);
/// Kachel unter der Maus
pub const CARD_HOT: Rgb = (43, 38, 63);
/// Haarlinien
pub const BORDER: Rgb = (50, 45, 72);
pub const TEXT: Rgb = (230, 227, 240);
pub const MUTED: Rgb = (134, 128, 158);
/// Der einzige Akzent: dunkles, gedämpftes Violett
pub const ACCENT: Rgb = (124, 92, 196);
/// Akzent für Flächen (zurückgenommen)
pub const ACCENT_DIM: Rgb = (74, 56, 120);
pub const OK: Rgb = (108, 168, 140);
pub const WARN: Rgb = (198, 160, 96);
pub const BAD: Rgb = (192, 92, 112);

pub fn hex(c: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", c.0, c.1, c.2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_format() {
        assert_eq!(hex(ACCENT), "#7c5cc4");
        assert_eq!(hex(BG), "#0e0d14");
    }
}
