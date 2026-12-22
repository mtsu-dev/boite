//! What an action may ask for: a client can send anything, and a page should not be handed all of it.

use crate::error::{Result, refuse};
use api::browser::{Action, Gesture, Point};
use std::{fmt::Display, ops::RangeInclusive};

const TARGET: usize = 4000;
const TEXT: usize = 20_000;
const SCRIPT: usize = 32_000;
const ADDRESS: usize = 16_384;
/// The sides of a page, in its own pixels.
const SIDES: RangeInclusive<u64> = 240..=3840;
const WAITS: RangeInclusive<u64> = 100..=15_000;

pub fn check(action: &Action) -> Result<()> {
    match action {
        Action::Open { url, .. } | Action::Navigate { url } => page(url),
        Action::ProfileAdd { name } if name.trim().is_empty() => refuse!("name must say how the profile is called."),
        Action::ProfileAdd { name } => short("name", name, 40),
        Action::Click(click) => {
            within("count", click.count, 1..=3)?;
            target(&click.selector)
        }
        Action::Hover { selector }
        | Action::Focus { selector }
        | Action::Scrollintoview { selector }
        | Action::Check { selector, .. }
        | Action::Uncheck { selector, .. } => target(selector),
        Action::Fill { selector, text } | Action::Type { selector, text } => {
            target(selector)?;
            short("text", text, TEXT)
        }
        Action::Select { selector, values } => {
            target(selector)?;
            values.iter().try_for_each(|value| short("values", value, TEXT))
        }
        Action::Press { key } => short("key", key, 100),
        Action::Scroll { x, y, .. } if !x.is_finite() || !y.is_finite() => refuse!("x and y must be numbers."),
        Action::Scroll { selector, .. } | Action::Get { selector, .. } => selector.as_deref().map_or(Ok(()), target),
        Action::Snapshot(look) => {
            within("depth", look.depth, 1..=50)?;
            within("maxChars", look.max_chars, 500..=40_000)?;
            look.selector.as_deref().map_or(Ok(()), target)
        }
        Action::Wait(wait) => {
            within("timeoutMs", wait.timeout_ms, WAITS)?;
            within("ms", wait.ms, 0..=*WAITS.end())?;
            let texts = [("selector", &wait.selector), ("text", &wait.text), ("url", &wait.url), ("fn", &wait.r#fn)];
            texts
                .iter()
                .filter_map(|(name, text)| Some((name, text.as_ref()?)))
                .try_for_each(|(name, text)| short(name, text, TEXT))
        }
        Action::Evaluate { expression } => short("expression", expression, SCRIPT),
        Action::Dialog { text: Some(text), .. } | Action::Network { filter: Some(text) } => short("text", text, TEXT),
        Action::Resize { width, height } => size(*width, *height),
        Action::DownloadWait { timeout_ms, .. } => within("timeoutMs", *timeout_ms, WAITS).map(drop),
        Action::Unknown => refuse!("This Boite does not know this browser command."),
        Action::Status
        | Action::Profiles
        | Action::Activate
        | Action::Show
        | Action::Close { .. }
        | Action::History { .. }
        | Action::Dialog { .. }
        | Action::Screenshot
        | Action::ResetViewport
        | Action::Preset { .. }
        | Action::Appearance { .. }
        | Action::Diagnostics { .. }
        | Action::Network { .. }
        | Action::NetworkDetail { .. }
        | Action::NetworkStop
        | Action::Downloads
        | Action::DownloadRead { .. }
        | Action::DownloadDiscard { .. }
        | Action::Script(_) => Ok(()),
    }
}

/// Points of a picture lie in it, and what is typed has an end.
pub fn check_gesture(gesture: &Gesture) -> Result<()> {
    let inside = |at: &Point| {
        if !(0.0..=1.0).contains(&at.x) || !(0.0..=1.0).contains(&at.y) {
            refuse!("x and y must be from 0 to 1: they are parts of the picture.");
        }
        Ok(())
    };
    match gesture {
        Gesture::Tap { at, count, .. } => {
            within("count", *count, 1..=3)?;
            inside(at)
        }
        Gesture::Pointer { at, .. } | Gesture::Choose { at, .. } => inside(at),
        Gesture::Drag { from, to, .. } => inside(from).and_then(|()| inside(to)),
        Gesture::Text { text } => short("text", text, TEXT),
        Gesture::Press { keys } => within("keys", Some(keys.len()), 1..=64).map(drop),
        Gesture::Viewport { width, height, .. } => size(*width, *height),
        Gesture::Scroll { x, y, at } => {
            if !(x.abs() <= 2000.0 && y.abs() <= 2000.0) {
                refuse!("x and y must be from -2000 to 2000 pixels.");
            }
            at.as_ref().map_or(Ok(()), inside)
        }
        Gesture::Navigate { url } => page(url),
        Gesture::SelectAll
        | Gesture::ResetViewport
        | Gesture::Key { .. }
        | Gesture::History { .. }
        | Gesture::Reload => Ok(()),
    }
}

fn page(url: &str) -> Result<()> {
    if !url.starts_with("http://") && !url.starts_with("https://") {
        refuse!("{url:?} is no address of a page: it begins with http:// or https://.");
    }
    short("url", url, ADDRESS)
}

fn size(width: u32, height: u32) -> Result<()> {
    within("width", Some(width.into()), SIDES)?;
    within("height", Some(height.into()), SIDES).map(drop)
}

fn target(selector: &str) -> Result<()> {
    if selector.trim().is_empty() {
        refuse!("selector must name an element: a ref such as @e3, a CSS selector, or text=Sign in.");
    }
    short("selector", selector, TARGET)
}

fn short(name: &str, text: &str, most: usize) -> Result<()> {
    if text.chars().count() > most {
        refuse!("{name} must have at most {most} characters.");
    }
    Ok(())
}

/// What was given, if it was and is in there.
pub fn within<T: Display + PartialOrd>(name: &str, given: Option<T>, range: RangeInclusive<T>) -> Result<Option<T>> {
    match given {
        Some(given) if !range.contains(&given) => {
            refuse!("{name} must be from {} to {}, not {given}.", range.start(), range.end())
        }
        given => Ok(given),
    }
}
