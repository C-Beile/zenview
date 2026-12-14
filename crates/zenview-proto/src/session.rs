//! Sitzungsaufbau: Noise_IK (X25519, ChaChaPoly, BLAKE2s).
//!
//! Der Client kennt den öffentlichen Schlüssel des Hosts (aus dem Koppeln) und
//! sendet seinen eigenen verschlüsselt mit. Der Host akzeptiert nur Schlüssel,
//! die er beim Koppeln gespeichert hat. Aus dem Handshake-Hash werden zusätzlich
//! getrennte Schlüssel für den UDP-Medienkanal abgeleitet.

use crate::framing::{read_frame, write_frame};
use crate::{Error, Result};
use blake2::{Blake2s256, Digest};
use serde::{de::DeserializeOwned, Serialize};
use snow::{Builder, StatelessTransportState};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Arc;

const PARAMS: &str = "Noise_IK_25519_ChaChaPoly_BLAKE2s";

#[derive(Clone)]
pub struct Keys {
    pub private: [u8; 32],
    pub public: [u8; 32],
}

pub fn generate_keys() -> Result<Keys> {
    let kp = Builder::new(PARAMS.parse()?).generate_keypair()?;
    Ok(Keys {
        private: kp.private.try_into().map_err(|_| Error::Crypto("Schlüssellänge".into()))?,
        public: kp.public.try_into().map_err(|_| Error::Crypto("Schlüssellänge".into()))?,
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    Client,
    Host,
}

pub struct Established {
    pub transport: Arc<StatelessTransportState>,
    pub handshake_hash: [u8; 32],
    pub peer_public: [u8; 32],
    pub role: Role,
}

fn to32(v: &[u8]) -> Result<[u8; 32]> {
    v.try_into().map_err(|_| Error::Crypto("Schlüssellänge".into()))
}

pub fn handshake_initiator<S: Read + Write>(s: &mut S, me: &Keys, host_public: &[u8; 32]) -> Result<Established> {
    let mut hs = Builder::new(PARAMS.parse()?)
        .local_private_key(&me.private)?
        .remote_public_key(host_public)?
        .build_initiator()?;
    let mut buf = vec![0u8; 1024];
    let n = hs.write_message(&[], &mut buf)?;
    write_frame(s, &buf[..n])?;
    let reply = read_frame(s)?;
    hs.read_message(&reply, &mut buf)?;
    let hash = to32(hs.get_handshake_hash())?;
    Ok(Established {
        transport: Arc::new(hs.into_stateless_transport_mode()?),
        handshake_hash: hash,
        peer_public: *host_public,
        role: Role::Client,
    })
}

/// `authorize` bekommt den öffentlichen Schlüssel des Clients; `false` → Abbruch.
pub fn handshake_responder<S: Read + Write>(
    s: &mut S,
    me: &Keys,
    authorize: impl FnOnce(&[u8; 32]) -> bool,
) -> Result<Established> {
    let mut hs = Builder::new(PARAMS.parse()?).local_private_key(&me.private)?.build_responder()?;
    let mut buf = vec![0u8; 1024];
    let first = read_frame(s)?;
    hs.read_message(&first, &mut buf)?;
    let peer = to32(hs.get_remote_static().ok_or_else(|| Error::Crypto("kein Client-Schlüssel".into()))?)?;
    if !authorize(&peer) {
        return Err(Error::NotPaired);
    }
    let n = hs.write_message(&[], &mut buf)?;
    write_frame(s, &buf[..n])?;
    let hash = to32(hs.get_handshake_hash())?;
    Ok(Established {
        transport: Arc::new(hs.into_stateless_transport_mode()?),
        handshake_hash: hash,
        peer_public: peer,
        role: Role::Host,
    })
}

// ---------------------------------------------------------------------------
// Verschlüsselter Steuerkanal über TCP

pub struct SecureSender {
    stream: TcpStream,
    st: Arc<StatelessTransportState>,
    ctr: u64,
}

pub struct SecureReceiver {
    stream: TcpStream,
    st: Arc<StatelessTransportState>,
    ctr: u64,
}

pub fn split(stream: TcpStream, est: &Established) -> Result<(SecureSender, SecureReceiver)> {
    stream.set_nodelay(true)?;
    let rx = stream.try_clone()?;
    Ok((
        SecureSender { stream, st: est.transport.clone(), ctr: 0 },
        SecureReceiver { stream: rx, st: est.transport.clone(), ctr: 0 },
    ))
}

impl SecureSender {
    pub fn send<M: Serialize>(&mut self, msg: &M) -> Result<()> {
        let pt = postcard::to_stdvec(msg)?;
        if pt.len() > 65000 {
            return Err(Error::Protocol("Nachricht zu groß".into()));
        }
        let mut out = vec![0u8; pt.len() + 16];
        let n = self.st.write_message(self.ctr, &pt, &mut out)?;
        self.ctr += 1;
        write_frame(&mut self.stream, &out[..n])
    }

    pub fn shutdown(&self) {
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }
}

impl SecureReceiver {
    pub fn recv<M: DeserializeOwned>(&mut self) -> Result<M> {
        let ct = read_frame(&mut self.stream)?;
        let mut out = vec![0u8; ct.len()];
        let n = self.st.read_message(self.ctr, &ct, &mut out)?;
        self.ctr += 1;
        Ok(postcard::from_bytes(&out[..n])?)
    }

    pub fn set_read_timeout(&self, d: Option<std::time::Duration>) -> Result<()> {
        self.stream.set_read_timeout(d)?;
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Schlüssel für den UDP-Medienkanal

pub struct MediaKeys {
    pub client_to_host: [u8; 32],
    pub host_to_client: [u8; 32],
    pub session_id: u32,
}

fn kdf(hash: &[u8; 32], label: &[u8]) -> [u8; 32] {
    let mut h = Blake2s256::new();
    h.update(b"zenview-media-v1");
    h.update(hash);
    h.update(label);
    h.finalize().into()
}

impl MediaKeys {
    pub fn derive(hash: &[u8; 32]) -> MediaKeys {
        let sid = kdf(hash, b"session-id");
        MediaKeys {
            client_to_host: kdf(hash, b"c2h"),
            host_to_client: kdf(hash, b"h2c"),
            session_id: u32::from_be_bytes([sid[0], sid[1], sid[2], sid[3]]),
        }
    }
}
