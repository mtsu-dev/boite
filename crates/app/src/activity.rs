//! What happened while the person was elsewhere: what waits on them, answered where it is listed, then what ended.

use crate::{
    app::{Order, Shown, View},
    asks, decision,
    form::{self, Form, TEXT_HEAD},
    menu,
    naming::Named,
    order::{Row, State},
    sheet::{Look, Sheet, press},
    store::Request,
    texts::{ALLOW_ONCE, ALWAYS_ALLOW, ANSWER, DENY, DONE, FAILED, NEW_CONVERSATION, PERMISSION, SKIP, STOPPED, Text},
    theme::{COLUMN, Face, RADIUS_LG, RADIUS_SM, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::{
    messages::Decision,
    permissions::{Answer, AnswerParams},
    questions::{Skip, SkipParams},
    threads::{self, MarkReadParams, Thread},
};
use egui::{Align2, Color32, Id, Rect, Ui, pos2, vec2};
use std::cmp::Reverse;

const NEEDS: Text = Text("Needs you", "En attente de vous\u{a0}:");
const ENDED: Text = Text("Done by their agent", "Terminés par leur agent");
const NOTHING: Text = Text("Nothing needs you", "Rien ne vous attend");
const EMPTY: Text = Text("All caught up", "Rien en attente");
const READ: Text = Text("Move to Done ({})", "Classer dans Terminés ({})");
const ALL: Text = Text("All", "Toutes");
const LOOK: Text = Text("Wants to capture:", "Veut capturer\u{a0}:");
const REVIEW: Text = Text("Review", "Examiner");
const QUESTION: Text = Text("Question", "Question");
/// From the edge of a card to its words, which stand under the word of its first line.
const PAD: f32 = 12.0;
const INSET: f32 = 31.0;
/// A command longer than this is read in its conversation before it is allowed.
const LONG: usize = 480;

/// One that is listed: the conversation, how it stands, and what it asks.
struct Entry<'a> {
    thread: &'a Thread,
    row: &'a Row,
    asks: Option<&'a Request>,
}

/// What the person is to do about one.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Wants {
    Answer,
    Leave,
    Review,
}

pub fn show<'a>(
    ui: &mut Ui,
    view: &View<'a>,
    page: Rect,
    rows: impl Iterator<Item = &'a Row>,
    orders: &mut Vec<Order>,
) {
    let known = rows.filter(|row| row.state.needs() || matches!(row.state, State::New | State::Stopped));
    let entries = known.filter_map(|row| {
        let asks = view.store.request(row.thread).filter(|_| row.state == State::Waits);
        Some(Entry { thread: view.store.thread(row.thread)?, row, asks })
    });
    let (mut needs, mut ended): (Vec<_>, Vec<_>) = entries.partition(|entry| entry.row.state.needs());
    for part in [&mut needs, &mut ended] {
        part.sort_by_key(|entry| Reverse(entry.thread.updated_at));
    }
    let mut written = form::Written::new();
    form::page(ui, *view, (page, COLUMN, "activity"), (&mut written, orders), |form| {
        let (set, words) = (view.set, view.set.words);
        if needs.is_empty() && ended.is_empty() {
            return empty(form, page);
        }
        head(form, needs.len(), needs.iter().chain(&ended));
        let kind = kinds(form, &needs);
        needs.iter().filter(|entry| kind.is_none_or(|kind| entry.wants() == kind)).for_each(|entry| entry.show(form));
        if !ended.is_empty() {
            let title = Theme::text(Face::Title, TEXT_META, set.theme.foreground);
            let place = form.ui.allocate_space(vec2(COLUMN, if needs.is_empty() { 34.0 } else { 58.0 })).1;
            let title = set.line(words.say(ENDED), title, COLUMN);
            form.ui.painter().galley(place.left_bottom() + vec2(10.0, -30.0), title, set.theme.foreground);
        }
        ended.iter().for_each(|entry| entry.show(form));
    });
}

/// How many need the person, and the button that puts away the news of what ended.
fn head<'a>(form: &mut Form, needs: usize, entries: impl Iterator<Item = &'a Entry<'a>>) {
    let (set, theme, words) = (form.view.set, form.view.set.theme, form.view.set.words);
    let place =
        form.ui.allocate_space(vec2(form.ui.available_width(), 40.0)).1.with_max_y(form.ui.cursor().top() - 8.0);
    let (left, middle) = (place.left() + 10.0, place.center().y);
    let mut sheet = Sheet::default();
    if needs > 0 {
        let title = set.line(words.say(NEEDS), Theme::text(Face::Title, TEXT_META, theme.foreground), COLUMN);
        let count = set.line(needs.to_string(), Theme::text(Face::Title, TEXT_META, theme.live), 60.0);
        let dot = Rect::from_center_size(pos2(left + 4.0, middle), vec2(8.0, 8.0));
        sheet.fill(dot, 4, theme.live, Color32::TRANSPARENT);
        let end = left + 16.0 + title.size().x + 6.0;
        sheet.mark(Align2::LEFT_CENTER, pos2(left + 16.0, middle), title);
        sheet.mark(Align2::LEFT_CENTER, pos2(end, middle), count);
    } else {
        let said = set.line(words.say(NOTHING), Theme::text(Face::Medium, TEXT_META, theme.muted), COLUMN);
        sheet.mark(Align2::LEFT_CENTER, pos2(left, middle), said);
    }
    sheet.draw(form.ui, Id::unique("activity head"), pos2(0.0, 0.0), form.orders);
    let read: Vec<_> = entries.filter(|entry| matches!(entry.row.state, State::New | State::Failed)).collect();
    if read.is_empty() {
        return;
    }
    let name = words.fill(READ, read.len());
    let wide = form::button_wide(set, &name);
    let button = Rect::from_min_max(pos2(place.right() - wide, middle - 15.0), pos2(place.right(), middle + 15.0));
    if form::button(form.ui, set, button, ("", &name), Look::Bare) {
        let params = |entry: &&Entry| MarkReadParams { thread_id: entry.thread.id, interruption_at: None };
        form.orders.extend(read.iter().map(|entry| Order::tell::<threads::MarkRead>(params(entry))));
    }
}

/// What needs the person by its kind, once there is more than one: the one that is picked is alone in the list.
fn kinds(form: &mut Form, needs: &[Entry]) -> Option<Wants> {
    let (set, theme, id) = (form.view.set, form.view.set.theme, Id::unique("activity kind"));
    let count =
        |kind: Option<Wants>| needs.iter().filter(|entry| kind.is_none_or(|kind| entry.wants() == kind)).count();
    let known =
        [Some(Wants::Answer), Some(Wants::Leave), Some(Wants::Review)].into_iter().filter(|kind| count(*kind) > 0);
    let known: Vec<_> = known.collect();
    if known.len() < 2 {
        return None;
    }
    let picked =
        form.ui.data(|data| data.get_temp::<Option<Wants>>(id)).flatten().filter(|kind| known.contains(&Some(*kind)));
    let place = form.ui.allocate_space(vec2(form.ui.available_width(), 38.0)).1;
    let mut left = place.left();
    for kind in [None].into_iter().chain(known) {
        let name = set.words.say(match kind {
            None => ALL,
            Some(Wants::Answer) => Text("Questions", "Questions"),
            Some(Wants::Leave) => Text("Permissions", "Permissions"),
            Some(Wants::Review) => Text("Failures", "Échecs"),
        });
        let name = format!("{name}  {}", count(kind));
        let text = set.line(&*name, Theme::text(Face::Text, TEXT_META, theme.foreground), COLUMN);
        let pill = Rect::from_min_size(pos2(left, place.top()), vec2(text.size().x + 20.0, 26.0));
        left = pill.right() + 6.0;
        let on = picked == kind;
        let pressed = press(form.ui, id.with(&name), pill, &name, Look::Drawn, theme);
        pressed.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, &name));
        let ground = if on || pressed.hovered() { theme.surface_3 } else { theme.card };
        form.ui.painter().rect_filled(pill, 13, ground);
        form.ui.painter().galley(pill.center() - text.size() / 2.0, text, theme.foreground);
        if pressed.clicked() {
            form.ui.data_mut(|data| data.insert_temp(id, kind));
        }
    }
    picked
}

/// Nothing waits: the one thing left is to begin something.
fn empty(form: &mut Form, page: Rect) {
    let (set, words) = (form.view.set, form.view.set.words);
    let said = set.line(words.say(EMPTY), Theme::text(Face::Title, 20.0, set.theme.foreground), COLUMN);
    let center = page.center();
    let mut sheet = Sheet::default();
    sheet.mark(Align2::CENTER_CENTER, center - vec2(0.0, 30.0), said);
    sheet.draw(form.ui, Id::unique("activity empty"), pos2(0.0, 0.0), form.orders);
    let Some(next) = form.view.next() else { return };
    let place = Rect::from_center_size(
        center + vec2(0.0, 18.0),
        vec2(form::button_wide(set, words.say(NEW_CONVERSATION)), 36.0),
    );
    if form::button(form.ui, set, place, ("", words.say(NEW_CONVERSATION)), Look::Primary) {
        form.orders.push(Order::Show(next));
    }
}

impl Entry<'_> {
    fn wants(&self) -> Wants {
        match (self.row.state, self.asks) {
            (State::Waits, Some(Request::Permission(_) | Request::Window(..))) => Wants::Leave,
            (State::Waits, _) => Wants::Answer,
            _ => Wants::Review,
        }
    }

    fn show(&self, form: &mut Form) {
        let (set, view) = (form.view.set, form.view);
        let wide = form.ui.available_width();
        let sheet = self.sheet(&view, wide);
        let place = form.ui.allocate_space(vec2(wide, sheet.size.y + 4.0)).1.with_max_y(form.ui.cursor().top() - 4.0);
        let id = Id::unique(("activity", self.thread.id));
        let over = form.ui.rect_contains_pointer(place);
        form.ui.painter().rect_filled(place, RADIUS_LG, if over { set.theme.surface_2 } else { set.theme.card });
        let pressed = press(form.ui, id, place, &self.thread.title, Look::Drawn, set.theme);
        let asked = match self.asks {
            Some(Request::Question(asked)) => asked.text.clone(),
            Some(Request::Permission(asked)) => whole(asked),
            Some(Request::Window(_, asked)) => format!("{} {}", set.words.say(LOOK), asked.process),
            None => String::new(),
        };
        form.ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_description(asked));
        menu::beside(form.ui, &pressed, |ui| {
            menu::conversation(ui, &view, self.thread, Named::Title(self.thread.id), form.orders);
        });
        if pressed.clicked() {
            form.orders.push(Order::Show(Shown::Thread(self.thread.id)));
        }
        sheet.draw(form.ui, id.with("inside"), place.min, form.orders);
    }

    /// What it is, by a sign and a word.
    fn kind(&self, view: &View) -> (char, Color32, &'static str) {
        let (theme, words) = (view.set.theme, view.set.words);
        match (self.row.state, self.asks) {
            (State::Failed, _) => (icon::ALERT, theme.danger, words.say(FAILED)),
            (State::Stopped, _) => (icon::BAN, theme.subtle, words.say(STOPPED)),
            (State::Waits, Some(Request::Permission(_) | Request::Window(..))) => {
                (icon::KEY, theme.live, words.say(PERMISSION))
            }
            (State::Waits, _) => (icon::ASKS, theme.live, words.say(QUESTION)),
            _ => (icon::CIRCLE_CHECK, theme.subtle, words.say(DONE)),
        }
    }

    fn sheet(&self, view: &View, wide: f32) -> Sheet {
        let (set, theme, words) = (view.set, view.set.theme, view.set.words);
        let (needs, mut sheet) = (self.row.state.needs(), Sheet::default());
        let meta = |text: String, ink| set.line(text, Theme::text(Face::Text, TEXT_META, ink), wide - 120.0);
        let (sign, ink, kind) = self.kind(view);
        let ago = words.ago(self.asks.map_or(self.thread.updated_at, Request::since));
        sheet.mark(Align2::CENTER_CENTER, pos2(PAD + 6.5, PAD + 8.0), set.icon(sign, 13.0, ink));
        let kind = if needs { kind.into() } else { format!("{kind}  {ago}") };
        sheet.mark(Align2::LEFT_CENTER, pos2(INSET, PAD + 8.0), meta(kind, theme.muted));

        let top = PAD + 28.0;
        let from = if needs { self.answers(view, &mut sheet, wide, top + 10.0) } else { wide - PAD };
        let mut title = egui::text::LayoutJob::single_section(
            self.thread.title.clone(),
            Theme::text(Face::Title, TEXT_HEAD, theme.foreground),
        );
        (title.wrap.max_width, title.wrap.max_rows) = (from - INSET - 16.0, 2);
        let title = set.job(title);
        let mut under = top + title.size().y;
        sheet.mark(Align2::LEFT_TOP, pos2(INSET, top - 1.0), title);
        let project = self.thread.project_id.and_then(|id| view.store.project(id)).map(|project| &*project.name);
        let place = [project, needs.then_some(&*ago)].into_iter().flatten().collect::<Vec<_>>().join("  ");
        if !place.is_empty() {
            sheet.mark(Align2::LEFT_TOP, pos2(INSET, under), meta(place, theme.subtle));
            under += 22.0;
        }
        if let Some(asked) = self.asks {
            under = self.asked(view, asked, &mut sheet, (wide, under + 4.0));
        }
        sheet.size = vec2(wide, under + PAD);
        sheet
    }

    /// What is asked, whole while it is not too long, and by whom when it is a subagent.
    fn asked(&self, view: &View, asked: &Request, sheet: &mut Sheet, (wide, mut top): (f32, f32)) -> f32 {
        let (set, theme) = (view.set, view.set.theme);
        if asked.thread() != self.thread.id
            && let Some(helper) = view.store.thread(asked.thread())
        {
            let name = set.line(&helper.title, Theme::text(Face::Medium, TEXT_META, theme.foreground), wide - 60.0);
            sheet.mark(Align2::LEFT_TOP, pos2(INSET, top), name);
            top += 22.0;
        }
        let text = |text: &str, face, room: f32| {
            let mut job =
                egui::text::LayoutJob::single_section(text.into(), Theme::text(face, TEXT_BODY, theme.foreground));
            (job.wrap.max_width, job.wrap.max_rows) = (room, 6);
            set.job(job)
        };
        let (run, call) = match asked {
            Request::Question(asked) => {
                let said = text(asked.text.trim(), Face::Text, wide - INSET - PAD);
                sheet.mark(Align2::LEFT_TOP, pos2(INSET, top), said.clone());
                return top + said.size().y;
            }
            Request::Permission(asked) => (decision::title(set.words, asked), whole(asked)),
            Request::Window(_, asked) => (set.words.say(LOOK).into(), asked.process.clone()),
        };
        let run = set.line(run, Theme::text(Face::Text, TEXT_BODY, theme.foreground), wide - INSET - PAD);
        sheet.mark(Align2::LEFT_TOP, pos2(INSET, top), run);
        let said = text(&call, Face::Mono, wide - INSET - PAD - 20.0);
        let ground = Rect::from_min_max(pos2(INSET, top + 26.0), pos2(wide - PAD, top + 40.0 + said.size().y));
        sheet.fill(ground, RADIUS_SM, theme.surface_2, theme.border);
        sheet.mark(Align2::LEFT_TOP, ground.min + vec2(10.0, 7.0), said);
        ground.bottom()
    }

    /// The buttons that settle it here, or the one that opens it. Gives where they begin.
    fn answers(&self, view: &View, sheet: &mut Sheet, wide: f32, middle: f32) -> f32 {
        let (set, words, mut right) = (view.set, view.set.words, wide - PAD);
        let mut button = |name, look, order| right = sheet.button(set, right, middle, name, look, order) - 8.0;
        let open = |thread| Order::Show(Shown::Thread(thread));
        match self.asks {
            Some(Request::Permission(asked)) if asked.thread_id == self.thread.id && whole(asked).len() <= LONG => {
                for (name, look, decision, always) in [
                    (words.say(ALLOW_ONCE), Look::Primary, Decision::Allow, false),
                    (words.say(ALWAYS_ALLOW), Look::Outline, Decision::Allow, true),
                    (words.say(DENY), Look::Outline, Decision::Deny, false),
                ] {
                    button(name, look, Order::tell::<Answer>(AnswerParams { request_id: asked.id, decision, always }));
                }
            }
            Some(Request::Question(asked)) => {
                button(words.say(ANSWER), Look::Primary, open(asked.thread_id));
                if asked.thread_id == self.thread.id {
                    let skip = SkipParams { thread_id: asked.thread_id, question_id: asked.id };
                    button(words.say(SKIP), Look::Outline, Order::tell::<Skip>(skip));
                }
            }
            Some(Request::Window(thread, asked)) if *thread == self.thread.id => {
                asks::looks(*thread, asked)
                    .into_iter()
                    .for_each(|(name, look, order)| button(words.say(name), look, order));
            }
            asked => button(words.say(REVIEW), Look::Outline, open(asked.map_or(self.thread.id, Request::thread))),
        }
        right
    }
}

/// All of the command that is to be allowed, or the call in a line.
fn whole(asked: &api::permissions::Permission) -> String {
    let command = ["command", "cmd"].iter().find_map(|key| asked.input.get(key)?.as_str());
    command.map_or_else(|| asks::call(asked), |command| command.trim().into())
}
