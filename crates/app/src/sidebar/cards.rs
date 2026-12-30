//! A card of the list: the head of a project, which stays in view while its conversations pass under it, and its lines.

use super::{HEAD, Sidebar, anchor::Spot, fold, line::Line, machines, pieces, shelf, toggle};
use crate::{
    app::{Order, View},
    card::{self, Pressed, signs},
    cut, drafts,
    motion::glide,
    naming::Naming,
    order::{Card, Part},
    people,
    phrases::Counted,
    row,
    texts::SHOW_MORE,
    theme::{FRAME_GAP, RADIUS_LG},
};
use api::{ThreadId, projects::Project};
use egui::{Color32, Id, Rangef, Rect, Sense, Ui, UiBuilder, pos2, vec2};

use super::drag::What;

/// The air inside a card, all around.
const PAD: f32 = 4.0;
/// How far a line melts into the head it passes under.
const MELT: f32 = 14.0;

/// What a person asked of a card.
#[derive(Default)]
struct Asked {
    /// The conversations whose subagents are to be shown, or not any more.
    crews: Vec<ThreadId>,
    count: Option<Counted>,
    more: bool,
}

impl Sidebar {
    pub(super) fn card(&mut self, ui: &mut Ui, view: &View, card: &Card, orders: &mut Vec<Order>) {
        let mut naming = self.naming.take();
        view.on(card.seat, orders, |view, orders| self.own_card(ui, view, card, &mut naming, orders));
        self.naming = naming;
    }

    fn own_card(
        &mut self,
        ui: &mut Ui,
        view: &View,
        card: &Card,
        naming: &mut Option<Naming>,
        orders: &mut Vec<Order>,
    ) {
        let open = !self.is_folded(card);
        people::shares(view, card.project, open && card.part != Some(Part::Bare), orders);
        let lines = if open { self.lines(card, view) } else { Vec::new() };
        if lines.is_empty() && card.project.is_none() {
            return;
        }
        let (mut places, mut whole) =
            (Vec::with_capacity(lines.len()), if card.project.is_some() { HEAD } else { 0.0 });
        for line in &lines {
            places.push(whole);
            whole += line.height(view);
        }
        let salt = ("card", card.project, card.part);
        let tall = glide(ui.ctx(), Id::unique(salt), whole + PAD);
        let what = card.project.map(What::Project);
        // Beside it, the others make room for one that is dragged.
        let [before, after] = [false, true].map(|after| what.map_or(0.0, |what| self.gap(ui, (what, after))));
        let size = vec2(ui.available_width(), before + tall + FRAME_GAP + after);
        let whole = ui.allocate_response(size, Sense::hover()).rect;
        let place = Rect::from_min_size(whole.min + vec2(0.0, before), vec2(whole.width(), tall));
        let mut away = self.reveal(ui, view, (card, place), lines.iter().zip(&places));
        let room = what.and_then(|what| {
            let under = whole.with_min_y(place.bottom() + FRAME_GAP).with_max_y(whole.bottom() - FRAME_GAP);
            let over = self.room(ui, view, (what, false), whole.with_max_y(place.top() - FRAME_GAP));
            over.or_else(|| self.room(ui, view, (what, true), under))
        });
        let still = place;
        let slides = what.map_or_else(|| Id::unique(salt), What::slides);
        let spots = lines
            .iter()
            .zip(&places)
            .map(|(line, top)| (line.id(), Rangef::new(still.top() + top, still.top() + top + line.height(view))));
        let spot = Spot { id: slides.with(card.seat), range: still.y_range(), lines: spots.collect() };
        let off = self.slide.off(slides, still.top());
        let place = still.translate(vec2(0.0, off));
        if !ui.is_rect_visible(place.union(whole)) {
            self.stands_in(ui, away);
            drop(lines);
            self.anchor.meets(&spot);
            self.slide.drew(slides, still.top(), off);
            return self.lands(room);
        }
        // Of its own, so that what it draws does not move the card that follows.
        let ui = &mut ui.new_child(UiBuilder::new().max_rect(place).id_salt(salt));
        ui.multiply_opacity(self.shade(view, card));
        // Conversations without their projects stand in the list itself.
        let pad = if card.project.is_some() { PAD } else { 0.0 };
        if card.project.is_some() {
            ui.painter().rect_filled(place, RADIUS_LG, view.set.theme.card);
        }
        let clip = ui.clip_rect().intersect(place);
        ui.set_clip_rect(clip);
        let inside = place.shrink2(vec2(pad, 0.0));
        let (mut asked, mut lifted, mut left) = (Asked::default(), None, None);
        let project = card.project.and_then(|id| view.store.project(id));
        let head = project.map(|project| {
            // It stays at the top of the list as long as something of the card is there.
            let top = clip.top().min(place.bottom() - HEAD).max(place.top() + PAD);
            let head = Rect::from_min_size(pos2(inside.left(), top), vec2(inside.width(), HEAD - PAD));
            let what = (What::Project(project.id), card.seat);
            lifted = (card.part != Some(Part::Bare) && self.lifts(ui, view, what, head)).then_some(what);
            (project, head, self.head(ui, view, (project, card), head, (naming, orders)))
        });
        if let Some((_, head, _)) = &head {
            ui.set_clip_rect(clip.with_min_y(head.bottom()));
        }
        let at = |(line, top): (&Line, f32)| {
            Rect::from_min_size(inside.min + vec2(0.0, top), vec2(inside.width(), line.height(view)))
        };
        for (line, top) in lines.iter().zip(places) {
            let place = at((line, top));
            if !ui.is_rect_visible(place) {
                continue;
            }
            away = away.filter(|_| !matches!(line, Line::Row(row) if self.goal == Some(row::id(row.thread))));
            if let Line::Row(row) = line
                && self.lifts(ui, view, (What::Thread(row.thread), row.seat), place)
            {
                lifted = Some((What::Thread(row.thread), row.seat));
            }
            if self.line(ui, view, (card, line), place, naming, orders) {
                match line {
                    Line::Row(row) => asked.crews.push(row.thread),
                    Line::Count(what, _) => asked.count = Some(*what),
                    Line::More(..) => asked.more = true,
                    _ => {}
                }
            }
            left = left.or_else(|| self.leaves(ui, view, line, place));
        }
        // The head is there with whatever is of the card.
        self.stands_in(ui, away.filter(|_| project.is_none_or(|project| self.goal != Some(card::id(project.id)))));
        drop(lines);
        self.anchor.meets(&spot);
        self.slide.drew(slides, still.top(), off);
        self.lands(room);
        left.into_iter().for_each(|(what, at)| self.lies(what, at));
        lifted.into_iter().for_each(|what| self.lift(what, ""));
        asked.crews.into_iter().for_each(|thread| toggle(&mut self.crews, thread));
        let Some((project, head, pressed)) = head else { return };
        self.lies(What::Project(project.id), pos2(place.left(), head.top() - PAD));
        self.lands_in(project.id, head.left_bottom());
        if head.top() > place.top() + PAD {
            let (under, ground) =
                (Rect::from_min_size(head.left_bottom(), vec2(head.width(), MELT)), view.set.theme.card);
            cut::veil(ui, under, [ground, ground, Color32::TRANSPARENT, Color32::TRANSPARENT]);
        }
        ui.set_clip_rect(clip);
        if asked.more {
            toggle(&mut self.whole, project.id);
            self.folds(card, self.whole.contains(&project.id));
        }
        self.over(ui, view, card, (still, whole));
        self.offers(ui, view, card, place);
        if let Some(pressed) = asked.count.map(Pressed::Count).or(pressed) {
            self.press(view, card, project, pressed, orders);
        }
    }

    fn head(
        &self,
        ui: &mut Ui,
        view: &View,
        (project, card): (&Project, &Card),
        place: Rect,
        (naming, orders): (&mut Option<Naming>, &mut Vec<Order>),
    ) -> Option<Pressed> {
        let (counts, open) = (self.counts(project, card), self.open(card));
        if card.part == Some(Part::Bare) {
            return shelf::head(ui, view, project, (place, &counts, open), naming, orders);
        }
        card::head::head(ui, view, (project, card), (place, &counts, open), naming, orders)
    }

    /// Folds the project, or opens the part of it that a count tells of.
    fn press(&mut self, view: &View, card: &Card, project: &Project, pressed: Pressed, orders: &mut Vec<Order>) {
        let (id, folded) = (project.id, self.is_folded(card));
        let Pressed::Count(part) = pressed else {
            // One that has only folded ones at work opens them too: it never opens on nothing.
            if folded && self.is_at_work(view, card) && drafts::of(view, id).next().is_none() {
                self.kept.working.insert(id);
            }
            toggle(&mut self.kept.folded, id);
            return self.folds(card, folded);
        };
        // In a card that was folded, the count opens its part, whatever it was.
        let shown = self.has_open(id, part);
        if folded {
            self.kept.folded.remove(&id);
        }
        if !(folded && shown) {
            match part {
                Counted::Working => {
                    toggle(&mut self.kept.working, id);
                    self.folds(card, self.kept.working.contains(&id));
                }
                _ => toggle(&mut self.parts, (id, part)),
            }
        }
        if part != Counted::Working && self.parts.contains(&(id, part)) {
            orders.push(Order::PutAway(Some(id)));
        }
    }

    /// Says whether what it opens is to be opened, or closed.
    pub(super) fn line(
        &self,
        ui: &mut Ui,
        view: &View,
        (card, line): (&Card, &Line),
        place: Rect,
        naming: &mut Option<Naming>,
        orders: &mut Vec<Order>,
    ) -> bool {
        let (set, words) = (view.set, view.set.words);
        match line {
            Line::Row(row) => {
                let open = self.crews.contains(&row.thread);
                let own =
                    |view: &View, orders: &mut Vec<Order>| row::show(ui, view, (row, open), place, naming, orders);
                let asked = view.on(row.seat, orders, own).unwrap_or_default();
                let tall = view.at(row.seat).is_some_and(|view| row.is_tall(&view));
                self.number(ui, view, (row.seat, row.thread), place, tall);
                return asked;
            }
            Line::Member(row) => {
                // Its conversation can be under a mochi too.
                let id = row::id(row.thread);
                let id = if card.project.is_some() { id } else { id.with("desk") };
                view.on(row.seat, orders, |view, orders| row::member(ui, view, (row, id), place, orders));
            }
            Line::Away => machines::away(ui, view, Id::unique(("away", card.project)), place, orders),
            Line::Unsent(entry) => drafts::row(ui, view, entry, place, orders),
            Line::Shared(shared) => people::line(ui, view, shared, place),
            Line::Count(what, count) => {
                let project = card.project.and_then(|id| view.store.project(id));
                let on = card.project.is_some_and(|id| self.has_open(id, *what));
                return project.is_some_and(|project| signs::under(ui, view, project, place, (*what, *count, on)));
            }
            Line::More(count, open) => {
                let name = if *open { words.say(fold::SHOW_LESS).into() } else { words.fill(SHOW_MORE, *count) };
                return fold::more(ui, set, Id::unique(("more", card.project)), place, (*open, &name));
            }
            Line::Part(what, count) => pieces::label(ui, set, place, (*what, *count)),
            Line::Day(at) => pieces::title(ui, set, place, words.day(*at)),
            Line::Nothing => pieces::nothing(ui, set, place, words.say(pieces::NO_CONVERSATION)),
        }
        false
    }
}
