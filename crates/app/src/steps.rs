//! Every step of a turn on its own line, in the marks of its wave. A line opens on the card of its step. Hundreds of
//! them stay in a box of twelve, and only those in view are laid out.

use crate::{
    app::Order,
    diff,
    sheet::{Look, Setter, Sheet, meta, part, press},
    strip::{Open, Stage, Turn},
    texts::STOPPED,
    theme::{Face, RADIUS_MD, TEXT_BODY, TEXT_META, Theme},
    tool::{self, About},
    wave::{self, Bar, End, Scale},
    work::{Source, Work},
};
use egui::{Color32, Galley, Pos2, Rect, Response, pos2, vec2};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

const ROW: f32 = 34.0;
/// More of them than this scroll in a box.
const MANY: usize = 24;
const BOX: f32 = 12.0 * ROW;
/// How far a line goes past its words on both sides.
const OUT: f32 = 12.0;
/// From the left to the words, and from the lines of a change to the right.
const NAME: f32 = 56.0;
const PIECE: Scale = Scale { height: 18.0, bar: 3.0, gap: 2.0 };
const WIDE: f32 = 44.0;

#[derive(Default)]
pub struct List {
    rows: HashMap<usize, Row>,
    /// The card of the step that is open. One that says no more than its line is empty.
    card: Option<Sheet>,
    /// The outputs a person wants all of.
    pub all: HashSet<Source>,
    scroll: f32,
    /// Where they were drawn, when there are too many to draw them all.
    view: Option<Rect>,
    /// The step that is open, by what it is and by its place.
    step: Option<Source>,
    at: Option<usize>,
}

struct Row {
    bars: Vec<Bar>,
    name: Arc<Galley>,
    detail: Arc<Galley>,
    changed: Arc<Galley>,
    time: Arc<Galley>,
}

impl Row {
    fn new(set: &Setter, work: &Work, index: usize, about: &About, width: f32) -> Self {
        let (theme, step) = (set.theme, work.steps[index]);
        let cut = step.end == End::Failed && work.from[index].is_none();
        let changed = diff::tally(set, about.changed);
        let time = if cut { String::new() } else { set.words.lasted(step.seconds) };
        let time = meta(set, time, theme.suggestion);
        let room = width - NAME * 2.0 - changed.size().x - 20.0;
        let face = if about.code { (Face::Mono, diff::CODE) } else { (Face::Text, TEXT_BODY) };
        let verb =
            if cut { set.words.say(STOPPED) } else { set.words.verb(step.kind, about.deed, step.end != End::Open) };
        let name = if about.name.is_empty() { verb } else { &about.name };
        let name = set.line(name, Theme::text(face.0, face.1, theme.foreground), room);
        let detail = Theme::text(Face::Text, TEXT_META, theme.suggestion);
        let detail = set.line(&about.detail, detail, (room - name.size().x - 12.0).max(0.0));
        Self {
            bars: wave::settled(&wave::marks(&[step]), WIDE, PIECE.on(set.ctx.pixels_per_point())),
            name,
            detail,
            changed,
            time,
        }
    }

    fn show(&self, on: &Stage, index: usize, bright: bool) -> Response {
        let (ui, theme, at) = (on.ui, on.set.theme, on.at);
        let line = Rect::from_min_size(at - vec2(OUT, 0.0), vec2(on.width + OUT * 2.0, ROW));
        let said = [&self.name, &self.detail, &self.changed, &self.time].map(|galley| galley.text());
        let pressed = press(ui, on.id().with(index), line, said.join(" ").trim(), Look::Bare, theme);
        let lit = if bright || pressed.hovered() || pressed.has_focus() { 1.0 } else { 0.0 };
        let piece = Rect::from_min_size(at, vec2(WIDE, ROW));
        wave::paint(ui.painter(), theme, piece, &self.bars, wave::Look { lit, step: None, still: true });
        let right = at.x + on.width;
        let places = [
            (at.x + NAME, &self.name),
            (at.x + NAME + self.name.size().x + 12.0, &self.detail),
            (right - NAME - self.changed.size().x, &self.changed),
            (right - self.time.size().x, &self.time),
        ];
        for (left, galley) in places {
            let top = line.center().y - galley.size().y / 2.0;
            ui.painter().galley(pos2(left, top), galley.clone(), Color32::PLACEHOLDER);
        }
        pressed
    }
}

impl List {
    /// Lets go of what was laid out.
    pub fn forget(&mut self) {
        (self.rows, self.card) = (HashMap::new(), None);
    }

    /// Lays out the card of the step that is open.
    pub fn open(&mut self, set: &Setter, turn: &Turn, work: &Work, step: Option<Source>, width: f32) {
        self.at = work.from.iter().position(|from| from.is_some() && *from == step);
        if std::mem::replace(&mut self.step, step) != step {
            self.card = None;
            // It opens in the middle of the box.
            self.scroll = self.at.map_or(self.scroll, |at| (at as f32 - 5.0) * ROW);
        }
        if let Some(from) = step.filter(|_| self.card.is_none()) {
            let part = turn.part(from).and_then(|(parts, index)| parts.get(index));
            let card = part.and_then(|part| tool::card(set, from, part, self.all.contains(&from), width - NAME));
            self.card = Some(card.unwrap_or_default());
        }
    }

    /// What the card of the open step takes under its line.
    fn more(&self) -> f32 {
        let card = self.at.and(self.card.as_ref()).filter(|card| card.size.y > 0.0);
        card.map_or(0.0, |card| card.size.y + 14.0)
    }

    fn all(&self, count: usize) -> f32 {
        count as f32 * ROW + self.more()
    }

    pub fn height(&self, count: usize) -> f32 {
        if count > MANY { BOX } else { self.all(count) }
    }

    /// Whether the pointer is over the box, and it had some way to go.
    pub fn scroll(&mut self, count: usize, pointer: Pos2, by: f32) -> bool {
        if by == 0.0 || count <= MANY || !self.view.is_some_and(|view| view.contains(pointer)) {
            return false;
        }
        let to = (self.scroll - by).clamp(0.0, self.all(count) - BOX);
        std::mem::replace(&mut self.scroll, to) != to
    }

    /// Draws them, and says which one is under the pointer.
    pub fn show(&mut self, on: &Stage, work: &Work, abouts: &[About], orders: &mut Vec<Order>) -> Option<usize> {
        let Stage { ui, set, at, width, .. } = *on;
        let count = work.steps.len();
        let out = Rect::from_min_size(at - vec2(OUT, 0.0), vec2(width + OUT * 2.0, self.height(count)));
        self.view = (count > MANY).then_some(out);
        self.scroll = if count > MANY { self.scroll.clamp(0.0, self.all(count) - BOX) } else { 0.0 };
        if count > MANY {
            ui.painter().rect_filled(out, 10, set.theme.card);
        }
        let inside = part(ui, on.id().with("steps"), out.expand2(vec2(1.0, 0.0)));
        let (clip, more) = (inside.clip_rect(), self.more());
        let top = |index: usize| {
            let below = self.at.is_some_and(|open| index > open);
            at.y - self.scroll + index as f32 * ROW + if below { more } else { 0.0 }
        };
        let seen = |index: &usize| {
            let height = if self.at == Some(*index) { ROW + more } else { ROW };
            top(*index) < clip.bottom() && top(*index) + height > clip.top()
        };
        let seen: Vec<_> = (0..count).filter(seen).map(|index| (index, top(index))).collect();
        let mut hovered = None;
        for (index, top) in seen {
            let row = self.rows.entry(index).or_insert_with(|| Row::new(set, work, index, &abouts[index], width));
            let on = Stage { ui: &inside, at: pos2(at.x, top), ..*on };
            let open = self.at == Some(index);
            let bright = open || work.live && !on.turn.waits && work.now() == Some(index);
            if open && self.card.is_some() {
                let ground = Rect::from_min_size(on.at - vec2(OUT, 0.0), vec2(out.width(), ROW + more - 2.0));
                inside.painter().rect_filled(ground, RADIUS_MD, set.theme.active);
            }
            let line = row.show(&on, index, bright);
            if let Some(card) = self.card.as_ref().filter(|_| open) {
                card.draw(&inside, on.id().with("card"), on.at + vec2(NAME, ROW), orders);
            }
            if line.hovered() || line.has_focus() {
                hovered = Some(index);
            }
            if line.clicked() {
                let step = work.from[index].filter(|_| !open);
                orders.push(Order::Unfold(on.turn.id, Open::Steps(step)));
            }
        }
        hovered
    }
}
