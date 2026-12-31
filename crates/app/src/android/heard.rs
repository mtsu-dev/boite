//! What a reader of the screen is told of the window beyond what egui says of it. Android has no word for what a thing
//! does or for what an empty field is for, and goes to what is out of sight only where it is told that a page scrolls.

mod painted;

use egui::{
    LayerId, Order, Rangef, Rect, Sense, Ui, Vec2, WidgetRect, WidgetRects,
    accesskit::{self, Action, ActionData, ActionRequest, Live, Node, NodeId, Role, TreeId, TreeUpdate},
    pos2, vec2,
};
pub use painted::Painted;
use std::{
    collections::{HashMap, HashSet},
    iter::repeat_n,
};

/// How far egui goes when it is asked to scroll, and how much of a page is left behind at each turn of it.
const TURN: f32 = 100.0;
const LEFT: f32 = 0.8;
/// What sticks out by less than this is all there.
const HIDDEN: f32 = 1.0;
/// How far from the edge of a page that moves itself a thing comes that was out of sight: what is there fades.
const EDGE: f32 = 24.0;
/// How much of a thing that is out of sight is said to be there, beside the edge of its page: enough for the reader to go to
/// it, and too little to be over what a finger looks for in the head of the window.
const SLIVER: f32 = 8.0;
/// Where a page stands whose beginning is not known.
const MIDDLE: f32 = 1e6;

/// What is done otherwise than egui does it.
#[derive(Default)]
pub struct Heard {
    /// Who presses one wants to write in it.
    fields: Vec<NodeId>,
    pages: HashMap<NodeId, Page>,
    /// What each thing is in.
    holds: HashMap<NodeId, NodeId>,
    places: Vec<Place>,
    /// What is asked for all of a part of the window to be in view, and where that is.
    parts: HashMap<NodeId, (NodeId, Rect)>,
}

/// Where a thing is.
struct Place {
    id: NodeId,
    all: Rect,
    shows: Rect,
    /// What Android is told.
    told: Rect,
}

impl Place {
    /// How far it is from where it is said to be.
    fn is_off(&self) -> f32 {
        (self.told.min - self.all.max).max(self.all.min - self.told.max).max_elem().max(0.0)
    }
}

/// One that scrolls.
struct Page {
    seen: Rect,
    /// Whether it goes across and down.
    goes: [bool; 2],
    /// How many times it is asked to, across and down, to go a page further, and the last thing in it, which is what is
    /// asked: egui hears of it for what is in a page, and too late for the page. None for one that moves itself.
    turns: Option<([usize; 2], NodeId)>,
}

type Known<'a> = HashMap<NodeId, &'a WidgetRect>;

/// egui says nothing of what scrolls. It is what sticks out of its place, in what does not.
fn page(id: NodeId, node: &mut Node, known: &Known, last: &HashMap<NodeId, NodeId>) -> Option<Page> {
    let page = known.get(&id).filter(|one| one.interact_rect.is_positive())?;
    let [before, after] = hidden(page);
    let ways = known.get(&page.parent_id.accesskit_id()).map_or([Vec2::ZERO; 2], |over| hidden(over));
    let stays = |over: f32| if over > 0.0 { 0.0 } else { 1.0 };
    let over = ways[0] + ways[1];
    let in_it = |by: Vec2| by * vec2(stays(over.x), stays(over.y));
    let all = [in_it(before), in_it(after)];
    let last = last.get(&id).filter(|_| all != [Vec2::ZERO; 2])?;
    scrolls(node, page.interact_rect, all);
    let far = page.interact_rect.size() * LEFT / TURN;
    let times = [far.x, far.y].map(|times| (times.round() as usize).max(1));
    let goes = [all[0].x + all[1].x > 0.0, all[0].y + all[1].y > 0.0];
    Some(Page { seen: page.interact_rect, goes, turns: Some((times, *last)) })
}

/// What a page that shows here says of where a thing in it is. Android looks for what is under a finger in all that it is
/// told of, also in what is hidden behind the head.
fn within(place: Rect, seen: Rect) -> Rect {
    let along = |place: Rangef, seen: Rangef| {
        if place.max <= seen.min {
            Rangef::new(seen.min - SLIVER, seen.min)
        } else if place.min >= seen.max {
            Rangef::new(seen.max, seen.max + SLIVER)
        } else {
            place.intersection(seen)
        }
    };
    Rect::from_x_y_ranges(along(place.x_range(), seen.x_range()), along(place.y_range(), seen.y_range()))
}

fn bounds(node: &Node) -> Option<Rect> {
    let place = node.bounds()?;
    let [x0, y0, x1, y1] = [place.x0, place.y0, place.x1, place.y1].map(|side| side as f32);
    Some(Rect::from_min_max(pos2(x0, y0), pos2(x1, y1)))
}

/// How much of it is out of sight before and after, across and down.
fn hidden(one: &WidgetRect) -> [Vec2; 2] {
    let (before, after) = (one.interact_rect.min - one.rect.min, one.rect.max - one.interact_rect.max);
    let more = |by: f32| if by > HIDDEN { by } else { 0.0 };
    [before, after].map(|by| vec2(more(by.x), more(by.y)))
}

/// Has a node be a page of which this shows, with how much of it is before and after. A reader waits for what is before to
/// change once it asked for more.
fn scrolls(node: &mut Node, seen: Rect, [before, after]: [Vec2; 2]) {
    let ways = [
        (before.x, Action::ScrollLeft),
        (after.x, Action::ScrollRight),
        (before.y, Action::ScrollUp),
        (after.y, Action::ScrollDown),
    ];
    node.set_role(Role::ScrollView);
    node.set_clips_children();
    let [x0, y0, x1, y1] = [seen.left(), seen.top(), seen.right(), seen.bottom()].map(f64::from);
    node.set_bounds(accesskit::Rect { x0, y0, x1, y1 });
    ways.into_iter().filter(|(more, _)| *more != 0.0).for_each(|(_, action)| node.add_action(action));
    let [at, all] = [before, before + after].map(|by| [by.x, by.y].map(f64::from));
    if all[0] > 0.0 {
        node.set_scroll_x(at[0]);
        node.set_scroll_x_min(0.0);
        node.set_scroll_x_max(all[0]);
    }
    if all[1] > 0.0 {
        node.set_scroll_y(at[1]);
        node.set_scroll_y_min(0.0);
        node.set_scroll_y_max(all[1]);
    }
}

/// The same for a page that moves itself, which is all of this. How tall it is is not known, so where it stands is how far
/// it went since somebody reads it, from a place that nobody reaches.
pub fn pages(ui: &Ui, seen: Rect, before: bool, after: bool) {
    let went: f32 = ui.data(|data| data.get_temp(ui.unique_id())).unwrap_or_default();
    let ways = [(before, MIDDLE + went), (after, MIDDLE - went)];
    let ways = ways.map(|(more, by)| vec2(0.0, if more { by.max(1.0) } else { 0.0 }));
    ui.ctx().accesskit_node_builder(ui.unique_id(), |node| scrolls(node, seen, ways));
}

/// Such a one moved up by this.
pub fn went(ui: &Ui, up: f32) {
    if up != 0.0 {
        ui.data_mut(|data| *data.get_temp_mut_or_default::<f32>(ui.unique_id()) -= up);
    }
}

/// How far up such a one of this height is asked to go.
pub fn moves(ui: &Ui, height: f32) -> f32 {
    let mut up = 0.0;
    ui.input_mut(|input| {
        input.consume_accesskit_action_requests(ui.unique_id(), |request| {
            up += match (request.action, &request.data) {
                (Action::ScrollUp, _) => height * LEFT,
                (Action::ScrollDown, _) => -height * LEFT,
                (Action::ScrollIntoView, Some(ActionData::NumericValue(up))) => *up as f32,
                _ => return false,
            };
            true
        });
    });
    up
}

const fn is_field(role: Role) -> bool {
    matches!(role, Role::TextInput | Role::MultilineTextInput | Role::SearchInput | Role::PasswordInput)
}

/// The name of a thing, with what it does. What is written in a text is its value. The one that is held is the one that
/// the person is on.
fn names(node: &mut Node, is_held: bool) {
    if is_field(node.role()) && node.value().is_some_and(|value| !value.is_empty()) {
        // What it is called would be read in the place of what is in it.
        return node.clear_label();
    }
    if node.role() == Role::Slider
        && let Some(at) = node.value().filter(|at| !at.is_empty()).map(str::to_owned)
    {
        // Where it stands is said with its name, and again as the person moves it.
        let name = node.label().unwrap_or_default();
        let both = match name {
            "" => at,
            _ if name.contains(&at) => name.to_owned(),
            _ => format!("{name}, {at}"),
        };
        node.set_label(both);
        node.clear_value();
        if is_held {
            node.set_live(Live::Polite);
        }
    }
    let is_text = node.role() == Role::Label;
    let name = if is_text { node.value() } else { node.label() }.filter(|name| !name.is_empty());
    let about = node.description().filter(|about| !name.is_some_and(|name| name.contains(about)));
    if let Some(about) = about.map(str::to_owned) {
        // A tip often begins with the name it is under, or ends with it.
        let name = name.filter(|name| !about.strip_suffix(name).is_some_and(|rest| rest.ends_with(' ')));
        let more = |name: &str| {
            let rest = about.strip_prefix(name);
            rest.and_then(|rest| rest.strip_prefix('\n').or(rest.strip_prefix(". "))).unwrap_or(&about).to_owned()
        };
        let both = name.map_or_else(|| about.clone(), |name| format!("{name}, {}", more(name)));
        if is_text { node.set_value(both) } else { node.set_label(both) }
    } else if name.is_none()
        && node.value().is_none_or(str::is_empty)
        && let Some(hint) = node.placeholder().map(str::to_owned)
    {
        node.set_label(hint);
    }
}

/// How far in front a layer is. One that only something is painted on is in no list.
fn place(layer: LayerId, layers: &[LayerId]) -> (Order, Option<usize>) {
    (layer.order, layers.iter().position(|one| *one == layer))
}

/// Has each layer of the window be in the window itself, those in front last: Android takes the last one that is under a
/// finger, and egui has a sheet or a menu in the button that opened it. Gives the layers that nobody reaches, as they are
/// behind what closes a sheet, or behind a question.
fn layered(
    update: &mut TreeUpdate,
    known: &Known,
    layers: &[LayerId],
    covers: [Option<LayerId>; 2],
) -> HashSet<NodeId> {
    let root = egui::accesskit_root_id().accesskit_id();
    let layer = |id: &NodeId| known.get(id).map(|one| one.layer_id);
    let mut apart = Vec::new();
    for (id, node) in update.nodes.iter_mut().filter(|(id, _)| *id != root) {
        let Some(own) = layer(id) else { continue };
        let is_apart = |child: &NodeId| layer(child).is_some_and(|other| other != own);
        if node.children().iter().any(is_apart) {
            let (out, stay): (Vec<_>, Vec<_>) = node.children().iter().copied().partition(|child| is_apart(child));
            node.set_children(stay);
            apart.extend(out);
        }
    }
    let depth = |id: &NodeId| layer(id).map(|layer| place(layer, layers));
    let mut behind = HashSet::new();
    if let Some((_, window)) = update.nodes.iter_mut().find(|(id, _)| *id == root) {
        let mut all: Vec<_> = window.children().iter().copied().chain(apart).collect();
        all.sort_by_key(depth);
        let cover = covers.into_iter().flatten().map(|cover| place(cover, layers)).max();
        behind.extend(all.iter().copied().filter(|id| depth(id) < cover));
        window.set_children(all);
    }
    update.nodes.iter_mut().filter(|(id, _)| behind.contains(id)).for_each(|(_, node)| node.set_hidden());
    behind
}

/// What a page is asked for this to come in view, one step of egui after the other.
fn steps(place: Rect, seen: Rect, [across, down]: [bool; 2]) -> impl Iterator<Item = Action> {
    let way = |is_out: bool, place: Rangef, seen: Rangef, [back, on]: [Action; 2]| {
        let (action, far) =
            if place.min < seen.min { (back, seen.min - place.min) } else { (on, place.max - seen.max) };
        repeat_n(action, if is_out { ((far + EDGE) / TURN).ceil() as usize } else { 0 })
    };
    // egui moves what is in the page, and not where it stands, when it goes across.
    let beside = way(across, place.x_range(), seen.x_range(), [Action::ScrollRight, Action::ScrollLeft]);
    beside.chain(way(down, place.y_range(), seen.y_range(), [Action::ScrollUp, Action::ScrollDown]))
}

impl Heard {
    /// Reads what egui says of the window, whose layers are these from the back, with the one that asks something before
    /// anything else is done, and says the rest. What is under a sheet and over all of the window has no name, and is given
    /// the one of what pressing it does.
    pub fn of(
        update: &mut TreeUpdate,
        widgets: &WidgetRects,
        (layers, asks): (&[LayerId], Option<LayerId>),
        (all, closes): (Rect, &str),
        painted: &[Painted],
    ) -> Self {
        let mut heard = Self::default();
        let (mut known, mut last) = (Known::new(), HashMap::new());
        let mut before: Option<&WidgetRect> = None;
        for one in widgets.layer_ids().flat_map(|layer| widgets.get_layer(layer)) {
            known.insert(one.id.accesskit_id(), one);
            // egui says what a finger moves a page by right after the page, and that is where the page shows: the page
            // itself is as long as what is in it.
            let of = before.replace(one).filter(|page| page.parent_id == one.parent_id && one.sense == Sense::DRAG);
            heard.parts.insert(of.unwrap_or(one).id.accesskit_id(), (one.id.accesskit_id(), one.rect));
            if one.interact_rect.is_positive() && one.id != one.parent_id {
                last.insert(one.parent_id.accesskit_id(), one.id.accesskit_id());
            }
        }
        let mut cover = None;
        for (id, node) in &mut update.nodes {
            let is_under = |one: &&&WidgetRect| {
                one.layer_id.order != Order::Background && one.sense.senses_click() && one.rect.contains_rect(all)
            };
            if node.role() == Role::Unknown
                && let Some(one) = known.get(id).filter(is_under)
            {
                node.set_role(Role::Button);
                node.set_label(closes);
                // What is over another one has that behind it as well.
                cover = cover.into_iter().chain([one.layer_id]).max_by_key(|cover| place(*cover, layers));
            }
        }
        let behind = layered(update, &known, layers, [cover, asks]);
        let held = update.focus;
        for (id, node) in &mut update.nodes {
            names(node, *id == held);
            heard.holds.extend(node.children().iter().map(|child| (*child, *id)));
            // The lines of a sheet that led further are gone through where nothing shows.
            let is_unseen = known.get(id).is_some_and(|one| !one.interact_rect.is_finite());
            if is_unseen && node.role() != Role::GenericContainer {
                node.set_hidden();
            }
            match node.role() {
                role if is_field(role) => heard.fields.push(*id),
                // The page is what is asked to move.
                Role::ScrollBar => node.set_hidden(),
                // The sign before a line of a list.
                Role::Label if matches!(node.value(), Some("-" | "\u{2022}" | "\u{b7}")) => {
                    node.set_hidden();
                }
                // What a finger pulls and nobody presses, as the grip of a sheet, says nothing to a reader.
                Role::Unknown
                    if node.label().is_none() && node.children().is_empty() && !node.supports_action(Action::Click) =>
                {
                    node.set_hidden();
                }
                Role::GenericContainer => {
                    if let Some(page) = page(*id, node, &known, &last) {
                        heard.pages.insert(*id, page);
                    }
                }
                Role::ScrollView => {
                    if let Some(seen) = bounds(node) {
                        heard.pages.insert(*id, Page { seen, goes: [false, true], turns: None });
                    }
                }
                _ => {}
            }
            // A reader never stands on a piece of a text, which has the place of the text itself.
            if node.role() != Role::TextRun
                && !is_unseen
                && let Some(place) = bounds(node)
            {
                let shows = known.get(id).map_or(place, |one| place.intersect(one.interact_rect));
                heard.places.push(Place { id: *id, all: place, shows, told: place });
            }
        }
        heard.paints(update, (all, &known, &behind), painted);
        let Self { places, holds, pages, .. } = &mut heard;
        places.retain(|place| {
            !std::iter::successors(Some(&place.id), |over| holds.get(over)).any(|one| behind.contains(one))
        });
        let mut told = HashMap::new();
        for place in &mut *places {
            let over = std::iter::successors(holds.get(&place.id), |over| holds.get(over));
            let over: Vec<_> = over.filter_map(|over| pages.get(over)).map(|page| page.seen).collect();
            // The outer one is the last.
            let seen = over.into_iter().rev().reduce(|outer, page| within(page, outer));
            if let Some(seen) = seen {
                place.told = within(place.all, seen);
                told.insert(place.id, place.told);
            }
        }
        for (id, node) in &mut update.nodes {
            if let Some(told) = told.get(id) {
                let [x0, y0, x1, y1] = [told.left(), told.top(), told.right(), told.bottom()].map(f64::from);
                node.set_bounds(accesskit::Rect { x0, y0, x1, y1 });
            }
        }
        heard
    }

    /// The thing that is said to have this place, which may be off by as much on each side. Of those that are out of sight it
    /// is the nearest.
    pub fn at(&self, place: Rect, off: f32) -> Option<NodeId> {
        let far = |one: &Rect| (one.min - place.min).abs().max((one.max - place.max).abs()).max_elem();
        let near = self.places.iter().map(|one| (one, far(&one.told))).filter(|(_, far)| *far <= off);
        let near = near.map(|(one, far)| (one.id, one.is_off(), far));
        near.min_by(|(_, one, by), (_, other, far)| one.total_cmp(other).then(by.total_cmp(far))).map(|(id, ..)| id)
    }

    /// What shows of this one, if it is still there.
    pub fn shows(&self, id: NodeId) -> Option<Rect> {
        self.places.iter().find(|one| one.id == id).map(|one| one.shows).filter(Rect::is_positive)
    }

    /// What brings this one in view, as a reader goes on to what is just out of sight. It is left as it is once something of
    /// it shows: a finger may be on it, and is not to find another thing there.
    pub fn brings(&self, id: NodeId) -> Vec<ActionRequest> {
        let Some(place) = self.places.iter().find(|one| one.id == id).map(|one| one.all) else { return Vec::new() };
        let asked = |action, target_node, data| ActionRequest { action, target_tree: TreeId::ROOT, target_node, data };
        let asks = |target_node, data| asked(Action::ScrollIntoView, target_node, data);
        let is_out = |place: Rangef, seen: Rangef| place.max <= seen.min + HIDDEN || place.min >= seen.max - HIDDEN;
        let (mut all, mut by_egui, mut in_it) = (Vec::new(), Vec::new(), vec![id]);
        for over in std::iter::successors(self.holds.get(&id), |over| self.holds.get(over)) {
            let below = in_it.clone();
            in_it.push(*over);
            let Some(Page { seen, goes: [across, down], turns }) = self.pages.get(over) else { continue };
            let is_past = *down && is_out(place.y_range(), seen.y_range());
            let is_beside = *across && is_out(place.x_range(), seen.x_range());
            if turns.is_some() {
                if !is_past && !is_beside {
                    continue;
                }
                // A page takes what is asked of a thing in it, also one that has all of it in view, and this one would not
                // hear of it. It hears of the most around that thing that it can show at once.
                let fits = |one: Rect| {
                    (!is_past || one.height() <= seen.height()) && (!is_beside || one.width() <= seen.width())
                };
                let mut parts = below.iter().rev().filter_map(|one| self.parts.get(one));
                let part = parts.find(|(_, all)| fits(*all)).map(|(asked, _)| *asked);
                if let (None, false, Some((_, last))) = (part, self.parts.contains_key(&id), turns) {
                    // egui knows nothing of what is only painted.
                    all.extend(steps(place, *seen, [is_beside, is_past]).map(|action| asked(action, *last, None)));
                    continue;
                }
                by_egui.push(id);
                by_egui.extend(part);
            } else if is_past {
                // As little as shows all of it, or its beginning where it does not fit, and a little of what is beside it.
                let is_first = place.top() < seen.top() || place.height() + 2.0 * EDGE >= seen.height();
                let up = if is_first { seen.top() + EDGE - place.top() } else { seen.bottom() - EDGE - place.bottom() };
                all.push(asks(*over, Some(ActionData::NumericValue(up.into()))));
            }
        }
        let mut once = HashSet::new();
        all.extend(by_egui.into_iter().filter(|one| once.insert(*one)).map(|one| asks(one, None)));
        all
    }

    /// What egui is asked in the place of this.
    pub fn asks(&self, asked: ActionRequest) -> Vec<ActionRequest> {
        let one = |action, target_node| ActionRequest { action, target_node, ..asked.clone() };
        if asked.action == Action::Click && self.fields.contains(&asked.target_node) {
            // egui presses it without writing there, and it is the press that opens the keyboard.
            return vec![one(Action::Focus, asked.target_node), asked];
        }
        let turns = self.pages.get(&asked.target_node).and_then(|page| page.turns);
        let Some(([across, down], last)) = turns else { return vec![asked] };
        match asked.action {
            // Across, egui moves what is in the page to that side, and not what is seen of it.
            Action::ScrollLeft => vec![one(Action::ScrollRight, last); across],
            Action::ScrollRight => vec![one(Action::ScrollLeft, last); across],
            Action::ScrollUp | Action::ScrollDown => vec![one(asked.action, last); down],
            _ => vec![asked],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{
        Area, Button, Context, Event, FullOutput, Id, Modal, Popup, Pos2, RawInput, ScrollArea, TextEdit, UiBuilder,
        ViewportId, accesskit::TreeId,
    };

    pub(super) const UNDER: (Rect, &str) = (Rect { min: pos2(0.0, 0.0), max: pos2(400.0, 600.0) }, "Close");

    pub(super) fn layers(ctx: &Context) -> (Vec<LayerId>, Option<LayerId>) {
        ctx.memory(|memory| (memory.layer_ids().collect(), memory.top_modal_layer()))
    }

    fn heard(ctx: &Context, update: &mut TreeUpdate) -> Heard {
        let (layers, asks) = layers(ctx);
        ctx.viewport_for(ViewportId::ROOT, |viewport| {
            Heard::of(update, &viewport.prev_pass.widgets, (&layers, asks), UNDER, &[])
        })
    }

    struct Page {
        ctx: Context,
        text: String,
        at: f32,
        /// How far the line of buttons went, and whether the field was pressed since that was last read.
        across: f32,
        pressed: bool,
        time: f64,
    }

    impl Page {
        fn frame(&mut self, events: Vec<Event>) -> (TreeUpdate, Heard) {
            self.time += 0.1;
            let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 600.0));
            let input = RawInput { screen_rect: Some(screen), time: Some(self.time), events, ..RawInput::default() };
            let mut output: FullOutput = self.ctx.clone().run_ui(input, |ui| {
                let field = TextEdit::singleline(&mut self.text).id_salt("field").hint_text("Say it");
                let field = ui.add(field).id;
                // What opens the keyboard asks this way too: egui takes the press out of what the field answers.
                self.pressed |= ui.ctx().read_response(field).is_some_and(|field| field.clicked());
                let line = ScrollArea::horizontal().id_salt("line").animated(false).show(ui, |ui| {
                    ui.horizontal(|ui| (0..30).for_each(|one| drop(ui.button(format!("button {one}")))));
                });
                self.across = line.state.clamped_offset().x;
                let shown = ScrollArea::vertical().auto_shrink(false).animated(false).show(ui, |ui| {
                    (0..90).for_each(|line| {
                        ui.horizontal(|ui| ui.button(format!("line {line}")).on_hover_text("why"));
                    });
                });
                self.at = shown.state.clamped_offset().y;
            });
            let mut update = output.platform_output.accesskit_update.take().expect("nothing is said");
            output.drop_without_applying_deltas();
            let heard = heard(&self.ctx, &mut update);
            (update, heard)
        }

        /// What is said once it did that.
        fn asks(&mut self, heard: &Heard, action: Action, target_node: NodeId) -> (TreeUpdate, Heard) {
            let asked = ActionRequest { action, target_tree: TreeId::ROOT, target_node, data: None };
            self.frame(heard.asks(asked).into_iter().map(Event::AccessKitActionRequest).collect());
            self.frame(Vec::new())
        }
    }

    /// What can go back or further in these two ways.
    fn pages(update: &TreeUpdate, ways: [Action; 2]) -> Vec<(NodeId, bool, bool)> {
        let can = |node: &Node| ways.map(|way| node.supports_action(way));
        let pages = update.nodes.iter().filter(|(_, node)| node.role() == Role::ScrollView && can(node) != [false; 2]);
        pages.map(|(id, node)| (*id, can(node)[0], can(node)[1])).collect()
    }

    const DOWN: [Action; 2] = [Action::ScrollUp, Action::ScrollDown];
    const ACROSS: [Action; 2] = [Action::ScrollLeft, Action::ScrollRight];

    #[test]
    fn a_page_scrolls_by_what_shows_of_it_and_a_field_is_written_in() {
        let ctx = Context::default();
        ctx.enable_accesskit();
        let mut page = Page { ctx, text: String::new(), at: 0.0, across: 0.0, pressed: false, time: 0.0 };
        page.frame(Vec::new());
        let (update, heard) = page.frame(Vec::new());
        let [(list, false, true)] = pages(&update, DOWN)[..] else { panic!("{:?}", pages(&update, DOWN)) };
        let (update, heard) = page.asks(&heard, Action::ScrollDown, list);
        assert!((300.0..600.0).contains(&page.at), "it went {}", page.at);
        let stands = update.nodes.iter().find(|(id, _)| *id == list).and_then(|(_, node)| node.scroll_y());
        assert!(stands.is_some_and(|at| (at - f64::from(page.at)).abs() < 1.0), "{stands:?} is not {}", page.at);
        assert_eq!(pages(&update, DOWN), [(list, true, true)], "a line that is cut is no page");
        (0..9).for_each(|_| drop(page.asks(&heard, Action::ScrollDown, list)));
        let (update, heard) = page.frame(Vec::new());
        assert_eq!(pages(&update, DOWN), [(list, true, false)], "there is nothing after its end");

        let field = update.nodes.iter().find(|(_, node)| node.role() == Role::TextInput);
        let (field, node) = field.expect("there is no field");
        assert_eq!(node.label(), Some("Say it"));
        page.asks(&heard, Action::Click, *field);
        assert!(page.pressed, "the keyboard opens for what is pressed");
        let (update, _) = page.frame(vec![Event::Text("yes".into())]);
        assert_eq!((update.focus, page.text.as_str()), (*field, "yes"));
        assert_eq!(node.value().unwrap_or_default(), "");
        let written = update.nodes.iter().find(|(id, _)| id == field).unwrap();
        assert_eq!((written.1.label(), written.1.value()), (None, Some("yes")), "what it is for hides what is in it");

        let (update, heard) = page.frame(Vec::new());
        let [(line, false, true)] = pages(&update, ACROSS)[..] else { panic!("{:?}", pages(&update, ACROSS)) };
        let (update, heard) = page.asks(&heard, Action::ScrollRight, line);
        let far = page.across;
        assert!((200.0..400.0).contains(&far), "it went {far}");
        assert_eq!(pages(&update, ACROSS), [(line, true, true)]);
        page.asks(&heard, Action::ScrollLeft, line);
        assert!(page.across < far, "it went on to {}", page.across);
    }

    #[test]
    fn a_thing_in_a_page_that_is_in_another_comes_into_view() {
        let ctx = Context::default();
        ctx.enable_accesskit();
        let mut time = 0.0;
        let mut frame = |asked: Vec<ActionRequest>| {
            time += 0.1;
            let mut events: Vec<_> = asked.into_iter().map(Event::AccessKitActionRequest).collect();
            // There is a screen to touch, as on a phone.
            events.push(Event::Touch {
                device_id: egui::TouchDeviceId(0),
                id: egui::TouchId(0),
                phase: egui::TouchPhase::Cancel,
                pos: pos2(0.0, 0.0),
                force: None,
            });
            let input = RawInput { screen_rect: Some(UNDER.0), time: Some(time), events, ..RawInput::default() };
            let mut output = ctx.run_ui(input, |ui| {
                ScrollArea::vertical().auto_shrink(false).animated(false).show(ui, |ui| {
                    (0..60).for_each(|line| drop(ui.button(format!("line {line}"))));
                    ScrollArea::horizontal().id_salt("across").animated(false).show(ui, |ui| {
                        ui.horizontal(|ui| (0..30).for_each(|one| drop(ui.button(format!("across {one}")))));
                    });
                    let list = ScrollArea::vertical().id_salt("list").max_height(90.0).animated(false);
                    list.show(ui, |ui| (0..30).for_each(|one| drop(ui.button(format!("in {one}")))));
                    // One that has all of it in view.
                    ScrollArea::vertical().id_salt("few").show(ui, |ui| drop(ui.button("few 0")));
                    ui.label("a text");
                    (60..90).for_each(|line| drop(ui.button(format!("line {line}"))));
                });
            });
            let mut update = output.platform_output.accesskit_update.take().expect("nothing is said");
            output.drop_without_applying_deltas();
            let heard = heard(&ctx, &mut update);
            (update, heard)
        };
        frame(Vec::new());
        let mut has_runs = false;
        for name in ["across 0", "across 20", "line 1", "in 0", "in 20", "line 80", "few 0", "line 1"] {
            let (update, heard) = frame(Vec::new());
            let runs = update.nodes.iter().filter(|(_, node)| node.role() == Role::TextRun);
            let runs: Vec<_> = runs.map(|(id, _)| *id).collect();
            assert!(heard.places.iter().all(|one| !runs.contains(&one.id)));
            has_runs |= !runs.is_empty();
            let (id, _) = update.nodes.iter().find(|(_, node)| node.label() == Some(name)).expect(name);
            // A list that was out of sight goes on once it is there, as the reader asks again.
            frame(heard.brings(*id));
            let (_, heard) = frame(Vec::new());
            frame(heard.brings(*id));
            let (_, heard) = frame(Vec::new());
            assert!(heard.shows(*id).is_some(), "{name} stays out of sight");
        }
        assert!(has_runs, "the text was never in view");
    }

    #[test]
    fn where_the_reader_is_follows_the_thing_that_it_is_at() {
        let ctx = Context::default();
        ctx.enable_accesskit();
        let mut page = Page { ctx, text: String::new(), at: 0.0, across: 0.0, pressed: false, time: 0.0 };
        page.frame(Vec::new());
        let (update, heard) = page.frame(Vec::new());
        let [(list, ..)] = pages(&update, DOWN)[..] else { panic!("{:?}", pages(&update, DOWN)) };
        let line = |name: &str| {
            let (id, node) = update
                .nodes
                .iter()
                .find(|(_, node)| node.label().is_some_and(|label| label.split(',').next() == Some(name)))?;
            let place = node.bounds()?;
            // Android has it in whole pixels.
            let [x0, y0, x1, y1] = [place.x0, place.y0, place.x1, place.y1].map(|side| side.trunc() as f32);
            Some((*id, Rect::from_min_max(pos2(x0, y0), pos2(x1, y1))))
        };
        let (fifth, place) = line("line 5").expect("it is not there");
        assert_eq!(heard.at(place, 1.5), Some(fifth));
        assert_eq!(heard.at(place.translate(vec2(0.0, 9.0)), 1.5), None, "nothing is there");
        let before = heard.shows(fifth).expect("it does not show");
        assert!(before.contains_rect(place.shrink(1.5)), "{before} is not {place}");
        let (update, heard) = page.asks(&heard, Action::ScrollDown, list);
        assert_eq!(heard.shows(fifth), None, "it went out of sight");
        // Nothing that is hidden is said to be over what stands above the page, and what was just there is still told apart.
        let told = |id: NodeId| bounds(&update.nodes.iter().find(|(one, _)| *one == id).unwrap().1).unwrap();
        let top = told(list).top();
        let is_in = |one: &Place| std::iter::successors(Some(&one.id), |id| heard.holds.get(id)).any(|id| *id == list);
        let hidden = heard.places.iter().filter(|one| is_in(one) && one.all.max.y <= top && one.is_off() > 0.0);
        let hidden: Vec<_> = hidden.collect();
        assert!(hidden.len() > 5 && hidden.iter().all(|one| told(one.id).top() >= top - SLIVER), "{}", hidden.len());
        let last = hidden.iter().max_by(|one, other| one.all.bottom().total_cmp(&other.all.bottom())).unwrap();
        let same = hidden.iter().filter(|one| one.told == last.told).count();
        assert_eq!((heard.at(last.told, 1.5), same > 1), (Some(last.id), true));
        let (_, heard) = page.asks(&heard, Action::ScrollUp, list);
        assert_eq!(heard.shows(fifth), Some(before));

        // A reader that goes from one to the next leaves what is in view without a word.
        assert!(heard.brings(fifth).is_empty(), "it is there");
        let (far, _) = line("line 60").expect("it is not there");
        assert_eq!(heard.shows(far), None);
        page.frame(heard.brings(far).into_iter().map(Event::AccessKitActionRequest).collect());
        let (_, heard) = page.frame(Vec::new());
        assert!(heard.shows(far).is_some() && heard.brings(far).is_empty(), "it stays out of sight");
    }

    #[test]
    fn a_page_that_places_what_is_in_it_goes_on() {
        let ctx = Context::default();
        ctx.enable_accesskit();
        let mut frame = || {
            let input = RawInput { screen_rect: Some(UNDER.0), ..RawInput::default() };
            let output = ctx.run_ui(input, |ui| {
                ScrollArea::vertical().auto_shrink(false).show_viewport(ui, |ui, _| {
                    crate::panel::takes(ui, 2000.0);
                    let line = Rect::from_min_size(ui.min_rect().min, vec2(200.0, 30.0));
                    ui.interact(line, Id::unique("line"), Sense::click());
                });
            });
            let mut update = output.platform_output.accesskit_update.clone().expect("nothing is said");
            output.drop_without_applying_deltas();
            heard(&ctx, &mut update);
            update.nodes.iter().any(|(_, node)| node.supports_action(Action::ScrollDown))
        };
        frame();
        assert!(frame(), "a reader stops at the last line that shows");
    }

    #[test]
    fn a_page_that_moves_itself_brings_what_is_asked_of_it() {
        let ctx = Context::default();
        ctx.enable_accesskit();
        let view = Rect::from_min_size(pos2(0.0, 100.0), vec2(400.0, 400.0));
        let mut up = 0.0;
        let mut frame = |events: Vec<ActionRequest>| {
            let events = events.into_iter().map(Event::AccessKitActionRequest).collect();
            let output = ctx.run_ui(RawInput { events, ..RawInput::default() }, |ui| {
                ui.scope(|ui| {
                    up += moves(ui, view.height());
                    super::pages(ui, view, true, true);
                    for (name, top, tall) in
                        [("tall", -600.0, 390.0), ("above", 40.0, 40.0), ("here", 300.0, 40.0), ("below", 700.0, 900.0)]
                    {
                        let place = Rect::from_min_size(pos2(20.0, top + up), vec2(90.0, tall));
                        crate::sheet::part(ui, Id::unique(name), view).put(place, Button::new(name));
                    }
                });
            });
            let mut update = output.platform_output.accesskit_update.clone().expect("nothing is said");
            output.drop_without_applying_deltas();
            let heard = heard(&ctx, &mut update);
            let named = |name| update.nodes.iter().find(|(_, node)| node.label() == Some(name)).expect("it is gone").0;
            (heard, [named("tall"), named("above"), named("here"), named("below")], up)
        };
        let (heard, [tall, above, here, below], _) = frame(Vec::new());
        assert!(heard.brings(here).is_empty(), "it is there");
        let (heard, _, up) = frame(heard.brings(above));
        assert_eq!(up, 60.0 + EDGE, "all of it shows, beside the edge");
        assert!(heard.brings(above).is_empty());
        let (heard, _, up) = frame(heard.brings(below));
        assert_eq!(up, 100.0 - 700.0 + EDGE, "it begins at the top of the page");
        assert!(heard.brings(below).is_empty(), "it never fits");
        let (_, _, up) = frame(heard.brings(tall));
        assert_eq!(up, 100.0 + 600.0 + EDGE, "it fits with no room beside it, and begins at the top of the page");
    }

    /// What Android finds under a finger there: the last one that has it, and what is in that one before itself.
    fn finds(update: &TreeUpdate, id: NodeId, at: Pos2) -> Option<String> {
        let (_, node) = update.nodes.iter().find(|(one, _)| *one == id)?;
        if node.is_hidden() {
            return None;
        }
        let inner = node.children().iter().rev().find_map(|child| finds(update, *child, at));
        inner.or_else(|| {
            let is_there = bounds(node).is_some_and(|place| place.contains(at));
            is_there.then(|| node.label().map(str::to_owned)).flatten()
        })
    }

    /// Shows it as a sheet, over what closes it (`menu::docked`).
    fn darkens(ctx: &Context, sheet: Popup<'_>, inside: impl FnOnce(&mut Ui)) {
        let under = Area::new(Id::unique("under")).order(Order::Foreground).fixed_pos(UNDER.0.min);
        if sheet.is_open() {
            let under = under.show(ctx, |ui| ui.allocate_rect(UNDER.0, Sense::click_and_drag()));
            let sheet = sheet.show(inside).expect("it is open");
            ctx.set_sublayer(under.response.layer_id, sheet.response.layer_id);
        }
    }

    #[test]
    fn a_sheet_is_over_what_closes_it_and_the_page_is_behind() {
        let ctx = Context::default();
        ctx.enable_accesskit();
        let mut time = 0.0;
        let mut frame = |is_open: bool| {
            time += 0.1;
            let input = RawInput { screen_rect: Some(UNDER.0), time: Some(time), ..RawInput::default() };
            let mut output = ctx.run_ui(input, |ui| {
                ui.allocate_rect(UNDER.0, Sense::click());
                let page = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 300.0));
                ui.scope_builder(UiBuilder::new().max_rect(page), |ui| {
                    ScrollArea::vertical().auto_shrink(false).animated(false).show(ui, |ui| {
                        let button = ui.button("Opens");
                        (0..40).for_each(|line| drop(ui.button(format!("line {line}"))));
                        let popup = Popup::from_response(&button).open(is_open).at_position(pos2(0.0, 400.0));
                        darkens(&ctx, popup, |ui| {
                            ui.allocate_response(vec2(40.0, 9.0), Sense::drag());
                            let lines = ui.available_rect_before_wrap();
                            (0..3).for_each(|one| drop(ui.button(format!("in {one}"))));
                            // What led to them, over the same place.
                            let mut unseen = ui.new_child(UiBuilder::new().max_rect(lines));
                            unseen.set_clip_rect(Rect::NOTHING);
                            (0..3).for_each(|one| drop(unseen.button(format!("was {one}"))));
                            let mut further = unseen.new_child(UiBuilder::new().max_rect(ui.max_rect()));
                            further.set_clip_rect(ui.clip_rect());
                            further.put(
                                Rect::from_min_size(lines.min + vec2(90.0, 0.0), vec2(60.0, 20.0)),
                                Button::new("led to"),
                            );
                        });
                    });
                });
            });
            let mut update = output.platform_output.accesskit_update.take().expect("nothing is said");
            output.drop_without_applying_deltas();
            let heard = heard(&ctx, &mut update);
            (update, heard)
        };
        let root = egui::accesskit_root_id().accesskit_id();
        // A layer is only measured in its first pass.
        let (update, _) = [false, false].map(&mut frame).into_iter().next_back().unwrap();
        let named = |update: &TreeUpdate, name: &str| {
            let one = update.nodes.iter().find(|(_, node)| node.label() == Some(name));
            one.map(|(id, node)| (*id, bounds(node).unwrap()))
        };
        assert_eq!(named(&update, UNDER.1), None, "the window itself closes nothing");
        let (line, at) = named(&update, "line 2").unwrap();
        assert_eq!(finds(&update, root, at.center()).as_deref(), Some("line 2"));

        let (update, heard) = [true, true, true].map(&mut frame).into_iter().next_back().unwrap();
        assert_eq!(update.nodes.iter().filter(|(_, node)| node.label() == Some(UNDER.1)).count(), 1);
        for name in ["in 0", "in 2", "led to"] {
            let (id, at) = named(&update, name).unwrap();
            assert_eq!(finds(&update, root, at.center()).as_deref(), Some(name));
            assert_eq!(heard.at(at, 1.0), Some(id), "it has a place of its own, and not one in the page");
            assert!(heard.brings(id).is_empty(), "the page stays where it is");
        }
        assert_eq!(finds(&update, root, at.center()).as_deref(), Some(UNDER.1));
        assert_eq!(heard.shows(line), None, "it is behind");
        let mut were = update.nodes.iter().filter(|(_, node)| node.label().is_some_and(|name| name.starts_with("was")));
        assert!(were.all(|(_, node)| node.is_hidden()), "what is no longer there is read");
        let is_grip = |node: &Node| {
            node.role() == Role::Unknown && node.children().is_empty() && !node.supports_action(Action::Click)
        };
        let mut grips = update.nodes.iter().filter(|(_, node)| is_grip(node)).peekable();
        assert!(grips.peek().is_some() && grips.all(|(_, node)| node.is_hidden()), "a grip is read");
        let (update, heard) = frame(false);
        assert!(named(&update, "line 2").is_some() && heard.shows(line).is_some(), "it is back");
    }

    #[test]
    fn nothing_behind_a_question_or_the_sheet_of_one_is_found() {
        let ctx = Context::default();
        ctx.enable_accesskit();
        let mut time = 0.0;
        let mut frame = |asks: bool, is_open: bool| {
            time += 0.1;
            let input = RawInput { screen_rect: Some(UNDER.0), time: Some(time), ..RawInput::default() };
            let mut output = ctx.run_ui(input, |ui| {
                (0..20).for_each(|line| drop(ui.button(format!("line {line}"))));
                if asks {
                    Modal::new(Id::unique("asks")).show(ui, |ui| {
                        let button = ui.button("Yes");
                        let popup = Popup::from_response(&button).open(is_open).at_position(pos2(0.0, 500.0));
                        darkens(&ctx, popup, |ui| drop(ui.button("in it")));
                    });
                }
            });
            let mut update = output.platform_output.accesskit_update.take().expect("nothing is said");
            output.drop_without_applying_deltas();
            let heard = heard(&ctx, &mut update);
            (update, heard)
        };
        let root = egui::accesskit_root_id().accesskit_id();
        let place = |update: &TreeUpdate, name: &str| {
            let one = update.nodes.iter().find(|(_, node)| node.label() == Some(name));
            one.map(|(id, node)| (*id, bounds(node).unwrap().center())).expect("it is not there")
        };
        let mut last = |asks, is_open| (0..3).map(|_| frame(asks, is_open)).last().unwrap();
        let (update, _) = last(false, false);
        let (line, at) = place(&update, "line 2");
        assert_eq!(finds(&update, root, at).as_deref(), Some("line 2"));

        let (update, heard) = last(true, false);
        assert_eq!((finds(&update, root, at), heard.shows(line)), (None, None), "it is behind");
        assert_eq!(finds(&update, root, place(&update, "Yes").1).as_deref(), Some("Yes"));

        let (update, _) = last(true, true);
        assert_eq!(finds(&update, root, at).as_deref(), Some(UNDER.1));
        for (name, found) in [("Yes", UNDER.1), ("in it", "in it")] {
            assert_eq!(finds(&update, root, place(&update, name).1).as_deref(), Some(found));
        }
        let (update, heard) = last(false, false);
        assert!(heard.shows(line).is_some() && finds(&update, root, at).is_some(), "it is back");
    }

    #[test]
    fn a_thing_is_named_once_with_what_it_does() {
        let named = |role, name: &str, about: &str| {
            let mut node = Node::new(role);
            if role == Role::Label {
                node.set_value(name)
            } else {
                node.set_label(name)
            }
            node.set_description(about);
            names(&mut node, false);
            let said = if role == Role::Label { node.value() } else { node.label() };
            said.unwrap_or_default().to_string()
        };
        assert_eq!(named(Role::Button, "Send", "Send"), "Send");
        assert_eq!(named(Role::Button, "Send", "Enter does it"), "Send, Enter does it");
        assert_eq!(named(Role::Button, "Copy the path", "the path"), "Copy the path");
        assert_eq!(named(Role::Button, "site", "site\n/work/site"), "site, /work/site");
        assert_eq!(named(Role::Button, "High", "High. It thinks longer"), "High, It thinks longer");
        assert_eq!(named(Role::Button, "Files", "Open Files"), "Open Files");
        assert_eq!(named(Role::Button, "", "Send"), "Send");
        assert_eq!(named(Role::Label, "3 h", "Since noon"), "3 h, Since noon");

        let mut field = Node::new(Role::TextInput);
        field.set_label("Name");
        field.set_description("How others see it");
        let mut written = field.clone();
        names(&mut field, true);
        assert_eq!(field.label(), Some("Name, How others see it"));
        written.set_value("Ada");
        names(&mut written, true);
        assert_eq!((written.label(), written.value()), (None, Some("Ada")), "its name hides what is in it");

        let mut slider = Node::new(Role::Slider);
        slider.set_label("Turns");
        slider.set_value("Monday: 3");
        let mut held = slider.clone();
        names(&mut slider, false);
        assert_eq!((slider.label(), slider.live()), (Some("Turns, Monday: 3"), None), "it speaks by itself");
        names(&mut held, true);
        assert_eq!((held.label(), held.live()), (Some("Turns, Monday: 3"), Some(Live::Polite)));
    }

    #[test]
    fn what_is_drawn_apart_is_in_the_page_that_it_stands_in() {
        let ctx = Context::default();
        ctx.enable_accesskit();
        let mut around = None;
        let output = ctx.run_ui(RawInput::default(), |ui| {
            ui.scope(|ui| {
                around = Some(ui.unique_id().accesskit_id());
                let shown = ui.max_rect();
                drop(crate::sheet::part(ui, Id::unique("apart"), shown).button("Copy"));
            });
        });
        let update = output.platform_output.accesskit_update.clone().expect("nothing is said");
        output.drop_without_applying_deltas();
        let over = |id: NodeId| update.nodes.iter().find(|(_, node)| node.children().contains(&id)).map(|(id, _)| *id);
        let (button, _) = update.nodes.iter().find(|(_, node)| node.role() == Role::Button).expect("it is not there");
        let mut all = std::iter::successors(over(*button), |id| over(*id));
        assert!(all.any(|id| Some(id) == around), "it is beside the page");
    }
}
