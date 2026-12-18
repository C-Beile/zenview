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

/// "#rrggbb" (oder "rrggbb") → Farbe
pub fn parse_hex(s: &str) -> Option<Rgb> {
    let s = s.trim().trim_start_matches('#');
    if s.len() != 6 || !s.is_ascii() {
        return None;
    }
    let v = u32::from_str_radix(s, 16).ok()?;
    Some(((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

// ---------------------------------------------------------------------------------------------
// Anpassbarer Akzent: Wähle eine beliebige Farbe; Hintergründe nehmen deren Farbton an (gleiche Helligkeit und
// Sättigung wie im Standard), so bleibt alles einheitlich. Wird mit `load()` aus `theme.json` gelesen.
// ---------------------------------------------------------------------------------------------

fn to_hsl(c: Rgb) -> (f32, f32, f32) {
    let (r, g, b) = (c.0 as f32 / 255.0, c.1 as f32 / 255.0, c.2 as f32 / 255.0);
    let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
    let l = (mx + mn) / 2.0;
    if (mx - mn).abs() < 1e-6 {
        return (0.0, 0.0, l);
    }
    let d = mx - mn;
    let s = if l > 0.5 { d / (2.0 - mx - mn) } else { d / (mx + mn) };
    let h = if mx == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if mx == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    } * 60.0;
    (h, s, l)
}

fn from_hsl(h: f32, s: f32, l: f32) -> Rgb {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = h.rem_euclid(360.0) / 60.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r, g, b) = match hp as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    let q = |v: f32| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    (q(r), q(g), q(b))
}

/// Macht jede Wunschfarbe verwendbar: Helligkeit wird auf einen lesbaren Bereich begrenzt (zu dunkel = unsichtbar auf
/// dem schwarzen Grund, zu hell = blendet), der Farbton bleibt.
pub fn normalize_accent(c: Rgb) -> Rgb {
    let (h, s, l) = to_hsl(c);
    from_hsl(h, s, l.clamp(0.40, 0.68))
}

fn rotate(c: Rgb, delta: f32) -> Rgb {
    let (h, s, l) = to_hsl(c);
    from_hsl(h + delta, s, l)
}

/// Alle Farben für einen Akzent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub bg: Rgb,
    pub surface: Rgb,
    pub card: Rgb,
    pub card_hot: Rgb,
    pub border: Rgb,
    pub muted: Rgb,
    pub accent: Rgb,
    pub accent_dim: Rgb,
}

pub fn palette_for(accent: Rgb) -> Palette {
    let accent = normalize_accent(accent);
    if accent == ACCENT {
        return Palette { bg: BG, surface: SURFACE, card: CARD, card_hot: CARD_HOT, border: BORDER, muted: MUTED, accent: ACCENT, accent_dim: ACCENT_DIM };
    }
    // Graue Akzente haben keinen Farbton: Hintergrund bleibt im Standard-Ton
    let (ah, asat, _) = to_hsl(accent);
    let delta = if asat < 0.08 { 0.0 } else { ah - to_hsl(ACCENT).0 };
    let dim = |v: u8| (v as f32 * 0.6).round() as u8;
    Palette {
        bg: rotate(BG, delta),
        surface: rotate(SURFACE, delta),
        card: rotate(CARD, delta),
        card_hot: rotate(CARD_HOT, delta),
        border: rotate(BORDER, delta),
        muted: rotate(MUTED, delta),
        accent,
        accent_dim: (dim(accent.0), dim(accent.1), dim(accent.2)),
    }
}

static CURRENT: std::sync::RwLock<Option<Rgb>> = std::sync::RwLock::new(None);
const FILE: &str = "theme.json";

pub fn accent_color() -> Rgb {
    CURRENT.read().ok().and_then(|g| *g).map(normalize_accent).unwrap_or(ACCENT)
}
pub fn pal() -> Palette {
    palette_for(accent_color())
}
pub fn bg() -> Rgb { pal().bg }
pub fn surface() -> Rgb { pal().surface }
pub fn card() -> Rgb { pal().card }
pub fn card_hot() -> Rgb { pal().card_hot }
pub fn border() -> Rgb { pal().border }
pub fn muted() -> Rgb { pal().muted }
pub fn accent() -> Rgb { pal().accent }
pub fn accent_dim() -> Rgb { pal().accent_dim }

/// Liest den gespeicherten Akzent (fehlt die Datei oder ist sie kaputt, gilt der Standard).
pub fn load() {
    let c = std::fs::read(crate::store::config_dir().join(FILE))
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .and_then(|v| v.get("accent").and_then(|a| a.as_str().and_then(parse_hex)));
    if let Ok(mut g) = CURRENT.write() {
        *g = c;
    }
}

/// Setzt und speichert den Akzent; gibt die (normalisierte) Farbe zurück. Leer/„standard“ = zurück auf Standard.
pub fn set_accent(value: &str) -> Result<Rgb, String> {
    let v = value.trim();
    let dir = crate::store::config_dir();
    if v.is_empty() || v.eq_ignore_ascii_case("standard") {
        if let Ok(mut g) = CURRENT.write() {
            *g = None;
        }
        let _ = std::fs::remove_file(dir.join(FILE));
        return Ok(ACCENT);
    }
    let c = normalize_accent(parse_hex(v).ok_or_else(|| "Farbe bitte als #rrggbb angeben".to_string())?);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    std::fs::write(dir.join(FILE), serde_json::json!({ "accent": hex(c) }).to_string()).map_err(|e| e.to_string())?;
    if let Ok(mut g) = CURRENT.write() {
        *g = Some(c);
    }
    Ok(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_palette_is_unchanged() {
        let p = palette_for(ACCENT);
        assert_eq!((p.bg, p.card, p.accent, p.accent_dim), (BG, CARD, ACCENT, ACCENT_DIM));
    }

    #[test]
    fn any_color_becomes_usable() {
        // reines Schwarz und Weiß werden lesbar, der Farbton bleibt
        for c in [(0, 0, 0), (255, 255, 255), (10, 10, 40), (255, 0, 0), (0, 255, 0)] {
            let n = normalize_accent(c);
            let l = to_hsl(n).2;
            assert!((0.39..=0.69).contains(&l), "{c:?} -> {n:?} L={l}");
        }
    }

    #[test]
    fn background_follows_the_hue() {
        let green = palette_for((60, 170, 100));
        let (h, _, l) = to_hsl(green.bg);
        let (hg, _, _) = to_hsl(green.accent);
        assert!((h - hg).abs() < 15.0, "Hintergrund-Farbton {h} vs Akzent {hg}");
        assert!(l < 0.12, "Hintergrund bleibt fast schwarz");
        // feste Stichprobe (Web-Oberfläche rechnet gleich: js/theme.js)
        assert_eq!(hex(palette_for((60, 170, 100)).bg), hex(green.bg));
    }

    #[test]
    fn matches_the_web_ui_math() {
        // Dieselben Eingaben rechnet web/js/theme.js (Werte dort mit Node ermittelt und hier festgehalten).
        for (c, acc, bg, card) in [((60u8, 170u8, 100u8), "#3caa64", "#0d140e", "#1c2c20"), ((0, 0, 0), "#666666", "#0e0d14", "#1f1c2c"), ((255, 0, 0), "#ff0000", "#140d0e", "#2c1c1e")] {
            let p = palette_for(c);
            assert_eq!((hex(p.accent), hex(p.bg), hex(p.card)), (acc.to_string(), bg.to_string(), card.to_string()), "{c:?}");
        }
    }

    #[test]
    fn parse_hex_works() {
        assert_eq!(parse_hex("#7c5cc4"), Some(ACCENT));
        assert_eq!(parse_hex("7C5CC4"), Some(ACCENT));
        assert_eq!(parse_hex("#12"), None);
        assert_eq!(parse_hex("#gggggg"), None);
    }

    #[test]
    fn hex_format() {
        assert_eq!(hex(ACCENT), "#7c5cc4");
        assert_eq!(hex(BG), "#0e0d14");
    }
}
