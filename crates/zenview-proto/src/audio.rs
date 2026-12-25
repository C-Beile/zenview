//! Audio-Kern (plattformunabhängig, getestet): Format, Paketierung und Jitter-Buffer.
//!
//! Format: 48 kHz, 2 Kanäle, 16 Bit, roh (PCM). In Paketen zu 240 Bildern (5 ms) = 960 Bytes, passt
//! mit Header und Tag in ein UDP-Datagramm (< 1000 Bytes, auch durch das Zenview-Netz).
//! Kein Codec: ca. 1,5 Mbit/s, dafür keine Latenz durch Kompression.

use std::collections::VecDeque;

pub const RATE: u32 = 48_000;
pub const CHANNELS: usize = 2;
/// Bilder (Frames) pro Paket.
pub const PACKET_FRAMES: usize = 240;
pub const PACKET_SAMPLES: usize = PACKET_FRAMES * CHANNELS;
pub const PACKET_BYTES: usize = PACKET_SAMPLES * 2;

/// Sequenznummern für Ton/Mikrofon beginnen hier. Video (Host→Client) und Hello (Client→Host) zählen ab 1;
/// derselbe Schlüssel darf nie dieselbe Nonce (= Sequenznummer) zweimal sehen, deshalb eigene Bereiche.
pub const SEQ_BASE: u64 = 1 << 62;

/// Funktionsbits im `ClientHello.features`.
pub const FEATURE_AUDIO: u32 = 1;
pub const FEATURE_MIC: u32 = 2;
pub const FEATURE_CAM: u32 = 4;
/// Der Host erlaubt diesem Gast, virtuelle Monitore anzulegen.
pub const FEATURE_VDISPLAY: u32 = 8;
/// Text-Zwischenablage wird in beide Richtungen abgeglichen.
pub const FEATURE_CLIP: u32 = 16;
/// Client kann sich nach `HostMsg::Restart` selbst neu verbinden.
pub const FEATURE_RESTART: u32 = 32;
/// Client merkt sich die Zenview-Netz-Adresse des Hosts (`HostMsg::LinkAddr`), um ihn auch von unterwegs zu erreichen.
pub const FEATURE_LINK_ADDR: u32 = 64;

/// Teilt einen laufenden Strom von Samples in feste Pakete.
#[derive(Default)]
pub struct Packetizer {
    pending: Vec<i16>,
}

impl Packetizer {
    /// Hängt Samples (verschränkt L,R,L,R …) an und liefert fertige Pakete (je `PACKET_BYTES` Bytes, little endian).
    pub fn push(&mut self, samples: &[i16]) -> Vec<Vec<u8>> {
        self.pending.extend_from_slice(samples);
        let mut out = Vec::new();
        while self.pending.len() >= PACKET_SAMPLES {
            let chunk: Vec<i16> = self.pending.drain(..PACKET_SAMPLES).collect();
            out.push(chunk.iter().flat_map(|s| s.to_le_bytes()).collect());
        }
        out
    }
}

pub fn bytes_to_samples(b: &[u8]) -> Option<Vec<i16>> {
    if b.len() != PACKET_BYTES {
        return None;
    }
    Some(b.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect())
}

/// Puffer zwischen Netz und Soundkarte: gleicht Laufzeitschwankungen aus, füllt Lücken mit Stille,
/// sortiert zu späte Pakete aus und holt Rückstand auf (damit die Verzögerung nicht anwächst).
pub struct JitterBuffer {
    q: VecDeque<i16>,
    last_seq: Option<u64>,
    playing: bool,
    /// Ab so vielen gepufferten Samples beginnt die Wiedergabe.
    target: usize,
    /// Mehr als das wird sofort bis auf `target` verworfen.
    max: usize,
    pub late_dropped: u64,
    pub concealed: u64,
    pub underruns: u64,
}

impl JitterBuffer {
    /// `target_ms`: gewünschte Pufferung, `max_ms`: Obergrenze.
    pub fn new(target_ms: u32, max_ms: u32) -> Self {
        let ms = |m: u32| (RATE as usize / 1000) * m as usize * CHANNELS;
        JitterBuffer { q: VecDeque::new(), last_seq: None, playing: false, target: ms(target_ms), max: ms(max_ms.max(target_ms + 10)), late_dropped: 0, concealed: 0, underruns: 0 }
    }

    pub fn buffered_ms(&self) -> u32 {
        (self.q.len() / CHANNELS * 1000 / RATE as usize) as u32
    }

    pub fn push(&mut self, seq: u64, samples: &[i16]) {
        if let Some(last) = self.last_seq {
            if seq <= last {
                self.late_dropped += 1; // zu spät oder doppelt
                return;
            }
            // Verlorene Pakete durch Stille ersetzen (höchstens 10), damit die Zeitachse stimmt.
            let missing = (seq - last - 1).min(10);
            for _ in 0..missing {
                self.q.extend(std::iter::repeat(0).take(PACKET_SAMPLES));
                self.concealed += 1;
            }
        }
        self.last_seq = Some(seq);
        self.q.extend(samples.iter().copied());
        if self.q.len() > self.max {
            let drop = self.q.len() - self.target;
            self.q.drain(..drop - drop % CHANNELS);
        }
    }

    /// Füllt `out` (verschränkte Samples, Länge = Frames × 2). Gibt Stille, solange zu wenig gepuffert ist.
    pub fn pull(&mut self, out: &mut [i16]) {
        if !self.playing {
            if self.q.len() >= self.target {
                self.playing = true;
            } else {
                out.fill(0);
                return;
            }
        }
        let n = out.len().min(self.q.len());
        for (o, s) in out.iter_mut().zip(self.q.drain(..n)) {
            *o = s;
        }
        if n < out.len() {
            out[n..].fill(0);
            self.playing = false; // neu auffüllen
            self.underruns += 1;
        }
    }
}


// ---------------------------------------------------------------------------
// Formatwandlung: beliebiges Geräteformat (Mix-Format der Soundkarte) → 48 kHz / Stereo / 16 Bit.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SampleKind {
    F32,
    I16,
    I24,
    I32,
}

impl SampleKind {
    pub fn bytes(self) -> usize {
        match self {
            SampleKind::I16 => 2,
            SampleKind::I24 => 3,
            SampleKind::F32 | SampleKind::I32 => 4,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SrcFormat {
    pub kind: SampleKind,
    pub channels: usize,
    pub rate: u32,
}

/// Wandelt Rohdaten eines Geräts in verschränkte i16-Stereo-Samples bei 48 kHz (lineare Interpolation).
pub struct Converter {
    fmt: SrcFormat,
    pos: f64,
    prev: (f32, f32),
}

impl Converter {
    pub fn new(fmt: SrcFormat) -> Self {
        Converter { fmt, pos: 0.0, prev: (0.0, 0.0) }
    }

    fn sample(&self, raw: &[u8]) -> f32 {
        match self.fmt.kind {
            SampleKind::F32 => f32::from_le_bytes(raw[..4].try_into().unwrap()),
            SampleKind::I16 => i16::from_le_bytes(raw[..2].try_into().unwrap()) as f32 / 32768.0,
            SampleKind::I24 => (i32::from_le_bytes([0, raw[0], raw[1], raw[2]]) >> 8) as f32 / 8_388_608.0,
            SampleKind::I32 => i32::from_le_bytes(raw[..4].try_into().unwrap()) as f32 / 2_147_483_648.0,
        }
    }

    fn frame(&self, raw: &[u8]) -> (f32, f32) {
        let b = self.fmt.kind.bytes();
        let ch = |i: usize| self.sample(&raw[i * b..]);
        match self.fmt.channels {
            0 => (0.0, 0.0),
            1 => {
                let m = ch(0);
                (m, m)
            }
            2 | 3 | 4 | 5 => (ch(0), ch(1)),
            n => {
                // 5.1 / 7.1 (FL FR FC LFE BL BR [SL SR]): mittig und hinten auf beide Seiten mischen.
                let (fl, fr, fc, bl, br) = (ch(0), ch(1), ch(2), ch(4), ch(5));
                let (sl, sr) = if n >= 8 { (ch(6), ch(7)) } else { (0.0, 0.0) };
                const K: f32 = 0.707;
                (fl + K * fc + K * bl + K * sl, fr + K * fc + K * br + K * sr)
            }
        }
    }

    /// Hängt die gewandelten Samples an `out` an. `raw` muss aus ganzen Frames bestehen (Rest wird ignoriert).
    pub fn push(&mut self, raw: &[u8], out: &mut Vec<i16>) {
        let fsize = self.fmt.kind.bytes() * self.fmt.channels;
        if fsize == 0 || self.fmt.rate == 0 {
            return;
        }
        let n = raw.len() / fsize;
        let mut inp: Vec<(f32, f32)> = Vec::with_capacity(n + 1);
        inp.push(self.prev);
        for f in 0..n {
            inp.push(self.frame(&raw[f * fsize..(f + 1) * fsize]));
        }
        let step = self.fmt.rate as f64 / RATE as f64;
        let mut pos = self.pos;
        let cv = |v: f32| (v.clamp(-1.0, 1.0) * 32767.0) as i16;
        while (pos.floor() as usize) < n {
            let i = pos.floor() as usize;
            let f = (pos - i as f64) as f32;
            let (a, b) = (inp[i], inp[i + 1]);
            out.push(cv(a.0 * (1.0 - f) + b.0 * f));
            out.push(cv(a.1 * (1.0 - f) + b.1 * f));
            pos += step;
        }
        self.pos = pos - n as f64;
        self.prev = inp[n];
    }
}

/// Lautstärke bei „100 %“ relativ zum unveränderten Host-Ton. Der Host-Ton ist meist sehr laut
/// abgemischt; 100 % in Zenview entspricht deshalb bewusst nur ca. 35 % (−9 dB) des Originals.
pub const MASTER_GAIN: f32 = 0.35;

/// Verstärkung für eine Prozentangabe (0..=100): quadratische Kurve (wirkt linear „laut“)
/// mal [`MASTER_GAIN`].
pub fn volume_gain(percent: u8) -> f32 {
    let p = percent.min(100) as f32 / 100.0;
    p * p * MASTER_GAIN
}

/// Lautstärke anwenden (0..=100 %), in place.
pub fn apply_volume(samples: &mut [i16], percent: u8) {
    let g = (volume_gain(percent) * 65536.0) as i64;
    for s in samples {
        *s = ((*s as i64 * g) >> 16) as i16;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pkt(v: i16) -> Vec<i16> {
        vec![v; PACKET_SAMPLES]
    }

    #[test]
    fn packetizer_splits_and_keeps_remainder() {
        let mut p = Packetizer::default();
        assert!(p.push(&vec![1; PACKET_SAMPLES - 2]).is_empty());
        let out = p.push(&vec![2; PACKET_SAMPLES]);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].len(), PACKET_BYTES);
        // Rest (PACKET_SAMPLES-2 Samples) bleibt für das nächste Paket
        let out = p.push(&vec![3; 2]);
        assert_eq!(out.len(), 1);
        let s = bytes_to_samples(&out[0]).unwrap();
        assert_eq!(s[PACKET_SAMPLES - 1], 3);
        assert_eq!(s[0], 2);
        assert!(bytes_to_samples(&[0u8; 10]).is_none());
    }

    #[test]
    fn packet_fits_in_datagram() {
        // Header (13) + Nutzdaten + Tag (16) muss unter der getesteten Datagrammgröße des Zenview-Netzes bleiben.
        assert!(13 + PACKET_BYTES + 16 < 1049);
    }

    #[test]
    fn waits_for_target_then_plays_in_order() {
        let mut j = JitterBuffer::new(20, 100); // 20 ms = 4 Pakete
        let mut out = vec![9i16; PACKET_SAMPLES];
        j.push(1, &pkt(1));
        j.pull(&mut out);
        assert!(out.iter().all(|&s| s == 0), "noch zu wenig gepuffert → Stille");
        for s in 2..=4 {
            j.push(s, &pkt(s as i16));
        }
        j.pull(&mut out);
        assert!(out.iter().all(|&s| s == 1));
        j.pull(&mut out);
        assert!(out.iter().all(|&s| s == 2));
    }

    #[test]
    fn conceals_loss_and_drops_late() {
        let mut j = JitterBuffer::new(5, 100);
        j.push(1, &pkt(1));
        j.push(3, &pkt(3)); // 2 fehlt
        assert_eq!(j.concealed, 1);
        j.push(2, &pkt(2)); // zu spät
        assert_eq!(j.late_dropped, 1);
        let mut out = vec![0i16; PACKET_SAMPLES * 3];
        j.pull(&mut out);
        assert_eq!(out[0], 1);
        assert_eq!(out[PACKET_SAMPLES], 0, "Lücke = Stille");
        assert_eq!(out[2 * PACKET_SAMPLES], 3);
    }

    #[test]
    fn underrun_rebuffers_and_overflow_catches_up() {
        let mut j = JitterBuffer::new(5, 40);
        j.push(1, &pkt(1));
        let mut out = vec![0i16; PACKET_SAMPLES * 2];
        j.pull(&mut out); // spielt 1 Paket + Stille
        assert_eq!(out[0], 1);
        assert_eq!(out[PACKET_SAMPLES], 0);
        assert_eq!(j.underruns, 1);
        // Überlauf: viele Pakete auf einmal → Pufferung wird auf das Ziel gekürzt
        for s in 2..60 {
            j.push(s, &pkt(5));
        }
        assert!(j.buffered_ms() <= 40, "{} ms", j.buffered_ms());
    }

    #[test]
    fn converter_passthrough_and_float() {
        let mut c = Converter::new(SrcFormat { kind: SampleKind::F32, channels: 2, rate: 48_000 });
        let mut raw = Vec::new();
        for v in [0.5f32, -0.5, 1.5, -2.0] {
            raw.extend_from_slice(&v.to_le_bytes());
        }
        let mut out = Vec::new();
        c.push(&raw, &mut out);
        // 1 Frame Verzögerung (prev = 0): erst Stille, dann der erste echte Frame
        assert_eq!(out, vec![0, 0, 16383, -16383]);
        c.push(&[], &mut out);
        let mut out2 = Vec::new();
        c.push(&raw[..0], &mut out2);
        assert!(out2.is_empty());
    }

    #[test]
    fn converter_mono_and_resample_length() {
        // 44,1 kHz mono → 48 kHz stereo: nach 441 Eingangsframes ≈ 480 Ausgangsframes
        let mut c = Converter::new(SrcFormat { kind: SampleKind::I16, channels: 1, rate: 44_100 });
        let raw: Vec<u8> = (0..441).flat_map(|i| ((i * 50) as i16).to_le_bytes()).collect();
        let mut out = Vec::new();
        c.push(&raw, &mut out);
        let frames = out.len() / 2;
        assert!((479..=481).contains(&frames), "{frames}");
        assert!(out.chunks(2).all(|f| f[0] == f[1]), "Mono → beide Kanäle gleich");
        // über viele Blöcke bleibt die Rate exakt
        let mut total = frames;
        for _ in 0..99 {
            let mut o = Vec::new();
            c.push(&raw, &mut o);
            total += o.len() / 2;
        }
        assert!((47_990..=48_010).contains(&total), "{total}");
    }

    #[test]
    fn converter_24bit_and_surround() {
        let mut c = Converter::new(SrcFormat { kind: SampleKind::I24, channels: 6, rate: 48_000 });
        // FL=0.5, FR=-0.5, FC=0.0, LFE, BL=0, BR=0 (je 24 Bit)
        let s24 = |v: f32| {
            let i = (v * 8_388_607.0) as i32;
            [i as u8, (i >> 8) as u8, (i >> 16) as u8]
        };
        let mut raw = Vec::new();
        for _ in 0..2 {
            for v in [0.5, -0.5, 0.0, 0.0, 0.0, 0.0] {
                raw.extend_from_slice(&s24(v));
            }
        }
        let mut out = Vec::new();
        c.push(&raw, &mut out);
        assert_eq!(out.len(), 4);
        assert!((out[2] as i32 - 16383).abs() <= 2 && (out[3] as i32 + 16383).abs() <= 2, "{out:?}");
    }

    #[test]
    fn volume_scales() {
        let mut v = vec![10000i16, -10000];
        apply_volume(&mut v, 100);
        assert!((v[0] as i32 - 3500).abs() <= 2 && (v[1] as i32 + 3500).abs() <= 2, "{v:?}");
        let mut v = vec![10000i16, -10000];
        apply_volume(&mut v, 50);
        assert!((v[0] as i32 - 875).abs() <= 2, "{v:?}");
        let mut v = vec![10000i16];
        apply_volume(&mut v, 0);
        assert_eq!(v, vec![0]);
        // monoton und nie lauter als das Original
        let mut last = 0.0;
        for p in 0..=100u8 {
            let g = volume_gain(p);
            assert!(g >= last && g <= 0.35 + 1e-6);
            last = g;
        }
        // Werte über 100 werden begrenzt
        assert_eq!(volume_gain(200), volume_gain(100));
    }
}
