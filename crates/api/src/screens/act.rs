//! What is done on a screen from here.

use serde::{Deserialize, Serialize};

pub use crate::mobiles::Point;

/// The furthest pixel, of any screen.
const FURTHEST: u32 = 16_384;
const LONGEST_TEXT: usize = 500;
const LONGEST_KEY: usize = 32;
const MOST_NOTCHES: i32 = 16;

/// What a mouse or a keyboard does, in pixels of the screen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Act {
    Move(Point),
    Button {
        /// 1 is the left one, 2 the middle one and 3 the right one.
        button: u8,
        down: bool,
        #[serde(flatten)]
        at: Point,
    },
    /// In notches of a wheel. What is below shows for a positive `dy`.
    Scroll {
        #[serde(flatten)]
        at: Point,
        dx: i32,
        dy: i32,
    },
    /// A key goes down or up by its name in X11: `w`, `Shift_L`, `space`.
    Key {
        key: String,
        down: bool,
    },
    Text {
        text: String,
    },
}

impl Act {
    /// Says what is wrong with it, and nothing of what was typed.
    pub fn check(&self) -> Result<(), String> {
        let is_on_screen = |at: &Point| at.x <= FURTHEST && at.y <= FURTHEST;
        let turns = |notches: &i32| (-MOST_NOTCHES..=MOST_NOTCHES).contains(notches);
        let (is_right, expected) = match self {
            Self::Move(at) => {
                (is_on_screen(at), format!("move needs x and y in screen pixels, integers from 0 to {FURTHEST}"))
            }
            Self::Button { button, at, .. } => {
                let is_right = (1..=3).contains(button) && is_on_screen(at);
                (is_right, "button needs a button from 1 to 3 and x and y in screen pixels".into())
            }
            Self::Scroll { at, dx, dy } => {
                let expected = "scroll needs x and y in screen pixels and dx and dy in whole notches, from";
                let is_right = is_on_screen(at) && turns(dx) && turns(dy);
                (is_right, format!("{expected} -{MOST_NOTCHES} to {MOST_NOTCHES}"))
            }
            Self::Key { key, .. } => {
                let is_name =
                    key.len() <= LONGEST_KEY && key.bytes().all(|it| it.is_ascii_alphanumeric() || it == b'_');
                let is_letter = key.chars().count() == 1 && !key.contains(char::is_control);
                (!key.is_empty() && (is_name || is_letter), "key needs the X11 name of a key or one character".into())
            }
            Self::Text { text } => {
                let fits = (1..=LONGEST_TEXT).contains(&text.encode_utf16().count());
                let expected = format!("text must be 1 to {LONGEST_TEXT} characters with no control characters");
                (fits && !text.contains(char::is_control), expected)
            }
        };
        if is_right { Ok(()) } else { Err(expected) }
    }
}
