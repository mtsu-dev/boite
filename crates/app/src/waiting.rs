//! The prompts that wait for a conversation to be free, above its box: each as the message it will be, that a person
//! takes back to change it, puts before another, or drops.

use crate::{
    app::{Order, Reached, View},
    drafts::{Written, failure},
    menu,
    motion::{Arrival, arrive, entered},
    pictures::kept::{Stored, TILE},
    sheet::{Look, press},
    texts::Text,
    theme::{Face, LEADING_READING, RADIUS_LG, RADIUS_MD, RADIUS_SM, TEXT_META, TEXT_READING, Theme, icon, pad},
    web::points::{self, Points},
};
use api::{
    composer::{Named, Queued},
    messages::Kind,
};
use egui::{
    Align2, CornerRadius, Galley, Id, Pos2, Rect, Role, ScrollArea, Sense, Shape, Stroke, StrokeKind, TextFormat, Ui,
    UiBuilder, Vec2, WidgetInfo,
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
/// Of what its machine is not there to take.
const WAITS_FOR: Text = Text("Waiting for {}", "En attente de {}");
const KEPT: Text = Text(
    "Kept on this device and sent in order, once each",
    "Gardés sur cet appareil, envoyés dans l'ordre, une seule fois chacun",
);
const STARTS: Text = Text(
    "Kept on this device: the conversation starts once {} is back",
    "Gardé sur cet appareil : la conversation démarre dès le retour de {}",
);
const SEND_AGAIN: Text = Text("Send again", "Renvoyer");
const A_FILE: Text = Text("Attached file", "Fichier joint");
const PINS: Text = Text("{} design pins", "{} épingles design");

/// The line under a prompt, and the one under them all.
const STATE: f32 = 28.0;
const FOOT: f32 = 32.0;
const GAP: f32 = 8.0;
const ROWS: usize = 3;
/// How wide one is at most by what is below, and how much of the window they all take before they scroll.
const SHARE: f32 = 0.75;
const MOST: f32 = 0.35;
const PAD: Vec2 = vec2(16.0, 12.0);
/// The room of a count with its sign, and of how many more pictures there are.
const COUNT: f32 = 32.0;
const MORE: f32 = 28.0;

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

/// One as it is laid out: its words, and what goes with it.
struct Bubble<'a> {
    item: &'a Queued,
    text: String,
    name: String,
    said: Option<Arc<Galley>>,
    pictures: Vec<&'a Named>,
    written: &'a Written,
    /// How many files are no picture, and how many pins of designs.
    files: usize,
    pins: usize,
    size: Vec2,
}

impl<'a> Bubble<'a> {
    fn of(view: &View, written: &'a Written, item: &'a Queued, width: f32) -> Self {
        let words = view.set.words;
        let references = points::read(&item.more);
        let pins = references.iter().filter(|one| points::is_pin(one)).count();
        let pictures: Vec<_> = item.attachments.iter().filter(|file| file.kind == Kind::Image).collect();
        let files = item.attachments.len() - pictures.len();
        let text = match &*item.text {
            "" if pins > 0 => words.fill(PINS, pins),
            "" => words.say(A_FILE).into(),
            text => text.to_string(),
        };
        // The pictures say it themselves.
        let is_said = !item.text.is_empty() || pictures.is_empty();
        let room = width - PAD.x * 2.0;
        let said = is_said.then(|| clamped(view, &text, pictures.len(), room));
        let mut size = said.as_ref().map_or(Vec2::ZERO, |said| said.size());
        let mut add = |row: Vec2| {
            let gap = if size.y > 0.0 { GAP } else { 0.0 };
            size = vec2(size.x.max(row.x), size.y + gap + row.y);
        };
        if !pictures.is_empty() {
            let shown = shown(pictures.len(), room);
            let more = if shown < pictures.len() { MORE } else { 0.0 };
            add(vec2(shown as f32 * (TILE.x + GAP) - GAP + more, TILE.y));
        }
        if files + pins > 0 {
            add(vec2(COUNT * (usize::from(files > 0) + usize::from(pins > 0)) as f32, 20.0));
        }
        let name = format!("{}: {text}", words.say(CHANGE));
        Self { item, text, name, said, pictures, written, files, pins, size: size + PAD * 2.0 }
    }

    fn draw(&self, ui: &Ui, view: &View, place: Rect, is_free: bool, orders: &mut Vec<Order>) {
        let (set, theme) = (view.set, view.set.theme);
        let pressed = if is_free {
            press(ui, Id::unique(("waits", &self.item.id)), place, &self.name, Look::Drawn, theme)
        } else {
            let told = ui.interact(place, Id::unique(("leaves", &self.item.id)), Sense::hover());
            told.widget_info(|| WidgetInfo::labeled(Role::Label, true, &self.text));
            told
        };
        let edge = if failure(self.item).is_some() { theme.danger } else { theme.accent.gamma_multiply(0.6) };
        dashed(ui, place, if is_free && pressed.hovered() { theme.accent } else { edge });
        let mut at = place.min + PAD;
        if let Some(said) = &self.said {
            ui.painter().galley(at, said.clone(), theme.foreground);
            at.y += said.size().y + GAP;
        }
        if !self.pictures.is_empty() {
            self.pictures(ui, view, at, place.right() - PAD.x, orders);
            at.y += TILE.y + GAP;
        }
        let quiet = |text: String| set.line(text, Theme::text(Face::Text, TEXT_META, theme.muted), f32::INFINITY);
        for (count, mark) in [(self.files, icon::PAPERCLIP), (self.pins, icon::PIN)] {
            if count > 0 {
                let said = quiet(count.to_string());
                let mark = set.icon(mark, 12.0, theme.muted);
                let after = at.x + said.size().x + 4.0;
                ui.painter().galley(pos2(after, at.y + 10.0 - mark.size().y / 2.0), mark, theme.muted);
                ui.painter().galley(pos2(at.x, at.y + 10.0 - said.size().y / 2.0), said, theme.muted);
                at.x += COUNT;
            }
        }
        if is_free && pressed.on_hover_text(set.words.say(CHANGE)).clicked() {
            orders.push(Order::Waiting(Wish::Change(self.item.id.clone())));
        }
    }

    /// Its pictures on a line, and how many more there are.
    fn pictures(&self, ui: &Ui, view: &View, from: Pos2, right: f32, orders: &mut Vec<Order>) {
        let theme = view.set.theme;
        let shown = shown(self.pictures.len(), right - from.x);
        for (nth, file) in self.pictures[..shown].iter().enumerate() {
            let place = Rect::from_min_size(from + vec2(nth as f32 * (TILE.x + GAP), 0.0), TILE);
            let kept = Stored { asset: file.asset_id.clone(), whole: false };
            if let Some(file) = self.written.owes(&file.asset_id) {
                file.paint(ui, place);
            } else if ui.is_rect_visible(place) && kept.paint(ui, place, RADIUS_MD) {
                orders.push(Order::FetchKept(kept));
            }
            ui.painter().rect_stroke(place, RADIUS_MD, Theme::hairline(theme.border), StrokeKind::Inside);
        }
        let hidden = self.pictures.len() - shown;
        if hidden > 0 {
            let format = Theme::text(Face::Text, TEXT_META, theme.muted);
            let said = view.set.line(format!("+{hidden}"), format, f32::INFINITY);
            let at = from + vec2(shown as f32 * (TILE.x + GAP), (TILE.y - said.size().y) / 2.0);
            ui.painter().galley(at, said, theme.muted);
        }
    }
}

/// How many of so many pictures a line has room for, with what is said of the others.
fn shown(count: usize, room: f32) -> usize {
    let fits = |room: f32| ((room + GAP) / (TILE.x + GAP)) as usize;
    if fits(room) >= count { count } else { fits(room - MORE).max(1) }
}

/// Draws them on what is below. Says how much room they take.
pub fn show(ui: &mut Ui, view: &View, written: &Written, below: Rect, orders: &mut Vec<Order>) -> f32 {
    let reached = view.machines.reached(view.seat);
    let open = view.store.open.as_ref().filter(|open| view.shown.thread() == Some(open.thread));
    let waits = written.waits(open, (reached != Reached::Ready).then_some(&*view.store.going));
    // A line that is back in a moment changes nothing of what the core already has.
    let is_kept = reached.is_away() || reached != Reached::Ready && waits.len() > written.queued.len();
    if waits.is_empty() {
        return 0.0;
    }
    let bottom = below.top() - pad::APART;
    let note = foot(ui, view, (written, is_kept), below.with_max_y(bottom), orders);
    let bubbles: Vec<_> =
        waits.into_iter().map(|item| Bubble::of(view, written, item, below.width() * SHARE)).collect();
    let whole = bubbles.iter().map(|bubble| bubble.size.y + STATE + GAP).sum::<f32>();
    // Past its share of the window the list scrolls: the conversation still shows over it.
    let tall = whole.min(ui.ctx().content_rect().height() * MOST);
    let bottom = bottom - note;
    let room = Rect::from_min_max(pos2(below.left(), bottom - tall), pos2(below.right(), bottom));
    ui.scope_builder(UiBuilder::new().max_rect(room).id_salt("waits"), |ui| {
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let mut at = ui.allocate_exact_size(vec2(below.width(), whole), Sense::hover()).0.min;
            for (number, bubble) in bubbles.iter().enumerate() {
                let corner = pos2(below.right() - bubble.size.x, at.y);
                // Nothing can be done with what is on its way to the core, which may be silent for a while.
                let is_heard = number < written.queued.len();
                let is_free = is_heard || !view.store.connected;
                let since = entered(ui.ctx(), Id::unique(("since", &bubble.item.id)));
                arrive((ui.ctx(), ui.layer_id()), Arrival::SAID, since, || {
                    bubble.draw(ui, view, Rect::from_min_size(corner, bubble.size), is_free, orders);
                });
                at.y += bubble.size.y;
                let state = Rect::from_min_size(pos2(below.left(), at.y), vec2(below.width(), STATE));
                if is_free || is_kept {
                    under(ui, view, (bubble.item, is_heard.then_some(number), is_free), state, orders);
                }
                at.y += STATE + GAP;
            }
        });
    });
    below.top() - room.top()
}

/// When they go, and what has them go now, at the end of that place. Says how tall it is.
fn foot(ui: &Ui, view: &View, (written, is_kept): (&Written, bool), within: Rect, orders: &mut Vec<Order>) -> f32 {
    let place = within.with_min_y(within.bottom() - FOOT);
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let failed = written.queued.iter().any(|item| failure(item).is_some());
    let (name, hint, wish) =
        if failed { (SEND_AGAIN, AGAIN_HINT, Wish::Again) } else { (SEND_NOW, NOW_HINT, Wish::Now) };
    let name = (words.say(name), words.say(hint));
    let is_away = !view.store.connected;
    let left = if is_away || written.queued.is_empty() {
        place.right() - 8.0
    } else {
        word(ui, view, place.right_center(), name, || orders.push(Order::Waiting(wish)))
    };
    let said = match () {
        () if failed => words.say(HELD_BACK).into(),
        () if !is_kept => words.say(SENT_AFTER).into(),
        () if view.shown.thread().is_some() => words.say(KEPT).into(),
        () => words.fill(STARTS, view.machines.name(view.seat)),
    };
    // A phone has it on two lines.
    let said = set.text(said, Theme::text(Face::Text, TEXT_META, theme.muted), left - 4.0 - place.left());
    let tall = said.size().y.max(20.0) + 10.0;
    say(ui, Id::unique("waits-foot"), pos2(left - 4.0, place.bottom() - tall / 2.0), said, theme.muted);
    tall
}

/// Words that end at a point.
fn say(ui: &Ui, id: Id, right: Pos2, said: Arc<Galley>, ink: egui::Color32) {
    let place = Align2::RIGHT_CENTER.anchor_size(right, said.size());
    ui.interact(place, id, Sense::hover()).widget_info(|| WidgetInfo::labeled(Role::Label, true, said.text()));
    ui.painter().galley(place.min, said, ink);
}

/// Its words, as large as those of a message that was sent: the first lines of them.
fn clamped(view: &View, text: &str, pictures: usize, width: f32) -> Arc<Galley> {
    let theme = view.set.theme;
    let format =
        TextFormat { line_height: Some(LEADING_READING), ..Theme::text(Face::Text, TEXT_READING, theme.foreground) };
    let named = Points::default().with(pictures);
    let mut job = points::paint(text, &named, &format, theme.accent_text, width);
    job.wrap.max_rows = ROWS;
    view.set.job(job)
}

/// How one stands, and what can be done with it: the buttons are on the right, under its bubble.
/// The core has no place yet for one that waits for it.
fn under(
    ui: &Ui,
    view: &View,
    (item, number, is_free): (&Queued, Option<usize>, bool),
    place: Rect,
    orders: &mut Vec<Order>,
) {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let mut right = place.right() - 13.0;
    let mut small = |mark, name| {
        let id = Id::unique(("waits", &item.id, name));
        let pressed = menu::small(ui, set, id, pos2(right, place.center().y), mark, name).clicked();
        right -= 26.0;
        pressed
    };
    if is_free && small(icon::CLOSE, words.say(DROP)) {
        orders.push(Order::Waiting(Wish::Drop(item.id.clone())));
    }
    if let Some(before) = number.and_then(|number| number.checked_sub(1))
        && small(icon::ARROW_UP, words.say(SOONER))
    {
        orders.push(Order::Waiting(Wish::Before(item.id.clone(), before)));
    }
    let (said, ink) = match failure(item) {
        Some(why) => (words.fill(NOT_SENT, words.kept(why)), theme.danger),
        None if number.is_none() => (words.fill(WAITS_FOR, view.machines.name(view.seat)), theme.muted),
        None => return,
    };
    let said = set.line(said, Theme::text(Face::Text, TEXT_META, ink), place.width() * 0.7);
    say(ui, Id::unique(("waits-state", &item.id)), pos2(right + 9.0, place.center().y), said, ink);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_of_pictures_has_room_for_how_many_more_there_are() {
        assert_eq!(
            [(1, 40.0), (4, 248.0), (4, 247.0), (20, 400.0)].map(|(count, room)| shown(count, room)),
            [1, 4, 3, 5]
        );
    }
}
