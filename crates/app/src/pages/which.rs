//! Which machine a page of the settings changes, beside its title: a person picks another one there, and stays on the
//! page.

use super::{OURS, Page};
use crate::{
    app::{HOME, Order, Reached, Seat, View},
    form::Form,
    menu, phone,
    sheet::{Look, press},
    store::Store,
    texts::Text,
    theme::{Face, Theme, icon},
    tip,
};
use egui::{Id, Rect, Response, Ui, pos2, vec2};

const HERE: Text = Text("Saved on this device", "Réglages enregistrés sur cet appareil");
const THERE: Text = Text("Agent settings apply on {}", "Réglages des agents sur {}");
const KEYS_THERE: Text = Text("Shortcuts saved on {}", "Raccourcis enregistrés sur {}");

const CARD_HERE: Text = Text("For this device only", "Pour cet appareil uniquement");
const CARD_THERE: Text = Text("For agents on {}", "Pour les agents sur {}");

/// The machines a person can go to from here, this one included.
fn others<'a>(view: &View<'a>) -> Vec<(Seat, &'a Store)> {
    let all = view.machines;
    let mut others = all.all();
    others.retain(|(seat, store)| *seat == all.front || all.reached(*seat) == Reached::Ready && !store.guest);
    others
}

/// Where what a page sets applies, and whether a person can pick another place.
fn scope(view: &View, page: Page) -> (String, bool) {
    let (words, all, others) = (view.set.words, view.machines, others(view));
    let there = |text| words.fill(text, all.name(all.front));
    let scope = match page {
        Page::Appearance | Page::Notices => words.say(HERE).into(),
        // Most of what they set is of this window. With several machines, the rest needs to say which.
        Page::General | Page::Conversations | Page::Browser if others.len() < 2 => words.say(HERE).into(),
        // Each card of the experiments says it for itself.
        Page::Home | Page::Usage | Page::Tasks | Page::Machines | Page::Experiments => String::new(),
        Page::Limits => there(crate::limits::OF_THESE),
        Page::Keyboard => there(KEYS_THERE),
        _ => there(THERE),
    };
    let is_ours =
        matches!(page, Page::Home | Page::Appearance | Page::Notices | Page::Usage | Page::Tasks | Page::Machines);
    let picks = others.len() > 1 && !is_ours && !scope.is_empty();
    (scope, picks)
}

/// The title of a page, with where what it sets applies. On a phone it is in the head over the page.
pub fn title(form: &mut Form, page: Page) {
    let view = form.view;
    if phone::is_on(form.ui.ctx()) {
        return form.begins();
    }
    page.about().into_iter().for_each(|about| form.about(view.set.words.say(about)));
    let (scope, picks) = scope(&view, page);
    if let Some(chip) = form.title(view.set.words.say(page.name()), (icon::MONITOR, &scope), picks) {
        goes(&view, form.orders, page, &chip);
    }
}

/// The same in the head of a phone, from `left` to `right`: the place under the name.
pub fn head(ui: &Ui, view: &View, page: Page, (left, right, middle): (f32, f32, f32), orders: &mut Vec<Order>) {
    let (set, theme) = (view.set, view.set.theme);
    let (scope, picks) = scope(view, page);
    let up = if scope.is_empty() { 0.0 } else { 9.0 };
    let name = set.line(set.words.say(page.name()), Theme::text(Face::Title, 16.0, theme.foreground), right - left);
    let end = pos2(left + name.size().x, middle - up);
    let at = pos2(left, end.y - name.size().y / 2.0);
    phone::says(ui, "settings page", Rect::from_min_size(at, name.size()), name.text());
    ui.painter().galley(at, name, theme.foreground);
    if let Some(about) = page.about() {
        tip::show(ui, set, end, set.words.say(page.name()), &[("", set.words.say(about))]);
    }
    if scope.is_empty() {
        return;
    }
    let said = set.line(scope, Theme::text(Face::Text, 13.0, theme.muted), right - left - 40.0);
    let sign = set.icon(icon::MONITOR, 14.0, theme.muted);
    let line = middle + 11.0;
    let after = left + 20.0 + said.size().x;
    if picks {
        let place = Rect::from_min_max(pos2(left - 6.0, line - 12.0), pos2(after + 24.0, line + 12.0));
        let chip = press(ui, Id::unique("scope"), place, said.text(), Look::Bare, theme);
        let mark = set.icon(icon::CHEVRON_DOWN, 13.0, theme.muted);
        ui.painter().galley(pos2(after + 6.0, line - mark.size().y / 2.0), mark, theme.muted);
        goes(view, orders, page, &chip);
    }
    ui.painter().galley(pos2(left, line - sign.size().y / 2.0), sign, theme.muted);
    ui.painter().galley(pos2(left, line - said.size().y / 2.0) + vec2(20.0, 0.0), said, theme.muted);
}

/// The same at the end of the first line of a card, on a page whose cards do not all apply in one place.
pub fn applies(form: &mut Form, page: Page, is_here: bool) {
    let (view, words, all) = (form.view, form.view.set.words, form.view.machines);
    let rect = form.top(30.0);
    let (mut right, middle) = (rect.right(), rect.center().y + 2.0);
    let ink = form.view.set.theme.muted;
    let there = words.fill(CARD_THERE, all.name(all.front));
    if is_here {
        form.end_words(&mut right, middle, (Some(icon::MONITOR), words.say(CARD_HERE)), ink);
    } else if others(&view).len() < 2 {
        form.end_words(&mut right, middle, (Some(icon::MONITOR), &there), ink);
    } else {
        let chip = form.end(&mut right, middle, (Some(icon::MONITOR), &there), Look::Outline);
        goes(&view, form.orders, page, &chip);
    }
}

fn goes(view: &View, orders: &mut Vec<Order>, page: Page, chip: &Response) {
    let (set, words, all) = (view.set, view.set.words, view.machines);
    menu::under(chip, |ui| {
        for (seat, _) in others(view) {
            let name = all.name(seat);
            let name = if seat == HOME { format!("{name} ({})", words.say(OURS)) } else { name.into() };
            // Two that have the same name are two lines.
            if ui.push_id(seat, |ui| menu::choice(ui, set, seat == all.front, &name, None)).inner && seat != all.front {
                orders.push(Order::Setting(page, None).on(seat));
            }
        }
    });
}
