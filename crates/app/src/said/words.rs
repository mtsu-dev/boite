//! The words of a message: in their bubble, or as the plan they are.

use super::{
    GAP, IN, Laid, PAD, Scene,
    placed::{stand, told},
};
use crate::{
    app::Order,
    markdown::{self, Tier, Told},
    plan,
    sheet::{Act, Setter, Sheet},
    shown::{Held, Want, Which},
    store::Message,
    texts::{COPY, DOWNLOAD, OF_ALL, SAVE, Text},
    theme::{Face, RADIUS_BUBBLE, TEXT_META, Theme, icon},
};
use api::messages::Role;
use egui::{Color32, CornerRadius, Pos2, Rect, pos2, vec2};

const PLAN: Text = Text("Plan", "Plan");
const WRITING: Text = Text("Writing", "Écrit");
const KEEP: Text = Text("Save to folder", "Enregistrer dans le dossier");
const KEPT: Text = Text("Saved as {}", "Enregistré sous {}");
/// The most that the buttons of a plan take.
const TOOLS: f32 = 330.0;
/// The line of a plan that says so.
const HEAD: f32 = 32.0;
/// The line of the dots under what is being written.
const DOTS: f32 = 24.0;

/// What tells the words of a part apart that have a page between them.
const BITS: usize = 1 << 16;
/// Whether the name of a file leads to it.
const fn names(scene: &Scene) -> bool {
    scene.store.reading.files || scene.store.reading.outside
}

/// `bare` words have no bubble: they are not the answer.
pub(super) fn words(scene: &Scene, message: &Message, index: usize, text: &str, bare: bool, laid: &mut Laid) -> Sheet {
    let settled = message.head.role == Role::Assistant && !message.streams();
    if settled && plan::written(text).is_some() {
        return plan(scene, message, index, text, laid);
    }
    let (said, of) = (told(scene.shapes, message, text), (message.head.id, index));
    let placing = scene.shapes.placing(scene.open, message.head.turn_id);
    let streams = message.streams() && index + 1 == message.parts.len();
    let said = if streams { begun(&said) } else { &said[..] };
    let (mut sheet, mut from, mut last) = (Sheet::default(), 0, 0);
    let mut add = |part: Sheet| {
        if part.size.y > 0.0 {
            let top = if sheet.size.y > 0.0 { sheet.size.y + GAP } else { 0.0 };
            sheet.place(&part, vec2(0.0, top));
        }
    };
    for (nth, place) in placing.places.iter().filter(|place| place.of == of).enumerate() {
        // Two pictures of one link have the same line.
        add(bubble(scene, (of.0, index + nth * BITS), &said[from..place.line.start.max(from)], bare, false, laid));
        stand(scene, place, placing.waits()).into_iter().for_each(&mut add);
        from = place.line.end.max(from);
        last = nth + 1;
    }
    add(bubble(scene, (of.0, index + last * BITS), &said[from..], bare, streams, laid));
    sheet
}

/// What is drawn of words that still come: the line that is to be a picture is no link until it is one.
fn begun(said: &str) -> &str {
    let last = said.rfind('\n').map_or(0, |end| end + 1);
    if said[last..].trim_start().starts_with("![") { &said[..last] } else { said }
}

/// Words with no page among them.
fn bubble(scene: &Scene, from: Which, said: &str, bare: bool, streams: bool, laid: &mut Laid) -> Sheet {
    let set = scene.set;
    if said.trim().is_empty() {
        return Sheet::default();
    }
    let ink = if bare { set.theme.muted } else { set.theme.foreground };
    let begins = streams && !laid.prose.contains_key(&from.1);
    let known = laid.prose.entry(from.1).or_default();
    let told = Told { from: Some(from), folds: scene.folds, streams, begins, tier: Tier::Answer, files: names(scene) };
    let words = markdown::answer(set, said, scene.width - IN - PAD.x * 2.0, ink, known, Some(&told));
    let mut sheet = Sheet::default();
    let bubble = Rect::from_min_size(Pos2::ZERO, words.size + PAD * 2.0);
    if !bare {
        let corners = CornerRadius { sw: 6, ..CornerRadius::same(RADIUS_BUBBLE) };
        sheet.fill(bubble, corners, set.theme.surface_2, set.theme.border);
    }
    sheet.place(&words, PAD);
    sheet.size = bubble.size();
    if streams {
        writing(set, &mut sheet, PAD.x, words.size.y + PAD.y + 4.0);
        sheet.size.y += DOTS + 1.0;
    }
    sheet
}

/// Three dots under the words that still come.
fn writing(set: &Setter, sheet: &mut Sheet, left: f32, top: f32) {
    sheet.told(Rect::from_min_size(pos2(left, top), vec2(23.0, DOTS)), set.words.say(WRITING), false);
    for nth in 0..3 {
        let dot = pos2(left + nth as f32 * 9.0, top + DOTS / 2.0 - 4.5);
        sheet.fill(Rect::from_min_size(dot, vec2(5.0, 5.0)), 3, set.theme.muted, Color32::TRANSPARENT);
    }
}

/// A plan, in the text without a box: it is read, and can be copied and kept.
pub(super) fn plan(scene: &Scene, message: &Message, index: usize, text: &str, laid: &mut Laid) -> Sheet {
    let (set, width, from) = (scene.set, scene.width - IN, (message.head.id, index));
    let (theme, middle) = (set.theme, HEAD / 2.0 + 2.0);
    let told = Told {
        from: Some(from),
        folds: scene.folds,
        streams: false,
        begins: false,
        tier: Tier::Plan,
        files: names(scene),
    };
    let known = laid.prose.entry(index).or_default();
    let body = plan::written(text).unwrap_or(text);
    let body = markdown::answer(set, body, width - 4.0, theme.muted, known, Some(&told));
    let mut sheet = Sheet::default();
    sheet.fill(Rect::from_min_size(Pos2::ZERO, vec2(width, 1.0)), 0, theme.border, Color32::TRANSPARENT);
    let title = set.line(set.words.say(PLAN), Theme::text(Face::Title, 15.0, theme.foreground), width);
    let mut left = title.size().x + 10.0;
    sheet.text(pos2(0.0, middle - title.size().y / 2.0), title);
    let (ticked, all) = plan::steps(text);
    let count = (all > 0).then(|| set.words.fill(OF_ALL, ticked).replace("{all}", &all.to_string()));
    let held = scene.open.files.get(&from);
    let kept = held.and_then(|held| match held {
        Held::There(path) => Some(set.words.fill(KEPT, path.file_name()?.display())),
        Held::Failed(_, why) => Some(why.clone()),
        Held::Coming(_) => None,
    });
    for said in count.into_iter().chain(kept) {
        let ink = if matches!(held, Some(Held::Failed(..))) { theme.danger } else { theme.muted };
        let said = set.line(said, Theme::text(Face::Text, TEXT_META, ink), width - left - TOOLS);
        let right = left + said.size().x + 10.0;
        sheet.note(pos2(left, middle - said.size().y / 2.0), said);
        left = right;
    }
    sheet.place(&body, vec2(0.0, HEAD + 6.0));
    sheet.size.x = width;
    let does = |want| Act::Does(Order::File(from, want));
    let say = |text: Text| set.words.say(text);
    let tools = [
        (icon::FOLDER_OPEN, (say(SAVE), say(KEEP)), does(Want::Keep)),
        (icon::TAKE, (say(DOWNLOAD), say(DOWNLOAD)), does(Want::Save)),
        (icon::COPY, (say(COPY), say(COPY)), Act::Does(Order::Copy(text.into()))),
    ];
    let (mut aside, mut right) = (Sheet::default(), width);
    for (mark, names, act) in tools {
        right = aside.word(set, (right, middle), Some(mark), names, act) - 2.0;
    }
    let size = sheet.size;
    super::beside(set, &mut sheet, size, aside);
    sheet
}
