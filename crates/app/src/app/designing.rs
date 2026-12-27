//! What is wanted of the designs of a project: by their canvas in the panel, or by a pin of one in a message.

use super::App;
use crate::{
    panel::{Brought, Surface, Wish},
    web::{Event, Site, Way, pick, points},
};
use api::references::{DesignPlace, PreviewReference};
use egui::Context;
use serde_json::json;

/// The page that wants it comes first: it is told what became of that.
#[derive(Clone, Debug)]
pub enum Canvas {
    /// Names an element of a design in the message that the person writes.
    Refer(String, Box<PreviewReference>),
    /// Has the pins of this design go with that message.
    Attach(String, String, Vec<PreviewReference>),
    /// Has the pin of this name not go with it.
    Detach(String),
    /// Shows where a pin is.
    Show(DesignPlace),
}

impl App {
    pub(super) fn design(&mut self, ctx: &Context, wanted: Canvas) -> Option<()> {
        let (shown, thread) = (self.shown, self.shown.thread()?);
        match wanted {
            Canvas::Refer(page, one) => {
                let name = points::name(&one);
                let said = if !pick::is_sound(&one) {
                    format!("boite.refused({})", json!(self.words.say(pick::FAILED)))
                } else if !self.composer.point(ctx, shown, *one) {
                    format!("boite.refused({})", json!(self.words.say(points::TOO_MANY)))
                } else {
                    // The person goes on writing.
                    let _ = self.webs.hear(&page, &Event::Leaves(Way::Out), &mut Site::default());
                    if self.panel.over {
                        self.grant(Wish::Toggle)?;
                    }
                    format!("boite.picked({})", json!(name))
                };
                self.webs.run(&page, &said);
            }
            Canvas::Attach(page, slug, pins) => {
                let written = self.composer.drafts.of(shown);
                let sound = pins.into_iter().filter(|one| points::is_pin(one) && pick::is_sound(one)).collect();
                let count = written.points.pin(&slug, sound);
                written.typed(ctx.input(|input| input.time));
                self.webs.run(&page, &format!("boite.sent({count})"));
            }
            Canvas::Detach(pin) => {
                let written = self.composer.drafts.of(shown);
                written.points.unpin(&pin);
                written.typed(ctx.input(|input| input.time));
                ctx.memory_mut(|memory| memory.request_focus(crate::composer::field()));
            }
            Canvas::Show(place) if self.store.designs => {
                let at = Some(format!("{}#{}", place.slug, place.frame_id));
                self.sidebar.kept.panel.bring(Brought { thread, surface: Surface::Design, at }, false);
            }
            Canvas::Show(_) => {}
        }
        Some(())
    }
}
