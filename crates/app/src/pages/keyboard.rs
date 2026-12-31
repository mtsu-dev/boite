//! The page of the keys: what each command answers to, and other keys for it, pressed by the person.

mod groups;
mod refused;
mod row;

use crate::{
    app::Order,
    chords::{self, Bound, Chord, Chords, Reserved},
    form::{Field, Form},
    sheet::Look,
    texts::{CANCEL, COPY_PATH, Text},
    theme::{Face, TEXT_META, Theme, icon},
    words::Words,
    zoom::Zoom,
};
use api::keybindings::{Keybindings, Reset, ResetParams, Set, SetParams};
use egui::{Context, Id};

const SEARCH: Text = Text("Filter commands", "Filtrer les commandes");
const NO_MATCH: Text = Text("No command matches.", "Aucune commande ne correspond.");
const RESET_ALL: Text = Text("Reset all", "Tout réinitialiser");
const RESET_ASK: Text = Text(
    "Put all {} changed shortcuts back on their defaults?",
    "Remettre les {} raccourcis modifiés à leur valeur par défaut\u{a0}?",
);
const RESET_ONE: Text = Text(
    "Put the changed shortcut back on its default?",
    "Remettre le raccourci modifié à sa valeur par défaut\u{a0}?",
);
pub const FILE: Text = Text("Shortcuts file", "Fichier des raccourcis");
const FILE_ABOUT: Text = Text(
    "Command ids to chords such as \"mod+shift+k\", to a list of them, or null to take a key away. In a list, {\"key\": \"mod+shift+k\", \"when\": \"terminal\"} works only in a terminal and \"outside-terminal\" everywhere else. mod is Ctrl here and Cmd on a Mac. Entries you leave out keep their default.",
    "Des identifiants de commande associés à des raccourcis comme \"mod+shift+k\", à une liste de raccourcis, ou null pour retirer une touche. Dans une liste, {\"key\": \"mod+shift+k\", \"when\": \"terminal\"} ne fonctionne que dans un terminal et \"outside-terminal\" partout ailleurs. mod vaut Ctrl ici et Cmd sur un Mac. Les entrées absentes gardent leur valeur par défaut.",
);
const BARE: Text = Text(
    "Hold Ctrl or Alt with the key. A key alone, or with Shift only, is typing.",
    "Tenez Ctrl ou Alt avec la touche. Une touche seule, ou avec Maj seulement, sert à taper du texte.",
);
const QUIT: Text = Text(
    "{} quits the desktop app when held and cannot be changed.",
    "{} quitte l'appli de bureau quand on le maintient et ne peut pas être changé.",
);
const ZOOM: Text = Text(
    "{} sizes the interface in the desktop app and cannot be changed.",
    "{} règle la taille de l'interface dans l'appli de bureau et ne peut pas être changé.",
);
const BARE_WHEEL: Text = Text(
    "Hold Ctrl or Alt while you turn the wheel. The wheel alone, or with Shift only, scrolls.",
    "Tenez Ctrl ou Alt en tournant la molette. La molette seule, ou avec Maj seulement, fait défiler.",
);
const ON_WHEEL: Text = Text(
    "This one runs on the wheel: hold the keys, then turn it.",
    "Celle-ci se lance à la molette\u{a0}: tenez les touches, puis tournez-la.",
);
const UNKNOWN: Text = Text("Boite does not know this key.", "Boite ne connaît pas cette touche.");
const HAS: Text = Text("This command already has {}.", "Cette commande a déjà {}.");

/// What the person does with the keys, until the core has them.
#[derive(Clone, Default)]
struct Hand {
    sought: String,
    /// The command that listens, and which of its keys is replaced: one more, past the last.
    listens: Option<(String, usize)>,
    /// The line that listens comes into view.
    calls: bool,
    /// Keys that another command has, until the person says whose they are.
    taken: Option<Taken>,
    /// What is wrong with what was pressed, and for which command.
    problem: Option<(String, String)>,
    /// The command whose keys stayed as they were.
    left: Option<String>,
    /// Whether all of them go back is asked once more.
    asks: bool,
}

#[derive(Clone)]
struct Taken {
    id: String,
    keys: Vec<Bound>,
    key: Bound,
    by: String,
}

fn place() -> Id {
    Id::unique("the keys")
}

/// Whether a line listens for keys, which then do nothing else: with whether it waits for the wheel.
pub fn listens(ctx: &Context) -> Option<bool> {
    let hand = ctx.data(|data| data.get_temp::<Hand>(place()))?;
    hand.listens.map(|(id, _)| id == chords::WHEEL)
}

pub fn show(form: &mut Form) {
    let answer = form.view.store.facts.of::<api::keybindings::Get>();
    let mut hand = form.ui.data(|data| data.get_temp::<Hand>(place())).unwrap_or_default();
    hand.listen(form);
    let chosen = match answer {
        None => return form.card("", |form| form.wait()),
        Some(Err(reason)) => return form.card("", |form| form.note(reason, form.view.set.theme.danger)),
        Some(Ok(chosen)) => chosen,
    };
    bar(form, &mut hand, chosen.bindings.len());
    refused::show(form, &mut hand, chosen);
    let mut found = false;
    for (name, commands) in groups::ALL {
        let commands: Vec<_> = commands.iter().copied().filter(|id| hand.finds(form, id)).collect();
        if commands.is_empty() {
            continue;
        }
        found = true;
        form.card(form.view.set.words.say(name), |form| {
            for id in commands {
                form.part(id, true, |form| row::show(form, &mut hand, id));
            }
        });
    }
    if !found {
        form.card("", |form| form.note(form.view.set.words.say(NO_MATCH), form.view.set.theme.muted));
    }
    file(form, chosen);
    form.ui.data_mut(|data| data.insert_temp(place(), hand));
}

/// The filter, and what puts all of them back: it is asked once more in the place of the filter.
fn bar(form: &mut Form, hand: &mut Hand, changed: usize) {
    let (set, words) = (form.view.set, form.view.set.words);
    form.ui.add_space(16.0);
    let place = form.ui.allocate_exact_size(egui::vec2(form.ui.available_width(), 34.0), egui::Sense::hover()).0;
    form.ui.add_space(34.0);
    let (mut right, middle) = (place.right(), place.center().y);
    hand.asks &= changed > 0;
    if hand.asks {
        if form.end(&mut right, middle, (None, words.say(CANCEL)), Look::Bare).clicked() {
            hand.asks = false;
        }
        if form.end(&mut right, middle, (None, words.say(RESET_ALL)), Look::Primary).clicked() {
            form.orders.push(Order::tell::<Reset>(ResetParams::default()));
            *hand = Hand { sought: std::mem::take(&mut hand.sought), ..Hand::default() };
        }
        let said = if changed == 1 { words.say(RESET_ONE).into() } else { words.fill(RESET_ASK, changed) };
        let said = set.line(said, Theme::text(Face::Text, TEXT_META, set.theme.muted), right - place.left() - 12.0);
        form.read(place.left_center() - egui::vec2(0.0, said.size().y / 2.0), said, set.theme.muted);
        return;
    }
    if changed > 0 && form.end(&mut right, middle, (Some(icon::AGAIN), words.say(RESET_ALL)), Look::Bare).clicked() {
        hand.asks = true;
        hand.left = None;
    }
    let field = Field { hint: words.say(SEARCH), sign: Some(icon::SEARCH), ..Field::default() };
    let room = if changed > 0 { place.with_max_x(right - 4.0) } else { place };
    if let Some(sought) = form.write(room, words.say(SEARCH), &hand.sought, field) {
        hand.sought = sought;
    } else if let Some(sought) = form.held(words.say(SEARCH)) {
        hand.sought = sought.into();
    }
}

fn file(form: &mut Form, chosen: &Keybindings) {
    let words = form.view.set.words;
    form.about(words.say(FILE_ABOUT));
    form.card(words.say(FILE), |form| {
        if form.button(&chosen.path, "", words.say(COPY_PATH), Look::Outline) {
            form.orders.push(Order::Copy(chosen.path.clone()));
        }
    });
}

/// What a text is without its accents and its capitals.
fn plain(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|letter| match letter {
            'à' | 'â' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' => 'o',
            'ù' | 'û' => 'u',
            'ç' => 'c',
            letter => letter,
        })
        .collect()
}

impl Hand {
    /// By its name, by the one the file has, or by its keys.
    fn finds(&self, form: &Form, id: &str) -> bool {
        let sought = plain(self.sought.trim());
        if sought.is_empty() {
            return true;
        }
        let words = form.view.set.words;
        let keys = form.view.store.chords.own(id).into_iter().flat_map(|own| &own.keys);
        let mut keys = keys.map(|key| plain(&key.chord.parts(words.french).join("+")));
        id.contains(&sought)
            || plain(&chords::title(words, id).unwrap_or_default()).contains(&sought)
            || keys.any(|keys| keys.contains(&sought))
    }

    fn start(&mut self, id: &str, nth: usize) {
        *self = Self {
            sought: std::mem::take(&mut self.sought),
            listens: Some((id.into(), nth)),
            calls: true,
            ..Self::default()
        };
    }

    /// Takes what was pressed, before anything else has it.
    fn listen(&mut self, form: &mut Form) {
        let Some((id, nth)) = self.listens.clone() else {
            return;
        };
        let (words, focused) = (form.view.set.words, form.ui.input(|input| input.focused));
        if !focused {
            self.listens = None;
            return;
        }
        let heard = form.ui.input_mut(|input| {
            let held = input.modifiers;
            let is_first = |event: &&egui::Event| !matches!(event, egui::Event::Key { repeat: true, .. });
            let heard = input.events.iter().filter(is_first).find_map(|event| Chord::heard(event, held));
            input.events.retain(|event| Chord::heard(event, held).is_none() && !matches!(event, egui::Event::Text(_)));
            heard
        });
        let turned = form.ui.ctx().with_plugin(Zoom::recorded).flatten().map(Chord::wheel);
        let Some(chord) = heard.or(turned) else {
            return;
        };
        if chord.is_escape() {
            self.listens = None;
            (self.problem, self.left) = (None, Some(id));
            return;
        }
        if let Some(problem) = wrong(words, &id, chord) {
            self.problem = Some((id, problem));
            return;
        }
        self.listens = None;
        let own = form.view.store.chords.own(&id);
        let mut keys = own.map(|own| own.keys.clone()).unwrap_or_default();
        let place = keys.get(nth).and_then(|key| key.place);
        let key = Bound { chord, place };
        if nth < keys.len() {
            keys[nth] = key
        } else {
            keys.push(key)
        }
        self.propose(form, &id, keys, key);
    }

    /// Gives a command these keys, one of which is new, unless another command has that one.
    fn propose(&mut self, form: &mut Form, id: &str, keys: Vec<Bound>, key: Bound) {
        (self.problem, self.left) = (None, None);
        let words = form.view.set.words;
        if keys.iter().filter(|one| **one == key).count() > 1 {
            self.problem = Some((id.into(), words.fill(HAS, said(words, key.chord))));
            return;
        }
        match form.view.store.chords.holder(id, key) {
            Some(by) => self.taken = Some(Taken { id: id.into(), keys, key, by: by.into() }),
            None => form.orders.push(put(&form.view.store.chords, id, &keys)),
        }
    }

    /// The command that had the keys loses them, and only them.
    fn move_here(&mut self, form: &mut Form) {
        let Some(Taken { id, keys, key, by }) = self.taken.take() else {
            return;
        };
        let own = form.view.store.chords.own(&by);
        let rest: Vec<_> = own.into_iter().flat_map(|own| own.keys.iter().copied()).collect();
        let rest: Vec<_> = rest.into_iter().filter(|held| !chords::meet((&id, key), (&by, *held))).collect();
        let chords = &form.view.store.chords;
        form.orders.extend([put(chords, &by, &rest), put(chords, &id, &keys)]);
    }
}

/// Has the core write the keys of a command, or take it out of the file when they are those it has at first.
fn put(chords: &Chords, id: &str, keys: &[Bound]) -> Order {
    let command = id.to_string();
    let unread = chords.own(id).map_or(&[][..], |own| &own.unread);
    match chords::entry(id, keys, unread) {
        Some(chord) => Order::tell::<Set>(SetParams { command, chord }),
        None => Order::tell::<Reset>(ResetParams { command: Some(command) }),
    }
}

/// How keys are written in a sentence.
fn said(words: &Words, chord: Chord) -> String {
    chord.parts(words.french).join("+")
}

/// Why a command cannot have these keys, whoever has them.
fn wrong(words: &Words, id: &str, chord: Chord) -> Option<String> {
    let keys = || said(words, chord);
    match chord.reserved() {
        _ if id == chords::WHEEL => match chord.turned() {
            None => Some(words.say(ON_WHEEL).into()),
            Some(_) => (!chord.is_free()).then(|| chords::here(words.say(BARE_WHEEL))),
        },
        Some(Reserved::Quit) => Some(words.fill(QUIT, keys())),
        Some(Reserved::Zoom) => Some(words.fill(ZOOM, keys())),
        None if !chord.is_free() => Some(chords::here(words.say(BARE))),
        None => chord.written().is_none().then(|| words.say(UNKNOWN).into()),
    }
}
