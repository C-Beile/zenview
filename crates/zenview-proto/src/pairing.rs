//! Koppeln per PIN.
//!
//! Ablauf (über TCP): SPAKE2 (symmetrisch) mit der PIN als Passwort → gemeinsamer
//! Schlüssel K. Danach schickt jede Seite ihren dauerhaften öffentlichen Schlüssel
//! und Gerätenamen, verschlüsselt unter K. Ist die PIN falsch, schlägt die
//! Entschlüsselung fehl. Die PIN wird nie übertragen und lässt sich aus dem
//! Mitschnitt nicht offline erraten; nur Online-Versuche sind möglich (Host
//! begrenzt diese).

use crate::framing::{read_frame, write_frame};
use crate::{Error, Result};
use blake2::{Blake2s256, Digest};
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use serde::{Deserialize, Serialize};
use spake2::{Ed25519Group, Identity, Password, Spake2};
use std::io::{Read, Write};

const PAIR_ID: &[u8] = b"zenview-pairing-v1";

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct PeerInfo {
    pub public: [u8; 32],
    pub name: String,
}

fn derive(key: &[u8]) -> [u8; 32] {
    let mut h = Blake2s256::new();
    h.update(b"zenview-pair-enc-v1");
    h.update(key);
    h.finalize().into()
}

fn seal(k: &[u8; 32], role: u8, msg: &PeerInfo) -> Result<Vec<u8>> {
    let c = ChaCha20Poly1305::new(Key::from_slice(k));
    let pt = postcard::to_stdvec(msg)?;
    c.encrypt(Nonce::from_slice(&[role; 12]), pt.as_slice()).map_err(|_| Error::PairingFailed)
}

fn open(k: &[u8; 32], role: u8, ct: &[u8]) -> Result<PeerInfo> {
    let c = ChaCha20Poly1305::new(Key::from_slice(k));
    let pt = c.decrypt(Nonce::from_slice(&[role; 12]), ct).map_err(|_| Error::PairingFailed)?;
    Ok(postcard::from_bytes(&pt)?)
}

fn start(pin: &str) -> (Spake2<Ed25519Group>, Vec<u8>) {
    Spake2::<Ed25519Group>::start_symmetric(&Password::new(pin.as_bytes()), &Identity::new(PAIR_ID))
}

/// Client-Seite. Gibt die Daten des Hosts zurück.
pub fn pair_initiator<S: Read + Write>(s: &mut S, pin: &str, me: &PeerInfo) -> Result<PeerInfo> {
    let (state, out) = start(pin);
    write_frame(s, &out)?;
    let inbound = read_frame(s).map_err(|_| Error::Protocol("Der Host hat die Verbindung beendet, ohne zu antworten. Läuft dort dieselbe Zenview-Version?".into()))?;
    // Der Host kann vor dem PIN-Austausch einen Grund melden (keine Einladung, abgelaufen …).
    if let Some(reason) = inbound.strip_prefix(ERR_PREFIX) {
        return Err(Error::Protocol(format!("Host: {}", String::from_utf8_lossy(reason))));
    }
    let key = state.finish(&inbound).map_err(|_| Error::PairingFailed)?;
    let k = derive(&key);
    write_frame(s, &seal(&k, 1, me)?)?;
    // Falsche PIN: der Host kann nicht entschlüsseln und bricht ab → EOF.
    let reply = read_frame(s).map_err(|_| Error::Protocol("Falsche PIN – oder die Einladung ist abgelaufen bzw. die 3 Versuche sind verbraucht. Am Host eine neue Einladung erstellen.".into()))?;
    if let Ok(info) = open(&k, 3, &reply) {
        return Err(Error::Protocol(format!("Der Host hat das Koppeln abgelehnt: {}", info.name)));
    }
    open(&k, 2, &reply)
}

/// Vor dem PIN-Austausch: der Host meldet einen Grund (unverschlüsselt, enthält keine Geheimnisse).
pub const ERR_PREFIX: &[u8] = b"ZVERR:";

pub fn send_refusal<S: Write>(s: &mut S, reason: &str) {
    let mut m = ERR_PREFIX.to_vec();
    m.extend_from_slice(reason.as_bytes());
    let _ = write_frame(s, &m);
}

/// Host-Seite. `approve` wird erst aufgerufen, wenn die PIN stimmt; es entscheidet (ggf. nach
/// Rückfrage am Host), ob und unter welchem Besitzer das Gerät aufgenommen wird. Nur bei `true`
/// erhält der Client die Daten des Hosts.
pub fn pair_responder<S: Read + Write>(s: &mut S, pin: &str, me: &PeerInfo, approve: impl FnOnce(&PeerInfo) -> std::result::Result<(), String>) -> Result<PeerInfo> {
    let (state, out) = start(pin);
    let inbound = read_frame(s)?;
    write_frame(s, &out)?;
    let key = state.finish(&inbound).map_err(|_| Error::PairingFailed)?;
    let k = derive(&key);
    let hello = read_frame(s)?;
    let peer = open(&k, 1, &hello)?; // schlägt bei falscher PIN fehl
    if let Err(reason) = approve(&peer) {
        // Nach richtiger PIN darf der Client den Grund erfahren (verschlüsselt).
        let _ = write_frame(s, &seal(&k, 3, &PeerInfo { public: [0; 32], name: reason })?);
        return Err(Error::PairingFailed);
    }
    write_frame(s, &seal(&k, 2, me)?)?;
    Ok(peer)
}

/// Erzeugt eine zufällige 6-stellige PIN.
pub fn random_pin() -> String {
    use rand::Rng;
    format!("{:06}", rand::rngs::OsRng.gen_range(0..1_000_000u32))
}
