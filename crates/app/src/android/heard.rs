//! What a reader of the screen is told of the window beyond what egui says of it. Android has no word for what a thing
//! does or for what an empty field is for, and goes to what is out of sight only where it is told that a page scrolls.

use egui::{
    Rect, Ui, Vec2, WidgetRect, WidgetRects,
    accesskit::{self, Action, ActionRequest, Node, NodeId, Role, TreeUpdate},
    vec2,
};
use std::collections::HashMap;

/// How far egui goes when it is asked to scroll, and how much of a page is left behind at each turn of it.
const TURN: f32 = 100.0;
const LEFT: f32 = 0.8;
/// What sticks out by less than this is all there.
const HIDDEN: f32 = 1.0;

/// What is done otherwise than egui does it.
#[derive(Default)]
pub struct Heard {
    /// Who presses one wants to write in it.
    fields: Vec<NodeId>,
    /// How many times what scrolls is asked to, across and down, to go a page further, and the last thing in it, which is
    /// what is asked: egui hears of it for what is in a page, and too late for the page.
    pages: HashMap<NodeId, ([usize; 2], NodeId)>,
}

/// How much of it is out of sight before and after, across and down.
fn hidden(one: &WidgetRect) -> [Vec2; 2] {
    let (before, after) = (one.interact_rect.min - one.rect.min, one.rect.max - one.interact_rect.max);
    [before, after].map(|by| vec2(f32::from(by.x > HIDDEN), f32::from(by.y > HIDDEN)))
}

/// Has a node be a page of which this shows. `before` and `after` are not zero where there is more of it.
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
}

/// The same for a page that moves itself, which is all of this.
pub fn pages(ui: &Ui, seen: Rect, before: bool, after: bool) {
    let ways = [before, after].map(|more| vec2(0.0, f32::from(more)));
    ui.ctx().accesskit_node_builder(ui.unique_id(), |node| scrolls(node, seen, ways));
}

/// How many pages up such a one is asked to go.
pub fn turns(ui: &Ui) -> f32 {
    let mut turns = 0.0;
    ui.input_mut(|input| {
        input.consume_accesskit_action_requests(ui.unique_id(), |request| {
            let by = match request.action {
                Action::ScrollUp => LEFT,
                Action::ScrollDown => -LEFT,
                _ => return false,
            };
            turns += by;
            true
        });
    });
    turns
}

/// The name of a thing, with what it does.
fn names(node: &mut Node) {
    if let Some(about) = node.description().map(str::to_owned) {
        let name = node.label().filter(|name| !name.is_empty());
        node.set_label(name.map_or_else(|| about.clone(), |name| format!("{name}, {about}")));
    } else if node.label().is_none()
        && let Some(hint) = node.placeholder().map(str::to_owned)
    {
        node.set_label(hint);
    }
}

impl Heard {
    /// Reads what egui says of the window, and says the rest.
    pub fn of(update: &mut TreeUpdate, widgets: &WidgetRects) -> Self {
        let mut heard = Self::default();
        let (mut known, mut last) = (HashMap::new(), HashMap::new());
        for one in widgets.layer_ids().flat_map(|layer| widgets.get_layer(layer)) {
            known.insert(one.id.accesskit_id(), one);
            if one.interact_rect.is_positive() && one.id != one.parent_id {
                last.insert(one.parent_id.accesskit_id(), one.id.accesskit_id());
            }
        }
        for (id, node) in &mut update.nodes {
            names(node);
            match node.role() {
                Role::TextInput | Role::MultilineTextInput | Role::SearchInput | Role::PasswordInput => {
                    heard.fields.push(*id);
                }
                // egui says nothing of what scrolls. It is what sticks out of its place, in what does not.
                Role::GenericContainer => {
                    let Some(page) = known.get(id).filter(|one| one.interact_rect.is_positive()) else { continue };
                    let [before, after] = hidden(page);
                    let ways = known.get(&page.parent_id.accesskit_id()).map_or([Vec2::ZERO; 2], |over| hidden(over));
                    let in_it = |by: Vec2| by * (Vec2::splat(1.0) - ways[0].max(ways[1]));
                    let all = [in_it(before), in_it(after)];
                    if all != [Vec2::ZERO; 2]
                        && let Some(last) = last.get(id)
                    {
                        scrolls(node, page.interact_rect, all);
                        let far = page.interact_rect.size() * LEFT / TURN;
                        let times = [far.x, far.y].map(|times| (times.round() as usize).max(1));
                        heard.pages.insert(*id, (times, *last));
                    }
                }
                _ => {}
            }
        }
        heard
    }

    /// What egui is asked in the place of this, and how many times.
    pub fn asks(&self, asked: ActionRequest) -> (ActionRequest, usize) {
        let ([across, down], last) = self.pages.get(&asked.target_node).copied().unwrap_or(([1; 2], asked.target_node));
        match asked.action {
            Action::Click if self.fields.contains(&asked.target_node) => {
                (ActionRequest { action: Action::Focus, ..asked }, 1)
            }
            Action::ScrollLeft | Action::ScrollRight => (ActionRequest { target_node: last, ..asked }, across),
            Action::ScrollUp | Action::ScrollDown => (ActionRequest { target_node: last, ..asked }, down),
            _ => (asked, 1),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, Event, FullOutput, RawInput, ScrollArea, TextEdit, ViewportId, accesskit::TreeId, pos2};

    struct Page {
        ctx: Context,
        text: String,
        at: f32,
        time: f64,
    }

    impl Page {
        fn frame(&mut self, events: Vec<Event>) -> (TreeUpdate, Heard) {
            self.time += 0.1;
            let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 600.0));
            let input = RawInput { screen_rect: Some(screen), time: Some(self.time), events, ..RawInput::default() };
            let mut output: FullOutput = self.ctx.clone().run_ui(input, |ui| {
                ui.add(TextEdit::singleline(&mut self.text).id_salt("field").hint_text("Say it"));
                let shown = ScrollArea::vertical().auto_shrink(false).animated(false).show(ui, |ui| {
                    (0..90).for_each(|line| {
                        ui.horizontal(|ui| ui.button(format!("line {line}")).on_hover_text("why"));
                    });
                });
                self.at = shown.state.clamped_offset().y;
            });
            let mut update = output.platform_output.accesskit_update.take().expect("nothing is said");
            output.drop_without_applying_deltas();
            let heard =
                self.ctx.viewport_for(ViewportId::ROOT, |viewport| Heard::of(&mut update, &viewport.this_pass.widgets));
            (update, heard)
        }

        fn asks(&mut self, heard: &Heard, action: Action, target_node: NodeId) {
            let asked = ActionRequest { action, target_tree: TreeId::ROOT, target_node, data: None };
            let (request, times) = heard.asks(asked);
            self.frame(vec![Event::AccessKitActionRequest(request); times]);
            self.frame(Vec::new());
        }
    }

    fn pages(update: &TreeUpdate) -> Vec<(NodeId, bool, bool)> {
        let pages = update.nodes.iter().filter(|(_, node)| node.role() == Role::ScrollView);
        let can = |node: &Node, action| node.supports_action(action);
        pages.map(|(id, node)| (*id, can(node, Action::ScrollUp), can(node, Action::ScrollDown))).collect()
    }

    #[test]
    fn a_page_scrolls_by_what_shows_of_it_and_a_field_is_written_in() {
        let ctx = Context::default();
        ctx.enable_accesskit();
        let mut page = Page { ctx, text: String::new(), at: 0.0, time: 0.0 };
        page.frame(Vec::new());
        let (update, heard) = page.frame(Vec::new());
        let [(list, false, true)] = pages(&update)[..] else { panic!("{:?}", pages(&update)) };
        page.asks(&heard, Action::ScrollDown, list);
        assert!((300.0..600.0).contains(&page.at), "it went {}", page.at);
        let (update, heard) = page.frame(Vec::new());
        assert_eq!(pages(&update), [(list, true, true)], "a line that is cut is no page");
        (0..9).for_each(|_| page.asks(&heard, Action::ScrollDown, list));
        let (update, heard) = page.frame(Vec::new());
        assert_eq!(pages(&update), [(list, true, false)], "there is nothing after its end");

        let field = update.nodes.iter().find(|(_, node)| node.role() == Role::TextInput);
        let (field, node) = field.expect("there is no field");
        assert_eq!(node.label(), Some("Say it"));
        page.asks(&heard, Action::Click, *field);
        let (update, _) = page.frame(vec![Event::Text("yes".into())]);
        assert_eq!((update.focus, page.text.as_str()), (*field, "yes"));
    }
}
