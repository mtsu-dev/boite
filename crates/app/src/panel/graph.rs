//! A workflow from top to bottom: the steps that can go together beside each other, and a line from each to those that
//! wait for it. Where they are is worked out once for a plan; a step is laid out again only when it stands otherwise.

mod card;
mod laid;
mod plan;
#[cfg(test)]
mod speed;

pub use card::{Goes, HELD, PER_ITEM, ink, runs_on};
pub use plan::Plan;

use crate::{
    app::{Order, View},
    sheet::{Setter, Sheet, icon_button, meta},
    texts::{Text, ZOOM_IN, ZOOM_OUT},
    theme::{Face, TEXT_META, Theme, icon},
};
use api::{
    Time,
    team::Profile,
    workflows::{Run, StepStatus},
};
use card::Card;
use egui::{
    Align2, Color32, EventFilter, Galley, Id, Key, Modifiers, Pos2, Rangef, Rect, ScrollArea, Shape, Stroke,
    StrokeKind, Ui, UiBuilder, Vec2, pos2, vec2,
};
use laid::Laid;
use std::sync::Arc;

const PHASE: Text = Text("Phase {}", "Phase {}");
const WHOLE: Text = Text("See the whole workflow", "Voir tout le workflow");
const SCALES: [f32; 8] = [0.4, 0.5, 0.6, 0.75, 0.9, 1.0, 1.2, 1.5];
const USUAL: usize = 5;
const KEYS: [Key; 6] = [Key::ArrowDown, Key::ArrowUp, Key::Home, Key::End, Key::ArrowRight, Key::ArrowLeft];
/// How far out of sight a step is drawn, for Tab to come to it.
const NEAR: f32 = 160.0;

/// The revision of the run, that of what the window knows, the palette with the language, and the width.
type Known = (u64, u64, (u64, usize), u32);

/// How each phase of a workflow stands, from the first to the last.
pub fn phases(run: &Run) -> Vec<Goes> {
    let stands = |phase: &Vec<usize>| {
        let has = |all: &[StepStatus]| phase.iter().any(|step| all.contains(&run.nodes[*step].status));
        if has(&[StepStatus::Failed, StepStatus::Stopped]) {
            Goes::Failed
        } else if has(&[StepStatus::Running]) {
            Goes::Live
        } else if has(&[StepStatus::Waiting]) {
            Goes::Idle
        } else {
            Goes::Over
        }
    };
    Plan::new(run).phases.iter().map(stands).collect()
}

pub struct Graph {
    pub plan: Plan,
    laid: Laid,
    scale: usize,
    known: Option<Known>,
    /// What the cards were laid out for.
    look: Option<((u64, usize), u32, usize)>,
    cards: Vec<(Card, Option<Sheet>)>,
    /// The name of each phase, once it came in view.
    names: Vec<Option<Arc<Galley>>>,
    /// The line of each loop as it is drawn, by how the loop stands.
    turns: Vec<(Goes, Shape)>,
    seen: Rangef,
    /// How far the top is scrolled to, next time.
    goal: Option<f32>,
    /// What a pinch gathered since the scale last changed.
    pinch: f32,
    scope: Id,
    /// The step that the keyboard was in.
    held: Option<usize>,
    /// How tall what stands over the steps is.
    over: f32,
    /// The step that the keyboard goes to, by its name.
    wanted: Option<String>,
}

impl Default for Graph {
    fn default() -> Self {
        Self {
            plan: Plan::default(),
            laid: Laid::default(),
            scale: USUAL,
            known: None,
            look: None,
            cards: Vec::new(),
            names: Vec::new(),
            turns: Vec::new(),
            seen: Rangef::new(0.0, 0.0),
            goal: None,
            pinch: 1.0,
            scope: Id::NULL,
            held: None,
            over: 0.0,
            wanted: None,
        }
    }
}

impl Graph {
    /// Draws it in the place that is left, under what is `over` it, which goes with it.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        view: &View,
        (run, revision, profiles): (&Run, u64, &[Profile]),
        over: &Sheet,
        orders: &mut Vec<Order>,
    ) {
        let (room, set) = (ui.max_rect(), view.set);
        self.over = over.size.y;
        self.tell(view, (run, revision, profiles), room.width());
        self.pinched(ui, (run, room), set);
        self.walk(ui);
        let area = ScrollArea::vertical().id_salt("workflow").auto_shrink(false);
        let area = match self.goal.take() {
            Some(top) => area.vertical_scroll_offset(top.max(0.0)),
            None => area,
        };
        area.show_viewport(ui, |ui, seen| {
            ui.set_height(self.over + self.laid.tall);
            let from = ui.min_rect().min;
            if seen.top() < self.over {
                over.draw(ui, ui.scope_id().with("over"), from, orders);
            }
            self.seen = seen.y_range();
            self.scope = ui.scope_id();
            let wanted = self.wanted.take().and_then(|id| run.nodes.iter().position(|node| node.id == id));
            if let Some(step) = wanted {
                ui.memory_mut(|memory| memory.request_focus(button(self.scope, step)));
            }
            self.draw(ui, set, from + vec2(0.0, self.over), orders);
        });
        self.zooms(ui, set, (run, room));
    }

    /// Keeps up with the run: only a step that shows something else is laid out again.
    fn tell(&mut self, view: &View, (run, revision, profiles): (&Run, u64, &[Profile]), width: f32) {
        let set = view.set;
        let known = Some((revision, view.store.version, set.number(), width.to_bits()));
        if self.known != known {
            self.known = known;
            if !self.plan.is_of(run) {
                (self.plan, self.look) = (Plan::new(run), None);
            }
            let now = Time::now();
            self.cards.truncate(run.nodes.len());
            for at in 0..run.nodes.len() {
                let card = Card::new(view, profiles, (run, &self.plan), at, now);
                match self.cards.get_mut(at) {
                    Some((old, _)) if *old == card => {}
                    Some(old) => *old = (card, None),
                    None => self.cards.push((card, None)),
                }
            }
            self.turns.clear();
        }
        let look = Some((set.number(), width.to_bits(), self.scale));
        if self.look != look {
            self.look = look;
            self.lay(run, width);
        }
        self.tell_turns(set);
    }

    fn tell_turns(&mut self, set: &Setter) {
        if self.turns.len() == self.laid.turns.len() {
            return;
        }
        let turns = self.laid.turns.iter().map(|turn| {
            let goes = self.cards[self.plan.loops[turn.of].to].0.goes();
            let stroke = Stroke::new(1.5, faded(ink(set.theme, goes), goes == Goes::Idle));
            (goes, Shape::Vec(Shape::dashed_line(&turn.points, stroke, 4.0, 3.0)))
        });
        self.turns = turns.collect();
    }

    fn lay(&mut self, run: &Run, width: f32) {
        let zoom = SCALES[self.scale];
        self.laid = Laid::new(&self.plan, run, width, zoom);
        self.cards.iter_mut().for_each(|(_, sheet)| *sheet = None);
        self.turns.clear();
        self.names = vec![None; self.laid.phases.len()];
    }

    fn draw(&mut self, ui: &Ui, set: &Setter, from: Pos2, orders: &mut Vec<Order>) {
        let theme = set.theme;
        let seen = Rangef::new(self.seen.min - self.over, self.seen.max - self.over);
        for line in self.laid.lines.iter().filter(|line| line.seen.intersects(seen)) {
            let is_live = self.cards[line.to].0.status == StepStatus::Running;
            let ink = faded(if is_live { theme.accent_text } else { theme.muted }, !is_live);
            let points: Vec<Pos2> = line.points.iter().map(|point| *point + from.to_vec2()).collect();
            if let Some(end) = points.last() {
                ui.painter().add(tip(*end + vec2(0.0, 2.0), vec2(0.0, 1.0), 4.0, ink));
            }
            ui.painter().line(points, Stroke::new(1.5, ink));
        }
        for (turn, (goes, shape)) in self.laid.turns.iter().zip(&self.turns) {
            if turn.seen.intersects(seen) {
                self.turn(ui, set, from, (turn, *goes, shape));
            }
        }
        let first = self.laid.phases.partition_point(|phase| phase.max < seen.min - NEAR);
        let look = Theme::text(Face::Title, TEXT_META * SCALES[self.scale], theme.muted);
        self.held = None;
        for (nth, phase) in self.laid.phases.iter().enumerate().skip(first) {
            if phase.min > seen.max + NEAR {
                break;
            }
            let at = from + vec2(self.places_left(nth), phase.min);
            let name = || set.line(set.words.fill(PHASE, nth + 1), look.clone(), f32::INFINITY);
            ui.painter().galley(at, self.names[nth].get_or_insert_with(name).clone(), theme.muted);
            if nth > 0 && !self.laid.wide {
                let down = set.icon(icon::ARROW_DOWN, 13.0, theme.subtle);
                let at = from + vec2(ui.max_rect().width() / 2.0 - down.size().x / 2.0, phase.min - 24.0);
                ui.painter().galley(at, down, theme.subtle);
            }
            for step in &self.plan.phases[nth] {
                let place = self.laid.places[*step];
                if place.bottom() < seen.min - NEAR || place.top() > seen.max + NEAR {
                    continue;
                }
                let of = (self.laid.titles[*step], self.laid.wide, SCALES[self.scale]);
                let (card, sheet) = &mut self.cards[*step];
                let sheet = sheet.get_or_insert_with(|| card.lay(set, place.size(), of));
                let id = self.scope.with(("step", *step));
                sheet.draw(ui, id, from + place.min.to_vec2(), orders);
                let button = button(self.scope, *step);
                if ui.memory(|memory| memory.has_focus(button)) {
                    self.held = Some(*step);
                }
            }
        }
        self.follow(ui, from);
    }

    fn places_left(&self, phase: usize) -> f32 {
        let first = self.plan.phases[phase].first();
        first.map_or(0.0, |step| if self.laid.wide { 16.0 } else { self.laid.places[*step].left() })
    }

    /// The end of a loop: its point, and in the middle of it a sign that it turns.
    fn turn(&self, ui: &Ui, set: &Setter, from: Pos2, (turn, goes, shape): (&laid::Turn, Goes, &Shape)) {
        let (theme, by) = (set.theme, from.to_vec2());
        let mut shape = shape.clone();
        shape.translate(by);
        ui.painter().add(shape);
        let ink = ink(theme, goes);
        if let Some(end) = turn.points.last() {
            ui.painter().add(tip(*end + by - vec2(1.0, 0.0), vec2(-1.0, 0.0), 3.0, faded(ink, goes == Goes::Idle)));
        }
        let mark = turn.mark + by;
        let edge = if goes == Goes::Idle { theme.border } else { ink.gamma_multiply(0.6) };
        ui.painter().circle(mark, 8.0, theme.surface_2, Theme::hairline(edge));
        let sign = set.icon(icon::REFRESH, 9.0, ink);
        ui.painter().galley(mark - sign.size() / 2.0, sign, ink);
    }

    /// Tab went to a step that is not all in view.
    fn follow(&mut self, ui: &Ui, from: Pos2) {
        let Some(place) = self.held.map(|step| self.laid.places[step]) else { return };
        let last = Id::unique("step that was followed");
        let before =
            ui.data_mut(|data| std::mem::replace(data.get_temp_mut_or_default::<Option<usize>>(last), self.held));
        if before != self.held {
            ui.scroll_to_rect(place.translate(from.to_vec2()).expand(16.0), None);
        }
    }

    /// Another scale, with what is at this height of the place staying there.
    fn scale(&mut self, run: &Run, set: &Setter, to: usize, (room, at): (Rect, f32)) {
        if to == self.scale {
            return;
        }
        let point = self.seen.min + at - self.over;
        let of = self.laid.phases.iter().rposition(|phase| phase.min <= point);
        let share = |phase: &Rangef| (point - phase.min) / phase.span().max(1.0);
        let share = of.map(|of| (of, share(&self.laid.phases[of])));
        self.scale = to;
        self.look = Some((set.number(), room.width().to_bits(), to));
        self.lay(run, room.width());
        self.tell_turns(set);
        let point = share.map_or(point, |(of, share)| self.laid.phases[of].min + share * self.laid.phases[of].span());
        self.goal = Some(point + self.over - at);
        self.pinch = 1.0;
    }

    /// Two fingers, or the wheel with Ctrl.
    fn pinched(&mut self, ui: &Ui, (run, room): (&Run, Rect), set: &Setter) {
        let Some(at) = ui.input(|input| input.pointer.hover_pos()).filter(|at| room.contains(*at)) else { return };
        let by = ui.input(egui::InputState::zoom_delta);
        if by == 1.0 || !ui.rect_contains_pointer(room) {
            return;
        }
        self.pinch *= by;
        let to = SCALES[self.scale] * self.pinch;
        let next = if self.pinch > 1.0 {
            SCALES.iter().rposition(|scale| *scale <= to).unwrap_or(0).max(self.scale)
        } else {
            SCALES.iter().position(|scale| *scale >= to).unwrap_or(SCALES.len() - 1).min(self.scale)
        };
        self.scale(run, set, next, (room, at.y - room.top()));
    }

    /// The largest scale at which all of it is in view.
    fn whole(&self, run: &Run, room: Rect) -> usize {
        let fits = |scale: &f32| {
            let laid = Laid::new(&self.plan, run, room.width(), *scale);
            laid.wide && laid.tall + self.over <= room.height()
        };
        SCALES.iter().take(USUAL + 1).rposition(fits).unwrap_or(0)
    }

    /// The buttons at the foot, over the steps, which end higher than them.
    fn zooms(&mut self, ui: &mut Ui, set: &Setter, (run, room): (&Run, Rect)) {
        let (theme, words) = (set.theme, set.words);
        let place = Rect::from_min_size(room.right_bottom() - vec2(182.0, 48.0), vec2(164.0, 36.0));
        ui.scope_builder(UiBuilder::new().max_rect(place).id_salt("scale"), |ui| {
            ui.painter().rect(
                place,
                10,
                theme.surface_2,
                Theme::hairline(theme.surface_2.blend(theme.border)),
                StrokeKind::Inside,
            );
            // What is under it takes no press.
            ui.interact(place, ui.scope_id().with("ground"), egui::Sense::click() - egui::Sense::FOCUSABLE);
            let at = |x: f32| pos2(place.left() + x, place.center().y);
            let (now, height) = (self.scale, room.height() / 2.0);
            let mut to = now;
            if icon_button(ui, set, at(20.0), icon::ZOOM_OUT, 14.0, words.say(ZOOM_OUT), now > 0) {
                to = now - 1;
            }
            let percent = meta(set, super::file::percent(words, SCALES[now]), theme.muted);
            let said = Align2::CENTER_CENTER.anchor_size(at(62.0), percent.size());
            ui.painter().galley(said.min, percent, theme.muted);
            if icon_button(ui, set, at(104.0), icon::ZOOM_IN, 14.0, words.say(ZOOM_IN), now + 1 < SCALES.len()) {
                to = now + 1;
            }
            if icon_button(ui, set, at(142.0), icon::FIT, 14.0, words.say(WHOLE), true) {
                to = self.whole(run, room);
                self.goal = Some(0.0);
            }
            self.scale(run, set, to, (room, height));
        });
    }

    /// Goes where a key says while the keyboard is in a step.
    fn walk(&mut self, ui: &Ui) {
        let Some(at) = self.held.filter(|step| ui.memory(|memory| memory.has_focus(button(self.scope, *step)))) else {
            return;
        };
        let keeps = EventFilter { horizontal_arrows: true, vertical_arrows: true, ..EventFilter::default() };
        ui.memory_mut(|memory| memory.set_focus_lock_filter(button(self.scope, at), keeps));
        let pressed = |key: &Key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, *key));
        let Some(to) = KEYS.into_iter().find(pressed).and_then(|key| self.beside(at, key)) else { return };
        ui.memory_mut(|memory| memory.request_focus(button(self.scope, to)));
        // It is drawn from the next frame on, once it is near.
        let (place, seen) = (self.laid.places[to], self.seen);
        let (top, bottom) = (place.top() + self.over - 40.0, place.bottom() + self.over + 16.0);
        if top < seen.min {
            self.goal = Some(top);
        } else if bottom > seen.max {
            self.goal = Some(bottom - seen.span());
        }
    }

    /// The step on that side of another one.
    fn beside(&self, at: usize, key: Key) -> Option<usize> {
        let phases = &self.plan.phases;
        let row = phases.iter().position(|phase| phase.contains(&at))?;
        let within = phases[row].iter().position(|step| *step == at)?;
        let nearest = |row: Option<&Vec<usize>>| {
            let far = |step: &usize| (self.laid.places[*step].center().x - self.laid.places[at].center().x).abs();
            row?.iter().copied().min_by(|one, other| far(one).total_cmp(&far(other)))
        };
        let in_order = |by: isize| {
            let all: Vec<usize> = phases.iter().flatten().copied().collect();
            let now = all.iter().position(|step| *step == at)?;
            all.get(now.checked_add_signed(by)?).copied()
        };
        match key {
            Key::Home => phases.first()?.first().copied(),
            Key::End => phases.last()?.last().copied(),
            Key::ArrowDown if self.laid.wide => nearest(phases.get(row + 1)),
            Key::ArrowUp if self.laid.wide => nearest(phases.get(row.checked_sub(1)?)),
            Key::ArrowRight if self.laid.wide => phases[row].get(within + 1).copied(),
            Key::ArrowLeft if self.laid.wide => phases[row].get(within.checked_sub(1)?).copied(),
            Key::ArrowDown | Key::ArrowRight => in_order(1),
            _ => in_order(-1),
        }
    }

    /// Puts the keyboard in a step whose details were shown, once it is drawn.
    pub fn wants(&mut self, step: String) {
        self.wanted = Some(step);
    }
}

/// The button of a step, which comes after its ground.
fn button(scope: Id, step: usize) -> Id {
    scope.with(("step", step)).with(1_usize)
}

fn faded(ink: Color32, is_still: bool) -> Color32 {
    ink.gamma_multiply(if is_still { 0.55 } else { 0.75 })
}

/// The point of an arrow.
fn tip(end: Pos2, way: Vec2, half: f32, ink: Color32) -> Shape {
    let back = end - way * half * 1.8;
    Shape::convex_polygon(vec![end, back + way.rot90() * half, back - way.rot90() * half], ink, Stroke::NONE)
}
