//! The words of a message: in their bubble, or as the plan they are.

use super::{IN, Laid, PAD, Scene};
use crate::{
    app::Order,
    markdown::{self, Tier, Told, cut},
    plan,
    sheet::{Act, Sheet},
    shown::{Held, Want},
    store::Message,
    texts::{COPY, DOWNLOAD, Text},
    theme::{Face, RADIUS_BUBBLE, TEXT_META, Theme, icon},
};
use api::messages::Role;
use egui::{Color32, CornerRadius, Pos2, Rect, pos2, vec2};

const PLAN: Text = Text("Plan", "Plan");
const TICKED: Text = Text("{} of {all}", "{} sur {all}");
const KEEP: Text = Text("Save to folder", "Enregistrer dans le dossier");
const KEPT: Text = Text("Saved as {}", "Enregistré sous {}");
/// The line of a plan that says so.
const HEAD: f32 = 32.0;

/// `bare` words have no bubble: they are not the answer.
pub(super) fn words(scene: &Scene, message: &Message, index: usize, text: &str, bare: bool, laid: &mut Laid) -> Sheet {
    let set = scene.set;
    let settled = message.head.role == Role::Assistant && !message.streams();
    if settled && plan::written(text).is_some() {
        return plan(scene, message, index, text, laid);
    }
    let ink = if bare { set.theme.muted } else { set.theme.foreground };
    let known = laid.prose.entry(index).or_default();
    let streams = message.streams() && index + 1 == message.parts.len();
    let told = Told { from: (message.head.id, index), folds: scene.folds, streams, tier: Tier::Answer };
    let said = if settled { cut(text).0 } else { text.into() };
    if said.trim().is_empty() {
        return Sheet::default();
    }
    let words = markdown::answer(set, &said, scene.width - IN - PAD.x * 2.0, ink, known, Some(&told));
    let mut sheet = Sheet::default();
    let bubble = Rect::from_min_size(Pos2::ZERO, words.size + PAD * 2.0);
    if !bare {
        let corners = CornerRadius { sw: 6, ..CornerRadius::same(RADIUS_BUBBLE) };
        sheet.fill(bubble, corners, set.theme.surface_2, set.theme.frame_edge);
    }
    sheet.place(&words, PAD);
    sheet.size = bubble.size();
    sheet
}

/// A plan, in the text without a box: it is read, and can be copied and kept.
pub(super) fn plan(scene: &Scene, message: &Message, index: usize, text: &str, laid: &mut Laid) -> Sheet {
    let (set, width, from) = (scene.set, scene.width - IN, (message.head.id, index));
    let (theme, middle) = (set.theme, HEAD / 2.0 + 2.0);
    let told = Told { from, folds: scene.folds, streams: false, tier: Tier::Plan };
    let known = laid.prose.entry(index).or_default();
    let body = plan::written(text).unwrap_or(text);
    let body = markdown::answer(set, body, width - 4.0, theme.muted, known, Some(&told));
    let mut sheet = Sheet::default();
    sheet.fill(Rect::from_min_size(Pos2::ZERO, vec2(width, 1.0)), 0, theme.border, Color32::TRANSPARENT);
    let title = set.line(set.words.say(PLAN), Theme::text(Face::Title, 15.0, theme.foreground), width);
    let mut left = title.size().x + 10.0;
    sheet.text(pos2(0.0, middle - title.size().y / 2.0), title);
    let (ticked, all) = plan::steps(text);
    let count = (all > 0).then(|| set.words.fill(TICKED, ticked).replace("{all}", &all.to_string()));
    let held = scene.open.files.get(&from);
    let kept = held.and_then(|held| match held {
        Held::There(path) => Some(set.words.fill(KEPT, path.file_name()?.display())),
        Held::Failed(_, why) => Some(why.clone()),
        Held::Coming(_) => None,
    });
    for said in count.into_iter().chain(kept) {
        let ink = if matches!(held, Some(Held::Failed(..))) { theme.danger } else { theme.muted };
        let said = set.line(said, Theme::text(Face::Text, TEXT_META, ink), width - left - 110.0);
        let right = left + said.size().x + 10.0;
        sheet.text(pos2(left, middle - said.size().y / 2.0), said);
        left = right;
    }
    sheet.place(&body, vec2(0.0, HEAD + 6.0));
    sheet.size.x = width;
    let does = |want| Act::Does(Order::File(from, want));
    let tools = [
        (icon::FOLDER_OPEN, set.words.say(KEEP), does(Want::Keep)),
        (icon::TAKE, set.words.say(DOWNLOAD), does(Want::Save)),
        (icon::COPY, set.words.say(COPY), Act::Does(Order::Copy(text.into()))),
    ];
    markdown::tools(set, &mut sheet, middle, tools);
    sheet
}
