//! The regions of the window that F6 goes through: the list, what was said, the box and the panel.

use super::{App, Machines, View, late};
use crate::{composer, conversation, sheet::Setter, theme::Theme, welcome};
use egui::{Context, Id, Popup, Rect};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Region {
    List,
    Said,
    Box,
    Panel,
    Tour,
}

/// Those on screen in the last frame, in the order of the keys.
pub(super) type Regions = Vec<(Region, Rect)>;

impl App {
    /// Whether something covers all of the window, and keeps the keyboard.
    pub(super) fn is_covered(&self, ctx: &Context) -> bool {
        // What asks something over the window was drawn in the last frame, and the others open in this one.
        let asks = ctx.memory(|memory| memory.top_modal_layer().is_some());
        asks || self.looked.is_some() || self.search.is_some() || self.folders.is_some() || self.imports.is_some()
    }

    /// Takes the keyboard to the region after the one that has it, or to the one before, and goes round. From outside
    /// of them all, it goes to the first or to the last.
    pub(super) fn leap(&mut self, ctx: &Context, forward: bool) -> Option<()> {
        let count = self.regions.len();
        if count == 0 || self.is_covered(ctx) {
            return None;
        }
        Popup::close_all(ctx);
        let here = self.here(ctx);
        let from = here.unwrap_or(if forward { count - 1 } else { 0 });
        let id = (1..=count).find_map(|step| {
            let next = (from + if forward { step } else { count - step }) % count;
            if here == Some(next) && count > 1 { None } else { self.lands(ctx, self.regions[next].0) }
        })?;
        ctx.memory_mut(|memory| memory.request_focus(id));
        Some(())
    }

    pub(super) fn is_in(&self, ctx: &Context, region: Region) -> bool {
        self.here(ctx).is_some_and(|at| self.regions[at].0 == region)
    }

    /// The region that has the keyboard.
    fn here(&self, ctx: &Context) -> Option<usize> {
        let held = ctx.memory(|memory| memory.focused())?;
        let own = match held {
            _ if held == composer::field() => Some(Region::Box),
            _ if held == conversation::landing() => Some(Region::Said),
            _ => None,
        };
        // The panel can be over the others.
        let at = late::drawn(ctx, held).map(|held| held.center());
        self.regions.iter().rposition(|(region, place)| match own {
            Some(own) => own == *region,
            None => at.is_some_and(|at| place.contains(at)),
        })
    }

    /// What takes the keyboard in a region, once it is brought in view.
    fn lands(&mut self, ctx: &Context, region: Region) -> Option<Id> {
        let set = &Setter { ctx, theme: &Theme::of(ctx), words: self.words };
        match region {
            Region::List => {
                let machines = Machines::of(&self.hub, &self.store, self.shown);
                let view = View { set, store: &self.store, shown: self.shown, seat: self.hub.seat, machines };
                self.sidebar.land(&view)
            }
            Region::Said => {
                self.timeline.go_to_end();
                Some(conversation::landing())
            }
            // There is none before the first project.
            Region::Box => {
                ctx.read_response(composer::field())?;
                self.composer.landed = true;
                Some(composer::field())
            }
            Region::Panel => Some(self.sidebar.kept.panel.landing(self.shown.thread()?, self.words, &self.store)),
            Region::Tour => Some(welcome::landing()),
        }
    }
}
