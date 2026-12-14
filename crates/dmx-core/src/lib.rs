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

/// Error for a serial port that failed to open, with the fix when there is a
/// well-known one.
pub(crate) fn port_open_error(name: &str, e: serialport::Error) -> Error {
    let denied = e.kind() == serialport::ErrorKind::Io(std::io::ErrorKind::PermissionDenied);
    if cfg!(target_os = "linux") && denied {
        // Serial devices belong to the dialout group on Debian and Ubuntu
        // (uucp on Arch and Fedora); a new member must log in again.
        return Error::msg(format!(
            "Your user is not allowed to use {name}. Run `sudo usermod -aG dialout $USER` \
             (the group is uucp on Arch and Fedora), then log out and back in."
        ));
    }
    Error::msg(format!("Cannot open {name}: {e}"))
}
