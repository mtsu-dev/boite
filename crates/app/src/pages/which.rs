//! Which machine a page of the settings changes, beside its title: a person picks another one there, and stays on the
//! page.

use super::{OURS, Page};
use crate::{
    app::{HOME, Order, Reached},
    form::Form,
    menu,
    texts::Text,
    theme::icon,
};

const HERE: Text = Text("Saved on this device", "Réglages enregistrés sur cet appareil");
const THERE: Text = Text("Agent settings on {}", "Réglages des agents sur {}");
const LIMITS_THERE: Text = Text("Account limits of {}", "Limites des comptes de {}");
const KEYS_THERE: Text = Text("Shortcuts saved on {}", "Raccourcis enregistrés sur {}");

/// The title of a page, with where what it sets applies.
pub fn title(form: &mut Form, page: Page) {
    let (set, words, all) = (form.view.set, form.view.set.words, form.view.machines);
    let there = |text| words.fill(text, all.name(all.front));
    let scope = match page {
        Page::Appearance => words.say(HERE).into(),
        Page::Usage | Page::Tasks | Page::Machines => String::new(),
        Page::Limits => there(LIMITS_THERE),
        Page::Keyboard => there(KEYS_THERE),
        _ => there(THERE),
    };
    let mut others = all.all();
    others.retain(|(seat, _)| *seat == all.front || all.reached(*seat) == Reached::Ready);
    let picks = others.len() > 1 && !matches!(page, Page::Appearance | Page::Usage | Page::Tasks | Page::Machines);
    let Some(chip) = form.title(words.say(page.name()), (icon::MONITOR, &scope), picks) else { return };
    menu::under(&chip, |ui| {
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
