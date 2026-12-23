//! The box a person writes in: the text, the files that go with it, and the row under them.

use crate::{
    app::{Order, Shown, View},
    aside::Aside,
    asks, chip, choices, commands, context,
    drafts::{Drafts, Written},
    files::{self, Given},
    limit, menu,
    mochis::approval,
    models::Picker,
    ongoing,
    sheet::{Look, Setter, meta, press},
    store::{Conversation, Request},
    suggest::Suggest,
    texts::{ANSWER, COMMANDS, MENTION, STOP, TASKS, Text},
    theme::{Face, LEADING_READING, RADIUS_BUBBLE, TEXT_READING, Theme, icon},
    waiting::{self, Wish},
};
use api::{
    QuestionId,
    composer::Choice,
    messages::Decision,
    permissions,
    questions::{Answer, AnswerParams, Question, QuestionAnswer},
};
use egui::{
    Color32, Context, Event, FontId, Frame, Id, ImeEvent, Key, KeyboardShortcut, Margin, Modifiers, Pos2, Rect,
    RichText, ScrollArea, StrokeKind, TextBuffer, TextEdit, Ui, UiBuilder, Vec2, pos2,
    text::{CCursor, CCursorRange},
    text_edit::TextEditState,
    vec2,
};

const DECLINE: Text = Text("Or decline, tell {} what to do", "Ou refusez, dites à {} quoi faire");
const REPLY_TO: Text = Text("Reply to {}", "Répondre à {}");
const MESSAGE_TO: Text = Text("Message {}", "Message à {}");
const SEND: Text = Text("Send", "Envoyer");
const TYPE_ANSWER: Text = Text("Type your answer", "Écrivez votre réponse");
const OR_TYPE_ANSWER: Text = Text("Or type your own answer", "Ou écrivez votre propre réponse");
const ATTACH: Text = Text("Attach files", "Joindre des fichiers");
const ATTACH_FOLDER: Text = Text("Attach a folder", "Joindre un dossier");
const ADD_TO_MESSAGE: Text = Text("Add to the message", "Ajouter au message");
const DECLINE_SEND: Text = Text("Decline and send", "Refuser et envoyer");

/// Under this width, what is left of the context is only a number.
const SNUG: f32 = 620.0;
const WORKTREE: Text = Text("Worktree", "Worktree");
const WORKTREE_ABOUT: Text =
    Text("Start in a git worktree on its own branch", "Démarrer dans un worktree git sur sa propre branche");

#[derive(Default)]
pub struct Composer {
    /// What is written and not sent yet, wherever it was written.
    pub drafts: Drafts,
    pub suggest: Suggest,
    /// A question beside the turn.
    pub aside: Option<Aside>,
    picker: Picker,
    /// Where the box and what is over it begin.
    pub top: f32,
    /// The tasks of the agent are listed at the head of the box.
    tasks: bool,
    /// The options chosen for the question in view.
    picked: (Option<QuestionId>, Vec<String>),
    /// An input method is choosing letters.
    composing: bool,
    /// What the box and what is above it needed the last time: the conversation ends there.
    pub height: f32,
}

/// Where the parts of the box are.
struct Places {
    rect: Rect,
    files: Rect,
    text: Rect,
    /// The middle of the row under the text, and its two ends.
    middle: f32,
    left: f32,
    right: f32,
}

impl Composer {
    /// Whether nothing is written for what is in view.
    pub fn is_blank(&self, shown: Shown) -> bool {
        self.drafts.get(shown).is_none_or(|written| written.text.trim().is_empty())
    }

    /// Puts what is written aside, or takes back what was once the box is empty.
    pub fn set_aside(&mut self, ctx: &Context, shown: Shown) {
        let written = self.drafts.of(shown);
        std::mem::swap(&mut written.text, &mut written.stashed);
        written.typed(ctx.input(|input| input.time));
        put_caret(ctx, written.text.chars().count());
    }

    /// Names a file at the end of what is written, for the person to go on from there.
    pub fn mention(&mut self, ctx: &Context, shown: Shown, path: &str) {
        let written = self.drafts.of(shown);
        let space = if written.text.is_empty() || written.text.ends_with(char::is_whitespace) { "" } else { " " };
        written.text += &format!("{space}@{path} ");
        written.typed(ctx.input(|input| input.time));
        put_caret(ctx, written.text.chars().count());
        ctx.memory_mut(|memory| memory.request_focus(field()));
    }

    /// Chooses an option. A question with a single answer has it at once.
    pub fn pick(&mut self, asked: &Question, option: String) -> Option<Order> {
        if !asked.multiple {
            return Some(answer(asked, vec![option], None));
        }
        if self.picked.0 != Some(asked.id) {
            self.picked = (Some(asked.id), Vec::new());
        }
        match self.picked.1.iter().position(|known| *known == option) {
            Some(known) => drop(self.picked.1.remove(known)),
            None => self.picked.1.push(option),
        }
        None
    }

    pub fn show(&mut self, ui: &mut Ui, view: &View, area: Rect, orders: &mut Vec<Order>) {
        let View { set, store, shown } = *view;
        let theme = set.theme;
        let asked = store.open.as_ref().filter(|open| Shown::Thread(open.thread) == shown);
        let asked = asked.and_then(|open| store.request(open.thread));
        let question = asked.and_then(Request::question);
        if self.picked.0 != question.map(|asked| asked.id) {
            self.picked = (question.map(|asked| asked.id), Vec::new());
        }
        given(ui, orders);
        if let Shown::Draft(project) = shown {
            let default = store.project(project).is_some_and(|project| project.worktree_default == Some(true));
            self.drafts.of(shown).worktree.get_or_insert(default);
        }
        let deck = question.map(|asked| {
            let card = approval::show(view, asked, area.width());
            // One of a subagent says whose it is.
            let of = store.thread(asked.thread_id).filter(|_| Shown::Thread(asked.thread_id) != shown);
            card.unwrap_or_else(|| asks::question(set, asked, of, &self.picked.1, area.width()))
        });
        let open = store.open.as_ref().filter(|open| Shown::Thread(open.thread) == shown);
        let (deck, folds) = match (deck, open) {
            (Some(deck), _) => (deck, None),
            (None, Some(open)) => ongoing::head(set, open.thread, &open.doing.activity, self.tasks, area.width()),
            (None, None) => Default::default(),
        };
        let places = self.places(view, area, deck.size.y);
        let rect = places.rect;
        let above = self.above(ui, view, rect, orders);
        self.top = rect.top() - above;
        if self.height != rect.height() + above {
            self.height = rect.height() + above;
            // The conversation ends higher or lower: this frame is already wrong.
            ui.ctx().request_discard("the box has another height");
        }

        let dropping = ui.input(|input| !input.raw.hovered_files.is_empty());
        let edge = match (dropping, ui.memory(|memory| memory.has_focus(field()))) {
            (true, _) => theme.accent,
            (false, true) => theme.composer_focus,
            (false, false) => theme.edge,
        };
        ui.painter().add(theme.shadow().as_shape(rect, RADIUS_BUBBLE));
        ui.painter().rect(rect, RADIUS_BUBBLE, theme.surface_2, Theme::hairline(edge), StrokeKind::Inside);
        let folds = folds.map(|folds| folds.translate(rect.min.to_vec2()));
        if folds
            .is_some_and(|at| press(ui, field().with("tasks"), at, set.words.say(TASKS), Look::Bare, theme).clicked())
        {
            self.tasks = !self.tasks;
        }
        deck.draw(ui, field().with("deck"), rect.min, orders);
        files::show(ui, view, &self.drafts.of(shown).files, places.files, orders);
        let entered = self.text(ui, view, asked, &places, orders);
        self.row(ui, view, &places, orders);
        self.act(ui, view, asked, (pos2(places.right, places.middle), entered), orders);
    }

    /// Lays the box out. A new conversation has more air around it, and its box grows down.
    fn places(&mut self, view: &View, area: Rect, deck: f32) -> Places {
        let tall = !matches!(view.shown, Shown::Thread(_));
        let (pad, least, foot) = if tall { (vec2(21.0, 18.0), 2, 32.0) } else { (vec2(15.0, 13.0), 1, 24.0) };
        let width = area.width() - pad.x * 2.0;
        let written = self.drafts.of(view.shown);
        let files = files::height(view, &written.files, width);
        let ink = view.set.theme.foreground;
        let lines = view.set.text(written.text.clone(), reading(ink), width).rows.len().max(least);
        let field = (lines as f32 * LEADING_READING).min(view.set.ctx.content_rect().height() * 0.4);
        let height = deck + pad.y + files + field + 2.6 + foot * 2.0;
        let top = if tall { area.top() } else { area.bottom() - height };
        let rect = Rect::from_min_size(pos2(area.left(), top), vec2(area.width(), height));
        let files = Rect::from_min_size(rect.min + vec2(pad.x, deck + pad.y), vec2(width, files));
        Places {
            rect,
            files,
            text: Rect::from_min_size(files.left_bottom(), vec2(width, field)),
            middle: rect.bottom() - foot,
            left: rect.left() + pad.x - 3.0,
            right: rect.right() - if tall { 16.0 } else { 9.0 },
        }
    }

    /// What is on top of the box: what waits to be sent, then what stopped. Says how much room it takes.
    fn above(&mut self, ui: &mut Ui, view: &View, rect: Rect, orders: &mut Vec<Order>) -> f32 {
        let Shown::Thread(id) = view.shown else {
            return 0.0;
        };
        let mut under = rect;
        if let Some(written) = self.drafts.get(view.shown) {
            under.min.y -= waiting::show(ui, view, written, under, orders);
        }
        if let Some(thread) = view.store.thread(id) {
            under.min.y -= limit::show(ui, view, thread, under, orders);
        }
        if let Some(open) = view.store.open.as_ref().filter(|open| open.thread == id) {
            under.min.y -= ongoing::team(ui, view, open, under, orders);
        }
        if let Some(aside) = self.aside.as_mut().filter(|aside| aside.about.thread_id == id) {
            under.min.y -= aside.show(ui, view, under, orders);
        }
        rect.top() - under.top()
    }

    /// The text, and what the word being written can become. Says whether it is to be sent.
    fn text(
        &mut self,
        ui: &mut Ui,
        view: &View,
        asked: Option<&Request>,
        at: &Places,
        orders: &mut Vec<Order>,
    ) -> bool {
        let composed = self.composes(ui);
        let written = self.drafts.of(view.shown);
        let before = written.text.clone();
        let writing = (&mut written.text, caret(ui), !written.queued.is_empty());
        if let Some(caret) = self.suggest.show(ui, view, writing, at.rect, orders) {
            put_caret(ui.ctx(), caret);
        }
        let focused = ui.memory(|memory| memory.has_focus(field()));
        if let Some(last) = written.queued.last().filter(|_| focused && written.text.is_empty())
            && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::ArrowUp))
        {
            orders.push(Order::Waiting(Wish::Change(last.id.clone())));
        }
        let entered =
            write(ui, view.set, at.text, &mut written.text, hint(view, asked, written.choice.as_ref())) && !composed;
        if written.text != before {
            written.typed(ui.input(|input| input.time));
        }
        if entered && written.is_empty() && !written.queued.is_empty() {
            orders.push(Order::Waiting(Wish::Now));
        }
        entered
    }

    /// Whether an input method was choosing letters. The Enter that ends that is not one that sends.
    fn composes(&mut self, ui: &Ui) -> bool {
        let mut composed = self.composing;
        ui.input(|input| {
            for event in &input.events {
                if let Event::Ime(event) = event {
                    self.composing = matches!(event, ImeEvent::Preedit { text, .. } if !text.is_empty());
                    composed |= self.composing;
                }
            }
        });
        composed
    }

    /// What goes with the prompt, what it runs on, and the room that is left.
    fn row(&mut self, ui: &mut Ui, view: &View, at: &Places, orders: &mut Vec<Order>) {
        let top = at.rect.top();
        let plus = pos2(at.left + 15.0, at.middle);
        let written = self.drafts.of(view.shown);
        if let Some(sign) = more(ui, view, written, (plus, top), orders) {
            // A command begins a prompt; a file can be anywhere.
            let begins = written.text.is_empty() || written.text.ends_with(char::is_whitespace);
            written.text = match sign {
                "/" => format!("/{}", written.text),
                _ if begins => format!("{}{sign}", written.text),
                _ => format!("{} {sign}", written.text),
            };
            put_caret(ui.ctx(), if sign == "/" { 1 } else { written.text.chars().count() });
            ui.memory_mut(|memory| memory.request_focus(field()));
        }
        let thread = view.thread();
        let mut end = at.right - 32.0 - 8.0;
        if let Some(thread) = thread {
            end = context::show(ui, view, thread, (pos2(end, at.middle), top, at.rect.width() < SNUG), orders);
        }
        let choice = match thread {
            Some(thread) => Some(choices::of(thread)),
            None => self.drafts.of(view.shown).choice.clone().or_else(|| choices::first(view.store)),
        };
        if let Some(choice) = &choice {
            let from = pos2(at.left + 39.0, at.middle);
            choices::show(ui, view, choice, &mut self.picker, (from, end - from.x - 8.0, top), orders);
        }
    }

    /// The button at the end of the box, and what it or Enter asks for: to answer, to stop or to send.
    fn act(
        &mut self,
        ui: &Ui,
        view: &View,
        asked: Option<&Request>,
        (end, entered): (Pos2, bool),
        orders: &mut Vec<Order>,
    ) {
        let View { set, store, shown } = *view;
        let written = self.drafts.of(shown);
        if let Some(Request::Question(asked)) = asked
            && written.files.is_empty()
        {
            let words = written.text.trim();
            let ready = !words.is_empty() || !self.picked.1.is_empty();
            let pressed = worded(ui, set, end, set.words.say(ANSWER), ready.then_some(Look::Primary));
            if ready && (pressed || entered) {
                let text = (!words.is_empty()).then(|| words.to_string());
                orders.push(answer(asked, self.picked.1.clone(), text));
                written.leave();
            }
            return;
        }
        let own = commands::read(view, &written.text, !written.queued.is_empty()).filter(|_| written.files.is_empty());
        if let Some(own) = own {
            if round(ui, set, end, icon::ARROW_UP, set.words.say(SEND), true) || entered {
                if own.is_ok() {
                    written.leave();
                }
                orders.push(own.unwrap_or_else(Order::Say));
            }
            return;
        }
        if store.open.as_ref().and_then(Conversation::running).is_some() && written.is_empty() {
            if round(ui, set, end, icon::SQUARE, set.words.say(STOP), false) {
                orders.push(Order::Stop);
            }
            return;
        }
        let ready = written.is_ready();
        if let Some(Request::Permission(asked)) = asked.filter(|_| ready) {
            // Refused, with what to do in its place.
            if worded(ui, set, end, set.words.say(DECLINE_SEND), Some(Look::Outline)) || entered {
                let (request_id, decision) = (asked.id, Decision::Deny);
                orders.push(Order::tell::<permissions::Answer>(permissions::AnswerParams {
                    request_id,
                    decision,
                    always: false,
                }));
                orders.push(Order::Send(shown, written.leave().into(), true));
            }
            return;
        }
        if (round(ui, set, end, icon::ARROW_UP, set.words.say(SEND), ready) || entered) && ready {
            orders.push(Order::Send(shown, written.leave().into(), false));
        }
    }
}

/// Where a person writes when they write nowhere else.
pub fn field() -> Id {
    Id::unique("composer")
}

fn answer(asked: &Question, option_ids: Vec<String>, text: Option<String>) -> Order {
    let answer = QuestionAnswer { option_ids, text, value: None };
    Order::tell::<Answer>(AnswerParams { thread_id: asked.thread_id, question_id: asked.id, answer })
}

/// What the box says while it is empty.
fn hint(view: &View, asked: Option<&Request>, chosen: Option<&Choice>) -> String {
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

/// What can be added to the message. Gives the sign a mention or a command begins with.
fn more(
    ui: &Ui,
    view: &View,
    written: &mut Written,
    (center, top): (Pos2, f32),
    orders: &mut Vec<Order>,
) -> Option<&'static str> {
    let (set, words) = (view.set, view.set.words);
    let place = Rect::from_center_size(center, Vec2::splat(30.0));
    let button = press(ui, Id::unique("add"), place, words.say(ADD_TO_MESSAGE), Look::Bare, set.theme);
    let mark = set.icon(icon::PLUS, 16.0, set.theme.muted);
    ui.painter().galley(center - mark.size() / 2.0, mark, set.theme.muted);
    let mut sign = None;
    chip::card(ui, &button, top, 6, |ui| {
        for (mark, name, folder) in
            [(icon::PAPERCLIP, words.say(ATTACH), false), (icon::FOLDER_UP, words.say(ATTACH_FOLDER), true)]
        {
            if menu::item(ui, set, mark, name) {
                orders.push(Order::Files { folder });
            }
        }
        for (mark, name, key) in [(icon::AT, words.say(MENTION), "@"), (icon::SLASH, words.say(COMMANDS), "/")] {
            if menu::keyed(ui, set, mark, name, key) {
                sign = Some(key);
            }
        }
        // Only a conversation that does not exist yet chooses where it works.
        let project = if let Shown::Draft(project) = view.shown { view.store.project(project) } else { None };
        if project.is_some_and(|project| project.repository) {
            menu::rule(ui, set);
            let about = Some(words.say(WORKTREE_ABOUT));
            let on = written.worktree == Some(true);
            if menu::choice(ui, set, on, words.say(WORKTREE), about) {
                written.isolate(!on);
            }
        }
    });
    button.on_hover_text(words.say(ADD_TO_MESSAGE));
    sign
}

/// What is dropped on the window or pasted, when it is not text.
fn given(ui: &Ui, orders: &mut Vec<Order>) {
    let given: Vec<_> = ui.input(|input| {
        let dropped = input.raw.dropped_files.iter().map(|file| Given::Path(file.path().into()));
        let pasted = input.events.iter().filter_map(|event| match event {
            Event::PasteImage(picture) => Some(Given::Picture(picture.clone())),
            _ => None,
        });
        dropped.chain(pasted).collect()
    });
    if !given.is_empty() {
        orders.push(Order::Attach(given));
    }
}

fn reading(ink: Color32) -> egui::TextFormat {
    egui::TextFormat { line_height: Some(LEADING_READING), ..Theme::text(Face::Text, TEXT_READING, ink) }
}

/// How many letters are before the caret.
fn caret(ui: &Ui) -> usize {
    let state = TextEditState::load(ui.ctx(), field());
    state.and_then(|state| state.cursor.char_range()).map_or(0, |range| range.primary.index.0)
}

fn put_caret(ctx: &Context, at: usize) {
    let mut state = TextEditState::load(ctx, field()).unwrap_or_default();
    state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(at))));
    state.store(ctx, field());
}

/// The text itself. Says whether Enter was pressed; with Shift it starts a line.
fn write(ui: &mut Ui, set: &Setter, place: Rect, text: &mut String, hint: String) -> bool {
    let id = field();
    let entered = ui.memory(|memory| memory.has_focus(id))
        && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
    let ink = set.theme.foreground;
    let mut layouter = |ui: &Ui, text: &dyn TextBuffer, width: f32| {
        Setter { ctx: ui.ctx(), ..*set }.text(text.as_str(), reading(ink), width)
    };
    ui.scope_builder(UiBuilder::new().max_rect(place).id_salt("field"), |ui| {
        ScrollArea::vertical().max_height(place.height()).show(ui, |ui| {
            let edit = TextEdit::multiline(text)
                .id(id)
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
                .layouter(&mut layouter);
            ui.add(edit);
        });
    });
    if ui.memory(|memory| memory.focused().is_none()) {
        ui.memory_mut(|memory| memory.request_focus(id));
    }
    entered
}

/// The button at the end of the box, a disc. `strong` when it sends.
fn round(ui: &Ui, set: &Setter, right: Pos2, icon: char, name: &str, strong: bool) -> bool {
    let theme = set.theme;
    let rect = Rect::from_min_size(pos2(right.x - 32.0, right.y - 16.0), Vec2::splat(32.0));
    let pressed = press(ui, ui.scope_id().with(name), rect, name, Look::Drawn, theme).on_hover_text(name);
    let (ground, ink) = match (strong, icon) {
        (true, _) => (theme.accent, theme.accent_ink),
        (false, icon::SQUARE) => (theme.active, theme.foreground),
        (false, _) => (theme.active, theme.faint),
    };
    ui.painter().circle_filled(rect.center(), 16.0, ground);
    let icon = set.icon(icon, 16.0, ink);
    ui.painter().galley(rect.center() - icon.size() / 2.0, icon, ink);
    pressed.clicked()
}

/// The same button when what it does has to be read. Without a look, there is nothing to do yet.
fn worded(ui: &Ui, set: &Setter, right: Pos2, name: &str, look: Option<Look>) -> bool {
    let theme = set.theme;
    let (ground, ink) = match look {
        Some(Look::Primary) => (theme.accent, theme.accent_ink),
        Some(_) => (theme.surface_2, theme.foreground),
        None => (theme.surface_2, theme.suggestion),
    };
    let said = meta(set, name, ink);
    let size = vec2(said.size().x + 30.0, 32.0);
    let rect = Rect::from_min_size(pos2(right.x - size.x, right.y - 16.0), size);
    let pressed = press(ui, ui.scope_id().with("answer"), rect, name, Look::Drawn, theme);
    ui.painter().rect(rect, 16, ground, Theme::hairline(theme.border), StrokeKind::Inside);
    ui.painter().galley(rect.center() - said.size() / 2.0, said, ink);
    pressed.clicked()
}
