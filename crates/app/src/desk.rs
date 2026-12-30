//! What makes the window a program of its computer: the core it starts and finds again, the one window of a folder, and
//! what is left of one that broke.

#[cfg(not(target_arch = "wasm32"))]
pub mod area;
pub mod away;
pub mod bar;
pub mod brand;
pub mod calm;
#[cfg(windows)]
pub mod card;
pub mod diary;
pub mod dropping;
pub mod failure;
#[cfg_attr(target_arch = "wasm32", path = "browser/far.rs")]
pub mod far;
#[cfg(not(target_arch = "wasm32"))]
pub mod finder;
pub mod hold;
#[cfg(not(target_arch = "wasm32"))]
mod http;
pub mod instance;
#[cfg(target_os = "linux")]
pub mod keyboard;
pub mod login;
pub mod material;
#[cfg(target_os = "macos")]
pub mod menu;
#[cfg_attr(target_arch = "wasm32", path = "browser/opening.rs")]
pub mod opening;
#[cfg(not(target_arch = "wasm32"))]
mod parts;
#[cfg(not(target_arch = "wasm32"))]
mod program;
pub mod record;
#[cfg(windows)]
pub mod rows;
#[cfg(unix)]
mod session;
pub mod setting;
#[cfg(target_os = "linux")]
pub mod shade;
pub mod sure;
#[cfg_attr(target_arch = "wasm32", path = "browser/tray.rs")]
pub mod tray;
pub mod update;

use serde_json::json;
use std::{
    env,
    path::PathBuf,
    sync::{Arc, Mutex},
};

/// The release this window came with.
pub(crate) fn release() -> &'static str {
    option_env!("BOITE_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"))
}

/// What a person asks of the window itself, or of the core behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wish {
    /// Another core in the place of the one that says nothing, once they are sure.
    Restart,
    RestartNow,
    /// Tries another machine again, as a new one when it turned this computer away.
    Reconnect,
    /// Has its Boite follow Nightly, once they are sure.
    NightlyThere,
    Minimize,
    /// Makes it as large as the screen, or as it was.
    Maximize,
    Close,
    /// Brings it back, wherever it was.
    Show,
    /// Leaves, whatever closing does.
    Quit,
    /// The same, once they are sure.
    Leave,
    /// What its computer gives it: an icon beside the clock, and a start when the person signs in.
    Has {
        tray: bool,
        login: bool,
    },
    /// The pointer is on the icon beside the clock, which stands there, or left it.
    Hover(Option<crate::glance::Spot>),
    /// What comes next for the Boite after this one.
    Update(update::Step),
    /// Follows Nightly, once they are sure.
    Nightly,
}

/// What the window has of its computer. That of a test has nothing but the folder.
#[derive(Clone)]
pub struct Desk {
    pub folder: PathBuf,
    /// The program that is a core, when this window may start one.
    pub program: Option<PathBuf>,
    /// Whether that program takes the place of a core of another release.
    pub replaces: bool,
    /// What went wrong the last time, and where that is written.
    pub broke: Option<PathBuf>,
    /// Held for as long as the window lives.
    pub instance: Option<Arc<instance::Instance>>,
    /// Who draws the bar of the window.
    pub frame: bar::Frame,
    /// What its system puts behind it.
    pub glass: material::Glass,
    /// Whether it is part of its desktop: an icon beside the clock, and a start when the person signs in.
    pub tray: bool,
    /// It started by itself, and waits there until it is asked for.
    pub alone: bool,
    /// Where the next one comes from.
    pub source: Option<update::Source>,
    /// Closed while the program is replaced: no core starts then.
    pub gate: Arc<update::stop::Gate>,
    /// What starts once this window is gone.
    pub next: Arc<Mutex<Option<update::Next>>>,
}

impl Desk {
    /// A window that only looks for the core of this folder.
    pub fn plain(folder: PathBuf) -> Self {
        Self {
            folder,
            program: None,
            replaces: false,
            broke: None,
            instance: None,
            frame: bar::Frame::System,
            glass: material::Glass::default(),
            tray: false,
            alone: false,
            source: None,
            gate: Arc::default(),
            next: Arc::default(),
        }
    }

    /// The one window of its folder, or nothing when another has it, which shows itself.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open(folder: PathBuf, alone: bool) -> Option<Self> {
        failure::watch(&folder);
        let instance = instance::Instance::claim(&folder, !alone)?;
        let broke = failure::last(&folder);
        let version = release();
        let (system, processor) = (env::consts::OS, env::consts::ARCH);
        diary::note(
            &folder,
            ("startup", "shell.start"),
            &format!("Boite {version} starts on {system} {processor}"),
            json!({ "version": version, "pid": std::process::id(), "hidden": alone, "os": system, "arch": processor }),
        );
        // Whoever names a core says which one they want.
        let replaces = env::var_os("BOITE_CORE").is_none();
        Some(Self {
            program: program::beside(),
            replaces,
            broke,
            instance: Some(Arc::new(instance)),
            frame: bar::frame(),
            tray: true,
            alone,
            source: update::Source::of_this(),
            ..Self::plain(folder)
        })
    }

    /// Starts the one that took the place of this program, once this window let go of its folder.
    pub fn hand_over(self) {
        let next = self.next.lock().ok().and_then(|mut next| next.take());
        let folder = self.folder.clone();
        drop(self);
        if let Some(Err(error)) = next.map(|next| next.start()) {
            failure::write(&folder, &format!("the new version could not be started: {error}"));
        }
    }

    /// The window broke: starts it again in a new process, which says so. One that breaks again and again stays closed.
    pub fn comes_back(self) {
        failure::mark(&self.folder);
        if !failure::may_come_back(&self.folder) {
            return;
        }
        if let Ok(mut next) = self.next.lock()
            && next.is_none()
        {
            *next = update::Next::again().ok();
        }
        self.hand_over();
    }

    /// Writes down why there is no window.
    pub fn fails(&self, error: impl std::fmt::Display) -> anyhow::Error {
        failure::write(&self.folder, &format!("the window could not open: {error}"));
        failure::mark(&self.folder);
        anyhow::anyhow!("{error}")
    }
}
