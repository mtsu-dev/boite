//! Which surfaces the launcher offers: a person can put most of them away.

use super::Surface;
use crate::{app::Order, habits::Control, incidents::is_on, store::Store, words::Words};

impl Surface {
    /// Those of them that the person did not put away.
    pub(super) fn shown(store: &Store) -> impl Iterator<Item = &'static Self> {
        Self::there(store).filter(|one| one.is_shown(store))
    }

    pub(super) fn is_shown(&self, store: &Store) -> bool {
        self.control().is_none_or(|control| store.shows(control))
    }

    /// All that the conversation on screen can have. The incidents and the canvas are only for who turned them on, and the
    /// screen of an agent is there once it ran a program on one.
    pub(super) fn there(store: &Store) -> impl Iterator<Item = &'static Self> {
        let (incidents, designs) = (is_on(store), store.designs);
        let plays = store.open.as_ref().is_some_and(|open| store.played.has(open.thread));
        Self::OFFERED.iter().filter(move |one| match one {
            Self::Incidents => incidents,
            Self::Design => designs,
            Self::Screen => plays,
            _ => true,
        })
    }

    /// Whether the person can put it away.
    pub(super) fn is_offered(&self) -> bool {
        self.control().is_some()
    }

    /// Puts it away, or offers it again.
    pub(super) fn turned(&self, store: &Store) -> Option<Order> {
        Some(store.hidden.turned(self.control()?))
    }

    /// Those that can be put away, with their names.
    pub fn controls(words: &Words, store: &Store) -> impl Iterator<Item = (Control, String)> {
        Self::there(store).filter_map(|one| Some((one.control()?, one.card(words).1)))
    }

    const fn control(&self) -> Option<Control> {
        Some(match self {
            Self::Agents => Control::Agents,
            Self::Changes => Control::Changes,
            Self::Files => Control::Files,
            Self::Browser => Control::Browser,
            Self::Tasks => Control::Tasks,
            Self::Messages => Control::Messages,
            Self::Trace => Control::Trace,
            Self::Council => Control::Council,
            Self::Incidents => Control::Incidents,
            Self::Design => Control::Design,
            Self::File(_)
            | Self::Window
            | Self::Devices
            | Self::Screen
            | Self::Desk
            | Self::Card
            | Self::Site(_)
            | Self::App(_) => return None,
        })
    }
}
