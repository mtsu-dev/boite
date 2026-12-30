//! Boite: how a window hides and shows again. Wayland has no request for it. A window is seen for as long as its surface
//! has a picture, and one whose picture is taken off is as if it was just made: it says again what it is, commits
//! without a picture, and draws once the compositor answered (xdg_surface and xdg_toplevel, "unmapping").

use std::time::{Duration, Instant};

use sctk::shell::xdg::window::DecorationMode;
use sctk::shell::WaylandSurface;

use super::{FrameCallbackState, WindowState};

/// How long a window that hides waits to hear that its last picture arrived. It hears nothing where nobody sees it.
const ARRIVES: Duration = Duration::from_millis(100);
/// How long it waits for its place where one may never come.
const ANSWERS: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Presence {
    /// The compositor gave it a place, and no picture is there yet.
    Bare,
    /// It has a picture.
    Drawn,
    /// Its picture goes, then at the latest. Until the last one arrived, a driver may still be sending it.
    Leaving(Instant),
    /// It has no picture and no place.
    Gone,
    /// It asked for its place, and does without an answer from then on.
    Back(Option<Instant>),
}

impl Presence {
    pub(super) fn is_drawn(&mut self) {
        if *self == Self::Bare {
            *self = Self::Drawn;
        }
    }

    /// The compositor answered. Whether it was asked.
    pub(super) fn is_back(&mut self) -> bool {
        let asked = matches!(self, Self::Back(_));
        if asked {
            *self = Self::Bare;
        }
        asked
    }
}

impl WindowState {
    pub fn is_visible(&self) -> bool {
        self.visible
    }

    /// Whether it takes no picture: none is wanted, or one would be an error.
    pub fn is_away(&self) -> bool {
        !self.visible || matches!(self.presence, Presence::Gone | Presence::Back(_))
    }

    /// Whether what the compositor says of its place is for the one that it was.
    pub fn is_gone(&self) -> bool {
        self.presence == Presence::Gone
    }

    pub fn set_app_id(&mut self, app_id: String) {
        self.window.set_app_id(app_id.clone());
        self.app_id = Some(app_id);
    }

    /// Whether that changes anything. One that hides leaves in the next round of the loop.
    pub fn set_visible(&mut self, visible: bool) -> bool {
        if self.visible == visible {
            return false;
        }
        self.visible = visible;
        self.presence = match (visible, self.presence) {
            (false, Presence::Drawn) => Presence::Leaving(Instant::now() + ARRIVES),
            (true, Presence::Leaving(_)) => Presence::Drawn,
            (true, Presence::Gone) => self.ask_back(),
            (_, presence) => presence,
        };
        true
    }

    /// Says all that a new window says, and asks for its place.
    fn ask_back(&mut self) -> Presence {
        self.frame_callback_reset();
        let window = &self.window;
        window.request_decoration_mode(Some(match self.decorate {
            true => DecorationMode::Server,
            false => DecorationMode::Client,
        }));
        if let Some(app_id) = &self.app_id {
            window.set_app_id(app_id.clone());
        }
        window.set_title(&self.title);
        window.set_min_size(Some(self.min_inner_size.into()));
        window.set_max_size(self.max_inner_size.map(Into::into));
        if let Some(last) = &self.last_configure {
            if last.is_maximized() {
                window.set_maximized();
            }
            if last.is_fullscreen() {
                window.set_fullscreen(None);
            }
        }
        window.commit();
        // Hyprland up to 0.55 answers a new window alone, and takes a picture without that.
        let hyprland = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some();
        Presence::Back(hyprland.then(|| Instant::now() + ANSWERS))
    }

    pub fn waits_until(&self) -> Option<Instant> {
        match self.presence {
            Presence::Leaving(until) => Some(until),
            Presence::Back(until) => until,
            _ => None,
        }
    }

    /// Whether its picture can go.
    pub fn leaves(&self, now: Instant) -> bool {
        let arrived = self.frame_callback_state != FrameCallbackState::Requested;
        matches!(self.presence, Presence::Leaving(until) if arrived || now >= until)
    }

    pub fn leave(&mut self, now: Instant) {
        if !self.leaves(now) {
            return;
        }
        let surface = self.window.wl_surface();
        surface.attach(None, 0, 0);
        surface.commit();
        // After it, so that what is around the window goes in one piece with it.
        self.frame = None;
        self.presence = Presence::Gone;
    }

    /// Goes on without an answer when it is time to. Whether it did.
    pub fn gives_up_waiting(&mut self, now: Instant) -> bool {
        let gives_up = matches!(self.presence, Presence::Back(Some(until)) if now >= until);
        if gives_up {
            self.presence = Presence::Bare;
            self.resize(self.size);
        }
        gives_up
    }
}
