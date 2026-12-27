//! What is beside the messages of a contact: what waits for an answer, what each shares with the other, and what is
//! known of them.

use super::{Hand, WAITING, accept, asks, join, links, mail, request};
use crate::{
    app::Order,
    desk::sure::Sure,
    form::{CONTROL, Field, Form, button_wide, switch},
    menu,
    panel::MESSAGES,
    sheet::{Look, icon_button, press},
    store::News,
    texts::{SAVE, TAKE_OUT, Text},
    theme::{Face, TEXT_META, Theme, icon},
};
use api::contacts::{
    CloseProject, Contact, Grant, GrantParams, OpenProject, Outcome, Remove, RevokeParams, Role, Update, UpdateParams,
};
use egui::{Id, Rect, pos2, vec2};

const NAME: Text = Text("Contact name", "Nom du contact");
const TRUSTED: Text = Text("Trusted", "De confiance");
const TRUSTED_TIP: Text = Text(
    "The Operator acts on its requests without asking you: it puts its agents in touch with the right conversation, or starts one. Opening a project always asks you. Its messages reach your agents without waiting for you. Reading conversations is never granted that way.",
    "La Standardiste traite ses demandes sans vous demander\u{a0}: elle met ses agents en relation avec la bonne conversation, ou en démarre une. Ouvrir un projet vous est toujours demandé. Ses messages vont à vos agents sans vous attendre. La lecture des conversations n'est jamais accordée ainsi.",
);
const YOU_SHARE: Text = Text("You share with {}", "Vous partagez avec {}");
const THEY_SHARE: Text = Text("{} shares with you", "{} partage avec vous");
const NOTHING: Text = Text("Nothing yet", "Rien pour l'instant");
const SHARE: Text = Text("Share a project", "Partager un projet");
const SHARE_WITH: Text = Text("Share a project with {}", "Partager un projet avec {}");
const NO_PROJECT: Text = Text("Every project is already shared", "Tous les projets sont déjà partagés");
const READ: Text = Text("Read", "Lecture");
const READ_TIP: Text = Text(
    "Its agents may read this project's conversations, not only write to its conversations. Off by default.",
    "Ses agents peuvent lire les conversations de ce projet, pas seulement écrire à ses conversations. Désactivé par défaut.",
);
const READS: Text = Text("Let {name} read {project}", "Laisser {name} lire {project}");
const STOPS: Text = Text("Stop sharing {}", "Arrêter de partager {}");
const STOPS_TITLE: Text =
    Text("Stop sharing {project} with {name}?", "Arrêter de partager {project} avec {name}\u{a0}?");
const STOPS_BODY: Text = Text(
    "Its letters waiting for this project are rejected and its conversations leave {}'s directory.",
    "Ses lettres en attente pour ce projet sont rejetées et ses conversations quittent l'annuaire de {}.",
);
const STOPS_IT: Text = Text("Stop sharing", "Arrêter");
const ABOUT: Text = Text("This contact", "Ce contact");
const WORDS: Text = Text("Check words", "Mots de contrôle");
const WORDS_TIP: Text = Text(
    "Both owners see the same eight words. If the other owner reads different ones, someone sits between you: remove the contact.",
    "Les deux propriétaires voient les mêmes huit mots. Si l'autre en lit d'autres, quelqu'un s'est placé entre vous\u{a0}: retirez le contact.",
);
const ADDRESS: Text = Text("Address", "Adresse");
const ADDRESS_TIP: Text = Text(
    "Where your machine reaches this contact. If its owner moved Boite to another machine or renamed it, enter the address they give you: the link reconnects there.",
    "Là où votre machine joint ce contact. Si son propriétaire a déplacé Boite sur une autre machine ou l'a renommée, saisissez l'adresse qu'il vous donne\u{a0}: le lien s'y reconnecte.",
);
const ADDED: Text = Text("Added {}", "Ajouté {}");
const REMOVE_ABOUT: Text =
    Text("Stops sharing every project and closes the link.", "Arrête de partager chaque projet et ferme le lien.");
const REMOVE_TITLE: Text = Text("Remove {}?", "Retirer {}\u{a0}?");
const REMOVE_BODY: Text = Text(
    "This deletes your copy of the direct messages. Every project you share with it closes, letters waiting both ways are rejected and the link closes. The Tailscale share stays until you remove it in the admin console.",
    "Votre copie des messages privés sera effacée. Chaque projet que vous lui partagez se ferme, les lettres en attente dans les deux sens sont rejetées et le lien se ferme. Le partage Tailscale reste jusqu'à ce que vous le retiriez dans la console d'administration.",
);
/// How long a name can be.
const LONGEST: usize = 80;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Requests,
    Projects,
    Details,
}

pub fn show(form: &mut Form, hand: &mut Hand, (contact, side): (&Contact, Side)) {
    match side {
        Side::Requests => requests(form, hand, contact),
        Side::Projects => projects(form, hand, contact),
        Side::Details => details(form, hand, contact),
    }
}

fn requests(form: &mut Form, hand: &mut Hand, contact: &Contact) {
    let (words, store) = (form.view.set.words, form.view.store);
    let core = Some(&*contact.core_id);
    let letters: Vec<_> = mail(store, core).collect();
    if !letters.is_empty() {
        form.about(words.say(mail::MESSAGES_TIP));
        form.card(words.say(MESSAGES), |form| {
            letters.into_iter().for_each(|letter| mail::show(form, letter, &[&letter.id], &mut hand.asks));
        });
    }
    let state = store.people.state.iter().flat_map(|state| &state.requests);
    let open: Vec<_> =
        state.filter(|asked| asked.core_id == contact.core_id && asked.status == Outcome::Pending).collect();
    let waits = asks(store, core).count();
    let title = words.say(super::hub::REQUESTS);
    let title = if waits > 0 { format!("{title}   {}", words.fill(WAITING, waits)) } else { title.into() };
    form.card(&title, |form| {
        if open.is_empty() {
            form.note(words.say(NOTHING), form.view.set.theme.muted);
        }
        open.into_iter().for_each(|asked| request::show(form, asked, &[], &mut hand.asks));
    });
}

fn projects(form: &mut Form, hand: &mut Hand, contact: &Contact) {
    let words = form.view.set.words;
    form.card(&words.fill(YOU_SHARE, &contact.name), |form| {
        if contact.grants.is_empty() {
            form.note(words.say(NOTHING), form.view.set.theme.muted);
        }
        for grant in &contact.grants {
            form.part(("grant", &grant.project_id, &grant.machine), true, |form| {
                given(form, contact, grant);
                let project = grant.project_id.parse().ok().filter(|_| grant.machine.is_none());
                project.into_iter().for_each(|project| links::show(form, hand, contact, project));
            });
        }
        shares(form, contact);
    });
    form.card(&words.fill(THEY_SHARE, &contact.name), |form| {
        if contact.offers.is_empty() {
            form.note(words.say(NOTHING), form.view.set.theme.muted);
        }
        for offer in &contact.offers {
            form.sign(icon::FOLDER);
            form.line(&offer.name, "", 0.0);
        }
    });
}

/// A project they reach: whether their agents read its conversations, and the end of it.
fn given(form: &mut Form, contact: &Contact, grant: &Grant) {
    let (set, theme, words) = (form.view.set, form.view.set.theme, form.view.set.words);
    let here = grant.project_id.parse().ok().and_then(|id| form.view.store.project(id));
    let name = grant.name.clone().or_else(|| Some(here?.name.clone())).unwrap_or_else(|| grant.project_id.clone());
    let names = [("name", &*contact.name), ("project", &*name)];
    let reads = set.line(words.say(READ), Theme::text(Face::Text, TEXT_META, theme.muted), 160.0);
    form.sign(icon::FOLDER);
    form.explain([(words.say(READ), words.say(READ_TIP))]);
    let rect = form.line(&name, "", reads.size().x + 104.0);
    let middle = rect.center().y;
    let stops = words.fill(STOPS, &name);
    if icon_button(form.ui, set, pos2(rect.right() - 12.0, middle), icon::CLOSE, 14.0, &stops, true) {
        let params = RevokeParams {
            core_id: contact.core_id.clone(),
            project_id: grant.project_id.clone(),
            machine: grant.machine.clone(),
        };
        let (title, body) = (words.blanks(STOPS_TITLE, &names), words.blanks(STOPS_BODY, &names));
        form.orders.push(Order::Sure(Box::new(Sure::of(title, body, STOPS_IT, Order::tell::<CloseProject>(params)))));
    }
    let on = pos2(rect.right() - 54.0, middle);
    if switch(form.ui, set, on, &words.blanks(READS, &names), grant.read_threads) {
        form.orders.push(Order::tell::<OpenProject>(GrantParams {
            core_id: contact.core_id.clone(),
            project_id: grant.project_id.clone(),
            read_threads: Some(!grant.read_threads),
            machine: grant.machine.clone(),
        }));
    }
    form.read(pos2(on.x - 30.0 - reads.size().x, middle - reads.size().y / 2.0), reads, theme.muted);
}

/// The other projects of this machine, to share one more.
fn shares(form: &mut Form, contact: &Contact) {
    let (set, words) = (form.view.set, form.view.set.words);
    let is_given = |id: String| contact.grants.iter().any(|grant| grant.machine.is_none() && grant.project_id == id);
    let rest: Vec<_> = accept::projects(form.view.store).filter(|project| !is_given(project.id.to_string())).collect();
    let rect = form.more(CONTROL + 18.0);
    let does = words.say(SHARE);
    let spot = Rect::from_min_size(rect.min + vec2(0.0, 8.0), vec2(button_wide(set, does) + 20.0, 32.0));
    let name = words.fill(SHARE_WITH, &contact.name);
    let pressed = press(form.ui, Id::unique("share a project"), spot, &name, Look::Outline, set.theme);
    let sign = set.icon(icon::PLUS, 14.0, set.theme.foreground);
    let said = set.line(does, Theme::text(Face::Text, TEXT_META, set.theme.foreground), f32::INFINITY);
    form.ui.painter().galley(
        pos2(spot.left() + 10.0, spot.center().y - sign.size().y / 2.0),
        sign,
        set.theme.foreground,
    );
    let at = pos2(spot.left() + 30.0, spot.center().y - said.size().y / 2.0);
    form.ui.painter().galley(at, said, set.theme.foreground);
    menu::under(&pressed, |ui| {
        menu::head(ui, set, if rest.is_empty() { words.say(NO_PROJECT) } else { &name });
        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            for project in &rest {
                if menu::item(ui, set, icon::FOLDER, &project.name) {
                    form.orders.push(Order::tell::<OpenProject>(GrantParams {
                        core_id: contact.core_id.clone(),
                        project_id: project.id.to_string(),
                        read_threads: None,
                        machine: None,
                    }));
                }
            }
        });
    });
}

fn details(form: &mut Form, hand: &mut Hand, contact: &Contact) {
    let words = form.view.set.words;
    let update = |name, trusted, url| UpdateParams { core_id: contact.core_id.clone(), name, trusted, url };
    form.card(words.say(ABOUT), |form| {
        if std::mem::take(&mut hand.renames) {
            form.take(words.say(NAME));
        }
        if let Some(name) = form.field(words.say(NAME), "", &contact.name, Field { wide: 180.0, ..Field::default() }) {
            let name: String = name.trim().chars().take(LONGEST).collect();
            if !name.is_empty() {
                form.orders.push(Order::tell::<Update>(update(Some(name), None, None)));
            }
        }
        form.about(words.say(TRUSTED_TIP));
        if form.switch(words.say(TRUSTED), "", contact.trusted) {
            form.orders.push(Order::tell::<Update>(update(None, Some(!contact.trusted), None)));
        }
        if let Some(url) = contact.url.as_ref().filter(|_| contact.role == Role::Guest) {
            form.about(words.say(ADDRESS_TIP));
            let look = Field { wide: 200.0, ..Field::default() };
            if let Some(url) = form.sends(words.say(ADDRESS), "", url, look, words.say(SAVE)) {
                let mark = form.entrust(words.say(ADDRESS));
                form.orders.push(Order::hands::<Update>(mark, update(None, None, Some(url)), |_| News::Done));
            }
        }
        let role = words.say(match contact.role {
            Role::Host => Text("It dials your machine", "Il se connecte à votre machine"),
            Role::Guest => Text("You dial its machine", "Vous vous connectez à sa machine"),
        });
        let added = words.fill(ADDED, words.ago(contact.added_at));
        form.about(words.say(WORDS_TIP));
        form.told(words.say(WORDS), "", &format!("{role} · {added}"), 0.0);
        join::fingerprint(form, &contact.fingerprint);
        if form.button(words.say(TAKE_OUT), words.say(REMOVE_ABOUT), words.say(TAKE_OUT), Look::Outline) {
            let names = [("name", &*contact.name)];
            let (title, body) = (words.fill(REMOVE_TITLE, &contact.name), words.blanks(REMOVE_BODY, &names));
            let does = Order::tell::<Remove>(api::contacts::ContactParams { core_id: contact.core_id.clone() });
            form.orders.push(Order::Sure(Box::new(Sure::of(title, body, TAKE_OUT, does))));
        }
    });
}
