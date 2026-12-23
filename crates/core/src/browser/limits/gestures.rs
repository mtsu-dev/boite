//! What a person who watches a page may ask of it.

use super::{SIDES, has, is_key, is_page, within};
use crate::error::{Result, refuse};
use api::browser::{Gesture, Point};
use std::ops::RangeInclusive;

/// Of a list that a page shows, as its picker tells it.
const OPTIONS: usize = 1000;
const LABEL: usize = 200;
const TEXT: usize = 20_000;
const KEYS: usize = 64;
/// The sides of the picture that a point is in.
const PICTURE: RangeInclusive<u32> = 1..=16_384;

/// Points of a picture lie in it, and what is typed has an end.
pub fn check_gesture(gesture: &Gesture) -> Result<()> {
    let inside = |at: &Point| [at.x, at.y].iter().all(|way| (0.0..=1.0).contains(way));
    let shown = |width: &u32, height: &u32| PICTURE.contains(width) && PICTURE.contains(height);
    match gesture {
        Gesture::Viewport { width, height, fit, follow } => {
            need!(*fit != Some(false), "remote viewport fit must be true when given");
            let is_whole = follow.is_none_or(|follow| follow && *fit == Some(true));
            need!(is_whole, "remote viewport follow must be true when given, with fit true");
            need!(
                [width, height].into_iter().all(|side| SIDES.contains(&u64::from(*side))),
                "remote viewport dimensions must be integers from {} to {}",
                SIDES.start(),
                SIDES.end()
            );
        }
        Gesture::Tap { at, width, height, count, .. } => {
            need!(matches!(count, None | Some(1..=3)), "tap count must be 1, 2 or 3");
            need!(inside(at) && shown(width, height), "tap needs normalized coordinates and a viewport");
        }
        Gesture::Drag { from, to, width, height } => {
            let is_whole = inside(from) && inside(to) && shown(width, height);
            need!(is_whole, "drag needs normalized from and to points and a viewport");
        }
        Gesture::Pointer { at, width, height, buttons, .. } => {
            need!(matches!(buttons, None | Some(0 | 1)), "pointer buttons must be 0 or 1");
            need!(inside(at) && shown(width, height), "pointer needs normalized coordinates and a viewport");
        }
        Gesture::Choose { at, width, height, index, label } => {
            need!(*index < OPTIONS, "choose index must be an integer from 0 to {}", OPTIONS - 1);
            need!(
                super::length(label) <= LABEL,
                "choose label must be the option's label from the picker, at most {LABEL} characters"
            );
            need!(inside(at) && shown(width, height), "choose needs normalized coordinates and a viewport");
        }
        Gesture::Text { text } => need!(has(text, TEXT), "remote text must contain 1 to {TEXT} characters"),
        Gesture::Press { keys } => need!(
            (1..=KEYS).contains(&keys.len()) && keys.iter().all(|key| is_key(key)),
            "remote press needs 1 to {KEYS} keys such as a, Enter or Shift+ArrowLeft"
        ),
        Gesture::Key { key } => {
            let known = ["Enter", "Tab", "Escape", "Backspace", "ArrowDown", "ArrowUp"].contains(&key.as_str());
            need!(known, "unsupported remote key");
        }
        Gesture::Scroll { x, y, at } => {
            let near = [x, y].iter().all(|way| way.abs() <= 2000.0) && at.as_ref().is_none_or(inside);
            need!(near, "remote scroll must stay within 2000 pixels and start inside the page");
        }
        Gesture::Navigate { url } => {
            need!(
                is_page(url) && has(url, 4096),
                "remote address must be an absolute HTTP or HTTPS URL of at most 4096 characters"
            );
        }
        Gesture::SelectAll | Gesture::ResetViewport | Gesture::History { .. } | Gesture::Reload => {}
    }
    Ok(())
}

/// How a client wants its pictures: `what` is one frame or a stream of them.
pub fn check_view(what: &str, width: Option<u32>, quality: Option<u32>, best: u64) -> Result<()> {
    let whole = |given: Option<u32>, range| within(given.map(u64::from), range);
    need!(whole(width, 160..=3840), "remote {what} maxWidth must be an integer from 160 to 3840");
    need!(whole(quality, 20..=best), "remote {what} quality must be an integer from 20 to {best}");
    Ok(())
}
