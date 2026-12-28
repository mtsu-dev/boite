//! A drag near the edge of a page, or past it, scrolls that page: the further, the faster.

use egui::{Id, Pos2, Rect};

/// How far inside the edge it begins.
const NEAR: f32 = 24.0;
/// The most points in a second.
const MOST: f32 = 4000.0;

#[derive(Default)]
pub struct Edge {
    /// How far a page is to go, up being more than nothing.
    by: Option<(Id, f32)>,
    /// The line at the pointer, and where it was when the page was last asked to go.
    last: Option<(Id, f32)>,
}

impl Edge {
    pub fn take(&mut self, page: Id) -> f32 {
        self.by.take_if(|(of, _)| *of == page).map_or(0.0, |(_, by)| by)
    }

    /// Has the page go on for a pointer that is there. Says whether that needs another frame: at its end it does not
    /// move, and nothing is asked for until the pointer does.
    pub fn pull(&mut self, page: Id, view: Rect, at: Pos2, time: f32, line: (Id, f32)) -> bool {
        let speed = speed(view, at.y);
        self.by = (speed != 0.0).then_some((page, speed * time.min(0.1)));
        let moves = self.last != Some(line);
        self.last = (speed != 0.0).then_some(line);
        speed != 0.0 && moves
    }
}

fn speed(view: Rect, at: f32) -> f32 {
    // One that is hardly taller than its edges has room for a pointer that stays.
    let near = NEAR.min(view.height() / 4.0);
    let (above, below) = (view.top() + near - at, at - view.bottom() + near);
    let past = above.max(below).max(0.0);
    let speed = (past * 6.0 + past * past * 0.15).min(MOST);
    if above > below { speed } else { -speed }
}

#[cfg(test)]
mod tests {
    use super::speed;
    use egui::{Rect, pos2};

    #[test]
    fn a_page_goes_faster_the_further_the_pointer_is() {
        let view = Rect::from_min_max(pos2(0.0, 100.0), pos2(500.0, 700.0));
        assert_eq!(speed(view, 400.0), 0.0);
        let up = [110.0, 90.0, 0.0].map(|at| speed(view, at));
        assert!(up.is_sorted() && up[0] > 0.0, "{up:?}");
        let down = [690.0, 710.0, 800.0].map(|at| -speed(view, at));
        assert!(down.is_sorted() && down[0] > 0.0, "{down:?}");
        assert!(speed(view, -100_000.0) <= super::MOST);
    }
}
