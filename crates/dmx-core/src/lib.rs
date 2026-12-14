//! DMX protocols, devices and engines for DMX-Tester. No UI code lives here.

pub mod artnet;
pub mod drivers;
pub mod enttec;
pub mod hub;
pub mod input;
pub mod net;
pub mod opendmx;
pub mod output;
pub mod sacn;
pub mod stats;
pub mod timing;

/// Number of slots in a DMX universe.
pub const UNIVERSE_SIZE: usize = 512;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Serial(#[from] serialport::Error),
    #[error("{0}")]
    Msg(String),
}

impl Error {
    pub fn msg(text: impl Into<String>) -> Self {
        Error::Msg(text.into())
    }
}

pub type Result<T> = std::result::Result<T, Error>;
