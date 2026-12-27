//! Who a mochi is: its face, its name and what it does, the same for one there is and for one that is being made.

use super::{Dress, beside, domains, head, rules, runs};
use crate::{
    app::{Order, Reached, Seat},
    choices,
    form::{Field, Form, button, button_wide},
    models::Picker,
    robots::Robot,
    sheet::Look,
    store::News,
    texts::{ARCHIVED, MACHINE, MORE, NAME, RESTORE, Text},
};
use api::{
    MochiId,
    composer::Choice,
    mochis::{
        Draft, Get, GetPicture, Picture, PictureData, Profile, PutPicture, PutPictureParams, Save, SaveParams,
        Selection, Standing,
    },
    threads::PermissionMode,
};
use egui::vec2;
use serde_json::json;

pub const ROLE: Text = Text("Role", "Rôle");
const A_ROLE: Text = Text("Research, implementation or review", "Recherche, développement ou relecture");
const DOES: Text = Text("What it does", "Ce qu'il fait");
const DOES_HINT: Text = Text(
    "Its standing instructions. It reads them, sets up its routines and tells you its plan right after.",
    "Ses instructions permanentes. Il les lit, met en place ses routines et vous annonce son plan juste après.",
);
const EXAMPLE: Text = Text(
    "For example: every morning, read the new issues and sum them up in five lines.",
    "Par exemple\u{a0}: chaque matin, lis les nouveaux tickets et résume-les en cinq lignes.",
);
pub const NEW: Text = Text("New mochi", "Nouveau mochi");
const WELCOME: Text = Text(
    "A mochi is a conversation that keeps its name, its memory and its routines. It works on its own and tells you what matters.",
    "Un mochi est une discussion qui garde son nom, sa mémoire et ses routines. Il travaille seul et vous dit ce qui compte.",
);
const RUNS: Text = Text("Where it runs", "Où il tourne");
const RUNS_HINT: Text = Text(
    "Its conversation, memory and routines stay on this machine. The models come from that machine's accounts.",
    "Sa discussion, sa mémoire et ses routines restent sur cette machine. Les modèles viennent des comptes de cette machine.",
);
const NO_ACCOUNT: Text = Text(
    "Connect an agent in Settings, Providers before creating a mochi.",
    "Connectez un agent dans Réglages, Fournisseurs avant de créer un mochi.",
);
const CREATE: Text = Text("Create", "Créer");

/// What a person wrote of the one they make, before it is.
pub struct Made {
    /// What draws its face until it has one of its own.
    id: MochiId,
    /// Where it will live, once that is known.
    seat: Option<Seat>,
    own: Option<Draft>,
}

impl Default for Made {
    fn default() -> Self {
        Self { id: MochiId::new(), seat: None, own: None }
    }
}

/// What is written of it that is another than before, by the field it is. The role of a new one comes last. A lock says
/// why what it does is not the person's to write.
pub fn fields(form: &mut Form, own: &Draft, is_new: bool, lock: Option<String>) -> Vec<(&'static str, String)> {
    let words = form.view.set.words;
    let look = Field { wide: 380.0, hint: "Mira, Scout, Pixel", ..Field::default() };
    let name = form.field(words.say(NAME), "", &own.name, look);
    let (mut its_role, mut does) = (None, None);
    if !is_new {
        form.part("role", true, |form| {
            form.lock(lock.clone());
            its_role = role(form, own, domains::is_merged(form));
        });
    }
    form.part("does", true, |form| {
        form.lock(lock);
        does = if !is_new && domains::is_merged(form) {
            domains::common(form, own)
        } else {
            form.prose(words.say(DOES), words.say(DOES_HINT), &own.instructions, words.say(EXAMPLE))
        };
    });
    let all = [("name", name.filter(|name| !name.trim().is_empty())), ("domain", its_role), ("instructions", does)];
    all.into_iter().filter_map(|(field, value)| Some((field, value?))).collect()
}

fn role(form: &mut Form, own: &Draft, is_merged: bool) -> Option<String> {
    let words = form.view.set.words;
    let about = if is_merged { words.say(domains::ROLE_HINT) } else { "" };
    let look = Field { wide: 380.0, hint: words.say(A_ROLE), ..Field::default() };
    form.field(words.say(ROLE), about, &own.domain, look)
}

impl Made {
    pub fn show(&mut self, form: &mut Form, picker: &mut Picker, dress: &mut Dress) {
        let machines = form.view.machines;
        let ready = |seat: &Seat| machines.reached(*seat) == Reached::Ready;
        // The one it was for may leave the group.
        let seat = self.seat.filter(|seat| machines.store(*seat).is_some());
        let seat =
            *self.seat.insert(seat.or_else(|| form.view.machines.host().filter(ready)).unwrap_or(form.view.seat));
        let mut to = None;
        form.on(seat, |form| to = self.fill(form, picker, dress));
        if let Some(to) = to {
            self.move_to(form, seat, to);
        }
        archived(form);
    }

    /// What was written stays. The accounts are others there, and a picture goes with it.
    fn move_to(&mut self, form: &mut Form, from: Seat, to: Seat) {
        self.seat = Some(to);
        let Some(own) = &mut self.own else { return };
        if let Some(first) = form.view.machines.store(to).and_then(choices::first) {
            own.selection = Selection { permission_mode: own.selection.permission_mode, ..runs::selection(&first) };
        }
        if own.avatar.starts_with("img:") {
            let params = Picture { avatar: own.avatar.clone() };
            let puts = move |picture: PictureData| {
                let params = PutPictureParams { data_url: picture.data_url, thread_id: None };
                News::Then(Box::new(Order::tell::<PutPicture>(params).on(to)))
            };
            form.orders.push(Order::ask::<GetPicture>(params, puts).on(from));
        }
    }

    /// All that there is to say of it. Gives the machine that the person wants it on instead.
    fn fill(&mut self, form: &mut Form, picker: &mut Picker, dress: &mut Dress) -> Option<Seat> {
        let words = form.view.set.words;
        let mut to = None;
        let Some(first) = choices::first(form.view.store) else {
            form.card("", |form| {
                to = machine(form);
                form.note(words.say(NO_ACCOUNT), form.view.set.theme.muted);
            });
            return to;
        };
        let own = self.own.get_or_insert_with(|| begun(&first));
        form.card("", |form| {
            if let Some(avatar) = dress.show(form, self.id, own, words.say(WELCOME)) {
                own.avatar = avatar;
            }
            for (field, value) in fields(form, own, true, None) {
                *(if field == "name" { &mut own.name } else { &mut own.instructions }) = value;
            }
        });
        let lists = own.rights.get_or_insert_with(rules::proposed);
        let (changed, is_wrong) = rules::lists(form, lists);
        changed.into_iter().for_each(|changed| own.rights = Some(changed));
        form.card(words.say(RUNS), |form| {
            to = machine(form);
            let hint = if form.view.machines.is_several() { "" } else { words.say(RUNS_HINT) };
            let choice = runs::choice(&own.selection);
            if let Some(chosen) = runs::pick(form, picker, hint, &choice) {
                own.selection = runs::selection(&chosen);
            }
        });
        form.card(words.say(MORE), |form| {
            if let Some(role) = role(form, own, false) {
                own.domain = role;
            }
        });
        // The last field may still be written when the button is pressed.
        let name = form.held(words.say(NAME)).unwrap_or(&own.name).trim().to_string();
        let place = form.ui.allocate_exact_size(vec2(form.ui.available_width(), 36.0), egui::Sense::hover()).0;
        let place = beside(place, &[button_wide(form.view.set, words.say(CREATE))])[0];
        form.ui.add_enabled_ui(!name.is_empty() && !is_wrong, |ui| {
            if button(ui, form.view.set, place, ("new", words.say(CREATE)), Look::Primary) {
                let value = head::fields(json!(Draft { name, ..own.clone() }));
                form.orders.push(Order::ask::<Save>(SaveParams { id: None, expected_revision: None, value }, |made| {
                    News::Made(made.id)
                }));
            }
        });
        to
    }
}

/// The line that says which machine it will live on, where there are several. Gives another one that answers.
fn machine(form: &mut Form) -> Option<Seat> {
    let (words, machines, seat) = (form.view.set.words, form.view.machines, form.view.seat);
    if !machines.is_several() {
        return None;
    }
    let mut all = machines.all();
    all.retain(|(one, _)| *one == seat || machines.reached(*one) == Reached::Ready);
    let all: Vec<_> = all.iter().map(|(one, _)| (*one, machines.name(*one).to_string())).collect();
    form.menu(words.say(MACHINE), words.say(RUNS_HINT), &all, seat)
}

/// Those that were put away, each with the way back.
fn archived(form: &mut Form) {
    let (words, known) = (form.view.set.words, form.view.store.facts.known::<Get>());
    let away = |profile: &&Profile| profile.own.status == Standing::Archived;
    let all: Vec<_> = known.iter().flat_map(|known| &known.profiles).filter(away).collect();
    if all.is_empty() {
        return;
    }
    form.card(words.say(ARCHIVED), |form| {
        for one in all {
            if form.does(&one.own.name, &one.own.domain, words.say(RESTORE)) {
                form.orders.push(head::change(one.id, one.revision, json!({ "status": "active" })));
            }
        }
    });
}

fn begun(first: &Choice) -> Draft {
    Draft {
        name: String::new(),
        domain: String::new(),
        instructions: String::new(),
        avatar: Robot::drawn(&MochiId::new().to_string()).code(),
        // It works while nobody is there to answer: it is free to act, as long as its person leaves it so.
        selection: Selection { permission_mode: PermissionMode::BypassPermissions, ..runs::selection(first) },
        status: Standing::Active,
        pinned: None,
        notify: None,
        watch_minutes: None,
        rights: None,
    }
}
