//! What `design.json` may say. Agents write it too, so all of it is checked each time it is read or written, and a
//! mistake is told with its place.

use crate::{
    error::{Result, refuse},
    search, words,
};
use api::{
    Time,
    designs::{Annotation, Document, Edge, Frame, Number, Origin, Source, Tweak},
};
use std::collections::HashSet;

/// Between two frames on the canvas.
pub const GAP: f64 = 64.0;
/// How long the title of a design may be.
pub const NAME: usize = 160;
/// How long the title of a frame may be.
pub const TITLE: usize = 120;
const SIDES: (f64, f64) = (120.0, 8000.0);
const TALL: (f64, f64) = (80.0, 12000.0);

pub fn new(title: String, kind: Origin, origin: Option<String>) -> Document {
    let now = Time::now();
    Document {
        version: 1,
        slug: String::new(),
        title: words::start(&title, NAME),
        description: None,
        tokens_file: "tokens.css".into(),
        frames: vec![],
        edges: vec![],
        tweaks: vec![],
        annotations: vec![],
        source: Some(Source { kind, origin, imported_at: now }),
        updated_at: now,
    }
}

/// A frame that has its page, with sides that a canvas takes.
pub fn frame(id: String, title: String, width: Number, height: Number) -> Frame {
    Frame {
        file: format!("frames/{id}.html"),
        id,
        title,
        url: None,
        x: Number(0.0),
        y: Number(0.0),
        width: Number(width.0.round().clamp(SIDES.0, SIDES.1)),
        height: Number(height.0.round().clamp(TALL.0, TALL.1)),
        device: None,
        variant: None,
        locked: None,
    }
}

/// Where a new frame covers no other: at the right of them all, or else under them.
pub fn free_place(frames: &[Frame], new: &Frame) -> (Number, Number) {
    let right = frames.iter().map(|frame| frame.x.0 + frame.width.0).fold(f64::NEG_INFINITY, f64::max);
    let top = frames.iter().map(|frame| frame.y.0).fold(f64::INFINITY, f64::min);
    if frames.is_empty() { (new.x, new.y) } else { (Number(right + GAP), Number(top)) }
}

/// The name of a folder made from a title.
pub fn slug(title: &str) -> String {
    let title: String = search::plain(title).collect();
    let words = title.split(|letter: char| !letter.is_ascii_alphanumeric()).filter(|word| !word.is_empty());
    let slug = words.collect::<Vec<_>>().join("-");
    let slug = slug[..slug.len().min(48)].trim_end_matches('-');
    if slug.is_empty() { "untitled".into() } else { slug.into() }
}

pub fn is_slug(name: &str) -> bool {
    is_id(name) && !name.contains(|letter: char| letter.is_ascii_uppercase())
}

pub fn is_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id.starts_with(|letter: char| letter.is_ascii_alphanumeric())
        && id.chars().all(|letter| letter.is_ascii_alphanumeric() || "_-".contains(letter))
}

/// A path under the folder of the design that leads nowhere else, on any system.
fn is_path(path: &str) -> bool {
    path.len() <= 240
        && !path.contains(['\\', ':', '\0'])
        && path.split('/').all(|piece| !matches!(piece, "" | "." | ".."))
        && path != "design.json"
}

/// A value that ends neither its rule nor its style.
fn is_value(value: &str) -> bool {
    value.chars().count() <= 200 && !value.contains([';', '{', '}']) && !value.to_ascii_lowercase().contains("</style")
}

pub fn is_text(text: &str, most: usize) -> bool {
    !text.trim().is_empty() && text.chars().count() <= most
}

fn at_most(text: Option<&String>, most: usize) -> bool {
    text.is_none_or(|text| text.chars().count() <= most)
}

pub fn check(design: &Document) -> Result<()> {
    if design.version != 1 {
        refuse!("design.version: expected 1");
    }
    if !is_slug(&design.slug) {
        refuse!("design.slug: expected small letters, digits, - and _");
    }
    if !is_text(&design.title, NAME) || !at_most(design.description.as_ref(), 2000) {
        refuse!("design.title: expected 1 to 160 characters, and 2000 at most for design.description");
    }
    if !is_path(&design.tokens_file) {
        refuse!("design.tokensFile: expected a path in the folder of the design");
    }
    each("frames", 64, &design.frames, |frame| &frame.id, wrong_frame)?;
    let mut files = HashSet::from([design.tokens_file.to_lowercase()]);
    if let Some(twice) = design.frames.iter().find(|frame| !files.insert(frame.file.to_lowercase())) {
        refuse!("design.frames: expected a unique file for each, and {} is that of two of them", twice.file);
    }
    let known: HashSet<_> = design.frames.iter().map(|frame| &*frame.id).collect();
    let unknown = |id: &str| (!known.contains(id)).then(|| format!("there is no frame {id}"));
    each("edges", 128, &design.edges, |edge| &edge.id, |Edge { from, to, .. }| unknown(from).or_else(|| unknown(to)))?;
    each("tweaks", 48, &design.tweaks, |tweak| &tweak.id, wrong_tweak)?;
    each(
        "annotations",
        200,
        &design.annotations,
        |one| &one.id,
        |one| unknown(&one.frame_id).or_else(|| wrong_pin(one)),
    )
}

/// Refuses a list that is too long, an id that is no id or is there twice, and what is `wrong` with one of them.
fn each<T>(
    list: &str,
    most: usize,
    all: &[T],
    id: impl Fn(&T) -> &String,
    wrong: impl Fn(&T) -> Option<String>,
) -> Result<()> {
    if all.len() > most {
        refuse!("design.{list}: expected {most} at most");
    }
    let mut known = HashSet::new();
    for (at, one) in all.iter().enumerate() {
        if !is_id(id(one)) || !known.insert(id(one)) {
            refuse!("design.{list}[{at}].id: expected a unique id of letters, digits, - and _");
        }
        if let Some(wrong) = wrong(one) {
            refuse!("design.{list}[{at}]: {wrong}");
        }
    }
    Ok(())
}

fn wrong_frame(frame: &Frame) -> Option<String> {
    let sides = (SIDES.0..=SIDES.1).contains(&frame.width.0) && (TALL.0..=TALL.1).contains(&frame.height.0);
    let is_web = |url: &String| url.starts_with("http://") || url.starts_with("https://");
    let wrong = if !is_text(&frame.title, TITLE) {
        "title: expected 1 to 120 characters"
    } else if !is_path(&frame.file) || !frame.file.starts_with("frames/") {
        "file: expected a path under frames/"
    } else if !frame.url.iter().all(is_web) {
        "url: expected an http:// or https:// address"
    } else if !sides {
        "expected a width of 120 to 8000 and a height of 80 to 12000"
    } else {
        return None;
    };
    Some(wrong.into())
}

fn wrong_tweak(tweak: &Tweak) -> Option<String> {
    let variable = tweak.variable.strip_prefix("--").unwrap_or_default();
    let options = tweak.options.iter().flatten();
    let wrong = if !is_text(&tweak.label, 80) {
        "label: expected 1 to 80 characters"
    } else if !(1..=64).contains(&variable.len())
        || !variable.chars().all(|letter| letter.is_ascii_alphanumeric() || "_-".contains(letter))
    {
        "variable: expected the name of a CSS variable, like --radius"
    } else if tweak.step.is_some_and(|step| step.0 <= 0.0)
        || matches!((tweak.min, tweak.max), (Some(min), Some(max)) if min > max)
    {
        "expected a step above 0, and a min that is not above the max"
    } else if !tweak.unit.iter().all(|unit| unit.len() <= 16)
        || !options.chain(&tweak.unit).chain([&tweak.value]).all(|value| is_value(value))
    {
        "value: expected CSS values of at most 200 characters, without ; { } or </style"
    } else {
        return None;
    };
    Some(wrong.into())
}

fn wrong_pin(one: &Annotation) -> Option<String> {
    let short = one.text.chars().count() <= 2000
        && at_most(one.selector.as_ref(), 1000)
        && at_most(one.element_text.as_ref(), 1000)
        && one.stroke.as_ref().is_none_or(|stroke| stroke.len() <= 400);
    (!short).then(|| "expected at most 2000 characters, 1000 for what it points at, and 400 points".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[test]
    fn a_mistake_is_told_with_its_place() {
        let frame = |id: &str, file: &str| json!({ "id": id, "title": "Home", "file": file, "x": 0, "y": 0.5, "width": 390, "height": 844 });
        let design = json!({
            "version": 1, "slug": "a-plan", "title": "A plan", "tokensFile": "tokens.css", "updatedAt": 5,
            "frames": [frame("home", "frames/home.html"), frame("menu", "frames/menu.html")],
            "edges": [{ "id": "e1", "from": "home", "to": "menu" }],
            "tweaks": [{ "id": "t1", "label": "Radius", "variable": "--radius", "kind": "range", "value": "8px", "min": 0, "max": 32 }],
            "annotations": [{ "id": "p1", "frameId": "home", "x": 1, "y": 2, "text": "Larger", "createdAt": 5 }],
        });
        let read = |design: &Value| serde_json::from_value::<Document>(design.clone()).unwrap();
        check(&read(&design)).unwrap();
        assert_eq!(json!(read(&design)), design, "saving changes nothing");
        for (place, value, wrong) in [
            ("/slug", json!("../x"), "design.slug"),
            ("/title", json!(" "), "design.title"),
            ("/tokensFile", json!("design.json"), "design.tokensFile"),
            ("/tokensFile", json!("FRAMES/home.html"), "design.frames: expected a unique file"),
            ("/frames/1/id", json!("home"), "design.frames[1].id"),
            ("/frames/1/file", json!("frames/../design.json"), "design.frames[1]: file"),
            ("/frames/0/width", json!(20), "design.frames[0]: expected a width"),
            ("/edges/0/to", json!("gone"), "design.edges[0]: there is no frame gone"),
            ("/tweaks/0/value", json!("1px;}"), "design.tweaks[0]: value"),
            ("/tweaks/0/value", json!("1px</STYLE>"), "design.tweaks[0]: value"),
            ("/tweaks/0/min", json!(40), "design.tweaks[0]: expected a step"),
            ("/annotations/0/frameId", json!("gone"), "design.annotations[0]: there is no frame gone"),
        ] {
            let mut changed = design.clone();
            *changed.pointer_mut(place).unwrap() = value;
            let said = check(&read(&changed)).unwrap_err().problem().message;
            assert!(said.starts_with(wrong), "{place}: {said}");
        }
    }

    #[test]
    fn a_title_names_a_folder() {
        for (title, wanted) in
            [("  Landing page: v2!", "landing-page-v2"), ("Réponse à côté", "reponse-a-cote"), ("設計", "untitled")]
        {
            assert_eq!(slug(title), wanted);
        }
        assert!(is_slug(&slug(&"long title ".repeat(9))));
    }
}
