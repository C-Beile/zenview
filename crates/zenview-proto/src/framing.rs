//! Längenpräfix-Framing für TCP (u16, Big Endian) und das Verbindungs-Preamble.

use crate::{Error, Result, PROTOCOL_VERSION};
use std::io::{Read, Write};

pub const MAX_FRAME: usize = 65535;

pub fn write_frame<W: Write>(w: &mut W, data: &[u8]) -> Result<()> {
    if data.len() > MAX_FRAME {
        return Err(Error::Protocol("Frame zu groß".into()));
    }
    let mut buf = Vec::with_capacity(2 + data.len());
    buf.extend_from_slice(&(data.len() as u16).to_be_bytes());
    buf.extend_from_slice(data);
    w.write_all(&buf)?; // ein write → ein TCP-Segment, kein Nagle-Stau
    Ok(())
}

pub fn read_frame<R: Read>(r: &mut R) -> Result<Vec<u8>> {
    let mut len = [0u8; 2];
    r.read_exact(&mut len)?;
    let mut buf = vec![0u8; u16::from_be_bytes(len) as usize];
    r.read_exact(&mut buf)?;
    Ok(buf)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Pair = 1,
    Session = 2,
}

pub fn write_preamble<W: Write>(w: &mut W, mode: Mode) -> Result<()> {
    w.write_all(&[b'Z', b'V', PROTOCOL_VERSION, mode as u8])?;
    Ok(())
}

pub fn read_preamble<R: Read>(r: &mut R) -> Result<Mode> {
    let mut p = [0u8; 4];
    r.read_exact(&mut p)?;
    if p[0] != b'Z' || p[1] != b'V' {
        return Err(Error::Protocol("kein Zenview-Client".into()));
    }
    if p[2] != PROTOCOL_VERSION {
        return Err(Error::Protocol(format!(
            "Protokollversion {} wird nicht unterstützt (erwartet {})",
            p[2], PROTOCOL_VERSION
        )));
    }
    match p[3] {
        1 => Ok(Mode::Pair),
        2 => Ok(Mode::Session),
        _ => Err(Error::Protocol("unbekannter Modus".into())),
    }
}
