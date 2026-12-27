//! What a mochi keeps in its files: its ways of working, its memory, what is open, its notebooks, and what each night made
//! of them, which a person can take back.

use super::{Here, builtin};
use crate::{
    app::Order,
    facts::Mark,
    form::{Field, Form},
    sheet::Look,
    texts::{DONE, MEMORY, OPEN_LIST, Text, UNDO},
};
use api::{
    Time,
    mochis::{Brain, GetBrain, MochiParams, SaveBrain, SaveBrainParams, Who},
    notebooks::{
        AddItem, AddItemParams, CloseItem, CloseItemParams, Item, ItemState, List, ListItems, ListTidies, Notebook,
        Read, ReadParams, Tidy, TidyNote, TidyStatus, UndoParams, UndoTidy, UpdateItem, UpdateItemParams,
    },
};
use std::collections::HashMap;

const FILES: Text = Text("Brain files", "Fichiers du cerveau");
const FILES_HINT: Text = Text(
    "Its memory and its ways of working, kept across models in its brain folder:",
    "Sa mémoire et ses façons de travailler, gardées d'un modèle à l'autre dans son dossier\u{a0}:",
);
const WAYS: Text = Text("Ways of working", "Façons de travailler");
const WAYS_HINT: Text = Text("AGENTS.md in the brain folder.", "AGENTS.md dans le dossier du cerveau.");
const MEMORY_HINT: Text = Text(
    "MEMORY.md in the brain folder: what it keeps between conversations. It rewrites it after a turn you saw, and notes facts as it learns them.",
    "MEMORY.md dans le dossier du cerveau\u{a0}: ce qu'il garde d'une conversation à l'autre. Il la réécrit après une réponse que vous avez vue, et y note ce qu'il apprend.",
);
const OPEN_HINT: Text = Text(
    "What it has not finished. It reads this list at each wake.",
    "Ce qu'il n'a pas fini. Il relit cette liste à chaque réveil.",
);
const ADD: Text = Text("Add something to follow", "Ajouter un suivi");
const WAITS_YOU: Text = Text("waits for you", "vous attend");
const WAITS_OTHER: Text = Text("waits for someone else", "attend quelqu'un d'autre");
const DUE: Text = Text("due {}", "pour le {}");
const NOTEBOOKS: Text = Text("Notebooks", "Carnets");
const NOTEBOOKS_HINT: Text = Text(
    "One per domain, in notebooks/ of the brain folder. It opens one when its subject comes up.",
    "Un par domaine, dans notebooks/ du dossier du cerveau. Il en ouvre un quand son sujet arrive.",
);
const READ: Text = Text("Read {}", "Lire {}");
const NIGHTS: Text = Text("Nights", "Nuits");
const NIGHTS_HINT: Text = Text(
    "What it did alone with its files, the last seven nights.",
    "Ce qu'il a fait seul de ses fichiers, les sept dernières nuits.",
);
const NO_NIGHT: Text = Text("No night yet.", "Aucune nuit pour l'instant.");
const TIDY: Text = Text("Tidy now", "Ranger maintenant");
const UNDONE: Text = Text("undone", "annulée");
const UNCHANGED: Text = Text("Nothing to tidy", "Rien à ranger");

/// The notebooks that were opened, each with how it was when its text was asked.
#[derive(Default)]
pub struct Shelf(HashMap<String, (Time, Mark)>);

impl Shelf {
    /// What is in one of them, once it is open. It is asked again when it was written since.
    fn read(&mut self, form: &mut Form, who: Who, notebook: &Notebook) {
        let (facts, theme) = (&form.view.store.facts, form.view.set.theme);
        let asked = self.0.get(&notebook.name).filter(|(at, _)| *at == notebook.updated_at).map(|(_, mark)| *mark);
        let mark = asked.unwrap_or_else(|| {
            let mark = Mark::next();
            self.0.insert(notebook.name.clone(), (notebook.updated_at, mark));
            form.orders.push(Order::learn_to::<Read>(mark, ReadParams { who, name: notebook.name.clone() }));
            mark
        });
        match facts.to::<Read>(mark) {
            None => form.wait(),
            Some(Err(problem)) => form.note(problem, theme.danger),
            Some(Ok(read)) => form.note(&read.text, theme.foreground),
        }
    }
}

pub fn show(form: &mut Form, here: &Here, texts: &mut Shelf) {
    let (words, facts, theme) = (form.view.set.words, &form.view.store.facts, form.view.set.theme);
    form.card(words.say(FILES), |form| match facts.of::<GetBrain>() {
        None => form.wait(),
        Some(Err(problem)) => form.note(problem, theme.danger),
        Some(Ok(brain)) => files(form, here, brain),
    });
    let who = Who { agent_id: Some(here.profile.id), thread_id: None };
    form.card(words.say(OPEN_LIST), |form| open(form, who));
    if let Some(shelf) = facts.known::<List>().filter(|shelf| !shelf.notebooks.is_empty()) {
        form.about(words.say(NOTEBOOKS_HINT));
        form.card(words.say(NOTEBOOKS), |form| {
            for notebook in &shelf.notebooks {
                let size = words.either(
                    format!("{} characters", notebook.characters),
                    format!("{} caractères", notebook.characters),
                );
                form.part(("notebook", &notebook.name), true, |form| {
                    form.told(&notebook.name, &notebook.path, &format!("{} · {size}", notebook.about), 0.0);
                    if form.unfold_as("its text", &words.fill(READ, &notebook.name)) {
                        texts.read(form, who, notebook);
                    }
                });
            }
        });
    }
    form.card(words.say(NIGHTS), |form| nights(form, here, who));
}

fn files(form: &mut Form, here: &Here, brain: &Brain) {
    let words = form.view.set.words;
    form.note(&format!("{} {}", words.say(FILES_HINT), brain.path), form.view.set.theme.muted);
    let memory = form.prose(words.say(MEMORY), words.say(MEMORY_HINT), &brain.memory, "");
    let mut ways = None;
    form.part("ways", true, |form| {
        form.lock(builtin::lock(words, here.profile));
        ways = form.prose(words.say(WAYS), words.say(WAYS_HINT), &brain.instructions, "");
    });
    if ways.is_some() || memory.is_some() {
        form.orders.push(Order::change::<SaveBrain>(SaveBrainParams {
            agent_id: here.profile.id,
            expected_revision: brain.revision.clone(),
            instructions: ways.unwrap_or_else(|| brain.instructions.clone()),
            memory: memory.unwrap_or_else(|| brain.memory.clone()),
        }));
    }
}

fn open(form: &mut Form, who: Who) {
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    form.note(words.say(OPEN_HINT), theme.muted);
    match form.view.store.facts.of::<ListItems>() {
        None => form.wait(),
        Some(Err(problem)) => form.note(problem, theme.danger),
        Some(Ok(items)) => items.items.iter().for_each(|item| form.part(&item.id, true, |form| one(form, who, item))),
    }
    let look = Field { wide: 380.0, ..Field::default() };
    if let Some(text) = form.field(words.say(ADD), "", "", look).filter(|text| !text.trim().is_empty()) {
        let params = AddItemParams { who, text, waits: None, due: None, blocked_by: None, see: None };
        form.orders.push(Order::change::<AddItem>(params));
    }
}

/// One of them: its words, who has it, and what ends it.
fn one(form: &mut Form, who: Who, item: &Item) {
    let words = form.view.set.words;
    let waits = match item.state {
        ItemState::Doing => None,
        ItemState::WaitsUser => Some(words.say(WAITS_YOU).to_string()),
        ItemState::WaitsOther => Some(words.say(WAITS_OTHER).to_string()),
    };
    let due = item.due.as_ref().map(|due| words.fill(DUE, due));
    let under = [waits, due, item.blocked_by.clone()].into_iter().flatten().collect::<Vec<_>>().join(", ");
    if form.does(&item.text, &under, words.say(DONE)) {
        form.orders.push(Order::change::<CloseItem>(CloseItemParams { who, id: item.id.clone(), reason: None }));
    }
    let edited = form.prose("", "", &item.text, "");
    if let Some(text) = edited.filter(|text| !text.trim().is_empty()) {
        let same = UpdateItemParams {
            who,
            id: item.id.clone(),
            text: Some(text),
            waits: None,
            due: None,
            blocked_by: None,
            see: None,
        };
        form.orders.push(Order::change::<UpdateItem>(same));
    }
}

fn nights(form: &mut Form, here: &Here, who: Who) {
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    form.note(words.say(NIGHTS_HINT), theme.muted);
    match form.view.store.facts.of::<ListTidies>() {
        None => form.wait(),
        Some(Err(problem)) => form.note(problem, theme.danger),
        Some(Ok(tidies)) => {
            // The last one can be taken back; one before it only while nothing was written on it since, as the core says.
            for note in tidies.notes.iter().rev() {
                form.part(note.at.0, true, |form| night(form, who, note));
            }
            if tidies.running {
                return form.wait();
            }
            let none = if tidies.notes.is_empty() { words.say(NO_NIGHT) } else { "" };
            if form.button(none, "", words.say(TIDY), Look::Outline) {
                form.orders.push(Order::change::<Tidy>(MochiParams { agent_id: here.profile.id }));
            }
        }
    }
}

fn night(form: &mut Form, who: Who, note: &TidyNote) {
    let words = form.view.set.words;
    let when = words.moment(note.at);
    let said = match note.status {
        TidyStatus::Unchanged if note.note.is_empty() => words.say(UNCHANGED),
        TidyStatus::Unchanged | TidyStatus::Done | TidyStatus::Error => &note.note,
    };
    if note.undone_at.is_some() {
        form.told(&format!("{when}, {}", words.say(UNDONE)), "", said, 0.0);
    } else if note.status != TidyStatus::Done {
        form.told(&when, "", said, 0.0);
    } else if form.does(&when, &format!("{said}\n{}", note.files.join(", ")), words.say(UNDO)) {
        form.orders.push(Order::change::<UndoTidy>(UndoParams { who, at: Some(note.at), force: None }));
    }
}
