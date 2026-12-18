//! Zenview-Host (Windows): Capture, NVENC-Encoding, Eingabe-Injektion, Zugriffssteuerung.
#![cfg(windows)]

pub mod banner;
pub mod camhub;
pub mod gfx;
pub mod input;
pub mod nvenc;
pub mod nvenc_sys;
pub mod server;
pub mod vdisplay;
