//! UDP-Medienpakete: [kind u8][session_id u32][seq u64] + ChaCha20-Poly1305(Nutzdaten).
//! Der Header ist als zusätzliche authentifizierte Daten (AAD) gebunden.
//! Die Nonce besteht aus der Sequenznummer; jede Richtung hat einen eigenen Schlüssel.

use crate::session::{MediaKeys, Role};
use crate::{Error, Result};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};

pub const KIND_HELLO: u8 = 1;
pub const KIND_VIDEO: u8 = 2;
/// Host → Client: Ton des Hosts (PCM, siehe `audio`).
pub const KIND_AUDIO: u8 = 3;
/// Client → Host: Mikrofon des Clients.
pub const KIND_MIC: u8 = 4;
pub const HEADER: usize = 13;
pub const TAG: usize = 16;

pub struct MediaCrypto {
    tx: ChaCha20Poly1305,
    rx: ChaCha20Poly1305,
    pub session_id: u32,
}

impl MediaCrypto {
    pub fn new(keys: &MediaKeys, role: Role) -> Self {
        let (t, r) = match role {
            Role::Client => (keys.client_to_host, keys.host_to_client),
            Role::Host => (keys.host_to_client, keys.client_to_host),
        };
        MediaCrypto {
            tx: ChaCha20Poly1305::new(Key::from_slice(&t)),
            rx: ChaCha20Poly1305::new(Key::from_slice(&r)),
            session_id: keys.session_id,
        }
    }

    fn nonce(seq: u64) -> [u8; 12] {
        let mut n = [0u8; 12];
        n[4..].copy_from_slice(&seq.to_be_bytes());
        n
    }

    pub fn seal(&self, kind: u8, seq: u64, payload: &[u8]) -> Vec<u8> {
        let mut pkt = Vec::with_capacity(HEADER + payload.len() + TAG);
        pkt.push(kind);
        pkt.extend_from_slice(&self.session_id.to_be_bytes());
        pkt.extend_from_slice(&seq.to_be_bytes());
        let ct = self
            .tx
            .encrypt(Nonce::from_slice(&Self::nonce(seq)), Payload { msg: payload, aad: &pkt[..HEADER] })
            .expect("ChaCha20-Poly1305 encrypt");
        pkt.extend_from_slice(&ct);
        pkt
    }

    /// Gibt (kind, seq, Klartext) zurück oder einen Fehler, wenn Tag/Session nicht passen.
    pub fn open(&self, pkt: &[u8]) -> Result<(u8, u64, Vec<u8>)> {
        if pkt.len() < HEADER + TAG {
            return Err(Error::Protocol("Paket zu kurz".into()));
        }
        let kind = pkt[0];
        let sid = u32::from_be_bytes(pkt[1..5].try_into().unwrap());
        if sid != self.session_id {
            return Err(Error::Protocol("fremde Session".into()));
        }
        let seq = u64::from_be_bytes(pkt[5..13].try_into().unwrap());
        let pt = self
            .rx
            .decrypt(Nonce::from_slice(&Self::nonce(seq)), Payload { msg: &pkt[HEADER..], aad: &pkt[..HEADER] })
            .map_err(|_| Error::Crypto("Paket-Authentifizierung fehlgeschlagen".into()))?;
        Ok((kind, seq, pt))
    }
}
