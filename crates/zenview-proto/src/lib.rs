//! Zenview-Protokoll: alles, was Host und Client gemeinsam brauchen und
//! plattformunabhängig ist (Krypto, Koppeln, Paketierung, FEC, Steuernachrichten).
//!
//! Dieser Crate enthält keinen Windows-Code und wird in CI auf Linux getestet.

pub mod access;
pub mod audio;
pub mod camera;
pub mod clientnet;
pub mod clipboard;
pub mod control;
pub mod cursor;
pub mod discover;
pub mod error;
pub mod framing;
pub mod h264;
pub mod hostnet;
pub mod keys;
pub mod media;
pub mod monitors;
pub mod pairing;
pub mod protect;
pub mod session;
pub mod settings;
pub mod store;
pub mod theme;
pub mod video;

pub use error::{Error, Result};

/// Protokollversion. Wird im Verbindungs-Preamble geprüft.
pub const PROTOCOL_VERSION: u8 = 4;
/// Standard-Port (TCP für Steuerung, UDP für Medien).
pub const DEFAULT_PORT: u16 = 47990;

#[cfg(test)]
mod tests;
