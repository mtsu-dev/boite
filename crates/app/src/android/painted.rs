//! What is painted in the window and is no widget: a title, a number on a button, a line of a card. A reader of the screen
//! has it from here, so that no page has to say again what it shows.

use super::{Heard, Known, Page, Place, is_field};
use egui::{
    Context, Id, LayerId, Rangef, Rect, Shape,
    accesskit::{self, Action, Node, NodeId, Role, TreeUpdate},
};
use std::collections::{HashMap, HashSet};

/// The part of the window from which a thing that is pressed is a place with others in it.
const LARGE: f32 = 0.25;
/// How far apart two texts of one line are that are read as one.
const APART: f32 = 24.0;
/// How far down a line the number of it is, of its own height.
const FIRST: f32 = 1.5;
/// How far from the edge of a page what is in it can be cut.
const MARGIN: f32 = 8.0;

pub struct Painted {
    text: String,
    all: Rect,
    /// What it is painted in, which hides the rest.
    clip: Rect,
    layer: LayerId,
}

/// What the text says, without the icons, which are letters of a font of ours. A dot between two others says nothing, and
/// a large letter alone stands for a picture.
fn said(text: &str) -> Option<String> {
    let text = text.replace(|one: char| ('\u{e000}'..='\u{f8ff}').contains(&one), " ");
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ").trim_end_matches(',').to_owned();
    let speaks =
        |one: char| one.is_alphanumeric() || matches!(one, '\u{2600}'..='\u{27bf}' | '\u{1f000}'..='\u{1ffff}');
    let is_picture = text.chars().next().is_some_and(char::is_uppercase) && text.chars().nth(1).is_none();
    (text.contains(speaks) && !is_picture).then_some(text)
}

fn texts(shape: &Shape, found: &mut impl FnMut(&str, Rect)) {
    match shape {
        Shape::Vec(all) => all.iter().for_each(|one| texts(one, found)),
        Shape::Text(text) if text.opacity_factor > 0.0 => {
            // Two parts of a line with room between them are not one word.
            let job = &text.galley.job;
            let parts = job.sections.iter().filter_map(|one| {
                let part = job.text.get(one.byte_range.start.0..one.byte_range.end.0)?;
                Some([if one.leading_space > 0.0 { " " } else { "" }, part].concat())
            });
            found(&parts.collect::<String>(), text.galley.rect.translate(text.pos.to_vec2()));
        }
        _ => {}
    }
}

impl Painted {
    /// The texts of this pass, while what is painted in it is still there. What a pointer alone brings, on a layer that is
    /// no area, is not among them.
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

/// Whether this is said there already: as it is, or each of its words when it has several.
fn is_in(text: &str, all: &str) -> bool {
    // One that was cut ends in a sign of its own.
    let text = text.strip_suffix('\u{2026}').unwrap_or(text);
    // A count that has no room for all of it is in the name.
    let least = text.strip_suffix('+').and_then(|least| least.parse::<u32>().ok());
    if least.is_some_and(|least| words(all).filter_map(|word| word.parse().ok()).any(|count: u32| count > least)) {
        return true;
    }
    // The first letters of a name are its picture.
    let is_picture = !text.is_empty() && text.chars().all(char::is_uppercase);
    let (text, all) = (text.to_lowercase(), all.to_lowercase());
    let ends = |rest: Option<char>| !rest.is_some_and(char::is_alphanumeric);
    let mut found = all.match_indices(&text);
    found.any(|(at, _)| ends(all[..at].chars().next_back()) && ends(all[at + text.len()..].chars().next())) || {
        let told: HashSet<_> = words(&all).collect();
        let first: String = words(&all).take(2).filter_map(|word| word.chars().next()).collect();
        is_picture && first == text || words(&text).nth(1).is_some() && words(&text).all(|word| told.contains(word))
    }
}

fn has(node: &Node, text: &str) -> bool {
    let all = [node.label(), node.value(), node.description(), node.placeholder()];
    all.into_iter().flatten().any(|all| !all.is_empty() && is_in(text, all))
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

/// One that egui knows, where it is and what shows of it.
struct There {
    nth: usize,
    layer: LayerId,
    all: Rect,
    seen: Rect,
}

/// A text beside the things there, which is said by itself.
struct Beside {
    over: usize,
    layer: LayerId,
    text: String,
    all: Rect,
    seen: Rect,
}

/// How large the window is, what egui knows of the things in it, and which of them nobody reaches.
pub type Around<'a> = (Rect, &'a Known<'a>, &'a HashSet<NodeId>);

impl Heard {
    /// This one and all that it is in.
    fn over(&self, id: NodeId) -> impl Iterator<Item = NodeId> {
        std::iter::successors(Some(id), |id| self.holds.get(id).copied())
    }

    /// Where each thing is, and what of it shows. One that says no size, as a part of a page in which all has its place
    /// already, is as large as what is in it.
    fn sizes(&self, known: &Known) -> HashMap<NodeId, [Rect; 2]> {
        let is_there = |rect: Rect| rect.is_finite() && rect.is_positive();
        let mut sizes: HashMap<_, _> = known.iter().map(|(id, one)| (*id, [one.rect, one.interact_rect])).collect();
        for (id, one) in known.iter().filter(|(_, one)| is_there(one.rect)) {
            let bare =
                |id: &NodeId| known.get(id).is_some_and(|over| !is_there(over.rect) && over.layer_id == one.layer_id);
            for over in self.over(*id).skip(1).take_while(bare) {
                let size = sizes.entry(over).or_insert([Rect::NOTHING; 2]);
                for (size, one) in size.iter_mut().zip([one.rect, one.interact_rect]) {
                    let before = if is_there(*size) { *size } else { Rect::NOTHING };
                    *size = if is_there(one) { before.union(one) } else { before };
                }
            }
        }
        sizes
    }

    /// Has what is painted on a thing be in its name, and what is painted beside them be a text of its own, in its place
    /// among them. What the thing or another one there says already is left.
    pub(super) fn paints(&mut self, update: &mut TreeUpdate, around: Around, painted: &[Painted]) {
        let (nodes, known) = (&mut update.nodes, around.1);
        let sizes = self.sizes(known);
        let beside = self.beside(nodes, around, (painted, &sizes));
        let mut places: HashMap<NodeId, Rect> = sizes.into_iter().map(|(id, [all, _])| (id, all)).collect();
        places.extend(self.pages.iter().map(|(id, page)| (*id, page.seen)));
        let is_shown = |(_, (id, node)): &(usize, &(NodeId, Node))| {
            !node.is_hidden() && known.get(id).is_some_and(|one| one.interact_rect.is_positive())
        };
        let shown = nodes.iter().enumerate().filter(is_shown).map(|(nth, (id, node))| (nth, node.role(), known[id]));
        let lines: Vec<_> = shown.filter(|(_, role, _)| *role == Role::Label || is_field(*role)).collect();
        let mut names = HashSet::new();
        for Beside { over, layer, text, all, seen } in beside {
            // The number of a line is read with it, wherever the page has each of them. A field has all its lines.
            let next = lines.iter().find(|(_, role, one)| {
                // Those of a diff stay where they are as it is scrolled across, and those of a field go with it.
                let left = if is_field(*role) { one.rect.left() } else { one.interact_rect.left() };
                let first = one.rect.with_min_x(left);
                one.layer_id == layer
                    && (is_field(*role) || all.center().y < first.top() + all.height() * FIRST)
                    && apart(all, first).is_some_and(|by| (0.0..=APART).contains(&by))
            });
            match next {
                Some((nth, Role::Label, _)) => {
                    let line = &mut nodes[*nth].1;
                    let said = line.value().filter(|said| !said.is_empty());
                    let both = said.map_or_else(|| text.clone(), |said| format!("{text}, {said}"));
                    line.set_value(both);
                    continue;
                }
                // Those of a file that is written in say nothing of what is in it.
                Some(_) if text.chars().all(char::is_numeric) => continue,
                _ => {}
            }
            let parent = nodes[over].0;
            let mut inside = nodes[over].1.children().to_vec();
            let is_after = |id: &NodeId| places.get(id).is_some_and(|one| one.is_positive() && is_before(all, *one));
            let at = inside.iter().position(is_after).unwrap_or(inside.len());
            // It is the same one in the next frame, also when it counts, or when its page moved and others left it.
            let next = inside[at..].iter().find(|id| known.contains_key(id)).map(|id| id.0);
            let kind = if text.starts_with(char::is_numeric) { "" } else { &text };
            let kind: String = kind.chars().filter(|one| !one.is_numeric()).collect();
            let named = |nth: usize| Id::unique(("painted", parent.0, next, &kind, nth)).accesskit_id();
            let Some(id) = (0..).map(named).find(|id| names.insert(*id)) else { continue };
            inside.insert(at, id);
            nodes[over].1.set_children(inside);
            let mut node = Node::new(Role::Label);
            node.set_value(text);
            let [x0, y0, x1, y1] = [all.left(), all.top(), all.right(), all.bottom()].map(f64::from);
            node.set_bounds(accesskit::Rect { x0, y0, x1, y1 });
            nodes.push((id, node));
            places.insert(id, all);
            self.holds.insert(id, parent);
            self.places.push(Place { id, all, shows: seen, told: all });
        }
    }

    /// Gives each thing what is painted on it, and says what is left.
    fn beside(
        &self,
        nodes: &mut [(NodeId, Node)],
        (window, known, behind): Around,
        (painted, sizes): (&[Painted], &HashMap<NodeId, [Rect; 2]>),
    ) -> Vec<Beside> {
        let mut there = Vec::new();
        // A page can paint past what it says it takes: that is in the part of the window that is over the others there.
        let mut outer: HashMap<LayerId, usize> = HashMap::new();
        for (nth, (id, node)) in nodes.iter().enumerate() {
            let Some(one) = known.get(id).filter(|_| !node.is_hidden()) else { continue };
            if self.over(*id).any(|id| behind.contains(&id)) {
                continue;
            }
            let layer = one.layer_id;
            // One that moves itself, as a conversation, is where it says, and egui knows of nothing in it.
            let itself = self.pages.get(id).filter(|page| page.turns.is_none());
            let [all, seen] = itself.map_or(sizes[id], |page| [page.seen; 2]);
            let is_in_it =
                self.holds.get(id).and_then(|over| known.get(over)).is_some_and(|over| over.layer_id == layer);
            if holds(node.role()) && !is_in_it {
                outer.entry(layer).or_insert(nth);
            }
            if all.is_finite() && all.is_positive() {
                there.push(There { nth, layer, all, seen });
            }
        }
        // The smallest thing that something is painted on is the one it is for.
        let size = |one: &There| (one.all.area(), holds(nodes[one.nth].1.role()));
        there.sort_by(|one, other| {
            let ((one, holds), (other, held)) = (size(one), size(other));
            one.total_cmp(&other).then(holds.cmp(&held))
        });
        // A sign on a button says no more than the button does.
        let is_said = |one: &&There| {
            let (_, node) = &nodes[one.nth];
            let text = node.value().filter(|text| !text.is_empty() && !node.supports_action(Action::Click));
            let is_under = |under: &There| {
                let (_, under_it) = &nodes[under.nth];
                under.layer == one.layer
                    && under_it.role() == Role::Button
                    && under.all.contains_rect(one.all)
                    && text.is_some_and(|text| has(under_it, text))
            };
            node.role() == Role::Label && there.iter().any(is_under)
        };
        let signs: Vec<_> = there.iter().filter(is_said).map(|one| one.nth).collect();
        signs.into_iter().for_each(|nth| nodes[nth].1.set_hidden());
        // The last message has a name of its own while the keyboard is there, over all that is in it.
        let names_others = |one: &&There| {
            nodes[one.nth].1.role() == Role::Label
                && there.iter().any(|other| {
                    other.nth != one.nth
                        && other.layer == one.layer
                        && one.all.contains_rect(other.all)
                        && one.all != other.all
                })
        };
        let wide: HashSet<_> = there.iter().filter(names_others).map(|one| one.nth).collect();
        let mut beside: Vec<Beside> = Vec::new();
        for Painted { text, all, clip, layer } in painted {
            let seen = all.intersect(*clip);
            // What is out of sight is there if its page can bring it. Anything else that hides it has folded it away.
            let is_its = |id: &NodeId| known.get(id).is_some_and(|one| one.layer_id == *layer);
            // Past an end of its page it comes as the page goes. Past another, as that of a head that stays over the lines
            // of its file, it is hidden for now.
            let is_cut = |page: &Page| {
                let [across, down] = page.goes;
                let is_end = |one: f32, page: f32| (one - page).abs() <= MARGIN;
                let is_by = |goes: bool, text: Rangef, clip: Rangef, page: Rangef| {
                    let is_before = text.max <= clip.min && !is_end(clip.min, page.min);
                    let is_after = text.min >= clip.max && !is_end(clip.max, page.max);
                    // A page that does not go this way leaves the clip as wide as what it is in.
                    let at = if goes { clip } else { clip.intersection(text) };
                    page.contains(at.center()) && !(goes && (is_before || is_after))
                };
                clip.is_positive()
                    && is_by(across, all.x_range(), clip.x_range(), page.seen.x_range())
                    && is_by(down, all.y_range(), clip.y_range(), page.seen.y_range())
            };
            let is_behind = |id: &NodeId| self.over(*id).any(|id| behind.contains(&id));
            let is_one = |(id, page): &(&NodeId, &Page)| is_its(id) && is_cut(page) && !is_behind(id);
            let deep = |id: NodeId| self.over(id).count();
            let pages = || self.pages.iter().filter(is_one).map(|(id, _)| *id);
            let page = if seen.is_positive() { None } else { pages().max_by_key(|id| (deep(*id), *id)) };
            if page.is_none() && !seen.is_positive() {
                continue;
            }
            let is_on = |one: &&There| {
                one.layer == *layer
                    && page.map_or_else(
                        || one.seen.contains(seen.center()),
                        |page| one.all.contains(all.center()) && self.over(nodes[one.nth].0).any(|id| id == page),
                    )
            };
            let under: Vec<_> = there.iter().filter(is_on).collect();
            // One that is taller than its page is no smaller than what holds it.
            let mut roles = under.iter().map(|one| nodes[one.nth].1.role());
            if roles.find(|role| !holds(*role)).is_some_and(is_field) {
                continue;
            }
            let told = beside.iter().filter(|one| one.layer == *layer && one.all.contains(all.center()));
            // What a terminal has on its screen is not what lies over it.
            let is_far = |nth: usize, node: &Node| nth > 0 && node.role() == Role::Terminal;
            let mut unders = under.iter().map(|one| &nodes[one.nth].1).enumerate();
            if unders.any(|(nth, node)| !is_far(nth, node) && has(node, text))
                || told.into_iter().any(|one| is_in(text, &one.text))
            {
                continue;
            }
            let role = |one: &There| nodes[one.nth].1.role();
            let things = under.iter().take_while(|one| !holds(role(one)));
            if let Some(thing) =
                things.into_iter().find(|one| !wide.contains(&one.nth) && one.all.area() < window.area() * LARGE)
            {
                let node = &mut nodes[thing.nth].1;
                if !is_told(node.role()) {
                    let name = node.label().filter(|name| !name.is_empty());
                    // A line can go on after the name.
                    let more = |name: &str| {
                        let rest = text.strip_prefix(name).filter(|rest| !rest.starts_with(char::is_alphanumeric));
                        rest.map_or(&**text, str::trim_start).to_owned()
                    };
                    let both = name.map_or_else(|| text.clone(), |name| format!("{name}, {}", more(name)));
                    node.set_label(both);
                }
                continue;
            }
            // What a page shows is smaller than all that is in it, which is in there.
            let over = under.iter().rev().filter(|one| holds(role(one))).max_by_key(|one| deep(nodes[one.nth].0));
            let over = over.map(|one| one.nth).or_else(|| match page {
                Some(page) => nodes.iter().position(|(id, _)| *id == page),
                None => outer.get(layer).copied(),
            });
            let Some(over) = over else { continue };
            // Two in a row are read at once.
            if let Some(before) = beside.last_mut()
                && before.over == over
                && apart(before.all, *all).is_some_and(|by| (0.0..=APART).contains(&by))
            {
                before.text = format!("{}, {text}", before.text);
                (before.all, before.seen) = (before.all.union(*all), before.seen.union(seen));
                continue;
            }
            beside.push(Beside { over, layer: *layer, text: text.clone(), all: *all, seen });
        }
        beside
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::tests::{UNDER, layers},
        *,
    };
    use egui::{Color32, FontId, RawInput, ScrollArea, Sense, Ui, ViewportId, pos2, vec2};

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
                    // A head stays over the first of them.
                    let head = ui.clip_rect().min.y + 40.0;
                    let mut under = ui.new_child(egui::UiBuilder::new());
                    under.shrink_clip_rect(ui.clip_rect().with_min_y(head));
                    for nth in 0..40 {
                        let (_, line) = ui.allocate_space(vec2(300.0, 40.0));
                        writes(&under, line.min.into(), &format!("line {}", ["a", "b"][nth % 2].repeat(nth + 1)));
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
        assert!(!all.iter().any(|one| one.contains("folded") || one == "line a"), "{all:?}");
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

    #[test]
    fn a_text_out_of_sight_is_in_its_own_page_of_two_narrow_ones() {
        let ctx = Context::default();
        let two = || {
            found(&ctx, |ui| {
                for (name, left) in [("one", 0.0), ("other", 250.0)] {
                    let place = Rect::from_min_size(pos2(left, 0.0), vec2(120.0, 400.0));
                    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(place).id_salt(name));
                    ScrollArea::vertical().auto_shrink(false).show(&mut inner, |ui| {
                        for nth in 0..20 {
                            let (_, line) = ui.allocate_space(vec2(110.0, 40.0));
                            writes(ui, line.min.into(), &format!("{name} {nth}"));
                        }
                    });
                }
            })
        };
        let _ = two();
        let (update, _) = two();
        let lines = |name: &str| (0..20).map(|nth| format!("{name} {nth}")).collect::<Vec<_>>();
        assert_eq!(read(&update), [lines("one"), lines("other")].concat());
    }

    #[test]
    fn a_page_that_moved_keeps_its_texts_from_the_head_and_the_foot() {
        let ctx = Context::default();
        let scrolls = |by: f32| {
            found(&ctx, |ui| {
                let (window, all) = (ui.max_rect(), Id::unique("all"));
                let page = window.shrink2(vec2(0.0, 60.0));
                let part = |ui: &mut Ui, place: Rect, name: &str| {
                    let pressed = ui.interact(place, all.with(name), Sense::click());
                    pressed.widget_info(|| egui::WidgetInfo::labeled(Role::Button, true, name));
                };
                let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(page));
                ScrollArea::vertical().auto_shrink(false).scroll_offset(vec2(0.0, by)).show(&mut inner, |ui| {
                    for nth in 0..40 {
                        let (_, line) = ui.allocate_space(vec2(380.0, 50.0));
                        part(ui, line, &format!("row {nth}"));
                        writes(ui, [line.left() + 5.0, line.top() + 15.0], &format!("row {nth}"));
                        writes(ui, [line.left() + 200.0, line.top() + 15.0], &format!("{nth} h ago"));
                    }
                });
                writes(ui, [10.0, 20.0], "Conversations");
                part(ui, Rect::from_min_size(pos2(200.0, 550.0), vec2(150.0, 40.0)), "Limits");
                // The lines of a menu that another one took the place of.
                ui.painter().with_clip_rect(Rect::NOTHING).text(
                    pos2(210.0, 560.0),
                    egui::Align2::LEFT_TOP,
                    "Gone",
                    FontId::default(),
                    Color32::WHITE,
                );
            })
            .0
        };
        for by in [0.0, 0.0, 330.0, 330.0, 345.0, 360.0] {
            let all = read(&scrolls(by));
            assert_eq!(all[0], "Conversations", "{all:?}");
            assert_eq!(all.last().map(String::as_str), Some("Limits"), "{all:?}");
            assert_eq!(all[1..41], (0..40).map(|nth| format!("row {nth}, {nth} h ago")).collect::<Vec<_>>());
            assert_eq!(all.len(), 42, "{all:?}");
        }
    }

    #[test]
    fn what_is_painted_in_a_page_that_moves_itself_is_in_it() {
        let (update, _) = found(&Context::default(), |ui| {
            let button = |ui: &Ui, top: f32, name: &str| {
                let place = Rect::from_min_size(pos2(10.0, top), vec2(200.0, 30.0));
                let pressed = ui.interact(place, Id::unique(name), Sense::click());
                pressed.widget_info(|| egui::WidgetInfo::labeled(Role::Button, true, name));
            };
            let seen = Rect::from_min_size(pos2(0.0, 50.0), vec2(380.0, 200.0));
            let page = ui.new_child(egui::UiBuilder::new().id_salt("page").max_rect(seen));
            super::super::pages(&page, seen, true, true);
            button(&page, 60.0, "Copy");
            writes(&page, [230.0, 65.0], "3 h");
            writes(&page, [10.0, 100.0], "Echo");
            button(&page, 130.0, "Retry");
            button(ui, 300.0, "Send");
        });
        assert_eq!(read(&update), ["Copy", "3 h", "Echo", "Retry", "Send"]);
    }

    #[test]
    fn the_number_of_a_line_is_read_with_it() {
        let (update, _) = found(&Context::default(), |ui| {
            for nth in 0..3 {
                let top = 50.0 + 20.0 * nth as f32;
                writes(ui, [10.0, top], &format!("{}", 10 + nth));
                writes(ui, [40.0, top], &format!("{}", 11 + nth));
            }
            let inner = ui.new_child(egui::UiBuilder::new().id_salt("lines").max_rect(ui.max_rect()));
            for nth in 0..3 {
                let place = Rect::from_min_size(pos2(70.0, 50.0 + 20.0 * nth as f32), vec2(200.0, 18.0));
                let line = inner.interact(place, Id::unique(("line", nth)), Sense::hover());
                line.widget_info(|| egui::WidgetInfo::labeled(Role::Label, true, format!("let {nth}")));
            }
        });
        assert_eq!(read(&update), ["10, 11, let 0", "11, 12, let 1", "12, 13, let 2"]);
    }

    #[test]
    fn the_numbers_of_a_file_that_is_written_in_are_not_read() {
        // Scrolled across, as where a line is long, its numbers go with it.
        for across in [0.0, 100.0] {
            let (ctx, mut text) = (Context::default(), "one\ntwo\nthree".to_owned());
            let mut file = || {
                found(&ctx, |ui| {
                    let page = ScrollArea::both().auto_shrink(false).scroll_offset(vec2(across, 0.0)).show(ui, |ui| {
                        ui.horizontal_top(|ui| {
                            ui.add_space(32.0);
                            let field = egui::TextEdit::multiline(&mut text).min_size(vec2(0.0, 100.0));
                            ui.add_sized(vec2(2000.0, 100.0), field).rect
                        })
                        .inner
                    });
                    let (field, clip) = (page.inner, page.inner_rect);
                    for nth in 0..3 {
                        let at = field.min + vec2(-22.0, 15.0 * nth as f32);
                        writes(
                            &ui.new_child(egui::UiBuilder::new().max_rect(clip)),
                            at.into(),
                            &format!("{}", nth + 1),
                        );
                    }
                })
            };
            let _ = file();
            let (update, _) = file();
            assert!(update.nodes.iter().any(|(_, node)| is_field(node.role())));
            assert!(update.nodes.iter().all(|(_, node)| node.role() != Role::Label), "{across}: {:?}", read(&update));
        }
    }

    #[test]
    fn a_text_is_read_between_the_lines_of_a_part_that_says_no_size() {
        let (update, _) = found(&Context::default(), |ui| {
            writes(ui, [10.0, 10.0], "Changes");
            writes(ui, [10.0, 80.0], "40 lines");
            let inner = ui.new_child(egui::UiBuilder::new().id_salt("lines").max_rect(ui.max_rect()));
            for (top, text) in [(50.0, "let one"), (110.0, "let two")] {
                let place = Rect::from_min_size(pos2(10.0, top), vec2(200.0, 18.0));
                let line = inner.interact(place, Id::unique(text), Sense::hover());
                line.widget_info(|| egui::WidgetInfo::labeled(Role::Label, true, text));
            }
            writes(ui, [10.0, 150.0], "The end");
        });
        assert_eq!(read(&update), ["Changes", "let one", "40 lines", "let two", "The end"]);
    }

    #[test]
    fn what_is_said_is_known_by_its_words() {
        assert!(is_in("Fix it", "fix it, 3 h") && is_in("mark done", "Mark as done") && is_in("3", "3 unread"));
        assert!(is_in("Two\u{2026}", "Two, three") && !is_in("50%", "50 tokens") && !is_in("\u{1f44d}", "Sent"));
        assert!(!is_in("3", "13 unread") && !is_in("Do", "Done"));
        assert!(is_in("99+", "Contacts, 120 unread") && !is_in("99+", "Contacts, 3 unread"));
        assert!(is_in("BP", "Boite page, 3") && !is_in("Do", "Down one"));
        assert_eq!([said("\u{b7}"), said("\u{e000}"), said("E")], [None, None, None]);
        assert_eq!(said("1 file, ").as_deref(), Some("1 file"));
        assert_eq!(said("\u{1f44d}").as_deref(), Some("\u{1f44d}"));
    }

    #[test]
    fn a_text_is_the_same_one_as_others_leave_the_page() {
        let ctx = Context::default();
        let ids = |from: usize| {
            let (update, _) = found(&ctx, |ui| {
                for nth in from..5 {
                    let top = 100.0 * (nth - from) as f32 + 10.0;
                    writes(ui, [10.0, top], "1. Caption");
                    let place = Rect::from_min_size(pos2(10.0, top + 40.0), vec2(200.0, 30.0));
                    let pressed = ui.interact(place, Id::unique(("row", nth)), Sense::click());
                    pressed.widget_info(|| egui::WidgetInfo::labeled(Role::Button, true, "Open"));
                }
            });
            let texts = update.nodes.iter().filter(|(_, node)| node.value() == Some("1. Caption"));
            texts.map(|(id, _)| *id).collect::<HashSet<_>>()
        };
        let (all, less) = (ids(0), ids(2));
        assert_eq!((all.len(), less.len()), (5, 3));
        assert!(less.is_subset(&all));
    }
}
