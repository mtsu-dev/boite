//! The box a person writes in, and what the next prompt runs on.

use crate::{
    app::{Order, Shown},
    asks,
    sheet::{Look, Setter, meta, press},
    store::{Conversation, Store},
    theme::{Face, LEADING_READING, RADIUS_BUBBLE, TEXT_READING, Theme, icon},
};
use api::{
    QuestionId,
    questions::QuestionAnswer,
    threads::{PermissionMode, Thread, UpdateParams},
};
use egui::{
    Color32, FontId, Frame, Id, Key, KeyboardShortcut, Margin, Modifiers, Popup, Pos2, Rect, RichText, ScrollArea,
    Sense, StrokeKind, TextBuffer, TextEdit, Ui, UiBuilder, Vec2, pos2, vec2,
};
use std::collections::HashMap;

#[derive(Default)]
pub struct Composer {
    /// What is written and not sent yet, wherever it was written.
    drafts: HashMap<Shown, String>,
    /// The options chosen for the question in view.
    picked: (Option<QuestionId>, Vec<String>),
    /// What the box needed the last time: the conversation ends above it.
    pub height: f32,
}

impl Composer {
    /// Gives back a prompt the core did not take, before what was written since.
    pub fn restore(&mut self, shown: Shown, prompt: &str) {
        let draft = self.drafts.entry(shown).or_default();
        *draft = if draft.is_empty() { prompt.into() } else { format!("{prompt}\n{draft}") };
    }

    /// Chooses an option. A question with a single answer has it at once.
    pub fn pick(&mut self, open: &Conversation, question: QuestionId, option: String) -> Option<Order> {
        let multiple = open.questions.iter().find(|asked| asked.id == question)?.multiple;
        if !multiple {
            let answer = QuestionAnswer { option_ids: vec![option], ..QuestionAnswer::default() };
            return Some(Order::Answer(question, answer));
        }
        if self.picked.0 != Some(question) {
            self.picked = (Some(question), Vec::new());
        }
        match self.picked.1.iter().position(|known| *known == option) {
            Some(at) => drop(self.picked.1.remove(at)),
            None => self.picked.1.push(option),
        }
        None
    }

    /// Draws the box as wide as `area`: at its foot, or from its head for a conversation that has not begun.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        set: &Setter,
        store: &Store,
        shown: Shown,
        area: Rect,
        orders: &mut Vec<Order>,
    ) {
        let theme = set.theme;
        let open = store.open.as_ref().filter(|open| Shown::Thread(open.thread) == shown);
        let thread = open.and_then(|open| store.thread(open.thread));
        let question = open.and_then(|open| open.questions.first());
        if self.picked.0 != question.map(|asked| asked.id) {
            self.picked = (question.map(|asked| asked.id), Vec::new());
        }
        let deck = question.map(|asked| asks::question(set, asked, &self.picked.1, area.width())).unwrap_or_default();
        let running = open.and_then(Conversation::running).is_some();
        let agent = store.agent(thread.map_or_else(|| store.first_provider(), |thread| &thread.provider_id));
        let hint = match (question, open) {
            (Some(asked), _) if asked.options.is_empty() => set.words.type_answer.into(),
            (Some(_), _) => set.words.or_type_answer.into(),
            (None, Some(open)) if !open.permissions.is_empty() => set.words.decline(agent),
            _ if running => set.words.reply(agent),
            _ => set.words.message(agent),
        };

        // A new conversation has more air around it.
        let tall = matches!(shown, Shown::Draft(_));
        let (pad, least, foot) = if tall { (vec2(21.0, 18.0), 2, 32.0) } else { (vec2(15.0, 13.0), 1, 24.0) };
        let width = area.width() - pad.x * 2.0;
        let draft = self.drafts.entry(shown).or_default();
        let written = set.text(draft.clone(), reading(theme.foreground), width).rows.len().max(least);
        let field = (written as f32 * LEADING_READING).min(set.ctx.content_rect().height() * 0.4);
        self.height = deck.size.y + pad.y + field + 2.6 + foot * 2.0;
        let top = if tall { area.top() } else { area.bottom() - self.height };
        let rect = Rect::from_min_size(pos2(area.left(), top), vec2(area.width(), self.height));

        let id = Id::unique("composer");
        let edge = if ui.memory(|memory| memory.has_focus(id)) { theme.composer_focus } else { theme.edge };
        ui.painter().add(theme.shadow().as_shape(rect, RADIUS_BUBBLE));
        ui.painter().rect(rect, RADIUS_BUBBLE, theme.surface_2, Theme::hairline(edge), StrokeKind::Inside);
        deck.draw(ui, id.with("deck"), rect.min, orders);
        let place = Rect::from_min_size(rect.min + vec2(pad.x, deck.size.y + pad.y), vec2(width, field));
        let entered = write(ui, set, id, place, draft, hint);

        let middle = rect.bottom() - foot;
        if let Some(thread) = thread {
            choices(ui, set, store, thread, pos2(rect.left() + pad.x - 5.0, middle), orders);
        }
        let end = pos2(rect.right() - if tall { 16.0 } else { 9.0 }, middle);
        let act = self.act(ui, set, shown, open, end, entered);
        if let Some(act) = act {
            if !matches!(act, Order::Stop) {
                self.drafts.remove(&shown);
            }
            orders.push(act);
        }
    }

    /// The button at the end of the box, and what it or Enter asks for: to answer, to stop or to send.
    fn act(
        &self,
        ui: &Ui,
        set: &Setter,
        shown: Shown,
        open: Option<&Conversation>,
        end: Pos2,
        entered: bool,
    ) -> Option<Order> {
        let words = self.drafts.get(&shown).map_or("", |draft| draft.trim());
        let ready = !words.is_empty() || !self.picked.1.is_empty();
        if let Some(question) = open.and_then(|open| open.questions.first()) {
            let text = (!words.is_empty()).then(|| words.to_string());
            let answer = QuestionAnswer { option_ids: self.picked.1.clone(), text, value: None };
            let pressed = answer_button(ui, set, end, ready);
            return (ready && (pressed || entered)).then_some(Order::Answer(question.id, answer));
        }
        if open.and_then(Conversation::running).is_some() && !ready {
            return round_button(ui, set, end, icon::SQUARE, set.words.stop, false).then_some(Order::Stop);
        }
        let pressed = round_button(ui, set, end, icon::ARROW_UP, set.words.send, ready);
        (ready && (pressed || entered)).then(|| Order::Send(shown, words.to_string()))
    }
}

fn reading(ink: Color32) -> egui::TextFormat {
    egui::TextFormat { line_height: Some(LEADING_READING), ..Theme::text(Face::Text, TEXT_READING, ink) }
}

/// The text itself. Says whether Enter was pressed; with Shift it starts a line.
fn write(ui: &mut Ui, set: &Setter, id: Id, place: Rect, draft: &mut String, hint: String) -> bool {
    // An input method that is choosing its letters has the Enter that ends them: it never comes here.
    let entered = ui.memory(|memory| memory.has_focus(id))
        && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
    let ink = set.theme.foreground;
    let mut layouter = |ui: &Ui, text: &dyn TextBuffer, width: f32| {
        Setter { ctx: ui.ctx(), ..*set }.text(text.as_str(), reading(ink), width)
    };
    ui.scope_builder(UiBuilder::new().max_rect(place).id_salt("field"), |ui| {
        ScrollArea::vertical().max_height(place.height()).show(ui, |ui| {
            let edit = TextEdit::multiline(draft)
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

/// The model, its effort and what it may do, each a menu.
fn choices(ui: &mut Ui, set: &Setter, store: &Store, thread: &Thread, mut at: Pos2, orders: &mut Vec<Order>) {
    let mut change = |params: UpdateParams| orders.push(Order::Change(params));
    let same = UpdateParams {
        thread_id: thread.id,
        title: None,
        account_id: None,
        expected_selection_version: None,
        model: None,
        effort: None,
        speed: None,
        permission_mode: None,
    };
    let provider = store.provider(&thread.provider_id);
    let models = provider.map_or(&[][..], |provider| &provider.models);
    let model = models.iter().find(|model| thread.model.as_ref().map_or(model.default, |id| *id == model.id));

    let agent = store.agent(&thread.provider_id);
    let named = model.filter(|_| models.len() > 1).map_or(agent, |model| &model.name);
    let options = models.iter().map(|model| (Some(model.id.clone()), model.name.clone()));
    let mark = Mark::Letter(agent.chars().next().unwrap_or('?'));
    if let Some(model) = chip(ui, set, &mut at, mark, set.words.model, named, options) {
        change(UpdateParams { model: Some(model), ..same.clone() });
    }
    if let Some(efforts) = model.and_then(|model| model.effort.as_ref()) {
        let level = thread.effort.as_ref().or(efforts.default.as_ref());
        let level = efforts
            .levels
            .iter()
            .find(|known| Some(&known.id) == level)
            .map_or(set.words.default, |level| &level.label);
        let options = efforts.levels.iter().map(|level| (Some(level.id.clone()), level.label.clone()));
        let named = format!("{} {level}", set.words.effort);
        if let Some(effort) = chip(ui, set, &mut at, Mark::Icon(icon::ZAP), set.words.effort, &named, options) {
            change(UpdateParams { effort: Some(effort), ..same.clone() });
        }
    }
    let modes = [
        PermissionMode::Default,
        PermissionMode::AcceptEdits,
        PermissionMode::BypassPermissions,
        PermissionMode::Yolo,
        PermissionMode::Plan,
        PermissionMode::DontAsk,
    ];
    let options = modes.into_iter().map(|mode| (mode, set.words.mode(mode).to_string()));
    let named = set.words.mode(thread.permission_mode);
    if let Some(mode) = chip(ui, set, &mut at, Mark::Icon(icon::HAND), set.words.permissions, named, options) {
        change(UpdateParams { permission_mode: Some(mode), ..same });
    }
}

enum Mark {
    Letter(char),
    Icon(char),
}

/// One choice of the bar, from `at` on: its value, and the others in a menu.
fn chip<T>(
    ui: &mut Ui,
    set: &Setter,
    at: &mut Pos2,
    mark: Mark,
    name: &str,
    value: &str,
    options: impl Iterator<Item = (T, String)>,
) -> Option<T> {
    let theme = set.theme;
    let mark = match mark {
        Mark::Letter(letter) => set.text(letter, Theme::text(Face::Title, 10.0, theme.muted), f32::INFINITY),
        Mark::Icon(icon) => set.icon(icon, 14.0, theme.muted),
    };
    let said = meta(set, value, theme.muted);
    let rect = Rect::from_min_size(*at - vec2(0.0, 16.0), vec2(said.size().x + 62.0, 32.0));
    let pressed = press(ui, ui.scope_id().with(name), rect, &format!("{name}: {value}"), Look::Bare, theme);
    let chevron = set.icon(icon::CHEVRON_DOWN, 12.0, theme.suggestion);
    for (galley, center) in [
        (mark, rect.left() + 18.0),
        (said.clone(), rect.left() + 32.0 + said.size().x / 2.0),
        (chevron, rect.right() - 17.0),
    ] {
        ui.painter().galley(pos2(center, at.y) - galley.size() / 2.0, galley, theme.muted);
    }
    at.x = rect.right() + 6.0;
    let mut chosen = None;
    Popup::menu(&pressed).gap(6.0).show(|ui| {
        for (option, label) in options {
            let galley = set.line(&*label, Theme::text(Face::Text, 14.0, theme.foreground), 320.0);
            let (row, _) = ui.allocate_exact_size(vec2(galley.size().x.max(160.0) + 24.0, 32.0), Sense::hover());
            if press(ui, ui.scope_id().with(&label), row, &label, Look::Bare, theme).clicked() {
                chosen = Some(option);
                ui.close();
            }
            ui.painter().galley(
                pos2(row.left() + 12.0, row.center().y - galley.size().y / 2.0),
                galley,
                theme.foreground,
            );
        }
    });
    chosen
}

/// The button at the end of the box, a disc. `strong` when it sends.
fn round_button(ui: &Ui, set: &Setter, right: Pos2, icon: char, name: &str, strong: bool) -> bool {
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

fn answer_button(ui: &Ui, set: &Setter, right: Pos2, ready: bool) -> bool {
    let theme = set.theme;
    let ink = if ready { theme.accent_ink } else { theme.suggestion };
    let name = meta(set, set.words.answer, ink);
    let size = vec2(name.size().x + 30.0, 32.0);
    let rect = Rect::from_min_size(pos2(right.x - size.x, right.y - 16.0), size);
    let ground = if ready { theme.accent } else { theme.surface_2 };
    let pressed = press(ui, ui.scope_id().with("answer"), rect, set.words.answer, Look::Drawn, theme);
    ui.painter().rect(rect, 16, ground, Theme::hairline(theme.border), StrokeKind::Inside);
    ui.painter().galley(rect.center() - name.size() / 2.0, name, ink);
    pressed.clicked()
}
