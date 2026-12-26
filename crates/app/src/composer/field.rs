//! The box where a message is written.

use crate::{
    app::View,
    choices,
    sheet::Setter,
    store::{Conversation, Request},
    texts::Text,
    theme::{Face, LEADING_READING, TEXT_READING, Theme},
};
use api::composer::Choice;
use egui::{
    Color32, Context, Event, FontId, Frame, Id, InputState, Key, KeyboardShortcut, Margin, Modifiers, Popup, Rect,
    RichText, ScrollArea, TextBuffer, TextEdit, Ui, UiBuilder,
    text::{CCursor, CCursorRange},
    text_edit::{TextEditOutput, TextEditState},
};

const DECLINE: Text = Text("Or decline, tell {} what to do", "Ou refusez, dites à {} quoi faire");

const REPLY_TO: Text = Text("Reply to {}", "Répondre à {}");

const MESSAGE_TO: Text = Text("Message {}", "Message à {}");

const TYPE_ANSWER: Text = Text("Type your answer", "Écrivez votre réponse");
const OR_TYPE_ANSWER: Text = Text("Or type your own answer", "Ou écrivez votre propre réponse");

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
    let mochi =
        store.mochis.iter().find(|mochi| mochi.thread.is_some() && mochi.thread == thread.map(|thread| thread.id));
    let agent = mochi.map_or_else(|| store.agent(&agent), |mochi| &mochi.name);
    match asked {
        Some(Request::Question(asked)) if asked.options.is_empty() => words.say(TYPE_ANSWER).into(),
        Some(Request::Question(_)) => words.say(OR_TYPE_ANSWER).into(),
        Some(Request::Permission(_)) => words.fill(DECLINE, agent),
        _ if thread.is_some() && store.open.as_ref().and_then(Conversation::running).is_some() => {
            words.fill(REPLY_TO, agent)
        }
        _ => words.fill(MESSAGE_TO, agent),
    }
}

pub(super) fn reading(ink: Color32) -> egui::TextFormat {
    egui::TextFormat { line_height: Some(LEADING_READING), ..Theme::text(Face::Text, TEXT_READING, ink) }
}

/// How many letters are before the caret.
pub(super) fn caret(ctx: &Context) -> usize {
    let state = TextEditState::load(ctx, field());
    state.and_then(|state| state.cursor.char_range()).map_or(0, |range| range.primary.index.0)
}

pub fn put_caret(ctx: &Context, at: usize) {
    let mut state = TextEditState::load(ctx, field()).unwrap_or_default();
    state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(at))));
    state.store(ctx, field());
}

/// Whether Enter was pressed, which the text does not get. One that is held down says it once: what it did is done.
fn enters(input: &mut InputState) -> bool {
    let mut entered = false;
    input.events.retain(|event| match event {
        Event::Key { key: Key::Enter, pressed: true, repeat, modifiers, .. }
            if !modifiers.shift && !modifiers.ctrl && !modifiers.command =>
        {
            entered |= !repeat;
            false
        }
        _ => true,
    });
    entered
}

/// The text itself, which can have the Tab key for what is offered over it. Says whether Enter was pressed; with Shift it
/// starts a line. Then what was drawn.
pub(super) fn write(
    ui: &mut Ui,
    set: &Setter,
    place: Rect,
    (text, hint, tab): (&mut String, String, bool),
) -> (bool, TextEditOutput) {
    let id = field();
    let entered = ui.memory(|memory| memory.has_focus(id)) && ui.input_mut(enters);
    let ink = set.theme.foreground;
    let mut layouter = |ui: &Ui, text: &dyn TextBuffer, width: f32| {
        Setter { ctx: ui.ctx(), ..*set }.text(text.as_str(), reading(ink), width)
    };
    let shown = ui.scope_builder(UiBuilder::new().max_rect(place).id_salt("field"), |ui| {
        let area = ScrollArea::vertical().max_height(place.height());
        area.show(ui, |ui| {
            TextEdit::multiline(text)
                .id(id)
                .lock_focus(tab)
                .hint_text(
                    RichText::new(hint)
                        .color(set.theme.suggestion)
                        .size(TEXT_READING)
                        .line_height(Some(LEADING_READING))
                        .extra_letter_spacing(TEXT_READING * -0.006),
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
    if ui.memory(|memory| memory.focused().is_none()) {
        ui.memory_mut(|memory| memory.request_focus(id));
    }
    (entered, shown.inner.inner)
}
