//! The box where a person writes to a contact, or as themselves to a conversation of theirs.

use super::{
    chat::{Attempt, Draft, Here, NO_OPERATOR, new_id},
    heard::Key,
};
use crate::{
    app::{Order, View},
    facts::Mark,
    sheet::{Look, Setter, press},
    store::News,
    texts::{SEND, Text},
    theme::{Face, RADIUS_BUBBLE, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::contacts::{Chat, LONGEST, Say, SayParams, SendHuman, SendHumanParams};
use egui::{
    Event, EventFilter, FontId, Frame, Id, Key as Code, KeyboardShortcut, Margin, Modifiers, Rect, ScrollArea,
    StrokeKind, TextEdit, Ui, UiBuilder, pos2, vec2,
};

const PLACEHOLDER: Text = Text("Message {}", "Écrire à {}");
const AS_ME: Text = Text("Write to {} as yourself", "Écrire à {} en votre nom");
const CALL: Text = Text(
    "Ask {}'s Operator. It reads this conversation and answers here.",
    "Solliciter la Standardiste de {}. Elle lit cette conversation et répond ici.",
);
const DOES_NOT_CALL: Text = Text("Don't ask the Operator", "Ne pas solliciter la Standardiste");
const ASK: Text = Text("Ask {}'s Operator", "Demander à la Standardiste de {}");
const CALLING: Text = Text("{}'s Operator will answer this message", "La Standardiste de {} répondra à ce message");
const TALLEST: f32 = 130.0;
/// What calls the mochi of the other side in the middle of a message, in both languages.
const CALLS: [&str; 2] = ["@operator", "@standardiste"];

pub fn field(of: &Key) -> Id {
    Id::unique(("to a contact", of))
}

/// Where a message calls the mochi, as the two ends of the word. An address that has the word in it calls nobody.
fn called(text: &str) -> Option<(usize, usize)> {
    let opens = |before: char| before.is_whitespace() || "([{\"'\u{ab}".contains(before);
    let at_end = |rest: &str| {
        let mut after = rest.chars();
        after.next().is_none_or(|next| match next {
            '.' => !after.next().is_some_and(|next| next.is_alphanumeric() || next == '_'),
            next => next.is_whitespace() || ",!?;:)]}\"'\u{bb}\u{2026}\u{2014}".contains(next),
        })
    };
    text.char_indices()
        .filter(|(at, letter)| *letter == '@' && text[..*at].chars().next_back().is_none_or(opens))
        .find_map(|(at, _)| {
            let end = CALLS.iter().map(|call| at + call.len()).find(|end| {
                text.get(at..*end).is_some_and(|word| CALLS.contains(&&*word.to_ascii_lowercase()))
                    && at_end(&text[*end..])
            })?;
            Some((at, end))
        })
}

/// The message without what calls the mochi.
fn uncalled(text: &str) -> String {
    let mut text = text.to_string();
    while let Some((from, to)) = called(&text) {
        let spaced = text[..from].ends_with(' ') && text[to..].starts_with(' ');
        text.replace_range(from..to + usize::from(spaced), "");
    }
    text.trim().to_string()
}

/// Draws the box at the bottom of the place, and gives back what is over it.
pub fn show(
    ui: &mut Ui,
    view: &View,
    place: Rect,
    (draft, key): (&mut Draft, &Key),
    here: &Here,
    orders: &mut Vec<Order>,
) -> Rect {
    let (set, theme, words, name) = (view.set, view.set.theme, view.set.words, &here.contact.name);
    settle(view, draft);
    let has_bot = here.contact.bot.is_some();
    let calls = here.topic.is_none() && (draft.mention || called(&draft.text).is_some());
    let toggles = here.shared && has_bot || calls;
    let left = if toggles { 44.0 } else { 14.0 };
    let wide = place.width() - left - 48.0;
    let tall = set.text(&*draft.text, Theme::text(Face::Text, TEXT_BODY, theme.foreground), wide).size().y;
    let tall = tall.clamp(20.0, TALLEST);
    let line = if calls { 22.0 } else { 0.0 };
    let whole = place.with_min_y(place.bottom() - tall - 24.0 - line);
    let (id, busy) = (field(key), draft.sent.as_ref().is_some_and(|sent| view.store.facts.taken(sent.mark).is_none()));
    let edge = if ui.memory(|memory| memory.has_focus(id)) { theme.composer_focus } else { theme.border };
    ui.painter().rect(whole, RADIUS_BUBBLE, theme.surface_2, Theme::hairline(edge), StrokeKind::Inside);
    if calls {
        let said = words.fill(if has_bot { CALLING } else { NO_OPERATOR }, name);
        let said = set.line(said, Theme::text(Face::Medium, TEXT_META, theme.accent_text), whole.width() - 28.0);
        ui.painter().galley(whole.min + vec2(14.0, 8.0), said, theme.accent_text);
    }
    let middle = whole.bottom() - 22.0;
    let toggled = toggles && toggle(ui, set, pos2(whole.left() + 23.0, middle), (calls, here.supported && !busy), name);
    if toggled {
        draft.mention = !calls;
        if calls {
            draft.text = uncalled(&draft.text);
        }
    }
    let hint = match here.topic {
        Some(topic) => words.fill(AS_ME, &topic.remote.title),
        None => words.fill(if calls { ASK } else { PLACEHOLDER }, name),
    };
    let text = Rect::from_min_size(pos2(whole.left() + left, whole.bottom() - 12.0 - tall), vec2(wide, tall));
    let entered = edit(ui, set, (text, id, &hint), (&mut draft.text, here.supported && !busy));
    if toggled {
        // Once the box is drawn: it lets go of the keyboard when the press beside it is of this very frame.
        ui.memory_mut(|memory| memory.request_focus(id));
    }
    if draft.mention && !busy && called(&draft.text).is_none() && ui.memory(|memory| memory.has_focus(id)) {
        // Escape takes the call back first, and leaves the box the next time.
        draft.mention = !ui.input_mut(|input| input.consume_key(Modifiers::NONE, Code::Escape));
        let keys =
            EventFilter { horizontal_arrows: true, vertical_arrows: true, escape: draft.mention, ..<_>::default() };
        ui.memory_mut(|memory| memory.set_focus_lock_filter(id, keys));
    }
    let ready = here.supported && !busy && !draft.text.trim().is_empty() && (!calls || has_bot) && view.store.connected;
    if sends(ui, set, pos2(whole.right() - 23.0, middle), ready) || entered && ready {
        orders.push(send(draft, here, calls));
    }
    place.with_max_y(whole.top() - 6.0)
}

/// Empties the box once the core took what was in it. What was written since stays, and so does what was refused.
pub fn settle(view: &View, draft: &mut Draft) {
    let taken = draft.sent.as_ref().and_then(|sent| view.store.facts.taken(sent.mark));
    if taken == Some(true)
        && let Some(sent) = draft.sent.take()
        && sent.text == draft.text
    {
        (draft.text, draft.mention) = (String::new(), false);
    }
}

/// The text itself. Says whether Enter was pressed in it.
pub fn edit(ui: &mut Ui, set: &Setter, (place, id, hint): (Rect, Id, &str), (text, may): (&mut String, bool)) -> bool {
    let theme = set.theme;
    let mut entered = false;
    if ui.memory(|memory| memory.has_focus(id)) {
        ui.input_mut(|input| {
            input.events.retain(|event| match event {
                Event::Key { key: Code::Enter, pressed: true, modifiers, .. } if !modifiers.any() => {
                    entered = true;
                    false
                }
                _ => true,
            });
        });
    }
    if text.is_empty() {
        let hint = set.line(hint, Theme::text(Face::Text, TEXT_BODY, theme.suggestion), place.width());
        ui.painter().galley(place.min, hint, theme.suggestion);
    }
    ui.scope_builder(UiBuilder::new().max_rect(place).id_salt("to a contact"), |ui| {
        ScrollArea::vertical().max_height(place.height()).min_scrolled_height(place.height()).show(ui, |ui| {
            let edit = TextEdit::multiline(text)
                .id(id)
                .char_limit(LONGEST)
                .interactive(may)
                .frame(Frame::NONE)
                .margin(Margin::ZERO)
                .font(FontId::proportional(TEXT_BODY))
                .text_color(if may { theme.foreground } else { theme.muted })
                .desired_width(place.width())
                .desired_rows(1)
                .return_key(KeyboardShortcut::new(Modifiers::SHIFT, Code::Enter));
            edit.show(ui);
        });
    });
    crate::over::says(id, text);
    ui.ctx().accesskit_node_builder(id, |node| node.set_label(hint));
    entered
}

fn toggle(ui: &Ui, set: &Setter, center: egui::Pos2, (on, may): (bool, bool), contact: &str) -> bool {
    let (theme, words) = (set.theme, set.words);
    let name = if on { words.say(DOES_NOT_CALL).into() } else { words.fill(CALL, contact) };
    let place = Rect::from_center_size(center, vec2(32.0, 32.0));
    if on {
        ui.painter().circle_filled(center, 15.0, theme.accent_soft);
    }
    let pressed = press(ui, ui.scope_id().with("calls"), place, &name, Look::Bare, theme).on_hover_text(&name);
    let ink = if on { theme.accent_text } else { theme.muted };
    let sign = set.icon(icon::AT, 16.0, ink);
    ui.painter().galley(center - sign.size() / 2.0, sign, ink);
    may && pressed.clicked()
}

pub fn sends(ui: &mut Ui, set: &Setter, center: egui::Pos2, ready: bool) -> bool {
    let theme = set.theme;
    let place = Rect::from_center_size(center, vec2(32.0, 32.0));
    let mut goes = false;
    ui.scope(|ui| {
        if !ready {
            ui.disable();
        }
        let name = set.words.say(SEND);
        goes = press(ui, ui.scope_id().with("sends"), place, name, Look::Drawn, theme).on_hover_text(name).clicked();
    });
    let (fill, ink) = if ready { (theme.accent, theme.accent_ink) } else { (theme.surface_3, theme.subtle) };
    ui.painter().circle_filled(center, 16.0, fill);
    let sign = set.icon(icon::ARROW_UP, 16.0, ink);
    ui.painter().galley(center - sign.size() / 2.0, sign, ink);
    goes
}

fn send(draft: &mut Draft, here: &Here, calls: bool) -> Order {
    // The same words again are the same message: the core may have taken it before the link went.
    let before = draft.sent.take().filter(|sent| sent.text == draft.text && sent.mention == calls);
    let id = before.map_or_else(new_id, |sent| sent.id);
    let mark = Mark::next();
    draft.sent = Some(Attempt { mark, text: draft.text.clone(), mention: calls, id: id.clone() });
    let text = draft.text.trim().to_string();
    if let Some(topic) = here.topic
        && let Some(thread_id) = topic.local.thread_id.thread()
    {
        let to = api::letters::Address { core_id: topic.core_id.clone(), thread_id: topic.remote.thread_id.clone() };
        let params = SendHumanParams { thread_id, to, text, request_id: id, reply_to: None };
        return Order::hands::<SendHuman>(mark, params, |_| News::Done);
    }
    let chat = if calls { Some(Chat::Mention) } else { here.shared.then_some(Chat::Human) };
    let params = SayParams { core_id: here.contact.core_id.clone(), request_id: id, text, chat };
    Order::hands::<Say>(mark, params, |_| News::Done)
}

#[test]
fn a_message_calls_the_mochi_by_a_whole_word() {
    for text in ["@operator are you there", "hey @Operator, yes", "@Standardiste", "(@operator.)"] {
        assert!(called(text).is_some(), "{text}");
    }
    for text in ["me@operator.example", "@operators", "operator", "é@operator", "@operator.example", "@operator-two"] {
        assert!(called(text).is_none(), "{text}");
    }
    assert_eq!(uncalled("@operator can you @Standardiste come"), "can you come");
}
