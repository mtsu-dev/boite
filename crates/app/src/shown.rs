//! A file of a conversation: a picture as it is, anything else as a card that opens, keeps or plays it.

pub mod film;
mod held;
pub mod live;
#[cfg_attr(target_arch = "wasm32", path = "browser/saved.rs")]
mod saved;
pub mod sound;

pub use held::{Held, Source, Step, Want, Which, cut};
pub use live::{Frame, Word};
pub use saved::{VIEWS, brought, fetched, gather, put, read};
pub use sound::Player;

/// A part of what comes to be put among the downloads, or why it does not.
pub type Piece = Result<Vec<u8>, String>;

use held::HEAVIEST;

use crate::{
    app::Order,
    outside::SENDS,
    pictures::{Picture, shapes},
    said::Scene,
    sheet::{Act, Look, Setter, Sheet, meta},
    texts::{DOWNLOAD, GONE_FILE, GONE_PICTURE, OPEN, OPEN_IT, RETRY, SEND_TO, SHOW_IN_FOLDER, Text, UNSEEN},
    theme::{Face, RADIUS_LG, RADIUS_MD, RADIUS_SM, TEXT_BODY, TEXT_META, Theme, icon},
    voice,
};
use api::{
    MessageId,
    messages::{File as FilePart, Outline, Part},
};
use egui::{Align2, Color32, CornerRadius, Galley, Pos2, Rect, Vec2, pos2, vec2};
use std::sync::Arc;

pub const SAVED: Text = Text("Saved in Downloads", "Enregistré dans Téléchargements");
pub const NOT_HAD: Text = Text("Could not open this file", "Impossible d'ouvrir ce fichier");
/// The widest a card is.
const WIDEST: f32 = 560.0;
/// The highest a film is, and the narrowest its place is: its tools stand there.
const HIGHEST: f32 = 480.0;
const NARROWEST: f32 = 320.0;

/// A picture as large as its place lets it be, or the name of another file.
pub fn file(scene: &Scene, message: MessageId, index: usize, part: &Part, most: Vec2) -> Option<Sheet> {
    let (kind, name, outline) = match part {
        Part::Image(image) => (&image.mime_type, image.alt.as_ref(), &image.outline),
        Part::File(file) => (&file.mime_type, file.name.as_ref(), &file.outline),
        Part::Artifact(file) => (&file.mime_type, Some(&file.name), &file.outline),
        _ => return None,
    };
    let (set, name) = (scene.set, name.unwrap_or(kind));
    if outline.gone.is_some() {
        return Some(gone(set, name, kind, most.x.min(WIDEST)));
    }
    let mut sheet = Sheet::default();
    let of = (message, index);
    let film = kind.starts_with("video/").then(|| film::known(set.ctx, of));
    if let Some(known) = &film
        && !matches!(known, Some(Err(_)))
    {
        let known = known.as_ref().and_then(|known| known.as_ref().ok());
        playing(scene, &mut sheet, (of, kind, name), (known, outline), most);
        return Some(sheet);
    }
    let drawn = scene.open.shapes.get(&of).copied();
    if shapes::is_seen(kind) && drawn != Some(None) {
        let told = outline.width.zip(outline.height).map(|(x, y)| vec2(x as f32, y as f32));
        let size = told.or(drawn.flatten()).unwrap_or(vec2(480.0, 360.0));
        let place = Rect::from_min_size(Pos2::ZERO, size * (most / size).min_elem().min(1.0));
        let picture = Picture { message, part: index, document: None, side: 0 };
        let (long, scale) = (place.size().max_elem(), set.ctx.pixels_per_point());
        let picture = if shapes::is_kind(kind) { picture.drawn(long, scale) } else { picture.at(long, scale) };
        let mut corners = CornerRadius::same(RADIUS_LG);
        if !matches!(part, Part::Image(_)) {
            under(scene, &mut sheet, place, (of, kind, name), (outline, None));
            (corners.sw, corners.se) = (0, 0);
        }
        sheet.picture(place, picture, corners, false);
        sheet.press(place, name, Look::Drawn, Order::Look(picture, name.clone()));
        if place.width().min(place.height()) > 80.0 {
            let corner = Rect::from_min_size(pos2(place.right() - 40.0, 10.0), Vec2::splat(30.0));
            let mut larger = Sheet::default();
            larger.fill(corner, RADIUS_SM, set.theme.surface_2, set.theme.border);
            larger.mark(Align2::CENTER_CENTER, corner.center(), set.icon(icon::LARGER, 15.0, set.theme.foreground));
            sheet.tools(set, place, larger);
        }
        return Some(sheet);
    }
    let unread = film.flatten().and_then(Result::err);
    Some(card(scene, of, (name, kind), (outline, unread), most.x.min(WIDEST)))
}

/// A film in the place of a picture.
fn playing(
    scene: &Scene,
    sheet: &mut Sheet,
    (of, kind, name): (Which, &str, &str),
    (known, outline): (Option<&film::Head>, &Outline),
    most: Vec2,
) {
    let made = known.map(|head| head.size).or_else(|| Some([outline.width?, outline.height?]));
    let mut outline = outline.clone();
    (outline.width, outline.height) = made.map(|[x, y]| (x, y)).unzip();
    let place = Rect::from_min_size(Pos2::ZERO, room(made, most));
    let lasts = known.filter(|head| head.seconds > 0.0).map(|head| scene.set.words.lasted(head.seconds.round() as f32));
    under(scene, sheet, place, (of, kind, name), (&outline, lasts));
    let corners = CornerRadius { sw: 0, se: 0, ..CornerRadius::same(RADIUS_LG) };
    let told = film::Told { of, name: name.into(), bytes: outline.bytes, is_known: known.is_some() };
    sheet.film(scene.set, place, told, corners);
}

/// The place of a film: that of most of them until it is known how large it is, and never too narrow for its tools.
fn room(made: Option<[u32; 2]>, most: Vec2) -> Vec2 {
    let most = most.min(vec2(WIDEST, HIGHEST));
    let made = made.filter(|made| !made.contains(&0)).map(|[x, y]| vec2(x as f32, y as f32));
    let size = made.map_or(vec2(most.x, most.x * 9.0 / 16.0), |made| made * (most / made).min_elem().min(1.0));
    let size = size * (most / size).min_elem().min(1.0);
    size.max(vec2(NARROWEST.min(most.x), 0.0))
}

/// A file that went with a prompt: its name and its size, which open it.
pub fn small(scene: &Scene, of: Which, file: &FilePart, most: f32) -> Sheet {
    let (set, mut sheet) = (scene.set, Sheet::default());
    let theme = set.theme;
    let held = scene.open.files.get(&of);
    let name = file.name.as_ref().unwrap_or(&file.mime_type);
    if file.outline.gone.is_some() {
        return gone(set, name, &file.mime_type, most);
    }
    let (label, about) = match held {
        Some(Held::Failed(_, why)) => {
            (name, set.line(why, Theme::text(Face::Text, TEXT_META, theme.danger), most - 56.0))
        }
        _ => (name, about(set, held, &file.outline, None)),
    };
    let label = set.text(label, Theme::text(Face::Text, TEXT_BODY, theme.foreground), most - 56.0);
    let wide = (label.size().x.max(about.size().x) + 56.0).min(most);
    let place = Rect::from_min_size(Pos2::ZERO, vec2(wide, label.size().y + about.size().y + 23.0));
    sheet.fill(place, RADIUS_MD, Color32::TRANSPARENT, theme.edge);
    sheet.press(place, set.words.fill(OPEN_IT, name), Look::Bare, Order::File(of, Want::Open));
    sheet.hint(name);
    let mark = pos2(22.0, place.center().y);
    if matches!(held, Some(Held::Coming(_))) {
        sheet.spin(mark);
    } else {
        sheet.mark(Align2::CENTER_CENTER, mark, set.icon(sign(&file.mime_type), 20.0, theme.muted));
    }
    let below = 10.0 + label.size().y + 3.0;
    sheet.mark(Align2::LEFT_TOP, pos2(43.0, 10.0), label);
    sheet.mark(Align2::LEFT_TOP, pos2(43.0, below), about);
    sheet
}

/// A file that nobody can have any more.
fn gone(set: &Setter, name: &str, kind: &str, most: f32) -> Sheet {
    let (mut sheet, theme) = (Sheet::default(), set.theme);
    let says = set.words.say(if kind.starts_with("image/") { GONE_PICTURE } else { GONE_FILE });
    let line = |text: &str, color| set.line(text, Theme::text(Face::Text, TEXT_META, color), most - 52.0);
    let (label, about) = (line(name, theme.foreground), line(says, theme.muted));
    let place = Rect::from_min_size(Pos2::ZERO, vec2(label.size().x.max(about.size().x) + 52.0, 60.0));
    sheet.fill(place, RADIUS_LG, theme.card, theme.edge);
    sheet.told(place, format!("{name}. {says}"), false);
    sheet.mark(Align2::CENTER_CENTER, pos2(21.0, 30.0), set.icon(sign(kind), 18.0, theme.muted));
    sheet.mark(Align2::LEFT_CENTER, pos2(40.0, 20.0), label);
    sheet.mark(Align2::LEFT_CENTER, pos2(40.0, 40.0), about);
    sheet
}

/// The icon of a file that is no picture to look at here.
fn sign(kind: &str) -> char {
    match kind.split('/').next() {
        Some("audio") => icon::MUSIC,
        Some("video") => icon::FILM,
        Some("image") => icon::IMAGE,
        _ => icon::FILE_TEXT,
    }
}

/// A file that is no picture: its name opens it, and it can be kept, shown in its folder, or heard.
fn card(
    scene: &Scene,
    of: Which,
    (name, kind): (&str, &str),
    (outline, unread): (&Outline, Option<String>),
    most: f32,
) -> Sheet {
    let (set, mut sheet) = (scene.set, Sheet::default());
    let sound = kind.starts_with("audio/");
    let held = scene.open.files.get(&of);
    let named = if voice::length(name).is_some() { set.words.say(voice::NOTE) } else { name };
    let label = set.line(named, Theme::text(Face::Text, TEXT_META, set.theme.foreground), most - 140.0);
    let about = about(set, held, outline, None);
    let failed = if let Some(Held::Failed(want, why)) = held { Some((*want, why)) } else { None };
    // One of shapes that was given up.
    let unseen = scene.open.shapes.get(&of) == Some(&None) && failed.is_none();
    let unseen = unseen.then(|| meta(set, set.words.say(UNSEEN), set.theme.muted));
    let wide =
        (label.size().x.max(about.size().x) + 140.0).max(unseen.as_ref().map_or(0.0, |said| said.size().x + 24.0));
    let width = if sound || unread.is_some() { most } else { wide.clamp(240.0_f32.min(most), most) };
    let foot = if failed.is_some() || unseen.is_some() { 96.0 } else { 60.0 };
    let top = if sound { 48.0 } else { 0.0 };
    // Why it is not played here, in a sentence. What the system says of it is told under the pointer.
    let unread = unread.filter(|_| failed.is_none()).map(|why| {
        let ink = Theme::text(Face::Text, TEXT_META, set.theme.muted);
        (set.text(set.words.say(film::UNREAD), ink, width - 120.0), why)
    });
    let more = unread.as_ref().map_or(0.0, |(said, _)| said.size().y.max(30.0) + 12.0);
    let place = Rect::from_min_size(Pos2::ZERO, vec2(width, top + foot + more));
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
    let mark = sign(kind);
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
    if let Some((said, why)) = unread {
        let middle = middle + 24.0 + more / 2.0;
        sheet.button(set, width - 10.0, middle, set.words.say(OPEN), Look::Outline, Order::File(of, Want::Open));
        let place = Rect::from_min_size(pos2(14.0, middle - said.size().y / 2.0), said.size());
        sheet.told(place, format!("{} {why}", said.text()), true);
        sheet.mark(Align2::LEFT_TOP, place.min, said);
    }
    if let Some((want, why)) = failed {
        let middle = middle + 44.0;
        let left = sheet.button(set, width - 10.0, middle, set.words.say(RETRY), Look::Bare, Order::File(of, want));
        let said = format!("{}. {why}", set.words.say(NOT_HAD));
        let said = set.line(said, Theme::text(Face::Text, TEXT_META, set.theme.danger), left - 20.0);
        sheet.mark(Align2::LEFT_CENTER, pos2(12.0, middle), said);
    }
    if let Some(said) = unseen {
        let at = pos2(12.0, middle + 44.0);
        sheet.told(Align2::LEFT_CENTER.anchor_size(at, said.size()), said.text(), false);
        sheet.mark(Align2::LEFT_CENTER, at, said);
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
    let at = if let Some(Held::There(_)) = held {
        sheet.tool(set, at, icon::CHECK, say(SAVED), Act::Tells);
        let at = at - vec2(32.0, 0.0);
        sheet.tool(set, at, icon::FOLDER_OPEN, say(SHOW_IN_FOLDER), Act::Does(Order::File(of, Want::Show)));
        at
    } else {
        sheet.tool(set, at, icon::TAKE, say(DOWNLOAD), Act::Does(Order::File(of, Want::Save)));
        at
    };
    if !SENDS {
        return at.x - 14.0;
    }
    let at = at - vec2(32.0, 0.0);
    sheet.tool(set, at, icon::SHARE, say(SEND_TO), Act::Does(Order::File(of, Want::Send)));
    at.x - 14.0
}

/// How large a file is, or where it stands on its way here.
fn about(set: &Setter, held: Option<&Held>, outline: &Outline, lasts: Option<String>) -> Arc<Galley> {
    let weight = outline.bytes.map(|bytes| set.words.weight(bytes));
    let said = match held {
        Some(Held::There(_)) => set.words.say(SAVED).into(),
        Some(Held::Coming(came)) => {
            let came = set.words.weight(*came);
            weight.map_or(came.clone(), |whole| format!("{came} / {whole}"))
        }
        _ => {
            let size = outline.width.zip(outline.height).map(|(x, y)| format!("{x} \u{d7} {y}"));
            weight.into_iter().chain(size).chain(lasts).collect::<Vec<_>>().join(" \u{b7} ")
        }
    };
    meta(set, said, set.theme.muted)
}

/// What a picture or a film that the agent made is called, how large it is, and how long.
fn under(
    scene: &Scene,
    sheet: &mut Sheet,
    place: Rect,
    (of, kind, name): (Which, &str, &str),
    (outline, lasts): (&Outline, Option<String>),
) {
    let (set, held) = (scene.set, scene.open.files.get(&of));
    // A small one leaves room for its name.
    let place = place.with_max_x(place.right().max(240.0));
    sheet.fill(place.with_max_y(place.bottom() + 63.0), RADIUS_LG, set.theme.card, Color32::TRANSPARENT);
    let middle = place.bottom() + 32.0;
    sheet.mark(Align2::CENTER_CENTER, pos2(21.0, middle), set.icon(sign(kind), 16.0, set.theme.muted));
    let left = tools(set, sheet, of, held, pos2(place.right() - 24.0, middle));
    let name = set.line(name, Theme::text(Face::Text, TEXT_META, set.theme.foreground), left - 44.0);
    sheet.mark(Align2::LEFT_CENTER, pos2(40.0, middle - 11.0), name);
    let about = match held {
        Some(Held::Failed(_, why)) => set.line(why, Theme::text(Face::Text, TEXT_META, set.theme.danger), left - 44.0),
        _ => about(set, held, outline, lasts),
    };
    sheet.mark(Align2::LEFT_CENTER, pos2(40.0, middle + 11.0), about);
}
