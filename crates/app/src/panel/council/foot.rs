//! Under a room: where the council stands, and the field where a person writes to all of its members, or to the one they
//! name with `@`.

use super::{CLOSE, SEND as SENDS, Said, at, flip, is_sitting};
use crate::{
    app::{Order, View},
    panel::page::field_id,
    sheet::{Look, Setter, icon_button, part, press, spinner},
    texts::{FAILED, SEND, STARTING, Text},
    theme::{Face, RADIUS_LG, RADIUS_MD, RADIUS_SM, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::council::{Council, Member, Status};
use egui::{
    Color32, Event, FontId, Frame, Galley, Id, Key, KeyboardShortcut, Margin, Modifiers, Rect, RichText, Role,
    ScrollArea, Sense, StrokeKind, TextBuffer, TextEdit, Ui, UiBuilder, WidgetInfo, pos2,
    text::{CCursor, CCursorRange},
    text_edit::TextEditState,
    vec2,
};
use std::sync::Arc;

const PLACEHOLDER: Text = Text("Write to the salon · @ to address one AI", "Écrire au salon · @ pour viser une IA");
const ADDRESS: Text = Text("Address one AI", "Viser une IA");
const READS_ALL: Text = Text("Every AI reads it next round.", "Chaque IA le lira au prochain tour.");
const READS_ONE: Text = Text("Only {} reads it, next round.", "Seul {} le lira, au prochain tour.");
const TOO_LONG: Text = Text("Too long: {} characters at most.", "Trop long\u{a0}: {} caractères au maximum.");
const OVER: Text = Text("The salon takes no more messages.", "Le salon n'accepte plus de messages.");
const UNSENT: Text = Text("Not sent: the council ended first.", "Non envoyé\u{a0}: le conseil s'est terminé avant.");
const CLOSE_ROUND: Text = Text("Close this round", "Clore ce tour");
const CLOSE_HINT: Text = Text(
    "Close this round now: a reply still being written is dropped, and a member with no finished reply has no score",
    "Clore ce tour maintenant\u{a0}: une réponse en cours d'écriture est perdue, et un membre sans réponse terminée n'a pas de note",
);
const WRITES: Text = Text("{} is writing", "{} écrit");
const WRITE: Text = Text("{} are writing", "{} écrivent");
const ALL_ANSWERED: Text = Text("Everyone answered.", "Tous ont répondu.");
const BETWEEN: Text = Text(
    "Round {} is done. For another round, ask for it in the conversation that started the council.",
    "Le tour {} est terminé. Pour un autre tour, demandez-le dans la conversation qui a lancé le conseil.",
);
const CLOSED: Text = Text(
    "Council closed. Its reviews went back to the conversation.",
    "Le conseil est clos. Ses avis sont repartis dans la conversation.",
);
const WAS_STOPPED: Text = Text("Stopped", "Arrêté");
/// The longest that a person writes there, in letters, and the most lines that show at once.
const MOST: usize = 4000;
const LINES: f32 = 6.0;
const SIDE: f32 = 12.0;
const GAP: f32 = 8.0;
/// A line of the list over the field.
const LINE: f32 = 32.0;

/// Where the council stands, or who still writes.
fn status(view: &View, council: &Council) -> String {
    let words = view.set.words;
    let note = |or: Text| council.note.as_ref().map_or_else(|| words.say(or).to_string(), |note| words.kept(note));
    match council.status {
        Status::Waiting => words.fill(BETWEEN, council.round),
        Status::Done => note(CLOSED),
        Status::Failed => note(FAILED),
        Status::Stopped => note(WAS_STOPPED),
        Status::Running => {
            let writes: Vec<_> = council.members.iter().filter(|member| member.pending).map(|own| &own.name).collect();
            match writes.len() {
                0 if council.round == 0 => words.say(STARTING).into(),
                0 => words.say(ALL_ANSWERED).into(),
                1 => words.fill(WRITES, writes[0]),
                _ => words.fill(WRITE, words.list(&writes)),
            }
        }
    }
}

/// The list of those that `@` can become.
#[derive(Default)]
pub struct Foot {
    at: usize,
    /// The text it was put away on.
    away: Option<String>,
    /// Who it offers over the field, which had this place.
    offers: Option<(Vec<Member>, Rect)>,
    /// The one that was pressed in it.
    taken: Option<String>,
}

/// What is under the field: why it cannot go, or who reads it.
fn note(view: &View, council: &Council, body: &str, problem: Option<&str>) -> Option<(String, Color32)> {
    let (words, theme) = (view.set.words, view.set.theme);
    if let Some(problem) = problem {
        return Some((problem.into(), theme.danger));
    }
    let said = match (body.is_empty(), is_sitting(council)) {
        (true, _) => return None,
        (_, false) => words.say(UNSENT).into(),
        _ if body.chars().count() > MOST => return Some((words.fill(TOO_LONG, MOST), theme.danger)),
        _ => match at::named(body, &council.members).first() {
            Some((_, member)) => words.fill(READS_ONE, &member.name),
            None => words.say(READS_ALL).into(),
        },
    };
    Some((said, theme.muted))
}

/// Where the parts are, from the top.
struct Places {
    status: Arc<Galley>,
    /// The button that closes the round.
    close: Option<(Arc<Galley>, Rect)>,
    field: Option<Rect>,
    note: Option<(Arc<Galley>, Color32)>,
    top: f32,
}

fn places(view: &View, below: Rect, council: &Council, text: &str, problem: Option<&str>) -> Places {
    let (set, wide, sits) = (view.set, below.width() - 2.0 * SIDE, is_sitting(council));
    let (theme, words) = (set.theme, set.words);
    let small = |ink| Theme::text(Face::Text, TEXT_META, ink);
    let close = (council.status == Status::Running)
        .then(|| set.line(words.say(CLOSE_ROUND), small(theme.muted), f32::INFINITY));
    let taken = close.as_ref().map_or(0.0, |close| close.size().x + 24.0 + GAP);
    let mut said = status(view, council);
    if !sits {
        said = format!("{said} {}", words.say(OVER));
    }
    let status = set.text(said, small(theme.muted), wide - taken);
    let note = note(view, council, text.trim(), problem).map(|(note, ink)| (set.text(note, small(ink), wide), ink));
    let field = (sits || !text.is_empty()).then(|| {
        let body = Theme::text(Face::Text, TEXT_BODY, theme.foreground);
        let line = set.line("A", body.clone(), f32::INFINITY).size().y;
        let ends = if text.ends_with('\n') { line } else { 0.0 };
        let all = set.text(text, body, inside(wide)).size().y + ends;
        all.clamp(line, line * LINES) + 16.0
    });
    let first = status.size().y.max(if close.is_some() { 28.0 } else { 0.0 });
    let under = note.as_ref().map_or(0.0, |(note, _)| note.size().y + GAP);
    let top = below.bottom() - 10.0 - under - field.map_or(0.0, |tall| tall + GAP) - first - 10.0;
    let at = pos2(below.right() - SIDE - taken + GAP, top + 10.0);
    let field =
        field.map(|tall| Rect::from_min_size(pos2(below.left() + SIDE, top + 10.0 + first + GAP), vec2(wide, tall)));
    let close = close.map(|name| (name, Rect::from_min_size(at, vec2(taken - GAP, 28.0))));
    Places { status, close, field, note, top }
}

/// How wide the text is in a field, beside its two buttons.
const fn inside(wide: f32) -> f32 {
    wide - 12.0 - 68.0
}

impl Foot {
    /// Draws it at the bottom of its place, and says where it begins.
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        view: &View,
        below: Rect,
        (council, said, busy, problem): (&Council, &mut Said, bool, Option<&str>),
        orders: &mut Vec<Order>,
    ) -> f32 {
        let (set, theme, words) = (view.set, view.set.theme, view.set.words);
        let entered = self.keys(ui, set, council, &mut said.text, busy);
        let places = places(view, below, council, &said.text, problem);
        let (left, top) = (below.left() + SIDE, places.top + 10.0);
        ui.painter().hline(below.x_range(), places.top, Theme::hairline(theme.border));
        told(ui, "status", Rect::from_min_size(pos2(left, top), places.status.size()), places.status, theme.muted);
        if let Some((name, place)) = places.close {
            let close = Id::unique("close the round");
            let pressed = press(ui, close, place, words.say(CLOSE_ROUND), Look::Outline, theme);
            ui.painter().galley(place.center() - name.size() / 2.0, name, theme.muted);
            if pressed.on_hover_text(words.say(CLOSE_HINT)).clicked() && !busy {
                orders.push(flip(CLOSE));
            }
        }
        if let Some(place) = places.field {
            let is_open = is_sitting(council) && !busy;
            self.field(ui, set, place, (&mut said.text, is_open));
            let body = said.text.trim();
            let ready = is_open && !body.is_empty() && body.chars().count() <= MOST;
            if self.buttons(ui, set, place, (&mut said.text, is_open, busy, ready)) || entered && ready {
                orders.push(flip(SENDS));
            }
        }
        if let Some((note, ink)) = places.note {
            let at = pos2(left, below.bottom() - 10.0 - note.size().y);
            told(ui, "note", Rect::from_min_size(at, note.size()), note, ink);
        }
        places.top
    }

    /// What the keys do before the field has them. Says whether what is written has to go.
    fn keys(&mut self, ui: &Ui, set: &Setter, council: &Council, text: &mut String, busy: bool) -> bool {
        let id = field_id(set.words.say(PLACEHOLDER));
        let has_keys = ui.memory(|memory| memory.has_focus(id)) || self.taken.is_some();
        let before = self.offers.take();
        if !has_keys || busy || !is_sitting(council) {
            return false;
        }
        let word = at::written(text, caret(ui, id)).filter(|_| self.away.as_ref() != Some(text));
        let found = word.map(|(word, begun)| (at::matching(&council.members, &word), begun));
        let key = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        if let Some((found, begun)) = found.filter(|(found, _)| !found.is_empty()) {
            let count = found.len();
            self.at = match (key(Key::ArrowUp), key(Key::ArrowDown)) {
                (true, _) => (self.at.min(count) + count - 1) % count,
                (_, true) => (self.at + 1) % count,
                _ if before.is_none() => 0,
                _ => self.at.min(count - 1),
            };
            let chosen = (key(Key::Enter) || key(Key::Tab)).then(|| found[self.at].handle.clone());
            if let Some(handle) = self.taken.take().or(chosen) {
                let (new, to) = at::put(text, (begun, caret(ui, id)), &handle);
                *text = new;
                go(ui, id, to);
            } else if key(Key::Escape) {
                self.away = Some(text.clone());
            } else {
                self.offers = Some((found.into_iter().cloned().collect(), Rect::NOTHING));
            }
            return false;
        }
        self.taken = None;
        // The Enter that ends what an input method chose is not one to send with.
        let chooses = ui.input(|input| input.events.iter().any(|event| matches!(event, Event::Ime(_))));
        !chooses && key(Key::Enter)
    }

    fn field(&mut self, ui: &mut Ui, set: &Setter, place: Rect, (text, is_open): (&mut String, bool)) {
        let (theme, name) = (set.theme, set.words.say(PLACEHOLDER));
        let id = field_id(name);
        let held = ui.memory(|memory| memory.has_focus(id));
        let edge = if held { theme.composer_focus } else { theme.edge };
        ui.painter().rect(
            place,
            RADIUS_MD,
            theme.surface_2,
            Theme::hairline(theme.surface_2.blend(edge)),
            StrokeKind::Inside,
        );
        let words =
            Rect::from_min_size(place.min + vec2(12.0, 8.0), vec2(inside(place.width()), place.height() - 16.0));
        if text.is_empty() {
            let hint = set.line(name, Theme::text(Face::Text, TEXT_BODY, theme.suggestion), words.width());
            ui.painter().galley(words.min, hint, theme.suggestion);
        }
        // What waits for its answer, or came too late, is read and copied, not changed.
        let copy = if is_open { String::new() } else { text.clone() };
        let mut copy = &*copy;
        let buffer: &mut dyn TextBuffer = if is_open { &mut *text } else { &mut copy };
        ui.scope_builder(UiBuilder::new().max_rect(words).id_salt("to the council"), |ui| {
            ScrollArea::vertical().max_height(words.height()).show(ui, |ui| {
                TextEdit::multiline(buffer)
                    .id(id)
                    .frame(Frame::NONE)
                    .margin(Margin::ZERO)
                    .font(FontId::proportional(TEXT_BODY))
                    .text_color(if is_open { theme.foreground } else { theme.muted })
                    .hint_text(RichText::new(""))
                    .desired_width(words.width())
                    .desired_rows(1)
                    .return_key(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter))
                    .show(ui);
            });
        });
        if is_open {
            // A name that was taken from the list is not of its keys.
            crate::over::says(id, text);
        }
        ui.ctx().accesskit_node_builder(id, |node| node.set_label(name));
        if let Some((_, above)) = &mut self.offers {
            *above = place;
            let keys = egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true };
            ui.memory_mut(|memory| memory.set_focus_lock_filter(id, keys));
        }
    }

    /// The two at the end of the field. Says whether what is written has to go.
    fn buttons(
        &mut self,
        ui: &Ui,
        set: &Setter,
        place: Rect,
        (text, is_open, busy, ready): (&mut String, bool, bool, bool),
    ) -> bool {
        let theme = set.theme;
        let send = Rect::from_center_size(place.right_bottom() - vec2(18.0, 17.0), vec2(26.0, 26.0));
        if busy {
            spinner(ui, send.center(), 5.0, theme.accent_text);
            return false;
        }
        if !is_open {
            return false;
        }
        if icon_button(ui, set, send.center() - vec2(31.0, 0.0), icon::AT, 14.0, set.words.say(ADDRESS), true) {
            let id = field_id(set.words.say(PLACEHOLDER));
            let at = caret(ui, id).min(text.chars().count());
            let byte = text.char_indices().nth(at).map_or(text.len(), |(byte, _)| byte);
            let is_apart = text[..byte].chars().next_back().is_none_or(char::is_whitespace);
            let sign = if is_apart { "@" } else { " @" };
            text.insert_str(byte, sign);
            self.away = None;
            go(ui, id, at + sign.len());
        }
        let look = if ready { Look::Primary } else { Look::Drawn };
        let ink = if ready { theme.accent_ink } else { theme.faint };
        let mark = set.icon(icon::ARROW_UP, 15.0, ink);
        let name = set.words.say(SEND);
        let mut end = part(ui, Id::unique("end of the field"), ui.clip_rect());
        if !ready {
            end.disable();
        }
        let pressed = press(&end, Id::unique("to the salon"), send, name, look, theme);
        ui.painter().galley(send.center() - mark.size() / 2.0, mark, ink);
        pressed.on_hover_text(name).clicked() && ready
    }

    /// The members that what is written at the caret begins to name, over the field.
    pub(super) fn offer(&mut self, ui: &Ui, view: &View) {
        let Some((found, above)) = &self.offers else { return };
        let (set, theme) = (view.set, view.set.theme);
        let size = vec2(above.width().min(320.0), found.len() as f32 * LINE + 10.0);
        let card = Rect::from_min_size(above.left_top() - vec2(0.0, size.y + 6.0), size);
        ui.painter().add(theme.shadow().as_shape(card, RADIUS_LG));
        ui.painter().rect(
            card,
            RADIUS_LG,
            theme.overlay(),
            Theme::hairline(theme.overlay().blend(theme.edge)),
            StrokeKind::Inside,
        );
        ui.interact(card, Id::unique("members to name"), Sense::click_and_drag());
        for (nth, member) in found.iter().enumerate() {
            let line =
                Rect::from_min_size(card.min + vec2(5.0, 5.0 + nth as f32 * LINE), vec2(size.x - 10.0, LINE - 1.0));
            let named = format!("@{}", member.handle);
            let told = format!("{named}, {}", member.name);
            let pressed = press(ui, Id::unique(("member to name", nth)), line, &told, Look::Drawn, theme);
            if pressed.hovered() && ui.input(|input| input.pointer.is_moving()) {
                self.at = nth;
            }
            if nth == self.at {
                ui.painter().rect_filled(line, RADIUS_SM, theme.active);
            }
            let handle = set.line(named, Theme::text(Face::Mono, TEXT_META, theme.foreground), line.width() - 20.0);
            let at = line.left() + 10.0 + handle.size().x + 10.0;
            let name = Theme::text(Face::Text, TEXT_META, theme.subtle);
            let name = set.line(&*member.name, name, (line.right() - at - 8.0).max(0.0));
            for (said, x) in [(handle, line.left() + 10.0), (name, at)] {
                ui.painter().galley(pos2(x, line.center().y - said.size().y / 2.0), said, theme.foreground);
            }
            // The press takes the keyboard from the field, and the list with it: it is not waited for its end.
            let is_down = pressed.contains_pointer() && ui.input(|input| input.pointer.primary_pressed());
            if is_down || pressed.clicked() {
                self.taken = Some(member.handle.clone());
                ui.ctx().request_repaint();
            }
        }
    }
}

fn told(ui: &Ui, what: &str, place: Rect, said: Arc<Galley>, ink: Color32) {
    let read = ui.interact(place, Id::unique(("council", what)), Sense::hover());
    read.widget_info(|| WidgetInfo::labeled(Role::Label, true, said.text()));
    ui.painter().galley(place.min, said, ink);
}

/// How many letters are before the caret of the field.
fn caret(ui: &Ui, id: Id) -> usize {
    let state = TextEditState::load(ui.ctx(), id);
    state.and_then(|state| state.cursor.char_range()).map_or(0, |range| range.primary.index.0)
}

/// Goes on in the field, from there.
fn go(ui: &Ui, id: Id, at: usize) {
    let mut state = TextEditState::load(ui.ctx(), id).unwrap_or_default();
    state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(at))));
    state.store(ui.ctx(), id);
    ui.memory_mut(|memory| memory.request_focus(id));
}
