//! What an action may ask for: a client can send anything, and a page should not be handed all of it.

use crate::error::{Result, refuse};
use api::browser::{Action, Decision, Modifier, Property};
use serde_json::json;
use std::ops::RangeInclusive;

/// The sides of a page, in its own pixels.
const SIDES: RangeInclusive<u64> = 240..=3840;
const WAITS: RangeInclusive<u64> = 100..=15_000;
const KEYS: [&str; 15] = [
    "Enter",
    "Tab",
    "Escape",
    "Backspace",
    "Delete",
    "ArrowUp",
    "ArrowDown",
    "ArrowLeft",
    "ArrowRight",
    "Home",
    "End",
    "PageUp",
    "PageDown",
    "Space",
    "Insert",
];
const HOLDS: [&str; 6] = ["Control+", "Ctrl+", "Alt+", "Shift+", "Meta+", "Cmd+"];
const ELEMENT: &str = "browser selector must contain 1 to 4000 characters";

/// Refuses in these words what is not so.
macro_rules! need {
    ($is:expr, $($why:tt)+) => {
        if !$is {
            refuse!($($why)+);
        }
    };
}

mod gestures;
mod kept;

pub use gestures::{check_gesture, check_view};
pub use kept::{check_cookies, check_profile, is_request};

pub fn check(action: &Action) -> Result<()> {
    match action {
        Action::Open { url, profile, .. } => {
            need!(is_page(url), "browser url must be an absolute HTTP or HTTPS address");
            need!(
                profile.as_deref().is_none_or(is_named),
                "browser profile must be a profile name or id of 1 to 40 characters, default or private"
            );
        }
        Action::Navigate { url } => need!(is_page(url), "browser url must be an absolute HTTP or HTTPS address"),
        Action::ProfileAdd { name } => need!(
            is_named(name)
                && !name.contains(char::is_control)
                && !["default", "private"].contains(&name.trim().to_lowercase().as_str()),
            "a browser profile name is 1 to 40 characters other than default or private"
        ),
        Action::ProfileSwitch { profile } => {
            need!(is_named(profile), "choose a browser profile from browser profiles");
        }
        Action::Click(click) => {
            need!(matches!(click.count, None | Some(1 | 2)), "browser click count must be 1 or 2");
            let twice = |(at, key): (usize, &Modifier)| click.modifiers[..at].contains(key);
            need!(
                !click.modifiers.iter().enumerate().any(twice),
                "browser click modifiers must be distinct keys among alt, control, meta, shift"
            );
            need!(has(&click.selector, 4000), "{ELEMENT}");
        }
        Action::Hover { selector }
        | Action::Focus { selector }
        | Action::Scrollintoview { selector }
        | Action::Check { selector, .. }
        | Action::Uncheck { selector, .. } => need!(has(selector, 4000), "{ELEMENT}"),
        Action::Fill { selector, text } | Action::Type { selector, text } => need!(
            has(selector, 4000) && length(text) <= 20_000,
            "browser fill needs a selector and at most 20000 text characters"
        ),
        Action::Select { selector, values } => need!(
            has(selector, 4000) && (1..=50).contains(&values.len()) && values.iter().all(|value| length(value) <= 1000),
            "browser select needs a selector and 1 to 50 values"
        ),
        Action::Press { key } => need!(
            is_key(key),
            "unsupported browser key {}: a character, F1 to F12 or {}, after optional Control+, Alt+, Shift+ or Meta+",
            json!(key),
            KEYS.join(", ")
        ),
        Action::Scroll { x, y, selector } => {
            need!(selector.as_ref().is_none_or(|selector| has(selector, 4000)), "{ELEMENT}");
            need!(
                [x, y].iter().all(|way| way.abs() <= 100_000.0),
                "browser scroll coordinates must be finite and within 100000 pixels"
            );
        }
        Action::Evaluate { expression } => {
            need!(has(expression, 32_000), "browser expression must contain 1 to 32000 characters");
        }
        Action::Dialog { text: Some(text), decision } => need!(
            *decision == Decision::Accept && length(text) <= 20_000,
            "browser dialog text goes with accept and holds at most 20000 characters"
        ),
        Action::Resize { width, height } => size(*width, *height)?,
        Action::Get { .. } | Action::Snapshot(_) | Action::Wait(_) => check_read(action)?,
        Action::Network { filter } => need!(
            filter.as_ref().is_none_or(|filter| has(filter, 200)),
            "network --filter must contain 1 to 200 characters"
        ),
        Action::NetworkDetail { call_id } => need!(
            call_id.strip_prefix('n').is_some_and(|number| (1..=7).contains(&number.len()) && digits(number)),
            "a network call id comes from browser network, like n3"
        ),
        Action::Unknown => refuse!("unknown browser action"),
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
        | Action::NetworkStop
        | Action::Downloads
        | Action::RecordingStop
        | Action::Recipes
        | Action::Script(_) => {}
        of_kept => kept::check(of_kept)?,
    }
    Ok(())
}

/// What is read of a page and waited for in it.
fn check_read(action: &Action) -> Result<()> {
    match action {
        Action::Get { what, selector, name } => {
            use Property::{Attr, Box, Checked, Count, Enabled, Visible};
            let is_of_one = selector.as_ref().is_some_and(|selector| has(selector, 4000));
            need!(selector.is_none() || is_of_one, "{ELEMENT}");
            if *what == Attr {
                let is_whole = is_of_one && name.as_ref().is_some_and(|name| has(name, 200));
                need!(is_whole, "browser get attr needs a selector and an attribute name");
            }
            let needs = matches!(what, Count | Visible | Enabled | Checked | Box);
            need!(is_of_one || !needs, "browser get {} needs a selector", json!(what).as_str().unwrap_or_default());
        }
        Action::Snapshot(look) => {
            let depth = look.depth.is_none_or(|depth| (1..=50).contains(&depth));
            need!(depth, "snapshot depth must be an integer from 1 to 50");
            let selector = look.selector.as_ref().is_none_or(|selector| has(selector, 4000));
            need!(selector, "snapshot selector must contain 1 to 4000 characters");
            let most = look.max_chars.is_none_or(|most| (500..=40_000).contains(&most));
            need!(most, "snapshot maxChars must be an integer from 500 to 40000");
        }
        Action::Wait(wait) => {
            need!(within(wait.timeout_ms, WAITS), "browser wait timeout must be an integer from 100 to 15000 ms");
            let texts = [&wait.selector, &wait.text, &wait.url];
            let conditions = texts.iter().filter(|text| text.is_some()).count()
                + usize::from(wait.r#fn.is_some())
                + usize::from(wait.load.is_some());
            if wait.ms.is_some() {
                need!(
                    conditions == 0 && within(wait.ms, 0..=*WAITS.end()),
                    "browser wait takes a delay from 0 to 15000 ms, or one condition"
                );
                return Ok(());
            }
            need!(
                conditions == 1,
                "browser wait needs exactly one condition: a selector, --text, --url, --fn or --load"
            );
            let script = wait.r#fn.as_ref().is_none_or(|script| has(script, 32_000));
            need!(script, "browser wait --fn must contain 1 to 32000 characters");
            let all = texts.into_iter().flatten().all(|text| has(text, 4000));
            need!(all, "browser wait condition must contain 1 to 4000 characters");
        }
        _ => {}
    }
    Ok(())
}

/// As the page of a client counts them.
fn length(text: &str) -> usize {
    text.encode_utf16().count()
}

fn has(text: &str, most: usize) -> bool {
    (1..=most).contains(&length(text))
}

fn within(given: Option<u64>, range: RangeInclusive<u64>) -> bool {
    given.is_none_or(|given| range.contains(&given))
}

fn digits(text: &str) -> bool {
    text.bytes().all(|byte| byte.is_ascii_digit())
}

pub fn is_page(url: &str) -> bool {
    let rest = url.split_once("://").filter(|(scheme, _)| ["http", "https"].contains(&scheme.to_lowercase().as_str()));
    let host = rest.map_or("", |(_, rest)| rest.split(['/', '?', '#']).next().unwrap_or_default());
    !host.is_empty() && length(url) <= 16_384 && !url.contains(char::is_whitespace)
}

pub fn is_tab(id: &str) -> bool {
    let rest = id.strip_prefix("browser:").unwrap_or_default();
    has(rest, 100) && rest.bytes().all(|byte| byte.is_ascii_alphanumeric() || b":-".contains(&byte))
}

fn is_named(profile: &str) -> bool {
    (1..=40).contains(&profile.trim().chars().count())
}

fn is_key(key: &str) -> bool {
    let mut key = key;
    while let Some(rest) = HOLDS.iter().find_map(|held| key.strip_prefix(held)) {
        if rest.is_empty() {
            break;
        }
        key = rest;
    }
    let number =
        key.strip_prefix('F').and_then(|number| number.parse::<u8>().ok().filter(|_| !number.starts_with('0')));
    let mut letters = key.chars();
    let is_letter = matches!((letters.next(), letters.next()), (Some(letter), None) if !letter.is_whitespace());
    KEYS.contains(&key) || is_letter || number.is_some_and(|number| (1..=12).contains(&number))
}

fn size(width: u32, height: u32) -> Result<()> {
    let is_one = [width, height].iter().all(|side| SIDES.contains(&u64::from(*side)));
    need!(is_one, "browser dimensions must be integers between 240 and 3840");
    Ok(())
}
