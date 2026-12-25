//! macOS: Mikrofon und Wiedergabe über CoreAudio (cpal), der Ton des Macs selbst über ScreenCaptureKit
//! (ab macOS 13, braucht dieselbe Erlaubnis wie die Bildschirmaufnahme, keinen Treiber).

use crate::Flow;
use anyhow::{anyhow, bail, Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use objc2_core_audio_types::{AudioBuffer, AudioBufferList};
use objc2_core_media::CMSampleBuffer;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{sync_channel, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use zenview_proto::audio::{apply_volume, Converter, JitterBuffer, SampleKind, SrcFormat, CHANNELS, RATE};

fn name(d: &cpal::Device) -> String {
    d.description().map(|x| x.name().to_string()).unwrap_or_default()
}

fn devices(flow: Flow) -> Vec<cpal::Device> {
    let h = cpal::default_host();
    let Ok(all) = h.devices() else { return Vec::new() };
    all.filter(|d| if flow == Flow::Render { d.supports_output() } else { d.supports_input() }).collect()
}

pub fn list_devices(flow: Flow) -> Vec<String> {
    devices(flow).iter().map(name).filter(|n| !n.is_empty()).collect()
}

/// Gerät nach Namensteil; leer = Standard. `exact`: kein Ersatz durch das Standardgerät.
fn find(flow: Flow, want: &str, exact: bool) -> Result<cpal::Device> {
    let h = cpal::default_host();
    if !want.is_empty() {
        let l = want.to_lowercase();
        if let Some(d) = devices(flow).into_iter().find(|d| name(d).to_lowercase().contains(&l)) {
            return Ok(d);
        }
        if exact {
            bail!("Gerät '{want}' nicht gefunden");
        }
        log::warn!("Audiogerät '{want}' nicht gefunden, nehme das Standardgerät");
    }
    match flow {
        Flow::Render => h.default_output_device(),
        Flow::Capture => h.default_input_device(),
    }
    .ok_or_else(|| anyhow!("kein Audiogerät vorhanden"))
}

/// Aussetzer oder ein Wechsel des Standardgeräts (Kopfhörer eingesteckt) beenden den Stream nicht.
fn note_error(slot: &Mutex<Option<String>>, e: cpal::Error) {
    use cpal::ErrorKind::*;
    match e.kind() {
        DeviceChanged | RealtimeDenied | Xrun => log::debug!("Audio: {e}"),
        _ => *slot.lock().unwrap() = Some(e.to_string()),
    }
}

/// Nimmt Ton auf und liefert ihn als 48 kHz / Stereo / 16 Bit (verschränkt) an `on_samples`, bis `stop` gesetzt ist.
/// `loopback = true`: das, was der Mac gerade abspielt; sonst ein Mikrofon.
pub fn capture(loopback: bool, device: &str, stop: &dyn Fn() -> bool, on_samples: &mut dyn FnMut(&[i16])) -> Result<()> {
    let (tx, rx) = sync_channel::<Vec<i16>>(64);
    let failed = Arc::new(Mutex::new(None::<String>));
    // Hält den jeweiligen Mitschnitt am Leben, solange die Schleife unten läuft.
    enum Running {
        System(zenview_sck::Stream),
        Mic(#[allow(dead_code)] cpal::Stream),
    }
    let running = if loopback {
        let s = zenview_sck::start(
            None,
            zenview_sck::sck::SCStreamOutputType::Audio,
            |c| unsafe {
                c.setCapturesAudio(true);
                c.setExcludesCurrentProcessAudio(true);
                c.setSampleRate(RATE as isize);
                c.setChannelCount(CHANNELS as isize);
                // Ein Bild ist immer dabei; so klein und selten wie möglich.
                c.setWidth(2);
                c.setHeight(2);
            },
            Box::new(move |buf| {
                if let Some(s) = samples_of(buf) {
                    let _ = tx.try_send(s);
                }
            }),
        )
        .map_err(|e| anyhow!("Ton des Macs: {e}"))?;
        log::info!("Audio-Aufnahme: Ton des Macs (ScreenCaptureKit)");
        Running::System(s)
    } else {
        let d = find(Flow::Capture, device, false)?;
        let cfg = d.default_input_config().context("Mikrofon-Format nicht lesbar")?;
        let conf = cfg.config();
        let mut conv = Converter::new(SrcFormat { kind: SampleKind::F32, channels: conf.channels as usize, rate: conf.sample_rate });
        let failed = failed.clone();
        let s = d
            .build_input_stream(
                conf,
                move |data: &[f32], _: &_| {
                    let raw: Vec<u8> = data.iter().flat_map(|v| v.to_le_bytes()).collect();
                    let mut out = Vec::with_capacity(data.len() * 2);
                    conv.push(&raw, &mut out);
                    let _ = tx.try_send(out);
                },
                move |e| note_error(&failed, e),
                None,
            )
            .context("Mikrofon lässt sich nicht öffnen")?;
        s.play().context("Mikrofon startet nicht")?;
        log::info!("Audio-Aufnahme (Mikrofon): {} – {} Kanäle, {} Hz", name(&d), conf.channels, conf.sample_rate);
        Running::Mic(s)
    };
    while !stop() {
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(s) => on_samples(&s),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        let why = failed.lock().unwrap().take().or_else(|| if let Running::System(s) = &running { s.stopped() } else { None });
        if let Some(e) = why {
            bail!("Aufnahme abgebrochen: {e}");
        }
    }
    Ok(())
}

/// 32-Bit-Gleitkomma aus ScreenCaptureKit (je Kanal ein Puffer oder verschränkt) → 16 Bit verschränkt.
fn samples_of(buf: &CMSampleBuffer) -> Option<Vec<i16>> {
    #[repr(C)]
    struct List {
        n: u32,
        b: [AudioBuffer; CHANNELS],
    }
    let mut list: List = unsafe { std::mem::zeroed() };
    let mut block = std::ptr::null_mut();
    let st = unsafe {
        buf.audio_buffer_list_with_retained_block_buffer(std::ptr::null_mut(), (&mut list as *mut List).cast::<AudioBufferList>(), std::mem::size_of::<List>(), None, None, 0, &mut block)
    };
    // Gibt den Block am Ende frei (die Funktion hat ihn für uns festgehalten).
    let _block = std::ptr::NonNull::new(block).map(|b| unsafe { objc2_core_foundation::CFRetained::from_raw(b) });
    if st != 0 {
        return None;
    }
    let ch = |i: usize| -> &[f32] {
        let b = &list.b[i];
        if b.mData.is_null() { &[] } else { unsafe { std::slice::from_raw_parts(b.mData as *const f32, b.mDataByteSize as usize / 4) } }
    };
    let cv = |v: f32| (v.clamp(-1.0, 1.0) * 32767.0) as i16;
    Some(match (list.n, list.b[0].mNumberChannels) {
        (2, _) => ch(0).iter().zip(ch(1)).flat_map(|(l, r)| [cv(*l), cv(*r)]).collect(),
        (1, 2) => ch(0).iter().map(|v| cv(*v)).collect(),
        (1, _) => ch(0).iter().flat_map(|v| [cv(*v), cv(*v)]).collect(),
        _ => return None,
    })
}

/// Spielt, was in `jitter` ankommt, auf dem Gerät ab (Namensteil; leer = Standard), bis `stop` gesetzt ist.
/// `exact`: nur genau dieses Gerät, nie ein Ersatz (für das virtuelle Mikrofon am Host).
pub fn render(device: &str, exact: bool, stop: &dyn Fn() -> bool, jitter: &Mutex<JitterBuffer>, volume: &AtomicU8) -> Result<()> {
    let d = find(Flow::Render, device, exact)?;
    let failed = Arc::new(Mutex::new(None::<String>));
    let f2 = failed.clone();
    // cpal verlangt 'static. Der Stream wird unten vor dem Ende dieser Funktion zerstört (dann läuft kein Rückruf mehr),
    // die Verweise überleben ihn also immer.
    let jitter: &'static Mutex<JitterBuffer> = unsafe { std::mem::transmute(jitter) };
    let volume: &'static AtomicU8 = unsafe { std::mem::transmute(volume) };
    let mut tmp: Vec<i16> = Vec::new();
    let stream = d
        .build_output_stream(
            cpal::StreamConfig { channels: CHANNELS as u16, sample_rate: RATE, buffer_size: cpal::BufferSize::Default },
            move |out: &mut [f32], _: &_| {
                tmp.clear();
                tmp.resize(out.len(), 0);
                jitter.lock().unwrap().pull(&mut tmp);
                apply_volume(&mut tmp, volume.load(Ordering::Relaxed));
                for (o, s) in out.iter_mut().zip(&tmp) {
                    *o = *s as f32 / 32768.0;
                }
            },
            move |e| note_error(&f2, e),
            None,
        )
        .context("Ausgabegerät lässt sich nicht öffnen")?;
    stream.play().context("Wiedergabe startet nicht")?;
    log::info!("Audio-Wiedergabe: {}", name(&d));
    let mut res = Ok(());
    while !stop() {
        std::thread::sleep(Duration::from_millis(20));
        if let Some(e) = failed.lock().unwrap().take() {
            res = Err(anyhow!("Wiedergabe abgebrochen: {e}"));
            break;
        }
    }
    drop(stream);
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listing_does_not_crash() {
        println!("Ausgabe: {:?}\nEingabe: {:?}", list_devices(Flow::Render), list_devices(Flow::Capture));
    }
}
