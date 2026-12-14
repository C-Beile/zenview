//! NVENC-Bindings (Video Codec SDK 12.1, von nvidia-video-codec-sdk 0.4.0 / MIT übernommen,
//! siehe THIRD_PARTY.md). Die `extern`-Funktionen wurden entfernt: `nvEncodeAPI64.dll`
//! wird zur Laufzeit geladen, damit weder CUDA-Toolkit noch .lib-Dateien nötig sind.
#![allow(warnings)]
pub mod bindings;
pub mod guid;
pub mod version;
pub use bindings::*;
