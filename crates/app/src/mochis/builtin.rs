//! A mochi that comes with Boite: what of it is not its person's to write, and the way back to how it came.

use super::Here;
use crate::{
    app::Order,
    desk::sure::Sure,
    form::Form,
    menu,
    sheet::{Look, Setter},
    texts::{RESET, Text},
    theme::{Face, TEXT_META, Theme, icon},
    words::Words,
};
use api::mochis::{Builtin, Profile, Reset, ResetParams};
use egui::{Galley, Id, Pos2, Rect, Role, Sense, Ui, WidgetInfo, vec2};
use std::sync::Arc;

const BADGE: Text = Text("Built-in", "Intégré");
const TIP: Text = Text(
    "Boite's own mochi. The group keeps one, which is reset, never archived; a copy the group does not use can be archived.",
    "Le mochi de Boite. Le groupe en garde un, qui se réinitialise et ne s'archive jamais\u{a0}; une copie dont le groupe ne se sert pas peut être archivée.",
);
const LOCKED: Text = Text("Boite's; reset to restore", "Fourni par Boite\u{a0}; réinitialisez pour le rétablir");
const RESET_HINT: Text = Text(
    "Back to how Boite ships it: a new conversation, memory and routines cleared, name, robot, model, effort and settings back to defaults.",
    "Revient à l'état livré par Boite\u{a0}: une nouvelle conversation, mémoire et routines effacées, nom, robot, modèle, effort et réglages par défaut.",
);
const RESET_IT: Text = Text("Reset \"{}\"?", "Réinitialiser «\u{a0}{}\u{a0}»\u{a0}?");
const RESET_BODY: Text = Text(
    "It starts a new conversation and the old one is archived, with the apps of its panel. Its memory and routines are cleared, and its name, robot, model, effort and settings (daily budget, auto memory, subagents) go back to their defaults.",
    "Il commence une nouvelle conversation et l'ancienne est archivée, avec les applications de son panneau. Sa mémoire et ses routines sont effacées, et son nom, son robot, son modèle, son effort et ses réglages (budget quotidien, mémoire automatique, sous-agents) reviennent à leurs valeurs par défaut.",
);

/// Why what it is told cannot be written here.
pub fn lock(words: &Words, profile: &Profile) -> Option<String> {
    profile.builtin.map(|_| words.say(LOCKED).into())
}

/// Asks before everything it learned goes.
fn reset(words: &Words, profile: &Profile, kind: Builtin) -> Order {
    let name = match kind {
        Builtin::Contacts => Text("Operator", "Standardiste"),
    };
    let params = ResetParams { agent_id: profile.id, name: Some(words.say(name).into()), selection: None };
    let title = words.fill(RESET_IT, &profile.own.name);
    Order::Sure(Box::new(Sure::of(title, words.say(RESET_BODY).into(), RESET, Order::tell::<Reset>(params))))
}

/// The way back, at the end of what it is.
pub fn row(form: &mut Form, here: &Here) {
    let words = form.view.set.words;
    let Some(kind) = here.profile.builtin else { return };
    if form.button(words.say(RESET), words.say(RESET_HINT), words.say(RESET), Look::Outline) {
        form.orders.push(reset(words, here.profile, kind));
    }
}

/// The same in its menu, in the place of what has it out of the list. Says whether it comes with Boite.
pub fn item(ui: &mut Ui, set: &Setter, profile: &Profile, orders: &mut Vec<Order>) -> bool {
    let Some(kind) = profile.builtin else { return false };
    if menu::item(ui, set, icon::AGAIN, set.words.say(RESET)) {
        orders.push(reset(set.words, profile, kind));
    }
    true
}

/// How wide what says so is, with the air after it.
pub fn wide(set: &Setter, profile: &Profile) -> f32 {
    profile.builtin.map_or(0.0, |_| width(set) + 8.0)
}

/// How wide it is by itself.
pub fn width(set: &Setter) -> f32 {
    word(set).size().x + 14.0
}

fn word(set: &Setter) -> Arc<Galley> {
    set.line(set.words.say(BADGE), Theme::text(Face::Medium, TEXT_META, set.theme.muted), 120.0)
}

/// Says that it comes with Boite, from `left`.
pub fn badge(ui: &Ui, set: &Setter, profile: &Profile, left: Pos2) {
    if profile.builtin.is_none() {
        return;
    }
    let place = sign(ui, set, left);
    let said = ui.interact(place, Id::unique("built in"), Sense::hover()).on_hover_text(set.words.say(TIP));
    said.widget_info(|| WidgetInfo::labeled(Role::Label, true, set.words.say(BADGE)));
}

/// The word on its ground, which nothing can be done with. Says where it is.
pub fn sign(ui: &Ui, set: &Setter, left: Pos2) -> Rect {
    let text = word(set);
    let place = Rect::from_min_size(left - vec2(0.0, 9.0), vec2(width(set), 18.0));
    ui.painter().rect_filled(place, 9.0, set.theme.active);
    ui.painter().galley(place.center() - text.size() / 2.0, text, set.theme.muted);
    place
}
