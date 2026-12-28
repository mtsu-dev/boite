//! What Boite itself tells the agents, block by block: its own text, the edit of the owner in its place, and the way
//! back. `BoiteInstructionsCard.svelte` shows the same.
//!
//! The texts that can be edited are those of the core. `instructions.json` has the names of all of them, and the texts
//! that Boite writes by itself, whose `{value}` it fills for each conversation.

use crate::{
    app::Order,
    form::{Field, Form, hand, keep, sure_button, sure_wide},
    sheet::Look,
    texts::{CANCEL, EDIT, SAVE, Text},
    theme::{Face, TEXT_BODY, TEXT_META, TEXT_TITLE, Theme},
};
use api::settings;
use egui::{
    Align2, Color32, Galley, Id, Rect, ScrollArea, TextFormat, UiBuilder, pos2,
    text::{LayoutJob, TextWrapping},
    vec2,
};
use serde::Deserialize;
use serde_json::{Map, Value};
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock},
};

pub const TITLE: Text = Text("Boite instructions", "Instructions de Boite");
const HINT: Text = Text(
    "The text Boite adds to what agents read, beside your own instructions. Edits apply to conversations started after you save; Short answers and the Subagents and Coordination blocks also reach open conversations on their next message. An empty block is left out.",
    "Le texte que Boite ajoute à ce que lisent les agents, à côté de vos propres instructions. Une modification s'applique aux conversations lancées après l'enregistrement\u{a0}; Réponses courtes et les blocs Sous-agents et Coordination atteignent aussi les conversations ouvertes à leur prochain message. Un bloc vide est retiré.",
);
const RESET: Text = Text("Reset", "Rétablir");
const RESET_ALL: Text = Text("Reset all", "Tout rétablir");
const EDITED: Text = Text("Edited", "Modifié");
const READ_ONLY: Text = Text("Read-only", "Lecture seule");
const READ_ONLY_HINT: Text = Text(
    "Boite writes this text itself. Each highlighted part is a value it fills in for the conversation.",
    "Boite écrit ce texte lui-même. Chaque partie surlignée est une valeur qu'il remplit pour la conversation.",
);
const LEFT_OUT: Text =
    Text("Left out: agents do not get this block.", "Retiré\u{a0}: les agents ne reçoivent pas ce bloc.");
const LENGTH: Text = Text("{} of 4,000 characters", "{} sur 4\u{202f}000 caractères");
/// The setting that has the edits: the text of each block that has one, by its name.
const KEY: &str = "boiteInstructions";
/// What the core takes at most in one of them.
const MOST: usize = 4000;

/// They are in the order an agent reads them, each under the first word of its name.
const GROUPS: [(&str, Text); 5] = [
    ("every", Text("Every message", "Chaque message")),
    ("agent", Text("Conversation start", "Début de conversation")),
    ("mochi", Text("Mochi prompt", "Prompt des mochis")),
    ("delegation", Text("Subagents", "Sous-agents")),
    ("coordination", Text("Coordination", "Coordination")),
];

/// Around what is in a frame, and between two things there.
const SIDE: f32 = 12.0;
const GAP: f32 = 8.0;
const TOP: f32 = 28.0;
/// A text that is taller scrolls in its place.
const TALLEST: f32 = 220.0;

#[derive(Deserialize)]
struct Block {
    id: String,
    name: [String; 2],
    /// Which conversations get it, when not all do.
    when: Option<[String; 2]>,
    /// Only there when Boite writes it by itself.
    text: Option<String>,
    #[serde(default)]
    variants: Vec<Variant>,
    #[serde(skip)]
    is_own: bool,
}

/// What takes the place of a part of the text in some conversations.
#[derive(Deserialize)]
struct Variant {
    when: [String; 2],
    text: String,
}

static BLOCKS: LazyLock<Vec<Block>> = LazyLock::new(|| {
    let texts: HashMap<_, _> = include_str!("../../../core/src/guide/blocks.txt")
        .split("\n[")
        .filter_map(|block| block.trim_start_matches('[').split_once("]\n"))
        .collect();
    // It is ours: a test reads it.
    let mut all: Vec<Block> = serde_json::from_str(include_str!("instructions.json")).unwrap_or_default();
    for block in &mut all {
        block.is_own = block.text.is_some();
        block.text = block.text.take().or_else(|| texts.get(&*block.id).map(|text| text.trim_end().into()));
    }
    all
});

impl Block {
    fn text(&self) -> &str {
        self.text.as_deref().unwrap_or_default()
    }
}

const fn said([en, fr]: &'static [String; 2]) -> Text {
    Text(en.as_str(), fr.as_str())
}

/// What a person does on the card: one block is written at a time.
#[derive(Clone, Default)]
struct Hand {
    open: Option<&'static str>,
    /// The edits are on their way to the core, and whether what is open shuts once it took them.
    sent: Option<bool>,
    refused: Option<String>,
}

pub fn show(form: &mut Form) {
    let (words, store, id) = (form.view.set.words, form.view.store, Id::unique("instructions"));
    // All the edits are sent each time: one made before they are known would be the only one left.
    if !store.has_settings() {
        return form.card(words.say(TITLE), |form| form.wait());
    }
    let none = Map::new();
    let edits = store.settings.get(KEY).and_then(Value::as_object).unwrap_or(&none);
    let mut mine: Hand = hand(form.ui.ctx(), store, id);
    match store.facts.of::<settings::Set>().filter(|_| mine.sent.is_some()) {
        Some(Err(reason)) => (mine.sent, mine.refused) = (None, Some(reason.into())),
        // The settings have them by now.
        Some(Ok(_)) => {
            if mine.sent.take() == Some(true) {
                mine.open = None;
            }
        }
        None => {}
    }
    head(form, &mut mine, edits);
    form.card("", |form| {
        form.note(words.say(HINT), form.view.set.theme.muted);
        if let Some(refused) = &mine.refused {
            form.note(refused, form.view.set.theme.danger);
        }
        for (group, name) in GROUPS {
            let of = |id: &str| id.split('.').next() == Some(group);
            let changed = edits.keys().filter(|id| of(id)).count();
            let mark = if changed > 0 { format!("{} · {changed}", words.say(EDITED)) } else { String::new() };
            if group == "every" || changed > 0 {
                form.begin_open(words.say(name));
            }
            if form.group(words.say(name), &mark) {
                for block in BLOCKS.iter().filter(|block| of(&block.id)) {
                    form.part(&block.id, mine.sent.is_none(), |form| self::block(form, &mut mine, edits, block));
                }
                form.more(4.0);
            }
        }
    });
    keep(form.ui.ctx(), store, id, mine);
}

/// The title, and beside it what gives every block its own text back.
fn head(form: &mut Form, mine: &mut Hand, edits: &Map<String, Value>) {
    let (set, words) = (form.view.set, form.view.set.words);
    let (title, does) = (words.say(TITLE), (words.say(TITLE), words.say(RESET_ALL)));
    let wide = set.line(title, Theme::text(Face::Title, TEXT_TITLE, Color32::WHITE), f32::INFINITY).size().x;
    let head = form.head(title);
    form.part("all", !edits.is_empty() && mine.sent.is_none(), |form| {
        let left = head.left() + crate::form::PAD + wide + 6.0;
        let size = vec2(sure_wide(form.ui, set, does), TOP);
        let place = Rect::from_min_size(pos2(left, head.center().y - TOP / 2.0), size);
        if sure_button(form.ui, set, place, does) {
            send(form, mine, Map::new(), true);
        }
    });
}

/// Has these edits be all there are.
fn send(form: &mut Form, mine: &mut Hand, edits: Map<String, Value>, shuts: bool) {
    form.orders.extend(Order::sets(KEY, edits.into()));
    (mine.sent, mine.refused) = (Some(shuts), None);
}

/// One of them in its frame.
fn block(form: &mut Form, mine: &mut Hand, edits: &Map<String, Value>, block: &'static Block) {
    let words = form.view.set.words;
    let edit = edits.get(&block.id).and_then(Value::as_str);
    let now = edit.unwrap_or(block.text());
    let is_open = mine.open == Some(&*block.id);
    let name = words.say(said(&block.name));
    let wide = form.wide() - 2.0 * SIDE;
    let below = if is_open { written(form, name, now, wide) } else { reads(form, block, now, wide) };
    let tall = 2.0 * SIDE + TOP + below.iter().map(|part| GAP + part.tall()).sum::<f32>();
    let Some(place) = form.frame(tall, edit.is_some()) else { return };
    let place = place.shrink(SIDE);
    top(form, mine, (place, name), edits, block);
    let mut at = place.left_top() + vec2(0.0, TOP + GAP);
    for (nth, part) in below.into_iter().enumerate() {
        let tall = part.tall();
        let place = Rect::from_min_size(at, vec2(wide, tall));
        match part {
            Part::Says(text, ink) => drop(form.read(at, text, ink)),
            Part::Text(text) => shows(form, place, text, nth),
            Part::Field(_) => drop(form.write(place, name, now, Field { tall: true, stays: true, ..Field::default() })),
            Part::Buttons => buttons(form, mine, (place, name, now), edits, block),
        }
        at.y += tall + GAP;
    }
}

/// What is under the name of a block, from its top.
enum Part {
    Says(Arc<Galley>, Color32),
    /// What an agent reads, which scrolls when it is long.
    Text(Arc<Galley>),
    Field(f32),
    Buttons,
}

impl Part {
    fn tall(&self) -> f32 {
        match self {
            Self::Says(text, _) => text.size().y,
            Self::Text(text) => text.size().y.min(TALLEST),
            Self::Field(tall) => *tall,
            Self::Buttons => 32.0,
        }
    }
}

/// A block that is written: as tall as what is in it.
fn written(form: &Form, name: &str, now: &str, wide: f32) -> Vec<Part> {
    let format = Theme::text(Face::Text, TEXT_BODY, Color32::WHITE);
    let text = form.view.set.text(form.held(name).unwrap_or(now), format, wide - 24.0);
    vec![Part::Field((text.size().y + 24.0).max(120.0)), Part::Buttons]
}

/// A block that is read.
fn reads(form: &Form, block: &'static Block, now: &str, wide: f32) -> Vec<Part> {
    let (set, words, theme) = (form.view.set, form.view.set.words, form.view.set.theme);
    let says =
        |text: &str| Part::Says(set.text(text, Theme::text(Face::Text, TEXT_META, theme.muted), wide), theme.muted);
    let mut all: Vec<_> = block.when.iter().map(|when| says(words.say(said(when)))).collect();
    if now.is_empty() {
        all.push(says(words.say(LEFT_OUT)));
        return all;
    }
    all.push(Part::Text(set.job(filled(theme, now, block.is_own, wide))));
    for variant in &block.variants {
        all.push(says(words.say(said(&variant.when))));
        all.push(Part::Text(set.job(filled(theme, &variant.text, true, wide))));
    }
    if block.is_own {
        all.push(says(words.say(READ_ONLY_HINT)));
    }
    all
}

/// A text as an agent reads it, where each `{value}` that Boite fills stands out.
fn filled(theme: &Theme, text: &str, has_values: bool, wide: f32) -> LayoutJob {
    let plain = TextFormat { line_height: Some(18.0), ..Theme::text(Face::Mono, 12.0, theme.foreground) };
    let value = TextFormat {
        line_height: Some(18.0),
        italics: true,
        background: theme.accent_soft,
        ..Theme::text(Face::Text, 12.0, theme.accent_text)
    };
    let mut job = LayoutJob { wrap: TextWrapping::wrap_at_width(wide), ..LayoutJob::default() };
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('{').filter(|_| has_values) {
        let Some((name, after)) = after.split_once('}') else { break };
        job.append(before, 0.0, plain.clone());
        job.append(name, 0.0, value.clone());
        rest = after;
    }
    job.append(rest, 0.0, plain);
    job
}

fn shows(form: &mut Form, place: Rect, text: Arc<Galley>, nth: usize) {
    let ink = form.view.set.theme.foreground;
    if text.size().y <= place.height() {
        form.read(place.min, text, ink);
        return;
    }
    let mut inside = form.ui.new_child(UiBuilder::new().max_rect(place).id_salt(("long", nth)));
    inside.set_clip_rect(place.intersect(form.ui.clip_rect()));
    ScrollArea::vertical().max_height(place.height()).auto_shrink(false).show(&mut inside, |ui| {
        crate::lit::label(ui, text);
    });
}

/// The name of a block, what became of it, and what a person can do with it.
fn top(
    form: &mut Form,
    mine: &mut Hand,
    (place, name): (Rect, &'static str),
    edits: &Map<String, Value>,
    block: &'static Block,
) {
    let (set, words, theme) = (form.view.set, form.view.set.words, form.view.set.theme);
    let middle = place.top() + TOP / 2.0;
    let said = set.line(name, Theme::text(Face::Title, TEXT_META, theme.foreground), place.width() / 2.0);
    let end = pos2(place.left() + said.size().x + 8.0, middle);
    form.read(Align2::LEFT_CENTER.anchor_size(pos2(place.left(), middle), said.size()).min, said, theme.foreground);
    let is_edited = edits.contains_key(&block.id);
    if block.is_own {
        form.mark(end, words.say(READ_ONLY), (theme.active, theme.muted));
    } else if is_edited {
        form.mark(end, words.say(EDITED), (theme.accent_soft, theme.accent_text));
    }
    let mut right = place.right();
    if is_edited {
        let does = (name, words.say(RESET));
        let size = vec2(sure_wide(form.ui, set, does), TOP);
        let button = Rect::from_min_size(pos2(right - size.x, place.top()), size);
        form.part("reset", mine.sent.is_none(), |form| {
            if sure_button(form.ui, set, button, does) {
                let mut edits = edits.clone();
                edits.remove(&block.id);
                let shuts = mine.open == Some(&*block.id);
                send(form, mine, edits, shuts);
            }
        });
        right = button.left() - 4.0;
    }
    if !block.is_own
        && mine.open != Some(&*block.id)
        && form.end(&mut right, middle, (None, words.say(EDIT)), Look::Bare).clicked()
    {
        // What was written and not saved is given up, as it is by Cancel.
        form.forget(name);
        form.take(name);
        (mine.open, mine.refused) = (Some(&*block.id), None);
    }
}

/// What a person does with what they wrote, and how much of it there may be.
fn buttons(
    form: &mut Form,
    mine: &mut Hand,
    (place, name, now): (Rect, &str, &str),
    edits: &Map<String, Value>,
    block: &'static Block,
) {
    let (set, words, theme) = (form.view.set, form.view.set.words, form.view.set.theme);
    let draft = form.held(name).unwrap_or(now).to_string();
    // As the core counts them.
    let length = draft.encode_utf16().count();
    let (is_long, middle) = (length > MOST, place.center().y);
    let ink = if is_long { theme.danger } else { theme.muted };
    let said =
        set.line(words.fill(LENGTH, words.grouped(length as u64)), Theme::text(Face::Text, TEXT_META, ink), 300.0);
    form.read(place.left_center() - vec2(0.0, said.size().y / 2.0), said, ink);
    let mut right = place.right();
    form.part("save", !is_long && mine.sent.is_none(), |form| {
        if form.end(&mut right, middle, (None, words.say(SAVE)), Look::Primary).clicked() {
            let mut edits = edits.clone();
            // Its own text written again is no edit.
            if draft == block.text() {
                edits.remove(&block.id);
            } else {
                edits.insert(block.id.clone(), draft.into());
            }
            send(form, mine, edits, true);
        }
    });
    if form.end(&mut right, middle, (None, words.say(CANCEL)), Look::Bare).clicked() {
        mine.open = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_block_has_a_name_a_group_and_a_text() {
        assert_eq!(BLOCKS.len(), 53);
        for block in &*BLOCKS {
            assert!(!block.text().is_empty(), "{}", block.id);
            assert!(block.name.iter().all(|name| !name.is_empty()), "{}", block.id);
            assert!(GROUPS.iter().any(|(group, _)| block.id.split('.').next() == Some(group)), "{}", block.id);
        }
        // The core has no text that the card does not show.
        let known = include_str!("../../../core/src/guide/blocks.txt").lines();
        let known = known.filter(|line| line.starts_with('[') && line.ends_with(']') && line.contains('.')).count();
        assert_eq!(BLOCKS.iter().filter(|block| !block.is_own).count(), known);
    }

    #[test]
    fn a_value_that_boite_fills_loses_its_braces() {
        let job = filled(&Theme::of(&egui::Context::default()), "of {parent}, on {branch}.", true, 400.0);
        assert_eq!((&*job.text, job.sections.len()), ("of parent, on branch.", 5));
        assert_eq!(filled(&Theme::of(&egui::Context::default()), "{\"kind\":1}", false, 400.0).text, "{\"kind\":1}");
    }
}
