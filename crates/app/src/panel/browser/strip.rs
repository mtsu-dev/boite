//! The tabs of the browser, as those of any other: chosen, closed, one more; and whose sign-ins the page has.

use super::{Browser, Deed, address};
use crate::{
    app::{Order, View},
    menu,
    pages::browser::{FIRST, profiles},
    panel::cover::COVERS,
    sheet::{Look, press, taken},
    texts::{CLOSE_NAMED, DEFAULT, PAUSE, PRIVATE, RESUME, Text, UNTITLED_PAGE},
    theme::{Face, RADIUS_MD, TEXT_META, Theme, icon},
};
use api::browser::Tab;
use egui::{
    CornerRadius, EventFilter, Id, Key, Modifiers, Rect, Role, ScrollArea, Ui, UiBuilder, Vec2, WidgetInfo, pos2,
    scroll_area::ScrollBarVisibility::AlwaysHidden, vec2,
};

const NEW_TAB: Text = Text("New tab", "Nouvel onglet");
const TAB_LIMIT: Text = Text(
    "A conversation has at most {} browser tabs. Close one to open another.",
    "Une conversation a au plus {} onglets de navigateur. Fermez-en un pour en ouvrir un autre.",
);
const PASSKEY_WAITS: Text = Text("The page waits for a passkey", "La page attend une passkey");
const COOKIES: Text = Text("Cookies: {}", "Cookies\u{a0}: {}");
const CHANGE_COOKIES: Text = Text("Change cookies and reload", "Changer de cookies et recharger");

pub const STRIP: f32 = 36.0;
/// The sign-ins that are gone with the last tab that has them.
const APART: &str = "private";
/// How many tabs the core opens for a conversation.
const MOST: usize = 8;
const NARROW: f32 = 96.0;
const WIDE: f32 = 200.0;

/// What a tab is called.
fn name<'a>(view: &View<'a>, tab: &'a Tab) -> &'a str {
    let title = if tab.title.trim().is_empty() { address::host(&tab.url) } else { tab.title.trim() };
    if title.is_empty() { view.set.words.say(UNTITLED_PAGE) } else { title }
}

fn id(tab: &str) -> Id {
    Id::unique(("page", tab))
}

/// What a person did to a tab.
#[derive(PartialEq, Eq)]
enum Pressed {
    Not,
    Chosen,
    Closed,
}

impl Browser {
    pub(super) fn strip(&mut self, ui: &mut Ui, view: &View, place: Rect, orders: &mut Vec<Order>) {
        let (drafts, tabs) = (self.drafts(), self.live().to_vec());
        let watched = self.watched().filter(|_| !drafts).cloned();
        let mut right = place.right() - 8.0;
        if let Some(tab) = &watched {
            right = self.cookies(ui, view, pos2(right, place.center().y), tab, orders);
        }
        if watched.is_some() && self.seen == Some(true) {
            right = self.rest(ui, view, pos2(right, place.center().y), orders);
        }
        let room = Rect::from_min_max(place.min + vec2(6.0, 6.0), pos2(right - 36.0, place.bottom()));
        let count = tabs.len() + usize::from(drafts);
        let closes = if tabs.is_empty() { 14.0 } else { 0.0 };
        // They share what their names take, so that a short one alone has no more than it needs.
        let label = |said: &str| {
            let format = Theme::text(Face::Text, TEXT_META, view.set.theme.muted);
            view.set.line(said, format, WIDE).size().x + 57.0 - closes
        };
        let named = tabs.iter().map(|tab| label(name(view, tab))).sum::<f32>();
        let named = named + if drafts { label(view.set.words.say(NEW_TAB)) } else { 0.0 };
        let wide = (named.min(room.width()) / count as f32).clamp(NARROW, WIDE) + 2.0;
        let on = watched.as_ref().map_or("", |tab| &tab.tab_id);
        let moves = self.strip.as_deref() != Some(on);
        ui.scope_builder(UiBuilder::new().max_rect(room).id_salt("pages"), |ui| {
            // The wheel of a mouse goes down, and there is only one way to go.
            ui.style_mut().always_scroll_the_only_direction = true;
            ScrollArea::horizontal().scroll_bar_visibility(AlwaysHidden).show(ui, |ui| {
                let from = ui.allocate_space(vec2(wide * count as f32, room.height())).1.min;
                let size = vec2(wide - 2.0, room.height());
                for nth in 0..count {
                    let ground = Rect::from_min_size(from + vec2(nth as f32 * wide, 0.0), size);
                    let tab = tabs.get(nth);
                    let is_on = tab.map_or("", |tab| &tab.tab_id) == on;
                    if is_on && moves {
                        ui.scroll_to_rect(ground, None);
                    }
                    match (one(ui, view, ground, (tab, tabs.is_empty()), is_on), tab) {
                        (Pressed::Chosen, Some(tab)) => self.does(Deed::Look(tab.tab_id.clone()), orders),
                        (Pressed::Closed, Some(tab)) => self.does(Deed::Close(tab.tab_id.clone()), orders),
                        (Pressed::Closed, None) => (self.draft.on, self.failed) = (false, None),
                        _ => {}
                    }
                }
            });
        });
        self.strip = Some(on.into());
        self.walk(ui, &tabs, orders);
        let plus = pos2(room.left() + (wide * count as f32).min(room.width()) + 18.0, place.center().y);
        if menu::small(ui, view.set, Id::unique("new page"), plus, icon::PLUS, view.set.words.say(NEW_TAB)).clicked() {
            if tabs.len() >= MOST {
                self.failed = Some((view.set.words.fill(TAB_LIMIT, MOST.to_string()), false));
            } else {
                (self.draft.on, self.draft.new, self.failed) = (true, true, None);
                self.draft.address.clear();
            }
        }
    }

    /// Stops the pictures where they are, or altogether when they come from elsewhere. Says where that begins.
    fn rest(&mut self, ui: &Ui, view: &View, right: egui::Pos2, orders: &mut Vec<Order>) -> f32 {
        let (set, words) = (view.set, view.set.words);
        let mut pauses = right - vec2(18.0, 0.0);
        if view.store.afar {
            if menu::small(ui, set, Id::unique("cover pages"), pauses, icon::EYE_OFF, words.say(COVERS)).clicked() {
                self.does(Deed::Watch(false), orders);
            }
            pauses.x -= 32.0;
        }
        let (mark, name) = if self.paused { (icon::PLAY, RESUME) } else { (icon::PAUSE, PAUSE) };
        let pressed = menu::small(ui, set, Id::unique("pause pages"), pauses, mark, words.say(name));
        if taken(ui, &pressed, mark) {
            self.does(Deed::Pause(!self.paused), orders);
        }
        pauses.x - 16.0
    }

    /// The arrows go from one tab to the next and show it, from the last to the first.
    fn walk(&mut self, ui: &Ui, tabs: &[Tab], orders: &mut Vec<Order>) {
        let held = |tab: &Tab| ui.memory(|memory| memory.has_focus(id(&tab.tab_id)));
        let Some(at) = tabs.iter().position(held) else { return };
        let keeps = EventFilter { horizontal_arrows: true, ..EventFilter::default() };
        ui.memory_mut(|memory| memory.set_focus_lock_filter(id(&tabs[at].tab_id), keeps));
        let last = tabs.len() - 1;
        let ways = [
            (Key::ArrowRight, if at == last { 0 } else { at + 1 }),
            (Key::ArrowLeft, at.checked_sub(1).unwrap_or(last)),
            (Key::Home, 0),
            (Key::End, last),
        ];
        let pressed = |(key, _): &(Key, usize)| ui.input_mut(|input| input.consume_key(Modifiers::NONE, *key));
        if let Some((_, to)) = ways.into_iter().find(pressed) {
            ui.memory_mut(|memory| memory.request_focus(id(&tabs[to].tab_id)));
            self.does(Deed::Look(tabs[to].tab_id.clone()), orders);
        }
    }

    /// Whose cookies the page has, by name when they are not the usual ones. Says where it begins.
    fn cookies(&mut self, ui: &Ui, view: &View, right: egui::Pos2, tab: &Tab, orders: &mut Vec<Order>) -> f32 {
        let (set, words, theme) = (view.set, view.set.words, view.set.theme);
        let named = |id: &str| match id {
            FIRST => words.say(DEFAULT).to_string(),
            APART => words.say(PRIVATE).to_string(),
            _ => tab.profile_name.clone().unwrap_or_else(|| id.into()),
        };
        let name = named(&tab.profile);
        let said = set.line(&*name, Theme::text(Face::Text, TEXT_META, theme.muted), 120.0);
        let wide = if tab.profile == FIRST { 30.0 } else { said.size().x + 38.0 };
        let place = Rect::from_min_max(right - vec2(wide, 15.0), right + vec2(0.0, 15.0));
        let about = words.fill(COOKIES, &name);
        let pressed = press(ui, Id::unique("cookies"), place, &about, Look::Bare, theme).on_hover_text(&about);
        let mark = set.icon(icon::COOKIE, 15.0, theme.muted);
        ui.painter().galley(pos2(place.left() + 7.5, right.y - mark.size().y / 2.0), mark, theme.muted);
        if tab.profile != FIRST {
            ui.painter().galley(pos2(place.left() + 28.0, right.y - said.size().y / 2.0), said, theme.muted);
        }
        menu::under(&pressed, |ui| {
            menu::head(ui, set, words.say(CHANGE_COOKIES));
            let own = profiles(view.store).into_iter().map(|profile| (profile.id.0, profile.name.0));
            let all = [(FIRST.into(), named(FIRST))].into_iter().chain(own).chain([(APART.into(), named(APART))]);
            for (id, name) in all {
                if menu::choice(ui, set, id == tab.profile, &name, None) {
                    ui.close();
                    if id != tab.profile {
                        self.does(Deed::Switch(tab.tab_id.clone(), id), orders);
                    }
                }
            }
        });
        place.left()
    }
}

/// One tab, or the new one that has no page yet, which is not closed when it is `alone`.
fn one(ui: &Ui, view: &View, ground: Rect, (tab, alone): (Option<&Tab>, bool), on: bool) -> Pressed {
    let (set, words, theme) = (view.set, view.set.words, view.set.theme);
    let name = tab.map_or_else(|| words.say(NEW_TAB), |tab| name(view, tab));
    let id = id(tab.map_or("", |tab| &tab.tab_id));
    let mut pressed = press(ui, id, ground, name, Look::Bare, theme);
    pressed.widget_info(|| WidgetInfo::selected(Role::Tab, true, on, name));
    if on {
        // It joins what is under it.
        let round = CornerRadius { nw: RADIUS_MD, ne: RADIUS_MD, ..CornerRadius::ZERO };
        ui.painter().rect_filled(ground, round, theme.card);
    }
    let waits = tab.is_some_and(|tab| tab.passkey.is_some());
    let (mark, paint) = if waits { (icon::KEY, theme.live) } else { (icon::GLOBE, theme.muted) };
    if let Some(tab) = tab {
        let waits = if waits { format!("\n{}", words.say(PASSKEY_WAITS)) } else { String::new() };
        pressed = pressed.on_hover_text(format!("{name}\n{}{waits}", tab.url));
    }
    let mark = set.icon(mark, 13.0, paint);
    ui.painter().galley(ground.left_center() + vec2(10.0, -mark.size().y / 2.0), mark, paint);
    let ink = if on { theme.foreground } else { theme.muted };
    let label = set.line(
        name,
        Theme::text(Face::Text, TEXT_META, ink),
        ground.width() - if tab.is_none() && alone { 38.0 } else { 55.0 },
    );
    ui.painter().galley(ground.left_center() + vec2(29.0, -label.size().y / 2.0), label, ink);
    if tab.is_none() && alone {
        return Pressed::Not;
    }
    let place = Rect::from_center_size(ground.right_center() - vec2(14.0, 0.0), Vec2::splat(20.0));
    let closing = words.fill(CLOSE_NAMED, name);
    let close = press(ui, id.with("close"), place, &closing, Look::Bare, theme);
    if on || close.has_focus() || ui.rect_contains_pointer(ground) {
        let mark = set.icon(icon::CLOSE, 12.0, theme.muted);
        ui.painter().galley(place.center() - mark.size() / 2.0, mark, theme.muted);
    }
    match (close.on_hover_text(&closing).clicked(), pressed.clicked()) {
        (true, _) => Pressed::Closed,
        (_, true) => Pressed::Chosen,
        _ => Pressed::Not,
    }
}
