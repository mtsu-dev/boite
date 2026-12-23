//! The rows that a Dexter model says, played one after the other with a mouse.
//!
//! Derived from Dexter by Steelman Labs (<https://github.com/Steelman-Labs/dexter>, commit 959f53a5), licensed under
//! the Apache License, Version 2.0; see THIRD_PARTY_NOTICES.md. Modified for Boite.

use super::wire::{Config, Feel, Part, Steps};
use api::desktop::Until;
use host::desktop::Motion;

/// The most a wheel turns at once, whatever a server says.
const NOTCHES: f64 = 100.0;

/// Rows, and the frame that the first of them is for.
struct Step {
    from: i64,
    rows: Vec<[f64; 5]>,
}

impl Step {
    /// The frame after the last one.
    fn end(&self) -> i64 {
        self.from + self.rows.len() as i64
    }

    /// Whether a button goes down twice in it.
    fn is_double(&self) -> bool {
        [2, 3].into_iter().any(|button| {
            let is_down = |row: &[f64; 5]| row[button] >= 0.5;
            let first = self.rows.first().is_some_and(is_down);
            let presses = self.rows.windows(2).filter(|two| !is_down(&two[0]) && is_down(&two[1])).count();
            presses + usize::from(first) > 1
        })
    }
}

pub struct Player {
    feel: Feel,
    stride: i64,
    /// What the model sees of the screen: its places are parts of this.
    part: Part,
    until: Until,
    steps: Vec<Step>,
    /// Where the model has the mouse. It stays there until the model means another place.
    held: Option<[f64; 2]>,
    down: [bool; 2],
    /// Where the mouse went last.
    went: Option<(i32, i32)>,
    /// What the wheel has yet to turn: less than a notch.
    wheel: f64,
    /// The most it was turned since the model heard of it.
    turned: f64,
    played: i64,
    asked: Option<i64>,
    asked_before: Option<i64>,
    is_waiting: bool,
    /// The first frame that can ask for more.
    asks_from: i64,
    /// Whether a button went up where that is the end.
    pub is_released: bool,
}

impl Player {
    pub fn new(config: &Config, part: Part, until: Until) -> Self {
        Self {
            feel: config.play,
            stride: config.stride(),
            part,
            until,
            steps: vec![],
            held: None,
            down: [false; 2],
            went: None,
            wheel: 0.0,
            turned: 0.0,
            played: -1,
            asked: None,
            asked_before: None,
            is_waiting: false,
            asks_from: 0,
            is_released: false,
        }
    }

    /// Takes what comes after all it has. Gives the frame after its last row.
    pub fn take(&mut self, steps: Steps, frame: i64) -> i64 {
        let from = self.steps.iter().map(Step::end).fold(frame, i64::max);
        let (delay, step) = (steps.delay(), Step { from, rows: steps.rows });
        let end = step.end();
        self.steps.retain(|step| step.end() > frame);
        // The model has to see both clicks of a double one before it says what comes next.
        self.asks_from = if step.is_double() { end } else { from + (end - from - delay).max(1) };
        self.is_waiting = false;
        self.steps.push(step);
        end
    }

    /// What the mouse does up to a frame. Of those that were missed, only what a button or the wheel does is made up
    /// for.
    pub fn play(&mut self, frame: i64) -> Vec<Motion> {
        let mut motions = vec![];
        for at in self.played + 1..=frame {
            let Some(row) = self.row(at) else { continue };
            if at == frame || self.is_input(&row) {
                motions.push(self.motion(row));
            }
            if self.is_released {
                break;
            }
        }
        self.played = frame;
        motions
    }

    fn row(&mut self, frame: i64) -> Option<[f64; 5]> {
        let step = self.steps.iter().find(|step| (step.from..step.end()).contains(&frame))?;
        let [x, y, left, right, wheel] = step.rows[(frame - step.from) as usize];
        let near = |held: &[f64; 2]| (x - held[0]).hypot(y - held[1]) < self.feel.cursor_deadzone;
        let [x, y] = self.held.filter(near).unwrap_or([x, y]);
        self.held = Some([x, y]);
        Some([x, y, left, right, wheel])
    }

    /// Which buttons it wants down, and how far it turns the wheel.
    fn wants(&self, [_, _, left, right, wheel]: &[f64; 5]) -> ([bool; 2], f64) {
        let turns = wheel.abs() >= self.feel.scroll_threshold;
        ([left, right].map(|button| *button > self.feel.button_threshold), if turns { *wheel } else { 0.0 })
    }

    fn is_input(&self, row: &[f64; 5]) -> bool {
        let (down, wheel) = self.wants(row);
        self.down != [false; 2] || down != [false; 2] || wheel != 0.0
    }

    fn motion(&mut self, row: [f64; 5]) -> Motion {
        let (down, wheel) = self.wants(&row);
        let goes_up = (0..2).any(|button| self.down[button] && !down[button]);
        self.down = down;
        self.wheel += wheel * self.feel.scroll_gain;
        let notches = self.wheel.trunc();
        self.wheel -= notches;
        if wheel.abs() > self.turned.abs() {
            self.turned = wheel;
        }
        let mut to = place(&row, self.part);
        if goes_up {
            // What was pressed is let go of where it was, and not where the model is by now.
            to = self.went.unwrap_or(to);
            self.is_released = self.until == Until::Release;
        }
        self.went = Some(to);
        Motion { to, down, notches: notches.clamp(-NOTCHES, NOTCHES) as i32 }
    }

    /// What the model is told of the mouse at a frame, and whether it is asked what comes next.
    pub fn told(&mut self, frame: i64, (x, y): (i32, i32)) -> ([f64; 5], bool) {
        let is_due = !self.is_waiting && frame >= self.asks_from;
        let asks = self.asked.is_none_or(|asked| is_due && frame - asked >= self.stride);
        if asks {
            self.asked_before = self.asked.replace(frame);
            self.is_waiting = true;
        }
        let of = |at: i32, from: i32, side: i32| (f64::from(at - from) / f64::from(side)).clamp(0.0, 1.0);
        let Part { x: left, y: top, w, h } = self.part;
        let [left_down, right_down] = self.down.map(|is_down| f64::from(u8::from(is_down)));
        ([of(x, left, w), of(y, top, h), left_down, right_down, std::mem::take(&mut self.turned)], asks)
    }

    /// The question of the last frame was never sent.
    pub fn unasked(&mut self) {
        self.asked = self.asked_before;
        self.is_waiting = false;
    }
}

/// A place the model says, in pixels of the screen.
fn place([x, y, ..]: &[f64; 5], part: Part) -> (i32, i32) {
    let at = |share: f64, from: i32, side: i32| {
        let at = from + (share.clamp(0.0, 1.0) * f64::from(side)).round() as i32;
        at.min(from + side - 1)
    };
    (at(*x, part.x, part.w), at(*y, part.y, part.h))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    const PART: Part = Part { x: 0, y: 0, w: 200, h: 100 };

    fn player(until: Until, deadzone: f64) -> Player {
        let config = json!({
            "protocol_version": 106,
            "control_hz": 30,
            "image_schedule": { "request_stride": 4, "image_on_every_capture": true },
            "play": {
                "button_threshold": 0.5, "cursor_deadzone": deadzone, "scroll_threshold": 0.5, "scroll_gain": 0.5,
            },
            "combine": { "name": "play_steps" },
            "allowed_features": [],
        });
        Player::new(&serde_json::from_value(config).unwrap(), PART, until)
    }

    fn steps(rows: &[[f64; 5]]) -> Steps {
        let steps: Value = json!({ "session_id": "here", "rows": rows, "first_frame_id": 1, "read_frame_id": 0 });
        serde_json::from_value(steps).unwrap()
    }

    const REST: [f64; 5] = [0.5, 0.5, 0.0, 0.0, 0.0];
    const PRESS: [f64; 5] = [0.5, 0.5, 1.0, 0.0, 0.0];

    #[test]
    fn a_button_goes_up_where_it_was_pressed_and_that_can_be_the_end() {
        let away = [0.9, 0.9, 0.0, 0.0, 0.0];
        for (until, is_over) in [(Until::Release, true), (Until::Done, false)] {
            let mut player = player(until, 0.0);
            assert_eq!(player.take(steps(&[REST, PRESS, away, away]), 0), 4);
            assert_eq!(player.play(0), [Motion { to: (100, 50), down: [false; 2], notches: 0 }]);
            // It was late: the press is made up for.
            let motions = player.play(3);
            assert_eq!(motions[0], Motion { to: (100, 50), down: [true, false], notches: 0 });
            assert_eq!(motions[1], Motion { to: (100, 50), down: [false; 2], notches: 0 });
            assert_eq!((player.is_released, motions.len()), (is_over, if is_over { 2 } else { 3 }));
        }
    }

    #[test]
    fn the_model_is_asked_again_before_its_rows_end_but_after_a_double_click() {
        let mut one = player(Until::Done, 0.0);
        assert!(one.told(0, (0, 0)).1 && !one.told(1, (0, 0)).1, "it waits for the answer");
        one.take(steps(&[REST; 8]), 2);
        let asks: Vec<_> = (2..12).filter(|frame| one.told(*frame, (0, 0)).1).collect();
        assert_eq!(asks, [9], "one frame before the end, for the model saw one less");
        one.unasked();
        assert!(one.told(12, (0, 0)).1, "that question was lost");

        let mut two = player(Until::Done, 0.0);
        assert!(two.told(0, (0, 0)).1);
        two.take(steps(&[PRESS, REST, PRESS, REST, REST, REST]), 1);
        assert_eq!((1..12).find(|frame| two.told(*frame, (0, 0)).1), Some(7));
    }

    #[test]
    fn a_mouse_that_trembles_stays_and_a_wheel_turns_by_whole_notches() {
        let mut player = player(Until::Done, 0.1);
        let near = [0.55, 0.5, 0.0, 0.0, 0.4];
        let turn = [0.8, 0.5, 0.0, 0.0, 1.0];
        player.take(steps(&[REST, near, turn, turn, turn]), 0);
        let motions: Vec<_> = (0..5).flat_map(|frame| player.play(frame)).map(|one| (one.to.0, one.notches)).collect();
        assert_eq!(motions, [(100, 0), (100, 0), (160, 0), (160, 1), (160, 0)]);
        let (state, _) = player.told(4, (50, 100));
        assert_eq!(state, [0.25, 1.0, 0.0, 0.0, 1.0]);
        assert_eq!(player.told(5, (50, 100)).0[4], 0.0, "it heard of that");
        assert!(player.play(6).is_empty(), "nothing is left to do");
    }
}
