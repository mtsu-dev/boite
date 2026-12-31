//! The wheel: a notch goes as far as in the browser of each system, and gets there as smoothly. What the system says of
//! the wheel is asked at each turn, so a change in its settings counts at once.

use crate::{desk::calm, motion};
use egui::{
    Context, Event, Id, Key, Modifiers, MouseWheelUnit, Plugin, RawInput, Ui, Vec2, ViewportId, accesskit::Action, vec2,
};
use std::collections::HashMap;

/// How far one line of the wheel goes, across and down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reach {
    pub points: Vec2,
    /// One screen at a time, as a person can ask of Windows, in place of the points down.
    pub by_screen: bool,
}

/// What a screen keeps in sight of the one before.
const KEPT: f32 = 0.875;
/// What the arrows go.
const ARROW: f32 = 40.0;
/// Further than any page is long.
const END: f32 = 1e7;
/// The bar of the window, which no page is under.
const TOP: f32 = 44.0;

/// A move on its way, as a browser makes it: 200 ms for a notch, less for a long way, and what comes on top starts at
/// the speed there is.
#[derive(Clone, Copy, Debug, Default)]
pub struct Ease {
    from: f32,
    to: f32,
    since: f64,
    lasts: f64,
    slope: f32,
    /// How far it was when it was last asked.
    given: f32,
}

impl Ease {
    /// Goes this much further. `lead` is how long ago it began, for its first frame to move.
    pub fn add(&mut self, by: f32, now: f64, lead: f64) {
        const BLINK: f64 = 0.001;
        let at = self.at(now);
        let speed = if self.is_over(now) { 0.0 } else { (at - self.at(now - BLINK)) / BLINK as f32 };
        let left = self.to + by - at;
        let mut lasts = f64::from((14.0 - left.abs() / 60.0).clamp(6.0, 12.0) / 60.0);
        let ahead = left / speed * 2.5;
        if ahead.is_finite() && ahead > 0.0 {
            lasts = lasts.min(f64::from(ahead));
        }
        let slope = if left == 0.0 { 0.0 } else { speed * lasts as f32 / left };
        let since = if speed == 0.0 { now - lead } else { now };
        // Counted from here, or a page that is scrolled all day would lose its fractions.
        let behind = at - self.given;
        *self = Self { from: 0.0, to: left, since, lasts, slope, given: -behind };
    }

    fn at(&self, now: f64) -> f32 {
        if self.is_over(now) {
            return self.to;
        }
        let share = ((now - self.since) / self.lasts).max(0.0) as f32;
        self.from + (self.to - self.from) * motion::bezier([0.42, 0.42 * self.slope, 0.58, 1.0], share)
    }

    /// How far it went since it was last asked.
    pub fn step(&mut self, now: f64) -> f32 {
        let at = self.at(now);
        at - std::mem::replace(&mut self.given, at)
    }

    pub fn is_over(&self, now: f64) -> bool {
        now >= self.since + self.lasts
    }
}

/// How far these lines go on a page this tall.
fn far(lines: Vec2, reach: Reach, tall: f32) -> Vec2 {
    let down = if reach.by_screen { tall * KEPT } else { reach.points.y };
    lines * vec2(reach.points.x, down)
}

/// Whether a person turns a wheel that has notches. What a touchpad says in parts of a line is where the fingers are,
/// and has a momentum of its own. macOS tells the two apart by itself.
fn has_notches(lines: Vec2) -> bool {
    cfg!(target_os = "macos") || (lines.x.fract() == 0.0 && lines.y.fract() == 0.0)
}

/// Whether what reads the window to a person scrolls a page for them.
pub fn is_reader(event: &Event) -> bool {
    matches!(event, Event::AccessKitActionRequest(asked)
        if matches!(asked.action, Action::ScrollUp | Action::ScrollDown | Action::ScrollIntoView))
}

/// Whether the keys of this frame moved what is under the pointer.
pub fn keyed(ctx: &Context) -> bool {
    ctx.data(|data| data.get_temp(Id::unique("keyed"))).unwrap_or(false)
}

/// How far the pages of one window have to go.
#[derive(Default)]
struct Ways {
    ways: [Ease; 2],
    /// What goes at once.
    now: Vec2,
}

/// Turns what the system says of the wheel into how far a page goes. The small window over the icon is drawn within a
/// frame of the large one, which would take what was turned there.
#[derive(Default)]
pub struct Wheel(HashMap<ViewportId, Ways>);

impl Ways {
    fn turn(&mut self, by: Vec2, at_once: bool, (time, lead): (f64, f64)) {
        if at_once {
            self.now += by;
            return;
        }
        for (way, by) in self.ways.iter_mut().zip([by.x, by.y]).filter(|(_, by)| *by != 0.0) {
            way.add(by, time, lead);
        }
    }
}

/// How far a key goes on a page this tall.
fn pressed(key: Key, held: Modifiers, tall: f32) -> Option<f32> {
    let by = match key {
        Key::PageUp => tall * KEPT,
        Key::PageDown => -tall * KEPT,
        Key::Space if held == Modifiers::SHIFT => return Some(tall * KEPT),
        Key::Space => -tall * KEPT,
        Key::Home => END,
        Key::End => -END,
        Key::ArrowUp => ARROW,
        Key::ArrowDown => -ARROW,
        _ => return None,
    };
    held.is_none().then_some(by)
}

impl Plugin for Wheel {
    fn debug_name(&self) -> &'static str {
        "wheel"
    }

    fn setup(&mut self, ctx: &Context) {
        calm::follow(ctx);
    }

    fn input_hook(&mut self, ctx: &Context, input: &mut RawInput) {
        let (options, last) = (ctx.options(|options| options.input_options), ctx.input(|input| input.time));
        let time = input.time.unwrap_or(last + f64::from(input.predicted_dt));
        let when = (time, f64::from(input.predicted_dt).min(1.0 / 60.0));
        let tall = input.screen_rect.unwrap_or_else(|| ctx.content_rect()).height() - TOP;
        let still = motion::is_still(ctx);
        let ways = self.0.entry(input.viewport_id).or_default();
        let (mut zooms, mut goes) = (false, false);
        for event in &input.events {
            match event {
                Event::MouseWheel { unit: MouseWheelUnit::Line, delta, modifiers, .. } => {
                    if modifiers.matches_any(options.zoom_modifier) {
                        zooms = true;
                        continue;
                    }
                    goes = true;
                    let mut by = far(*delta, calm::reach(tall), tall);
                    if modifiers.matches_any(options.horizontal_scroll_modifier) {
                        by = vec2(by.x + by.y, 0.0);
                    }
                    ways.turn(by, still || !has_notches(*delta), when);
                }
                Event::WindowFocused(true) => calm::follow(ctx),
                _ => {}
            }
        }
        // egui goes its own way with what it is given for a line: it gets nothing but what zooms.
        let speed = if zooms { egui::InputOptions::default().line_scroll_speed } else { 0.0 };
        if zooms && goes {
            input.events.retain(|event| {
                !matches!(event, Event::MouseWheel { unit: MouseWheelUnit::Line, modifiers, .. }
                    if !modifiers.matches_any(options.zoom_modifier))
            });
        }
        if options.line_scroll_speed != speed {
            ctx.options_mut(|options| options.input_options.line_scroll_speed = speed);
        }
        // A page has the keys when nothing else does.
        let free = ctx.memory(|memory| memory.focused().is_none() && memory.top_modal_layer().is_none())
            && !egui::Popup::is_any_open(ctx);
        let keys = input.events.iter().filter_map(|event| match event {
            Event::Key { key, pressed: true, modifiers, .. } if free => pressed(*key, *modifiers, tall),
            _ => None,
        });
        let by = keys.sum::<f32>();
        if by != 0.0 {
            ways.turn(vec2(0.0, by), still, when);
        }
        if keyed(ctx) != (by != 0.0) {
            ctx.data_mut(|data| data.insert_temp(Id::unique("keyed"), by != 0.0));
        }
    }

    fn on_begin_pass(&mut self, ui: &mut Ui) {
        let time = ui.input(|input| input.time);
        let Some(Ways { ways, now }) = self.0.get_mut(&ui.ctx().viewport_id()) else { return };
        let by = std::mem::take(now) + vec2(ways[0].step(time), ways[1].step(time));
        if by != Vec2::ZERO {
            ui.input_mut(|input| input.smooth_scroll_delta += by);
        }
        if ways.iter().any(|way| !way.is_over(time)) {
            ui.ctx().request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{MouseWheelSource, ScrollArea, TouchPhase, pos2};

    const TALL: f32 = 600.0;

    fn turned(lines: f32) -> Event {
        let (unit, phase, source) = (MouseWheelUnit::Line, TouchPhase::Move, MouseWheelSource::Unknown);
        Event::MouseWheel { unit, delta: vec2(0.0, lines), phase, source, modifiers: Modifiers::NONE }
    }

    /// One frame of a long page: where it is, and whether another frame is asked for.
    fn frame(ctx: &Context, time: f64, events: Vec<Event>) -> (f32, bool) {
        let screen = egui::Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, TALL));
        let input = RawInput {
            screen_rect: Some(screen),
            time: Some(time),
            predicted_dt: 1.0 / 240.0,
            events,
            ..RawInput::default()
        };
        let mut at = 0.0;
        let output = ctx.run_ui(input, |ui| {
            at = ScrollArea::vertical().show(ui, |ui| ui.allocate_space(vec2(100.0, 9000.0))).state.clamped_offset().y;
        });
        let soon = output.viewport_output.values().any(|view| view.repaint_delay.is_zero());
        output.drop_without_applying_deltas();
        (at, soon)
    }

    /// A page under the pointer, at rest.
    fn page() -> Context {
        let ctx = Context::default();
        ctx.add_plugin(Wheel::default());
        // Whatever the computer of the test asks for.
        motion::hold(&ctx, false);
        for nth in 0..4 {
            frame(&ctx, f64::from(nth) * 0.01, vec![Event::PointerMoved(pos2(50.0, 50.0))]);
        }
        ctx
    }

    fn notch() -> f32 {
        far(vec2(0.0, 1.0), calm::reach(TALL - TOP), TALL - TOP).y
    }

    #[test]
    fn a_notch_beside_one_that_zooms_goes_as_far_as_alone() {
        let end = |events: Vec<Event>| {
            let (ctx, mut time) = (page(), 1.0);
            let (mut at, mut soon) = frame(&ctx, time, events);
            let mut larger = ctx.input(|input| input.zoom_delta());
            while soon && time < 3.0 {
                time += 0.01;
                (at, soon) = frame(&ctx, time, Vec::new());
                larger *= ctx.input(|input| input.zoom_delta());
            }
            (at, larger)
        };
        let mut zooms = turned(-1.0);
        if let Event::MouseWheel { modifiers, .. } = &mut zooms {
            *modifiers = Modifiers::COMMAND;
        }
        let (_, alone) = end(vec![zooms.clone()]);
        let (at, larger) = end(vec![zooms, turned(-1.0)]);
        assert!((at - notch()).abs() < 0.1, "{at}");
        assert!(alone < 0.99 && (larger - alone).abs() < 0.001, "{larger} for {alone}");
    }

    #[test]
    fn a_notch_goes_as_far_as_in_a_browser_and_takes_as_long_at_any_rate() {
        for rate in [60.0, 240.0] {
            let ctx = page();
            let (mut at, mut soon) = frame(&ctx, 1.0, vec![turned(-1.0)]);
            assert!(at > 0.0 && at < notch() / 2.0, "the first frame went {at}");
            let mut time = 1.0;
            while soon && time < 2.0 {
                time += 1.0 / rate;
                let before = at;
                (at, soon) = frame(&ctx, time, Vec::new());
                assert!(at >= before, "it went back");
            }
            assert!((at - notch()).abs() < 0.1, "{at} is not {}", notch());
            assert!((1.15..1.26).contains(&time), "it took {time} at {rate} frames a second");
        }
    }

    #[test]
    fn notches_add_up() {
        let ctx = page();
        let mut time = 1.0;
        for _ in 0..5 {
            frame(&ctx, time, vec![turned(-1.0)]);
            time += 0.03;
        }
        while time < 2.0 {
            frame(&ctx, time, Vec::new());
            time += 1.0 / 240.0;
        }
        let at = frame(&ctx, time, Vec::new()).0;
        assert!((at - 5.0 * notch()).abs() < 0.5, "{at} after five");
    }

    #[test]
    #[cfg(not(target_os = "macos"))]
    fn a_touchpad_moves_the_page_with_the_fingers() {
        let ctx = page();
        let at = frame(&ctx, 1.0, vec![turned(-0.25)]).0;
        assert!((at - notch() / 4.0).abs() < 0.1, "{at}");
    }

    #[test]
    fn nothing_glides_for_who_asked_for_no_motion() {
        let ctx = page();
        motion::hold(&ctx, true);
        let at = frame(&ctx, 1.0, vec![turned(-1.0)]).0;
        assert!((at - notch()).abs() < 0.1, "{at}");
    }

    #[test]
    fn the_keys_move_the_page_that_nothing_else_has() {
        let ctx = page();
        let key = |key| {
            vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]
        };
        let rest = |time: f64| {
            for nth in 1..60 {
                frame(&ctx, time + f64::from(nth) * 0.01, Vec::new());
            }
            frame(&ctx, time + 0.7, Vec::new()).0
        };
        frame(&ctx, 1.0, key(Key::PageDown));
        assert!((rest(1.0) - (TALL - TOP) * KEPT).abs() < 0.5);
        frame(&ctx, 2.0, key(Key::End));
        assert!((rest(2.0) - (9000.0 - TALL)).abs() < 0.5);
        frame(&ctx, 3.0, key(Key::Home));
        assert!(rest(3.0) < 0.5);
    }

    #[test]
    fn windows_says_how_far_a_notch_goes() {
        let points = Vec2::splat(100.0);
        assert_eq!(far(vec2(0.0, -2.0), Reach { points, by_screen: false }, TALL).y, -200.0);
        assert_eq!(far(vec2(0.0, -1.0), Reach { points, by_screen: true }, TALL).y, -525.0);
    }
}
