//! Tray-Symbol und Autostart. Beides läuft ohne Administratorrechte:
//! das Symbol gehört dem Benutzer-Desktop, der Autostart ist ein Eintrag unter `HKCU\...\Run`.

use std::path::Path;
use std::sync::Arc;

pub mod autostart;
pub mod focus;
#[cfg(windows)]
mod win;

/// Rückrufe, die das Tray-Menü auslöst (laufen im Tray-Thread, bitte kurz halten).
#[derive(Clone)]
pub struct Callbacks {
    /// „Zenview öffnen“ (auch Klick auf das Symbol)
    pub open: Arc<dyn Fn() + Send + Sync>,
    /// Zustand für den Haken bei „Verbindungen annehmen“
    pub hosting: Arc<dyn Fn() -> bool + Send + Sync>,
    pub set_hosting: Arc<dyn Fn(bool) + Send + Sync>,
    /// „Beenden“
    pub quit: Arc<dyn Fn() + Send + Sync>,
}

/// Läuft, solange das Objekt lebt; Drop entfernt das Symbol.
pub struct Tray {
    #[cfg(windows)]
    inner: win::Handle,
}

impl Tray {
    /// Zeigt das Symbol. `None`, wenn es nicht möglich war (z. B. nicht unter Windows).
    pub fn start(cb: Callbacks) -> Option<Tray> {
        #[cfg(windows)]
        {
            win::start(cb).map(|inner| Tray { inner })
        }
        #[cfg(not(windows))]
        {
            let _ = cb;
            None
        }
    }
    pub fn stop(self) {}
}

#[cfg(windows)]
impl Drop for Tray {
    fn drop(&mut self) {
        self.inner.stop();
    }
}

/// 32×32-Symbol als BGRA (oben links beginnend): violette Scheibe mit hellem Dreieck, außen transparent.
pub fn icon_pixels() -> Vec<u8> {
    const N: usize = 32;
    let mut px = vec![0u8; N * N * 4];
    let (cx, cy, r) = (15.5f32, 15.5f32, 14.5f32);
    for y in 0..N {
        for x in 0..N {
            let (dx, dy) = (x as f32 - cx, y as f32 - cy);
            let d = (dx * dx + dy * dy).sqrt();
            // weicher Rand (Kantenglättung)
            let cover = (r + 0.5 - d).clamp(0.0, 1.0);
            if cover <= 0.0 {
                continue;
            }
            // Dreieck („Play“): x von 12 bis 23, nach rechts spitz zulaufend
            let in_tri = {
                let (tx, ty) = (x as f32, y as f32 - 15.5);
                tx >= 12.0 && tx <= 23.0 && ty.abs() <= (23.0 - tx) * 0.9 + 0.2
            };
            let (b, g, rr) = if in_tri { (240u8, 232, 235) } else { (196u8, 92, 124) };
            let i = (y * N + x) * 4;
            px[i] = b;
            px[i + 1] = g;
            px[i + 2] = rr;
            px[i + 3] = (cover * 255.0) as u8;
        }
    }
    px
}

/// Kommandozeile für den Autostart-Eintrag.
pub fn run_value(exe: &Path, hidden: bool) -> String {
    let mut s = format!("\"{}\"", exe.display());
    if hidden {
        s.push_str(" --no-window");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_has_expected_shape() {
        let px = icon_pixels();
        assert_eq!(px.len(), 32 * 32 * 4);
        assert_eq!(px[3], 0, "Ecke ist transparent");
        let mid = (16 * 32 + 16) * 4;
        assert_eq!(px[mid + 3], 255, "Mitte ist deckend");
        let purple = (16 * 32 + 8) * 4;
        assert_eq!(&px[purple..purple + 3], &[196, 92, 124]);
    }

    /// Auf einem Server ohne Desktop-Shell kann das Symbol fehlschlagen – dann muss es sauber `None` liefern,
    /// bei Erfolg muss das Entfernen zurückkehren (kein Hängen).
    #[cfg(windows)]
    #[test]
    fn tray_starts_or_fails_cleanly() {
        let cb = Callbacks {
            open: Arc::new(|| {}),
            hosting: Arc::new(|| true),
            set_hosting: Arc::new(|_| {}),
            quit: Arc::new(|| {}),
        };
        match Tray::start(cb) {
            Some(t) => {
                println!("Tray-Symbol wurde angelegt");
                t.stop();
            }
            None => println!("Tray-Symbol nicht möglich (keine Shell) - sauber abgebrochen"),
        }
    }

    #[test]
    fn run_value_is_quoted() {
        let v = run_value(Path::new(r"C:\Users\Max Muster\Zenview\zenview.exe"), true);
        assert_eq!(v, r#""C:\Users\Max Muster\Zenview\zenview.exe" --no-window"#);
        assert!(!run_value(Path::new("z.exe"), false).contains("--no-window"));
    }
}
