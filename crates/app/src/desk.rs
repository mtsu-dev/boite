//! What makes the window a program of its computer: the core it starts and finds again, the one window of a folder, and
//! what is left of one that broke.

pub mod away;
pub mod bar;
pub mod dropping;
pub mod failure;
pub mod finder;
pub mod hold;
mod http;
pub mod instance;
pub mod login;
pub mod opening;
mod program;
pub mod record;
pub mod setting;
pub mod sure;
pub mod tray;

use std::{env, path::PathBuf, sync::Arc};

/// What a person asks of the window itself, or of the core behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wish {
    /// Another core in the place of the one that says nothing, once they are sure.
    Restart,
    RestartNow,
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
    /// Whether it is part of its desktop: an icon beside the clock, and a start when the person signs in.
    pub tray: bool,
    /// It started by itself, and waits there until it is asked for.
    pub alone: bool,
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
            tray: false,
            alone: false,
        }
    }

    /// The one window of its folder, or nothing when another has it, which shows itself.
    pub fn open(folder: PathBuf, alone: bool) -> Option<Self> {
        failure::watch(&folder);
        let instance = instance::Instance::claim(&folder, !alone)?;
        let broke = failure::last(&folder);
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
            ..Self::plain(folder)
        })
    }

    /// Writes down why there is no window.
    pub fn fails(&self, error: impl std::fmt::Display) -> anyhow::Error {
        failure::write(&self.folder, &format!("the window could not open: {error}"));
        failure::mark(&self.folder);
        anyhow::anyhow!("{error}")
    }
}
