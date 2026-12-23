//! What only a Mac has.

mod changes;
pub mod desktop;
mod events;
pub mod machine;
mod processes;
pub mod view;

pub use changes::{Changes, Tree};
pub use processes::*;

use std::{future::pending, io};

/// What holds the machine back from its sleep, the first that is allowed to.
pub const AWAKE: &[&[&str]] = &[&["caffeinate", "-i"]];

/// Nothing here keeps conversations apart.
pub fn launcher() -> Option<&'static str> {
    None
}

/// The system does that well by itself.
pub fn share_memory() {}

pub const BROWSERS: &[&str] = &[
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    "/Applications/Chromium.app/Contents/MacOS/Chromium",
    "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
    "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
];

/// What has a browser draw on the graphics card. That of a virtual machine loses its device for tens of seconds.
pub fn graphics() -> Option<&'static [&'static str]> {
    let asked = std::process::Command::new("/usr/sbin/sysctl").args(["-n", "kern.hv_vmm_present"]).output();
    asked.is_ok_and(|said| said.stdout.starts_with(b"0")).then_some(&[])
}

/// Whether an adapter is on the network that this machine is on, by its name alone. `is_made` knows the others.
pub fn adapters(is_made: fn(&str) -> bool) -> Box<dyn Fn(&str) -> bool> {
    Box::new(move |name| !is_made(name))
}

/// The system takes them.
pub struct Orphans;

impl Orphans {
    pub fn adopt() -> io::Result<Self> {
        Ok(Self)
    }

    pub async fn ended(&mut self) {
        pending().await
    }

    pub fn bury(&self, _ours: &[u32]) {}
}
