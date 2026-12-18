//! NVENC-Bindings (Video Codec SDK 12.1, von nvidia-video-codec-sdk 0.4.0 / MIT übernommen,
//! siehe THIRD_PARTY.md). Die `extern`-Funktionen wurden entfernt: `nvEncodeAPI64.dll`
//! wird zur Laufzeit geladen, damit weder CUDA-Toolkit noch .lib-Dateien nötig sind.
#![allow(warnings)]
pub mod bindings;
pub mod guid;
pub mod version;
pub use bindings::*;

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::zeroed;

    /// Regression: `zeroed()` auf Strukturen mit Rust-Enums ohne 0-Wert panikt in neuen Rust-Versionen
    /// („attempted to zero-initialize type …“). Die Bindings nutzen deshalb Newtype-Konstanten statt Enums.
    #[test]
    fn nvenc_structs_are_zero_initializable() {
        unsafe {
            let _: NV_ENCODE_API_FUNCTION_LIST = zeroed();
            let _: NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS = zeroed();
            let _: NV_ENC_PRESET_CONFIG = zeroed();
            let _: NV_ENC_CONFIG = zeroed();
            let _: NV_ENC_INITIALIZE_PARAMS = zeroed();
            let _: NV_ENC_REGISTER_RESOURCE = zeroed();
            let _: NV_ENC_CREATE_BITSTREAM_BUFFER = zeroed();
            let _: NV_ENC_MAP_INPUT_RESOURCE = zeroed();
            let _: NV_ENC_PIC_PARAMS = zeroed();
            let _: NV_ENC_LOCK_BITSTREAM = zeroed();
        }
    }
}
