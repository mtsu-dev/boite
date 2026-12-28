//! The conversations that are kept open side by side, as tabs over the one on screen. As in a browser, one that is opened
//! takes the place of the tab it was opened from, and a person can ask for one beside it. They show from two on.

use crate::{
    app::{Machines, Order, Seat, Shown, View},
    cut,
    sheet::{Look, press},
    store::Store,
    texts::{CLOSE_NAMED, Text, UNTITLED},
    theme::{CONTROL_HEAD, Face, RADIUS_MD, TEXT_META, Theme, icon},
};
use api::{ThreadId, threads::Thread};
use egui::{
    EventFilter, Id, Key, Modifiers, PointerButton, Rect, Role, ScrollArea, Ui, UiBuilder, pos2,
    scroll_area::ScrollBarVisibility::AlwaysHidden, vec2,
};
use serde::{Deserialize, Serialize};

pub const OPEN_IN_TAB: Text = Text("Open in a new tab", "Ouvrir dans un nouvel onglet");
const ALL: Text = Text("Open conversations", "Conversations ouvertes");
const UNREAD: Text = Text("{}, unread", "{}, non lu");
/// More than a window can show: the oldest beyond go.
const MOST: usize = 24;
/// How wide a tab is, and at least: then they scroll.
const WIDE: f32 = 220.0;
const LEAST: f32 = 136.0;
const GAP: f32 = 2.0;
/// The machine of those that came from the app before this window, until this computer says which one it is.
pub const OWN: &str = "";
/// The room of its cross.
const CROSS: f32 = 26.0;
/// How high all of them are.
const TALL: f32 = CONTROL_HEAD + 13.0;

#[derive(Clone, Copy, Debug)]
pub enum Wish {
    /// Opens it beside the one on screen, which stays.
    Open(Seat, ThreadId),
    Close(Seat, ThreadId),
}

/// A conversation on a machine, as it is kept from one opening to the next.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tab {
    /// The key of its machine.
    pub core: String,
    pub thread: ThreadId,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tabs {
    all: Vec<Tab>,
    /// The one on screen, or that was before something else took its place.
    last: Option<Tab>,
    /// Something else did: what opens next does not come from a tab.
    #[serde(skip)]
    away: bool,
}

/// Whether it can have a tab. A mochi has its own page, and a private one is erased when it is left.
pub fn can(thread: &Thread) -> bool {
    !thread.incognito && !thread.archived && thread.agent_session_id.is_none()
}

impl Tabs {
    pub fn all(&self) -> &[Tab] {
        &self.all
    }

    /// Goes with what is on screen.
    pub fn follow(&mut self, shown: Option<&Tab>) {
        let Some(shown) = shown.filter(|_| !self.all.is_empty()) else {
            self.away = !self.all.is_empty();
            return;
        };
        if self.last.as_ref() == Some(shown) && !self.away {
            return;
        }
        let (from, away) = (self.last.replace(shown.clone()), std::mem::take(&mut self.away));
        if self.all.contains(shown) {
            return;
        }
        match self.all.iter().position(|tab| Some(tab) == from.as_ref()) {
            None => self.all.push(shown.clone()),
            Some(at) if away => self.all.insert(at + 1, shown.clone()),
            Some(at) => self.all[at] = shown.clone(),
        }
        self.trim(from.as_ref(), shown);
    }

    /// Puts one beside that on screen, which has a tab from then on.
    pub fn open(&mut self, shown: &Tab, tab: &Tab) {
        if shown == tab || self.all.contains(tab) {
            return;
        }
        let at = self.all.iter().position(|one| one == shown).unwrap_or_else(|| {
            self.all.push(shown.clone());
            self.all.len() - 1
        });
        self.all.insert(at + 1, tab.clone());
        self.last = Some(shown.clone());
        self.trim(Some(shown), tab);
    }

    /// Closes one. Says which one to show, when it was on screen.
    pub fn close(&mut self, tab: &Tab, shown: Option<&Tab>) -> Option<Tab> {
        let at = self.all.iter().position(|one| one == tab)?;
        self.all.remove(at);
        let next = self.all.get(at).or(self.all.last()).filter(|_| shown == Some(tab)).cloned();
        self.last = next.clone().or(self.last.take());
        self.settle();
        next
    }

    /// This computer is that one.
    pub fn are_of(&mut self, core: &str) {
        let own = self.all.iter_mut().chain(&mut self.last).filter(|tab| tab.core == OWN);
        own.for_each(|tab| tab.core = core.into());
    }

    /// Lets go of those that are not to be opened any more.
    pub fn keep(&mut self, is_there: impl Fn(&Tab) -> bool) {
        self.all.retain(is_there);
        self.settle();
    }

    fn settle(&mut self) {
        if self.all.len() < 2 {
            *self = Self::default();
        }
    }

    fn trim(&mut self, from: Option<&Tab>, new: &Tab) {
        while self.all.len() > MOST {
            let Some(oldest) = self.all.iter().position(|tab| Some(tab) != from && tab != new) else { return };
            self.all.remove(oldest);
        }
    }
}

/// What is drawn: the machine, and the conversation it has.
type Shows<'a> = (Seat, &'a Thread);

fn id(tab: &Shows) -> Id {
    Id::unique(("tab", tab.0, tab.1.id))
}

/// Shows them at the head of a page. Says how much of it they take.
pub fn show(ui: &mut Ui, view: &View, page: Rect, orders: &mut Vec<Order>) -> f32 {
    let known = |(seat, tab): &(Seat, ThreadId)| Some((*seat, view.machines.store(*seat)?.thread(*tab)?));
    let tabs: Vec<Shows> = view.machines.tabs.iter().filter_map(known).collect();
    if tabs.len() < 2 {
        return 0.0;
    }
    let (set, theme) = (view.set, view.set.theme);
    let place = page.with_max_y(page.top() + TALL);
    ui.painter().hline(place.shrink(1.0).x_range(), place.bottom() - 0.5, Theme::hairline(theme.border));
    let room = Rect::from_min_size(place.min + vec2(8.0, 6.0), vec2(place.width() - 16.0, CONTROL_HEAD));
    let count = tabs.len() as f32;
    let wide = ((room.width() - GAP * (count - 1.0)) / count).clamp(LEAST, WIDE);
    let inside = UiBuilder::new().max_rect(room).id_salt("open conversations");
    ui.scope_builder(inside, |ui| {
        let list = ui.scope_id();
        ui.ctx().accesskit_node_builder(list, |node| {
            node.set_role(Role::TabList);
            node.set_label(set.words.say(ALL));
        });
        ui.set_clip_rect(ui.clip_rect().intersect(room.expand2(vec2(2.0, 4.0))));
        ScrollArea::horizontal().scroll_bar_visibility(AlwaysHidden).show(ui, |ui| {
            let all = ui.allocate_space(vec2(count * (wide + GAP) - GAP, CONTROL_HEAD)).1;
            let place = |nth: usize| {
                Rect::from_min_size(all.min + vec2(nth as f32 * (wide + GAP), 0.0), vec2(wide, CONTROL_HEAD))
            };
            let front = tabs.iter().position(|tab| is_front(view, tab));
            // The one on screen is brought in view once, and the person scrolls from there.
            let seen = (view.seat, view.shown.thread(), tabs.len(), room.width() as i32);
            let before = ui.data_mut(|data| data.get_temp_mut_or_default::<Option<_>>(list).replace(seen));
            if let Some(front) = front.filter(|_| before != Some(seen)) {
                ui.scroll_to_rect(place(front), None);
            }
            for (nth, shows) in tabs.iter().enumerate() {
                tab(ui, view, shows, place(nth), orders);
            }
            walk(ui, &tabs, orders);
        });
    });
    TALL
}

fn is_front(view: &View, (seat, thread): &Shows) -> bool {
    *seat == view.seat && view.shown == Shown::Thread(thread.id)
}

/// The arrows go from one to the next, and from the last to the first.
fn walk(ui: &Ui, tabs: &[Shows], orders: &mut Vec<Order>) {
    let held = |tab: &Shows| ui.memory(|memory| memory.has_focus(id(tab)));
    let Some(at) = tabs.iter().position(held) else { return };
    let keeps = EventFilter { horizontal_arrows: true, ..EventFilter::default() };
    ui.memory_mut(|memory| memory.set_focus_lock_filter(id(&tabs[at]), keeps));
    let pressed = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
    let (last, count) = (tabs.len() - 1, tabs.len());
    let ways =
        [(Key::ArrowRight, (at + 1) % count), (Key::ArrowLeft, (at + last) % count), (Key::Home, 0), (Key::End, last)];
    for (key, to) in ways {
        if pressed(key) {
            ui.memory_mut(|memory| memory.request_focus(id(&tabs[to])));
        }
    }
    if pressed(Key::Delete) {
        orders.push(Order::Tab(Wish::Close(tabs[at].0, tabs[at].1.id)));
        ui.memory_mut(|memory| memory.request_focus(id(&tabs[if at == last { at - 1 } else { at + 1 }])));
    }
}

fn tab(ui: &Ui, view: &View, shows: &Shows, place: Rect, orders: &mut Vec<Order>) {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let ((seat, thread), id, front) = (*shows, id(shows), is_front(view, shows));
    let title = if thread.title.is_empty() { words.say(UNTITLED) } else { &thread.title };
    let unread = thread.unread && !front;
    let machine = view.machines.is_several().then(|| view.machines.name(seat));
    let name = machine.map_or_else(|| title.into(), |machine| format!("{title}, {machine}"));
    let name = if unread { words.fill(UNREAD, name) } else { name };
    let pressed = press(ui, id, place, &name, Look::Drawn, theme);
    ui.ctx().accesskit_node_builder(id, |node| {
        node.set_role(Role::Tab);
        node.set_selected(front);
    });
    let over = ui.rect_contains_pointer(place);
    let ground = match (front, over) {
        (true, _) => theme.background.blend(theme.active),
        (false, true) => theme.background.blend(theme.hover),
        (false, false) => theme.background,
    };
    // The ring of the keyboard is around it.
    ui.painter().rect_filled(place.shrink(if pressed.has_focus() { 1.0 } else { 0.0 }), RADIUS_MD, ground);
    let ink = if front || over || unread { theme.foreground } else { theme.muted };
    let mut left = place.left() + 10.0;
    if unread {
        ui.painter().circle_filled(pos2(left + 3.5, place.center().y), 3.5, theme.accent);
        left += 13.0;
    }
    let said = set.line(title, Theme::text(Face::Medium, TEXT_META, ink), f32::INFINITY);
    let closes = front || over || pressed.has_focus() || ui.memory(|memory| memory.has_focus(id.with("close")));
    let room = Rect::from_min_max(pos2(left, place.top()), pos2(place.right() - CROSS - 4.0, place.bottom()));
    cut::line(ui, said, room);
    if pressed.clicked() && !front {
        orders.push(Order::Show(Shown::Thread(thread.id)).on(seat));
    }
    crate::pan::keeps(&pressed);
    if pressed.clicked_by(PointerButton::Middle) {
        orders.push(Order::Tab(Wish::Close(seat, thread.id)));
    }
    pressed.on_hover_text(machine.map_or_else(|| title.into(), |machine| format!("{title}\n{machine}")));
    if closes {
        let center = pos2(place.right() - 15.0, place.center().y);
        let name = words.fill(CLOSE_NAMED, title);
        let cross = Rect::from_center_size(center, vec2(22.0, 22.0));
        let cross = press(ui, id.with("close"), cross, &name, Look::Bare, theme);
        let mark = set.icon(icon::CLOSE, 12.0, if cross.hovered() { theme.foreground } else { theme.muted });
        ui.painter().galley(center - mark.size() / 2.0, mark, theme.muted);
        if cross.on_hover_text(name).clicked() {
            orders.push(Order::Tab(Wish::Close(seat, thread.id)));
        }
    }
}

/// Which conversation is on screen, for those that have tabs. Nothing is known yet of one that was just made.
pub fn on_screen(store: &Store, shown: Shown) -> Result<Option<Tab>, ()> {
    let Some(thread) = shown.thread() else { return Ok(None) };
    let known = store.thread(thread).filter(|_| !store.core.is_empty()).ok_or(())?;
    Ok(can(known).then(|| Tab { core: store.core.clone(), thread }))
}

/// Whether it stays: the conversation is there, or its machine did not say yet that it is not.
pub fn stays(tab: &Tab, machines: Machines, all_heard: bool) -> bool {
    let Some(store) = machines.seat(&tab.core).and_then(|seat| machines.store(seat)) else { return !all_heard };
    // The projects are heard before the conversations, and that says nothing of a tab.
    !(store.heard[2] && store.connected) || store.thread(tab.thread).is_some_and(can)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Of two machines in turn, that may have given the same number.
    fn some<const N: usize>() -> [Tab; N] {
        let thread = ThreadId::new();
        std::array::from_fn(|nth| {
            let thread = if nth < 2 { thread } else { ThreadId::new() };
            Tab { core: ["here", "there"][nth % 2].into(), thread }
        })
    }

    #[test]
    fn one_opens_beside_that_on_screen() {
        let ([a, b, c, d], mut tabs) = (some(), Tabs::default());
        tabs.follow(Some(&a));
        assert!(tabs.all().is_empty());
        tabs.open(&a, &b);
        tabs.open(&a, &c);
        assert_eq!(tabs.all(), [a.clone(), c.clone(), b.clone()]);
        // One that has a tab lights up, another takes the place of the one it was opened from.
        tabs.follow(Some(&b));
        tabs.follow(Some(&d));
        assert_eq!(tabs.all(), [a.clone(), c.clone(), d.clone()]);
        // Out of a draft it goes beside the one that was left.
        tabs.follow(Some(&a));
        tabs.follow(None);
        tabs.follow(Some(&b));
        assert_eq!(tabs.all(), [a, b, c, d]);
    }

    #[test]
    fn the_neighbour_of_the_one_that_closes_shows() {
        let ([a, b, c], mut tabs) = (some(), Tabs::default());
        tabs.open(&a, &b);
        tabs.open(&b, &c);
        assert_eq!(tabs.close(&a, Some(&c)), None);
        assert_eq!(tabs.all(), [b.clone(), c.clone()]);
        assert_eq!(tabs.close(&c, Some(&c)), Some(b.clone()));
        assert!(tabs == Tabs::default());
        tabs.open(&a, &b);
        tabs.open(&b, &c);
        tabs.keep(|tab| *tab != a);
        assert_eq!(tabs.all(), [b.clone(), c]);
        tabs.keep(|tab| *tab != b);
        assert!(tabs.all().is_empty());
    }

    #[test]
    fn the_oldest_goes_when_there_are_too_many() {
        let (all, mut tabs) = (some::<30>(), Tabs::default());
        all[1..].iter().for_each(|tab| tabs.open(&all[0], tab));
        assert_eq!(tabs.all().len(), MOST);
        assert_eq!(tabs.all()[..2], [all[0].clone(), all[29].clone()]);
    }
}
