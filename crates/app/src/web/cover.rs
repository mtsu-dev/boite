//! What of ours goes over a page.

use super::{Spared, Stand, native};
use egui::{Context, DragAndDrop, Rect};

/// The corners by which the window is resized are as large as this. They touch a page and hide none.
const CORNER: f32 = 10.0;

impl Stand {
    /// Ends before what is drawn over it.
    pub fn spare(&mut self, spared: &Spared) {
        for (layer, over) in spared {
            if *layer != self.layer || !over.intersects(self.place) {
                continue;
            }
            if over.center().y > self.place.center().y {
                self.place.max.y = over.top();
            } else {
                self.place.min.y = over.bottom();
            }
        }
    }
}

/// Whether something of ours is over the page, or goes over it, where the system draws the page above all of it.
pub fn is_covered(ctx: &Context, stand: &Stand) -> bool {
    !native::UNDER && is_over(ctx, stand)
}

fn is_over(ctx: &Context, stand: &Stand) -> bool {
    if DragAndDrop::has_any_payload(ctx) {
        return true;
    }
    ctx.memory(|memory| {
        let goes_over =
            |place: Option<Rect>| place.is_none_or(|place| place.intersect(stand.place).size().min_elem() > CORNER);
        let above = |one: &egui::LayerId| one.order > stand.layer.order;
        let layers = memory.areas().visible_layer_ids();
        let modal = memory.top_modal_layer().is_some_and(|modal| modal != stand.layer);
        modal || layers.iter().filter(|one| above(one)).any(|one| goes_over(memory.area_rect(one.id)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::web::{Opening, Profile, Source};
    use egui::{Area, Id, LayerId, Order, RawInput, pos2, vec2};

    #[test]
    fn what_goes_over_a_page_hides_it_and_a_corner_of_the_window_does_not() {
        let whole = Rect::from_min_size(pos2(100.0, 40.0), vec2(400.0, 300.0));
        let what = Opening { source: Source::Address(String::new()), profile: Profile::Private };
        let stand = Stand { page: String::new(), what, whole, place: whole, layer: LayerId::background() };
        let hides = |at, size| {
            let ctx = Context::default();
            for _ in 0..2 {
                let mut output = ctx.run_ui(RawInput::default(), |ui| {
                    let area = Area::new(Id::unique("over")).order(Order::Tooltip).fixed_pos(at).constrain(false);
                    area.show(ui.ctx(), |ui| ui.allocate_exact_size(size, egui::Sense::hover()));
                });
                output.textures_delta.clear();
            }
            is_over(&ctx, &stand)
        };
        assert!(!hides(whole.max - vec2(1.0, 1.0), vec2(10.0, 10.0)), "a corner of the window");
        assert!(!hides(pos2(100.0, 0.0), vec2(300.0, 30.0)), "a tip over what is above it");
        assert!(hides(pos2(120.0, 20.0), vec2(60.0, 40.0)), "a tip that goes over it");
        assert!(hides(pos2(0.0, 0.0), vec2(900.0, 700.0)), "a dialog");
    }
}
