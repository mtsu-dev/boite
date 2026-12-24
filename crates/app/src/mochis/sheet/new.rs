//! Who a mochi is: its face, its name and what it does, the same for one there is and for one that is being made.

use super::{beside, head, rules, runs};
use crate::{
    app::Order,
    choices,
    form::{Field, Form, button, button_wide},
    models::Picker,
    order::State,
    portraits::{Portrait, ROUND, Stand},
    robots::Robot,
    sheet::Look,
    store::News,
    texts::{RESTORE, Text},
};
use api::{
    MochiId,
    composer::Choice,
    mochis::{Draft, Get, Profile, Save, SaveParams, Selection, Standing},
    threads::PermissionMode,
};
use egui::vec2;
use serde_json::json;

const NAME: Text = Text("Name", "Nom");
const ROLE: Text = Text("Role", "Rôle");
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
const STYLE: Text = Text("Style", "Style");
const SHUFFLE: Text = Text("Shuffle", "Mélanger");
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
const MORE: Text = Text("More options", "Plus d’options");
const CREATE: Text = Text("Create", "Créer");

/// What a person wrote of the one they make, before it is.
pub struct Made {
    /// What draws its face until it has one of its own.
    id: MochiId,
    own: Option<Draft>,
}

impl Default for Made {
    fn default() -> Self {
        Self { id: MochiId::new(), own: None }
    }
}

/// Its face, with another at a press. Gives the code of that one.
pub fn face(form: &mut Form, id: MochiId, own: &Draft, about: &str) -> Option<String> {
    let (set, words) = (form.view.set, form.view.set.words);
    let shuffle = words.say(SHUFFLE);
    let wide = [2.0 * ROUND + 8.0, button_wide(set, shuffle)];
    let rect = form.line(words.say(STYLE), about, wide[0] + wide[1] + 8.0);
    let places = beside(rect, &wide);
    let stand = Stand { state: State::Rests, asleep: false, lit: true, round: ROUND };
    let asks = Portrait::of(id, &own.name, &own.avatar).show(form.ui, set, places[0].center(), stand);
    form.orders.extend(asks.map(Order::Portrait));
    button(form.ui, set, places[1], ("face", shuffle), Look::Outline).then(Robot::any)
}

/// What is written of it that is another than before, by the field it is. The role of a new one comes last.
pub fn fields(form: &mut Form, own: &Draft, is_new: bool) -> Vec<(&'static str, String)> {
    let words = form.view.set.words;
    let look = Field { wide: 380.0, hint: "Mira, Scout, Pixel", ..Field::default() };
    let name = form.field(words.say(NAME), "", &own.name, look);
    let role = if is_new { None } else { role(form, own) };
    let does = form.prose(words.say(DOES), words.say(DOES_HINT), &own.instructions, words.say(EXAMPLE));
    let all = [("name", name.filter(|name| !name.trim().is_empty())), ("domain", role), ("instructions", does)];
    all.into_iter().filter_map(|(field, value)| Some((field, value?))).collect()
}

fn role(form: &mut Form, own: &Draft) -> Option<String> {
    let words = form.view.set.words;
    let look = Field { wide: 380.0, hint: words.say(A_ROLE), ..Field::default() };
    form.field(words.say(ROLE), "", &own.domain, look)
}

impl Made {
    pub fn show(&mut self, form: &mut Form, picker: &mut Picker) {
        let words = form.view.set.words;
        let Some(first) = choices::first(form.view.store) else {
            return form.card("", |form| form.note(words.say(NO_ACCOUNT), form.view.set.theme.muted));
        };
        let own = self.own.get_or_insert_with(|| begun(&first));
        form.card("", |form| {
            if let Some(avatar) = face(form, self.id, own, words.say(WELCOME)) {
                own.avatar = avatar;
            }
            for (field, value) in fields(form, own, true) {
                *(if field == "name" { &mut own.name } else { &mut own.instructions }) = value;
            }
        });
        let lists = own.rights.get_or_insert_with(|| rules::proposed(words));
        rules::lists(form, lists).into_iter().for_each(|changed| own.rights = Some(changed));
        form.card(words.say(RUNS), |form| {
            let choice = runs::choice(&own.selection);
            if let Some(chosen) = runs::pick(form, picker, words.say(RUNS_HINT), &choice) {
                own.selection = runs::selection(&chosen);
            }
        });
        form.card(words.say(MORE), |form| {
            if let Some(role) = role(form, own) {
                own.domain = role;
            }
        });
        // The last field may still be written when the button is pressed.
        let name = form.held(words.say(NAME)).unwrap_or(&own.name).trim().to_string();
        let place = form.ui.allocate_exact_size(vec2(form.ui.available_width(), 36.0), egui::Sense::hover()).0;
        let place = beside(place, &[button_wide(form.view.set, words.say(CREATE))])[0];
        form.ui.add_enabled_ui(!name.is_empty(), |ui| {
            if button(ui, form.view.set, place, ("new", words.say(CREATE)), Look::Primary) {
                let value = head::fields(json!(Draft { name, ..own.clone() }));
                form.orders.push(Order::ask::<Save>(SaveParams { id: None, expected_revision: None, value }, |made| {
                    News::Made(made.id)
                }));
            }
        });
        archived(form);
    }
}

/// Those that were put away, each with the way back.
fn archived(form: &mut Form) {
    let (words, known) = (form.view.set.words, form.view.store.facts.known::<Get>());
    let away = |profile: &&Profile| profile.own.status == Standing::Archived;
    let all: Vec<_> = known.iter().flat_map(|known| &known.profiles).filter(away).collect();
    if all.is_empty() {
        return;
    }
    form.card(words.say(head::ARCHIVED), |form| {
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
        avatar: Robot::any(),
        // It works while nobody is there to answer: it is free to act, as long as its person leaves it so.
        selection: Selection { permission_mode: PermissionMode::BypassPermissions, ..runs::selection(first) },
        status: Standing::Active,
        pinned: None,
        notify: None,
        watch_minutes: None,
        rights: None,
    }
}
