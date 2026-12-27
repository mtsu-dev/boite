//! The prompts that wait for a conversation to be free, above its box: each as the message it will be, that a person
//! takes back to change it, puts before another, or drops.

use crate::{
    app::{Order, View},
    drafts::{Written, failure},
    menu,
    sheet::{Look, press},
    texts::Text,
    theme::{Face, RADIUS_LG, RADIUS_SM, TEXT_BODY, TEXT_META, Theme, icon},
    web::points,
};
use egui::{
    CornerRadius, Galley, Id, Pos2, Rect, Shape, Stroke, Ui,
    epaint::{RoundedRect, tessellator::path::rounded_rectangle},
    pos2, vec2,
};
use std::sync::Arc;

const NOT_SENT: Text = Text("Not sent: {}", "Non envoyé : {}");
const CHANGE: Text = Text("Edit this waiting message", "Modifier ce message en attente");
const DROP: Text = Text("Delete this pending message", "Supprimer ce message en attente");
const SOONER: Text = Text("Send it earlier", "L'envoyer plus tôt");
const SENT_AFTER: Text =
    Text("Sent after the next tool, or when the turn ends", "Envoyé après le prochain outil, ou à la fin du tour");
const HELD_BACK: Text = Text("Held after a refused send", "Retenu après un envoi refusé");
const SEND_NOW: Text = Text("Send now", "Envoyer maintenant");
const NOW_HINT: Text = Text(
    "Stops the current turn and sends pending messages. Enter in the empty composer does the same.",
    "Arrête le tour en cours et envoie les messages en attente. Entrée dans le champ vide fait de même.",
);
const AGAIN_HINT: Text = Text(
    "Sends all pending messages together again. Enter in the empty composer does the same.",
    "Renvoie tous les messages en attente ensemble. Entrée dans le champ vide fait de même.",
);
const SEND_AGAIN: Text = Text("Send again", "Renvoyer");
const A_FILE: Text = Text("Attached file", "Fichier joint");
const PINS: Text = Text("{} design pins", "{} épingles design");

/// The line under a prompt, and the one under them all.
const STATE: f32 = 26.0;
const FOOT: f32 = 30.0;
const GAP: f32 = 6.0;
const ROWS: usize = 3;

/// What a person wants of one that waits.
#[derive(Clone, Debug)]
pub enum Wish {
    /// Back in the box.
    Change(String),
    Before(String, usize),
    Drop(String),
    /// Try again those that were refused.
    Again,
    /// Stop what runs, and send them.
    Now,
}

/// Draws them on what is below. Says how much room they take.
pub fn show(ui: &Ui, view: &View, written: &Written, below: Rect, orders: &mut Vec<Order>) -> f32 {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    if written.queued.is_empty() {
        return 0.0;
    }
    let mut bottom = below.top() - 8.0;
    let failed = written.queued.iter().any(|item| failure(item).is_some());
    let (name, hint, wish) =
        if failed { (SEND_AGAIN, AGAIN_HINT, Wish::Again) } else { (SEND_NOW, NOW_HINT, Wish::Now) };
    let name = (words.say(name), words.say(hint));
    let left = word(ui, view, pos2(below.right(), bottom - FOOT / 2.0), name, || orders.push(Order::Waiting(wish)));
    let said = if failed { words.say(HELD_BACK) } else { words.say(SENT_AFTER) };
    let said = set.line(said, Theme::text(Face::Text, TEXT_META, theme.muted), below.width());
    ui.painter().galley(pos2(left - 4.0 - said.size().x, bottom - FOOT / 2.0 - said.size().y / 2.0), said, theme.muted);
    bottom -= FOOT;
    for (number, item) in written.queued.iter().enumerate().rev() {
        let pins = points::read(&item.more).iter().filter(|one| points::is_pin(one)).count();
        let text = match &*item.text {
            "" if pins > 0 => &words.fill(PINS, pins),
            "" => words.say(A_FILE),
            text => text,
        };
        let said = clamped(view, text, below.width() * 0.75 - 28.0);
        let state = Rect::from_min_max(pos2(below.left(), bottom - STATE), pos2(below.right(), bottom));
        under(ui, view, written, number, state, orders);
        let size = said.size() + vec2(28.0, 20.0);
        let bubble = Rect::from_min_size(pos2(below.right() - size.x, state.top() - size.y), size);
        let name = format!("{}: {text}", words.say(CHANGE));
        let pressed = press(ui, Id::unique(("waits", &item.id)), bubble, &name, Look::Drawn, theme);
        let edge = if failure(item).is_some() { theme.danger } else { theme.accent.gamma_multiply(0.6) };
        dashed(ui, bubble, if pressed.hovered() { theme.accent } else { edge });
        ui.painter().galley(bubble.min + vec2(14.0, 10.0), said, theme.foreground);
        if pressed.on_hover_text(words.say(CHANGE)).clicked() {
            orders.push(Order::Waiting(Wish::Change(item.id.clone())));
        }
        bottom = bubble.top() - GAP;
    }
    below.top() - bottom - GAP
}

fn clamped(view: &View, text: &str, width: f32) -> Arc<Galley> {
    let format = Theme::text(Face::Text, TEXT_BODY, view.set.theme.foreground);
    let mut job = egui::text::LayoutJob::single_section(text.into(), format);
    job.wrap.max_width = width;
    job.wrap.max_rows = ROWS;
    view.set.job(job)
}

/// How one stands, and what can be done with it: the buttons are on the right, under its bubble.
fn under(ui: &Ui, view: &View, written: &Written, number: usize, place: Rect, orders: &mut Vec<Order>) {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let item = &written.queued[number];
    let mut right = place.right() - 13.0;
    let mut small = |mark, name| {
        let id = Id::unique(("waits", &item.id, name));
        let pressed = menu::small(ui, set, id, pos2(right, place.center().y), mark, name).clicked();
        right -= 26.0;
        pressed
    };
    if small(icon::CLOSE, words.say(DROP)) {
        orders.push(Order::Waiting(Wish::Drop(item.id.clone())));
    }
    if number > 0 && small(icon::ARROW_UP, words.say(SOONER)) {
        orders.push(Order::Waiting(Wish::Before(item.id.clone(), number - 1)));
    }
    let (said, ink) = match failure(item) {
        Some(why) => (words.fill(NOT_SENT, words.kept(why)), theme.danger),
        None if item.attachments.is_empty() => return,
        None => (words.files(item.attachments.len()), theme.muted),
    };
    let said = set.line(said, Theme::text(Face::Text, TEXT_META, ink), place.width() * 0.7);
    ui.painter().galley(pos2(right + 9.0 - said.size().x, place.center().y - said.size().y / 2.0), said, ink);
}

/// A button that is only its word, ending at a point. Says where it begins.
fn word(ui: &Ui, view: &View, right: Pos2, (name, hint): (&str, &str), does: impl FnOnce()) -> f32 {
    let theme = view.set.theme;
    let said = view.set.line(name, Theme::text(Face::Medium, TEXT_META, theme.foreground), f32::INFINITY);
    let size = vec2(said.size().x + 16.0, 28.0);
    let place = Rect::from_min_size(pos2(right.x - size.x, right.y - 14.0), size);
    let pressed = press(ui, Id::unique(name), place, name, Look::Bare, theme);
    ui.painter().galley(place.center() - said.size() / 2.0, said, theme.foreground);
    if pressed.on_hover_text(hint).clicked() {
        does();
    }
    place.left()
}

/// The dashes say that it is written and not sent.
fn dashed(ui: &Ui, bubble: Rect, ink: egui::Color32) {
    let mut path = Vec::new();
    let corners = CornerRadius { se: RADIUS_SM, ..CornerRadius::same(RADIUS_LG) };
    rounded_rectangle(&mut path, RoundedRect::new(bubble.shrink(0.5), corners));
    path.extend(path.first().copied());
    ui.painter().extend(Shape::dashed_line(&path, Stroke::new(1.0, ink), 3.0, 3.0));
}
