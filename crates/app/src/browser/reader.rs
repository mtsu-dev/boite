//! What a screen reader has of a page, whose canvas says nothing to it: an element for each thing that a person can read
//! or press, where it is drawn. Nothing of it is made before a person asks for it, as `page/window.html` lets them.

use egui::{
    Context, Event, FullOutput, Plugin, RawInput, Role,
    accesskit::{Action, ActionRequest, Live, Node, NodeId, Toggled, TreeId, TreeUpdate},
};
use serde::Serialize;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
};
use wasm_bindgen::{JsValue, closure::Closure, prelude::wasm_bindgen};

#[wasm_bindgen]
extern "C" {
    /// Calls the first of these once a person wants to have the page read, and the other with what they press in it.
    #[wasm_bindgen(js_namespace = ["window", "boite"])]
    fn reads(wanted: &JsValue, pressed: &JsValue);
    /// Puts these elements in the page in the place of those that were there, as JSON.
    #[wasm_bindgen(js_namespace = ["window", "boite"])]
    fn lay(elements: &str);
}

/// One of the elements.
#[derive(PartialEq, Serialize)]
struct Said {
    id: String,
    role: &'static str,
    name: String,
    /// From the left and the top, then how wide and how tall, in the points of the page.
    place: [i32; 4],
    #[serde(skip_serializing_if = "Option::is_none")]
    on: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    open: Option<bool>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    off: bool,
    /// Said as soon as it changes.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    live: bool,
}

type Pressed = Arc<Mutex<Vec<NodeId>>>;

struct Reader {
    pressed: Pressed,
    said: Vec<Said>,
}

/// Waits for a person who wants to have the page read.
pub fn begin(ctx: &Context) {
    let pressed = Pressed::default();
    let (to, wakes, reads_it) = (pressed.clone(), ctx.clone(), ctx.clone());
    let wanted = Closure::<dyn FnMut()>::new(move || {
        reads_it.enable_accesskit();
        reads_it.request_repaint();
    });
    let press = Closure::<dyn FnMut(String)>::new(move |id: String| {
        let id = id.parse().map(NodeId);
        to.lock().unwrap_or_else(PoisonError::into_inner).extend(id);
        wakes.request_repaint();
    });
    ctx.add_plugin(Reader { pressed, said: Vec::new() });
    reads(wanted.as_ref(), press.as_ref());
    // They live as long as the page does.
    wanted.forget();
    press.forget();
}

impl Plugin for Reader {
    fn debug_name(&self) -> &'static str {
        "reader"
    }

    fn input_hook(&mut self, _: &Context, input: &mut RawInput) {
        let pressed = std::mem::take(&mut *self.pressed.lock().unwrap_or_else(PoisonError::into_inner));
        input.events.extend(pressed.into_iter().map(|target_node| {
            let action = Action::Click;
            Event::AccessKitActionRequest(ActionRequest { action, target_tree: TreeId::ROOT, target_node, data: None })
        }));
    }

    fn output_hook(&mut self, ctx: &Context, output: &mut FullOutput) {
        let Some(update) = output.platform_output.accesskit_update.take() else { return };
        let said = all(&update, ctx.zoom_factor());
        if said != self.said {
            lay(&serde_json::to_string(&said).unwrap_or_default());
            self.said = said;
        }
    }
}

/// All that there is to say, in the order it is drawn.
fn all(update: &TreeUpdate, zoom: f32) -> Vec<Said> {
    let nodes: HashMap<_, _> = update.nodes.iter().map(|(id, node)| (*id, node)).collect();
    let Some(tree) = &update.tree else { return Vec::new() };
    let (mut said, mut next) = (Vec::new(), vec![tree.root]);
    while let Some(id) = next.pop() {
        let Some(node) = nodes.get(&id) else { continue };
        next.extend(node.children().iter().rev());
        said.extend(one(id, node, zoom));
    }
    said
}

fn one(id: NodeId, node: &Node, zoom: f32) -> Option<Said> {
    let role = match node.role() {
        // The letters of what is said already.
        Role::TextRun => return None,
        Role::Link => "link",
        Role::CheckBox => "checkbox",
        Role::RadioButton => "radio",
        Role::Switch => "switch",
        Role::TextInput | Role::MultilineTextInput | Role::SearchInput => "textbox",
        Role::Image => "img",
        _ if node.supports_action(Action::Click) => "button",
        _ => "",
    };
    let parts = [node.label(), node.value().or(node.placeholder()), node.description()];
    let name =
        parts.into_iter().flatten().map(str::trim).filter(|part| !part.is_empty()).collect::<Vec<_>>().join(", ");
    let place = node.bounds().filter(|_| !name.is_empty())?;
    let at = |points: f64| (points * f64::from(zoom)).round() as i32;
    Some(Said {
        id: id.0.to_string(),
        role,
        name,
        place: [at(place.x0), at(place.y0), at(place.x1 - place.x0), at(place.y1 - place.y0)],
        on: node.toggled().map(|on| on == Toggled::True),
        open: node.is_expanded(),
        off: node.is_disabled(),
        live: matches!(node.live(), Some(Live::Polite | Live::Assertive)),
    })
}
