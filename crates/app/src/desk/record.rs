//! What a core leaves in its data folder for whoever looks for it.

use serde::Deserialize;
use std::{
    fs::{self, File},
    io::ErrorKind,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    path::Path,
};

/// `core.json`: where it answers.
#[derive(Clone, Deserialize)]
pub struct Record {
    #[serde(default)]
    host: String,
    pub port: u16,
    pub token: String,
    #[serde(default)]
    pub pid: u32,
}

impl Record {
    pub fn read(folder: &Path) -> Option<Self> {
        serde_json::from_slice(&fs::read(folder.join("core.json")).ok()?).ok()
    }

    pub fn address(&self) -> String {
        // One that listens on every address does so on this one.
        let host = self.host.parse::<IpAddr>().ok().filter(|host| !host.is_unspecified());
        SocketAddr::new(host.unwrap_or(Ipv4Addr::LOCALHOST.into()), self.port).to_string()
    }
}

/// `core.starting.json`: what one does before it answers.
#[derive(Deserialize)]
pub struct Starting {
    pub phase: String,
}

impl Starting {
    /// The file stays where a core died, so it means something only while one runs.
    pub fn read(folder: &Path) -> Option<Self> {
        serde_json::from_slice(&fs::read(folder.join("core.starting.json")).ok()?).ok()
    }
}

/// Whether no core has this folder, for sure: what one that died left there answers nobody.
pub fn is_left(folder: &Path) -> bool {
    match File::open(folder.join("core.lock")) {
        Ok(file) => file.try_lock_shared().is_ok(),
        Err(error) => error.kind() == ErrorKind::NotFound,
    }
}

/// Whether a core has this folder. The system holds the lock for it, and lets go of it when that core ends however it
/// does, so nothing here depends on the number of a process.
pub fn is_held(folder: &Path) -> bool {
    File::open(folder.join("core.lock")).is_ok_and(|file| match file.try_lock_shared() {
        Err(fs::TryLockError::WouldBlock) => true,
        // Windows keeps others from a file that is held, whatever they want with it.
        Err(fs::TryLockError::Error(_)) => cfg!(windows),
        Ok(()) => false,
    })
}
