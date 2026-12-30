//! The category of the mochis, above the projects: those with a pin, then those that need the person, then those at
//! work, then those at rest, in the order the person gave them. What each has in hand is stacked in one line under it.

mod order;
pub(super) mod stack;

use super::{
    LINE, Line, Sidebar,
    anchor::Spot,
    fold::{Fold, more},
    landing::FOOT,
    toggle,
};
use crate::{
    app::{Order, Seat, View},
    menu,
    mochis::{MOCHIS, What, card, chats, face, sheet},
    motion::glide,
    order::Row,
    phone, portraits,
    sheet::{Look, Setter, press},
    texts::Text,
    theme::{Face, RADIUS_LG, RADIUS_MD, Theme, icon},
    titlebar::SEARCH,
};
use api::{MochiId, ThreadId, mochis::Get};
use egui::{
    Align, Align2, CursorIcon, EventFilter, Frame, Id, Key, Margin, Modifiers, PointerButton, Rangef, Rect, Sense,
    StrokeKind, TextEdit, Ui, UiBuilder, Vec2, pos2, text::LayoutJob, vec2,
};
pub(super) use order::key;
use order::{Entry, Held, Ranks, Zone, drawn, is_of, moved};
use std::collections::{HashMap, HashSet};

const HINT: Text = Text(
    "Your mochis: the ones that need you first, then the ones at work. Under each, a press unfolds the conversations it still handles.",
    "Vos mochis : ceux qui vous attendent, puis ceux au travail. Sous chacun, un clic déplie ses conversations en cours.",
);
const NONE_YET: Text = Text(
    "No mochis yet. A mochi keeps its name, memory and routines, and works on its own.",
    "Aucun mochi pour l'instant. Un mochi garde son nom, sa mémoire et ses routines, et travaille seul.",
);
const NO_MOCHIS: Text = Text("No mochis yet", "Aucun mochi pour l'instant");
const FIRST: Text = Text("Create a mochi", "Créer un mochi");
const RESTING: Text = Text("{} more at rest", "{} autres au repos");
/// A list narrower than this has what needs the person on a line of its own, under the name.
const NARROW: f32 = 372.0;
/// Between two cards, and around the line that ends the category.
const GAP: f32 = 6.0;
const AIR: f32 = 10.0;
/// What the bar of those at rest takes.
const BAR: f32 = 28.0;
/// What the line after those with a pin takes.
const BREAK: f32 = 9.0;

/// What the list keeps of the category while the window is open.
#[derive(Default)]
pub(super) struct Mochis {
    /// Those at rest are all shown.
    pub all: bool,
    held: Option<Held>,
    /// What is looked for among them on a phone, while its field stands in the head.
    sought: Option<Sought>,
    /// What each has in hand, wherever that is.
    desks: HashMap<(Seat, MochiId), Vec<Row>>,
    /// How what each has in hand is put in order, until nobody uses the list.
    pub ranks: HashMap<(Seat, MochiId), Ranks>,
    /// Among whom each was when the pointer came over the list.
    zones: HashMap<(Seat, MochiId), Zone>,
    /// Those that were in view then.
    seen: HashSet<(Seat, MochiId)>,
    /// Where each was drawn, with the lines around them.
    pub spots: Vec<Spot>,
}

#[derive(Default)]
struct Sought {
    text: String,
    begun: bool,
}

/// What came of a frame, done once it is drawn.
#[derive(Default)]
struct Asked {
    lifted: Option<String>,
    moved: Option<(String, Key)>,
    /// The one that is under the pointer, past its middle: above the one that is dragged or under it.
    over: Vec<(String, bool)>,
    crews: Vec<ThreadId>,
    /// Those whose conversations are to be unfolded, or folded again.
    turned: Vec<(String, (Seat, MochiId))>,
    all: bool,
    spots: Vec<Spot>,
}

impl Sidebar {
    pub fn seeks_mochi(&mut self, seeks: bool) {
        self.mochis.sought = seeks.then(Sought::default);
    }

    /// The field in the place of the name of the page, when one is looked for. Says whether it is there.
    pub fn sought_mochi(&mut self, ui: &mut Ui, set: &Setter, place: Rect) -> bool {
        let Some(sought) = &mut self.mochis.sought else { return false };
        let (theme, id, hint) = (set.theme, Id::unique("sought mochi"), set.words.say(SEARCH));
        let edge = if ui.memory(|memory| memory.has_focus(id)) { theme.muted } else { theme.border };
        ui.painter().rect(place, RADIUS_MD, theme.surface_2, Theme::hairline(edge), StrokeKind::Inside);
        let mark = set.icon(icon::SEARCH, 17.0, theme.muted);
        ui.painter().galley(place.left_center() + vec2(12.0, -mark.size().y / 2.0), mark, theme.muted);
        let inside = place.with_min_x(place.left() + 37.0);
        let edit = TextEdit::singleline(&mut sought.text)
            .id(id)
            .font(Theme::text(Face::Text, 16.0, theme.foreground).font_id)
            .text_color(theme.foreground)
            .hint_text(egui::RichText::new(hint).size(16.0).color(theme.muted))
            .frame(Frame::NONE)
            .margin(Margin::ZERO)
            .align(Align2::LEFT_CENTER);
        let field = ui.put(inside, edit.desired_width(inside.width()).min_size(inside.size()));
        if !std::mem::replace(&mut sought.begun, true) {
            field.request_focus();
        }
        if field.lost_focus() && ui.input(|input| input.key_pressed(Key::Escape)) {
            self.mochis.sought = None;
        }
        true
    }

    /// Draws the category of these machines, or the way to a first mochi.
    pub(super) fn mochis(&mut self, ui: &mut Ui, view: &View, seats: &[Seat], orders: &mut Vec<Order>) {
        let stores = seats.iter().filter_map(|seat| Some((*seat, view.machines.store(*seat)?)));
        let stores: Vec<_> = stores.filter(|(_, store)| store.facts.known::<Get>().is_some()).collect();
        if stores.is_empty() {
            return;
        }
        if phone::is_on(ui.ctx()) && stores.iter().any(|(_, store)| !store.mochis.is_empty()) {
            let sought = self.mochis.sought.as_ref().map_or("", |sought| &*sought.text);
            return chats::show(ui, view, seats, sought, orders);
        }
        ui.add_space(3.0);
        let mut own = std::mem::take(&mut self.mochis);
        let entries = own.entries(&stores, (&self.kept.mochi_order, &self.kept.mochis_open, &self.stays.mochis));
        let top = ui.cursor().top();
        let mut asked = Asked::default();
        if entries.is_empty() {
            none(ui, view, orders);
        } else {
            self.heading(ui, view, &entries, orders);
        }
        asked.spots.push(Spot::line(Id::unique("mochis"), Rangef::new(top, ui.cursor().top())));
        if !entries.is_empty() {
            self.crowd(ui, view, &entries, &own, (&mut asked, orders));
        }
        let shown: Vec<_> = drawn(&entries, own.all).0.iter().map(|entry| (entry.seat, entry.mochi.id)).collect();
        let order: Vec<_> = entries.iter().map(|entry| entry.key.clone()).collect();
        if let Some((key, to)) = asked.moved {
            let zone = entries.iter().find(|entry| entry.key == key).map(|entry| entry.zone);
            let group: Vec<_> = drawn(&entries, own.all).0;
            let group: Vec<_> = group.into_iter().filter(|one| Some(one.zone) == zone).map(|one| &*one.key).collect();
            if let Some(next) = moved(&order, &group, &key, to) {
                self.keep(next);
            }
        }
        drop(entries);
        own.spots = asked.spots;
        own.shows(shown.into_iter());
        if asked.all {
            own.all = !own.all;
            own.forgets_seen();
            if !own.all {
                self.folds_mochis(view);
            }
        }
        if let Some(key) = asked.lifted {
            own.held = Some(Held { key, order });
        }
        if let Some(held) = own.held.as_mut().filter(|_| ui.input(|input| input.pointer.is_decidedly_dragging())) {
            ui.set_cursor_icon(CursorIcon::Grabbing);
            asked.over.into_iter().for_each(|over| held.pass(over));
        }
        // Where the button is released, what is seen is what stays.
        if own.held.is_some() && !ui.input(|input| input.pointer.primary_down()) {
            let held = own.held.take().into_iter();
            held.for_each(|held| self.keep(held.order));
        }
        self.mochis = own;
        asked.crews.into_iter().for_each(|thread| toggle(&mut self.crews, thread));
        for (key, mochi) in asked.turned {
            toggle(&mut self.kept.mochis_open, key);
            self.mochis.sorts(mochi);
        }
    }

    /// The order of the person from now on. A mochi of a machine that is not there keeps its place among the others.
    fn keep(&mut self, mut order: Vec<String>) {
        let before = std::mem::take(&mut self.kept.mochi_order);
        order.extend(before.into_iter().filter(|kept| !order.iter().any(|key| is_of(key, kept))).collect::<Vec<_>>());
        self.kept.mochi_order = order;
    }

    /// The line that folds the category, with the ways to those that need the person.
    fn heading(&mut self, ui: &mut Ui, view: &View, entries: &[Entry], orders: &mut Vec<Order>) {
        let (set, open) = (view.set, !self.kept.mochis_shut);
        let place = ui.allocate_response(vec2(ui.available_width(), LINE), Sense::hover()).rect;
        let all: Vec<_> = entries.iter().map(|entry| (entry.seat, entry.mochi)).collect();
        let ways = face::ways(view, &all);
        let beside = place.width() >= NARROW;
        let wide = ways.iter().map(|way| way.wide() + 2.0).sum::<f32>();
        another(ui, view, place, orders);
        let line = place.with_max_x(place.right() - 40.0 - if beside { wide } else { 0.0 });
        let sign = Some((icon::BOT, set.theme.muted));
        let (id, name) = (Id::unique("mochis"), set.words.say(MOCHIS));
        let fold = Fold { id, name, said: name, sign, count: entries.len(), tip: Some(HINT) };
        if fold.show(ui, set, (line, 0.0), open).clicked() {
            self.kept.mochis_shut = open;
            // Open, it shows what every one has in hand, which the core tells only then.
            let seats = entries.iter().map(|entry| entry.seat).collect::<std::collections::BTreeSet<_>>();
            orders.extend(seats.into_iter().map(|seat| Order::Desks.on(seat)));
        }
        let mut at = pos2(line.right() + 2.0, place.center().y);
        // The last one was read by a click on it: its line stays, or what is under it would go up.
        self.stays.ways |= !beside && !ways.is_empty();
        if !beside && self.stays.ways {
            let under = ui.allocate_response(vec2(place.width(), face::Way::TALL + 3.0), Sense::hover()).rect;
            at = pos2(under.left() + 22.0, under.top() + face::Way::TALL / 2.0);
        }
        for way in ways {
            way.show(ui, view, at, orders);
            at.x += way.wide() + 2.0;
        }
    }

    /// The cards, down to the line that parts them from the projects.
    fn crowd(
        &self,
        ui: &mut Ui,
        view: &View,
        entries: &[Entry],
        own: &Mochis,
        (asked, orders): (&mut Asked, &mut Vec<Order>),
    ) {
        let (wide, theme, all) = (ui.available_width(), view.set.theme, own.all);
        let pointer = ui.input(|input| input.pointer.latest_pos()).filter(|_| own.held.is_some());
        let (shown, folded) = drawn(entries, all);
        let mut placed = Vec::new();
        let mut tall = 2.0;
        for (nth, entry) in shown.iter().enumerate() {
            let Some(view) = view.at(entry.seat) else { continue };
            if nth > 0 && entry.zone != Zone::Pinned && shown[nth - 1].zone == Zone::Pinned {
                tall += BREAK;
            }
            let read = self.stays.replies.get(&(entry.seat, entry.mochi.id)).copied().unwrap_or_default();
            let head = card::lay(&view, entry.mochi, wide - 8.0, read);
            let lines: Vec<_> = entry.desk.iter().filter(|_| entry.open).flat_map(|row| self.with_crew(row)).collect();
            let rows = lines.iter().map(|line| line.height(&view)).sum::<f32>();
            let rows = glide(ui.ctx(), head.id.with("rows"), rows);
            let own = 8.0 + head.tall + if entry.desk.is_empty() { 0.0 } else { 2.0 + stack::TALL + rows };
            placed.push((*entry, view, head, lines, tall..tall + own));
            tall += own + GAP;
        }
        let bar = tall;
        tall += if folded > 0 { BAR + AIR } else { AIR - GAP };
        let shut = self.kept.mochis_shut;
        let seen = glide(ui.ctx(), Id::unique("mochis open"), if shut { 0.0 } else { tall });
        let place = ui.allocate_response(vec2(wide, seen), Sense::hover()).rect;
        // It can be in a card that is out of sight.
        let mut goals = placed.iter().filter(|_| !shut);
        let goal = goals.find_map(|(entry, view, head, lines, at)| {
            self.goal_under(view, entry, lines, place.top() + at.start + 6.0 + head.tall)
        });
        if let Some(goal) = goal {
            let goal = Rect::from_x_y_ranges(place.x_range(), goal);
            ui.scroll_to_rect(goal.with_max_y(goal.bottom() + FOOT), None);
            self.stands_in(ui, Some(goal).filter(|goal| !ui.is_rect_visible(*goal)));
        }
        if seen > 0.0 && ui.is_rect_visible(place) {
            let ui = &mut ui.new_child(UiBuilder::new().max_rect(place).id_salt("mochi cards"));
            ui.set_clip_rect(ui.clip_rect().intersect(place));
            for (nth, (entry, view, head, lines, at)) in placed.iter().enumerate() {
                let card = Rect::from_x_y_ranges(place.x_range(), place.top() + at.start..=place.top() + at.end);
                if nth > 0 && entry.zone != Zone::Pinned && shown[nth - 1].zone == Zone::Pinned {
                    let line = place.x_range().shrink(8.0);
                    ui.painter().hline(line, card.top() - 8.5, Theme::hairline(theme.border));
                }
                let under = card.top() + 6.0 + head.tall;
                let mut top = under + if entry.desk.is_empty() { 0.0 } else { stack::TALL };
                let stack = Rangef::new(under, top);
                let places = lines.iter().map(|line| {
                    let place = Rangef::new(top, top + line.height(view));
                    top = place.max;
                    (line.id(), place)
                });
                let line = (!entry.desk.is_empty()).then(|| (stack::id((entry.seat, entry.mochi.id)), stack));
                let has = line.into_iter().chain(places).collect();
                asked.spots.push(Spot { id: head.id, range: card.y_range(), lines: has });
                if let Some(at) = pointer.filter(|at| card.expand2(vec2(0.0, GAP / 2.0)).contains(*at)) {
                    asked.over.push((entry.key.clone(), at.y > card.center().y));
                }
                if ui.is_rect_visible(card) {
                    let held = own.held.as_ref().is_some_and(|held| held.key == entry.key);
                    let mut own = Vec::new();
                    ui.set_opacity(if held { 0.55 } else { 1.0 });
                    self.one(ui, view, (entry, head, lines), card, (asked, &mut own));
                    let own =
                        own.into_iter().map(|order: Order| if view.is_front() { order } else { order.on(view.seat) });
                    orders.extend(own);
                }
            }
            ui.set_opacity(1.0);
            if folded > 0 {
                let bar = Rect::from_min_size(place.min + vec2(0.0, bar - 4.0), vec2(wide, LINE));
                let said = if all {
                    view.set.words.say(super::fold::SHOW_LESS).into()
                } else {
                    view.set.words.fill(RESTING, folded)
                };
                asked.spots.push(Spot::line(Id::unique("mochis at rest"), bar.y_range()));
                asked.all = more(ui, view.set, Id::unique("mochis at rest"), bar, (all, &said));
            }
        }
        if shut {
            ui.add_space(2.0);
        }
        let end = ui.allocate_response(vec2(wide, 1.0 + AIR), Sense::hover()).rect;
        ui.painter().hline(end.x_range(), end.top() + 0.5, Theme::hairline(theme.border));
    }

    /// Where what is to be brought in view is, when it is of what this one has in hand, which begins at `top`.
    fn goal_under(&self, view: &View, entry: &Entry, lines: &[Line], mut top: f32) -> Option<Rangef> {
        let goal = self.goal.filter(|_| !entry.desk.is_empty())?;
        if goal == stack::id((entry.seat, entry.mochi.id)) {
            return Some(Rangef::new(top, top + stack::TALL));
        }
        top += stack::TALL;
        lines.iter().find_map(|line| {
            let place = Rangef::new(top, top + line.height(view));
            top = place.max;
            matches!(line, Line::Row(row) if crate::row::id_of(row) == goal).then_some(place)
        })
    }

    /// One card, and under it what its mochi has in hand.
    fn one(
        &self,
        ui: &mut Ui,
        view: &View,
        (entry, head, lines): (&Entry, &card::Head, &[Line]),
        card: Rect,
        (asked, orders): (&mut Asked, &mut Vec<Order>),
    ) {
        let theme = view.set.theme;
        ui.painter().rect_filled(card, RADIUS_LG, theme.card);
        let inside = card.shrink(4.0);
        let place = inside.with_max_y(inside.top() + head.tall);
        // It lies behind what is pressed, as what moves a project does.
        let lift = head.id.with("lift");
        if (ui.rect_contains_pointer(place) || ui.ctx().is_being_dragged(lift))
            && !ui.input(egui::InputState::any_touches)
            && ui.interact(place, lift, Sense::DRAG).drag_started_by(PointerButton::Primary)
        {
            asked.lifted = Some(entry.key.clone());
        }
        let pressed = head.show(ui, view, entry.mochi, place, orders);
        if pressed.has_focus() {
            let filter = EventFilter { vertical_arrows: true, ..EventFilter::default() };
            ui.memory_mut(|memory| memory.set_focus_lock_filter(pressed.id, filter));
            let keys = [Key::ArrowUp, Key::ArrowDown, Key::Home, Key::End];
            let to = keys.into_iter().find(|key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, *key)));
            asked.moved = asked.moved.take().or(to.map(|to| (entry.key.clone(), to)));
        }
        if entry.desk.is_empty() {
            return;
        }
        let (id, name) = (stack::id((entry.seat, entry.mochi.id)), &*entry.mochi.name);
        let place = Rect::from_min_size(place.left_bottom() + vec2(0.0, 2.0), vec2(inside.width(), stack::TALL));
        if ui.is_rect_visible(place) && stack::show(ui, view, (id, name), (entry.desk, entry.open), place).clicked() {
            asked.turned.push((entry.key.clone(), (entry.seat, entry.mochi.id)));
        }
        // They come out from under it.
        let clip = ui.clip_rect();
        ui.set_clip_rect(clip.intersect(card));
        let mut top = place.bottom();
        for line in lines {
            let tall = line.height(view);
            let place = Rect::from_min_size(pos2(inside.left(), top), vec2(inside.width(), tall));
            top += tall;
            let nothing = &crate::order::Card::default();
            if ui.is_rect_visible(place)
                && self.line(ui, view, (nothing, line), place, &mut None, orders)
                && let Line::Row(row) = line
            {
                asked.crews.push(row.thread);
            }
        }
        ui.set_clip_rect(clip);
    }
}

/// The line of the category while there is no mochi: a press begins the first one.
fn none(ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
    let (set, theme) = (view.set, view.set.theme);
    if phone::is_on(ui.ctx()) {
        return first(ui, view, orders);
    }
    let place = ui.allocate_response(vec2(ui.available_width(), LINE + 6.0), Sense::hover()).rect;
    let place = place.with_max_y(place.top() + LINE);
    another(ui, view, place, orders);
    let line = place.with_max_x(place.right() - 40.0);
    let name = set.words.say(MOCHIS);
    let pressed = press(ui, Id::unique("mochis"), line, name, Look::Bare, theme);
    let ink = crate::sheet::ink(ui, &pressed, theme);
    let sign = set.icon(icon::BOT, 14.0, theme.muted);
    ui.painter().galley(pos2(line.left() + 10.0, line.center().y - sign.size().y / 2.0), sign, theme.muted);
    let name = crate::sheet::meta(set, name, ink);
    ui.painter().galley(pos2(line.left() + 31.0, line.center().y - name.size().y / 2.0), name, ink);
    if pressed.on_hover_text(set.words.say(NONE_YET)).clicked() {
        orders.push(Order::Mochi(Some(What::New)));
    }
    ui.painter().hline(place.x_range(), place.bottom() - 0.5, Theme::hairline(theme.border));
}

/// The same as a page of a phone: what a mochi is, and the way to the first.
fn first(ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let tall = set.ctx.content_rect().height() - phone::HEAD - phone::foot_tall() - 24.0;
    let place = ui.allocate_response(vec2(ui.available_width(), tall), Sense::hover()).rect;
    let across = place.center().x;
    let mut top = place.top() + (place.height() * 0.5 - 150.0).max(24.0);
    portraits::house(ui, pos2(across, top + 32.0), 32.0);
    top += 82.0;
    let wide = (place.width() - 48.0).min(320.0);
    let title = set.line(words.say(NO_MOCHIS), Theme::text(Face::Title, 20.0, theme.foreground), wide);
    ui.painter().galley(pos2(across - title.size().x / 2.0, top), title.clone(), theme.foreground);
    top += title.size().y + 16.0;
    let mut about =
        LayoutJob::single_section(words.say(sheet::WELCOME).into(), Theme::text(Face::Text, 14.0, theme.muted));
    about.wrap.max_width = wide;
    about.halign = Align::Center;
    let about = set.job(about);
    ui.painter().galley(pos2(across, top), about.clone(), theme.muted);
    top += about.size().y + 12.0;
    if view.store.guest {
        let mut below = ui.new_child(UiBuilder::new().max_rect(place.with_min_y(top)));
        return chats::tell(&mut below, view, chats::ON_COMPUTER, (14.0, Align::Center));
    }
    let name = words.say(FIRST);
    let size = vec2(crate::form::button_wide(set, name), 44.0);
    let button = Rect::from_min_size(pos2(across - size.x / 2.0, top), size);
    if crate::form::button(ui, set, button, ("", name), Look::Primary) {
        orders.push(Order::Mochi(Some(What::New)));
    }
}

/// Where a new one is made, and what holds for them all.
fn another(ui: &Ui, view: &View, line: Rect, orders: &mut Vec<Order>) {
    let (set, theme) = (view.set, view.set.theme);
    let name = set.words.say(sheet::NEW);
    let (id, center) = (Id::unique("new mochi"), pos2(line.right() - 20.0, line.center().y));
    let place = Rect::from_center_size(center, Vec2::splat(32.0));
    let pressed = press(ui, id, place, name, Look::Bare, theme);
    let is_open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&pressed));
    let ink = if is_open || pressed.hovered() { theme.foreground } else { theme.subtle };
    let sign = set.icon(icon::PLUS, 15.0, ink);
    ui.painter().galley(center - sign.size() / 2.0, sign, ink);
    menu::under(&pressed, |ui| making(ui, view, orders));
    if !is_open {
        pressed.on_hover_text(name);
    }
}

/// What the menu of a new one offers.
pub fn making(ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
    let set = view.set;
    if menu::item(ui, set, icon::PLUS, set.words.say(sheet::NEW)) {
        orders.push(Order::Mochi(Some(What::New)));
    }
    menu::rule(ui, set);
    let about = Text("For every mochi on this machine", "Pour tous les mochis de cette machine");
    if menu::told(ui, set, icon::GEAR, set.words.say(sheet::ENGINE), set.words.say(about)) {
        orders.push(Order::Mochi(Some(What::Engine)));
    }
}
