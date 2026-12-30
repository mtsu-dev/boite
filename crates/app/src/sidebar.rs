//! The list of conversations, in a card for each project.

mod away;
mod cards;
pub mod categories;
mod chips;
mod display;
mod drag;
mod flight;
pub mod fold;
mod ghost;
mod landing;
mod line;
pub mod machines;
mod made;
pub mod mochis;
mod narrow;
mod numbers;
mod parts;
mod pieces;
pub mod prompt;
pub mod rollup;
mod shelf;
mod side;
mod slide;
mod stays;

use crate::{
    app::{Order, Seat, View},
    card::{Counts, Open},
    drafts, foot, incidents,
    kept::Kept,
    menu::{Later, Leaving},
    naming::Naming,
    order::{Card, Listing, Part, Row},
    phone::{self, Place},
    phrases::Counted,
    pinned,
    popover::list_ends,
};
use api::{ProjectId, ThreadId, projects::Project};
use drag::Held;
use egui::{Id, Rect, ScrollArea, Ui, UiBuilder, containers::scroll_area::ScrollBarVisibility};
use flight::Flight;
use line::Line;
use made::Made;
use mochis::Mochis;
use pieces::{first, melts, unlisted};
use prompt::{Prompt, Renamed};
use slide::Slide;
use stays::Stays;
use std::{collections::HashSet, hash::Hash};

/// How much of a card its head takes, with the air over it.
const HEAD: f32 = 42.0;
const LINE: f32 = 38.0;
/// Of a small line: one that opens a part of a card, or names it, and a subagent.
const SMALL: f32 = 28.0;
/// Between the end of the list and its foot.
const OVER_FOOT: f32 = 8.0;

#[derive(Default)]
pub struct Sidebar {
    pub kept: Kept,
    pub naming: Option<Naming>,
    /// Asks for the name of a category.
    pub prompt: Option<Prompt>,
    renamed: Option<Renamed>,
    /// Asks when a conversation comes back.
    pub later: Option<Later>,
    /// Asks what becomes of what runs in a conversation that goes to another project.
    pub leaving: Option<Leaving>,
    /// The projects of which all is shown, and the parts of others that were opened. Those at work are kept.
    whole: HashSet<ProjectId>,
    parts: HashSet<(ProjectId, Counted)>,
    /// The conversations whose subagents are shown.
    crews: HashSet<ThreadId>,
    /// The parts at its end that are open, and whether the core was asked for what was archived everywhere.
    open: HashSet<Part>,
    asked: bool,
    /// The list was asked for while it had nothing to show.
    wanted: bool,
    /// What the keyboard went to, which is brought in view.
    goal: Option<Id>,
    /// The conversation that was brought in view last, and how far it is on its way there.
    came: Option<(Seat, ThreadId)>,
    comes: landing::Comes,
    /// What a person drags to another place of the list.
    held: Option<Held>,
    /// What was let go, on its way to its place, and until when the others may still move for it.
    flight: Option<Flight>,
    stirs: f64,
    slide: Slide,
    /// Where the list is, and how much of it is out of sight above and below.
    place: Option<Rect>,
    hidden: (f32, f32),
    /// The one machine that is listed. It is not kept: the next window would hide the others without a word.
    machine: Option<Seat>,
    /// The first conversations as they were when Alt went down.
    pub numbered: Vec<Option<(Seat, ThreadId)>>,
    mochis: Mochis,
    listing: Listing,
    /// The conversations that the foot counts: a filter hides none of them.
    known: Vec<Row>,
    /// The projects where all is at work, when those are a part of the list.
    busy: HashSet<ProjectId>,
    made: Option<Made>,
    narrow: Option<narrow::Narrow>,
    stays: Stays,
}

impl Sidebar {
    pub fn new(kept: Kept) -> Self {
        // The projects at rest or at work are in view until a person folds them.
        Self { kept, open: HashSet::from([Part::Idle, Part::Busy]), ..Self::default() }
    }

    /// The conversations from the top of the list to its foot, without those that are not shown.
    pub fn rows(&self, view: &View) -> Vec<(Seat, ThreadId)> {
        let hidden = |card: &Card| self.is_busy(card) && !self.open.contains(&Part::Busy);
        let cards = self.listing.cards.iter();
        let cards = cards.filter(|card| !self.is_folded(card) && !self.is_shut(card) && !hidden(card));
        let parts = self.listing.parts.iter().filter(|card| card.part.is_some_and(|part| self.open.contains(&part)));
        let idle = self.listing.idle.iter().filter(|card| !card.rows.is_empty() && !self.is_folded(card));
        let cards = cards.chain(parts).chain(idle.filter(|_| self.open.contains(&Part::Idle)));
        let lines = cards.filter_map(|card| Some(self.lines(card, &view.at(card.seat)?))).flatten();
        lines.filter_map(|line| if let Line::Row(row) = line { Some((row.seat, row.thread)) } else { None }).collect()
    }

    /// Its projects from the top to the foot, those of a folded part too.
    pub fn projects(&self) -> Vec<(Seat, ProjectId)> {
        let cards = self.listing.cards.iter().chain(&self.listing.idle);
        cards.filter_map(|card| Some((card.seat, card.project?))).collect()
    }

    /// The same without those that are not on screen.
    pub fn drawn(&self) -> Vec<(Seat, ProjectId)> {
        let hidden = |card: &&Card| self.is_shut(card) || self.is_busy(card) && !self.open.contains(&Part::Busy);
        let idle = self.listing.idle.iter().filter(|_| self.open.contains(&Part::Idle));
        let cards = self.listing.cards.iter().filter(|card| !hidden(card)).chain(idle);
        cards.filter_map(|card| Some((card.seat, card.project?))).collect()
    }

    /// The projects of which what was put away is shown.
    pub fn put_away(&self) -> HashSet<ProjectId> {
        let away = self.parts.iter().filter(|(_, part)| matches!(part, Counted::Done | Counted::Archived));
        away.map(|(project, _)| *project).collect()
    }

    fn is_folded(&self, card: &Card) -> bool {
        card.part.is_none() && card.project.is_some_and(|project| self.kept.folded.contains(&project))
    }

    fn open(&self, card: &Card) -> Open {
        let has = |part| card.project.is_some_and(|project| self.has_open(project, part));
        Open {
            folded: self.is_folded(card),
            sorted: self.display().categories,
            twin: card.twin,
            moves: self.kept.display.own_order && !self.kept.display.recent && card.part.is_none(),
            grouped: self.kept.display.group_working,
            under: card.project.is_some_and(|project| self.stays.lines.contains(&project)),
            working: has(Counted::Working),
            done: has(Counted::Done),
            archived: has(Counted::Archived),
        }
    }

    fn has_open(&self, project: ProjectId, part: Counted) -> bool {
        match part {
            Counted::Working => self.kept.working.contains(&project),
            _ => self.parts.contains(&(project, part)),
        }
    }

    fn counts(&self, project: &Project, card: &Card) -> Counts {
        Counts::of(project, card, self.kept.display.done)
    }

    pub fn show(&mut self, ui: &mut Ui, view: &View, area: Rect, orders: &mut Vec<Order>) {
        self.settles(ui, view);
        self.follows(view);
        self.refresh(ui, view, area);
        self.drags(ui);
        let cards = std::mem::take(&mut self.listing.cards);
        let idle = std::mem::take(&mut self.listing.idle);
        let parts = std::mem::take(&mut self.listing.parts);
        let known = std::mem::take(&mut self.known);
        list_ends(ui, area.right());
        // A phone has its own foot, under every list, and its mochis are one of those.
        let place = self.place();
        let (lists, crowds) = (place != Some(Place::Mochis), place.is_none_or(|place| place == Place::Mochis));
        let mut area = area;
        if place.is_none() {
            foot::show(ui, view, (area.with_min_y(area.bottom() - foot::TALL), self), &known, orders);
            area.max.y -= foot::TALL + OVER_FOOT;
        }
        self.known = known;
        if view.store.pinned && lists {
            area = pinned::show(ui, view, area, orders);
        }
        if lists {
            area = self.chips(ui, view, area);
        }
        self.place = Some(area);
        let layout = self.layout(&cards, &idle);
        ui.scope_builder(UiBuilder::new().max_rect(area).id_salt("list"), |ui| {
            ui.set_clip_rect(area);
            // What the keyboard goes to is in view in the next frame, or it would lose it.
            let scroll = ScrollArea::vertical()
                .auto_shrink(false)
                .scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden)
                .animated(false);
            let seen = scroll.show(ui, |ui| {
                self.scrolls(ui, area);
                if place.is_some() {
                    ui.add_space(10.0);
                }
                self.slide.begin(ui.ctx(), (layout, ui.min_rect().top()));
                let machines: Vec<_> = self.machines(view).into_iter().map(|(seat, _)| seat).collect();
                for seat in machines.iter().filter(|_| lists) {
                    view.on(*seat, orders, |view, orders| {
                        unlisted(ui, view, self.kept.display.done, orders);
                        drafts::loose(ui, view, orders);
                    });
                }
                if crowds {
                    self.mochis(ui, view, &machines, orders);
                }
                if !lists {
                    return;
                }
                incidents::entry(ui, view, orders);
                if self.display().categories {
                    self.groups(ui, view, &cards, orders);
                } else {
                    self.cards(ui, view, (&cards, !idle.is_empty()), orders);
                }
                // A phone has the projects at rest right under the others.
                let foot = if phone::is_on(ui.ctx()) && !self.display().recent { Rect::NOTHING } else { area };
                at_foot(ui, foot, |ui| {
                    self.parts(ui, view, (&idle, &parts), orders);
                    ui.add_space(UNDER);
                });
                if view.store.connected && cards.is_empty() && idle.is_empty() {
                    first(ui, view.set, view.store.is_told(), orders);
                }
            });
            let above = seen.state.clamped_offset().y;
            self.hidden = (above, seen.content_size.y - above - area.height());
            melts(ui, view.set.theme, area, self.hidden);
        });
        (self.listing.cards, self.listing.idle, self.listing.parts, self.goal) = (cards, idle, parts, None);
        self.drop_it(ui, view, orders);
    }
}

/// The air under the last line of the list.
const UNDER: f32 = 13.0;

/// Draws what stands at the foot of the list as long as there is room.
fn at_foot(ui: &mut Ui, area: Rect, draw: impl FnOnce(&mut Ui)) {
    let id = Id::unique("foot of the list");
    let known = ui.data(|data| data.get_temp::<f32>(id)).unwrap_or_default();
    let above = ui.cursor().top() - ui.min_rect().top();
    ui.add_space((area.height() - above - known).max(0.0));
    let top = ui.cursor().top();
    draw(ui);
    let tall = ui.cursor().top() - top;
    if (tall - known).abs() > 0.5 {
        ui.data_mut(|data| data.insert_temp(id, tall));
        ui.ctx().request_repaint();
    }
}

fn toggle<T: Eq + Hash>(set: &mut HashSet<T>, id: T) {
    if !set.remove(&id) {
        set.insert(id);
    }
}
