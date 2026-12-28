//! How it looked.

use super::{GLASS, Old};
use crate::theme::{
    SYSTEM, nearest,
    palettes::{Colours, Role},
};
use serde_json::{Value, json};

/// Those that the app offered.
const ZOOMS: [f64; 10] = [0.5, 0.67, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0];
/// The purple of Boite.
const HUE: u16 = 295;
pub(super) const ACCENT: &str = "boite.accent-hue";
/// In the order of the window.
const DETAILS: [&str; 16] = [
    "surfaceLow",
    "surfaceHigh",
    "muted",
    "subtle",
    "border",
    "edge",
    "frameEdge",
    "hover",
    "active",
    "selection",
    "accentSoft",
    "codeBackground",
    "codeForeground",
    "success",
    "danger",
    "live",
];

pub(super) fn take(old: &mut Old) {
    tone(old);
    colours(old);
    fonts(old);
    speech(old);
    sizes(old);
}

fn tone(old: &mut Old) {
    let theme = old.text("boite.theme").unwrap_or("system").to_string();
    old.put(&["look", "theme"], theme);
}

fn colours(old: &mut Old) {
    let hue = old.text(ACCENT).and_then(hue).unwrap_or(HUE);
    let accent = nearest(f32::from(hue));
    old.put(&["look", "accent"], accent);
    old.put(&["look", "hue"], hue);
    let saved = old.json("boite.theme-colors.v1");
    if saved["version"] == 1 {
        for (name, dark) in [("dark", true), ("light", false)] {
            if let Some(palette) = palette(&saved[name], Colours::own(dark, accent).of(Role::Accent)) {
                old.put(&["look", name], palette);
            }
        }
    }
}

/// Whole degrees: nobody sees less.
pub(super) fn hue(text: &str) -> Option<u16> {
    let hue = text.parse::<f32>().ok().filter(|hue| (0.0..=360.0).contains(hue))?;
    Some(hue.round() as u16)
}

/// A palette with a colour that is none is not one. A detail that is none follows the others.
fn palette(saved: &Value, accent: u32) -> Option<Value> {
    let accent = saved.get("accent").map_or(Some(accent), colour)?;
    let [ground, frame, surface, ink] =
        ["background", "frame", "surface", "foreground"].map(|name| colour(&saved[name]));
    let details = DETAILS.map(|name| colour(&saved["details"][name]));
    Some(json!({ "roles": [ground?, frame?, surface?, ink?, accent], "details": details }))
}

fn colour(text: &Value) -> Option<u32> {
    let digits = text.as_str()?.strip_prefix('#')?;
    let is_one = digits.len() == 6 && digits.bytes().all(|digit| digit.is_ascii_hexdigit());
    is_one.then(|| u32::from_str_radix(digits, 16).ok())?
}

/// The faces that the app brought along, by the names a computer has them under.
fn fonts(old: &mut Old) {
    let font = match old.text("boite.font") {
        Some("atkinson") => "Atkinson Hyperlegible Next",
        Some("source") => "Source Sans 3",
        Some("plex") => "IBM Plex Sans",
        Some("system") => SYSTEM[0],
        // One that the app no longer had was read as the first.
        _ => "",
    };
    let mono = match old.text("boite.font-mono") {
        Some("jetbrains") => "JetBrains Mono",
        Some("system") => SYSTEM[1],
        _ => "",
    };
    for (name, face) in [("font", font), ("mono", mono)] {
        if !face.is_empty() {
            old.put(&["look", name], face);
        }
    }
}

fn speech(old: &mut Old) {
    let language = match old.text("boite.locale") {
        Some("en") => "english",
        Some("fr") => "french",
        _ => "system",
    };
    let hours = match old.text("boite.clock") {
        Some("12") => "twelve",
        Some("24") => "twentyFour",
        _ => "system",
    };
    old.put(&["look", "language"], language);
    old.put(&["look", "hours"], hours);
}

fn sizes(old: &mut Old) {
    let zoom = old.text("boite.zoom").and_then(|zoom| zoom.parse().ok());
    if let Some(zoom) = zoom.filter(|zoom| ZOOMS.contains(zoom)) {
        old.put(&["look", "zoom"], (zoom * 100.0).round() as u16);
    }
    for (key, name) in [
        ("boite.chatWidth", "width"),
        ("boite.terminalCursor", "cursor"),
        ("boite.backdrop", "backdrop"),
        (GLASS, "glass"),
    ] {
        if let Some(chosen) = old.text(key).map(str::to_string) {
            old.put(&["look", name], chosen);
        }
    }
    if let Some(edge) = old.json("boite.features")["edge-scrollbars"].as_bool() {
        old.put(&["look", "hides_bars"], edge);
    }
}
