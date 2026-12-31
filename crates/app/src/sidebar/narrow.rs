//! A page on the screen of a phone, which has room for one thing at a time: a list, or what was chosen in it.

use super::Sidebar;
use crate::{
    app::{Order, Shown, View},
    foot::Tally,
    over,
    phone::{self, Place},
    theme::FRAME_GAP,
};
use egui::{Context, Event, Key, Modifiers, Popup, Rect, Ui, Vec2};

#[derive(Clone, Copy)]
pub struct Narrow {
    /// The list is what shows.
    listed: bool,
    place: Place,
    side: f32,
}

/// Has what covers the page do what it does for Escape: it may have something to ask first.
fn shuts(ctx: &Context) {
    ctx.memory_mut(|memory| memory.focused().into_iter().for_each(|on| memory.surrender_focus(on)));
    let (key, modifiers) = (Key::Escape, Modifiers::NONE);
    let pressed = Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
    ctx.input_mut(|input| input.events.push(pressed));
}

impl Sidebar {
    /// How far the list goes.
    pub fn side(&self) -> f32 {
        self.narrow.map_or_else(|| self.kept.side(), |narrow| narrow.side)
    }

    /// Whether the list is all that there is room for, when it shows. A window of a desktop keeps both. The settings
    /// have a list of their own, which is left for that of the conversations.
    /// A step back of a phone shuts first the tour that hangs over them, which `tour` tells to leave, then what covers
    /// all of it, as a page of a mochi does, which `over` says.
    pub fn fits(
        &mut self,
        view: &View,
        size: Vec2,
        (tour, over): (Option<&mut bool>, bool),
        orders: &mut Vec<Order>,
    ) -> bool {
        let (ctx, shown) = (view.set.ctx, view.shown);
        let settles = if let Shown::Settings(page) = shown { Some(page) } else { None };
        let (mut listed, place) = self.narrow.map_or_else(Default::default, |narrow| (narrow.listed, narrow.place));
        listed |= self.narrow.is_none();
        let is_narrow = phone::is_on(ctx);
        let covered = over || ctx.memory(|memory| memory.top_modal_layer().is_some());
        let away = !listed || settles.is_some() || place != Place::Conversations;
        let inside = away || covered || tour.is_some() || Popup::is_any_open(ctx);
        self.narrow = is_narrow.then_some(Narrow { listed, place, side: size.x - FRAME_GAP });
        if is_narrow && over::back(ctx, inside) {
            match (tour, listed, settles) {
                (Some(leaves), ..) => *leaves = true,
                (None, ..) if covered => shuts(ctx),
                (None, false, Some(page)) if page.over().is_some() => {
                    orders.extend(page.over().map(|page| Order::Setting(page, None)));
                }
                (None, false, _) if let Some(wish) = self.kept.panel.over(shown) => orders.push(Order::Panel(wish)),
                (None, false, _) => self.goes_back(view, orders),
                (None, true, Some(_)) => orders.push(Order::Leave),
                (None, true, None) => self.goes(Place::Conversations),
            }
        }
        is_narrow
    }

    /// Goes back from what was chosen to the conversation that began it, or to the list that it was chosen in.
    pub fn goes_back(&mut self, view: &View, orders: &mut Vec<Order>) {
        let is_of_it = !matches!(view.shown, Shown::Activity | Shown::Settings(_));
        if let Some(parent) = view.parent() {
            #[cfg(target_os = "android")]
            crate::browser::handed(|handed| handed.goes_back());
            orders.push(Order::Show(Shown::Thread(parent)));
        } else if is_of_it && self.place() == Some(Place::Activity) {
            orders.push(Order::Show(Shown::Activity));
        } else {
            self.lists(true);
        }
    }

    pub fn listed_alone(&self) -> Option<bool> {
        self.narrow.map(|narrow| narrow.listed)
    }

    /// The list that a phone is at, where there is room for one thing.
    pub fn place(&self) -> Option<Place> {
        self.narrow.map(|narrow| narrow.place)
    }

    /// What there is to count in all of the lists, whether one of them shows or not.
    pub fn tally(&mut self, ui: &Ui, view: &View) -> Tally {
        if self.is_away(view.machines) {
            self.refresh(ui, view, Rect::NOTHING);
        }
        Tally::of(view, self.known.iter())
    }

    /// Has a page that begins show what was chosen, and not the list, where there is room for one of them.
    #[cfg(afar)]
    pub fn enters(&mut self) {
        self.narrow = Some(Narrow { listed: false, place: Place::default(), side: 0.0 });
    }

    /// Goes to this list of a phone.
    pub fn goes(&mut self, place: Place) {
        if let Some(narrow) = &mut self.narrow {
            (narrow.listed, narrow.place) = (place != Place::Activity, place);
        }
    }

    /// Shows the list or what was chosen in it, where there is room for one of them.
    pub fn lists(&mut self, listed: bool) {
        if let Some(narrow) = &mut self.narrow {
            narrow.listed = listed;
            if listed && narrow.place == Place::Activity {
                narrow.place = Place::Conversations;
            }
        }
    }
}
