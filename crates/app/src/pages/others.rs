//! What the pages show besides settings: what is spent, what runs, the servers, the machines and the log.

use super::{
    Page, accounts, archived, brain, browser, buttons, diagnostics, home, hooks, index, instructions, keyboard, limits,
    policy, reach, resources, secrets, system, table::Card, tasks, telemetry, transcripts, usage, versions,
};
use crate::{form::Form, phone, texts::Text, updates};
use api::{Method, update};

/// What stands over the settings of a page.
pub fn above(form: &mut Form, page: Page) {
    if phone::is_on(form.ui.ctx()) {
        match page {
            Page::General => index::leads(form),
            Page::Limits | Page::Usage => index::parts(form, page),
            _ => {}
        }
    }
    match page {
        Page::Home => home::show(form),
        Page::Accounts => accounts::show(form),
        Page::Limits => limits::show(form),
        Page::Usage => usage::show(form),
        Page::Brain => brain::show(form),
        Page::Keyboard => keyboard::show(form),
        Page::Browser => browser::card(form),
        Page::Machines => boites(form),
        Page::Tasks => tasks::show(form),
        Page::Diagnostics => diagnostics::show(form),
        Page::General
        | Page::Conversations
        | Page::Notices
        | Page::Worktrees
        | Page::Archived
        | Page::Mcp
        | Page::Extensions
        | Page::Voice
        | Page::Appearance
        | Page::Advanced
        | Page::Resources
        | Page::Experiments => {}
    }
}

/// What stands under a card of a page, over the next one.
pub fn under(form: &mut Form, card: &Card) {
    let first = card.lines.first().map(|line| line.key);
    if card.page == Page::Resources && first == Some("memoryProtection") {
        resources::now(form);
        form.lives();
    }
    // Under how a conversation goes, and under what a person is told of.
    #[cfg(afar)]
    match first {
        Some("window.reading.files") => crate::browser::screen::card(form),
        #[cfg(target_arch = "wasm32")]
        Some("window.notices.on") => {
            crate::browser::waking::card(form);
            crate::browser::installing::card(form);
        }
        _ => {}
    }
}

/// And what stands under them.
pub fn below(form: &mut Form, page: Page) {
    let is_phone = phone::is_on(form.ui.ctx());
    match page {
        Page::General if is_phone => {
            telemetry::show(form);
            let name = form.view.set.words.say(crate::welcome::LABEL);
            form.card(name, |form| buttons::tour(form, name));
            policy::show(form);
        }
        Page::General => {
            transcripts::show(form);
            telemetry::show(form);
            policy::show(form);
        }
        Page::Archived => {
            archived::show(form);
            if is_phone {
                transcripts::show(form);
            }
        }
        Page::Accounts => {
            limits::gateway::card(form);
            secrets::show(form);
        }
        Page::Brain => {
            hooks::show(form);
            instructions::show(form);
        }
        Page::Limits => limits::gateway::configure(form),
        Page::Resources => resources::show(form),
        Page::Advanced => {
            reach::show(form);
            system::show(form);
        }
        _ => {}
    }
}

/// A card made from an answer of the core: a wait until it is there, or why there is none.
pub fn learned<M: Method>(form: &mut Form, title: Text, inside: impl FnOnce(&mut Form, &M::Answer)) {
    let answer = form.view.store.facts.of::<M>();
    form.card(form.view.set.words.say(title), |form| match answer {
        None => form.wait(),
        Some(Err(reason)) => form.note(reason, form.view.set.theme.danger),
        Some(Ok(answer)) => inside(form, answer),
    });
}

/// This program, when a package brought it, and the core where it has an update of its own.
fn boites(form: &mut Form) {
    let Some(state) = form.view.store.update.as_ref() else {
        return learned::<update::Get>(form, updates::TITLE, versions::card);
    };
    let is_free = updates::is_free(form.view.store);
    form.card(form.view.set.words.say(updates::TITLE), |form| updates::card::show(form, state, is_free));
    let has_own = |status: &&update::Status| status.mode == update::Mode::Systemd;
    if form.view.store.facts.known::<update::Get>().filter(has_own).is_some() {
        learned::<update::Get>(form, versions::SERVER, versions::card);
    }
}
