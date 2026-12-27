//! Where a menu under a button stands while it is open.

use egui::{Order, Popup, Rect, Response, Vec2};

/// Keeps a menu where it opened. What was pressed moves as the words beside it change, and a line that opens another
/// menu closes them all when it leaves the pointer as it is pressed. It goes along only as the window is sized or the
/// page under it is scrolled.
pub fn fixed<'a>(menu: Popup<'a>, pressed: &Response) -> Popup<'a> {
    let (ctx, id) = (&pressed.ctx, menu.get_id());
    let key = id.with("fixed");
    let Some(here) = menu.get_anchor_rect().filter(|_| menu.is_open()) else {
        ctx.data_mut(|data| data.remove::<Kept>(key));
        return menu;
    };
    let room = ctx.content_rect();
    let scrolls = ctx.input(|input| input.smooth_scroll_delta() != Vec2::ZERO) && {
        let over = ctx.pointer_latest_pos().and_then(|at| ctx.layer_id_at(at));
        over.is_none_or(|layer| layer == pressed.layer_id || layer.order < Order::Foreground)
    };
    let place = ctx.data_mut(|data| {
        let kept = data.get_temp_mut_or(key, Kept { place: here, room, goes: false });
        // What is scrolled stands in its new place a frame later.
        let goes = scrolls || kept.room != room;
        if goes || kept.goes {
            kept.place = here;
        }
        (kept.room, kept.goes) = (room, goes);
        kept.place
    });
    menu.anchor(place)
}

#[derive(Clone, Copy)]
struct Kept {
    place: Rect,
    room: Rect,
    goes: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{
        Button, Context, Event, Modifiers, MouseWheelSource, MouseWheelUnit, PointerButton, Pos2, RawInput, TouchPhase,
        containers::menu::SubMenuButton, pos2, vec2,
    };

    const SCREEN: Vec2 = vec2(800.0, 600.0);

    /// A button at this place, and the one line of its menu, which opens another one.
    struct Page {
        ctx: Context,
        button: Rect,
        line: Rect,
        further: bool,
    }

    impl Page {
        fn new() -> Self {
            let button = Rect::from_min_size(pos2(300.0, 20.0), vec2(30.0, 30.0));
            Self { ctx: Context::default(), button, line: Rect::NOTHING, further: false }
        }

        fn frame(&mut self, size: Vec2, events: Vec<Event>) {
            let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, size));
            let ctx = self.ctx.clone();
            let mut frame = ctx.run_ui(RawInput { screen_rect, events, ..Default::default() }, |ui| {
                let button = ui.put(self.button, Button::new("Actions"));
                self.further = false;
                super::super::under(&button, |ui| {
                    let line = Button::new("Move").min_size(vec2(200.0, 30.0));
                    let (line, further) = SubMenuButton::from_button(line).ui(ui, |ui| ui.label("There"));
                    (self.line, self.further) = (line.rect, further.is_some());
                });
            });
            frame.textures_delta.clear();
        }

        fn moves(&mut self, to: Pos2) {
            self.frame(SCREEN, vec![Event::PointerMoved(to)]);
        }

        fn button(&mut self, pos: Pos2, pressed: bool) {
            let (button, modifiers) = (PointerButton::Primary, Modifiers::NONE);
            self.frame(SCREEN, vec![Event::PointerButton { pos, button, pressed, modifiers }]);
        }

        fn opened() -> Self {
            let mut page = Self::new();
            let on = page.button.center();
            page.frame(SCREEN, Vec::new());
            page.moves(on);
            page.button(on, true);
            page.button(on, false);
            page.frame(SCREEN, Vec::new());
            page.frame(SCREEN, Vec::new());
            assert!(page.line.is_positive() && page.line.top() > page.button.bottom());
            page
        }
    }

    #[test]
    fn a_line_stays_under_the_pointer_while_its_button_moves() {
        let mut page = Page::opened();
        let on = page.line.right_center() - vec2(20.0, 0.0);
        page.moves(on);
        page.button = page.button.translate(vec2(-200.0, 0.0));
        page.button(on, true);
        page.button(on, false);
        page.frame(SCREEN, Vec::new());
        assert!(page.further, "the line was pressed and let go under the same pointer");
    }

    #[test]
    fn it_goes_with_its_button_as_the_window_is_sized_or_the_page_scrolled() {
        let mut page = Page::opened();
        let gap = page.line.top() - page.button.top();
        page.button = page.button.translate(vec2(0.0, 40.0));
        page.frame(SCREEN, Vec::new());
        assert!((page.line.top() - page.button.top() - gap).abs() > 39.0, "nothing was scrolled");
        page.frame(SCREEN + vec2(0.0, 50.0), Vec::new());
        assert!((page.line.top() - page.button.top() - gap).abs() < 1.0, "the window was sized");
        page.frame(SCREEN + vec2(0.0, 50.0), Vec::new());
        page.moves(pos2(600.0, 500.0));
        page.frame(SCREEN, Vec::new());
        page.frame(SCREEN, Vec::new());
        page.button = page.button.translate(vec2(0.0, 30.0));
        let wheel = Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            source: MouseWheelSource::Wheel,
            delta: vec2(0.0, -30.0),
            phase: TouchPhase::Move,
            modifiers: Modifiers::NONE,
        };
        page.frame(SCREEN, vec![wheel]);
        page.frame(SCREEN, Vec::new());
        assert!((page.line.top() - page.button.top() - gap).abs() < 1.0, "the page was scrolled");
    }
}
