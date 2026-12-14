use thiserror::Error;

#[derive(Error, Debug)]
pub enum Error {
    #[error("E/A-Fehler: {0}")]
    Io(#[from] std::io::Error),
    #[error("Krypto-Fehler: {0}")]
    Crypto(String),
    #[error("Protokollfehler: {0}")]
    Protocol(String),
    #[error("Koppeln fehlgeschlagen (falsche PIN oder abgelehnt)")]
    PairingFailed,
    #[error("Gerät ist nicht gekoppelt")]
    NotPaired,
    #[error("Serialisierung: {0}")]
    Codec(#[from] postcard::Error),
    #[error("Konfiguration: {0}")]
    Config(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl From<snow::Error> for Error {
    fn from(e: snow::Error) -> Self {
        Error::Crypto(e.to_string())
    }
}
