//! Bindet geheime Schlüssel an dieses Gerät und Benutzerkonto (Windows DPAPI, ohne Admin).
//! Eine kopierte Schlüsseldatei lässt sich auf einem anderen PC oder unter einem anderen
//! Benutzerkonto nicht entschlüsseln. Schutz gegen Schadsoftware, die im selben Benutzerkonto
//! läuft, bietet das nicht.

use crate::{Error, Result};

#[cfg(windows)]
pub fn protect(data: &[u8]) -> Result<Vec<u8>> {
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{CryptProtectData, CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN};
    unsafe {
        let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
        let mut output = CRYPT_INTEGER_BLOB::default();
        CryptProtectData(&input, None, Some(&entropy_blob()), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut output)
            .map_err(|e| Error::Crypto(format!("DPAPI-Schutz fehlgeschlagen: {e}")))?;
        let v = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(output.pbData as *mut _)));
        Ok(v)
    }
}

#[cfg(windows)]
pub fn unprotect(data: &[u8]) -> Result<Vec<u8>> {
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{CryptUnprotectData, CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN};
    unsafe {
        let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
        let mut output = CRYPT_INTEGER_BLOB::default();
        CryptUnprotectData(&input, None, Some(&entropy_blob()), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut output).map_err(|_| {
            Error::Config(
                "Der Schlüssel ist an ein anderes Gerät oder Benutzerkonto gebunden und lässt sich hier nicht verwenden. \
                 Dieses Gerät muss neu gekoppelt werden."
                    .into(),
            )
        })?;
        let v = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(output.pbData as *mut _)));
        Ok(v)
    }
}

#[cfg(windows)]
const ENTROPY: &[u8] = b"zenview-identity-v1";

#[cfg(windows)]
fn entropy_blob() -> windows::Win32::Security::Cryptography::CRYPT_INTEGER_BLOB {
    windows::Win32::Security::Cryptography::CRYPT_INTEGER_BLOB { cbData: ENTROPY.len() as u32, pbData: ENTROPY.as_ptr() as *mut u8 }
}

#[cfg(not(windows))]
pub fn protect(_data: &[u8]) -> Result<Vec<u8>> {
    Err(Error::Crypto("Gerätebindung nur unter Windows verfügbar".into()))
}
#[cfg(not(windows))]
pub fn unprotect(_data: &[u8]) -> Result<Vec<u8>> {
    Err(Error::Crypto("Gerätebindung nur unter Windows verfügbar".into()))
}

pub fn available() -> bool {
    cfg!(windows)
}
