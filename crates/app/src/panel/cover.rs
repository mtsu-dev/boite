//! What stands in the place of pictures until a person asks to see them, and what is said over their foot.

use super::browser::ground;
use crate::{
    app::{Order, View},
    ask::Ask,
    form::button_wide,
    outside,
    sheet::{Look, Setter, Sheet, icon_button},
    texts::{CLOSE, SHOW, SHOW_IN_FOLDER, Text},
    theme::{Face, TEXT_BODY, TEXT_META, Theme, icon},
};
use egui::{Align2, Context, Id, Rect, Ui, pos2, vec2};
use std::path::PathBuf;

pub const COVERED: Text = Text(
    "Nothing streams to this device until you show it.",
    "Rien n'est diffusé vers cet appareil avant que vous l'affichiez.",
);
pub const COVERS: Text = Text("Stop watching and cover the view again", "Arrêter de regarder et recouvrir la vue");

/// Whether it is lifted, which holds as long as the window does. `known` is what its surface knows of it, if it does.
pub fn lifted(ctx: &Context, id: Id, known: Option<bool>) -> bool {
    if let Some(on) = known {
        ctx.data_mut(|data| data.insert_temp(id, on));
    }
    ctx.data(|data| data.get_temp(id)).unwrap_or_default()
}

/// What it says, a line each: what is under it, its name and what comes of lifting it.
pub fn cover(
    ui: &Ui,
    set: &Setter,
    (id, room): (&str, Rect),
    (mark, said): (char, [&str; 3]),
    order: Order,
    orders: &mut Vec<Order>,
) {
    let (theme, middle, wide) = (set.theme, room.width() / 2.0, room.width() - 40.0);
    let mut sheet = Sheet::default();
    sheet.mark(Align2::CENTER_CENTER, pos2(middle, 0.0), set.icon(mark, 22.0, theme.muted));
    for (nth, text) in said.into_iter().enumerate() {
        let (face, ink) = if nth == 0 { (Face::Title, theme.foreground) } else { (Face::Text, theme.muted) };
        let line = set.line(text, Theme::text(face, TEXT_BODY, ink), wide);
        sheet.text(pos2(middle, 32.0 + nth as f32 * 23.0) - line.size() / 2.0, line);
    }
    let name = set.words.say(SHOW);
    sheet.button(set, middle + button_wide(set, name) / 2.0, 116.0, name, Look::Primary, order);
    sheet.draw(ui, Id::unique(id), pos2(room.left(), room.center().y - 70.0), orders);
}

/// What stays over the foot of a picture until a person closes it, such as where a file is. Says whether they did, and
/// what is left of the room.
pub fn note(
    ui: &Ui,
    view: &View,
    room: Rect,
    said: &str,
    path: Option<PathBuf>,
    orders: &mut Vec<Order>,
) -> (bool, Rect) {
    let (set, words, ink) = (view.set, view.set.words, view.set.theme.foreground);
    let wide = (room.width() - 24.0).min(460.0);
    let text = set.text(said, Theme::text(Face::Text, TEXT_META, ink), wide - 96.0);
    let size = vec2(wide, text.size().y + 20.0);
    let place = Rect::from_min_size(pos2(room.center().x - wide / 2.0, room.bottom() - size.y - 12.0), size);
    ground(ui, set, place, "note", said);
    ui.painter().galley(place.min + vec2(14.0, 10.0), text, ink);
    let end = place.right_center();
    if let Some(path) = path
        && icon_button(ui, set, end - vec2(54.0, 0.0), icon::FOLDER_OPEN, 15.0, words.say(SHOW_IN_FOLDER), true)
    {
        orders.push(Order::Ask(Ask::by("show", move |link| outside::show(link, words, path.clone()))));
    }
    let closed = icon_button(ui, set, end - vec2(22.0, 0.0), icon::CLOSE, 14.0, words.say(CLOSE), true);
    (closed, room.with_max_y(place.top()))
}
