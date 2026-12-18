//! Webcam für Zenview (Windows): Aufnahme der Client-Kamera, JPEG-Wandlung (WIC, ohne Zusatzsoftware) und die
//! Host-Seite der virtuellen Kamera („Zenview Kamera“, Windows 11).

pub const SOURCE_CLSID: &str = "{C5D0F2A1-6B3E-4A7D-8C19-2E4F6A8B0D13}";
pub const CAMERA_NAME: &str = "Zenview Kamera";
pub const DLL_NAME: &str = "zenview-vcam.dll";

#[cfg(windows)]
pub mod capture;
#[cfg(windows)]
pub mod jpeg;
#[cfg(windows)]
pub mod mapfile;
#[cfg(windows)]
pub mod vcam;
