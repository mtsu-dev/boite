//! The notifications of a phone, which are yet to come: nothing is shown, and nothing is said to be missing.

use super::Desk;

pub fn desk() -> Desk {
    Box::new(|_, _| {})
}
