//! What TalkBack has of the window: a view over it that shows nothing, with a node for each thing that a person can read
//! or press. The view is there while Android says that somebody reads the screen, and nothing is made of it before.

use super::page;
use crate::{
    heard::{Heard, Painted},
    texts::CLOSE,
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
    Mutex, MutexGuard, PoisonError,
    atomic::{AtomicBool, Ordering::Relaxed},
};

/// How thick the line around what the reader is at is.
const RING: f32 = 3.0;

static VIEW: Mutex<Option<InjectingAdapter>> = Mutex::new(None);
/// Whether somebody looked at what is in the view.
static READS: AtomicBool = AtomicBool::new(false);
static ASKED: Mutex<Vec<ActionRequest>> = Mutex::new(Vec::new());
/// What is in the view, and how many of its pixels a point of the window is.
static SEEN: Mutex<Option<(f32, Heard)>> = Mutex::new(None);
/// What the reader went to, or that it is at nothing, until the window heard of it.
static WENT: Mutex<Option<Option<NodeId>>> = Mutex::new(None);

fn held<T>(one: &Mutex<T>) -> MutexGuard<'_, T> {
    one.lock().unwrap_or_else(PoisonError::into_inner)
}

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
        held(&ASKED).push(request);
        page::wakes();
    }
}

/// The reader is at the thing that has this place, in pixels of the view, or at none. It is looked for at once: with the
/// next frame another thing may be there.
pub fn rests(sides: [i32; 4]) {
    let at = held(&SEEN).as_ref().and_then(|(scale, heard)| {
        let [left, top, right, bottom] = sides.map(|side| side as f32 / scale);
        let place = Rect::from_min_max(pos2(left, top), pos2(right, bottom));
        // Android has whole pixels.
        place.is_positive().then(|| heard.at(place, 1.5 / scale)).flatten()
    });
    *held(&WENT) = Some(at);
    page::wakes();
}

/// Has this view say what is in the window, or nothing any more.
pub fn over(env: &mut Env, view: &JObject) {
    READS.store(false, Relaxed);
    *held(&WENT) = Some(None);
    let new = (!view.is_null()).then(|| InjectingAdapter::new(env, view, Reads, Asks));
    *held(&VIEW) = new;
    // Nothing of what was there is kept for the next one.
    *held(&SEEN) = None;
    held(&ASKED).clear();
    page::wakes();
}

#[derive(Default)]
struct Reader {
    reads: bool,
    /// What the reader is at.
    at: Option<NodeId>,
    painted: Vec<Painted>,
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
        let (went, asked) = (held(&WENT).take(), std::mem::take(&mut *held(&ASKED)));
        // That it is at nothing counts also when nobody reads any more.
        let moved = went.is_some_and(|at| std::mem::replace(&mut self.at, at) != at);
        let seen = held(&SEEN);
        let Some((_, heard)) = &*seen else { return };
        let mut events: Vec<_> = asked.into_iter().flat_map(|request| heard.asks(request)).collect();
        if moved {
            events.extend(self.at.into_iter().flat_map(|at| heard.brings(at)));
        }
        input.events.extend(events.into_iter().map(Event::AccessKitActionRequest));
    }

    /// Reads what is painted, and rings what the reader is at, as Android does where it draws the window itself.
    fn on_end_pass(&mut self, ui: &mut Ui) {
        self.painted = if self.reads { Painted::all(ui.ctx()) } else { Vec::new() };
        let shows = |at| held(&SEEN).as_ref()?.1.shows(at);
        let Some(shows) = self.at.and_then(shows) else { return };
        let painter = ui.ctx().layer_painter(LayerId::new(Order::Debug, Id::unique("reader")));
        let ring = Stroke::new(RING, Theme::of(ui.ctx()).accent_text);
        painter.rect_stroke(shows.intersect(ui.ctx().content_rect()), RADIUS_SM, ring, StrokeKind::Inside);
    }

    fn output_hook(&mut self, ctx: &Context, output: &mut FullOutput) {
        let Some(mut update) = output.platform_output.accesskit_update.take() else { return };
        // This pass is over, and is the last one by now.
        let under = (ctx.content_rect(), page::words().say(CLOSE));
        let (layers, asks): (Vec<_>, _) = ctx.memory(|memory| (memory.layer_ids().collect(), memory.top_modal_layer()));
        let heard = ctx.viewport_for(ViewportId::ROOT, |viewport| {
            Heard::of(&mut update, &viewport.prev_pass.widgets, (&layers, asks), under, &self.painted)
        });
        // Where the reader is is asked of both at once.
        let mut seen = held(&SEEN);
        let shows = |seen: &Option<(f32, Heard)>| seen.as_ref()?.1.shows(self.at?);
        let had = shows(&seen);
        *seen = Some((ctx.pixels_per_point(), heard));
        if shows(&seen) != had {
            // It moved under its ring.
            ctx.request_repaint();
        }
        if let Some(view) = &mut *held(&VIEW) {
            view.update_if_active(|| update);
        }
    }
}
