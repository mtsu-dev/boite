//! The page while none of them is open: how one is added, what their agents ask, and how the links travel.

use super::{CONTACTS, Hand, WAITING, invite, mail, operator, request, rows, tailscale};
use crate::{
    form::Form,
    panel::MESSAGES,
    texts::{RETRY, Text},
    theme::icon,
};
use api::contacts::{Outcome, State};

const INTRO: Text = Text(
    "Chat with someone, put two agents in touch or share a project.",
    "Discutez, mettez deux agents en relation ou partagez un projet.",
);
const TIP: Text = Text(
    "A contact never sees your other projects, your machines or your other contacts.",
    "Un contact ne voit jamais vos autres projets, vos machines ni vos autres contacts.",
);
const UNREAD: Text = Text("Could not read the contacts.", "Impossible de lire les contacts.");
const STALE: Text = Text(
    "This machine is disconnected: what shows may be out of date.",
    "Cette machine est déconnectée : ce qui s'affiche peut être dépassé.",
);
pub const REQUESTS: Text = Text("Requests", "Demandes");
const DECIDED: Text = Text("Decided ({})", "Traitées ({})");

/// `lists` them, where the page has no room for them on its side.
pub fn show(form: &mut Form, hand: &mut Hand, lists: bool) {
    let (words, theme, people) = (form.view.set.words, form.view.set.theme, &form.view.store.people);
    form.about(words.say(TIP));
    form.title(words.say(CONTACTS), (icon::PERSON, ""), false);
    let Some(state) = &people.state else {
        return form.card("", |form| match &people.refused {
            Some(reason) => {
                form.note(&format!("{} {reason}", words.say(UNREAD)), theme.danger);
                if form.button(words.say(CONTACTS), "", words.say(RETRY), crate::sheet::Look::Outline) {
                    form.orders.push(crate::app::Order::People(super::Wish::Again));
                }
            }
            None => form.wait(),
        });
    };
    let intro = form.view.set.text(
        words.say(INTRO),
        crate::theme::Theme::text(crate::theme::Face::Text, crate::theme::TEXT_BODY, theme.muted),
        form.ui.available_width(),
    );
    stale(form);
    let place = form
        .ui
        .allocate_exact_size(egui::vec2(form.ui.available_width(), intro.size().y + 18.0), egui::Sense::hover())
        .0;
    form.read(place.min, intro, theme.muted);
    if lists {
        rows::all(form, hand);
        form.ui.add_space(16.0);
    }
    form.card(words.say(rows::ADD), |form| invite::show(form, state, hand));
    operator::show(form, state);
    if !state.mail.is_empty() {
        form.about(words.say(mail::MESSAGES_TIP));
        form.card(words.say(MESSAGES), |form| {
            state.mail.iter().for_each(|letter| mail::show(form, letter, &[&letter.id], &mut hand.asks));
        });
    }
    requests(form, state, hand);
    tailscale::show(form, state);
}

/// Says that nothing new comes while the core is away.
pub fn stale(form: &mut Form) {
    if !form.view.store.connected {
        form.note(form.view.set.words.say(STALE), form.view.set.theme.muted);
    }
}

/// Those that nobody answered, the newest first, then those that are over behind a line that says how many.
fn requests(form: &mut Form, state: &State, hand: &mut Hand) {
    let words = form.view.set.words;
    let (mut open, mut over): (Vec<_>, Vec<_>) =
        state.requests.iter().partition(|asked| asked.status == Outcome::Pending);
    if open.is_empty() && over.is_empty() {
        return;
    }
    open.sort_by_key(|asked| std::cmp::Reverse(asked.created_at));
    over.sort_by_key(|asked| std::cmp::Reverse(asked.decided_at.unwrap_or(asked.created_at)));
    let waits = open.iter().filter(|asked| request::waits(asked)).count();
    let title = match waits {
        0 => words.say(REQUESTS).to_string(),
        waits => format!("{}   {}", words.say(REQUESTS), words.fill(WAITING, waits)),
    };
    form.card(&title, |form| {
        open.iter().for_each(|asked| request::show(form, asked, &[], &mut hand.asks));
        if !over.is_empty() && form.unfold_as("decided", &words.fill(DECIDED, over.len())) {
            for asked in &over {
                form.part(("over", &asked.id), true, |form| request::show(form, asked, &[], &mut hand.asks));
            }
        }
    });
}
