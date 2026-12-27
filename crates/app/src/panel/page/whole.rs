//! What a surface says in its middle when it has nothing to list.

use crate::{
    sheet::{Look, Setter, press},
    theme::{Face, TEXT_META, Theme},
};
use egui::{
    Align, Id, Rect, Role, Sense, Ui, WidgetInfo, pos2,
    text::{LayoutJob, TextWrapping},
    vec2,
};

/// From the top of the sign to that of the words.
const UNDER: f32 = 43.0;

/// A sign over a few words, and a button under them when something can be done. Says whether it was pressed.
pub fn nothing(ui: &Ui, set: &Setter, room: Rect, (mark, said): (char, &str), does: Option<&str>) -> bool {
    let theme = set.theme;
    let mut job = LayoutJob::single_section(said.into(), Theme::text(Face::Text, TEXT_META, theme.muted));
    job.wrap = TextWrapping::wrap_at_width((room.width() - 64.0).min(360.0));
    job.halign = Align::Center;
    let words = set.job(job);
    let foot = if does.is_some() { 42.0 } else { 0.0 };
    let (size, middle) = (words.size(), room.center().x);
    let mut top = (room.center().y - (UNDER + size.y + foot) / 2.0).max(room.top() + 12.0);
    let mark = set.icon(mark, 24.0, theme.muted);
    ui.painter().galley(pos2(middle - mark.size().x / 2.0, top), mark, theme.muted);
    top += UNDER;
    let read = ui.interact(
        Rect::from_min_size(pos2(middle - size.x / 2.0, top), size),
        ui.scope_id().with("nothing"),
        Sense::hover(),
    );
    read.widget_info(|| WidgetInfo::labeled(Role::Label, true, said));
    ui.painter().galley(pos2(middle, top), words, theme.muted);
    let Some(does) = does else { return false };
    let name = set.line(does, Theme::text(Face::Text, TEXT_META, theme.foreground), f32::INFINITY);
    let ground = Rect::from_center_size(pos2(middle, top + size.y + 27.0), vec2(name.size().x + 24.0, 30.0));
    let pressed = press(ui, Id::unique(("nothing does", does)), ground, does, Look::Outline, theme);
    ui.painter().galley(ground.center() - name.size() / 2.0, name, theme.foreground);
    pressed.clicked()
}
