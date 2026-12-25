//! Ohne Kamera-Übertragung (macOS): der Thread hat nichts zu tun.
use crate::state::Shared;
use std::sync::Arc;
use zenview_proto::media::MediaCrypto;

pub fn cam_thread(_shared: Arc<Shared>, _crypto: MediaCrypto, _device: String) {}
