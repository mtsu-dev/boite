//! What TalkBack has of the window: a view over it that shows nothing, with a node for each thing that a person can read
//! or press. The view is there while Android says that somebody reads the screen, and nothing is made of it before.

use super::page;
use crate::heard::Heard;
use accesskit_android::InjectingAdapter;
use egui::{
    Context, Event, FullOutput, Plugin, RawInput, ViewportId,
    accesskit::{ActionHandler, ActionRequest, ActivationHandler, TreeUpdate},
};
use jni::{Env, objects::JObject};
use std::sync::{
    Mutex, PoisonError,
    atomic::{AtomicBool, Ordering::Relaxed},
};

static VIEW: Mutex<Option<InjectingAdapter>> = Mutex::new(None);
/// Whether somebody looked at what is in the view.
static READS: AtomicBool = AtomicBool::new(false);
static ASKED: Mutex<Vec<ActionRequest>> = Mutex::new(Vec::new());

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

/// Has this view say what is in the window, or nothing any more.
pub fn over(env: &mut Env, view: &JObject) {
    READS.store(false, Relaxed);
    let new = (!view.is_null()).then(|| InjectingAdapter::new(env, view, Reads, Asks));
    *VIEW.lock().unwrap_or_else(PoisonError::into_inner) = new;
    page::wakes();
}

#[derive(Default)]
struct Reader {
    reads: bool,
    heard: Heard,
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
        for request in std::mem::take(&mut *ASKED.lock().unwrap_or_else(PoisonError::into_inner)) {
            input.events.extend(self.heard.asks(request).into_iter().map(Event::AccessKitActionRequest));
        }
    }

    fn output_hook(&mut self, ctx: &Context, output: &mut FullOutput) {
        let Some(mut update) = output.platform_output.accesskit_update.take() else { return };
        // This pass is over, and is the last one by now.
        self.heard = ctx.viewport_for(ViewportId::ROOT, |viewport| Heard::of(&mut update, &viewport.prev_pass.widgets));
        if let Some(view) = &mut *VIEW.lock().unwrap_or_else(PoisonError::into_inner) {
            view.update_if_active(|| update);
        }
    }
}
