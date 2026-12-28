//! Which machine a page of the settings changes, beside its title: a person picks another one there, and stays on the
//! page.

use super::{OURS, Page};
use crate::{
    app::{HOME, Order, Reached, Seat},
    form::Form,
    menu,
    sheet::Look,
    store::Store,
    texts::Text,
    theme::icon,
};
use egui::Response;

const HERE: Text = Text("Saved on this device", "Réglages enregistrés sur cet appareil");
const THERE: Text = Text("Agent settings apply on {}", "Réglages des agents sur {}");
const LIMITS_THERE: Text = Text("Account limits for {}", "Limites des comptes de {}");
const KEYS_THERE: Text = Text("Shortcuts saved on {}", "Raccourcis enregistrés sur {}");

const CARD_HERE: Text = Text("For this device only", "Pour cet appareil uniquement");
const CARD_THERE: Text = Text("For agents on {}", "Pour les agents sur {}");

/// The machines a person can go to from here, this one included.
fn others<'a>(form: &Form<'a>) -> Vec<(Seat, &'a Store)> {
    let all = form.view.machines;
    let mut others = all.all();
    others.retain(|(seat, store)| *seat == all.front || all.reached(*seat) == Reached::Ready && !store.guest);
    others
}

/// The title of a page, with where what it sets applies.
pub fn title(form: &mut Form, page: Page) {
    let (words, all, others) = (form.view.set.words, form.view.machines, others(form));
    let there = |text| words.fill(text, all.name(all.front));
    let scope = match page {
        Page::Appearance => words.say(HERE).into(),
        // Most of what they set is of this window. With several machines, the rest needs to say which.
        Page::General | Page::Browser if others.len() < 2 => words.say(HERE).into(),
        // Each card of the experiments says it for itself.
        Page::Home | Page::Usage | Page::Tasks | Page::Machines | Page::Experiments => String::new(),
        Page::Limits => there(LIMITS_THERE),
        Page::Keyboard => there(KEYS_THERE),
        _ => there(THERE),
    };
    let is_ours = matches!(page, Page::Home | Page::Appearance | Page::Usage | Page::Tasks | Page::Machines);
    let picks = others.len() > 1 && !is_ours && !scope.is_empty();
    if let Some(chip) = form.title(words.say(page.name()), (icon::MONITOR, &scope), picks) {
        goes(form, page, &chip, others);
    }
}

/// The same at the end of the first line of a card, on a page whose cards do not all apply in one place.
pub fn applies(form: &mut Form, page: Page, is_here: bool) {
    let (words, all, others) = (form.view.set.words, form.view.machines, others(form));
    let rect = form.top(30.0);
    let (mut right, middle) = (rect.right(), rect.center().y + 2.0);
    let ink = form.view.set.theme.muted;
    let there = words.fill(CARD_THERE, all.name(all.front));
    if is_here {
        form.end_words(&mut right, middle, (Some(icon::MONITOR), words.say(CARD_HERE)), ink);
    } else if others.len() < 2 {
        form.end_words(&mut right, middle, (Some(icon::MONITOR), &there), ink);
    } else {
        let chip = form.end(&mut right, middle, (Some(icon::MONITOR), &there), Look::Outline);
        goes(form, page, &chip, others);
    }
}

fn goes(form: &mut Form, page: Page, chip: &Response, others: Vec<(Seat, &Store)>) {
    let (set, words, all) = (form.view.set, form.view.set.words, form.view.machines);
    menu::under(chip, |ui| {
        for (seat, _) in others {
            let name = all.name(seat);
            let name = if seat == HOME { format!("{name} ({})", words.say(OURS)) } else { name.into() };
            // Two that have the same name are two lines.
            if ui.push_id(seat, |ui| menu::choice(ui, set, seat == all.front, &name, None)).inner && seat != all.front {
                form.orders.push(Order::Setting(page, None).on(seat));
            }
        }
    });
}
