//! The list of conversations, in a card for each project.

use crate::{
    app::{Order, Shown, View},
    card::{self, Counts, Open, Pressed, tile},
    cut, foot,
    kept::Kept,
    menu, mochis,
    motion::glide,
    naming::Naming,
    order::{Card, Display, Listing, Row},
    phrases::Counted,
    row,
    sheet::{Look, Setter, press},
    store::Store,
    texts::{ADD_PROJECT, DISPLAY, DONE_ONES, PROJECTS, RECENT, SHOW_MORE, Text, WORKING_WORD},
    theme::{FRAME_GAP, Face, RADIUS_LG, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::{ProjectId, ThreadId, projects::Project};
use egui::{
    Id, Rect, Response, ScrollArea, Sense, Ui, UiBuilder, containers::scroll_area::ScrollBarVisibility, pos2, vec2,
};
use std::{collections::HashSet, hash::Hash};

const GROUP_WORKING: Text = Text("Working conversations", "Conversations en cours");
const GROUP_IDLE: Text = Text("Inactive projects", "Projets inactifs");
const SHOW_DONE: Text = Text("Done conversations", "Conversations terminées");
const ARCHIVED_GROUP: Text = Text("Archived", "Archivés");
const HEAD: f32 = 46.0;
const LINE: f32 = 38.0;
/// Of a small line: one that opens a part of a card, or names it, and a subagent.
const SMALL: f32 = 28.0;
/// A card of this many conversations or more shows its first ones, and those that are not quiet.
const LONG: usize = 7;
const FIRST: usize = 5;

#[derive(Default)]
pub struct Sidebar {
    pub kept: Kept,
    pub naming: Option<Naming>,
    /// The projects of which all is shown, and the parts of others that were opened, or closed for those at work.
    whole: HashSet<ProjectId>,
    parts: HashSet<(ProjectId, Counted)>,
    /// The conversations whose subagents are shown.
    crews: HashSet<ThreadId>,
    idle: bool,
    listing: Listing,
    /// What the listing was made from, and the minute it was.
    made: Option<(u64, Display, u64, bool)>,
}

/// A line of a card.
enum Line<'a> {
    Row(&'a Row),
    /// A subagent of the row above.
    Member(&'a Row),
    /// Those at work, when the head has no room to say how many.
    Works(usize),
    More(usize),
    /// The name of those that follow.
    Part(&'static str),
}

impl Line<'_> {
    fn height(&self, store: &Store) -> f32 {
        match self {
            Self::Row(row) => row::height(row, store),
            Self::Member(_) | Self::Works(_) | Self::Part(_) => SMALL,
            Self::More(_) => LINE,
        }
    }
}

impl Sidebar {
    pub fn new(kept: Kept) -> Self {
        Self { kept, ..Self::default() }
    }

    /// The conversations from the top of the list to its foot, without those that are not shown.
    pub fn rows(&self, view: &View) -> Vec<ThreadId> {
        let cards = self.listing.cards.iter().filter(|card| !self.is_folded(card));
        let lines = cards.flat_map(|card| self.lines(card, view));
        lines.filter_map(|line| if let Line::Row(row) = line { Some(row.thread) } else { None }).collect()
    }

    /// The projects of which what was put away is shown.
    pub fn put_away(&self) -> HashSet<ProjectId> {
        let away = self.parts.iter().filter(|(_, part)| matches!(part, Counted::Done | Counted::Archived));
        away.map(|(project, _)| *project).collect()
    }

    fn is_folded(&self, card: &Card) -> bool {
        card.project.is_some_and(|project| self.kept.folded.contains(&project))
    }

    fn open(&self, card: &Card) -> Open {
        let has = |part| card.project.is_some_and(|project| self.parts.contains(&(project, part)));
        Open {
            folded: self.is_folded(card),
            // They are shown until a person hides them, or the other way round when they are to be grouped.
            working: has(Counted::Working) == self.kept.display.group_working,
            done: has(Counted::Done),
            archived: has(Counted::Archived),
        }
    }

    fn lines<'a>(&'a self, card: &'a Card, view: &View) -> Vec<Line<'a>> {
        let open = self.open(card);
        let mut lines = Vec::new();
        if let Some(project) = card.project.and_then(|id| view.store.project(id)) {
            let counts = self.counts(project, card);
            let own = counts.working > 0 && counts.needs() > 0 && !card::has_room(view.set, project, &counts);
            lines.extend(own.then_some(Line::Works(counts.working)));
        }
        let shown = card.rows.iter().filter(|row| open.working || card.project.is_none() || !row.state.is_busy());
        let shown: Vec<_> = shown.collect();
        let all = shown.len() < LONG || card.project.is_none_or(|project| self.whole.contains(&project));
        let kept = |(place, row): &(usize, &Row)| {
            let quiet = matches!(row.state, crate::order::State::Rests);
            all || *place < FIRST || !quiet || view.shown == Shown::Thread(row.thread)
        };
        let count = shown.len();
        let rows: Vec<_> = shown.into_iter().enumerate().filter(kept).map(|(_, row)| row).collect();
        let more = count - rows.len();
        lines.extend(rows.into_iter().flat_map(|row| self.with_crew(row)));
        lines.extend((more > 0).then_some(Line::More(more)));
        let words = view.set.words;
        for (on, name, rows) in
            [(open.done, words.say(DONE_ONES), &card.done), (open.archived, words.say(ARCHIVED_GROUP), &card.archived)]
        {
            if on && !rows.is_empty() {
                lines.push(Line::Part(name));
                lines.extend(rows.iter().map(Line::Row));
            }
        }
        lines
    }

    /// A conversation, and its subagents once they were asked for, as long as it has the chip that folds them.
    fn with_crew<'a>(&'a self, row: &'a Row) -> impl Iterator<Item = Line<'a>> {
        let open = row.crew + row.asking > 0 && self.crews.contains(&row.thread);
        let crew = self.listing.crews.get(&row.thread).filter(|_| open);
        [Line::Row(row)].into_iter().chain(crew.into_iter().flatten().map(Line::Member))
    }

    fn counts(&self, project: &Project, card: &Card) -> Counts {
        Counts::of(project, card, self.kept.display.done)
    }

    /// Makes the listing again when it can have changed, or when a minute went by: ages and what was put off.
    fn refresh(&mut self, ui: &Ui, store: &Store, area: Rect) {
        let minute = ui.input(|input| (input.time / 60.0) as u64);
        let held = ui.rect_contains_pointer(area);
        let from = (store.version, self.kept.display, minute, held);
        let same = |made: (u64, Display, u64, bool)| {
            made == from || (made.0, made.1, made.2) == (from.0, from.1, from.2) && held
        };
        if !self.made.is_some_and(same) {
            let still = held && self.made.is_some_and(|made| made.1 == from.1);
            let mut listing = Listing::of(store, self.kept.display);
            if self.kept.display.own_order {
                listing.sort(&self.kept.order);
            }
            self.listing = if still { listing.held(&self.listing) } else { listing };
        }
        self.made = Some(from);
        ui.ctx().request_repaint_after_secs(60.0);
    }

    /// Puts a project a place higher or lower: from then on the order is the person's.
    pub fn shift(&mut self, project: ProjectId, up: bool) {
        let shown = self.listing.cards.iter().chain(&self.listing.idle).filter_map(|card| card.project);
        let mut order: Vec<_> = shown.collect();
        let Some(from) = order.iter().position(|id| *id == project) else {
            return;
        };
        let to = if up { from.saturating_sub(1) } else { (from + 1).min(order.len() - 1) };
        order.swap(from, to);
        (self.kept.order, self.kept.display.own_order, self.made) = (order, true, None);
    }

    /// Every conversation that is listed, whatever is folded.
    pub fn listed(&mut self, ui: &Ui, store: &Store) -> impl Iterator<Item = &Row> + use<'_> {
        if self.kept.hidden {
            self.refresh(ui, store, Rect::NOTHING);
        }
        self.listing.cards.iter().chain(&self.listing.idle).flat_map(|card| &card.rows)
    }

    pub fn show(&mut self, ui: &mut Ui, view: &View, area: Rect, orders: &mut Vec<Order>) {
        self.refresh(ui, view.store, area);
        let cards = std::mem::take(&mut self.listing.cards);
        let idle = std::mem::take(&mut self.listing.idle);
        foot::show(ui, view, area.with_min_y(area.bottom() - foot::TALL), cards.iter().chain(&idle), orders);
        let area = area.with_max_y(area.bottom() - foot::TALL);
        ui.scope_builder(UiBuilder::new().max_rect(area).id_salt("list"), |ui| {
            ui.set_clip_rect(area);
            let scroll =
                ScrollArea::vertical().auto_shrink(false).scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden);
            let seen = scroll.show(ui, |ui| {
                mochis::show(ui, view, orders);
                for card in &cards {
                    self.card(ui, view, card, orders);
                }
                if !idle.is_empty() {
                    self.rest(ui, view, &idle, orders);
                }
                if view.store.connected && cards.is_empty() && idle.is_empty() {
                    first(ui, view.set, orders);
                }
            });
            if seen.content_size.y - seen.state.clamped_offset().y > area.height() + FRAME_GAP {
                cut::foot(ui, area, view.set.theme.frame);
            }
        });
        (self.listing.cards, self.listing.idle) = (cards, idle);
    }

    /// The projects where nothing goes on, as one line that opens on them.
    fn rest(&mut self, ui: &mut Ui, view: &View, idle: &[Card], orders: &mut Vec<Order>) {
        let place = ui.allocate_response(vec2(ui.available_width(), HEAD + FRAME_GAP), Sense::hover()).rect;
        let place = place.with_max_y(place.top() + HEAD);
        ui.painter().rect_filled(place, RADIUS_LG, view.set.theme.card);
        if fold(
            ui,
            view.set,
            Id::unique("idle"),
            place.shrink2(vec2(4.0, 0.0)),
            self.idle,
            &view.set.words.idle(idle.len()),
        ) {
            self.idle = !self.idle;
        }
        if self.idle {
            for card in idle {
                self.card(ui, view, card, orders);
            }
        }
    }

    fn card(&mut self, ui: &mut Ui, view: &View, card: &Card, orders: &mut Vec<Order>) {
        let mut naming = self.naming.take();
        let lines = if self.is_folded(card) { Vec::new() } else { self.lines(card, view) };
        let mut places = Vec::with_capacity(lines.len());
        let mut whole = if card.project.is_some() { HEAD } else { 4.0 };
        for line in &lines {
            places.push(whole);
            whole += line.height(view.store);
        }
        whole += if lines.is_empty() { 0.0 } else { 4.0 };
        let tall = glide(ui.ctx(), Id::unique(("card", card.project)), whole);
        let place = ui.allocate_response(vec2(ui.available_width(), tall + FRAME_GAP), Sense::hover()).rect;
        let place = place.with_max_y(place.top() + tall);
        if !ui.is_rect_visible(place) {
            drop(lines);
            self.naming = naming;
            return;
        }
        // Of its own, so that what it draws does not move the card that follows.
        let ui = &mut ui.new_child(UiBuilder::new().max_rect(place).id_salt(("card", card.project)));
        ui.painter().rect_filled(place, RADIUS_LG, view.set.theme.card);
        ui.set_clip_rect(ui.clip_rect().intersect(place));
        let inside = place.shrink2(vec2(4.0, 0.0));
        let (mut unfolded, mut asked) = (Vec::new(), None);
        for (line, top) in lines.iter().zip(places) {
            let place = Rect::from_min_size(
                pos2(inside.left(), inside.top() + top),
                vec2(inside.width(), line.height(view.store)),
            );
            if ui.is_rect_visible(place) {
                let pressed = self.line(ui, view, (card, line), place, &mut naming, orders);
                match (pressed, line) {
                    (true, Line::Row(row)) => unfolded.push(row.thread),
                    (true, Line::Works(_)) => asked = Some(Pressed::Count(Counted::Working)),
                    (true, Line::More(_)) => asked = Some(Pressed::Name),
                    (true, Line::Member(_) | Line::Part(_)) | (false, _) => {}
                }
            }
        }
        drop(lines);
        self.naming = naming;
        unfolded.into_iter().for_each(|thread| toggle(&mut self.crews, thread));
        let Some(project) = card.project.and_then(|id| view.store.project(id)) else {
            return;
        };
        if asked == Some(Pressed::Name) {
            self.whole.insert(project.id);
            asked = None;
        }
        let head = (inside.with_max_y(inside.top() + HEAD), &self.counts(project, card), self.open(card));
        asked = card::head(ui, view, project, head, &mut self.naming, orders).or(asked);
        if let Some(asked) = asked {
            self.press(project.id, asked, orders);
        }
    }

    /// Folds the project, or opens the part of it that a count tells of.
    fn press(&mut self, project: ProjectId, pressed: Pressed, orders: &mut Vec<Order>) {
        let folded = self.kept.folded.contains(&project);
        let Pressed::Count(part) = pressed else {
            return toggle(&mut self.kept.folded, project);
        };
        if folded {
            self.kept.folded.remove(&project);
        }
        let shown =
            self.parts.contains(&(project, part)) != (part == Counted::Working && !self.kept.display.group_working);
        // In a card that was folded, the count opens its part, whatever it was.
        if !(folded && shown) {
            toggle(&mut self.parts, (project, part));
        }
        if part != Counted::Working && self.parts.contains(&(project, part)) {
            orders.push(Order::PutAway(project));
        }
    }

    /// Says whether what it opens is to be opened, or closed.
    fn line(
        &self,
        ui: &mut Ui,
        view: &View,
        (card, line): (&Card, &Line),
        place: Rect,
        naming: &mut Option<Naming>,
        orders: &mut Vec<Order>,
    ) -> bool {
        let words = view.set.words;
        match line {
            Line::Row(row) => {
                let mut place = place;
                let project = view.store.thread(row.thread).and_then(|thread| view.store.project(thread.project_id?));
                if let Some(project) = project.filter(|_| card.project.is_none()) {
                    let mark = place.with_max_x(place.left() + 27.0);
                    tile(ui, view.set, project, pos2(mark.left() + 15.0, mark.top() + 19.0));
                    ui.interact(mark, Id::unique(("of", row.thread)), Sense::hover()).on_hover_text(&project.name);
                    place = place.with_min_x(mark.right());
                }
                row::show(ui, view, (row, self.crews.contains(&row.thread)), place, naming, orders)
            }
            Line::Member(row) => {
                row::member(ui, view, row, place, orders);
                false
            }
            Line::Works(count) => works(ui, view.set, (card, *count), place, self.open(card).working),
            Line::More(count) => {
                fold(ui, view.set, Id::unique(("more", card.project)), place, true, &words.fill(SHOW_MORE, *count))
            }
            Line::Part(name) => {
                let name =
                    view.set.line(*name, Theme::text(Face::Text, TEXT_META, view.set.theme.suggestion), f32::INFINITY);
                ui.painter().galley(
                    pos2(place.left() + 10.0, place.center().y - name.size().y / 2.0),
                    name,
                    view.set.theme.suggestion,
                );
                false
            }
        }
    }

    /// The menu of what the list shows and how, under its button.
    pub fn options(&mut self, button: &Response, set: &Setter) {
        let (words, display) = (set.words, &mut self.kept.display);
        menu::under(button, |ui| {
            menu::head(ui, set, words.say(VIEW));
            for (recent, name) in [(false, words.say(PROJECTS)), (true, words.say(RECENT))] {
                if menu::choice(ui, set, display.recent == recent, name, None) {
                    display.recent = recent;
                }
            }
            menu::rule(ui, set);
            menu::head(ui, set, words.say(SORT));
            for (own, name) in [(false, LATEST), (true, OWN)] {
                if menu::choice(ui, set, display.own_order == own, words.say(name), None) {
                    display.own_order = own;
                }
            }
            menu::rule(ui, set);
            menu::head(ui, set, words.say(DISPLAY));
            for (on, name, about) in [
                (&mut display.group_working, words.say(GROUP_WORKING), WORKING),
                (&mut display.done, words.say(SHOW_DONE), DONE),
                (&mut display.group_idle, words.say(GROUP_IDLE), IDLE),
            ] {
                if menu::choice(ui, set, *on, name, Some(words.say(about))) {
                    *on = !*on;
                }
            }
        });
    }
}

const VIEW: Text = Text("View", "Vue");
const SORT: Text = Text("Sort projects by", "Trier les projets par");
const LATEST: Text = Text("Latest activity", "Dernière activité");
const OWN: Text = Text("Own order", "Ordre personnel");
const WORKING: Text = Text("Folds the conversations at work", "Replie les conversations au travail");
const DONE: Text = Text("Shows the conversations marked done", "Affiche les conversations marquées terminées");
const IDLE: Text = Text("Folds the projects at rest", "Replie les projets au repos");

/// How many are at work, on a line of its own that shows them or not.
fn works(ui: &Ui, set: &Setter, (card, count): (&Card, usize), place: Rect, open: bool) -> bool {
    let (theme, middle) = (set.theme, place.center().y);
    let said = format!("{} {count}", set.words.say(WORKING_WORD));
    let pressed = press(ui, Id::unique(("works", card.project)), place, &said, Look::Bare, theme);
    ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_expanded(open));
    let ink = if open { theme.foreground } else { theme.suggestion };
    card::ring(ui, theme, pos2(place.left() + 14.0, middle));
    let [name, count] = [set.words.say(WORKING_WORD).to_string(), count.to_string()]
        .map(|text| set.line(text, Theme::text(Face::Text, TEXT_META, ink), f32::INFINITY));
    ui.painter().galley(pos2(place.left() + 31.0, middle - name.size().y / 2.0), name, ink);
    ui.painter().galley(pos2(place.right() - 11.0 - count.size().x, middle - count.size().y / 2.0), count, ink);
    pressed.clicked()
}

/// A line that says how many there are, and shows them or not.
fn fold(ui: &Ui, set: &Setter, id: Id, place: Rect, open: bool, name: &str) -> bool {
    let theme = set.theme;
    let pressed = press(ui, id, place, name, Look::Bare, theme);
    let ink = if pressed.hovered() { theme.foreground } else { theme.suggestion };
    let chevron = set.icon(if open { icon::CHEVRON_DOWN } else { icon::CHEVRON_RIGHT }, 14.0, ink);
    let name = set.line(name, Theme::text(Face::Text, TEXT_META, ink), f32::INFINITY);
    let middle = place.center().y;
    ui.painter().galley(pos2(place.left() + 8.0, middle - chevron.size().y / 2.0), chevron, ink);
    ui.painter().galley(pos2(place.left() + 29.0, middle - name.size().y / 2.0), name, ink);
    pressed.clicked()
}

/// The way to a first project.
fn first(ui: &mut Ui, set: &Setter, orders: &mut Vec<Order>) {
    let theme = set.theme;
    let place = ui.allocate_response(vec2(ui.available_width(), HEAD), Sense::hover()).rect;
    let pressed = press(ui, Id::unique("first project"), place, set.words.say(ADD_PROJECT), Look::Drawn, theme);
    ui.painter().rect_filled(place, RADIUS_LG, if pressed.hovered() { theme.surface_2 } else { theme.card });
    let mark = set.icon(icon::FOLDER_PLUS, 16.0, theme.foreground);
    let name =
        set.line(set.words.say(ADD_PROJECT), Theme::text(Face::Text, TEXT_BODY, theme.foreground), f32::INFINITY);
    ui.painter().galley(pos2(place.left() + 12.0, place.center().y - mark.size().y / 2.0), mark, theme.foreground);
    ui.painter().galley(pos2(place.left() + 38.0, place.center().y - name.size().y / 2.0), name, theme.foreground);
    if pressed.clicked() {
        orders.push(Order::Browse(None));
    }
}

fn toggle<T: Eq + Hash + Copy>(set: &mut HashSet<T>, id: T) {
    if !set.remove(&id) {
        set.insert(id);
    }
}
