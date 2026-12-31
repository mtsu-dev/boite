//! The pieces that the two sides of the dialog are made of.

use super::plan;
use crate::{
    app::Order,
    form::{self, Form},
    order::State,
    portraits::{Portrait, Stand},
    sheet::Setter,
    theme::{Face, TEXT_META, Theme, icon},
};
use api::merges::Candidate;
use egui::{
    Rect, Sense, StrokeKind, Ui, WidgetInfo,
    accesskit::Role,
    pos2,
    text::{LayoutJob, TextWrapping},
    vec2,
};

/// The box of what is chosen or not.
pub fn check(ui: &Ui, set: &Setter, middle: egui::Pos2, on: bool, may: bool) {
    let theme = set.theme;
    let place = Rect::from_center_size(middle, vec2(16.0, 16.0));
    let ground = if on { theme.accent } else { theme.surface_2 };
    let edge = if on { theme.accent } else { theme.edge };
    let painter = ui.painter();
    painter.rect(place, 4, if may { ground } else { theme.surface_3 }, Theme::hairline(edge), StrokeKind::Inside);
    if on {
        let mark = set.icon(icon::CHECK, 12.0, theme.accent_ink);
        painter.galley(place.center() - mark.size() / 2.0, mark, theme.accent_ink);
    }
}

pub fn wears(form: &mut Form, set: &Setter, one: &Candidate, lit: bool, (middle, round): (egui::Pos2, f32)) {
    let stand = Stand { state: State::Rests, asleep: false, lit, round };
    let asks = Portrait::of(one.agent_id, &one.name, &one.avatar).show(form.ui, set, middle, stand);
    form.orders.extend(asks.map(Order::Portrait));
}

/// A name, and what there is to know under it.
pub fn two(form: &mut Form, place: Rect, (name, about, ink): (&str, &str, egui::Color32)) {
    let set = form.view.set;
    let name = set.line(name, Theme::text(Face::Medium, form::TEXT_HEAD, set.theme.foreground), place.width());
    let about = set.line(about, Theme::text(Face::Text, TEXT_META, ink), place.width());
    let top = place.center().y - (name.size().y + about.size().y + 1.0) / 2.0;
    let below = top + name.size().y + 1.0;
    form.read(pos2(place.left(), top), name, set.theme.foreground);
    form.read(pos2(place.left(), below), about, ink);
}

/// One line of the plan: its name at the left, and the rest beside it.
pub fn says(form: &mut Form, line: &plan::Line) {
    const NAMES: f32 = 124.0;
    let (set, theme) = (form.view.set, form.view.set.theme);
    // On a phone it goes under its name.
    let is_under = form.wide() < 300.0;
    let wide = if is_under { form.wide() } else { form.wide() - NAMES - 12.0 };
    let small = |text: &str, ink, wide| set.text(text, Theme::text(Face::Text, TEXT_META, ink), wide);
    let name = small(set.words.say(line.name), theme.muted, if is_under { wide } else { NAMES });
    let mut all = vec![(small(&line.says, theme.foreground, wide), theme.foreground)];
    all.extend(line.hints.iter().map(|hint| (small(hint, theme.subtle, wide), theme.subtle)));
    let tall: f32 = all.iter().map(|(said, _)| said.size().y + 2.0).sum();
    let from = if is_under { vec2(0.0, name.size().y + 2.0) } else { vec2(NAMES + 12.0, 0.0) };
    let rect = form.room((from.y + tall).max(name.size().y) + 16.0);
    let mut at = rect.min + from + vec2(0.0, 8.0);
    form.read(rect.min + vec2(0.0, 8.0), name, theme.muted);
    for (said, ink) in all {
        let below = said.size().y + 2.0;
        form.read(at, said, ink);
        at.y += below;
    }
}

/// A few words in the middle of a place. The face of the text has no arrow: ours is drawn where one is written.
pub fn tells(ui: &Ui, set: &Setter, place: Rect, text: &str) {
    let ink = set.theme.muted;
    let mut job = LayoutJob::default();
    for (nth, part) in text.split('→').enumerate() {
        if nth > 0 {
            job.append(&icon::ARROW_RIGHT.to_string(), 0.0, Theme::text(Face::Icon, TEXT_META, ink));
        }
        job.append(part, 0.0, Theme::text(Face::Text, TEXT_META, ink));
    }
    job.wrap = TextWrapping { max_width: place.width(), max_rows: 2, ..TextWrapping::default() };
    let said = set.job(job);
    let at = pos2(place.left(), place.center().y - said.size().y / 2.0);
    let read = ui.interact(Rect::from_min_size(at, said.size()), ui.scope_id().with("tally"), Sense::hover());
    read.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    ui.painter().galley(at, said, ink);
}
