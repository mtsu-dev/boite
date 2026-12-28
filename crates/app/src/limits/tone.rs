//! How near its end a limit is, by a colour: green, then yellow, then red. The figure beside it says the same.

use super::{
    pace::{self, Pace},
    reads::State,
};
use crate::{
    motion::{is_still, takes},
    popover::full,
    sheet::Setter,
    theme::Theme,
};
use api::{Time, accounts::Window};
use egui::{Color32, Rect, Role, Sense, Ui, WidgetInfo, lerp};

/// What is left, in points, when it is yellow and when it is red.
const LOW: f64 = 30.0;
const END: f64 = 10.0;
/// How long a bar takes to its new share and to its colour, and half a breath of one that waits.
const TURN: f32 = 0.22;
const BREATH: f64 = 1.1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tone {
    Well,
    Low,
    /// Almost nothing is left, or nothing at all.
    End,
}

impl Tone {
    /// By what is left, or sooner when it ends before it opens again.
    pub fn of(window: &Window, pace: Option<Pace>, now: Time) -> Self {
        let by_share = match super::left(window) {
            ..=END => Self::End,
            ..=LOW => Self::Low,
            _ => Self::Well,
        };
        let by_pace = match pace.and_then(|pace| pace.ends_in(now)) {
            Some(ends_in) if pace::is_soon(ends_in) => Self::End,
            Some(_) => Self::Low,
            None => Self::Well,
        };
        by_share.max(by_pace)
    }

    /// That of a window which is shown so.
    pub fn shown(window: &Window, state: State) -> Self {
        Self::of(window, Pace::shown(window, state), Time::now())
    }

    pub const fn bar(self, theme: &Theme) -> Color32 {
        match self {
            Self::Well => theme.success,
            Self::Low => theme.low,
            Self::End => theme.danger,
        }
    }

    /// The same for a figure, which is read on light paper too.
    pub fn text(self, theme: &Theme) -> Color32 {
        self.bar(theme).lerp_to_gamma(theme.foreground, 0.42)
    }
}

/// What is left of its colour while it waits.
fn grey(ink: Color32) -> Color32 {
    let [r, g, b, a] = ink.to_array();
    let light = 0.213 * f32::from(r) + 0.715 * f32::from(g) + 0.072 * f32::from(b);
    let [r, g, b] = [r, g, b].map(|part| lerp(light..=f32::from(part), 0.15) as u8);
    Color32::from_rgba_premultiplied(r, g, b, a)
}

/// The track of a window with what is left of it. While it waits it is grey, and breathes.
pub fn bar(ui: &Ui, set: &Setter, track: Rect, window: &Window, label: &str, state: State) {
    let waits = state == State::Waits;
    let share = super::left(window);
    // The same one when its share is another: that is what moves.
    let said = ui.interact(track, ui.scope_id().with(("limit", &window.id)), Sense::hover());
    let pace = Pace::shown(window, state);
    let mut name = format!("{label}: {}", set.words.fill(super::LEFT, set.words.share(share)));
    if let Some(said) = pace.and_then(|pace| pace.said(set.words, false)) {
        name = format!("{name} · {said}");
    }
    said.widget_info(|| WidgetInfo::labeled(Role::ProgressIndicator, true, &name));
    if waits {
        ui.ctx().accesskit_node_builder(said.id, |node| node.set_busy());
    }
    let turn = takes(ui.ctx(), TURN);
    let share = ui.ctx().animate_value_with_time(said.id, share as f32 / 100.0, turn);
    let greyed = ui.ctx().animate_value_with_time(said.id.with("waits"), f32::from(u8::from(waits)), turn);
    let tone = Tone::of(window, pace, Time::now()).bar(set.theme);
    let mut ink = tone.lerp_to_gamma(grey(tone), greyed);
    if waits && !is_still(ui.ctx()) {
        let half = ui.input(|input| input.time) / BREATH % 2.0;
        let deep = 1.0 - (half - 1.0).abs() as f32;
        ink = ink.gamma_multiply(1.0 - 0.55 * greyed * deep * deep * (3.0 - 2.0 * deep));
        ui.ctx().request_repaint_after_secs(1.0 / 60.0);
    }
    let mut ground = set.theme.surface_3;
    if window.used_percent >= 100.0 {
        // Nothing is left to colour: the track says it.
        ground = ground.lerp_to_gamma(set.theme.danger.lerp_to_gamma(grey(set.theme.danger), greyed), 0.35);
    }
    let pale = if state == State::Old { 0.45 } else { 1.0 };
    full(ui, track, share, (ground.gamma_multiply(pale), ink.gamma_multiply(pale)));
    if let Some(pace) = pace {
        pace::line(ui, set, track, (&window.id, pace.line));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_yellow_from_thirty_left_and_red_from_ten() {
        let of = |used_percent| {
            let (id, label) = ("weekly".into(), "Weekly".into());
            let window = Window {
                id,
                label,
                used_percent,
                resets_at: None,
                duration_ms: None,
                primary: None,
                outside_percent: None,
            };
            Tone::of(&window, None, Time(0))
        };
        assert_eq!([0.0, 69.9, 70.0, 89.0, 90.0, 100.0].map(of), {
            use Tone::{End, Low, Well};
            [Well, Well, Low, Low, End, End]
        });
        // Sooner by its pace: yellow when it ends before it opens again, red within the hour.
        let hour = 3_600_000;
        let of = |length: i64, ends_in: i64, used_percent| {
            let window = Window {
                id: "w".into(),
                label: "W".into(),
                used_percent,
                resets_at: Some(Time(ends_in)),
                duration_ms: Some(length),
                primary: None,
                outside_percent: None,
            };
            Tone::of(&window, Pace::of(&window, Time(0)), Time(0))
        };
        assert_eq!(of(168 * hour, 84 * hour, 50.0), Tone::Well);
        assert_eq!(of(168 * hour, 84 * hour, 65.0), Tone::Low);
        assert_eq!(of(5 * hour, 4 * hour, 40.0), Tone::Low);
        assert_eq!(of(5 * hour, 4 * hour, 60.0), Tone::End);
        assert_eq!(of(5 * hour, 5 * hour - 60_000, 60.0), Tone::Well, "it has just begun");
        assert_eq!(grey(Color32::from_rgb(76, 195, 138)), Color32::from_rgb(152, 169, 161));
    }
}
