//! A file of a conversation: a picture as it is, anything else as its name.

use crate::{
    app::Order,
    pictures::Picture,
    said::Scene,
    sheet::{Look, Setter, Sheet, meta},
    theme::{Face, RADIUS_LG, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::{
    MessageId,
    attachments::IMAGES,
    messages::{Outline, Part},
};
use egui::{Align2, Color32, CornerRadius, Pos2, Rect, Vec2, pos2, vec2};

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
    if IMAGES.contains(&&**kind) && !matches!(part, Part::File(_)) {
        let size = outline.width.zip(outline.height).map_or(vec2(480.0, 360.0), |(x, y)| vec2(x as f32, y as f32));
        let place = Rect::from_min_size(Pos2::ZERO, size * (most / size).min_elem().min(1.0));
        let picture = Picture { message, part: index, document: None, side: 0 };
        let picture = picture.at(place.size().max_elem(), set.ctx.pixels_per_point());
        let mut corners = CornerRadius::same(RADIUS_LG);
        if let Part::Artifact(_) = part {
            under(set, &mut sheet, place, name, outline);
            (corners.sw, corners.se) = (0, 0);
        }
        sheet.picture(place, picture, corners, false);
        sheet.press(place, name, Look::Drawn, Order::Look(picture, name.clone()));
        return Some(sheet);
    }
    let said = set.line(name, Theme::text(Face::Text, TEXT_BODY, set.theme.foreground), most.x - 60.0);
    let weight =
        meta(set, outline.bytes.map(|bytes| set.words.weight(bytes)).unwrap_or_default(), set.theme.suggestion);
    let place = Rect::from_min_size(Pos2::ZERO, vec2(said.size().x + weight.size().x + 58.0, 38.0));
    sheet.fill(place, RADIUS_LG, set.theme.card, set.theme.edge);
    sheet.mark(Align2::CENTER_CENTER, pos2(21.0, 19.0), set.icon(icon::FILE, 16.0, set.theme.suggestion));
    sheet.mark(Align2::RIGHT_CENTER, pos2(place.right() - 13.0, 19.0), weight);
    sheet.text(pos2(36.0, 19.0 - said.size().y / 2.0), said);
    Some(sheet)
}

/// What a picture that the agent made is called, and how large it is.
fn under(set: &Setter, sheet: &mut Sheet, place: Rect, name: &str, outline: &Outline) {
    let card = place.with_max_y(place.bottom() + 63.0);
    sheet.fill(card, RADIUS_LG, set.theme.card, Color32::TRANSPARENT);
    let middle = place.bottom() + 32.0;
    sheet.mark(Align2::CENTER_CENTER, pos2(21.0, middle), set.icon(icon::IMAGE, 16.0, set.theme.muted));
    let name = set.line(name, Theme::text(Face::Text, TEXT_META, set.theme.foreground), place.width() - 60.0);
    let weight = outline.bytes.map(|bytes| set.words.weight(bytes));
    let size = outline.width.zip(outline.height).map(|(x, y)| format!("{x} \u{d7} {y}"));
    let said = weight.into_iter().chain(size).collect::<Vec<_>>().join(" \u{b7} ");
    sheet.mark(Align2::LEFT_CENTER, pos2(40.0, middle - 11.0), name);
    sheet.mark(Align2::LEFT_CENTER, pos2(40.0, middle + 11.0), meta(set, said, set.theme.muted));
}
