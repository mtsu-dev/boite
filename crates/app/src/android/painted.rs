//! What is painted in the window and is no widget: a title, a number on a button, a line of a card. A reader of the screen
//! has it from here, so that no page has to say again what it shows.

use super::{Heard, Known, Place, is_field};
use egui::{
    Context, Id, LayerId, Rect, Shape,
    accesskit::{self, Node, NodeId, Role, TreeUpdate},
};
use std::collections::{HashMap, HashSet};

/// The part of the window from which a thing that is pressed is a place with others in it.
const LARGE: f32 = 0.25;
/// How far apart two texts of one line are that are read as one.
const APART: f32 = 24.0;
/// What is left out by less than this shows.
const OFF: f32 = 1.0;

pub struct Painted {
    text: String,
    all: Rect,
    /// What it is painted in, which hides the rest.
    clip: Rect,
    layer: LayerId,
}

/// What the text says, without the icons, which are letters of a font of ours.
fn said(text: &str) -> Option<String> {
    let text = text.replace(|one: char| ('\u{e000}'..='\u{f8ff}').contains(&one), " ");
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    text.contains(char::is_alphanumeric).then_some(text)
}

fn texts(shape: &Shape, found: &mut impl FnMut(&str, Rect)) {
    match shape {
        Shape::Vec(all) => all.iter().for_each(|one| texts(one, found)),
        Shape::Text(text) if text.opacity_factor > 0.0 => {
            found(text.galley.text(), text.galley.rect.translate(text.pos.to_vec2()));
        }
        _ => {}
    }
}

impl Painted {
    /// The texts of this pass, while what is painted in it is still there.
    pub fn all(ctx: &Context) -> Vec<Self> {
        let layers: Vec<_> = ctx.memory(|memory| memory.layer_ids().collect());
        let mut painted = Vec::new();
        ctx.graphics(|graphics| {
            for layer in layers {
                for one in graphics.get(layer).into_iter().flat_map(|list| list.all_entries()) {
                    texts(&one.shape, &mut |text, all| {
                        if let Some(text) = said(text) {
                            painted.push(Self { text, all, clip: one.clip_rect, layer });
                        }
                    });
                }
            }
        });
        painted
    }
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|one: char| !one.is_alphanumeric()).filter(|word| !word.is_empty())
}

/// Whether all of this is said of it already.
fn has(node: &Node, text: &str) -> bool {
    let all = [node.label(), node.value(), node.description(), node.placeholder()];
    let (all, text) = (all.into_iter().flatten().collect::<Vec<_>>().join("\n").to_lowercase(), text.to_lowercase());
    let told: HashSet<_> = words(&all).collect();
    all.contains(&text) || words(&text).all(|word| told.contains(word))
}

const fn holds(role: Role) -> bool {
    matches!(role, Role::GenericContainer | Role::ScrollView)
}

/// One whose name was given with care, whatever is painted there.
const fn is_told(role: Role) -> bool {
    is_field(role) || matches!(role, Role::Label | Role::Image | Role::Slider | Role::ProgressIndicator)
}

/// How far the second begins after the first ends, when both are on one line.
fn apart(one: Rect, other: Rect) -> Option<f32> {
    let is_beside = one.y_range().contains(other.center().y) || other.y_range().contains(one.center().y);
    is_beside.then(|| other.left() - one.right())
}

/// Whether a person reads the first of them before the other.
fn is_before(one: Rect, other: Rect) -> bool {
    if apart(one, other).is_some() { one.left() < other.left() } else { one.center().y < other.center().y }
}

/// How large the window is, what egui knows of the things in it, and which of them nobody reaches.
pub type Around<'a> = (Rect, &'a Known<'a>, &'a HashSet<NodeId>);

impl Heard {
    /// Has what is painted on a thing be in its name, and what is painted beside them be a text of its own, in its place
    /// among them. What the thing or another one there says already is left.
    pub(super) fn paints(&mut self, update: &mut TreeUpdate, (window, known, behind): Around, painted: &[Painted]) {
        let nodes = &mut update.nodes;
        let is_there =
            |id: NodeId| !std::iter::successors(Some(&id), |id| self.holds.get(id)).any(|id| behind.contains(id));
        let seen = nodes.iter().enumerate().filter(|(_, (id, node))| !node.is_hidden() && is_there(*id));
        let mut there: Vec<_> = seen
            .filter_map(|(nth, (id, _))| known.get(id).map(|one| (nth, one.layer_id, one.rect)))
            .filter(|(.., all)| all.is_finite() && all.is_positive())
            .collect();
        // The smallest thing that something is painted on is the one it is for.
        there.sort_by(|(.., one), (.., other)| one.area().total_cmp(&other.area()));
        // A page can paint past what it says it takes: all of it is in the part of the window that is over the others there.
        let mut outer: HashMap<LayerId, usize> = HashMap::new();
        for (nth, (id, node)) in nodes.iter().enumerate().filter(|(_, (id, _))| is_there(*id)) {
            let on = |id: &NodeId| known.get(id).map(|one| one.layer_id);
            if let Some(layer) = on(id).filter(|_| holds(node.role()))
                && self.holds.get(id).and_then(on) != Some(layer)
            {
                outer.entry(layer).or_insert(nth);
            }
        }
        let mut places: HashMap<NodeId, Rect> = there.iter().map(|(nth, _, all)| (nodes[*nth].0, *all)).collect();
        // The texts that were added, by the layer they are in.
        let mut added: Vec<(usize, LayerId, Rect)> = Vec::new();
        let mut names = HashSet::new();
        for Painted { text, all, clip, layer } in painted {
            let on = |(_, on, one): &&(usize, LayerId, Rect)| on == layer && one.contains(all.center());
            let under: Vec<_> = there.iter().filter(on).map(|(nth, _, all)| (*nth, *all)).collect();
            let mut told = under.iter().map(|(nth, _)| nth).chain(added.iter().filter(on).map(|(nth, ..)| nth));
            if told.any(|nth| has(&nodes[*nth].1, text)) {
                continue;
            }
            let role = |nth: usize| nodes[nth].1.role();
            let is_thing = |(nth, one): &&(usize, Rect)| !holds(role(*nth)) && one.area() < window.area() * LARGE;
            if let Some((nth, _)) = under.iter().take_while(|(nth, _)| !holds(role(*nth))).find(is_thing) {
                let node = &mut nodes[*nth].1;
                if !is_told(node.role()) {
                    let name = node.label().filter(|name| !name.is_empty());
                    let both = name.map_or_else(|| text.clone(), |name| format!("{name}, {text}"));
                    node.set_label(both);
                }
                continue;
            }
            // What a page shows is smaller than all that is in it, which is in there.
            let deep = |nth: &usize| std::iter::successors(Some(&nodes[*nth].0), |id| self.holds.get(id)).count();
            let around = under.iter().map(|(nth, _)| *nth).filter(|nth| holds(role(*nth)));
            let Some(over) = around.max_by_key(deep).or_else(|| outer.get(layer).copied()) else { continue };
            let parent = nodes[over].0;
            // What is out of sight is there if its page can bring it. Anything else that hides it has folded it away.
            let page = std::iter::successors(Some(&parent), |id| self.holds.get(id)).find_map(|id| self.pages.get(id));
            if !all.intersect(*clip).is_positive()
                && !page.is_some_and(|page| clip.expand(OFF).contains_rect(page.seen))
            {
                continue;
            }
            // Two in a row are read at once.
            if let Some((nth, _, before)) = added.last_mut()
                && self.holds.get(&nodes[*nth].0) == Some(&parent)
                && apart(*before, *all).is_some_and(|by| (0.0..=APART).contains(&by))
            {
                *before = before.union(*all);
                let (id, node) = &mut nodes[*nth];
                node.set_value(format!("{}, {text}", node.value().unwrap_or_default()));
                places.insert(*id, *before);
                if let Some(place) = self.places.iter_mut().find(|place| place.id == *id) {
                    (place.all, place.told) = (*before, *before);
                    place.shows = place.shows.union(all.intersect(*clip));
                }
                continue;
            }
            // It is the same one in the next frame, also when it counts or its page moved.
            let kind: String = text.chars().filter(|one| !one.is_numeric()).collect();
            let named = |nth: usize| Id::unique(("painted", parent.0, &kind, nth)).accesskit_id();
            let Some(id) = (0..).map(named).find(|id| names.insert(*id)) else { continue };
            let mut inside = nodes[over].1.children().to_vec();
            let is_after = |id: &NodeId| places.get(id).is_some_and(|one| is_before(*all, *one));
            inside.insert(inside.iter().position(is_after).unwrap_or(inside.len()), id);
            nodes[over].1.set_children(inside);
            let mut node = Node::new(Role::Label);
            node.set_value(text.clone());
            added.push((nodes.len(), *layer, *all));
            nodes.push((id, node));
            places.insert(id, *all);
            self.holds.insert(id, parent);
            self.places.push(Place { id, all: *all, shows: all.intersect(*clip), told: *all });
        }
        for (nth, _, all) in added {
            let [x0, y0, x1, y1] = [all.left(), all.top(), all.right(), all.bottom()].map(f64::from);
            nodes[nth].1.set_bounds(accesskit::Rect { x0, y0, x1, y1 });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::tests::{UNDER, layers},
        *,
    };
    use egui::{Color32, FontId, RawInput, ScrollArea, Sense, Ui, ViewportId, accesskit::Action, pos2, vec2};

    /// What a reader finds in what this paints, in the order that it is said to be in.
    fn found(ctx: &Context, mut paints: impl FnMut(&mut Ui)) -> (TreeUpdate, Heard) {
        ctx.enable_accesskit();
        let mut painted = Vec::new();
        let input = RawInput { screen_rect: Some(UNDER.0), ..RawInput::default() };
        let mut output = ctx.run_ui(input, |ui| {
            paints(ui);
            painted = Painted::all(ui.ctx());
        });
        let mut update = output.platform_output.accesskit_update.take().expect("nothing is said");
        output.drop_without_applying_deltas();
        let (layers, asks) = layers(ctx);
        let heard = ctx.viewport_for(ViewportId::ROOT, |viewport| {
            Heard::of(&mut update, &viewport.prev_pass.widgets, (&layers, asks), UNDER, &painted)
        });
        (update, heard)
    }

    fn reads(update: &TreeUpdate, id: NodeId, all: &mut Vec<String>) {
        let Some((_, node)) = update.nodes.iter().find(|(one, _)| *one == id) else { return };
        let is_text = node.role() == Role::Label;
        all.extend(if is_text { node.value() } else { node.label() }.map(str::to_owned));
        node.children().iter().for_each(|child| reads(update, *child, all));
    }

    fn read(update: &TreeUpdate) -> Vec<String> {
        let mut all = Vec::new();
        reads(update, egui::accesskit_root_id().accesskit_id(), &mut all);
        all
    }

    fn writes(ui: &Ui, at: [f32; 2], text: &str) {
        let text = ui.painter().layout_no_wrap(text.into(), FontId::default(), Color32::WHITE);
        ui.painter().galley(at.into(), text, Color32::WHITE);
    }

    #[test]
    fn what_is_painted_is_read_in_its_place_and_once() {
        let (update, _) = found(&Context::default(), |ui| {
            let button = |ui: &mut Ui, top: f32, name: &str| {
                let place = Rect::from_min_size(pos2(10.0, top), vec2(200.0, 30.0));
                let pressed = ui.interact(place, Id::unique(name), Sense::click());
                pressed.widget_info(|| egui::WidgetInfo::labeled(Role::Button, true, name));
            };
            button(ui, 50.0, "Fix the login");
            button(ui, 150.0, "Send");
            writes(ui, [20.0, 55.0], "Fix the login");
            writes(ui, [150.0, 55.0], "\u{e000} 3 h");
            writes(ui, [20.0, 155.0], "\u{e001}");
            writes(ui, [10.0, 100.0], "Later");
            writes(ui, [70.0, 100.0], "2");
            writes(ui, [10.0, 10.0], "Today");
        });
        assert_eq!(read(&update), ["Today", "Fix the login, 3 h", "Later, 2", "Send"]);
    }

    #[test]
    fn a_text_out_of_sight_comes_into_view_and_what_is_folded_is_not_there() {
        let ctx = Context::default();
        let mut events = Vec::new();
        let mut at = 0.0;
        let mut frame = |events: Vec<egui::Event>| {
            ctx.input_mut(|input| input.events.clear());
            let mut events = Some(events);
            found(&ctx, |ui| {
                if let Some(events) = events.take() {
                    ui.input_mut(|input| input.events.extend(events));
                }
                let page = ScrollArea::vertical().auto_shrink(false).animated(false).show(ui, |ui| {
                    for nth in 0..40 {
                        let (_, line) = ui.allocate_space(vec2(300.0, 40.0));
                        writes(ui, line.min.into(), &format!("line {}", ["a", "b"][nth % 2].repeat(nth + 1)));
                    }
                    let folded = ui.painter().with_clip_rect(Rect::from_min_size(ui.min_rect().min, vec2(300.0, 0.0)));
                    folded.text(ui.min_rect().min, egui::Align2::LEFT_TOP, "folded", FontId::default(), Color32::WHITE);
                });
                at = page.state.clamped_offset().y;
            })
        };
        let _ = frame(Vec::new());
        let (update, heard) = frame(std::mem::take(&mut events));
        let all = read(&update);
        assert!(!all.iter().any(|one| one.contains("folded")), "{all:?}");
        let last = format!("line {}", "b".repeat(40));
        let far = update.nodes.iter().find(|(_, node)| node.value() == Some(&last)).expect("it is not there").0;
        assert!(heard.shows(far).is_none());
        let asked: Vec<_> = heard.brings(far).into_iter().map(egui::Event::AccessKitActionRequest).collect();
        assert!(
            asked
                .iter()
                .all(|one| matches!(one, egui::Event::AccessKitActionRequest(one) if one.action == Action::ScrollDown))
        );
        let _ = frame(asked);
        let (_, heard) = frame(Vec::new());
        assert!(heard.shows(far).is_some(), "it stays out of sight at {at}");
    }
}
