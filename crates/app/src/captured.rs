//! A window that an agent looked at, in a conversation.

use crate::{
    app::Order,
    pictures::Picture,
    sheet::{Look, Setter, Sheet, meta},
    texts::Text,
    theme::{Face, RADIUS_LG, RADIUS_SM, TEXT_BODY, Theme, icon},
};
use api::{
    MessageId,
    windows::{CaptureKind, Taken},
};
use egui::{Align2, Color32, Pos2, Rect, pos2, vec2};

/// A small picture of the window, which opens large, and which program it was.
pub fn card(set: &Setter, taken: &Taken, (message, part): (MessageId, usize), width: f32) -> Sheet {
    let theme = set.theme;
    let mut sheet = Sheet::default();
    sheet.fill(Rect::from_min_size(Pos2::ZERO, vec2(width, 88.0)), RADIUS_LG, theme.card, Color32::TRANSPARENT);
    let place = Rect::from_min_size(pos2(12.0, 8.0), vec2(112.0, 72.0));
    sheet.fill(place, RADIUS_SM, theme.surface_2, theme.edge);
    if taken.thumbnail.is_some() {
        let picture = Picture { message, part, document: None, side: 0 };
        let picture = picture.at(place.width(), set.ctx.pixels_per_point());
        sheet.picture(place, picture, RADIUS_SM, true);
        let name = set.words.fill(Text("Open the capture of {}", "Ouvrir la capture de {}"), &taken.process);
        sheet.press(place, name, Look::Drawn, Order::Look(picture, taken.process.clone()));
    } else {
        sheet.mark(Align2::CENTER_CENTER, place.center(), set.icon(icon::MONITOR, 20.0, theme.subtle));
    }
    let kind = match taken.kind {
        CaptureKind::Screenshot => Text("Screenshot", "Capture d'écran"),
        CaptureKind::Clip => Text("Clip of {} frames", "Séquence de {} images"),
        CaptureKind::Stream => Text("Live view", "Vue en direct"),
    };
    let kind = set.words.fill(kind, taken.frames.unwrap_or_default());
    let room = width - 148.0;
    let name = set.line(&taken.process, Theme::text(Face::Title, TEXT_BODY, theme.foreground), room - 140.0);
    let (left, end) = (136.0, 136.0 + name.size().x + 8.0);
    sheet.mark(Align2::LEFT_CENTER, pos2(left, 24.0), name);
    sheet.mark(Align2::LEFT_CENTER, pos2(end, 24.0), meta(set, kind, theme.muted));
    let about = format!("{}  {} \u{d7} {}", set.words.moment(taken.at), taken.size.width, taken.size.height);
    sheet.mark(Align2::LEFT_CENTER, pos2(left, 45.0), meta(set, about, theme.subtle));
    if let Some(path) = &taken.path {
        let path = set.line(path, Theme::text(Face::Mono, 12.0, theme.muted), room);
        sheet.mark(Align2::LEFT_CENTER, pos2(left, 65.0), path);
    }
    sheet
}
