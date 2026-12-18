#![allow(unused_unsafe)]
//! Direkter NVENC-Encoder (H.264) über D3D11-NV12-Texturen, Ultra-Low-Latency.
//!
//! Ablauf je Frame: Textur mappen → nvEncEncodePicture (synchron) → Bitstream sperren,
//! kopieren, freigeben → unmappen. Keine B-Frames, endloses GOP, IDR nur auf Anforderung,
//! SPS/PPS bei jedem IDR, CBR mit 1-Frame-VBV.

use crate::nvenc_sys::*;
use anyhow::{anyhow, bail, Context, Result};
use libloading::{Library, Symbol};
use std::ffi::{c_void, CStr};
use std::mem::zeroed;
use std::ptr::null_mut;
use windows::core::Interface;
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};

pub struct EncodedFrame {
    pub data: Vec<u8>,
    pub keyframe: bool,
}

pub struct Encoder {
    _lib: Library,
    api: NV_ENCODE_API_FUNCTION_LIST,
    enc: *mut c_void,
    registered: NV_ENC_REGISTERED_PTR,
    bitstream: NV_ENC_OUTPUT_PTR,
    width: u32,
    height: u32,
    frame_idx: u32,
    _tex: ID3D11Texture2D,
    _dev: ID3D11Device,
}

// Der Encoder wird nur von einem Thread benutzt, darf aber dorthin verschoben werden.
unsafe impl Send for Encoder {}

macro_rules! call {
    ($self:expr, $f:ident($($a:expr),*)) => {{
        let f = $self.api.$f.ok_or_else(|| anyhow!(concat!(stringify!($f), " nicht verfügbar")))?;
        let st = unsafe { f($($a),*) };
        $self.check(st, stringify!($f))?;
    }};
}

impl Encoder {
    pub fn new(dev: &ID3D11Device, nv12: &ID3D11Texture2D, width: u32, height: u32, fps: u32, bitrate_kbps: u32) -> Result<Encoder> {
        unsafe {
            let lib = Library::new("nvEncodeAPI64.dll")
                .context("nvEncodeAPI64.dll nicht gefunden – NVIDIA-Grafiktreiber installiert?")?;

            // Treiber-Versionsprüfung für eine verständliche Fehlermeldung.
            let get_max: Symbol<unsafe extern "C" fn(*mut u32) -> NVENCSTATUS> = lib.get(b"NvEncodeAPIGetMaxSupportedVersion\0")?;
            let mut maxv = 0u32;
            get_max(&mut maxv);
            let need = (NVENCAPI_MAJOR_VERSION << 4) | NVENCAPI_MINOR_VERSION;
            if maxv < need {
                bail!("NVIDIA-Treiber zu alt für NVENC API {}.{} (Treiber unterstützt 0x{maxv:x}). Bitte Treiber aktualisieren.", NVENCAPI_MAJOR_VERSION, NVENCAPI_MINOR_VERSION);
            }

            let create: Symbol<unsafe extern "C" fn(*mut NV_ENCODE_API_FUNCTION_LIST) -> NVENCSTATUS> = lib.get(b"NvEncodeAPICreateInstance\0")?;
            // Hinweis: zeroed() auf C-Strukturen mit Enums; alle relevanten Felder werden vor Gebrauch gesetzt.
            let mut api: NV_ENCODE_API_FUNCTION_LIST = zeroed();
            api.version = NV_ENCODE_API_FUNCTION_LIST_VER;
            if create(&mut api) != NVENCSTATUS::NV_ENC_SUCCESS {
                bail!("NvEncodeAPICreateInstance fehlgeschlagen");
            }

            let mut me = Encoder {
                _lib: lib,
                api,
                enc: null_mut(),
                registered: null_mut(),
                bitstream: null_mut(),
                width,
                height,
                frame_idx: 0,
                _tex: nv12.clone(),
                _dev: dev.clone(),
            };
            me.open(dev, nv12, fps, bitrate_kbps)?;
            Ok(me)
        }
    }

    fn check(&self, st: NVENCSTATUS, what: &str) -> Result<()> {
        if st == NVENCSTATUS::NV_ENC_SUCCESS {
            return Ok(());
        }
        let mut msg = String::new();
        if let Some(f) = self.api.nvEncGetLastErrorString {
            if !self.enc.is_null() {
                let p = unsafe { f(self.enc) };
                if !p.is_null() {
                    msg = unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned();
                }
            }
        }
        Err(anyhow!("NVENC {what} fehlgeschlagen: {st:?} {msg}"))
    }

    unsafe fn open(&mut self, dev: &ID3D11Device, nv12: &ID3D11Texture2D, fps: u32, bitrate_kbps: u32) -> Result<()> {
        let mut open: NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS = zeroed();
        open.version = NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS_VER;
        open.deviceType = NV_ENC_DEVICE_TYPE::NV_ENC_DEVICE_TYPE_DIRECTX;
        open.device = dev.as_raw();
        open.apiVersion = NVENCAPI_VERSION;
        let mut enc: *mut c_void = null_mut();
        let f = self.api.nvEncOpenEncodeSessionEx.ok_or_else(|| anyhow!("nvEncOpenEncodeSessionEx fehlt"))?;
        let st = f(&mut open, &mut enc);
        self.enc = enc;
        self.check(st, "nvEncOpenEncodeSessionEx")?;

        // Preset P1 + Ultra-Low-Latency als Ausgangsbasis.
        let mut preset: NV_ENC_PRESET_CONFIG = zeroed();
        preset.version = NV_ENC_PRESET_CONFIG_VER;
        preset.presetCfg.version = NV_ENC_CONFIG_VER;
        call!(self, nvEncGetEncodePresetConfigEx(
            self.enc, NV_ENC_CODEC_H264_GUID, NV_ENC_PRESET_P1_GUID,
            NV_ENC_TUNING_INFO::NV_ENC_TUNING_INFO_ULTRA_LOW_LATENCY, &mut preset));
        let mut cfg = preset.presetCfg;
        cfg.profileGUID = NV_ENC_H264_PROFILE_HIGH_GUID;
        cfg.gopLength = NVENC_INFINITE_GOPLENGTH;
        cfg.frameIntervalP = 1; // keine B-Frames
        let bits = bitrate_kbps.saturating_mul(1000);
        cfg.rcParams.rateControlMode = NV_ENC_PARAMS_RC_MODE::NV_ENC_PARAMS_RC_CBR;
        cfg.rcParams.averageBitRate = bits;
        cfg.rcParams.maxBitRate = bits;
        let vbv = (bits / fps.max(1)).max(100_000);
        cfg.rcParams.vbvBufferSize = vbv;
        cfg.rcParams.vbvInitialDelay = vbv;
        cfg.rcParams.multiPass = NV_ENC_MULTI_PASS::NV_ENC_MULTI_PASS_DISABLED;
        {
            let h = &mut cfg.encodeCodecConfig.h264Config;
            h.set_repeatSPSPPS(1);
            h.idrPeriod = NVENC_INFINITE_GOPLENGTH;
            h.chromaFormatIDC = 1;
            // Farbraum im Bitstream deklarieren: BT.709, Studio-Range (passt zum Konverter).
            h.h264VUIParameters.videoSignalTypePresentFlag = 1;
            h.h264VUIParameters.videoFormat = NV_ENC_VUI_VIDEO_FORMAT::NV_ENC_VUI_VIDEO_FORMAT_UNSPECIFIED;
            h.h264VUIParameters.videoFullRangeFlag = 0;
            h.h264VUIParameters.colourDescriptionPresentFlag = 1;
            h.h264VUIParameters.colourPrimaries = NV_ENC_VUI_COLOR_PRIMARIES::NV_ENC_VUI_COLOR_PRIMARIES_BT709;
            h.h264VUIParameters.transferCharacteristics = NV_ENC_VUI_TRANSFER_CHARACTERISTIC::NV_ENC_VUI_TRANSFER_CHARACTERISTIC_BT709;
            h.h264VUIParameters.colourMatrix = NV_ENC_VUI_MATRIX_COEFFS::NV_ENC_VUI_MATRIX_COEFFS_BT709;
        }

        let mut init: NV_ENC_INITIALIZE_PARAMS = zeroed();
        init.version = NV_ENC_INITIALIZE_PARAMS_VER;
        init.encodeGUID = NV_ENC_CODEC_H264_GUID;
        init.presetGUID = NV_ENC_PRESET_P1_GUID;
        init.encodeWidth = self.width;
        init.encodeHeight = self.height;
        init.darWidth = self.width;
        init.darHeight = self.height;
        init.frameRateNum = fps;
        init.frameRateDen = 1;
        init.enablePTD = 1;
        init.encodeConfig = &mut cfg;
        init.tuningInfo = NV_ENC_TUNING_INFO::NV_ENC_TUNING_INFO_ULTRA_LOW_LATENCY;
        init.bufferFormat = NV_ENC_BUFFER_FORMAT::NV_ENC_BUFFER_FORMAT_NV12;
        call!(self, nvEncInitializeEncoder(self.enc, &mut init));

        let mut reg: NV_ENC_REGISTER_RESOURCE = zeroed();
        reg.version = NV_ENC_REGISTER_RESOURCE_VER;
        reg.resourceType = NV_ENC_INPUT_RESOURCE_TYPE::NV_ENC_INPUT_RESOURCE_TYPE_DIRECTX;
        reg.width = self.width;
        reg.height = self.height;
        reg.pitch = 0;
        reg.resourceToRegister = nv12.as_raw();
        reg.bufferFormat = NV_ENC_BUFFER_FORMAT::NV_ENC_BUFFER_FORMAT_NV12;
        reg.bufferUsage = NV_ENC_BUFFER_USAGE::NV_ENC_INPUT_IMAGE;
        call!(self, nvEncRegisterResource(self.enc, &mut reg));
        self.registered = reg.registeredResource;

        let mut bs: NV_ENC_CREATE_BITSTREAM_BUFFER = zeroed();
        bs.version = NV_ENC_CREATE_BITSTREAM_BUFFER_VER;
        call!(self, nvEncCreateBitstreamBuffer(self.enc, &mut bs));
        self.bitstream = bs.bitstreamBuffer;
        Ok(())
    }

    /// Codiert den aktuellen Inhalt der registrierten NV12-Textur.
    pub fn encode(&mut self, force_idr: bool) -> Result<EncodedFrame> {
        unsafe {
            let mut map: NV_ENC_MAP_INPUT_RESOURCE = zeroed();
            map.version = NV_ENC_MAP_INPUT_RESOURCE_VER;
            map.registeredResource = self.registered;
            call!(self, nvEncMapInputResource(self.enc, &mut map));

            let mut pic: NV_ENC_PIC_PARAMS = zeroed();
            pic.version = NV_ENC_PIC_PARAMS_VER;
            pic.inputWidth = self.width;
            pic.inputHeight = self.height;
            pic.inputPitch = 0;
            pic.inputBuffer = map.mappedResource;
            pic.outputBitstream = self.bitstream;
            pic.bufferFmt = map.mappedBufferFmt;
            pic.pictureStruct = NV_ENC_PIC_STRUCT::NV_ENC_PIC_STRUCT_FRAME;
            pic.inputTimeStamp = self.frame_idx as u64;
            pic.frameIdx = self.frame_idx;
            if force_idr || self.frame_idx == 0 {
                pic.encodePicFlags = (NV_ENC_PIC_FLAGS::NV_ENC_PIC_FLAG_FORCEIDR.0 as u32) | (NV_ENC_PIC_FLAGS::NV_ENC_PIC_FLAG_OUTPUT_SPSPPS.0 as u32);
            }
            self.frame_idx = self.frame_idx.wrapping_add(1);

            let enc_res = (|| -> Result<EncodedFrame> {
                call!(self, nvEncEncodePicture(self.enc, &mut pic));
                let mut lock: NV_ENC_LOCK_BITSTREAM = zeroed();
                lock.version = NV_ENC_LOCK_BITSTREAM_VER;
                lock.outputBitstream = self.bitstream;
                call!(self, nvEncLockBitstream(self.enc, &mut lock));
                let data = std::slice::from_raw_parts(lock.bitstreamBufferPtr as *const u8, lock.bitstreamSizeInBytes as usize).to_vec();
                let key = lock.pictureType == NV_ENC_PIC_TYPE::NV_ENC_PIC_TYPE_IDR || lock.pictureType == NV_ENC_PIC_TYPE::NV_ENC_PIC_TYPE_I;
                call!(self, nvEncUnlockBitstream(self.enc, self.bitstream));
                Ok(EncodedFrame { data, keyframe: key })
            })();

            // Unmap immer, auch bei Fehler.
            if let Some(f) = self.api.nvEncUnmapInputResource {
                f(self.enc, map.mappedResource);
            }
            enc_res
        }
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        unsafe {
            if !self.enc.is_null() {
                if !self.bitstream.is_null() {
                    if let Some(f) = self.api.nvEncDestroyBitstreamBuffer {
                        f(self.enc, self.bitstream);
                    }
                }
                if !self.registered.is_null() {
                    if let Some(f) = self.api.nvEncUnregisterResource {
                        f(self.enc, self.registered);
                    }
                }
                if let Some(f) = self.api.nvEncDestroyEncoder {
                    f(self.enc);
                }
            }
        }
    }
}
