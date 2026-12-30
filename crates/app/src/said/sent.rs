//! What went with a prompt, in its bubble: its files, a line of its pictures, and the places in its words that name one.

use super::{Message, Scene};
use crate::{
    app::Order,
    numbered,
    pictures::{Picture, picture_name},
    runs::Fold,
    sheet::{Look, Sheet},
    shown,
    texts::{ATTACH_MORE, GONE_PICTURE},
    theme::{Face, RADIUS_MD, RADIUS_SM, Theme, icon},
};
use api::messages::{Image, Part};
use egui::{Align2, Color32, Galley, Rect, Vec2, vec2};

/// How high a picture is, and how wide it is by that: a page keeps its shape, a banner loses its ends.
const TALL: f32 = 88.0;
const NARROWEST: f32 = 0.6;
const WIDEST: f32 = 1.8;
const GAP: f32 = 6.0;
/// The widest a file is, and the widest a sound is that plays there.
const FILE: f32 = 280.0;
const SOUND: f32 = 360.0;

/// Its pictures, each by its place among the parts.
pub(super) fn pictures(message: &Message) -> impl Iterator<Item = (usize, &Image)> {
    message.parts.iter().enumerate().filter_map(|(index, part)| match part {
        Part::Image(image) => Some((index, image)),
        _ => None,
    })
}

/// The size it was made in, once that is known.
fn made(image: &Image) -> Option<Vec2> {
    let (width, height) = image.outline.width.zip(image.outline.height)?;
    (width > 0 && height > 0).then(|| vec2(width as f32, height as f32))
}

/// How wide the tile of a picture is, with its edge.
fn wide(made: Option<Vec2>) -> f32 {
    made.map_or(TALL, |made| ((made.x / made.y).clamp(NARROWEST, WIDEST) * TALL).round()) + 2.0
}

/// How many tiles of these widths are on the first line.
fn fits(tiles: &[f32], room: f32) -> usize {
    let ends = tiles.iter().scan(-GAP, |end, wide| {
        *end += GAP + wide;
        Some(*end)
    });
    ends.take_while(|end| *end <= room).count().max(1)
}

/// What opens one, and what it is called.
fn looks(message: &Message, index: usize, image: &Image) -> (Order, String) {
    let name = image.alt.clone().unwrap_or_else(|| picture_name(None, &image.mime_type));
    let picture = Picture { message: message.head.id, part: index, document: None, side: 0 };
    (Order::Look(picture, name.clone()), name)
}

/// The pictures on a line. Those that it has no room for are behind the last one, until they are asked for.
pub(super) fn row(scene: &Scene, message: &Message, room: f32) -> Sheet {
    let mut sheet = Sheet::default();
    let all: Vec<_> = pictures(message).collect();
    let tiles: Vec<_> = all.iter().map(|(_, image)| wide(made(image)).min(room)).collect();
    if all.is_empty() {
        return sheet;
    }
    let fold = Fold::Pictures(message.head.id);
    let (first, unfolded) = (fits(&tiles, room), scene.folds.contains(&fold));
    let shown = if unfolded { all.len() } else { first };
    let hidden = if shown < all.len() { all.len() - shown + 1 } else { 0 };
    let mut at = Vec2::ZERO;
    for (nth, ((index, image), wide)) in all.iter().zip(&tiles).take(shown).enumerate() {
        if at.x > 0.0 && at.x + wide > room {
            at = vec2(0.0, at.y + TALL + 2.0 + GAP);
        }
        let place = Rect::from_min_size(at.to_pos2(), vec2(*wide, TALL + 2.0));
        let covered = hidden > 0 && nth + 1 == shown;
        tile(scene, (message, *index, image), place, covered, &mut sheet);
        if covered {
            more(scene, place, hidden, Order::Fold(fold), &mut sheet);
        }
        at.x += wide + GAP;
    }
    if hidden > 0 {
        // As wide as all of them would be.
        sheet.size.x = room;
    }
    sheet
}

fn tile(
    scene: &Scene,
    (message, index, image): (&Message, usize, &Image),
    place: Rect,
    covered: bool,
    sheet: &mut Sheet,
) {
    let (set, theme) = (scene.set, scene.set.theme);
    let (order, name) = looks(message, index, image);
    let inner = place.shrink(1.0);
    // It is cut to its tile, so that more of it is drawn than shows.
    let most = made(image).map_or(inner.size(), |made| made * (inner.size() / made).max_elem());
    let picture = Picture { message: message.head.id, part: index, document: None, side: 0 };
    sheet.fill(place, RADIUS_MD, theme.card, theme.border);
    if image.outline.gone.is_some() {
        sheet.mark(Align2::CENTER_CENTER, place.center(), set.icon(icon::IMAGE, 20.0, theme.muted));
        sheet.told(place, format!("{name}. {}", set.words.say(GONE_PICTURE)), true);
        return;
    }
    sheet.picture(inner, picture.at(most.max_elem(), set.ctx.pixels_per_point()), RADIUS_MD - 1, true);
    if covered {
        return;
    }
    sheet.press(place, &*name, Look::Drawn, order);
    sheet.hint(&name);
    let mut lit = Sheet::default();
    lit.fill(place, RADIUS_MD, Color32::TRANSPARENT, theme.edge);
    sheet.aside(place, lit);
}

/// How many more there are, over the last one, which still shows through.
fn more(scene: &Scene, place: Rect, count: usize, order: Order, sheet: &mut Sheet) {
    let (set, theme) = (scene.set, scene.set.theme);
    let name = set.words.fill(ATTACH_MORE, count);
    sheet.fill(place, RADIUS_MD, theme.background.gamma_multiply(0.72), theme.border);
    sheet.press(place, &*name, Look::Bare, order);
    sheet.hint(&name);
    let said = set.line(format!("+{count}"), Theme::text(Face::Title, 20.0, theme.foreground), f32::INFINITY);
    sheet.mark(Align2::CENTER_CENTER, place.center(), said);
}

/// The files, one under another.
pub(super) fn files(scene: &Scene, message: &Message, room: f32) -> Sheet {
    let mut sheet = Sheet::default();
    for (index, part) in message.parts.iter().enumerate() {
        let of = (message.head.id, index);
        let file = match part {
            Part::File(file) if file.mime_type.starts_with("audio/") => {
                shown::file(scene, message.head.id, index, part, vec2(room.min(SOUND), TALL))
            }
            Part::File(file) => Some(shown::small(scene, of, file, room.min(FILE))),
            Part::Artifact(_) => shown::file(scene, message.head.id, index, part, vec2(room.min(300.0), 220.0)),
            _ => None,
        };
        if let Some(file) = file {
            let top = if sheet.size.y > 0.0 { sheet.size.y + 8.0 } else { 0.0 };
            sheet.place(&file, vec2(0.0, top));
        }
    }
    sheet
}

/// Each `[Image 1]` of the words opens its picture.
pub(super) fn links(scene: &Scene, message: &Message, galley: &Galley, sheet: &mut Sheet) {
    let all: Vec<_> = pictures(message).collect();
    for (number, place) in numbered::places(galley, all.len()) {
        let (index, image) = all[number - 1];
        if image.outline.gone.is_some() {
            continue;
        }
        let (order, _) = looks(message, index, image);
        let place = place.expand2(vec2(2.0, -2.0));
        let mut lit = Sheet::default();
        lit.fill(place, RADIUS_SM, scene.set.theme.accent_soft, scene.set.theme.accent);
        sheet.aside(place, lit);
        sheet.press(place, numbered::name(number), Look::Link, order);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_of_pictures_has_the_shapes_it_can_hold() {
        assert_eq!([None, Some(vec2(1600.0, 800.0)), Some(vec2(100.0, 900.0))].map(wide), [90.0, 160.0, 55.0]);
        assert_eq!(wide(Some(vec2(880.0, 800.0))), 99.0);
        let tiles = [90.0; 5];
        assert_eq!([90.0, 185.0, 186.0, 474.0, 40.0].map(|room| fits(&tiles, room)), [1, 1, 2, 5, 1]);
    }
}
