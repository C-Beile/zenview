//! Zwischenablage (nur Text) zwischen Host und Client abgleichen – ohne Ping-Pong.
//!
//! Zugriff auf die System-Zwischenablage liegt im Crate `zenview-clip`; hier ist nur die Logik:
//! Text in Stücke zerlegen (eine Steuernachricht darf höchstens 65 kB haben), wieder zusammensetzen
//! und Texte, die gerade von der Gegenseite kamen, nicht zurückschicken.

use crate::control::ClipPart;

/// Größter Text, der übertragen wird (darüber wird nichts gesendet).
pub const MAX_TEXT: usize = 1 << 20;
const PART: usize = 32 * 1024;

#[derive(Default)]
pub struct ClipSync {
    /// Zuletzt gesendeter oder empfangener Text.
    last: Option<String>,
    rx: Vec<u8>,
    rx_open: bool,
}

impl ClipSync {
    /// Lokaler Text hat sich (vielleicht) geändert → zu sendende Stücke (leer = nichts zu tun).
    pub fn local(&mut self, text: &str) -> Vec<ClipPart> {
        if text.is_empty() || text.len() > MAX_TEXT || self.last.as_deref() == Some(text) {
            return Vec::new();
        }
        self.last = Some(text.to_string());
        let n = text.len().div_ceil(PART);
        text.as_bytes().chunks(PART).enumerate().map(|(i, c)| ClipPart { first: i == 0, last: i + 1 == n, data: c.to_vec() }).collect()
    }

    /// Merkt sich den vorhandenen Text, ohne ihn zu senden (Inhalt von vor der Verbindung bleibt privat).
    pub fn baseline(&mut self, text: Option<String>) {
        self.last = text;
    }

    /// Stück von der Gegenseite. Liefert den Text, sobald er vollständig ist und neu gesetzt werden soll.
    pub fn remote(&mut self, p: ClipPart) -> Option<String> {
        if p.first {
            self.rx.clear();
            self.rx_open = true;
        }
        if !self.rx_open || self.rx.len() + p.data.len() > MAX_TEXT {
            self.rx.clear();
            self.rx_open = false;
            return None;
        }
        self.rx.extend_from_slice(&p.data);
        if !p.last {
            return None;
        }
        self.rx_open = false;
        let text = String::from_utf8(std::mem::take(&mut self.rx)).ok()?;
        if self.last.as_deref() == Some(&text) {
            return None;
        }
        self.last = Some(text.clone());
        Some(text)
    }
}

/// Windows trennt Zeilen mit CRLF, macOS mit LF. Vor dem Vergleich/Versand auf LF bringen, beim Setzen zurück.
pub fn normalize(text: &str) -> String {
    text.replace("\r\n", "\n")
}

pub fn for_this_system(text: &str) -> String {
    if cfg!(windows) { normalize(text).replace('\n', "\r\n") } else { normalize(text) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_echo_between_two_sides() {
        let (mut a, mut b) = (ClipSync::default(), ClipSync::default());
        let parts = a.local("Hallo");
        assert_eq!(parts.len(), 1);
        let got = parts.into_iter().filter_map(|p| b.remote(p)).collect::<Vec<_>>();
        assert_eq!(got, vec!["Hallo".to_string()]);
        // B hat den Text gesetzt und sieht ihn als „lokal geändert“ → darf nicht zurückgehen
        assert!(b.local("Hallo").is_empty());
        assert!(a.local("Hallo").is_empty());
        assert_eq!(b.local("Neu").len(), 1);
    }

    #[test]
    fn long_text_with_umlauts_survives_chunking() {
        let text = "äöü€😀x".repeat(20_000);
        let (mut a, mut b) = (ClipSync::default(), ClipSync::default());
        let parts = a.local(&text);
        assert!(parts.len() > 1);
        assert!(parts.iter().all(|p| p.data.len() < 60_000));
        assert_eq!(parts.into_iter().filter_map(|p| b.remote(p)).next().unwrap(), text);
    }

    #[test]
    fn limits_and_garbage() {
        let mut a = ClipSync::default();
        assert!(a.local("").is_empty());
        assert!(a.local(&"x".repeat(MAX_TEXT + 1)).is_empty());
        assert!(a.remote(ClipPart { first: false, last: true, data: b"mitten drin".to_vec() }).is_none());
        assert!(a.remote(ClipPart { first: true, last: true, data: vec![0xff, 0xfe] }).is_none());
        for i in 0..100 {
            assert!(a.remote(ClipPart { first: i == 0, last: false, data: vec![b'a'; PART] }).is_none());
        }
        assert!(a.rx.len() <= MAX_TEXT);
    }

    #[test]
    fn baseline_is_not_sent() {
        let mut a = ClipSync::default();
        a.baseline(Some("altes Passwort".into()));
        assert!(a.local("altes Passwort").is_empty());
        assert_eq!(a.local("neu").len(), 1);
    }

    #[test]
    fn newlines() {
        assert_eq!(normalize("a\r\nb\nc"), "a\nb\nc");
    }
}
