//! Which surfaces the launcher offers: a person can put most of them away.

use super::Surface;
use crate::{app::Order, habits::Control, store::Store, words::Words};

impl Surface {
    /// Those of them that the person did not put away.
    pub(super) fn shown(store: &Store) -> impl Iterator<Item = &'static Self> {
        Self::OFFERED.iter().filter(|one| one.is_shown(store))
    }

    pub(super) fn is_shown(&self, store: &Store) -> bool {
        self.control().is_none_or(|control| store.shows(control))
    }

    /// Puts it away, or offers it again.
    pub(super) fn turned(&self, store: &Store) -> Option<Order> {
        Some(store.hidden.turned(self.control()?))
    }

    /// Those that can be put away, with their names.
    pub fn controls(words: &Words) -> impl Iterator<Item = (Control, String)> {
        Self::OFFERED.iter().filter_map(|one| Some((one.control()?, one.card(words).1)))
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
            Self::File(_) | Self::Window | Self::Desk | Self::Card => return None,
        })
    }
}
