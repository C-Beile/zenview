//! Zerlegung codierter Frames in UDP-Shards mit Reed-Solomon-FEC und
//! Wiederzusammensetzung beim Client.
//!
//! Shard-Header (20 Bytes, Big Endian), danach `shard_len` Nutzbytes:
//!   frame_id u32 | frame_len u32 | k u16 | m u16 | idx u16 | flags u8 | monitor u8 | host_us u32
//! `idx < k` sind Datenshards, `idx >= k` Paritätsshards. Alle Shards eines Frames
//! sind gleich lang (der letzte Datenshard wird mit Nullen aufgefüllt).

use crate::{Error, Result};
use reed_solomon_erasure::galois_8::ReedSolomon;
use std::collections::BTreeMap;
use std::time::Instant;

pub const SHARD_HEADER: usize = 20;
/// Maximale Nutzlast pro Shard: 1000 + 20 (Header) + 13 + 16 (Medienpaket) = 1049 Byte; passt auch in QUIC-Datagramme (Zenview-Netz).
pub const SHARD_PAYLOAD: usize = 1000;
pub const FLAG_KEY: u8 = 1;
/// Ab so vielen Datenshards wird auf FEC verzichtet (GF(256) erlaubt max. 255 Shards).
const MAX_FEC_K: usize = 200;
const MAX_K: usize = 4096;

#[derive(Debug, Clone, Copy)]
pub struct ShardHeader {
    pub frame_id: u32,
    pub frame_len: u32,
    pub k: u16,
    pub m: u16,
    pub idx: u16,
    pub flags: u8,
    pub monitor: u8,
    pub host_us: u32,
}

impl ShardHeader {
    fn write(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.frame_id.to_be_bytes());
        out.extend_from_slice(&self.frame_len.to_be_bytes());
        out.extend_from_slice(&self.k.to_be_bytes());
        out.extend_from_slice(&self.m.to_be_bytes());
        out.extend_from_slice(&self.idx.to_be_bytes());
        out.push(self.flags);
        out.push(self.monitor);
        out.extend_from_slice(&self.host_us.to_be_bytes());
    }

    fn parse(b: &[u8]) -> Result<ShardHeader> {
        if b.len() < SHARD_HEADER {
            return Err(Error::Protocol("Shard zu kurz".into()));
        }
        Ok(ShardHeader {
            frame_id: u32::from_be_bytes(b[0..4].try_into().unwrap()),
            frame_len: u32::from_be_bytes(b[4..8].try_into().unwrap()),
            k: u16::from_be_bytes(b[8..10].try_into().unwrap()),
            m: u16::from_be_bytes(b[10..12].try_into().unwrap()),
            idx: u16::from_be_bytes(b[12..14].try_into().unwrap()),
            flags: b[14],
            monitor: b[15],
            host_us: u32::from_be_bytes(b[16..20].try_into().unwrap()),
        })
    }
}

/// Zerlegt einen codierten Frame in fertige Shard-Blobs (Header + Nutzlast).
pub fn packetize(frame_id: u32, data: &[u8], flags: u8, monitor: u8, host_us: u32, parity_pct: u8) -> Vec<Vec<u8>> {
    let k = data.len().div_ceil(SHARD_PAYLOAD).max(1);
    let shard_len = data.len().div_ceil(k).max(1);
    let m = if parity_pct > 0 && k <= MAX_FEC_K {
        (k * parity_pct as usize).div_ceil(100).max(1).min(255 - k)
    } else {
        0
    };

    let mut shards: Vec<Vec<u8>> = (0..k)
        .map(|i| {
            let mut s = vec![0u8; shard_len];
            let from = (i * shard_len).min(data.len());
            let to = ((i + 1) * shard_len).min(data.len());
            s[..to - from].copy_from_slice(&data[from..to]);
            s
        })
        .collect();

    if m > 0 {
        shards.extend((0..m).map(|_| vec![0u8; shard_len]));
        ReedSolomon::new(k, m).expect("RS-Parameter").encode(&mut shards).expect("RS encode");
    }

    shards
        .into_iter()
        .enumerate()
        .map(|(idx, payload)| {
            let h = ShardHeader {
                frame_id,
                frame_len: data.len() as u32,
                k: k as u16,
                m: m as u16,
                idx: idx as u16,
                flags,
                monitor,
                host_us,
            };
            let mut out = Vec::with_capacity(SHARD_HEADER + payload.len());
            h.write(&mut out);
            out.extend_from_slice(&payload);
            out
        })
        .collect()
}

#[derive(Debug)]
pub struct Frame {
    pub frame_id: u32,
    pub data: Vec<u8>,
    pub flags: u8,
    pub monitor: u8,
    pub host_us: u32,
    /// Wann der erste Shard dieses Frames ankam (für Client-Latenzmessung).
    pub first_seen: Instant,
    /// Anzahl der Frames zwischen dem zuletzt gelieferten und diesem, die fehlen.
    pub missed_before: u32,
}

struct Partial {
    hdr: ShardHeader,
    shards: Vec<Option<Vec<u8>>>,
    have: usize,
    first_seen: Instant,
}

#[derive(Default)]
pub struct Reassembler {
    pending: BTreeMap<u32, Partial>,
    last_delivered: Option<u32>,
}

impl Reassembler {
    pub fn new() -> Self {
        Self::default()
    }

    /// Nimmt einen Shard-Blob entgegen. Liefert einen Frame, sobald er vollständig
    /// (oder per FEC rekonstruierbar) ist. Ältere unvollständige Frames werden verworfen.
    pub fn push(&mut self, blob: &[u8], now: Instant) -> Result<Option<Frame>> {
        let h = ShardHeader::parse(blob)?;
        let payload = &blob[SHARD_HEADER..];
        let (k, m) = (h.k as usize, h.m as usize);
        if k == 0 || k > MAX_K || k + m > 255 && m > 0 || h.idx as usize >= k + m || payload.is_empty() {
            return Err(Error::Protocol("ungültiger Shard-Header".into()));
        }
        if let Some(last) = self.last_delivered {
            if h.frame_id.wrapping_sub(last) as i32 <= 0 {
                return Ok(None); // alt oder doppelt
            }
        }
        let p = self.pending.entry(h.frame_id).or_insert_with(|| Partial {
            hdr: h,
            shards: vec![None; k + m],
            have: 0,
            first_seen: now,
        });
        if p.hdr.k != h.k || p.hdr.m != h.m || p.hdr.frame_len != h.frame_len {
            return Err(Error::Protocol("widersprüchliche Shard-Header".into()));
        }
        if p.shards[h.idx as usize].is_none() {
            p.shards[h.idx as usize] = Some(payload.to_vec());
            p.have += 1;
        }
        if p.have < k {
            if self.pending.len() > 64 {
                let first = *self.pending.keys().next().unwrap();
                self.pending.remove(&first);
            }
            return Ok(None);
        }

        let mut p = self.pending.remove(&h.frame_id).unwrap();
        let shard_len = p.shards.iter().flatten().next().map(|s| s.len()).unwrap_or(0);
        if p.shards.iter().flatten().any(|s| s.len() != shard_len) {
            return Err(Error::Protocol("ungleiche Shard-Längen".into()));
        }
        if p.shards[..k].iter().any(|s| s.is_none()) {
            let rs = ReedSolomon::new(k, m).map_err(|e| Error::Protocol(e.to_string()))?;
            rs.reconstruct_data(&mut p.shards).map_err(|e| Error::Protocol(format!("FEC: {e:?}")))?;
        }
        let mut data = Vec::with_capacity(k * shard_len);
        for s in &p.shards[..k] {
            data.extend_from_slice(s.as_ref().ok_or_else(|| Error::Protocol("Shard fehlt".into()))?);
        }
        data.truncate(p.hdr.frame_len as usize);

        let missed = match self.last_delivered {
            Some(last) => h.frame_id.wrapping_sub(last).saturating_sub(1),
            None => 0,
        };
        self.last_delivered = Some(h.frame_id);
        // Alles Ältere ist überholt.
        self.pending.retain(|id, _| (*id).wrapping_sub(h.frame_id) as i32 > 0);

        Ok(Some(Frame {
            frame_id: h.frame_id,
            data,
            flags: p.hdr.flags,
            monitor: p.hdr.monitor,
            host_us: p.hdr.host_us,
            first_seen: p.first_seen,
            missed_before: missed,
        }))
    }

    /// Entfernt unvollständige Frames, die älter als `max_age` sind. Gibt zurück, wie
    /// viele verworfen wurden (>0 ⇒ Datenverlust ⇒ Keyframe anfordern).
    pub fn expire(&mut self, now: Instant, max_age: std::time::Duration) -> usize {
        let before = self.pending.len();
        self.pending.retain(|_, p| now.duration_since(p.first_seen) <= max_age);
        before - self.pending.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(len: usize, seed: u8) -> Vec<u8> {
        (0..len).map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed)).collect()
    }

    #[test]
    fn roundtrip_no_loss() {
        for len in [1, 100, 1150, 1151, 5000, 70_000] {
            let d = frame(len, 7);
            let shards = packetize(1, &d, FLAG_KEY, 0, 1234, 10);
            let mut r = Reassembler::new();
            let mut out = None;
            for s in &shards {
                if let Some(f) = r.push(s, Instant::now()).unwrap() {
                    out = Some(f);
                    break;
                }
            }
            let f = out.expect("Frame");
            assert_eq!(f.data, d, "len={len}");
            assert_eq!(f.flags, FLAG_KEY);
            assert_eq!(f.host_us, 1234);
        }
    }

    #[test]
    fn recovers_from_loss_with_fec() {
        let d = frame(30_000, 3);
        let shards = packetize(5, &d, 0, 0, 0, 20);
        let k = d.len().div_ceil(SHARD_PAYLOAD);
        let m = (k * 20).div_ceil(100);
        assert_eq!(shards.len(), k + m);
        // Verliere m Shards (die ersten Datenshards) → muss noch rekonstruierbar sein.
        let mut r = Reassembler::new();
        let mut got = None;
        for s in shards.iter().skip(m) {
            if let Some(f) = r.push(s, Instant::now()).unwrap() {
                got = Some(f);
            }
        }
        assert_eq!(got.expect("rekonstruiert").data, d);
    }

    #[test]
    fn too_much_loss_drops_frame() {
        let d = frame(30_000, 3);
        let shards = packetize(5, &d, 0, 0, 0, 10);
        let m = (shards.len() as f32 * 0.5) as usize;
        let mut r = Reassembler::new();
        for s in shards.iter().skip(m) {
            assert!(r.push(s, Instant::now()).unwrap().is_none());
        }
        let later = Instant::now() + std::time::Duration::from_millis(500);
        assert_eq!(r.expire(later, std::time::Duration::from_millis(100)), 1);
    }

    #[test]
    fn detects_gap_and_ignores_old() {
        let mut r = Reassembler::new();
        let f1 = packetize(1, &frame(500, 1), 0, 0, 0, 0);
        let f3 = packetize(3, &frame(500, 3), 0, 0, 0, 0);
        let f2 = packetize(2, &frame(500, 2), 0, 0, 0, 0);
        assert_eq!(r.push(&f1[0], Instant::now()).unwrap().unwrap().missed_before, 0);
        assert_eq!(r.push(&f3[0], Instant::now()).unwrap().unwrap().missed_before, 1);
        assert!(r.push(&f2[0], Instant::now()).unwrap().is_none()); // zu spät
    }

    #[test]
    fn large_frames_skip_fec() {
        let d = frame(400_000, 9);
        let shards = packetize(1, &d, 0, 0, 0, 10);
        assert_eq!(shards.len(), d.len().div_ceil(SHARD_PAYLOAD)); // keine Parität
    }

    #[test]
    fn rejects_garbage_header() {
        let mut r = Reassembler::new();
        assert!(r.push(&[0u8; 25], Instant::now()).is_err());
    }
}
