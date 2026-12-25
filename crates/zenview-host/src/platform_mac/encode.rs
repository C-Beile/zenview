//! H.264 über VideoToolbox, auf geringe Verzögerung getrimmt: keine B-Bilder, Keyframes nur auf Anforderung.

use crate::VideoParams;
use anyhow::{anyhow, bail, Result};
use objc2_core_foundation::*;
use objc2_core_media::*;
use objc2_core_video::CVImageBuffer;
use objc2_video_toolbox::*;
use std::ffi::c_void;
use std::ptr::{null, null_mut, NonNull};
use std::sync::Mutex;
use zenview_proto::h264;

type Out = Mutex<Vec<std::result::Result<(Vec<u8>, bool), String>>>;

pub struct Encoder {
    s: CFRetained<VTCompressionSession>,
    /// Ergebnisse des Rückrufs; feste Adresse, solange die Sitzung lebt.
    out: Box<Out>,
    fps: i32,
    n: i64,
}
unsafe impl Send for Encoder {}

unsafe extern "C-unwind" fn done(ctx: *mut c_void, _frame: *mut c_void, status: i32, _flags: VTEncodeInfoFlags, buf: *mut CMSampleBuffer) {
    let out = unsafe { &*(ctx as *const Out) };
    let r = match unsafe { buf.as_ref() } {
        _ if status != 0 => Err(format!("VideoToolbox meldet Fehler {status}")),
        Some(b) => unsafe { to_annexb(b) }.ok_or_else(|| "unlesbares Ergebnis des Encoders".to_string()),
        None => return, // Bild vom Encoder ausgelassen
    };
    out.lock().unwrap().push(r);
}

/// Bitstrom (Längenfelder) → Annex B; bei Keyframes mit SPS/PPS davor, damit jeder Decoder einsteigen kann.
unsafe fn to_annexb(b: &CMSampleBuffer) -> Option<(Vec<u8>, bool)> {
    let data = b.data_buffer()?;
    let mut raw = vec![0u8; data.data_length()];
    if data.copy_data_bytes(0, raw.len(), NonNull::new(raw.as_mut_ptr())?.cast()) != 0 {
        return None;
    }
    let fmt = b.format_description()?;
    let (mut count, mut len_size) = (0usize, 0i32);
    if CMVideoFormatDescriptionGetH264ParameterSetAtIndex(&fmt, 0, null_mut(), null_mut(), &mut count, &mut len_size) != 0 {
        return None;
    }
    let ls = len_size as usize;
    // Keyframe erkennen wir am Bitstrom selbst (verlässlicher als die Zusatzangaben).
    let mut key = false;
    let mut i = 0;
    while i + ls < raw.len() {
        let len = raw[i..i + ls].iter().fold(0usize, |a, x| a << 8 | *x as usize);
        key |= h264::nal_type(&raw[i + ls..]) == h264::NAL_IDR;
        i += ls + len;
    }
    let mut params = Vec::new();
    if key {
        for k in 0..count {
            let (mut p, mut n) = (null::<u8>(), 0usize);
            if CMVideoFormatDescriptionGetH264ParameterSetAtIndex(&fmt, k, &mut p, &mut n, null_mut(), null_mut()) != 0 || p.is_null() {
                return None;
            }
            params.push(std::slice::from_raw_parts(p, n).to_vec());
        }
    }
    h264::avcc_to_annexb(&raw, ls, &params).map(|d| (d, key))
}

impl Encoder {
    pub fn new(p: VideoParams) -> Result<Encoder> {
        // Der Niedriglatenz-Modus (Apple-Chips) ist am besten, wird aber nicht von jedem Mac unterstützt.
        let mut last = anyhow!("kein Encoder");
        for low_latency in [true, false] {
            match Self::open(p, low_latency) {
                Ok(e) => {
                    log::info!("VideoToolbox: H.264 bereit{}", if low_latency { " (Niedriglatenz-Modus)" } else { "" });
                    return Ok(e);
                }
                Err(e) => {
                    log::info!("VideoToolbox{}: {e:#}", if low_latency { " (Niedriglatenz-Modus)" } else { "" });
                    last = e;
                }
            }
        }
        Err(last.context("H.264-Encoder des Macs konnte nicht gestartet werden"))
    }

    fn open(p: VideoParams, low_latency: bool) -> Result<Encoder> {
        unsafe {
            let yes: &CFType = CFBoolean::new(true).as_ref();
            let no: &CFType = CFBoolean::new(false).as_ref();
            let mut keys: Vec<&CFString> = vec![kVTVideoEncoderSpecification_EnableHardwareAcceleratedVideoEncoder];
            if low_latency {
                keys.push(kVTVideoEncoderSpecification_EnableLowLatencyRateControl);
            }
            let spec = CFDictionary::<CFString, CFType>::from_slices(&keys, &vec![yes; keys.len()]);
            let out: Box<Out> = Default::default();
            let mut raw: *mut VTCompressionSession = null_mut();
            let st = VTCompressionSession::create(
                None,
                p.width as i32,
                p.height as i32,
                kCMVideoCodecType_H264,
                Some(spec.as_opaque()),
                None,
                None,
                Some(done),
                (&*out as *const Out as *mut Out).cast(),
                NonNull::from(&mut raw),
            );
            let s = match NonNull::new(raw) {
                Some(s) if st == 0 => CFRetained::from_raw(s),
                _ => bail!("Sitzung nicht möglich (Fehler {st})"),
            };
            let set = |key: &CFString, v: &CFType, must: bool| -> Result<()> {
                let st = VTSessionSetProperty(&*((&*s as *const VTCompressionSession).cast()), key, Some(v));
                if st != 0 {
                    if must {
                        bail!("Eigenschaft {key} abgelehnt (Fehler {st})");
                    }
                    log::debug!("VideoToolbox: {key} nicht unterstützt ({st})");
                }
                Ok(())
            };
            let num = |v: i64| CFNumber::new_i64(v);
            let bits = p.bitrate_kbps as i64 * 1000;
            set(kVTCompressionPropertyKey_RealTime, yes, false)?;
            set(kVTCompressionPropertyKey_AllowFrameReordering, no, false)?;
            set(kVTCompressionPropertyKey_ProfileLevel, kVTProfileLevel_H264_High_AutoLevel.as_ref(), false)?;
            set(kVTCompressionPropertyKey_AverageBitRate, num(bits).as_ref(), true)?;
            set(kVTCompressionPropertyKey_ExpectedFrameRate, num(p.fps as i64).as_ref(), false)?;
            // Keyframes nur auf Anforderung (Verlust, neuer Zuschauer)
            set(kVTCompressionPropertyKey_MaxKeyFrameInterval, num(i32::MAX as i64).as_ref(), false)?;
            set(kVTCompressionPropertyKey_PrioritizeEncodingSpeedOverQuality, yes, false)?;
            if !low_latency {
                set(kVTCompressionPropertyKey_MaxFrameDelayCount, num(0).as_ref(), false)?;
                // Spitzen begrenzen: höchstens das 1,5-Fache des Mittels je Sekunde (Angabe in Byte)
                let (bytes, secs) = (num(bits * 3 / 16), num(1));
                let lim = CFArray::<CFNumber>::from_objects(&[&*bytes, &*secs]);
                set(kVTCompressionPropertyKey_DataRateLimits, lim.as_ref(), false)?;
            }
            for (k, v) in [
                (kVTCompressionPropertyKey_ColorPrimaries, kCMFormatDescriptionColorPrimaries_ITU_R_709_2),
                (kVTCompressionPropertyKey_TransferFunction, kCMFormatDescriptionTransferFunction_ITU_R_709_2),
                (kVTCompressionPropertyKey_YCbCrMatrix, kCMFormatDescriptionYCbCrMatrix_ITU_R_709_2),
            ] {
                set(k, v.as_ref(), false)?;
            }
            let st = s.prepare_to_encode_frames();
            if st != 0 {
                bail!("Vorbereitung fehlgeschlagen (Fehler {st})");
            }
            Ok(Encoder { s, out, fps: p.fps as i32, n: 0 })
        }
    }

    /// Codiert ein Bild und wartet auf das Ergebnis. `None`, wenn der Encoder das Bild ausgelassen hat.
    pub fn encode(&mut self, img: &CVImageBuffer, force_idr: bool) -> Result<Option<(Vec<u8>, bool)>> {
        unsafe {
            let props = (force_idr || self.n == 0).then(|| CFDictionary::<CFString, CFType>::from_slices(&[kVTEncodeFrameOptionKey_ForceKeyFrame], &[CFBoolean::new(true).as_ref()]));
            let t = CMTime::new(self.n, self.fps);
            self.n += 1;
            let st = self.s.encode_frame(img, t, kCMTimeInvalid, props.as_ref().map(|d| d.as_opaque()), null_mut(), null_mut());
            if st != 0 {
                bail!("Bild konnte nicht codiert werden (Fehler {st})");
            }
            self.s.complete_frames(t);
        }
        match self.out.lock().unwrap().pop() {
            Some(Ok(x)) => Ok(Some(x)),
            Some(Err(e)) => Err(anyhow!(e)),
            None => Ok(None),
        }
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        // Danach kommt kein Rückruf mehr; erst dann darf `out` verschwinden.
        unsafe { self.s.invalidate() };
    }
}
