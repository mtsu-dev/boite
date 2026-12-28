//! The browser of the agents: the profiles that keep its sign-ins apart, the one that new tabs open in, and what each
//! says it is.

use crate::{
    app::Order,
    facts::Mark,
    form::{self, CONTROL, Field, Form, Sent, button, button_wide, sure_button, sure_wide},
    sheet::Look,
    store::Store,
    texts::{CANCEL, DEFAULT, DELETE, RENAME, SAVE, Text},
    theme::{Face, RADIUS_MD, TEXT_META, Theme},
    web::Deed,
    words::Words,
};
use api::{
    MessageId,
    rules::{ProfileId, ProfileName, UserAgent},
    settings::{BrowserProfile, BrowserUserAgent, Engine, Set, UserAgentMode},
};
use egui::{Id, Rect, StrokeKind, pos2, vec2};
use serde::de::DeserializeOwned;
use serde_json::json;

pub const CARD: Text = Text("Built-in browser", "Navigateur intégré");
const ABOUT: Text = Text(
    "Each profile keeps its own cookies, storage and sign-ins in the built-in browser, and keeps them after a restart. A private tab keeps nothing once the last private tab closes. Engine: the browser agents use in this profile. App window shows smoothly in the panel. Chrome gets through more protected sites, but shows as images in the panel. Sign-ins follow the profile. Chosen here only: an agent can neither change it nor get around it. Without the Windows desktop app, it is always Chrome.",
    "Chaque profil garde ses propres cookies, son stockage et ses connexions dans le navigateur intégré, y compris après un redémarrage. Un onglet privé ne garde rien une fois le dernier onglet privé fermé. Moteur\u{a0}: le navigateur que les agents utilisent dans ce profil. Fenêtre de l'application s'affiche de façon fluide dans le panneau. Chrome passe sur plus de sites protégés, mais s'affiche en images dans le panneau. Les connexions suivent le profil. Choisi ici seulement\u{a0}: un agent ne peut ni le changer ni passer outre. Sans l'application de bureau Windows, c'est toujours Chrome.",
);
const HEADING: Text = Text("Browser profiles", "Profils du navigateur");
const IS_DEFAULT: Text = Text("Opens new tabs", "Ouvre les nouveaux onglets");
const MAKE_DEFAULT: Text = Text("Open new tabs here", "Y ouvrir les nouveaux onglets");
const NEW_NAME: Text = Text("New name for {}", "Nouveau nom pour {}");
const ENGINE: Text = Text("Engine: {}", "Moteur\u{a0}: {}");
const ENGINE_OF: Text = Text("Engine of {}", "Moteur du profil {}");
const APP: Text = Text("App window", "Fenêtre de l'application");
const CHROME: &str = "Chrome";
const AGENT: &str = "User-Agent";
const AGENT_ABOUT: Text = Text(
    "Adds a program marker or replaces the agent browser User-Agent. Empty keeps the browser default. Applies when this profile's agent browser restarts. Client hints still describe the real browser.",
    "Ajoute un marqueur de programme ou remplace le User-Agent du navigateur de l'agent. Vide conserve la valeur du navigateur. S'applique au prochain démarrage du navigateur de ce profil. Les client hints décrivent toujours le vrai navigateur.",
);
const AGENT_OF: Text = Text("Agent User-Agent for {}", "User-Agent de l'agent pour {}");
const SUFFIX: Text = Text("Append suffix", "Ajouter un suffixe");
const REPLACE: Text = Text("Replace entire value", "Remplacer toute la valeur");
const SUFFIX_HINT: Text = Text("Program marker, e.g. MyTool/1.0", "Marqueur du programme, par ex. MonOutil/1.0");
const REPLACE_HINT: Text = Text("Full User-Agent", "User-Agent complet");
const WHOLE: Text = Text(
    "This is a full User-Agent: choose \u{201c}Replace entire value\u{201d}, or leave it empty to keep Chrome's own.",
    "C'est un User-Agent complet\u{a0}: choisissez «\u{a0}Remplacer toute la valeur\u{a0}», ou laissez vide pour garder celui de Chrome.",
);
const BAD_AGENT: Text = Text(
    "Use one line of printable ASCII text, at most 8192 characters.",
    "Utilisez une ligne de texte ASCII imprimable, de 8192 caractères au plus.",
);
const NAME: Text = Text("New profile name", "Nom du nouveau profil");
const NAME_HINT: Text = Text("Work, Personal", "Pro, Perso");
const ADD: Text = Text("Add profile", "Ajouter un profil");
const TOO_LONG: Text = Text(
    "This name has {} characters: a profile name takes at most 40.",
    "Ce nom compte {} caractères\u{a0}: un nom de profil en prend 40 au plus.",
);
const BAD_NAME: Text = Text(
    "Choose a name of 1 to 40 characters that no other profile uses, other than Default or Private.",
    "Choisissez un nom de 1 à 40 caractères qu'aucun autre profil n'utilise, autre que Par défaut, Privé, Default ou Private.",
);
const TOO_MANY: Text = Text("At most 32 browser profiles.", "32 profils de navigateur au plus.");
const ELSEWHERE: Text = Text(
    "Delete this profile in the desktop app on the computer that holds its data.",
    "Supprimez ce profil dans l'application de bureau sur l'ordinateur qui conserve ses données.",
);
const GONE: Text = Text(
    "Its open tabs close, and its cookies, storage and sign-ins are erased from this computer. This cannot be undone.",
    "Ses onglets ouverts se ferment, et ses cookies, son stockage et ses connexions sont effacés de cet ordinateur. Impossible de revenir en arrière.",
);

const MOST: usize = 32;
const LONGEST: usize = 40;
/// The names of the two that are always there, which no other may take.
const TAKEN: [&str; 4] = ["par défaut", "privé", "default", "private"];
/// The profile that tabs had before there were others.
pub const FIRST: &str = "default";

/// What a person has open on the page.
#[derive(Clone, Default)]
struct Hand {
    added: String,
    renames: Option<String>,
    /// The profile whose User-Agent is open, and how what is written there is used.
    agent: Option<(String, UserAgentMode)>,
    /// The list as it was sent last, until the core answers: the next change goes on from it.
    sent: Option<(Mark, Vec<BrowserProfile>)>,
    /// Why the last change was not made.
    problem: Option<String>,
}

pub fn profiles(store: &Store) -> Vec<BrowserProfile> {
    let all = store.settings.get("browserProfiles").cloned().unwrap_or_default();
    serde_json::from_value(all).unwrap_or_default()
}

/// The one that new tabs open in.
pub fn usual(store: &Store) -> &str {
    store.settings.get("browserDefaultProfile").and_then(|id| id.as_str()).unwrap_or(FIRST)
}

fn keep(form: &mut Form, hand: &mut Hand, all: Vec<BrowserProfile>) {
    let mark = Mark::next();
    let params = [("browserProfiles".to_string(), json!(all))].into_iter().collect();
    form.orders.push(Order::learn_to::<Set>(mark, params));
    hand.sent = Some((mark, all));
}

/// Its profiles, once the core said them: one added to a list that is not known would be the only one left.
pub fn card(form: &mut Form) {
    if form.view.store.has_settings() {
        return show(form);
    }
    form.card(form.view.set.words.say(CARD), |form| form.wait());
}

fn show(form: &mut Form) {
    let words = form.view.set.words;
    let id = Id::unique("browser page");
    let mut hand: Hand = form::hand(form.ui.ctx(), form.view.store, id);
    let store = form.view.store;
    if let Some(answer) = hand.sent.as_ref().and_then(|(mark, _)| store.facts.to::<Set>(*mark)) {
        hand.sent = None;
        answer.err().into_iter().for_each(|why| hand.problem = Some(why.into()));
    }
    let all = hand.sent.as_ref().map_or_else(|| profiles(store), |(_, all)| all.clone());
    let chosen = usual(store);
    form.card(words.say(CARD), |form| {
        let rect = form.top(38.0);
        form.about(words.say(ABOUT));
        form.over(rect.with_min_y(rect.top() + 6.0), words.say(HEADING), words.say(HEADING));
        form.part(FIRST, true, |form| one(form, &mut hand, (&all, None), chosen == FIRST));
        for nth in 0..all.len() {
            let is_chosen = all[nth].id.0 == chosen;
            form.part(&all[nth].id.0, true, |form| one(form, &mut hand, (&all, Some(nth)), is_chosen));
        }
        add(form, &mut hand, &all);
        if let Some(problem) = &hand.problem {
            form.note(problem, form.view.set.theme.danger);
        }
    });
    form::keep(form.ui.ctx(), form.view.store, id, hand);
}

/// A profile and what can be done with it. The first one has no place in the list.
fn one(form: &mut Form, hand: &mut Hand, (all, nth): (&[BrowserProfile], Option<usize>), is_chosen: bool) {
    let (set, words, theme) = (form.view.set, form.view.set.words, form.view.set.theme);
    let own = nth.map(|nth| &all[nth]);
    let (id, name) = own.map_or((FIRST, words.say(DEFAULT)), |own| (&*own.id.0, &*own.name.0));
    if hand.renames.as_deref() == Some(id) {
        return rename(form, hand, all, id, name);
    }
    // Each is in a line of its own, near the next one.
    let rect = form.more(CONTROL + 2.0);
    let frame = rect.with_max_y(rect.bottom() - 2.0);
    form.ui.painter().rect_stroke(frame, RADIUS_MD, Theme::hairline(theme.border), StrokeKind::Inside);
    let (rect, middle) = (frame.with_min_x(frame.left() + 10.0), frame.center().y);
    let mut right = frame.right() - 10.0;
    engine(form, hand, all, (nth, name), (&mut right, middle));
    if let Some(own) = own {
        if uses_chrome(form.view.store, own) {
            let sign = if own.user_agent.is_some() { format!("{AGENT} *") } else { AGENT.into() };
            if form.end(&mut right, middle, (None, &sign), Look::Bare).clicked() {
                let mode = own.user_agent.as_ref().map_or(UserAgentMode::Suffix, |agent| agent.mode);
                let is_open = hand.agent.as_ref().is_some_and(|(open, _)| open == id);
                hand.agent = (!is_open).then(|| (id.into(), mode));
            }
        }
        let wide = sure_wide(form.ui, set, (id, words.say(DELETE)));
        let place = Rect::from_min_size(pos2(right - wide, middle - 16.0), vec2(wide, 32.0));
        right = place.left() - 4.0;
        if sure_button(form.ui, set, place, (id, words.say(DELETE))) {
            remove(form, hand, all, (id, is_chosen));
        }
        if form.ui.rect_contains_pointer(place) {
            form.ui
                .interact(place, form.ui.scope_id().with("gone"), egui::Sense::hover())
                .on_hover_text(words.say(GONE));
        }
        if form.end(&mut right, middle, (None, words.say(RENAME)), Look::Bare).clicked() {
            (hand.renames, hand.problem) = (Some(id.into()), None);
            let called = words.fill(NEW_NAME, name);
            form.forget(&called);
            form.take(&called);
        }
    }
    if !is_chosen && form.end(&mut right, middle, (None, words.say(MAKE_DEFAULT)), Look::Bare).clicked() {
        form.orders.push(Order::Set("browserDefaultProfile", id.into()));
    }
    let flag =
        is_chosen.then(|| set.line(words.say(IS_DEFAULT), Theme::text(Face::Text, TEXT_META, theme.subtle), 200.0));
    let room = right - rect.left() - 12.0 - flag.as_ref().map_or(0.0, |flag| flag.size().x + 8.0);
    let said = set.line(name, Theme::text(Face::Text, TEXT_META, theme.foreground), room);
    let after = rect.left() + said.size().x + 8.0;
    form.read(pos2(rect.left(), middle - said.size().y / 2.0), said, theme.foreground);
    if let Some(flag) = flag {
        form.read(pos2(after, middle - flag.size().y / 2.0), flag, theme.subtle);
    }
    if let (Some(nth), Some((_, mode))) = (nth, hand.agent.clone().filter(|(open, _)| open == id)) {
        agent(form, hand, all, (nth, mode));
    }
}

/// Only the desktop app of Windows has a browser of its own.
fn has_app(store: &Store) -> bool {
    store.os == "windows"
}

fn uses_chrome(store: &Store, own: &BrowserProfile) -> bool {
    let first = if own.user_agent.is_some() { Engine::Chrome } else { Engine::App };
    !has_app(store) || own.engine.unwrap_or(first) == Engine::Chrome
}

/// The browser that agents use in it, where there is a choice.
fn engine(
    form: &mut Form,
    hand: &mut Hand,
    all: &[BrowserProfile],
    (nth, name): (Option<usize>, &str),
    (right, middle): (&mut f32, f32),
) {
    let (words, store) = (form.view.set.words, form.view.store);
    if !has_app(store) {
        let ink = form.view.set.theme.muted;
        return form.end_words(right, middle, (None, &words.fill(ENGINE, CHROME)), ink);
    }
    let is_chrome = match nth {
        Some(nth) => uses_chrome(store, &all[nth]),
        None => store.settings.get("browserBuiltinProfiles").is_some_and(|own| own["default"]["engine"] == "chrome"),
    };
    let ways = [(Engine::App, words.say(APP)), (Engine::Chrome, CHROME)].map(|(way, name)| (way, name.to_string()));
    let now = if is_chrome { Engine::Chrome } else { Engine::App };
    if let Some(engine) = form.end_pick(right, middle, &words.fill(ENGINE_OF, name), &ways, now) {
        if let Some(nth) = nth {
            let mut all = all.to_vec();
            all[nth].engine = Some(engine);
            keep(form, hand, all);
        } else {
            form.orders.push(Order::Set("browserBuiltinProfiles", json!({ "default": { "engine": engine } })));
        }
    }
}

/// What was written, when the core would take it.
fn read<T: DeserializeOwned>(text: &str) -> Option<T> {
    serde_json::from_value(text.into()).ok()
}

/// The name a profile may take, or why not.
fn name(words: &Words, all: &[BrowserProfile], text: &str, own: Option<&str>) -> Result<ProfileName, String> {
    let text = text.trim();
    let count = text.chars().count();
    if count > LONGEST {
        return Err(words.fill(TOO_LONG, count));
    }
    let same = |other: &str| other.to_lowercase() == text.to_lowercase();
    let is_taken =
        TAKEN.iter().any(|name| same(name)) || all.iter().any(|one| Some(&*one.id.0) != own && same(&one.name.0));
    read(text).filter(|_| !is_taken).ok_or_else(|| words.say(BAD_NAME).into())
}

fn rename(form: &mut Form, hand: &mut Hand, all: &[BrowserProfile], id: &str, now: &str) {
    let words = form.view.set.words;
    let called = words.fill(NEW_NAME, now);
    let rect = form.line(&called, "", 480.0);
    let (mut right, middle) = (rect.right(), rect.center().y);
    let saves = form.end(&mut right, middle, (None, words.say(SAVE)), Look::Outline).clicked();
    let leaves = form.end(&mut right, middle, (None, words.say(CANCEL)), Look::Bare).clicked()
        || form.ui.input(|input| input.key_pressed(egui::Key::Escape));
    let place = rect.with_max_x(right - 4.0).shrink2(vec2(0.0, (rect.height() - CONTROL) / 2.0));
    let mut done = leaves;
    match form.sends_at(place, &called, now, Field::default(), saves) {
        Sent::Goes(text) => match name(words, all, &text, Some(id)) {
            Ok(name) => {
                let mut all = all.to_vec();
                all.iter_mut().filter(|one| one.id.0 == id).for_each(|one| one.name = name.clone());
                keep(form, hand, all);
                done = true;
            }
            Err(problem) => hand.problem = Some(problem),
        },
        Sent::Same | Sent::Taken => done = true,
        Sent::Nothing => {}
    }
    if done {
        form.forget(&called);
        (hand.renames, hand.problem) = (None, None);
    }
}

/// The core erases what a profile kept once the list forgets it, where it runs the browser itself. The pages of this
/// window kept something of their own.
fn remove(form: &mut Form, hand: &mut Hand, all: &[BrowserProfile], (id, is_chosen): (&str, bool)) {
    let store = form.view.store;
    if store.afar && store.os != "linux" {
        hand.problem = Some(form.view.set.words.say(ELSEWHERE).into());
        return;
    }
    hand.problem = None;
    if is_chosen {
        form.orders.push(Order::Set("browserDefaultProfile", FIRST.into()));
    }
    let left: Vec<_> = all.iter().filter(|one| one.id.0 != id).cloned().collect();
    keep(form, hand, left);
    form.orders.push(Deed::Erase.to(id));
}

/// What the browser of the agents says it is in a profile.
fn agent(form: &mut Form, hand: &mut Hand, all: &[BrowserProfile], (nth, mode): (usize, UserAgentMode)) {
    let (words, own) = (form.view.set.words, &all[nth]);
    let now = own.user_agent.as_ref().map(|agent| agent.value.0.clone()).unwrap_or_default();
    let ways = [(UserAgentMode::Suffix, SUFFIX), (UserAgentMode::Replace, REPLACE)];
    let ways = ways.map(|(way, name)| (way, words.say(name).to_string()));
    form.about(words.say(AGENT_ABOUT));
    let changed = form.pick(AGENT, "", &ways, mode);
    let mode = changed.unwrap_or(mode);
    hand.agent = Some((own.id.0.clone(), mode));
    let hint = words.say(if mode == UserAgentMode::Suffix { SUFFIX_HINT } else { REPLACE_HINT });
    let called = words.fill(AGENT_OF, &own.name.0);
    let sent = form.sends(&called, "", &now, Field { wide: 380.0, hint, ..Field::default() }, words.say(SAVE));
    // Said as it is written: a whole one after the browser's own would send that one twice.
    let text = form.held(&called).unwrap_or(&now).trim();
    let is_whole = mode == UserAgentMode::Suffix && text.to_lowercase().starts_with("mozilla/");
    // Another use of the one that is kept is a change by itself. One that is being written waits for its button.
    let used_anew = changed.is_some() && !now.is_empty() && text == now;
    if is_whole {
        return form.remark(words.say(WHOLE), form.view.set.theme.danger);
    }
    let Some(text) = sent.or_else(|| used_anew.then_some(now)) else { return };
    let Some(value) = read::<UserAgent>(&text) else {
        hand.problem = Some(words.say(BAD_AGENT).into());
        return;
    };
    let mut all = all.to_vec();
    all[nth].user_agent = (!value.0.is_empty()).then_some(BrowserUserAgent { mode, value });
    hand.problem = None;
    form.forget(&called);
    keep(form, hand, all);
}

fn add(form: &mut Form, hand: &mut Hand, all: &[BrowserProfile]) {
    let words = form.view.set.words;
    let entered = form.has(words.say(NAME)) && form.ui.input(|input| input.key_pressed(egui::Key::Enter));
    let rect = form.more(CONTROL + 24.0);
    let place = Rect::from_center_size(rect.center(), vec2(rect.width(), CONTROL));
    let (field, press) = place.split_left_right_at_x(place.right() - button_wide(form.view.set, words.say(ADD)));
    let look = Field { hint: words.say(NAME_HINT), ..Field::default() };
    let written = form.write(field.with_max_x(field.right() - 8.0), words.say(NAME), &hand.added, look);
    if let Some(now) = written.or_else(|| form.held(words.say(NAME)).map(Into::into)) {
        hand.added = now;
    }
    let count = hand.added.trim().chars().count();
    if count > LONGEST {
        form.remark(&words.fill(TOO_LONG, count), form.view.set.theme.danger);
    }
    form.part("add", (1..=LONGEST).contains(&count), |form| {
        let pressed = button(form.ui, form.view.set, press, ("", words.say(ADD)), Look::Outline);
        if !pressed && !(entered && form.ui.is_enabled()) {
            return;
        }
        // Its folder is named for good, so never after a name that could come back.
        let id: String =
            MessageId::new().to_string().chars().filter(char::is_ascii_alphanumeric).rev().take(12).collect();
        let id = read::<ProfileId>(&format!("p-{}", id.to_lowercase()));
        match (name(words, all, &hand.added, None), id) {
            (Ok(_), _) if all.len() >= MOST => hand.problem = Some(words.say(TOO_MANY).into()),
            (Ok(name), Some(id)) => {
                let new = BrowserProfile { id, name, engine: None, user_agent: None };
                keep(form, hand, [all, &[new]].concat());
                (hand.added, hand.problem) = (String::new(), None);
                // What is being written of another profile stays.
                form.forget(words.say(NAME));
            }
            (Err(problem), _) => hand.problem = Some(problem),
            (_, None) => hand.problem = Some(words.say(BAD_NAME).into()),
        }
    });
}
