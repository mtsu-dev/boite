//! The check that a site puts before its page. One that ends by itself is waited for, a box is clicked once, and of
//! anything else the agent is told, so that it or the person goes on. Nothing here answers a check for them: no value
//! that a page reads is changed, no puzzle is solved and nobody else is asked.

use crate::{input::chance, tab::Tab};
use anyhow::Result;
use api::browser::Button;
use serde::Deserialize;
use serde_json::json;
use std::time::{Duration, Instant};
use tokio::time::{sleep, timeout};

const LOOK: &str = include_str!("challenge.js");
/// Of a page between two documents, which says nothing.
const ANSWERS_WITHIN: Duration = Duration::from_secs(3);
/// Shorter than an agent waits for an answer.
const ENDS_WITHIN: Duration = Duration::from_secs(12);
const LOOKS_AGAIN: Duration = Duration::from_millis(300);
/// Of the pointer, on its way to a box.
const STEPS: u32 = 6;
const TAKE_OVER: &str = "take a screenshot, act on the page, or ask the user to take over in the panel";

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Auto,
    Checkbox,
    Hold,
    Puzzle,
    Blocked,
}

/// What `challenge.js` found.
#[derive(Clone, Deserialize)]
struct Check {
    vendor: String,
    kind: Kind,
    r#box: Option<Place>,
}

#[derive(Clone, Copy, Deserialize)]
struct Place {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    hit: bool,
}

/// What came of the box of a check.
#[derive(Clone, Copy, PartialEq)]
enum Box {
    Left,
    Clicked,
    Covered,
}

impl Tab {
    /// Waits for the check on a page to end, and says how it did. `None` when the page has none.
    pub(crate) async fn pass_check(&self) -> Option<String> {
        let mut check = self.sees_check(false, None).await.ok()??;
        let (began, mut clicked) = (Instant::now(), Box::Left);
        // The box shows only once the check itself failed, and nothing tells: a click before that does nothing.
        let shows_after = Duration::from_millis(if is_slow(&check.vendor) { 4000 } else { 500 });
        let mut clear = 0;
        let passed = loop {
            if matches!(check.kind, Kind::Hold | Kind::Puzzle | Kind::Blocked) || began.elapsed() >= ENDS_WITHIN {
                break false;
            }
            if check.r#box.is_some() && clicked == Box::Left && began.elapsed() >= shows_after {
                clicked = self.click_box().await.unwrap_or(clicked);
            }
            // The frame of a check is closed to the page, and so to us: nothing says when it ends.
            sleep(LOOKS_AGAIN).await;
            match self.sees_check(false, None).await {
                Ok(Some(found)) => (check, clear) = (found, 0),
                // Once can be the moment before its next step.
                Ok(None) if clear == 1 => break true,
                Ok(None) => clear += 1,
                Err(_) => clear = 0,
            }
        };
        let note = said(&check, passed, clicked, began.elapsed());
        let advice = self.identity.lock().as_ref().and_then(|identity| identity.advice());
        Some(match advice.filter(|_| check.kind == Kind::Blocked) {
            Some(advice) => format!("{note}; {advice}"),
            None => note,
        })
    }

    async fn sees_check(&self, scroll: bool, at: Option<(f64, f64)>) -> Result<Option<Check>> {
        let at = at.map(|(x, y)| json!({ "x": x, "y": y }));
        let script = format!("({LOOK})({scroll}, {})", json!(at));
        timeout(ANSWERS_WITHIN, self.evaluate(&script)).await?
    }

    async fn click_box(&self) -> Result<Box> {
        // Measured again: the page can have been drawn since.
        let Some(Check { vendor, r#box: Some(place), .. }) = self.sees_check(true, None).await? else {
            return Ok(Box::Left);
        };
        // The middle of the box itself, from the left of what holds it.
        let left = match vendor.as_str() {
            "hCaptcha" => 30.0,
            _ if is_slow(&vendor) => 22.0,
            _ => 27.0,
        };
        let off = || chance().mul_add(6.0, -3.0);
        let (x, y) = (place.x + f64::min(left, place.width / 2.0) + off(), place.y + place.height / 2.0 + off());
        // From beside it, slower as it arrives: a check ignores a click that no movement led to.
        let from = (place.x + place.width + 90.0, f64::max(2.0, place.y - 70.0));
        for step in 0..=STEPS {
            let left = (1.0 - f64::from(step) / f64::from(STEPS)).powi(2);
            let at = ((from.0 - x).mul_add(left, x), (from.1 - y).mul_add(left, y));
            self.mouse("mouseMoved", at.0, at.1, json!({})).await?;
            sleep(Duration::from_secs_f64(chance().mul_add(0.025, 0.015))).await;
        }
        *self.pointer.lock() = Some((x, y));
        let is_there =
            self.sees_check(false, Some((x, y))).await?.and_then(|check| check.r#box).is_some_and(|place| place.hit);
        if !is_there {
            return Ok(Box::Covered);
        }
        self.click(x, y, Button::Left, 1..=1, 0).await?;
        Ok(Box::Clicked)
    }
}

fn is_slow(vendor: &str) -> bool {
    matches!(vendor, "Cloudflare" | "Turnstile")
}

fn said(Check { vendor, kind, .. }: &Check, passed: bool, clicked: Box, took: Duration) -> String {
    let its = format!("{} {vendor}", if vendor.starts_with(['A', 'h']) { "an" } else { "a" });
    let click = match clicked {
        Box::Left => "",
        Box::Clicked => " (its checkbox was clicked)",
        Box::Covered => " (something covers its checkbox, so nothing was clicked)",
    };
    let took = took.as_secs_f64();
    let took = if took >= 9.95 { format!("{took:.0}") } else { format!("{took:.1}") };
    let asks = match (kind, vendor.as_str()) {
        _ if passed => return format!("passed {its} check in {took} s{click}"),
        (Kind::Blocked, _) => {
            return format!(
                "{vendor} refused this browser and offers no check to pass; ask the user to open the page in the panel"
            );
        }
        (Kind::Auto | Kind::Checkbox, _) => return format!("still on {its} check after {took} s{click}; {TAKE_OVER}"),
        (Kind::Hold, _) => "press-and-hold check",
        (Kind::Puzzle, "reCAPTCHA" | "hCaptcha") => "image puzzle",
        (Kind::Puzzle, "DataDome") => "slider puzzle",
        (Kind::Puzzle, "Amazon") => "captcha page",
        (Kind::Puzzle, _) => "puzzle",
    };
    format!("on {its} {asks}{click}, which does not clear by itself; {TAKE_OVER}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_check_is_said_in_a_sentence() {
        let took = Duration::from_millis(12_040);
        for (vendor, kind, passed, clicked, said) in [
            ("Akamai", Kind::Auto, true, Box::Left, "passed an Akamai check in 12 s"),
            (
                "hCaptcha",
                Kind::Checkbox,
                false,
                Box::Covered,
                "still on an hCaptcha check after 12 s (something covers its checkbox, so nothing was clicked); ",
            ),
            (
                "HUMAN",
                Kind::Hold,
                false,
                Box::Left,
                "on a HUMAN press-and-hold check, which does not clear by itself; ",
            ),
            ("AWS WAF", Kind::Puzzle, false, Box::Left, "on an AWS WAF puzzle, which does not clear by itself; "),
            (
                "Cloudflare",
                Kind::Blocked,
                false,
                Box::Left,
                "Cloudflare refused this browser and offers no check to pass; ",
            ),
        ] {
            let check = Check { vendor: vendor.into(), kind, r#box: None };
            let told = super::said(&check, passed, clicked, took);
            assert!(told.starts_with(said), "{told}");
        }
        let check = Check { vendor: "Cloudflare".into(), kind: Kind::Auto, r#box: None };
        assert_eq!(said(&check, true, Box::Left, Duration::from_millis(3249)), "passed a Cloudflare check in 3.2 s");
    }
}
