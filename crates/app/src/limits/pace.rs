//! Whether an account is used faster than its window lasts. The estimate is that of an even use since the window began:
//! it knows nothing of the nights, nor of what comes.

use super::reads::State;
use crate::{sheet::Setter, texts::Text, words::Words};
use api::{Time, accounts::Window};
use egui::{Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};

/// Where an even use would have the end of the bar.
const LINE: Text = Text("An even use would leave {}%", "Un usage régulier laisserait {}\u{a0}%");
const EVEN: Text = Text("On pace", "Dans le rythme");
const AHEAD: Text = Text("{}% ahead of pace", "{}\u{a0}% en avance");
const UNTIL: Text = Text("{}, runs out around {}", "{}, épuisé vers {}");
const SPARE: Text = Text("{}% unused so far", "{}\u{a0}% de marge");

const HOUR: i64 = 3_600_000;
/// Nothing is said of a window this young, nor of a distance this small.
const YOUNG: f64 = 0.05;
const CLOSE: f64 = 5.0;
/// How far the clock of another machine may be from this one.
const DRIFT: i64 = 10 * 60_000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Verdict {
    Even,
    /// By so many points, and when nothing is left at this speed: before it opens again.
    Ahead(f64, Time),
    Spare(f64),
    /// Much was used at once, too early to say where that goes.
    Early,
    /// Nothing is left already.
    Spent,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pace {
    /// How much of the time is left, of a hundred: where the line stands on the bar.
    pub line: f64,
    pub verdict: Verdict,
}

impl Pace {
    /// Nothing when the window says not how long it is or when it opens again, or when that is past.
    pub fn of(window: &Window, now: Time) -> Option<Self> {
        let (length, reset) = (window.duration_ms.filter(|length| *length > 0)?, window.resets_at?);
        let left = reset.0 - now.0;
        if left <= 0 || left > length + DRIFT {
            return None;
        }
        let left = left.min(length);
        let gone = (length - left) as f64;
        let share = gone / length as f64;
        let used = window.used_percent.clamp(0.0, 100.0);
        let ahead = used - share * 100.0;
        let verdict = if used >= 100.0 {
            Verdict::Spent
        } else if ahead.abs() <= CLOSE {
            Verdict::Even
        } else if share < YOUNG {
            Verdict::Early
        } else if ahead > 0.0 {
            Verdict::Ahead(ahead, Time(now.0 + (gone * (100.0 - used) / used) as i64))
        } else {
            Verdict::Spare(-ahead)
        };
        Some(Self { line: (1.0 - share) * 100.0, verdict })
    }

    /// The same of what is shown now. What an account said before it stopped to answer is of another moment.
    pub fn shown(window: &Window, state: State) -> Option<Self> {
        Self::of(window, Time::now()).filter(|_| state != State::Old)
    }

    /// How long until nothing is left, when that comes before the window opens again.
    pub const fn ends_in(&self, now: Time) -> Option<i64> {
        match self.verdict {
            Verdict::Ahead(_, at) => Some(at.0 - now.0),
            _ => None,
        }
    }

    /// In words. The short ones leave out when it ends.
    pub fn said(&self, words: &Words, short: bool) -> Option<String> {
        let points = |points: f64| words.share(points.round());
        Some(match self.verdict {
            Verdict::Even => words.say(EVEN).into(),
            Verdict::Ahead(by, at) => {
                let ahead = words.fill(AHEAD, points(by));
                if short {
                    ahead
                } else {
                    words.say(UNTIL).replacen("{}", &ahead, 1).replacen("{}", &words.opens(at), 1)
                }
            }
            Verdict::Spare(by) => words.fill(SPARE, points(by)),
            Verdict::Early | Verdict::Spent => return None,
        })
    }
}

/// Within the hour.
pub const fn is_soon(ends_in: i64) -> bool {
    ends_in <= HOUR
}

/// The line of an even use, over this bar. It says what it is.
pub fn line(ui: &Ui, set: &Setter, track: Rect, (id, share): (&str, f64)) {
    let thick = track.height();
    let half = if thick < 6.0 { 0.75 } else { 1.0 };
    let over = if thick < 6.0 { 1.0 } else { 2.0 };
    let at = track.left() + (track.width() * share as f32 / 100.0).clamp(half, track.width() - half);
    let line = Rect::from_min_max(pos2(at - half, track.top() - over), pos2(at + half, track.bottom() + over));
    // The bar stops short of it on both sides, or it would be lost in the colour.
    let around = Rect::from_min_max(pos2(line.left() - 1.0, track.top()), pos2(line.right() + 1.0, track.bottom()));
    ui.painter().rect_filled(around.intersect(track), 0, set.theme.surface_3);
    ui.painter().rect_filled(line, 0, set.theme.foreground);
    let said = set.words.fill(LINE, set.words.share(share.round()));
    let line = ui.interact(line.expand2(vec2(4.0, 3.0)), ui.scope_id().with(("line", id)), Sense::hover());
    line.widget_info(|| WidgetInfo::labeled(Role::Label, true, &said));
    line.on_hover_text(said);
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000_000;
    const MINUTE: i64 = 60_000;
    const FIVE: i64 = 5 * HOUR;
    const WEEK: i64 = 7 * 24 * HOUR;
    const MONTH: i64 = 30 * 24 * HOUR;

    /// A window of this length that ends in so long, and what is used of it.
    fn of(length: i64, ends_in: i64, used_percent: f64) -> Option<Pace> {
        let window = Window {
            id: "w".into(),
            label: "W".into(),
            used_percent,
            resets_at: Some(Time(NOW + ends_in)),
            duration_ms: Some(length),
            primary: None,
            outside_percent: None,
        };
        Pace::of(&window, Time(NOW))
    }

    // The same cases are in `quota-pace.test.ts`.
    #[test]
    fn a_window_is_told_by_an_even_use_of_its_time() {
        let verdict = |length, ends_in, used| of(length, ends_in, used).unwrap().verdict;
        let ahead = |by, ends_in| Verdict::Ahead(by, Time(NOW + ends_in));
        for length in [FIVE, WEEK, MONTH] {
            // Just begun, whatever was used.
            assert_eq!(of(length, length, 0.0), Some(Pace { line: 100.0, verdict: Verdict::Even }));
            assert_eq!(verdict(length, length / 100 * 96, 40.0), Verdict::Early);
            // Half of it.
            assert_eq!(of(length, length / 2, 50.0), Some(Pace { line: 50.0, verdict: Verdict::Even }));
            assert_eq!((verdict(length, length / 2, 55.0), verdict(length, length / 2, 45.0)), {
                (Verdict::Even, Verdict::Even)
            });
            assert_eq!(verdict(length, length / 2, 80.0), ahead(30.0, length / 8));
            assert_eq!(verdict(length, length / 2, 30.0), Verdict::Spare(20.0));
            // Almost over.
            let Verdict::Ahead(by, at) = verdict(length, length / 10, 96.0) else { panic!() };
            assert!((by - 6.0).abs() < 1e-6 && at.0 < NOW + length / 10);
            let Verdict::Spare(by) = verdict(length, length / 10, 60.0) else { panic!() };
            assert!((by - 30.0).abs() < 1e-6);
            // Nothing is left, and what is past says nothing.
            assert_eq!(verdict(length, length / 2, 100.0), Verdict::Spent);
            assert_eq!((of(length, 0, 40.0), of(length, -MINUTE, 40.0)), (None, None));
            // The clock of the machine that says it is a few minutes ahead of this one, or its window is not that long.
            assert_eq!(of(length, length + 4 * MINUTE, 0.0).unwrap().line, 100.0);
            assert_eq!(of(length, length + 60 * MINUTE, 0.0), None);
        }
        let mut window = Window {
            id: "w".into(),
            label: "W".into(),
            used_percent: 50.0,
            resets_at: None,
            duration_ms: Some(FIVE),
            primary: None,
            outside_percent: None,
        };
        assert_eq!(Pace::of(&window, Time(NOW)), None);
        (window.resets_at, window.duration_ms) = (Some(Time(NOW + HOUR)), None);
        assert_eq!(Pace::of(&window, Time(NOW)), None);
    }

    #[test]
    fn it_is_said_in_both_languages() {
        let (english, french) = (Words::of("en_GB"), Words::of("fr-FR"));
        let said = |verdict, short| {
            let pace = Pace { line: 50.0, verdict };
            (pace.said(english, short).unwrap(), pace.said(french, short).unwrap())
        };
        assert_eq!(said(Verdict::Even, false), ("On pace".into(), "Dans le rythme".into()));
        assert_eq!(said(Verdict::Spare(20.2), false), ("20% unused so far".into(), "20\u{a0}% de marge".into()));
        let ends = Time::now();
        assert_eq!(said(Verdict::Ahead(12.0, ends), true), ("12% ahead of pace".into(), "12\u{a0}% en avance".into()));
        assert_eq!(said(Verdict::Ahead(12.0, ends), false), {
            let (one, other) = (english.opens(ends), french.opens(ends));
            (format!("12% ahead of pace, runs out around {one}"), format!("12\u{a0}% en avance, épuisé vers {other}"))
        });
    }
}
