//! A picture of shapes that is looked at near. Drawn larger than it was, it would be a blur: once it rests, the part of it
//! that is in view is drawn again for the pixels it has there, over the whole one.

use super::{Part, Shapes, Size, draw};
use egui::{
    Color32, ColorImage, CornerRadius, Painter, Pos2, Rect, TextureHandle, TextureOptions, Vec2, epaint::RectShape,
    mutex::Mutex, pos2,
};
use std::{sync::Arc, thread};

/// What was drawn away from the window, for what: nothing when it was given up.
type Came = Arc<Mutex<Option<(Part, Option<ColorImage>)>>>;

pub struct Near {
    shapes: Shapes,
    came: Came,
    shown: Option<(Part, TextureHandle)>,
    /// Where it was in the frame before.
    last: Option<Part>,
    is_asked: bool,
    /// It was given up once: the whole one is all there is.
    is_over: bool,
}

impl Near {
    pub fn new(shapes: Shapes) -> Self {
        Self { shapes, came: Came::default(), shown: None, last: None, is_asked: false, is_over: false }
    }

    /// Whether it is about these.
    pub fn is_of(&self, shapes: &Shapes) -> bool {
        Arc::ptr_eq(&self.shapes, shapes)
    }

    /// Draws all of it in its place, of which the painter shows a part.
    pub fn paint(&mut self, painter: &Painter, whole: &TextureHandle, place: Rect, corners: CornerRadius) {
        let ctx = painter.ctx();
        let all = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
        let blurred = |clip: Rect| {
            let shape = RectShape::filled(place, corners, Color32::WHITE).with_texture(whole.id(), all);
            painter.with_clip_rect(clip.intersect(painter.clip_rect())).add(shape);
        };
        if let Some((part, image)) = self.came.lock().take() {
            self.is_asked = false;
            match image {
                Some(image) => self.shown = Some((part, ctx.load_texture("near", image, TextureOptions::LINEAR))),
                None => self.is_over = true,
            }
        }
        let scale = ctx.pixels_per_point();
        let wanted = part(place, painter.clip_rect(), scale);
        let rests = self.last == wanted;
        self.last = wanted;
        let has = whole.resolution_vec2().max_elem();
        let Some(wanted) = wanted.filter(|wanted| !self.is_over && wanted.whole.max_elem() > has) else {
            self.shown = None;
            return blurred(Rect::EVERYTHING);
        };
        // One of another size would not be where the rest is. One that only moved goes with it.
        if let Some((part, texture)) = self.shown.as_ref().filter(|(part, _)| part.whole == wanted.whole) {
            let from = place.min + part.from / scale;
            let at = Rect::from_min_size(from, part.size / scale);
            let is_whole = part.size == part.whole;
            let corners = if is_whole { corners } else { CornerRadius::ZERO };
            painter.add(RectShape::filled(at, corners, Color32::WHITE).with_texture(texture.id(), all));
            if *part == wanted {
                return;
            }
            // Around it alone: what can be seen through would be seen twice under it.
            blurred(Rect::EVERYTHING.with_max_y(at.top()));
            blurred(Rect::EVERYTHING.with_min_y(at.bottom()));
            blurred(Rect::from_x_y_ranges(f32::NEG_INFINITY..=at.left(), at.y_range()));
            blurred(Rect::from_x_y_ranges(at.right()..=f32::INFINITY, at.y_range()));
        } else {
            blurred(Rect::EVERYTHING);
        }
        if !rests {
            // The next frame sees whether it still moves.
            ctx.request_repaint();
        } else if !self.is_asked {
            self.is_asked = true;
            let (shapes, came, ctx) = (self.shapes.clone(), self.came.clone(), ctx.clone());
            thread::spawn(move || {
                let image = draw(&shapes, Size::Part(wanted));
                *came.lock() = Some((wanted, image));
                ctx.request_repaint();
            });
        }
    }
}

/// Which pixels of one that has this place are in view, in whole ones.
fn part(place: Rect, view: Rect, scale: f32) -> Option<Part> {
    let seen = place.intersect(view);
    if !seen.is_positive() {
        return None;
    }
    let whole = (place.size() * scale).round().max(Vec2::splat(1.0));
    let from = ((seen.min - place.min) * scale).floor();
    let to = ((seen.max - place.min) * scale).ceil().min(whole);
    let size = to - from;
    (size.min_elem() >= 1.0).then_some(Part { whole, from, size })
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::vec2;

    #[test]
    fn only_what_is_in_view_is_drawn_again() {
        let place = Rect::from_min_size(pos2(-900.0, 100.0), vec2(4000.0, 2000.0));
        let view = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0));
        let drawn = Part { whole: vec2(8000.0, 4000.0), from: vec2(1800.0, 0.0), size: vec2(1600.0, 1000.0) };
        assert_eq!(part(place, view, 2.0), Some(drawn));
        assert_eq!(part(place.translate(vec2(5000.0, 0.0)), view, 2.0), None);
    }
}
