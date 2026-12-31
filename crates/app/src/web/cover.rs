//! What of ours goes over a page.

use super::{Spared, Stand, native};
use egui::{Context, DragAndDrop, Rect};

/// The corners by which the window is resized are as large as this. They touch a page and hide none.
const CORNER: f32 = 10.0;

impl Stand {
    /// Ends before what is drawn over it. What stands on a layer above is cut out of it instead, where that can be.
    pub fn spare(&mut self, spared: &Spared) {
        for (layer, over) in spared {
            let is_above = !native::CUTS && layer.order > self.layer.order;
            if *layer != self.layer && !is_above || !over.intersects(self.place) {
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

/// Where the system draws a page: all of it, what of that is in view, and what of ours goes over that.
#[derive(Clone, Debug)]
pub struct Room {
    pub all: Rect,
    pub seen: Rect,
    pub over: Vec<Rect>,
}

impl Room {
    /// The one that a page has in this frame, if it is seen. The system draws a page above all of ours: where it cannot
    /// cut out what goes over it, the page hides instead.
    pub(super) fn of(ctx: &Context, stand: &Stand) -> Option<Self> {
        let seen = stand.place;
        if !seen.is_positive() {
            return None;
        }
        let over = if native::UNDER { Vec::new() } else { over(ctx, stand)? };
        if native::CUTS {
            return Some(Self { all: stand.whole, seen, over });
        }
        over.is_empty().then_some(Self { all: seen, seen, over })
    }
}

/// What of ours goes over a page, or nothing when that is all of the window.
fn over(ctx: &Context, stand: &Stand) -> Option<Vec<Rect>> {
    if DragAndDrop::has_any_payload(ctx) {
        return None;
    }
    ctx.memory(|memory| {
        if memory.top_modal_layer().is_some_and(|modal| modal != stand.layer) {
            return None;
        }
        let layers = memory.areas().visible_layer_ids();
        let above = layers.iter().filter(|one| one.order > stand.layer.order);
        let places: Option<Vec<_>> = above.map(|one| memory.area_rect(one.id)).collect();
        let goes_over = |place: &Rect| place.intersect(stand.place).size().min_elem() > CORNER;
        Some(places?.into_iter().filter(goes_over).collect())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::web::{Opening, Profile, Source};
    use egui::{Area, Id, LayerId, Order, RawInput, pos2, vec2};

    #[test]
    fn a_page_ends_before_what_stays_over_it_unless_that_is_cut_out() {
        let whole = Rect::from_min_size(pos2(100.0, 40.0), vec2(400.0, 300.0));
        let what = Opening { source: Source::Address(String::new()), profile: Profile::Private };
        let mut stand = Stand { page: String::new(), what, whole, place: whole, layer: LayerId::background() };
        let pill = Rect::from_min_size(pos2(280.0, 286.0), vec2(204.0, 38.0));
        stand.spare(&vec![(LayerId::new(Order::Foreground, Id::unique("pill")), pill)]);
        assert_eq!(stand.place.bottom(), if native::CUTS { whole.bottom() } else { pill.top() });
    }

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
            over(&ctx, &stand).is_none_or(|over| !over.is_empty())
        };
        assert!(!hides(whole.max - vec2(1.0, 1.0), vec2(10.0, 10.0)), "a corner of the window");
        assert!(!hides(pos2(100.0, 0.0), vec2(300.0, 30.0)), "a tip over what is above it");
        assert!(hides(pos2(120.0, 20.0), vec2(60.0, 40.0)), "a tip that goes over it");
        assert!(hides(pos2(0.0, 0.0), vec2(900.0, 700.0)), "a dialog");
    }
}
