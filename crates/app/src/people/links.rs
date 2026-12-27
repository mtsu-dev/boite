//! What belongs together with a project that a contact reaches: one of theirs, once both owners said yes. The two sides
//! then see each other's conversations.

use super::{
    Hand, Heard,
    chat::new_id,
    listed,
    over::{Over, state},
    request::ACCEPT,
    says_yes,
    shares::place,
};
use crate::{
    app::Order,
    form::{CONTROL, Form},
    menu,
    sheet::Look,
    store::News,
    texts::{DECLINE, Text},
    theme::icon,
};
use api::{
    ProjectId,
    contacts::Contact,
    shared::{Connection, Decide, DecideParams, Offer, OfferParams, State, View as Shared},
};

const LINK: Text = Text("Link a project", "Relier un projet");
const PICK: Text = Text("Choose their project", "Choisir son projet");
const MANAGE: Text = Text("Manage", "Gérer");
const NEEDS: Text = Text("Start a conversation in this project first.", "Commencez une conversation dans ce projet.");
const NO_OFFERS: Text =
    Text("This contact has not shared a project yet.", "Ce contact ne partage pas encore de projet.");

/// Under a project of this machine: those of the contact that belong with it, and the way to one more.
pub fn show(form: &mut Form, hand: &mut Hand, contact: &Contact, project: ProjectId) {
    if !listed::knows(contact) {
        return;
    }
    hand.linked.insert(project);
    let (view, muted) = (form.view, form.view.set.theme.muted);
    let words = view.set.words;
    let Some(known) = view.store.people.shares.of(project) else { return };
    let all: Vec<_> = listed::with(&view, project, &contact.core_id).collect();
    for one in &all {
        form.part(("linked", &one.shared.id), true, |form| linked(form, hand, contact, (project, one)));
    }
    if let Some(why) = &known.refused {
        form.note(why, view.set.theme.danger);
    }
    if known.by.is_none() {
        return form.note(words.say(NEEDS), muted);
    }
    if contact.offers.is_empty() {
        return form.note(words.say(NO_OFFERS), muted);
    }
    let stands = |one: &&&Shared| matches!(one.shared.state, State::Pending | State::Active);
    let is_linked = |of: &api::shared::Place| all.iter().filter(stands).any(|one| one.remote == *of);
    let rest: Vec<_> = contact.offers.iter().map(|offer| (offer, place(offer, &contact.core_id))).collect();
    let rest: Vec<_> = rest.into_iter().filter(|(_, remote)| !is_linked(remote)).collect();
    if rest.is_empty() {
        return;
    }
    let rect = form.more(CONTROL + 4.0);
    let pressed = form.start(&mut rect.left(), rect.top() + 16.0, (Some(icon::LINK), words.say(LINK)), Look::Bare);
    menu::under(&pressed, |ui| {
        menu::head(ui, view.set, words.say(PICK));
        for (offer, remote) in &rest {
            if menu::item(ui, view.set, icon::FOLDER, &offer.name) {
                let params = OfferParams {
                    core_id: contact.core_id.clone(),
                    project_id: project.to_string(),
                    machine: None,
                    remote: remote.clone(),
                    request_id: new_id(),
                };
                form.orders.push(Order::ask::<Offer>(params, |_| News::People(Heard::Changed)));
                ui.close();
            }
        }
    });
}

/// One of theirs, how it stands, and what the person can do about it.
fn linked(form: &mut Form, hand: &mut Hand, contact: &Contact, (project, one): (ProjectId, &Shared)) {
    let (view, words) = (form.view, form.view.set.words);
    let name = listed::name(contact, &one.remote).unwrap_or(words.say(listed::HEADING));
    let asks = one.shared.state == State::Pending && one.shared.projects[1] == one.local;
    let is_active = one.shared.state == State::Active;
    let offline = (is_active && one.connection != Connection::Connected).then(|| words.say(listed::OFFLINE));
    let under = [Some(words.say(state(one.shared.state))), offline];
    let under = under.into_iter().flatten().collect::<Vec<_>>().join(" · ");
    form.sign(icon::LINK);
    let rect = form.told(name, "", &under, if asks { 190.0 } else { 100.0 });
    let (mut right, middle) = (rect.right(), rect.center().y);
    if asks {
        let decide = |accept| {
            let id = one.shared.id.clone();
            let params = DecideParams { shared_project_id: id, accept, request_id: new_id() };
            Order::ask::<Decide>(params, |_| News::People(Heard::Changed))
        };
        let yes = form.end(&mut right, middle, (None, words.say(ACCEPT)), Look::Primary);
        if says_yes(form, &one.shared.id, &yes) {
            form.orders.push(decide(true));
        }
        let no = form.end(&mut right, middle, (None, words.say(DECLINE)), Look::Outline);
        if says_yes(form, &format!("no {}", one.shared.id), &no) {
            form.orders.push(decide(false));
        }
    } else if is_active && form.end(&mut right, middle, (None, words.say(MANAGE)), Look::Bare).clicked() {
        hand.over.on = listed::scope(&view, project, &one.shared.id).map(Over::Project);
    }
}
