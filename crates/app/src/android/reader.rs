//! What TalkBack has of the window: a view over it that shows nothing, with a node for each thing that a person can read
//! or press. The view is there while Android says that somebody reads the screen, and nothing is made of it before.

use super::page;
use crate::{
    heard::Heard,
    theme::{RADIUS_SM, Theme},
};
use accesskit_android::InjectingAdapter;
use egui::{
    Context, Event, FullOutput, Id, LayerId, Order, Plugin, RawInput, Rect, Stroke, StrokeKind, Ui, ViewportId,
    accesskit::{ActionHandler, ActionRequest, ActivationHandler, NodeId, TreeUpdate},
    pos2,
};
use jni::{Env, objects::JObject};
use std::sync::{
    Mutex, PoisonError,
    atomic::{AtomicBool, Ordering::Relaxed},
};

/// How thick the line around what the reader is at is.
const RING: f32 = 3.0;

static VIEW: Mutex<Option<InjectingAdapter>> = Mutex::new(None);
/// Whether somebody looked at what is in the view.
static READS: AtomicBool = AtomicBool::new(false);
static ASKED: Mutex<Vec<ActionRequest>> = Mutex::new(Vec::new());
/// Where the reader went, in pixels of the view, until the window heard of it.
static WENT: Mutex<Option<[i32; 4]>> = Mutex::new(None);

/// Hears that somebody reads the view, whose nodes come with the next frame.
struct Reads;

impl ActivationHandler for Reads {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        READS.store(true, Relaxed);
        page::wakes();
        None
    }
}

/// Hears what they press in it.
struct Asks;

impl ActionHandler for Asks {
    fn do_action(&mut self, request: ActionRequest) {
        ASKED.lock().unwrap_or_else(PoisonError::into_inner).push(request);
        page::wakes();
    }
}

/// The reader is at the thing that has this place, or at none.
pub fn rests(sides: [i32; 4]) {
    *WENT.lock().unwrap_or_else(PoisonError::into_inner) = Some(sides);
    page::wakes();
}

/// Has this view say what is in the window, or nothing any more.
pub fn over(env: &mut Env, view: &JObject) {
    READS.store(false, Relaxed);
    rests([0; 4]);
    let new = (!view.is_null()).then(|| InjectingAdapter::new(env, view, Reads, Asks));
    *VIEW.lock().unwrap_or_else(PoisonError::into_inner) = new;
    page::wakes();
}

#[derive(Default)]
struct Reader {
    reads: bool,
    heard: Heard,
    /// What the reader is at.
    at: Option<NodeId>,
}

pub fn begin(ctx: &Context) {
    ctx.add_plugin(Reader::default());
}

impl Plugin for Reader {
    fn debug_name(&self) -> &'static str {
        "reader"
    }

    fn input_hook(&mut self, ctx: &Context, input: &mut RawInput) {
        let reads = READS.load(Relaxed);
        if std::mem::replace(&mut self.reads, reads) != reads {
            if reads { ctx.enable_accesskit() } else { ctx.disable_accesskit() }
        }
        if let Some(sides) = WENT.lock().unwrap_or_else(PoisonError::into_inner).take() {
            let one = 1.0 / ctx.pixels_per_point();
            let [left, top, right, bottom] = sides.map(|side| side as f32 * one);
            let place = Rect::from_min_max(pos2(left, top), pos2(right, bottom));
            // Android has whole pixels.
            self.at = place.is_positive().then(|| self.heard.at(place, one * 1.5)).flatten();
        }
        for request in std::mem::take(&mut *ASKED.lock().unwrap_or_else(PoisonError::into_inner)) {
            input.events.extend(self.heard.asks(request).into_iter().map(Event::AccessKitActionRequest));
        }
    }

    /// Rings what the reader is at, as Android does where it draws the window itself.
    fn on_end_pass(&mut self, ui: &mut Ui) {
        let Some(shows) = self.at.and_then(|at| self.heard.shows(at)) else { return };
        let painter = ui.ctx().layer_painter(LayerId::new(Order::Debug, Id::unique("reader")));
        let ring = Stroke::new(RING, Theme::of(ui.ctx()).accent_text);
        painter.rect_stroke(shows.intersect(ui.ctx().content_rect()), RADIUS_SM, ring, StrokeKind::Inside);
    }

    fn output_hook(&mut self, ctx: &Context, output: &mut FullOutput) {
        let Some(mut update) = output.platform_output.accesskit_update.take() else { return };
        // This pass is over, and is the last one by now.
        let heard = ctx.viewport_for(ViewportId::ROOT, |viewport| Heard::of(&mut update, &viewport.prev_pass.widgets));
        let had = std::mem::replace(&mut self.heard, heard);
        if self.at.is_some_and(|at| self.heard.shows(at) != had.shows(at)) {
            // It moved under its ring.
            ctx.request_repaint();
        }
        if let Some(view) = &mut *VIEW.lock().unwrap_or_else(PoisonError::into_inner) {
            view.update_if_active(|| update);
        }
    }
}
