//! The box where a message is written.

use crate::{
    app::{Reached, Seat, Shown, View},
    choices,
    drafts::STARTS_LATER,
    over,
    sheet::Setter,
    store::{Conversation, Request},
    texts::Text,
    theme::{Face, LEADING_READING, SPACING, TEXT_READING, Theme},
    web::points::{self, Points},
};
use api::composer::Choice;
use egui::{
    Color32, Context, Event, FontId, Frame, Id, InputState, Key, KeyboardShortcut, Margin, Modifiers, Popup, Rect,
    RichText, ScrollArea, TextBuffer, TextEdit, Ui, UiBuilder,
    text::{CCursor, CCursorRange},
    text_edit::{TextEditOutput, TextEditState},
};
use std::ops::Range;

const DECLINE: Text = Text("Or decline, tell {} what to do", "Ou refusez, dites à {} quoi faire");

const REPLY_TO: Text = Text("Reply to {}", "Répondre à {}");

const MESSAGE_TO: Text = Text("Message {}", "Message à {}");

/// Its machine is away, which the window says above.
const SENDS_LATER: Text = Text("Sends when {} is back", "Part au retour de {}");

/// Its account was removed: nothing leaves until another one is chosen.
const NO_ACCOUNT: Text = Text("Pick another account to send", "Choisissez un autre compte pour envoyer");

const TYPE_ANSWER: Text = Text("Type your answer", "Écrivez votre réponse");
const OR_TYPE_ANSWER: Text = Text("Or type your own answer", "Ou écrivez la vôtre");
/// Over a question put aside.
const AFTER_ANSWER: Text = Text("A message waits until you answer", "Un message attend votre réponse");

/// Where a person writes when they write nowhere else.
pub fn field() -> Id {
    Id::unique("composer")
}

/// Whether the keys are for the box. Escape takes the keyboard from it before anything is drawn, and it comes back
/// unless something is over it.
pub(super) fn is_here(ui: &Ui) -> bool {
    let free = !Popup::is_any_open(ui.ctx());
    ui.memory(|memory| match memory.focused() {
        Some(focused) => focused == field(),
        None => free && memory.top_modal_layer().is_none(),
    })
}

/// What the box says while it is empty.
pub(super) fn hint(view: &View, asked: Option<&Request>, chosen: Option<&Choice>) -> String {
    let (store, words) = (view.store, view.set.words);
    let thread = view.thread();
    let agent = match (thread, chosen) {
        (Some(thread), _) => thread.provider_id.clone(),
        (None, Some(choice)) => choice.provider_id.clone(),
        (None, None) => choices::first(store).map(|choice| choice.provider_id).unwrap_or_default(),
    };
    let shown = thread.map(|thread| thread.id);
    let mochi = store.mochis.iter().find(|mochi| mochi.thread.is_some() && mochi.thread == shown);
    let agent = mochi.map_or_else(|| store.agent(&agent), |mochi| &mochi.name);
    let known = |id| store.accounts.is_empty() || store.accounts.iter().any(|account| account.id == id);
    if thread.is_some_and(|thread| !known(thread.account_id)) {
        return words.say(NO_ACCOUNT).into();
    }
    if view.machines.reached(view.seat) == Reached::Offline {
        let later = if thread.is_some() { SENDS_LATER } else { STARTS_LATER };
        return words.fill(later, view.machines.called(view.seat));
    }
    match asked {
        Some(Request::Question(asked)) if asked.options.is_empty() => words.say(TYPE_ANSWER).into(),
        Some(Request::Question(_)) => words.say(OR_TYPE_ANSWER).into(),
        Some(Request::Permission(_)) => words.fill(DECLINE, agent),
        _ if shown.is_some() && store.open.as_ref().and_then(Conversation::running).is_some() => {
            let holds = |asked: &Request| asked.holds() && Some(asked.thread()) == shown;
            if store.requests.iter().any(holds) { words.say(AFTER_ANSWER).into() } else { words.fill(REPLY_TO, agent) }
        }
        _ => words.fill(MESSAGE_TO, agent),
    }
}

pub(super) fn reading(ink: Color32) -> egui::TextFormat {
    egui::TextFormat { line_height: Some(LEADING_READING), ..Theme::text(Face::Text, TEXT_READING, ink) }
}

/// What a text points at, for the agent that reads it: the conversation's, else the one that was chosen.
pub(super) fn lit(view: &View, chosen: &Option<Choice>, points: &Points) -> Points {
    let own = view.thread().map(|thread| (&*thread.provider_id, thread.model.as_deref()));
    let agent = chosen.as_ref().map(|choice| (&*choice.provider_id, choice.model.as_deref())).or(own);
    let (agent, model) = agent.unwrap_or_default();
    points.clone().read_by(view.store, agent, model)
}

/// How many letters are before the caret.
pub fn caret(ctx: &Context) -> usize {
    let state = TextEditState::load(ctx, field());
    state.and_then(|state| state.cursor.char_range()).map_or(0, |range| range.primary.index.0)
}

/// The letters that are selected, or none where the caret is.
pub(super) fn selection(ctx: &Context) -> Option<Range<usize>> {
    let range = TextEditState::load(ctx, field())?.cursor.char_range()?;
    let [from, to] = [range.primary.index.0, range.secondary.index.0];
    Some(from.min(to)..from.max(to))
}

pub fn put_caret(ctx: &Context, at: usize) {
    select(ctx, at..at);
}

pub(super) fn select(ctx: &Context, letters: Range<usize>) {
    let mut state = TextEditState::load(ctx, field()).unwrap_or_default();
    state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(letters.start), CCursor::new(letters.end))));
    state.store(ctx, field());
}

/// Has an undo go back to this text, with the caret at this letter. Without one, nothing is left to go back to.
pub(super) fn undo_to(ctx: &Context, before: Option<(usize, String)>) {
    let Some(mut state) = TextEditState::load(ctx, field()) else { return };
    let mut undoer = state.undoer();
    match before {
        Some((caret, text)) => undoer.add_undo(&(CCursorRange::one(CCursor::new(caret)), text)),
        None => undoer = Default::default(),
    }
    state.set_undoer(undoer);
    state.store(ctx, field());
}

/// Has an undo go from this text to that earlier one, past all that was between them.
pub(super) fn undo_past(ctx: &Context, text: String, back: &str) {
    let Some(mut state) = TextEditState::load(ctx, field()) else { return };
    let mut undoer = state.undoer();
    let mut now = (state.cursor.char_range().unwrap_or_default(), text);
    while let Some(before) = undoer.undo(&now).filter(|before| before.1 != back) {
        now = before.clone();
    }
    state.set_undoer(undoer);
    state.store(ctx, field());
}

/// Whether what was undone, or done again, came in this frame.
pub(super) fn is_undoing(ctx: &Context) -> bool {
    let is_it = |event: &Event| match event {
        Event::Key { key: Key::Z | Key::Y, pressed: true, modifiers, .. } => modifiers.command,
        _ => false,
    };
    ctx.input(|input| input.events.iter().any(is_it))
}

/// Whether Enter came, which the text does not get.
fn enters(input: &mut InputState) -> bool {
    let mut entered = false;
    input.events.retain(|event| match event {
        Event::Key { key: Key::Enter, pressed: true, modifiers, .. }
            if !modifiers.shift && !modifiers.ctrl && !modifiers.command =>
        {
            entered = true;
            false
        }
        _ => true,
    });
    entered
}

/// What a box has once what was written over it since is there too: all of that, or no more than what was added when the
/// window changed the text meanwhile, as it does with one that is sent.
#[cfg(any(afar, test))]
pub fn both(had: &str, here: &str, written: &str) -> String {
    if here == had {
        return written.into();
    }
    let same = |(one, other): &(char, char)| one == other;
    let long = |letter: (char, char)| letter.0.len_utf8();
    let start: usize = had.chars().zip(written.chars()).take_while(same).map(long).sum();
    let (rest, added) = (&had[start..], &written[start..]);
    let end: usize = rest.chars().rev().zip(added.chars().rev()).take_while(same).map(long).sum();
    format!("{here}{}", &added[..added.len() - end])
}

/// The text of a box, and whose it is.
type Filled<'a> = ((Seat, Shown), &'a mut String);

/// The text itself, which can have the Tab key for what is offered over it. Says whether Enter was pressed; with Shift it
/// starts a line. Then what was drawn.
pub(super) fn write(
    ui: &mut Ui,
    set: &Setter,
    place: Rect,
    ((of, text), mut points, hint, (tab, grows)): (Filled, Points, String, (bool, bool)),
) -> (bool, TextEditOutput) {
    let id = field();
    let paint = |text: &str, points: &mut Points, ink, width| {
        points.follow(text);
        points::paint(text, points, &reading(ink), set.theme.accent_text, width)
    };
    let ink = set.theme.foreground;
    let over = over::lay(ui, place, (of, text), (ink, tab), |text| paint(text, &mut points, ink, f32::INFINITY));
    let entered = ui.memory(|memory| memory.has_focus(id)) && ui.input_mut(enters);
    // What is written with something of the system is drawn by it.
    let ink = if over.is_some() { Color32::TRANSPARENT } else { ink };
    let mut layouter = |ui: &Ui, text: &dyn TextBuffer, width: f32| {
        Setter { ctx: ui.ctx(), ..*set }.job(paint(text.as_str(), &mut points, ink, width))
    };
    let shown = ui.scope_builder(UiBuilder::new().max_rect(place).id_salt("field"), |ui| {
        // What is being said is written at the end, where no keyboard may be to have it in view.
        let area = ScrollArea::vertical().max_height(place.height()).stick_to_bottom(grows);
        area.show(ui, |ui| {
            TextEdit::multiline(text)
                .id(id)
                .interactive(over.is_none())
                .lock_focus(tab)
                .hint_text(
                    RichText::new(hint)
                        .color(set.theme.suggestion)
                        .size(TEXT_READING)
                        .line_height(Some(LEADING_READING))
                        .extra_letter_spacing(SPACING),
                )
                .frame(Frame::NONE)
                .margin(Margin::ZERO)
                .font(FontId::proportional(TEXT_READING))
                .desired_width(place.width())
                .desired_rows(1)
                .return_key(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter))
                .layouter(&mut layouter)
                .show(ui)
        })
    });
    if over.is_some() {
        // The keyboard is for that one, and not for this.
        ui.output_mut(|output| output.ime = None);
    }
    if over.is_none() && !over::is_touched() && ui.memory(|memory| memory.focused().is_none()) {
        ui.memory_mut(|memory| memory.request_focus(id));
    }
    (over.unwrap_or(entered), shown.inner.inner)
}

#[cfg(test)]
mod tests {
    use super::both;

    #[test]
    fn what_is_written_since_goes_where_the_text_is_now() {
        assert_eq!(both("hel", "hel", "hello"), "hello", "nothing else changed it");
        // One that is sent came back whole with the first letter of the next.
        assert_eq!(both("hello", "", "hello y"), " y");
        assert_eq!(both("hello", "", "hello"), "", "nothing was written");
        assert_eq!(both("hello", "", "hell"), "", "one that is gone takes nothing with it");
        assert_eq!(both("a b", "/a b", "a xb"), "/a bx");
        assert_eq!(both("\u{e9}t\u{e9}", "", "\u{e9}t\u{e9}s \u{e9}"), "s \u{e9}");
        assert_eq!(both("aa", "", "aaa"), "a", "the same letter counts once");
    }
}
