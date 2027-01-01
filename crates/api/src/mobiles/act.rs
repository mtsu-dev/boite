//! What is done to a phone from here.

use super::{Key, Touch};
use crate::none;
use serde::{Deserialize, Serialize};

/// The furthest pixel, of any screen.
const FURTHEST: u32 = 16_384;
const LONGEST_TEXT: usize = 500;
const LONGEST_COPY: usize = 65_000;
const MOST_NOTCHES: f64 = 16.0;

/// In pixels of the screen, as a whole screenshot has them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub x: u32,
    pub y: u32,
}

/// What a finger, a keyboard or a mouse does.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", rename_all_fields = "camelCase")]
pub enum Act {
    Tap(Point),
    Swipe {
        from: Point,
        to: Point,
        #[serde(default, skip_serializing_if = "none")]
        duration_ms: Option<u32>,
    },
    Text {
        text: String,
    },
    Key {
        key: Key,
    },
    /// One finger of a drag. Only while the device [plays](Stream), as the next two.
    Touch {
        action: Touch,
        #[serde(flatten)]
        at: Point,
        #[serde(default, skip_serializing_if = "none")]
        pointer_id: Option<u8>,
    },
    /// In notches of a wheel. What is below shows for a positive `dy`.
    Scroll {
        #[serde(flatten)]
        at: Point,
        dx: f64,
        dy: f64,
    },
    /// Its clipboard takes this text, and gives it to the field that is typed in.
    Clipboard {
        text: String,
        #[serde(default, skip_serializing_if = "none")]
        paste: Option<bool>,
    },
}

impl Act {
    pub fn word(&self) -> &'static str {
        match self {
            Self::Tap(_) => "tap",
            Self::Swipe { .. } => "swipe",
            Self::Text { .. } => "text",
            Self::Key { .. } => "key",
            Self::Touch { .. } => "touch",
            Self::Scroll { .. } => "scroll",
            Self::Clipboard { .. } => "clipboard",
        }
    }

    /// Says what is wrong with it.
    pub fn check(&self) -> Result<(), String> {
        let on_screen = |points: &[&Point]| points.iter().all(|at| at.x <= FURTHEST && at.y <= FURTHEST);
        let turns = |notches: &f64| notches.abs() <= MOST_NOTCHES;
        let (is_right, expected) = match self {
            Self::Tap(at) => {
                (on_screen(&[at]), format!("tap needs x and y in screen pixels, integers from 0 to {FURTHEST}"))
            }
            Self::Swipe { from, to, duration_ms } => {
                let lasts = duration_ms.is_none_or(|time| (1..=5000).contains(&time));
                let expected = "swipe needs from and to in screen pixels and a durationMs from 1 to 5000";
                (on_screen(&[from, to]) && lasts, expected.into())
            }
            Self::Text { text } => {
                let fits = (1..=LONGEST_TEXT).contains(&text.encode_utf16().count());
                let expected = format!("device text must be 1 to {LONGEST_TEXT} characters with no control characters");
                (fits && !text.contains(char::is_control), expected)
            }
            Self::Key { .. } => (true, String::new()),
            Self::Touch { at, pointer_id, .. } => {
                let expected = "touch needs an action (down, move, up, cancel), x and y in screen pixels and a \
                                pointerId from 0 to 9";
                (on_screen(&[at]) && pointer_id.is_none_or(|finger| finger <= 9), expected.into())
            }
            Self::Scroll { at, dx, dy } => {
                let expected = "scroll needs x and y in screen pixels and dx and dy from";
                let is_right = on_screen(&[at]) && turns(dx) && turns(dy);
                (is_right, format!("{expected} -{MOST_NOTCHES} to {MOST_NOTCHES}"))
            }
            Self::Clipboard { text, .. } => {
                let expected = format!("device clipboard text must be at most {LONGEST_COPY} characters");
                (text.encode_utf16().count() <= LONGEST_COPY, expected)
            }
        };
        if is_right { Ok(()) } else { Err(expected) }
    }
}
