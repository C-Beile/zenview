use anyhow::{anyhow, bail, Context, Result};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use windows::core::PWSTR;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use zenview_proto::audio::{apply_volume, Converter, JitterBuffer, SampleKind, SrcFormat, CHANNELS, RATE};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Flow {
    /// Ausgabegeräte (Lautsprecher, Kopfhörer, virtuelle Kabel-Eingänge)
    Render,
    /// Eingabegeräte (Mikrofone)
    Capture,
}

impl Flow {
    fn raw(self) -> EDataFlow {
        match self {
            Flow::Render => eRender,
            Flow::Capture => eCapture,
        }
    }
}

fn com_init() {
    // S_FALSE (schon initialisiert) ist in Ordnung; ein anderer Modus im selben Thread ebenso.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

fn enumerator() -> Result<IMMDeviceEnumerator> {
    com_init();
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).context("Audio-Geräteliste nicht verfügbar") }
}

fn friendly_name(dev: &IMMDevice) -> String {
    unsafe {
        let name = (|| -> windows::core::Result<String> {
            let store = dev.OpenPropertyStore(STGM_READ)?;
            let pv = store.GetValue(&PKEY_Device_FriendlyName)?;
            let p: PWSTR = PropVariantToStringAlloc(&pv)?;
            let s = p.to_string().unwrap_or_default();
            CoTaskMemFree(Some(p.0 as *const _));
            Ok(s)
        })();
        name.unwrap_or_else(|_| "(unbekanntes Gerät)".into())
    }
}

/// Namen aller aktiven Geräte.
pub fn list_devices(flow: Flow) -> Vec<String> {
    let Ok(en) = enumerator() else { return Vec::new() };
    unsafe {
        let Ok(coll) = en.EnumAudioEndpoints(flow.raw(), DEVICE_STATE_ACTIVE) else { return Vec::new() };
        let n = coll.GetCount().unwrap_or(0);
        (0..n).filter_map(|i| coll.Item(i).ok()).map(|d| friendly_name(&d)).collect()
    }
}

/// Gerät nach Namensteil suchen; leerer Name oder kein Treffer → Standardgerät (mit Logeintrag).
fn open_device(flow: Flow, name: &str) -> Result<(IMMDevice, String)> {
    let en = enumerator()?;
    unsafe {
        if !name.trim().is_empty() {
            let want = name.trim().to_lowercase();
            let coll = en.EnumAudioEndpoints(flow.raw(), DEVICE_STATE_ACTIVE)?;
            for i in 0..coll.GetCount()? {
                let d = coll.Item(i)?;
                let n = friendly_name(&d);
                if n.to_lowercase().contains(&want) {
                    return Ok((d, n));
                }
            }
            log::warn!("Audiogerät '{name}' nicht gefunden – nehme das Standardgerät");
        }
        let d = en.GetDefaultAudioEndpoint(flow.raw(), eConsole).map_err(|_| anyhow!("kein Standard-Audiogerät vorhanden"))?;
        let n = friendly_name(&d);
        Ok((d, n))
    }
}

/// Wie `open_device`, aber ohne Rückfall auf das Standardgerät (für das Mikrofon-Ausgabegerät des Hosts).
pub fn open_exact(flow: Flow, name: &str) -> bool {
    let want = name.trim().to_lowercase();
    list_devices(flow).iter().any(|n| n.to_lowercase().contains(&want))
}

fn read_format(fmt: *const WAVEFORMATEX) -> Result<SrcFormat> {
    unsafe {
        let f = std::ptr::read_unaligned(fmt);
        let (tag, ch, rate, bits) = (f.wFormatTag, f.nChannels as usize, f.nSamplesPerSec, f.wBitsPerSample);
        let mut float = tag == 3;
        if tag == 0xFFFE {
            let ext = std::ptr::read_unaligned(fmt as *const WAVEFORMATEXTENSIBLE);
            float = ext.SubFormat.data1 == 3;
        }
        let kind = match (float, bits) {
            (true, 32) => SampleKind::F32,
            (false, 16) => SampleKind::I16,
            (false, 24) => SampleKind::I24,
            (false, 32) => SampleKind::I32,
            _ => bail!("nicht unterstütztes Audioformat (Tag {tag:#x}, {bits} Bit)"),
        };
        Ok(SrcFormat { kind, channels: ch, rate })
    }
}

/// Nimmt Ton auf und liefert ihn als 48 kHz / Stereo / 16 Bit (verschränkt) an `on_samples`, bis `stop` gesetzt ist.
/// `loopback = true`: das, was der PC gerade abspielt (Standard-Ausgabegerät); sonst ein Mikrofon.
pub fn capture(loopback: bool, device: &str, stop: &dyn Fn() -> bool, on_samples: &mut dyn FnMut(&[i16])) -> Result<()> {
    let flow = if loopback { Flow::Render } else { Flow::Capture };
    // Loopback immer vom Standard-Ausgabegerät (so hört man, was auch der Host hört).
    let (dev, name) = open_device(flow, if loopback { "" } else { device })?;
    unsafe {
        let client: IAudioClient = dev.Activate(CLSCTX_ALL, None).context("Audiogerät lässt sich nicht öffnen")?;
        let mix = client.GetMixFormat().context("Audioformat nicht lesbar")?;
        let fmt = read_format(mix);
        let flags = if loopback { AUDCLNT_STREAMFLAGS_LOOPBACK } else { 0 };
        let init = fmt.is_ok().then(|| client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 1_000_000, 0, mix, None));
        CoTaskMemFree(Some(mix as *const _));
        let fmt = fmt?;
        init.unwrap().context("Audio-Aufnahme lässt sich nicht starten")?;
        let cap: IAudioCaptureClient = client.GetService().context("Aufnahmedienst nicht verfügbar")?;
        client.Start()?;
        log::info!("Audio-Aufnahme ({}): {name} – {:?}, {} Kanäle, {} Hz", if loopback { "Wiedergabe-Mitschnitt" } else { "Mikrofon" }, fmt.kind, fmt.channels, fmt.rate);

        let fsize = fmt.kind.bytes() * fmt.channels;
        let mut conv = Converter::new(fmt);
        let mut out: Vec<i16> = Vec::with_capacity(4096);
        let mut silence: Vec<u8> = Vec::new();
        while !stop() {
            let mut got = false;
            loop {
                let avail = cap.GetNextPacketSize()?;
                if avail == 0 {
                    break;
                }
                got = true;
                let mut data: *mut u8 = std::ptr::null_mut();
                let (mut frames, mut fl) = (0u32, 0u32);
                cap.GetBuffer(&mut data, &mut frames, &mut fl, None, None)?;
                let len = frames as usize * fsize;
                out.clear();
                if fl & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0 || data.is_null() {
                    silence.clear();
                    silence.resize(len, 0);
                    conv.push(&silence, &mut out);
                } else {
                    conv.push(std::slice::from_raw_parts(data, len), &mut out);
                }
                cap.ReleaseBuffer(frames)?;
                if !out.is_empty() {
                    on_samples(&out);
                }
            }
            if !got {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        let _ = client.Stop();
    }
    Ok(())
}

/// Spielt, was in `jitter` ankommt, auf dem Gerät ab (Namensteil; leer = Standard), bis `stop` gesetzt ist.
/// `exact`: nur genau dieses Gerät, nie ein Ersatz (für das virtuelle Mikrofon am Host).
pub fn render(device: &str, exact: bool, stop: &dyn Fn() -> bool, jitter: &Mutex<JitterBuffer>, volume: &AtomicU8) -> Result<()> {
    if exact && !device.is_empty() && !open_exact(Flow::Render, device) {
        bail!("Ausgabegerät '{device}' nicht gefunden");
    }
    let (dev, name) = open_device(Flow::Render, device)?;
    unsafe {
        let client: IAudioClient = dev.Activate(CLSCTX_ALL, None).context("Audiogerät lässt sich nicht öffnen")?;
        let wf = WAVEFORMATEX {
            wFormatTag: 1,
            nChannels: CHANNELS as u16,
            nSamplesPerSec: RATE,
            nAvgBytesPerSec: RATE * CHANNELS as u32 * 2,
            nBlockAlign: (CHANNELS * 2) as u16,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        client
            .Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, 500_000, 0, &wf, None)
            .context("Audio-Wiedergabe lässt sich nicht starten")?;
        let size = client.GetBufferSize()?;
        let rc: IAudioRenderClient = client.GetService().context("Wiedergabedienst nicht verfügbar")?;
        client.Start()?;
        log::info!("Audio-Wiedergabe auf: {name}");

        // Nur ~15 ms im Gerät vorhalten, den Rest im Jitter-Buffer: niedrige, steuerbare Verzögerung.
        let want = (RATE / 1000 * 15).min(size);
        let mut tmp: Vec<i16> = Vec::new();
        while !stop() {
            let pad = client.GetCurrentPadding()?;
            if pad < want {
                let n = want - pad;
                tmp.clear();
                tmp.resize(n as usize * CHANNELS, 0);
                jitter.lock().unwrap().pull(&mut tmp);
                apply_volume(&mut tmp, volume.load(Ordering::Relaxed));
                let p = rc.GetBuffer(n)?;
                std::ptr::copy_nonoverlapping(tmp.as_ptr() as *const u8, p, tmp.len() * 2);
                rc.ReleaseBuffer(n, 0)?;
            }
            std::thread::sleep(Duration::from_millis(3));
        }
        let _ = client.Stop();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    /// Auf Rechnern ohne Soundkarte (CI) darf nichts abstürzen: Geräteliste ist dann eben leer.
    #[test]
    fn listing_does_not_crash() {
        let r = list_devices(Flow::Render);
        let c = list_devices(Flow::Capture);
        println!("Ausgabegeräte: {r:?}\nEingabegeräte: {c:?}");
    }

    /// Mitschnitt kurz starten, falls ein Ausgabegerät existiert; ohne Gerät muss ein sauberer Fehler kommen.
    #[test]
    fn loopback_capture_runs_or_fails_cleanly() {
        let stop = AtomicBool::new(false);
        let stopped = || stop.load(Ordering::Relaxed);
        let mut total = 0usize;
        std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep(Duration::from_millis(400));
                stop.store(true, Ordering::Relaxed);
            });
            match capture(true, "", &stopped, &mut |x| total += x.len()) {
                Ok(()) => println!("Mitschnitt ok, {total} Samples"),
                Err(e) => println!("Kein Mitschnitt möglich (erwartet auf Servern ohne Audio): {e:#}"),
            }
        });
    }
}
