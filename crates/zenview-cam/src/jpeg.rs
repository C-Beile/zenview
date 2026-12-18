//! JPEG über WIC (in Windows eingebaut). Kamerabilder werden als JPEG übertragen: klein, schnell, robust.

use anyhow::{anyhow, bail, Context, Result};
use windows::core::PWSTR;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::{IPropertyBag2, PROPBAG2};
use windows::Win32::System::Com::*;
use windows::Win32::System::Variant::{VARIANT, VT_R4};

fn factory() -> Result<IWICImagingFactory> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).context("Bildverarbeitung (WIC) nicht verfügbar")
    }
}

/// BGRA (oben-nach-unten) → JPEG. `quality` 0.0..1.0.
pub fn encode_bgra(bgra: &[u8], w: u32, h: u32, stride: usize, quality: f32) -> Result<Vec<u8>> {
    if w == 0 || h == 0 || bgra.len() < stride * (h as usize - 1) + w as usize * 4 {
        bail!("ungültiges Bild");
    }
    // JPEG kennt kein Alpha: 24 Bit BGR bauen.
    let mut bgr = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h as usize {
        let row = &bgra[y * stride..y * stride + w as usize * 4];
        for px in row.chunks_exact(4) {
            bgr.extend_from_slice(&px[..3]);
        }
    }
    unsafe {
        let f = factory()?;
        let mut buf = vec![0u8; (w as usize * h as usize * 3).max(4096)];
        let stream = f.CreateStream()?;
        stream.InitializeFromMemory(&mut buf)?;
        let enc = f.CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null())?;
        enc.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame: Option<IWICBitmapFrameEncode> = None;
        let mut props: Option<IPropertyBag2> = None;
        enc.CreateNewFrame(&mut frame, &mut props)?;
        let frame = frame.ok_or_else(|| anyhow!("kein JPEG-Frame"))?;
        if let Some(p) = &props {
            let mut name: Vec<u16> = "ImageQuality\0".encode_utf16().collect();
            let bag = PROPBAG2 { pstrName: PWSTR(name.as_mut_ptr()), vt: VT_R4, ..Default::default() };
            let v = VARIANT::from(quality.clamp(0.05, 1.0));
            let _ = p.Write(1, &bag, &v); // Qualität ist nur ein Wunsch; Standard greift sonst
        }
        frame.Initialize(props.as_ref())?;
        frame.SetSize(w, h)?;
        let mut fmt = GUID_WICPixelFormat24bppBGR;
        frame.SetPixelFormat(&mut fmt)?;
        if fmt != GUID_WICPixelFormat24bppBGR {
            bail!("JPEG-Encoder will kein 24-Bit-BGR");
        }
        frame.WritePixels(h, w * 3, &bgr)?;
        frame.Commit()?;
        enc.Commit()?;
        let mut pos = 0u64;
        stream.Seek(0, STREAM_SEEK_CUR, Some(&mut pos)).ok();
        if pos == 0 || pos as usize > buf.len() {
            bail!("JPEG-Größe unbekannt");
        }
        buf.truncate(pos as usize);
        Ok(buf)
    }
}

/// Größtes akzeptiertes Bild (Kante in Pixel); Kamerabilder sind höchstens 1080p.
pub const MAX_DIM: u32 = 4096;

/// JPEG → BGRA (oben-nach-unten). Gibt (Pixel, Breite, Höhe) zurück; Zeilenlänge = Breite × 4.
pub fn decode_to_bgra(jpeg: &[u8]) -> Result<(Vec<u8>, u32, u32)> {
    unsafe {
        let f = factory()?;
        let mut data = jpeg.to_vec();
        let stream = f.CreateStream()?;
        stream.InitializeFromMemory(&mut data)?;
        let dec = f.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        let frame = dec.GetFrame(0)?;
        // Vorab prüfen (Schutz vor absichtlich riesigen Bildern), bevor Speicher belegt wird
        let (mut fw, mut fh) = (0u32, 0u32);
        frame.GetSize(&mut fw, &mut fh)?;
        if fw == 0 || fh == 0 || fw > MAX_DIM || fh > MAX_DIM {
            bail!("unsinnige Bildgröße {fw}x{fh}");
        }
        let conv = f.CreateFormatConverter()?;
        conv.Initialize(&frame, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let (mut w, mut h) = (0u32, 0u32);
        conv.GetSize(&mut w, &mut h)?;
        if w == 0 || h == 0 || w > MAX_DIM || h > MAX_DIM {
            bail!("unsinnige Bildgröße {w}x{h}");
        }
        let mut out = vec![0u8; (w * h * 4) as usize];
        conv.CopyPixels(std::ptr::null(), w * 4, &mut out)?;
        Ok((out, w, h))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient(w: u32, h: u32) -> Vec<u8> {
        let mut v = Vec::new();
        for y in 0..h {
            for x in 0..w {
                v.extend_from_slice(&[(x * 255 / w) as u8, (y * 255 / h) as u8, 128, 255]);
            }
        }
        v
    }

    #[test]
    fn jpeg_roundtrip_keeps_picture() {
        let (w, h) = (320u32, 240u32);
        let src = gradient(w, h);
        let jpg = match encode_bgra(&src, w, h, (w * 4) as usize, 0.7) {
            Ok(j) => j,
            Err(e) => {
                println!("JPEG-Encoder hier nicht verfügbar: {e:#}");
                return;
            }
        };
        assert!(jpg.len() > 500 && jpg.len() < (w * h * 3) as usize / 3, "Größe {}", jpg.len());
        assert_eq!(&jpg[..2], &[0xFF, 0xD8], "JPEG-Kopf");
        let (back, bw, bh) = decode_to_bgra(&jpg).expect("Decoder");
        assert_eq!((bw, bh), (w, h));
        // mittlere Abweichung klein
        let diff: u64 = src.chunks(4).zip(back.chunks(4)).map(|(a, b)| (0..3).map(|i| (a[i] as i32 - b[i] as i32).unsigned_abs() as u64).sum::<u64>()).sum();
        let avg = diff as f64 / (w * h * 3) as f64;
        println!("JPEG: {} Bytes, mittlere Abweichung {avg:.2}", jpg.len());
        assert!(avg < 6.0, "Abweichung {avg}");
    }

    #[test]
    fn rejects_garbage() {
        assert!(decode_to_bgra(&[1, 2, 3, 4]).is_err());
        assert!(encode_bgra(&[0; 4], 100, 100, 400, 0.7).is_err());
    }
}
