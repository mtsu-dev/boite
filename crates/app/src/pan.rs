//! The button under the wheel: held or clicked over what scrolls, the page goes by itself towards the pointer, faster
//! the further it is from where the button went down, as a browser does.

use crate::theme::Theme;
use egui::{
    Context, CursorIcon, Event, Id, Key, LayerId, Order, Plugin, PointerButton, Pos2, RawInput, Response, Shape,
    Stroke, Ui, Vec2, vec2,
};

/// So near to the mark nothing moves.
const REST: f32 = 15.0;
/// The speed in points a second, from the distance: the two numbers of Chromium.
const POWER: f32 = 2.2;
const SPEED: f32 = 0.008;
/// What is asked of a page to learn whether it scrolls: too little to see.
const ASKS: f32 = 0.01;

/// How far the content goes in a second with the pointer this far from the mark.
fn speed(away: Vec2) -> Vec2 {
    let one = |away: f32| if away.abs() <= REST { 0.0 } else { -away.signum() * away.abs().powf(POWER) * SPEED };
    vec2(one(away.x), one(away.y))
}

fn taken() -> Id {
    Id::unique("the middle button is taken")
}

/// Says that this one has a use of its own for the middle button.
pub fn keeps(button: &Response) {
    if button.contains_pointer() {
        keep(&button.ctx);
    }
}

/// The same for what is under the pointer now.
pub fn keep(ctx: &Context) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|data| data.insert_temp(taken(), pass));
}

/// Says that a page that moves itself, which no scroll area does, went as far as was asked.
pub fn moved(ui: &Ui) {
    ui.data_mut(|data| data.insert_temp(taken().with("moved"), true));
}

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    /// Whether what is there scrolls: down first, then up for a page at its end.
    Asks(f32),
    /// Up is given back, for a page that follows its end to stay there.
    Gives,
    Goes,
}

struct Going {
    mark: Pos2,
    at: Pos2,
    stage: Stage,
    /// Across and down, where the page can.
    ways: [bool; 2],
    /// It ends with the button.
    held: bool,
    last: f64,
    asked: Vec2,
}

impl Going {
    fn speed(&self) -> Vec2 {
        let by = speed(self.at - self.mark);
        vec2(if self.ways[0] { by.x } else { 0.0 }, if self.ways[1] { by.y } else { 0.0 })
    }
}

#[derive(Default)]
pub struct Pan {
    going: Option<Going>,
    /// The click that ended it is over when this one is let go.
    mutes: Option<PointerButton>,
    /// The box under the pointer takes the button for a paste.
    pastes: bool,
}

impl Pan {
    /// Whether the window hears of this. What ends it says where the pointer went meanwhile.
    fn hears(&mut self, event: &Event, free: bool, now: f64, back: &mut Option<Pos2>) -> bool {
        let Some(going) = &mut self.going else {
            return match event {
                Event::PointerButton { pos, button: PointerButton::Middle, pressed: true, .. } if free => {
                    let (stage, ways) = (Stage::Asks(-ASKS), [false; 2]);
                    let (mark, at, asked) = (*pos, *pos, Vec2::ZERO);
                    self.going = Some(Going { mark, at, stage, ways, held: true, last: now, asked });
                    self.mutes = None;
                    false
                }
                Event::PointerButton { button, pressed, .. } if self.mutes == Some(*button) => {
                    self.mutes = None;
                    *pressed
                }
                _ => true,
            };
        };
        let (ends, heard) = match event {
            Event::PointerMoved(to) => {
                going.at = *to;
                (false, false)
            }
            Event::PointerGone => (false, false),
            Event::PointerButton { pos, button: PointerButton::Middle, pressed: false, .. } => {
                going.at = *pos;
                // A click leaves it on.
                let ends = going.held && speed(*pos - going.mark) != Vec2::ZERO;
                going.held = false;
                (ends, false)
            }
            Event::PointerButton { pos, button, pressed, .. } => {
                going.at = *pos;
                if *pressed {
                    self.mutes = Some(*button);
                }
                (*pressed, !*pressed)
            }
            Event::Key { key, pressed: true, .. } => (true, *key != Key::Escape),
            Event::MouseWheel { .. } | Event::WindowFocused(false) => (true, true),
            _ => (false, true),
        };
        if ends {
            *back = self.going.take().map(|going| going.at);
        }
        heard
    }
}

impl Plugin for Pan {
    fn debug_name(&self) -> &'static str {
        "pan"
    }

    fn input_hook(&mut self, ctx: &Context, input: &mut RawInput) {
        let last = ctx.cumulative_pass_nr().saturating_sub(1);
        let kept = ctx.data(|data| data.get_temp::<u64>(taken())).is_some_and(|pass| pass >= last);
        let free = !kept && !self.pastes;
        let now = input.time.unwrap_or_else(|| ctx.input(|input| input.time));
        let mut heard = Vec::with_capacity(input.events.len());
        for event in std::mem::take(&mut input.events) {
            let mut back = None;
            let is_heard = self.hears(&event, free, now, &mut back);
            // The window thought that the pointer stayed at the mark.
            heard.extend(back.map(Event::PointerMoved));
            if is_heard {
                heard.push(event);
            }
        }
        input.events = heard;
    }

    fn on_begin_pass(&mut self, ui: &mut Ui) {
        let Some(going) = &mut self.going else { return };
        let now = ui.input(|input| input.time);
        let since = std::mem::replace(&mut going.last, now);
        let by = match going.stage {
            Stage::Asks(by) => Vec2::splat(by),
            Stage::Gives => Vec2::splat(-ASKS),
            Stage::Goes => going.speed() * (now - since).clamp(0.0, 0.1) as f32,
        };
        going.asked = by;
        ui.data_mut(|data| data.remove_temp::<bool>(taken().with("moved")));
        ui.input_mut(|input| input.smooth_scroll_delta += by);
    }

    fn on_end_pass(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.pastes = cfg!(target_os = "linux") && ctx.output(|output| output.mutable_text_under_cursor);
        let Some(going) = &mut self.going else { return };
        let left = ctx.input(|input| input.smooth_scroll_delta);
        let itself = ctx.data(|data| data.get_temp::<bool>(taken().with("moved"))).unwrap_or(false);
        match going.stage {
            Stage::Asks(by) => {
                going.ways = [left.x != going.asked.x, left.y != going.asked.y || itself];
                going.stage = match going.ways {
                    [false, false] if by < 0.0 => Stage::Asks(ASKS),
                    [false, false] => return self.going = None,
                    _ if by > 0.0 => Stage::Gives,
                    _ => Stage::Goes,
                };
                ctx.request_repaint();
            }
            Stage::Gives => {
                going.stage = Stage::Goes;
                ctx.request_repaint();
            }
            Stage::Goes => {}
        }
        if going.stage != Stage::Goes {
            return;
        }
        let goes = going.speed();
        if goes != Vec2::ZERO {
            ctx.request_repaint();
        }
        ctx.set_cursor_icon(cursor(goes));
        mark(&ctx, going.mark, going.ways);
    }
}

/// The pointer says which way it goes. The page goes against its content.
fn cursor(goes: Vec2) -> CursorIcon {
    let way = |by: f32| if by == 0.0 { 0 } else { by.signum() as i32 };
    match (way(goes.x), way(goes.y)) {
        (0, 1) => CursorIcon::ResizeNorth,
        (0, -1) => CursorIcon::ResizeSouth,
        (1, 0) => CursorIcon::ResizeWest,
        (-1, 0) => CursorIcon::ResizeEast,
        (1, 1) => CursorIcon::ResizeNorthWest,
        (-1, 1) => CursorIcon::ResizeNorthEast,
        (1, -1) => CursorIcon::ResizeSouthWest,
        (-1, -1) => CursorIcon::ResizeSouthEast,
        _ => CursorIcon::AllScroll,
    }
}

/// Where the button went down, with an arrow for each way there is.
fn mark(ctx: &Context, at: Pos2, [across, down]: [bool; 2]) {
    let theme = Theme::of(ctx);
    let painter = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::unique("pan")));
    painter.circle(at, 14.0, theme.surface_2, Theme::hairline(theme.edge));
    painter.circle_filled(at, 1.5, theme.foreground);
    let ways = [(down, vec2(0.0, 1.0)), (down, vec2(0.0, -1.0)), (across, vec2(1.0, 0.0)), (across, vec2(-1.0, 0.0))];
    for (_, way) in ways.into_iter().filter(|(can, _)| *can) {
        let (tip, foot, side) = (at + way * 10.0, at + way * 6.0, way.rot90() * 3.5);
        painter.add(Shape::convex_polygon(vec![tip, foot + side, foot - side], theme.foreground, Stroke::NONE));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Modifiers, Rect, ScrollArea, Sense, pos2};

    const AT: Pos2 = Pos2::new(50.0, 100.0);

    struct Page {
        ctx: Context,
        time: f64,
        tall: f32,
        at: f32,
        soon: bool,
        presses: usize,
    }

    impl Page {
        fn new(tall: f32) -> Self {
            let ctx = Context::default();
            ctx.add_plugin(Pan::default());
            ctx.add_plugin(crate::wheel::Wheel::default());
            let mut page = Self { ctx, time: 0.0, tall, at: 0.0, soon: false, presses: 0 };
            (0..4).for_each(|_| page.does(Event::PointerMoved(AT)));
            page
        }

        fn frame(&mut self, events: Vec<Event>) {
            self.time += 1.0 / 240.0;
            let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 600.0));
            let input = RawInput { screen_rect: Some(screen), time: Some(self.time), events, ..RawInput::default() };
            let output = self.ctx.clone().run_ui(input, |ui| {
                let shown = ScrollArea::vertical().show(ui, |ui| {
                    let whole = ui.allocate_exact_size(vec2(300.0, self.tall), Sense::click()).1;
                    self.presses += usize::from(whole.clicked());
                });
                self.at = shown.state.clamped_offset().y;
            });
            self.soon = output.viewport_output.values().any(|view| view.repaint_delay.is_zero());
            output.drop_without_applying_deltas();
        }

        fn does(&mut self, event: Event) {
            self.frame(vec![event]);
        }

        fn waits(&mut self, frames: usize) {
            (0..frames).for_each(|_| self.frame(Vec::new()));
        }

        /// How far it goes in a second.
        fn second(&mut self) -> f32 {
            let before = self.at;
            self.waits(240);
            self.at - before
        }
    }

    fn button(button: PointerButton, pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE }
    }

    fn middle(pos: Pos2, pressed: bool) -> Event {
        button(PointerButton::Middle, pos, pressed)
    }

    fn key(key: Key) -> Event {
        Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }
    }

    #[test]
    fn held_it_goes_faster_with_the_distance_and_ends_with_the_button() {
        let mut page = Page::new(9000.0);
        page.does(middle(AT, true));
        page.waits(5);
        page.does(Event::PointerMoved(AT + vec2(0.0, 10.0)));
        page.waits(3);
        assert!(page.second().abs() < 0.1 && !page.soon, "it moves beside its mark");
        for (away, far) in [(100.0, 200.9), (200.0, 923.2)] {
            page.does(Event::PointerMoved(AT + vec2(0.0, away)));
            page.waits(1);
            let went = page.second();
            assert!((went - far).abs() < 3.0, "{went} in a second at {away}");
        }
        page.does(middle(AT + vec2(0.0, 200.0), false));
        page.waits(5);
        assert!(page.second() == 0.0 && !page.soon, "it goes on after the button");
    }

    #[test]
    fn clicked_it_stays_and_the_click_that_ends_it_presses_nothing() {
        let far = AT + vec2(0.0, 100.0);
        let turn = Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: Vec2::ZERO,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: Modifiers::NONE,
        };
        let press = button(PointerButton::Primary, far, true);
        for end in [press.clone(), key(Key::Escape), turn, Event::WindowFocused(false)] {
            let mut page = Page::new(9000.0);
            page.does(middle(AT, true));
            page.waits(3);
            page.does(middle(AT, false));
            page.does(Event::PointerMoved(far));
            assert!(page.second() > 190.0, "it stopped with the click");
            page.does(end.clone());
            page.does(button(PointerButton::Primary, far, false));
            page.waits(60);
            assert!(page.second() == 0.0 && !page.soon, "{end:?} did not end it");
            assert_eq!(page.presses, 0, "{end:?} pressed what is under it");
            page.does(press.clone());
            page.does(button(PointerButton::Primary, far, false));
            assert_eq!(page.presses, 1, "nothing is pressed any more");
        }
    }

    #[test]
    fn it_goes_up_from_the_end_and_not_at_all_where_nothing_scrolls() {
        let mut page = Page::new(9000.0);
        page.does(key(Key::End));
        page.waits(120);
        let end = page.at;
        assert!(end > 8000.0);
        page.does(middle(AT, true));
        page.waits(5);
        assert_eq!(page.at, end, "the mark alone moved it");
        page.does(Event::PointerMoved(AT - vec2(0.0, 80.0)));
        assert!(page.second() < -100.0);
        let mut short = Page::new(100.0);
        short.does(middle(AT, true));
        short.waits(5);
        short.does(Event::PointerMoved(AT + vec2(0.0, 90.0)));
        short.waits(2);
        assert!(!short.soon && short.at == 0.0);
    }
}
