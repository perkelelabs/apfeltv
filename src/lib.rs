//! ApfelTV: AirPlay mirroring and remote control for Apple TV.

pub mod companion;
pub mod crypto;
pub mod discovery;
pub mod opack;
pub mod pairing;
pub mod remote;
pub mod store;
pub mod tlv8;

use std::io::ErrorKind;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The receiver has no (valid) pairing with us; a new PIN pairing fixes it.
    NeedsPairing,
    Other(String),
}

impl Error {
    pub fn new(message: impl Into<String>) -> Self {
        Self::Other(message.into())
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NeedsPairing => f.write_str("the remote is not paired with this device"),
            Self::Other(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(err: std::io::Error) -> Self {
        Self::new(match err.kind() {
            ErrorKind::UnexpectedEof | ErrorKind::ConnectionReset => {
                "the receiver closed the connection".to_owned()
            }
            ErrorKind::WouldBlock | ErrorKind::TimedOut => "the receiver did not answer".to_owned(),
            _ => err.to_string(),
        })
    }
}
