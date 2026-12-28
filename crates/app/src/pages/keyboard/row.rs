//! A command and its keys: one line for each, where it works, and what is asked of the person beside it.

use super::{Hand, put, said};
use crate::{
    app::Order,
    chords::{self, Bound, Place, held},
    form::{Form, TEXT_HEAD},
    sheet::{Look, icon_button, press},
    texts::{CANCEL, Text},
    theme::{Face, RADIUS_SM, TEXT_META, Theme, icon},
};
use api::keybindings::{Reset, ResetParams};
use egui::{Color32, Rect, Role, Sense, Stroke, StrokeKind, WidgetInfo, pos2, vec2};

const RECORD: Text = Text("Press the keys", "Appuyez sur les touches");
const TURN: Text = Text("Hold the keys and turn the wheel", "Tenez les touches et tournez la molette");
const WHEEL_ABOUT: Text = Text(
    "In the desktop app. Wheel up enlarges, wheel down shrinks.",
    "Dans l'appli de bureau. Molette vers le haut pour agrandir, vers le bas pour réduire.",
);
const CHANGE: Text = Text("Change the shortcut", "Changer le raccourci");
const RESET: Text = Text("Back to the default", "Revenir au défaut");
const CLEAR: Text = Text("Remove the shortcut", "Retirer le raccourci");
const ADD: Text = Text("Add another shortcut", "Ajouter un autre raccourci");
const WHERE: Text = Text("Where it works", "Où il fonctionne");
const NONE: Text = Text("Not set", "Non défini");
const CHANGED: Text = Text("changed", "modifié");
const CANCELLED: Text =
    Text("Recording cancelled. The shortcut did not change.", "Enregistrement annulé. Le raccourci n'a pas changé.");
const TAKEN: Text =
    Text("{} already runs \"{command}\". Move it here?", "{} lance déjà « {command} ». Le déplacer ici\u{a0}?");
const MOVE: Text = Text("Move it here", "Le déplacer ici");
const PLACES: [(Option<Place>, Text); 3] = [
    (None, Text("Everywhere", "Partout")),
    (Some(Place::Shell), Text("In a terminal", "Dans un terminal")),
    (Some(Place::Outside), Text("Outside a terminal", "Hors d'un terminal")),
];

const LINE: f32 = 32.0;
/// The air over and under them.
const AIR: f32 = 15.5;
/// The room at the end of a line for what adds one and what puts the first ones back.
const TOOLS: f32 = 60.0;

pub fn show(form: &mut Form, hand: &mut Hand, id: &'static str) {
    let store = form.view.store;
    let Some(own) = store.chords.own(id) else {
        return;
    };
    let listens = hand.listens.as_ref().filter(|(of, _)| of == id).map(|(_, nth)| *nth);
    let lines = own.keys.len().max(listens.map_or(0, |nth| nth + 1)).max(1);
    let rect = form.room(2.0 * AIR + LINE * lines as f32);
    if listens.is_some() {
        if std::mem::take(&mut hand.calls) {
            form.ui.scroll_to_rect(rect, None);
        }
        // A press anywhere else gives the keyboard back.
        let pressed = |input: &egui::InputState| input.pointer.any_pressed().then(|| input.pointer.interact_pos());
        if form.ui.input(pressed).flatten().is_some_and(|at| !rect.contains(at)) {
            hand.listens = None;
        }
    }
    if form.is_near(rect) {
        name(form, id, rect, own.is_custom);
        for nth in 0..lines {
            let middle = rect.top() + AIR + LINE * (nth as f32 + 0.5);
            form.part(nth, true, |form| {
                let mut right = rect.right();
                tools(form, hand, id, (&mut right, middle), nth);
                if listens == Some(nth) {
                    capture(form, hand, id, (&mut right, middle));
                } else {
                    key(form, hand, id, (&mut right, middle), nth);
                }
            });
        }
    }
    notes(form, hand, id);
}

fn name(form: &Form, id: &str, rect: Rect, is_custom: bool) {
    let (set, theme, words) = (form.view.set, form.view.set.theme, form.view.set.words);
    let title = chords::title(words, id).unwrap_or_default();
    let title = set.line(title, Theme::text(Face::Text, TEXT_HEAD, theme.foreground), rect.width() - 330.0);
    let at = pos2(rect.left(), rect.top() + AIR + (LINE - title.size().y) / 2.0);
    let after = pos2(at.x + title.size().x + 8.0, rect.top() + AIR + LINE / 2.0);
    form.read(at, title, theme.foreground);
    if is_custom {
        let tag = set.line(words.say(CHANGED), Theme::text(Face::Text, TEXT_META, theme.subtle), 100.0);
        form.read(after - vec2(0.0, tag.size().y / 2.0), tag, theme.subtle);
    }
}

/// On the first line only, but every line leaves their room.
fn tools(form: &mut Form, hand: &mut Hand, id: &str, (right, middle): (&mut f32, f32), nth: usize) {
    let (set, words) = (form.view.set, form.view.set.words);
    let Some(own) = form.view.store.chords.own(id).filter(|_| nth == 0) else {
        *right -= TOOLS;
        return;
    };
    let listens = hand.listens.as_ref().is_some_and(|(of, _)| of == id);
    let mut at = pos2(*right - 14.0, middle);
    // The wheel has one way to be turned.
    if !own.keys.is_empty() && !listens && id != chords::WHEEL {
        if icon_button(form.ui, set, at, icon::PLUS, 14.0, words.say(ADD), true) {
            hand.start(id, own.keys.len());
        }
        at.x -= 30.0;
    }
    if own.is_custom && icon_button(form.ui, set, at, icon::AGAIN, 14.0, words.say(RESET), true) {
        form.orders.push(Order::tell::<Reset>(ResetParams { command: Some(id.into()) }));
        (hand.left, hand.problem) = (None, None);
    }
    *right -= TOOLS;
}

/// One of its keys, which is changed by a press on it.
fn key(form: &mut Form, hand: &mut Hand, id: &str, (right, middle): (&mut f32, f32), nth: usize) {
    let (set, theme, words) = (form.view.set, form.view.set.theme, form.view.set.words);
    let keys = form.view.store.chords.own(id).map(|own| own.keys.clone()).unwrap_or_default();
    let Some(bound) = keys.get(nth).copied() else {
        let text = set.line(words.say(NONE), Theme::text(Face::Text, TEXT_META, theme.subtle), 200.0);
        let size = vec2(text.size().x + 14.0, 28.0);
        let place = Rect::from_min_size(pos2(*right - size.x, middle - 14.0), size);
        dashes(form, place, theme.border);
        if edits(form, place, id, words.say(NONE)) {
            hand.start(id, 0);
        }
        form.ui.painter().galley(place.center() - text.size() / 2.0, text, theme.subtle);
        return;
    };
    if icon_button(form.ui, set, pos2(*right - 14.0, middle), icon::CLOSE, 14.0, words.say(CLEAR), true) {
        let rest: Vec<_> = keys.iter().enumerate().filter(|(at, _)| *at != nth).map(|(_, key)| *key).collect();
        hand.taken = None;
        form.orders.push(put(&form.view.store.chords, id, &rest));
    }
    *right -= 32.0;
    if !id.starts_with("terminal-") && id != chords::WHEEL {
        let all = PLACES.map(|(place, text)| (place, words.say(text).to_string()));
        if let Some(place) = form.end_pick(right, middle, words.say(WHERE), &all, bound.place) {
            let key = Bound { place, ..bound };
            let mut keys = keys.clone();
            keys[nth] = key;
            hand.propose(form, id, keys, key);
        }
    }
    let parts = bound.chord.parts(words.french);
    let wide = caps_wide(form, &parts) + 12.0;
    let place = Rect::from_min_size(pos2(*right - wide, middle - 14.0), vec2(wide, 28.0));
    if edits(form, place, id, &parts.join("+")) {
        hand.start(id, nth);
    }
    caps(form, pos2(place.left() + 6.0, middle), &parts, theme.foreground);
}

fn edits(form: &Form, place: Rect, id: &str, keys: &str) -> bool {
    let words = form.view.set.words;
    let name = format!("{}, {keys}", chords::title(words, id).unwrap_or_default());
    let pressed = press(form.ui, form.ui.scope_id().with("keys"), place, &name, Look::Bare, form.view.set.theme);
    pressed.on_hover_text(words.say(CHANGE)).clicked()
}

/// The place that listens, with what is held so far.
fn capture(form: &mut Form, hand: &mut Hand, id: &str, (right, middle): (&mut f32, f32)) {
    let (set, theme, words) = (form.view.set, form.view.set.theme, form.view.set.words);
    if form.end(right, middle, (None, words.say(CANCEL)), Look::Bare).clicked() {
        hand.listens = None;
        return;
    }
    let parts = held(form.ui.input(|input| input.modifiers), words.french);
    let wish = words.say(if id == chords::WHEEL { TURN } else { RECORD });
    let text = set.line(wish, Theme::text(Face::Text, TEXT_META, theme.muted), 300.0);
    let wide = if parts.is_empty() { text.size().x } else { caps_wide(form, &parts) + 14.0 } + 20.0;
    let place = Rect::from_min_size(pos2(*right - wide, middle - 14.0), vec2(wide, 28.0));
    dashes(form, place, theme.muted);
    let id = form.ui.scope_id().with("listens");
    let said = form.ui.interact(place, id, Sense::focusable_noninteractive());
    said.widget_info(|| WidgetInfo::labeled(Role::Status, true, wish));
    if !said.has_focus() {
        said.request_focus();
    }
    let all = egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true };
    form.ui.memory_mut(|memory| memory.set_focus_lock_filter(id, all));
    if parts.is_empty() {
        form.ui.painter().galley(place.center() - text.size() / 2.0, text, theme.muted);
    } else {
        let end = caps(form, pos2(place.left() + 10.0, middle), &parts, theme.foreground);
        plus(form, pos2(end, middle));
    }
}

fn dashes(form: &Form, place: Rect, ink: Color32) {
    let place = place.shrink(0.5);
    let edge = [place.left_top(), place.right_top(), place.right_bottom(), place.left_bottom(), place.left_top()];
    form.ui.painter().extend(egui::Shape::dashed_line(&edge, Stroke::new(1.0, ink), 4.0, 3.0));
}

/// What is said and asked under its keys.
fn notes(form: &mut Form, hand: &mut Hand, id: &str) {
    let (theme, words) = (form.view.set.theme, form.view.set.words);
    if hand.left.as_deref() == Some(id) {
        form.remark(words.say(CANCELLED), theme.muted);
    } else if id == chords::WHEEL {
        form.remark(words.say(WHEEL_ABOUT), theme.subtle);
    }
    if let Some((_, problem)) = hand.problem.as_ref().filter(|(of, _)| of == id) {
        form.remark(problem, theme.danger);
    }
    let Some(taken) = hand.taken.as_ref().filter(|taken| taken.id == id) else {
        return;
    };
    let by = chords::title(words, &taken.by).unwrap_or_default();
    let asked = words.fill(TAKEN, said(words, taken.key.chord)).replace("{command}", &by);
    let rect = form.more(44.0);
    let mut right = rect.right();
    let middle = rect.center().y - 4.0;
    if form.end(&mut right, middle, (None, words.say(CANCEL)), Look::Bare).clicked() {
        hand.taken = None;
    }
    let moves = form.end(&mut right, middle, (None, words.say(MOVE)), Look::Primary).clicked();
    let text = Theme::text(Face::Text, TEXT_META, theme.muted);
    let asked = form.view.set.line(asked, text, right - rect.left() - 8.0);
    form.read(pos2(rect.left(), middle - asked.size().y / 2.0), asked, theme.muted);
    if moves {
        hand.move_here(form);
    }
}

const CAP: f32 = 20.0;
const BETWEEN: f32 = 14.0;

fn cap_wide(form: &Form, part: &str) -> f32 {
    let said = form.view.set.line(part, Theme::text(Face::Text, 12.0, Color32::WHITE), f32::INFINITY);
    (said.size().x + 12.0).max(CAP + 1.0)
}

fn caps_wide(form: &Form, parts: &[&str]) -> f32 {
    parts.iter().map(|part| cap_wide(form, part)).sum::<f32>() + BETWEEN * parts.len().saturating_sub(1) as f32
}

fn plus(form: &Form, left: egui::Pos2) {
    let ink = form.view.set.theme.subtle;
    let plus = form.view.set.line("+", Theme::text(Face::Text, 12.0, ink), f32::INFINITY);
    form.ui.painter().galley(left + vec2((BETWEEN - plus.size().x) / 2.0, -plus.size().y / 2.0), plus, ink);
}

/// Keys as they are on a keyboard, from there on. Gives where they end.
pub fn caps(form: &Form, left: egui::Pos2, parts: &[&str], ink: Color32) -> f32 {
    let (set, theme) = (form.view.set, form.view.set.theme);
    let mut at = left;
    for (nth, part) in parts.iter().enumerate() {
        if nth > 0 {
            plus(form, at);
            at.x += BETWEEN;
        }
        let place = Rect::from_min_size(at - vec2(0.0, CAP / 2.0), vec2(cap_wide(form, part), CAP));
        let painter = form.ui.painter();
        painter.rect(place, RADIUS_SM, theme.surface_2, Theme::hairline(theme.edge), StrokeKind::Inside);
        painter.hline(place.shrink(3.0).x_range(), place.bottom() - 1.5, Theme::hairline(theme.edge));
        let said = set.line(*part, Theme::text(Face::Text, 12.0, ink), f32::INFINITY);
        painter.galley(place.center() - said.size() / 2.0, said, ink);
        at.x = place.right();
    }
    at.x
}
