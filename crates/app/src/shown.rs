//! A file of a conversation: a picture as it is, anything else as a card that opens, keeps or plays it.

pub mod live;
mod saved;
pub mod sound;

pub use live::{Frame, Word};
pub use saved::{Held, Source, Step, Want, Which, cut, fetched, put, read, save};
pub use sound::Player;

use crate::{
    app::Order,
    pictures::Picture,
    said::Scene,
    sheet::{Act, Look, Setter, Sheet, meta},
    texts::{DOWNLOAD, OPEN_IT, RETRY, SHOW_IN_FOLDER, Text},
    theme::{Face, RADIUS_LG, RADIUS_SM, TEXT_META, Theme, icon},
    voice,
};
use api::{
    MessageId,
    attachments::IMAGES,
    messages::{Outline, Part},
};
use egui::{Align2, Color32, CornerRadius, Galley, Pos2, Rect, Vec2, pos2, vec2};
use std::sync::Arc;

pub const SAVED: Text = Text("Saved in Downloads", "Enregistré dans Téléchargements");
pub const NOT_HAD: Text = Text("Could not open this file", "Impossible d'ouvrir ce fichier");
/// The widest a card is.
const WIDEST: f32 = 560.0;

/// A picture as large as its place lets it be, or the name of another file.
pub fn file(scene: &Scene, message: MessageId, index: usize, part: &Part, most: Vec2) -> Option<Sheet> {
    let (kind, name, outline) = match part {
        Part::Image(image) => (&image.mime_type, image.alt.as_ref(), &image.outline),
        Part::File(file) => (&file.mime_type, file.name.as_ref(), &file.outline),
        Part::Artifact(file) => (&file.mime_type, Some(&file.name), &file.outline),
        _ => return None,
    };
    let (set, name) = (scene.set, name.unwrap_or(kind));
    let mut sheet = Sheet::default();
    if IMAGES.contains(&&**kind) {
        let size = outline.width.zip(outline.height).map_or(vec2(480.0, 360.0), |(x, y)| vec2(x as f32, y as f32));
        let place = Rect::from_min_size(Pos2::ZERO, size * (most / size).min_elem().min(1.0));
        let picture = Picture { message, part: index, document: None, side: 0 };
        let picture = picture.at(place.size().max_elem(), set.ctx.pixels_per_point());
        let mut corners = CornerRadius::same(RADIUS_LG);
        if !matches!(part, Part::Image(_)) {
            under(scene, &mut sheet, place, ((message, index), name), outline);
            (corners.sw, corners.se) = (0, 0);
        }
        sheet.picture(place, picture, corners, false);
        sheet.press(place, name, Look::Drawn, Order::Look(picture, name.clone()));
        if place.width().min(place.height()) > 80.0 {
            let corner = Rect::from_min_size(pos2(place.right() - 40.0, 10.0), Vec2::splat(30.0));
            let mut larger = Sheet::default();
            larger.fill(corner, RADIUS_SM, set.theme.surface_2, set.theme.border);
            larger.mark(Align2::CENTER_CENTER, corner.center(), set.icon(icon::LARGER, 15.0, set.theme.foreground));
            sheet.aside(place, larger);
        }
        return Some(sheet);
    }
    Some(card(scene, (message, index), (name, kind), outline, most.x.min(WIDEST)))
}

/// A file that is no picture: its name opens it, and it can be kept, shown in its folder, or heard.
fn card(scene: &Scene, of: Which, (name, kind): (&str, &str), outline: &Outline, most: f32) -> Sheet {
    let (set, mut sheet) = (scene.set, Sheet::default());
    let sound = kind.starts_with("audio/");
    let held = scene.open.files.get(&of);
    let named = if voice::length(name).is_some() { set.words.say(voice::NOTE) } else { name };
    let label = set.line(named, Theme::text(Face::Text, TEXT_META, set.theme.foreground), most - 140.0);
    let about = about(set, held, outline);
    let width =
        if sound { most } else { (label.size().x.max(about.size().x) + 140.0).clamp(240.0_f32.min(most), most) };
    let failed = if let Some(Held::Failed(want, why)) = held { Some((*want, why)) } else { None };
    let top = if sound { 48.0 } else { 0.0 };
    let place = Rect::from_min_size(Pos2::ZERO, vec2(width, top + if failed.is_some() { 96.0 } else { 60.0 }));
    sheet.fill(place, RADIUS_LG, set.theme.card, set.theme.edge);
    if sound {
        sheet.sound(set, place.with_max_y(top).shrink2(vec2(10.0, 0.0)), of, name);
        sheet.fill(
            Rect::from_min_size(pos2(1.0, top), vec2(width - 2.0, 1.0)),
            0,
            set.theme.border,
            Color32::TRANSPARENT,
        );
    }
    let middle = top + 30.0;
    let mark = match kind.split('/').next() {
        Some("audio") => icon::MUSIC,
        Some("video") => icon::FILM,
        Some("image") => icon::IMAGE,
        _ => icon::FILE_TEXT,
    };
    let left = tools(set, &mut sheet, of, held, pos2(width - 24.0, middle));
    let opens = Rect::from_min_max(pos2(6.0, middle - 24.0), pos2(left - 4.0, middle + 24.0));
    sheet.press(opens, set.words.fill(OPEN_IT, name), Look::Bare, Order::File(of, Want::Open));
    sheet.mark(Align2::CENTER_CENTER, pos2(21.0, middle), set.icon(mark, 18.0, set.theme.muted));
    sheet.mark(Align2::LEFT_CENTER, pos2(40.0, middle - 10.0), label);
    sheet.mark(Align2::LEFT_CENTER, pos2(40.0, middle + 10.0), about);
    if let Some(Held::Coming(came)) = held {
        let part = *came as f32 / outline.bytes.unwrap_or_default().max(1) as f32;
        let line = Rect::from_min_size(pos2(12.0, middle + 24.0), vec2(width - 24.0, 4.0));
        sheet.fill(line, 2, set.theme.accent_soft, Color32::TRANSPARENT);
        let done = line.with_max_x(line.left() + line.width() * part.min(1.0));
        sheet.fill(done, 2, set.theme.accent, Color32::TRANSPARENT);
    }
    if let Some((want, why)) = failed {
        let middle = middle + 44.0;
        let left = sheet.button(set, width - 10.0, middle, set.words.say(RETRY), Look::Bare, Order::File(of, want));
        let said = format!("{}. {why}", set.words.say(NOT_HAD));
        let said = set.line(said, Theme::text(Face::Text, TEXT_META, set.theme.danger), left - 20.0);
        sheet.mark(Align2::LEFT_CENTER, pos2(12.0, middle), said);
    }
    sheet
}

/// What can be done with a file besides opening it, from the right. Returns where that begins.
fn tools(set: &Setter, sheet: &mut Sheet, of: Which, held: Option<&Held>, at: Pos2) -> f32 {
    let say = |text| set.words.say(text);
    if let Some(Held::Coming(_)) = held {
        sheet.spin(at);
        return at.x - 14.0;
    }
    if let Some(Held::There(_)) = held {
        sheet.tool(set, at, icon::CHECK, say(SAVED), Act::Tells);
        let at = at - vec2(32.0, 0.0);
        sheet.tool(set, at, icon::FOLDER_OPEN, say(SHOW_IN_FOLDER), Act::Does(Order::File(of, Want::Show)));
        return at.x - 14.0;
    }
    sheet.tool(set, at, icon::TAKE, say(DOWNLOAD), Act::Does(Order::File(of, Want::Save)));
    at.x - 14.0
}

/// How large a file is, or where it stands on its way here.
fn about(set: &Setter, held: Option<&Held>, outline: &Outline) -> Arc<Galley> {
    let weight = outline.bytes.map(|bytes| set.words.weight(bytes));
    let said = match held {
        Some(Held::There(_)) => set.words.say(SAVED).into(),
        Some(Held::Coming(came)) => {
            let came = set.words.weight(*came);
            weight.map_or(came.clone(), |whole| format!("{came} / {whole}"))
        }
        _ => {
            let size = outline.width.zip(outline.height).map(|(x, y)| format!("{x} \u{d7} {y}"));
            weight.into_iter().chain(size).collect::<Vec<_>>().join(" \u{b7} ")
        }
    };
    meta(set, said, set.theme.muted)
}

/// What a picture that the agent made is called, and how large it is.
fn under(scene: &Scene, sheet: &mut Sheet, place: Rect, (of, name): (Which, &str), outline: &Outline) {
    let (set, held) = (scene.set, scene.open.files.get(&of));
    // A small one leaves room for its name.
    let place = place.with_max_x(place.right().max(240.0));
    sheet.fill(place.with_max_y(place.bottom() + 63.0), RADIUS_LG, set.theme.card, Color32::TRANSPARENT);
    let middle = place.bottom() + 32.0;
    sheet.mark(Align2::CENTER_CENTER, pos2(21.0, middle), set.icon(icon::IMAGE, 16.0, set.theme.muted));
    let left = tools(set, sheet, of, held, pos2(place.right() - 24.0, middle));
    let name = set.line(name, Theme::text(Face::Text, TEXT_META, set.theme.foreground), left - 44.0);
    sheet.mark(Align2::LEFT_CENTER, pos2(40.0, middle - 11.0), name);
    let about = match held {
        Some(Held::Failed(_, why)) => set.line(why, Theme::text(Face::Text, TEXT_META, set.theme.danger), left - 44.0),
        _ => about(set, held, outline),
    };
    sheet.mark(Align2::LEFT_CENTER, pos2(40.0, middle + 11.0), about);
}
