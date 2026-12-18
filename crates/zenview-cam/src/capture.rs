//! Webcam-Aufnahme über Media Foundation (Source Reader, in Windows eingebaut).
//! Liefert BGRA-Bilder (oben nach unten) an einen Rückruf, bis `stop()` wahr wird.

use anyhow::{anyhow, bail, Context, Result};
use windows::core::PWSTR;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_MULTITHREADED};

struct MfSession;
impl MfSession {
    fn start() -> Result<MfSession> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_FULL).context("Media Foundation startet nicht")?;
        }
        Ok(MfSession)
    }
}
impl Drop for MfSession {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
        }
    }
}

fn pstr(p: PWSTR) -> String {
    let s = unsafe { p.to_string().unwrap_or_default() };
    unsafe { CoTaskMemFree(Some(p.0 as *const _)) };
    s
}

/// Alle Videoaufnahmegeräte (Namen).
pub fn list_cameras() -> Vec<String> {
    let Ok(_mf) = MfSession::start() else { return Vec::new() };
    unsafe {
        let Ok(devs) = enumerate() else { return Vec::new() };
        devs.iter().map(|d| name_of(d)).collect()
    }
}

unsafe fn enumerate() -> Result<Vec<IMFActivate>> {
    let mut attrs: Option<IMFAttributes> = None;
    MFCreateAttributes(&mut attrs, 1)?;
    let attrs = attrs.ok_or_else(|| anyhow!("keine Attribute"))?;
    attrs.SetGUID(&MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID)?;
    let mut list: *mut Option<IMFActivate> = std::ptr::null_mut();
    let mut count = 0u32;
    MFEnumDeviceSources(&attrs, &mut list, &mut count)?;
    let mut out = Vec::new();
    for i in 0..count as usize {
        if let Some(a) = (*list.add(i)).take() {
            out.push(a);
        }
    }
    CoTaskMemFree(Some(list as *const _));
    Ok(out)
}

unsafe fn name_of(a: &IMFActivate) -> String {
    let mut p = PWSTR::null();
    let mut len = 0u32;
    if a.GetAllocatedString(&MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME, &mut p, &mut len).is_ok() {
        pstr(p)
    } else {
        "(Kamera)".into()
    }
}

/// Wahl des Aufnahmeformats: Höhe möglichst nahe an `want_h`, nicht über 1080, 15..=30 fps bevorzugt.
fn score(w: u32, h: u32, fps: f32, want_h: u32) -> i64 {
    let _ = w;
    let mut s = -((h as i64 - want_h as i64).abs());
    if h > 1080 {
        s -= 10_000;
    }
    if fps < 15.0 {
        s -= 5_000;
    }
    if fps > 31.0 {
        s -= 200; // 60-fps-Typen vermeiden (Bandbreite)
    }
    s
}

/// Nimmt auf, bis `stop()` wahr ist. `on_frame(bgra, breite, höhe, zeilenlänge)`.
pub fn run_capture(device: &str, want_h: u32, stop: &dyn Fn() -> bool, on_frame: &mut dyn FnMut(&[u8], u32, u32, usize)) -> Result<()> {
    let _mf = MfSession::start()?;
    unsafe {
        let devs = enumerate()?;
        if devs.is_empty() {
            bail!("keine Kamera gefunden");
        }
        let want = device.trim().to_lowercase();
        let act = if want.is_empty() { devs.first() } else { devs.iter().find(|d| name_of(d).to_lowercase().contains(&want)) };
        let act = match act {
            Some(a) => a,
            None => {
                log::warn!("Kamera '{device}' nicht gefunden – nehme die erste");
                &devs[0]
            }
        };
        let name = name_of(act);
        let source: IMFMediaSource = act.ActivateObject().context("Kamera lässt sich nicht öffnen (belegt oder gesperrt?)")?;
        let mut attrs: Option<IMFAttributes> = None;
        MFCreateAttributes(&mut attrs, 2)?;
        let attrs = attrs.ok_or_else(|| anyhow!("keine Attribute"))?;
        attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
        let reader = MFCreateSourceReaderFromMediaSource(&source, &attrs).context("Kamera-Leser nicht verfügbar")?;
        let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

        // bestes natives Format
        let mut best: Option<(i64, IMFMediaType, u32, u32)> = None;
        let mut i = 0;
        while let Ok(t) = reader.GetNativeMediaType(stream, i) {
            i += 1;
            let packed = t.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0);
            let (w, h) = ((packed >> 32) as u32, packed as u32);
            let rate = t.GetUINT64(&MF_MT_FRAME_RATE).unwrap_or(0);
            let fps = if rate as u32 == 0 { 0.0 } else { (rate >> 32) as f32 / (rate as u32) as f32 };
            if w == 0 || h == 0 {
                continue;
            }
            let sc = score(w, h, fps, want_h);
            if best.as_ref().map(|b| sc > b.0).unwrap_or(true) {
                best = Some((sc, t, w, h));
            }
        }
        let (_, native, w, h) = best.ok_or_else(|| anyhow!("Kamera meldet keine Formate"))?;
        reader.SetCurrentMediaType(stream, None, &native).context("Kameraformat nicht setzbar")?;
        // Ausgabe als RGB32 (Konvertierung übernimmt Windows)
        let out_t = MFCreateMediaType()?;
        out_t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        out_t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
        out_t.SetUINT64(&MF_MT_FRAME_SIZE, ((w as u64) << 32) | h as u64)?;
        reader.SetCurrentMediaType(stream, None, &out_t).context("Kamera lässt sich nicht auf RGB umstellen")?;
        let cur = reader.GetCurrentMediaType(stream)?;
        let packed = cur.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(((w as u64) << 32) | h as u64);
        let (w, h) = ((packed >> 32) as u32, packed as u32);
        // Zeilenlänge: negativ = Bild steht auf dem Kopf (unten→oben)
        let stride = cur.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(|v| v as i32).unwrap_or(w as i32 * 4);
        log::info!("Kamera: {name} – {w}x{h}, Zeilenlänge {stride}");

        let mut top_down: Vec<u8> = vec![0; (w * h * 4) as usize];
        while !stop() {
            let (mut actual, mut flags, mut ts) = (0u32, 0u32, 0i64);
            let mut sample: Option<IMFSample> = None;
            reader.ReadSample(stream, 0, Some(&mut actual), Some(&mut flags), Some(&mut ts), Some(&mut sample))?;
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                bail!("Kamera hat das Bild beendet");
            }
            let Some(sample) = sample else { continue };
            let buf = sample.ConvertToContiguousBuffer()?;
            let (mut p, mut len) = (std::ptr::null_mut::<u8>(), 0u32);
            buf.Lock(&mut p, None, Some(&mut len))?;
            let row = (w * 4) as usize;
            let need = row * h as usize;
            if (len as usize) >= need && !p.is_null() {
                let src = std::slice::from_raw_parts(p, len as usize);
                if stride < 0 {
                    for y in 0..h as usize {
                        let from = (h as usize - 1 - y) * row;
                        top_down[y * row..(y + 1) * row].copy_from_slice(&src[from..from + row]);
                    }
                } else {
                    let sstride = (stride as usize).max(row);
                    for y in 0..h as usize {
                        if (y + 1) * sstride > src.len() {
                            break;
                        }
                        top_down[y * row..(y + 1) * row].copy_from_slice(&src[y * sstride..y * sstride + row]);
                    }
                }
                on_frame(&top_down, w, h, row);
            }
            let _ = buf.Unlock();
        }
        let _ = source.Shutdown();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_choice_prefers_close_height_and_30fps() {
        assert!(score(1280, 720, 30.0, 720) > score(1920, 1080, 30.0, 720));
        assert!(score(1280, 720, 30.0, 720) > score(1280, 720, 60.0, 720));
        assert!(score(640, 480, 30.0, 480) > score(640, 480, 5.0, 480));
        assert!(score(1920, 1080, 30.0, 1080) > score(3840, 2160, 30.0, 1080));
    }

    /// Auf Servern ohne Kamera: sauberer Fehler statt Absturz.
    #[test]
    fn listing_and_capture_do_not_crash_without_camera() {
        let cams = list_cameras();
        println!("Kameras: {cams:?}");
        if cams.is_empty() {
            let r = run_capture("", 480, &|| true, &mut |_, _, _, _| {});
            assert!(r.is_err());
            println!("ohne Kamera: {:#}", r.unwrap_err());
        }
    }
}
