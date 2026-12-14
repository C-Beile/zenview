//! H.264-Decoder über Media Foundation (hardwarebeschleunigt via D3D11/DXVA).
//! Ausgabe sind NV12-Texturen auf dem GPU-Gerät, ohne Rückkopie in den RAM.

use anyhow::{anyhow, bail, Context, Result};
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::ptr::null_mut;
use windows::core::{Interface, GUID};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::*;

pub struct Decoded {
    pub texture: ID3D11Texture2D,
    pub subresource: u32,
    pub width: u32,
    pub height: u32,
}

pub struct Decoder {
    mft: IMFTransform,
    _mgr: IMFDXGIDeviceManager,
    width: u32,
    height: u32,
    pts: i64,
}

/// Muss einmal pro Thread aufgerufen werden, der Media Foundation nutzt.
pub fn init_thread() -> Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        MFStartup(MF_VERSION, MFSTARTUP_FULL).context("MFStartup")?;
    }
    Ok(())
}

impl Decoder {
    pub fn new(dev: &ID3D11Device, width: u32, height: u32) -> Result<Decoder> {
        unsafe {
            let mft: IMFTransform = CoCreateInstance(&CLSID_MSH264DecoderMFT, None, CLSCTX_INPROC_SERVER)
                .context("H.264-Decoder (Media Foundation) nicht verfügbar")?;

            // D3D11-Gerät übergeben → DXVA-Hardwarebeschleunigung.
            let mut token = 0u32;
            let mut mgr: Option<IMFDXGIDeviceManager> = None;
            MFCreateDXGIDeviceManager(&mut token, &mut mgr).context("MFCreateDXGIDeviceManager")?;
            let mgr = mgr.ok_or_else(|| anyhow!("kein DXGI-Device-Manager"))?;
            mgr.ResetDevice(dev, token).context("ResetDevice")?;

            let attrs = mft.GetAttributes()?;
            let _ = attrs.SetUINT32(&MF_LOW_LATENCY, 1);
            let aware = attrs.GetUINT32(&MF_SA_D3D11_AWARE).unwrap_or(0);
            if aware == 0 {
                bail!("Der H.264-Decoder meldet keine D3D11-Unterstützung (Grafiktreiber/Windows-Edition?)");
            }
            mft.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, mgr.as_raw() as usize).context("SET_D3D_MANAGER – kein Hardware-Decoding möglich")?;

            // Eingabetyp: H.264
            let it = MFCreateMediaType()?;
            it.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            it.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
            it.SetUINT64(&MF_MT_FRAME_SIZE, ((width as u64) << 32) | height as u64)?;
            it.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            mft.SetInputType(0, &it, 0).context("SetInputType")?;

            let mut d = Decoder { mft, _mgr: mgr, width, height, pts: 0 };
            d.set_output_type()?;

            let info = d.mft.GetOutputStreamInfo(0)?;
            if info.dwFlags & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32) == 0 && info.dwFlags & (MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0 as u32) == 0 {
                bail!("Decoder liefert keine GPU-Samples (Software-Pfad) – nicht unterstützt");
            }
            d.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            d.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            Ok(d)
        }
    }

    unsafe fn set_output_type(&mut self) -> Result<()> {
        let mut i = 0;
        loop {
            let t = self.mft.GetOutputAvailableType(0, i).context("kein NV12-Ausgabetyp verfügbar")?;
            let sub: GUID = t.GetGUID(&MF_MT_SUBTYPE)?;
            if sub == MFVideoFormat_NV12 {
                self.mft.SetOutputType(0, &t, 0)?;
                if let Ok(sz) = t.GetUINT64(&MF_MT_FRAME_SIZE) {
                    self.width = (sz >> 32) as u32;
                    self.height = (sz & 0xFFFF_FFFF) as u32;
                }
                return Ok(());
            }
            i += 1;
        }
    }

    /// Dekodiert eine Access Unit (Annex B). Liefert null oder mehr fertige Bilder.
    pub fn decode(&mut self, data: &[u8]) -> Result<Vec<Decoded>> {
        unsafe {
            let buf = MFCreateMemoryBuffer(data.len() as u32)?;
            let mut p: *mut u8 = null_mut();
            buf.Lock(&mut p, None, None)?;
            std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
            buf.Unlock()?;
            buf.SetCurrentLength(data.len() as u32)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buf)?;
            sample.SetSampleTime(self.pts)?;
            self.pts += 166_666;

            let mut out = Vec::new();
            match self.mft.ProcessInput(0, &sample, 0) {
                Ok(()) => {}
                Err(e) if e.code() == MF_E_NOTACCEPTING => {
                    self.drain(&mut out)?;
                    self.mft.ProcessInput(0, &sample, 0).context("ProcessInput")?;
                }
                Err(e) => return Err(e).context("ProcessInput"),
            }
            self.drain(&mut out)?;
            Ok(out)
        }
    }

    unsafe fn drain(&mut self, out: &mut Vec<Decoded>) -> Result<()> {
        loop {
            let mut ob = MFT_OUTPUT_DATA_BUFFER { dwStreamID: 0, pSample: ManuallyDrop::new(None), dwStatus: 0, pEvents: ManuallyDrop::new(None) };
            let mut status = 0u32;
            let r = self.mft.ProcessOutput(0, std::slice::from_mut(&mut ob), &mut status);
            let sample = ManuallyDrop::take(&mut ob.pSample);
            let _events = ManuallyDrop::take(&mut ob.pEvents);
            match r {
                Ok(()) => {
                    let Some(sample) = sample else { continue };
                    let mb = sample.GetBufferByIndex(0)?;
                    let dxgi: IMFDXGIBuffer = mb.cast()?;
                    let mut raw: *mut c_void = null_mut();
                    dxgi.GetResource(&ID3D11Texture2D::IID, &mut raw)?;
                    let texture = ID3D11Texture2D::from_raw(raw);
                    let subresource = dxgi.GetSubresourceIndex()?;
                    out.push(Decoded { texture, subresource, width: self.width, height: self.height });
                }
                Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(()),
                Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                    self.set_output_type()?;
                }
                Err(e) => return Err(e).context("ProcessOutput"),
            }
        }
    }

    /// Nach Paketverlust: Decoder-Zustand verwerfen, bis das nächste Keyframe kommt.
    pub fn flush(&mut self) -> Result<()> {
        unsafe {
            self.mft.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0)?;
        }
        Ok(())
    }
}
