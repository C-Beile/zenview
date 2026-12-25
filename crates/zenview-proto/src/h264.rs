//! H.264-Bitstrom umwandeln: Annex B (Startcodes, so läuft er über das Netz) ↔ AVCC (Längenfelder, so wollen es
//! Apples VideoToolbox/AVFoundation). Plattformunabhängig, damit es getestet werden kann.

pub const NAL_IDR: u8 = 5;
pub const NAL_SPS: u8 = 7;
pub const NAL_PPS: u8 = 8;
pub const NAL_AUD: u8 = 9;

pub fn nal_type(nal: &[u8]) -> u8 {
    nal.first().map(|b| b & 0x1f).unwrap_or(0)
}

/// Zerlegt einen Annex-B-Strom in NAL-Einheiten (ohne Startcodes, ohne angehängte Null-Bytes).
pub fn split_annexb(data: &[u8]) -> Vec<&[u8]> {
    let mut starts: Vec<(usize, usize)> = Vec::new(); // (Beginn des Startcodes, Beginn der NAL)
    let mut i = 0;
    while i + 3 <= data.len() {
        if data[i + 2] > 1 {
            i += 3; // hier kann kein Startcode beginnen
        } else if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            starts.push((i, i + 3));
            i += 3;
        } else {
            i += 1;
        }
    }
    let mut out = Vec::with_capacity(starts.len());
    for (k, (_, from)) in starts.iter().enumerate() {
        let mut to = starts.get(k + 1).map(|n| n.0).unwrap_or(data.len());
        while to > *from && data[to - 1] == 0 {
            to -= 1; // führende Null des 4-Byte-Startcodes bzw. Füllbytes
        }
        if to > *from {
            out.push(&data[*from..to]);
        }
    }
    out
}

/// NAL-Einheiten mit 4-Byte-Längen (Big Endian) hintereinander.
pub fn to_avcc<'a>(nals: impl IntoIterator<Item = &'a [u8]>) -> Vec<u8> {
    let mut out = Vec::new();
    for n in nals {
        out.extend_from_slice(&(n.len() as u32).to_be_bytes());
        out.extend_from_slice(n);
    }
    out
}

/// AVCC → Annex B. `params` (SPS, PPS) werden vorangestellt. `None` bei beschädigten Längenfeldern.
pub fn avcc_to_annexb(data: &[u8], len_size: usize, params: &[Vec<u8>]) -> Option<Vec<u8>> {
    if !(1..=4).contains(&len_size) {
        return None;
    }
    let mut out = Vec::with_capacity(data.len() + 128);
    for p in params {
        out.extend_from_slice(&[0, 0, 0, 1]);
        out.extend_from_slice(p);
    }
    let mut i = 0;
    while i < data.len() {
        let len = data.get(i..i + len_size)?.iter().fold(0usize, |a, b| a << 8 | *b as usize);
        i += len_size;
        let nal = data.get(i..i.checked_add(len)?)?;
        out.extend_from_slice(&[0, 0, 0, 1]);
        out.extend_from_slice(nal);
        i += len;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_3_and_4_byte_startcodes() {
        let d = [0, 0, 0, 1, 0x67, 1, 2, 0, 0, 1, 0x68, 3, 0, 0, 0, 1, 0x65, 9, 0, 0, 3, 1, 8];
        let n = split_annexb(&d);
        assert_eq!(n, vec![&[0x67u8, 1, 2][..], &[0x68, 3], &[0x65, 9, 0, 0, 3, 1, 8]]);
        assert_eq!(n.iter().map(|x| nal_type(x)).collect::<Vec<_>>(), vec![NAL_SPS, NAL_PPS, NAL_IDR]);
        assert!(split_annexb(&[]).is_empty());
        assert!(split_annexb(&[1, 2, 3, 4]).is_empty());
        assert!(split_annexb(&[0, 0, 1]).is_empty());
    }

    #[test]
    fn roundtrip_through_avcc() {
        let nals: Vec<Vec<u8>> = vec![vec![0x65; 300], vec![0x41, 7, 7], (1..=255).collect()];
        let avcc = to_avcc(nals.iter().map(|v| v.as_slice()));
        let sps = vec![0x67, 5];
        let ab = avcc_to_annexb(&avcc, 4, &[sps.clone()]).unwrap();
        let back = split_annexb(&ab);
        assert_eq!(back[0], &sps[..]);
        assert_eq!(back[1..].iter().map(|n| n.to_vec()).collect::<Vec<_>>(), nals);
    }

    #[test]
    fn broken_lengths_are_rejected_without_panic() {
        assert!(avcc_to_annexb(&[0, 0, 0, 9, 1], 4, &[]).is_none());
        assert!(avcc_to_annexb(&[0, 0], 4, &[]).is_none());
        assert!(avcc_to_annexb(&[255, 255, 255, 255, 1], 4, &[]).is_none());
        assert!(avcc_to_annexb(&[1], 0, &[]).is_none());
    }
}
