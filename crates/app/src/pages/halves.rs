//! Two numbers side by side: the name of each over its field, what it comes to here beside it, and a word under it.

use super::{
    policy, resources,
    table::{Control, Line, number, value},
};
use crate::{
    app::Order,
    form::{CONTROL, Field, Form},
    theme::{Face, TEXT_META, Theme},
};
use egui::{Rect, StrokeKind, pos2, vec2};

/// The air between the two, around them, and between a field and what is over and under it.
const GAP: f32 = 20.0;
const AIR: f32 = 10.0;
const APART: f32 = 6.0;
const NAME: f32 = 20.0;
/// The narrowest page that has both on one row.
const LEAST: f32 = 620.0;

pub fn show(form: &mut Form, pair: &[&Line], goal: &mut Option<&'static str>) {
    let across = if form.wide() < LEAST { 1 } else { 2 };
    for (nth, row) in pair.chunks(across).enumerate() {
        let (set, theme) = (form.view.set, form.view.set.theme);
        let wide = (form.wide() - GAP * (across - 1) as f32) / across as f32;
        let notes: Vec<_> = row
            .iter()
            .map(|line| {
                let said = line.elsewhere(&form.view).or_else(|| resources::note(&form.view, line.key))?;
                Some(set.text(said, Theme::text(Face::Text, TEXT_META, theme.muted), wide))
            })
            .collect();
        let under = notes.iter().flatten().map(|note| note.size().y + APART).fold(0.0, f32::max);
        let tall = 2.0 * AIR + NAME + APART + CONTROL + under;
        let place = if nth == 0 { form.room(tall) } else { form.more(tall) };
        for (nth, (line, note)) in row.iter().zip(notes).enumerate() {
            let left = place.left() + (wide + GAP) * nth as f32;
            let cell = Rect::from_min_size(pos2(left, place.top() + AIR), vec2(wide, tall));
            if goal.take_if(|goal| *goal == line.key).is_some() {
                form.ui.scroll_to_rect(cell, Some(egui::Align::Center));
            }
            form.part(line.name.0, line.is_of_use(&form.view), |form| {
                form.lock(policy::holds(&form.view, line.key));
                half(form, line, cell);
            });
            // Out of its number, so that why it does nothing here stays easy to read.
            if let Some(note) = note {
                form.read(pos2(left, cell.top() + NAME + APART + CONTROL + APART), note, theme.muted);
            }
        }
    }
}

fn half(form: &mut Form, line: &Line, cell: Rect) {
    let (set, words, theme) = (form.view.set, form.view.set.words, form.view.set.theme);
    let Control::Number(_, most, unit) = line.control else { return };
    let name = words.say(line.name);
    form.over(cell.with_max_y(cell.top() + NAME), &format!("{name}, {}", words.say(unit)), name);
    // What nothing chose is said in the place of the number.
    let (now, usual) = (value(&form.view, line.key), resources::usual(&form.view, line.key));
    let now = if now.is_null() || usual.is_some() { String::new() } else { now.to_string() };
    let wide = if most > 100 { 140.0 } else { 100.0 };
    let place = Rect::from_min_size(pos2(cell.left(), cell.top() + NAME + APART), vec2(wide, CONTROL));
    let look = Field { hint: usual.as_deref().unwrap_or_default(), ..Field::default() };
    if let Some(written) = form.write(place, name, &now, look) {
        // An empty one leaves it to the core.
        let to = if written.trim().is_empty() && most > 100 { 0.into() } else { number(&written) };
        form.orders.push(Order::Set(line.key, to));
    }
    if let Some(size) = resources::comes_to(&form.view, line.key) {
        let size = set.line(size, Theme::text(Face::Text, TEXT_META, theme.muted), cell.width());
        let pill =
            Rect::from_min_size(pos2(place.right() + 8.0, place.center().y - 12.5), vec2(size.size().x + 18.0, 25.0));
        form.ui.painter().rect_stroke(pill, 12.5, Theme::hairline(theme.border), StrokeKind::Inside);
        form.read(pill.center() - size.size() / 2.0, size, theme.muted);
    }
}
