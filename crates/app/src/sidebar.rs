//! The list of conversations, in a card for each project.

pub mod categories;
mod display;
mod drag;
mod landing;
mod line;
mod parts;
pub mod pieces;
mod side;

use crate::{
    app::{Order, Shown, View},
    card::{self, Counts, Open, Pressed, tile},
    cut, drafts, foot, incidents,
    kept::Kept,
    menu::{Later, Leaving},
    mochis,
    motion::glide,
    naming::Naming,
    order::{Card, Display, Listing, Part, Row},
    phrases::Counted,
    pinned, row,
    store::Store,
    texts::{ARCHIVED_ONES, DONE_ONES, SHOW_MORE},
    theme::{FRAME_GAP, RADIUS_LG},
};
use api::{ProjectId, ThreadId, projects::Project};
use drag::{Held, What};
use egui::{Id, Rect, ScrollArea, Sense, Ui, UiBuilder, containers::scroll_area::ScrollBarVisibility, pos2, vec2};
use line::Line;
use pieces::{first, fold, title, works};
use std::{collections::HashSet, hash::Hash};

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
    /// Asks when a conversation comes back.
    pub later: Option<Later>,
    /// Asks what becomes of what runs in a conversation that goes to another project.
    pub leaving: Option<Leaving>,
    /// The projects of which all is shown, and the parts of others that were opened, or closed for those at work.
    whole: HashSet<ProjectId>,
    parts: HashSet<(ProjectId, Counted)>,
    /// The conversations whose subagents are shown.
    crews: HashSet<ThreadId>,
    /// The parts at its end that are open, and whether the core was asked for what was archived everywhere.
    open: HashSet<Part>,
    asked: bool,
    /// What the keyboard went to, which is brought in view.
    goal: Option<Id>,
    /// What a person drags to another place of the list.
    held: Option<Held>,
    listing: Listing,
    /// What the listing was made from, and the minute it was.
    made: Option<(u64, Display, u64, bool)>,
}

impl Sidebar {
    pub fn new(kept: Kept) -> Self {
        Self { kept, ..Self::default() }
    }

    /// The conversations from the top of the list to its foot, without those that are not shown.
    pub fn rows(&self, view: &View) -> Vec<ThreadId> {
        let cards = self.listing.cards.iter().filter(|card| !self.is_folded(card) && !self.is_shut(card));
        let parts = self.listing.parts.iter().filter(|card| card.part.is_some_and(|part| self.open.contains(&part)));
        let cards = cards.chain(parts);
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
            sorted: self.display().categories,
            // They are shown until a person hides them, or the other way round when they are to be grouped.
            working: has(Counted::Working) == self.kept.display.group_working,
            done: has(Counted::Done),
            archived: has(Counted::Archived),
        }
    }

    fn lines<'a>(&'a self, card: &'a Card, view: &View<'a>) -> Vec<Line<'a>> {
        let open = self.open(card);
        let mut lines = Vec::new();
        lines.extend(card.project.into_iter().flat_map(|project| drafts::of(view, project)).map(Line::Unsent));
        if let Some(project) = card.project.and_then(|id| view.store.project(id)) {
            let counts = self.counts(project, card);
            let own = counts.working > 0
                && counts.needs() > 0
                && !card::has_room(view.set, project, &counts, self.kept.side() - FRAME_GAP);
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
        // They are all shown when they are listed by day.
        let mut days = card.days.iter().peekable();
        for (place, row) in rows.into_iter().enumerate() {
            lines.extend(days.next_if(|(at, _)| *at == place).map(|(_, day)| Line::Day(*day)));
            lines.extend(self.with_crew(row));
        }
        lines.extend((more > 0).then_some(Line::More(more)));
        let words = view.set.words;
        for (on, name, rows) in
            [(open.done, words.say(DONE_ONES), &card.done), (open.archived, words.say(ARCHIVED_ONES), &card.archived)]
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
        let from = (store.version, self.display(), minute, held);
        let same = |made: (u64, Display, u64, bool)| {
            made == from || (made.0, made.1, made.2) == (from.0, from.1, from.2) && held
        };
        if !self.made.is_some_and(same) {
            let still = held && self.made.is_some_and(|made| made.1 == from.1);
            let mut listing = Listing::of(store, from.1);
            if from.1.own_order {
                listing.sort(&self.kept.order, store);
            }
            self.listing = if still { listing.held(&self.listing) } else { listing };
            if from.1.recent {
                self.listing.cards.iter_mut().for_each(|card| parts::days(card, store));
            }
        }
        self.made = Some(from);
        ui.ctx().request_repaint_after_secs(60.0);
    }

    /// Puts a project a place higher or lower: from then on the order is the person's.
    pub fn shift(&mut self, project: ProjectId, up: bool) {
        let shown = || self.listing.cards.iter().chain(&self.listing.idle);
        let mut order: Vec<_> = shown().filter_map(|card| card.project).collect();
        let Some(from) = order.iter().position(|id| *id == project) else {
            return;
        };
        let to = if up { from.saturating_sub(1) } else { (from + 1).min(order.len() - 1) };
        // Beside one of another category it would stay where it is.
        let category =
            |project| shown().find(|card| card.project == Some(project)).and_then(|card| card.category.as_ref());
        if category(order[from]) != category(order[to]) {
            return;
        }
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
        self.drags(ui);
        let cards = std::mem::take(&mut self.listing.cards);
        let idle = std::mem::take(&mut self.listing.idle);
        let parts = std::mem::take(&mut self.listing.parts);
        let known = cards.iter().chain(&idle).chain(parts.iter().filter(|card| card.part == Some(Part::Working)));
        foot::show(ui, view, area.with_min_y(area.bottom() - foot::TALL), known, orders);
        let mut area = area.with_max_y(area.bottom() - foot::TALL);
        if view.store.pinned {
            area = pinned::show(ui, view, area, orders);
        }
        ui.scope_builder(UiBuilder::new().max_rect(area).id_salt("list"), |ui| {
            ui.set_clip_rect(area);
            // What the keyboard goes to is in view in the next frame, or it would lose it.
            let scroll = ScrollArea::vertical()
                .auto_shrink(false)
                .scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden)
                .animated(false);
            let seen = scroll.show(ui, |ui| {
                self.scrolls(ui, area);
                drafts::loose(ui, view, orders);
                mochis::show(ui, view, &mut self.kept.mochis_shut, orders);
                incidents::entry(ui, view, orders);
                if self.display().categories {
                    self.groups(ui, view, &cards, orders);
                } else {
                    cards.iter().for_each(|card| self.card(ui, view, card, orders));
                }
                self.parts(ui, view, (&idle, &parts), orders);
                if view.store.connected && cards.is_empty() && idle.is_empty() {
                    first(ui, view.set, orders);
                }
            });
            if seen.content_size.y - seen.state.clamped_offset().y > area.height() + FRAME_GAP {
                cut::foot(ui, area, view.set.theme.frame);
            }
        });
        (self.listing.cards, self.listing.idle, self.listing.parts, self.goal) = (cards, idle, parts, None);
        self.drop_it(ui, view, orders);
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
        let tall = glide(ui.ctx(), Id::unique(("card", card.project, card.part)), whole);
        let place = ui.allocate_response(vec2(ui.available_width(), tall + FRAME_GAP), Sense::hover()).rect;
        let place = place.with_max_y(place.top() + tall);
        self.reveal(ui, view.store, (card, place), lines.iter().zip(&places));
        if !ui.is_rect_visible(place) {
            drop(lines);
            self.naming = naming;
            return;
        }
        // Of its own, so that what it draws does not move the card that follows.
        let ui = &mut ui.new_child(UiBuilder::new().max_rect(place).id_salt(("card", card.project, card.part)));
        ui.painter().rect_filled(place, RADIUS_LG, view.set.theme.card);
        ui.set_clip_rect(ui.clip_rect().intersect(place));
        let inside = place.shrink2(vec2(4.0, 0.0));
        let (mut unfolded, mut asked, mut lifted) = (Vec::new(), None, None);
        for (line, top) in lines.iter().zip(places) {
            let place = Rect::from_min_size(
                pos2(inside.left(), inside.top() + top),
                vec2(inside.width(), line.height(view.store)),
            );
            if ui.is_rect_visible(place) {
                if let Line::Row(row) = line
                    && self.lifts(ui, view, What::Thread(row.thread), place)
                {
                    lifted = Some(What::Thread(row.thread));
                }
                let pressed = self.line(ui, view, (card, line), place, &mut naming, orders);
                match (pressed, line) {
                    (true, Line::Row(row)) => unfolded.push(row.thread),
                    (true, Line::Works(_)) => asked = Some(Pressed::Count(Counted::Working)),
                    (true, Line::More(_)) => asked = Some(Pressed::Name),
                    (true, Line::Member(_) | Line::Part(_) | Line::Day(_) | Line::Unsent(_)) | (false, _) => {}
                }
            }
        }
        drop(lines);
        self.naming = naming;
        lifted.into_iter().for_each(|what| self.lift(what));
        unfolded.into_iter().for_each(|thread| toggle(&mut self.crews, thread));
        let Some(project) = card.project.and_then(|id| view.store.project(id)) else {
            return;
        };
        if asked == Some(Pressed::Name) {
            self.whole.insert(project.id);
            asked = None;
        }
        let head = (inside.with_max_y(inside.top() + HEAD), &self.counts(project, card), self.open(card));
        if self.lifts(ui, view, What::Project(project.id), head.0) {
            self.lift(What::Project(project.id));
        }
        asked = card::head(ui, view, project, head, &mut self.naming, orders).or(asked);
        self.over(ui, view, card, place);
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
            orders.push(Order::PutAway(Some(project)));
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
            Line::Unsent(entry) => {
                drafts::row(ui, view, entry, place, orders);
                false
            }
            Line::Works(count) => works(ui, view.set, (card, *count), place, self.open(card).working),
            Line::More(count) => {
                fold(ui, view.set, Id::unique(("more", card.project)), place, true, &words.fill(SHOW_MORE, *count))
            }
            Line::Part(name) => {
                title(ui, view.set, place, (*name).to_string());
                false
            }
            Line::Day(at) => {
                title(ui, view.set, place, words.day(*at));
                false
            }
        }
    }
}

fn toggle<T: Eq + Hash>(set: &mut HashSet<T>, id: T) {
    if !set.remove(&id) {
        set.insert(id);
    }
}
