//! What happened while the person was elsewhere: what waits on them, answered where it is listed, then what ended.

mod hold;
pub mod news;

use crate::{
    app::{Order, Shown, View},
    asks::{self, Verdict},
    decision,
    form::{self, Form, TEXT_HEAD},
    menu,
    naming::Named,
    order::{Row, State},
    people, phone,
    sheet::{Look, Sheet, press},
    store::Request,
    texts::{ANSWER, DONE, FAILED, NEW_CONVERSATION, PERMISSION, QUESTION, SHOW_ALL, SKIP, Text},
    theme::{COLUMN, Face, RADIUS_LG, RADIUS_SM, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::{
    permissions::Permission,
    questions::{Skip, SkipParams},
    threads::{self, MarkReadParams, Thread},
};
use egui::{Align2, Color32, Galley, Id, Rect, Ui, pos2, text::LayoutJob, vec2};
use hold::Hold;
use std::{cmp::Reverse, sync::Arc};

const NEEDS: Text = Text("Needs you", "En attente de vous\u{a0}:");
const ENDED: Text = Text("Done by their agent", "Terminés par leur agent");
const NOTHING: Text = Text("Nothing needs you", "Rien ne vous attend");
const EMPTY: Text = Text("All caught up", "Rien en attente");
const READ: Text = Text("Move to Done ({})", "Classer dans Terminés ({})");
const READ_TIP: Text = Text(
    "Marks the conversations their agent finished and the failures as read: they leave Activity, the finished ones go to Done. Nothing is archived.",
    "Marque comme lues les conversations terminées par leur agent et les échecs : elles quittent Activité, les terminées vont dans Terminés. Rien n'est archivé.",
);
const ALL: Text = Text("All", "Toutes");
const LESS: Text = Text("Show less", "Réduire");
const LOOK: Text = Text("Wants to capture:", "Veut capturer\u{a0}:");
const REVIEW: Text = Text("Review", "Examiner");
/// From the edge of a card to its words, which stand under the word of its first line.
const PAD: f32 = 12.0;
const INSET: f32 = 31.0;
/// The lines that are shown of what is asked.
const ROWS: usize = 6;

/// One that is listed: the conversation, how it stands, and what it asks.
struct Entry<'a> {
    /// Of the machine it is on.
    view: View<'a>,
    thread: &'a Thread,
    row: Row,
    asks: Option<&'a Request>,
}

/// What the person is to do about one.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Wants {
    Answer,
    Leave,
    Review,
    /// What contacts ask, which is of no conversation here.
    Contacts,
}

pub fn show<'a>(
    ui: &mut Ui,
    view: &View<'a>,
    page: Rect,
    rows: impl Iterator<Item = &'a Row>,
    orders: &mut Vec<Order>,
) {
    let known = rows.filter(|row| row.needs() || row.is_news()).copied().chain(mochis(view));
    let entries = known.filter_map(|row| {
        let view = view.at(row.seat)?;
        let asks = view.store.request(row.thread).filter(|_| row.state == State::Waits);
        Some(Entry { view, thread: view.store.thread(row.thread)?, row, asks })
    });
    let (mut needs, mut ended): (Vec<_>, Vec<_>) = entries.partition(|entry| entry.row.needs());
    for part in [&mut needs, &mut ended] {
        part.sort_by_key(|entry| Reverse(entry.thread.updated_at));
    }
    let mut written = form::Written::new();
    form::page(ui, *view, (page, COLUMN, "activity"), (&mut written, orders), |form| {
        let (set, words) = (view.set, view.set.words);
        let asked = people::waits(view.machines);
        if needs.is_empty() && ended.is_empty() && asked == 0 && !news::has(view.store) {
            return empty(form, page);
        }
        if needs.is_empty() && ended.is_empty() && asked == 0 && phone::is_on(form.ui.ctx()) {
            let place = form.ui.allocate_space(vec2(form.ui.available_width(), 196.0)).1;
            let said = set.line(words.say(EMPTY), Theme::text(Face::Title, 16.0, set.theme.foreground), COLUMN);
            form.ui.painter().galley(place.center() - said.size() / 2.0, said, set.theme.foreground);
            return news::show(form);
        }
        head(form, needs.len() + asked, needs.iter().chain(&ended));
        let mut hold = Hold::of(form.ui, page);
        let kind = kinds(form, (&needs, asked), &mut hold);
        needs.retain(|entry| kind.is_none_or(|kind| entry.wants() == kind));
        let alone = hold.show(form, 0, &needs);
        // Under those of the conversations, which nothing that comes from elsewhere moves under the pointer.
        if kind.is_none_or(|kind| kind == Wants::Contacts) {
            people::inbox(form);
        }
        if !ended.is_empty() || hold.has(1) {
            let title = Theme::text(Face::Title, TEXT_META, set.theme.foreground);
            let place = form.ui.allocate_space(vec2(COLUMN, if alone { 34.0 } else { 58.0 })).1;
            let title = set.line(words.say(ENDED), title, COLUMN);
            form.ui.painter().galley(place.left_bottom() + vec2(10.0, -30.0), title, set.theme.foreground);
        }
        hold.show(form, 1, &ended);
        hold.keep(form.ui);
        if kind.is_none() {
            news::show(form);
        }
    });
}

/// The conversations of the mochis that ask something themselves. Their pictures say the rest of how they stand.
fn mochis<'a>(view: &View<'a>) -> impl Iterator<Item = Row> + use<'a> {
    view.machines.stores().flat_map(|(seat, store)| {
        store.mochis.iter().filter_map(move |mochi| {
            let thread = store.thread(mochi.thread?)?;
            store.request(thread.id).filter(|asked| asked.thread() == thread.id)?;
            Some(Row { seat, state: State::Waits, ..Row::of(thread, &[]) })
        })
    })
}

/// Puts away the news of what ended or failed.
pub fn clear<'a>(rows: impl Iterator<Item = &'a Row>) -> impl Iterator<Item = Order> {
    rows.filter(|row| row.is_news()).map(|row| {
        let read = MarkReadParams { thread_id: row.thread, interruption_at: None };
        Order::tell::<threads::MarkRead>(read).on(row.seat)
    })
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
    let read: Vec<_> = clear(entries.map(|entry| &entry.row)).collect();
    if read.is_empty() {
        return;
    }
    let name = words.fill(READ, read.len());
    let button = form.end(&mut place.right(), middle, (Some(icon::CHECKS), &name), Look::Bare);
    if button.on_hover_text(words.say(READ_TIP)).clicked() {
        form.orders.extend(read);
    }
}

/// What needs the person by its kind, once there is more than one: the one that is picked is alone in the list.
fn kinds(form: &mut Form, (needs, asked): (&[Entry], usize), hold: &mut Hold) -> Option<Wants> {
    let id = Id::unique("activity kind");
    let count = |kind: Option<Wants>| match kind {
        None => needs.len() + asked,
        Some(Wants::Contacts) => asked,
        Some(kind) => needs.iter().filter(|entry| entry.wants() == kind).count(),
    };
    let known = [Wants::Answer, Wants::Leave, Wants::Review, Wants::Contacts]
        .into_iter()
        .filter(|kind| count(Some(*kind)) > 0 || hold.kinds.contains(kind));
    let known: Vec<_> = known.collect();
    // Their line neither comes nor goes under the pointer.
    if known.len() < 2 || hold.is_held && hold.kinds.is_empty() {
        return None;
    }
    hold.kinds.clone_from(&known);
    let picked = form.ui.data(|data| data.get_temp::<Option<Wants>>(id)).flatten().filter(|kind| known.contains(kind));
    form.row(|form| {
        for kind in [None].into_iter().chain(known.into_iter().map(Some)) {
            let name = form.view.set.words.say(match kind {
                None => ALL,
                Some(Wants::Answer) => Text("Questions", "Questions"),
                Some(Wants::Leave) => Text("Permissions", "Permissions"),
                Some(Wants::Review) => Text("Failures", "Échecs"),
                Some(Wants::Contacts) => people::CONTACTS,
            });
            if form.pill(&format!("{name}  {}", count(kind)), picked == kind).clicked() {
                form.ui.data_mut(|data| data.insert_temp(id, kind));
                hold.renew();
            }
        }
    });
    form.ui.add_space(12.0);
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

    /// Says how tall it is.
    fn show(&self, form: &mut Form) -> f32 {
        let front = form.view;
        front.on(self.row.seat, form.orders, |_, orders| self.draw(form.ui, orders)).unwrap_or_default()
    }

    fn draw(&self, ui: &mut Ui, orders: &mut Vec<Order>) -> f32 {
        let (set, view) = (self.view.set, self.view);
        let wide = ui.available_width();
        let unfolds = self.asks.map(|asked| Id::unique(("activity unfolds", asked.which())));
        let is_unfolded = unfolds.is_some_and(|id| ui.data(|data| data.get_temp(id)).unwrap_or(false));
        let (sheet, fold) = self.sheet(&view, wide, is_unfolded);
        let place = ui.allocate_space(vec2(wide, sheet.size.y + 4.0)).1.with_max_y(ui.cursor().top() - 4.0);
        let id = Id::unique(("activity", self.thread.id));
        let over = ui.rect_contains_pointer(place);
        ui.painter().rect_filled(place, RADIUS_LG, if over { set.theme.surface_2 } else { set.theme.card });
        let pressed = press(ui, id, place, &self.thread.title, Look::Drawn, set.theme);
        let asked = match self.asks {
            Some(Request::Question(asked)) => asked.text.clone(),
            Some(Request::Permission(asked)) => whole(asked),
            Some(Request::Window(_, asked)) => format!("{} {}", set.words.say(LOOK), asked.process),
            None => String::new(),
        };
        ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_description(asked));
        menu::beside(ui, &pressed, |ui| {
            menu::conversation(ui, &view, self.thread, Named::Title(self.thread.id), orders);
        });
        if pressed.clicked() {
            orders.push(Order::Show(Shown::Thread(self.thread.id)));
        }
        sheet.draw(ui, id.with("inside"), place.min, orders);
        if let Some((unfolds, fold)) = unfolds.zip(fold) {
            let name = set.words.say(if is_unfolded { LESS } else { SHOW_ALL });
            if press(ui, id.with("fold"), fold.translate(place.min.to_vec2()), name, Look::Bare, set.theme).clicked() {
                ui.data_mut(|data| data.insert_temp(unfolds, !is_unfolded));
            }
        }
        sheet.size.y + 4.0
    }

    /// What it is, by a sign and a word.
    fn kind(&self, view: &View) -> (char, Color32, &'static str) {
        let (theme, words) = (view.set.theme, view.set.words);
        match (self.row.state, self.asks) {
            (State::Failed, _) => (icon::ALERT, theme.danger, words.say(FAILED)),
            (State::Waits, Some(Request::Permission(_) | Request::Window(..))) => {
                (icon::KEY, theme.live, words.say(PERMISSION))
            }
            (State::Waits, _) => (icon::ASKS, theme.live, words.say(QUESTION)),
            _ => (icon::CIRCLE_CHECK, theme.subtle, words.say(DONE)),
        }
    }

    /// What is drawn of it, and where the words are that show the rest of what is asked, when that is long.
    fn sheet(&self, view: &View, wide: f32, is_unfolded: bool) -> (Sheet, Option<Rect>) {
        let (set, theme, words) = (view.set, view.set.theme, view.set.words);
        let (needs, mut sheet) = (self.row.needs(), Sheet::default());
        let meta = |text: String, ink| set.line(text, Theme::text(Face::Text, TEXT_META, ink), wide - 120.0);
        let (sign, ink, kind) = self.kind(view);
        let ago = words.ago(self.asks.map_or(self.thread.updated_at, Request::since));
        sheet.mark(Align2::CENTER_CENTER, pos2(PAD + 6.5, PAD + 8.0), set.icon(sign, 13.0, ink));
        let kind = if needs { kind.into() } else { format!("{kind}  {ago}") };
        sheet.mark(Align2::LEFT_CENTER, pos2(INSET, PAD + 8.0), meta(kind, theme.muted));

        let top = PAD + 28.0;
        let said = self.asks.map(|asked| Said::of(view, asked, wide, is_unfolded));
        let whole = said.as_ref().is_some_and(Said::is_whole);
        let from = if needs { self.answers(view, &mut sheet, (wide, top + 10.0), whole) } else { wide - PAD };
        let mut title =
            LayoutJob::single_section(self.thread.title.clone(), Theme::text(Face::Title, TEXT_HEAD, theme.foreground));
        (title.wrap.max_width, title.wrap.max_rows) = (from - INSET - 16.0, 2);
        let title = set.job(title);
        let mut under = top + title.size().y;
        sheet.mark(Align2::LEFT_TOP, pos2(INSET, top - 1.0), title);
        let project = self.thread.project_id.and_then(|id| view.store.project(id)).map(|project| &*project.name);
        let machine = view.machines.tells(view.seat).then(|| view.machines.name(view.seat));
        let place = [project, machine, needs.then_some(&*ago)].into_iter().flatten().collect::<Vec<_>>().join("  ");
        if !place.is_empty() {
            sheet.mark(Align2::LEFT_TOP, pos2(INSET, under), meta(place, theme.subtle));
            under += 22.0;
        }
        let mut fold = None;
        if let Some((asked, said)) = self.asks.zip(said) {
            let is_long = said.is_long;
            under = self.asked(view, asked, said, &mut sheet, (wide, under + 4.0));
            if is_long {
                let name = words.say(if is_unfolded { LESS } else { SHOW_ALL });
                let name = set.line(name, Theme::text(Face::Medium, TEXT_META, theme.muted), wide);
                let place = Rect::from_min_size(pos2(INSET - 8.0, under + 4.0), vec2(name.size().x + 16.0, 24.0));
                sheet.mark(Align2::LEFT_CENTER, pos2(INSET, place.center().y), name);
                (under, fold) = (place.bottom(), Some(place));
            }
            sheet.about(Id::unique(asked.which()));
        }
        sheet.size = vec2(wide, under + PAD);
        (sheet, fold)
    }

    /// What is asked, whole while it is not too long, and by whom when it is a subagent.
    fn asked(&self, view: &View, asked: &Request, said: Said, sheet: &mut Sheet, (wide, mut top): (f32, f32)) -> f32 {
        let (set, theme) = (view.set, view.set.theme);
        if asked.thread() != self.thread.id
            && let Some(helper) = view.store.thread(asked.thread())
        {
            let name = set.line(&helper.title, Theme::text(Face::Medium, TEXT_META, theme.foreground), wide - 60.0);
            sheet.mark(Align2::LEFT_TOP, pos2(INSET, top), name);
            top += 22.0;
        }
        let Said { does, what: said, .. } = said;
        let Some(does) = does else {
            top += said.size().y;
            sheet.mark(Align2::LEFT_BOTTOM, pos2(INSET, top), said);
            return top;
        };
        sheet.mark(Align2::LEFT_TOP, pos2(INSET, top), does);
        let ground = Rect::from_min_max(pos2(INSET, top + 26.0), pos2(wide - PAD, top + 40.0 + said.size().y));
        sheet.fill(ground, RADIUS_SM, theme.surface_2, theme.border);
        sheet.mark(Align2::LEFT_TOP, ground.min + vec2(10.0, 7.0), said);
        ground.bottom()
    }

    /// The buttons that settle it here, or the one that opens it. Gives where they begin.
    fn answers(&self, view: &View, sheet: &mut Sheet, (wide, middle): (f32, f32), whole: bool) -> f32 {
        let (set, words, mut right) = (view.set, view.set.words, wide - PAD);
        let mut button = |name: &str, look, order| right = sheet.button(set, right, middle, name, look, order) - 8.0;
        let open = |thread| Order::Show(Shown::Thread(thread));
        match self.asks {
            Some(Request::Permission(asked))
                if asked.thread_id == self.thread.id && whole && !decision::is_root(asked) =>
            {
                for choice in Verdict::all(asked).map(|verdict| verdict.choice(words, asked)) {
                    button(&choice.name, choice.look, choice.order);
                }
            }
            Some(Request::Question(asked)) => {
                button(words.say(ANSWER), Look::Primary, open(asked.thread_id));
                if asked.thread_id == self.thread.id {
                    let skip = SkipParams { thread_id: asked.thread_id, question_id: asked.id };
                    button(words.say(SKIP), Look::Outline, Order::tell::<Skip>(skip));
                }
            }
            Some(Request::Window(thread, asked)) if *thread == self.thread.id && whole => {
                asks::looks(*thread, asked)
                    .into_iter()
                    .for_each(|(name, look, order)| button(words.say(name), look, order));
            }
            asked => button(words.say(REVIEW), Look::Outline, open(asked.map_or(self.thread.id, Request::thread))),
        }
        right
    }
}

/// What is asked, as it is laid out: for a call, what it does over the call itself.
struct Said {
    does: Option<Arc<Galley>>,
    what: Arc<Galley>,
    /// More than is shown at first.
    is_long: bool,
}

impl Said {
    fn of(view: &View, asked: &Request, wide: f32, is_unfolded: bool) -> Self {
        let set = view.set;
        let (does, what) = match asked {
            Request::Question(asked) => (None, asked.text.trim().to_string()),
            Request::Permission(asked) => (Some(decision::title(set.words, asked)), whole(asked)),
            Request::Window(_, asked) => (Some(set.words.say(LOOK).into()), asked.process.clone()),
        };
        let room = wide - INSET - PAD;
        let (face, wide) = if does.is_some() { (Face::Mono, room - 20.0) } else { (Face::Text, room) };
        let ink = set.theme.foreground;
        let mut job = LayoutJob::single_section(what, Theme::text(face, TEXT_BODY, ink));
        (job.wrap.max_width, job.wrap.max_rows) = (wide, ROWS);
        let does = does.map(|does| set.line(does, Theme::text(Face::Text, TEXT_BODY, ink), room));
        let mut what = set.job(job.clone());
        let is_long = what.elided;
        if is_long && is_unfolded {
            job.wrap.max_rows = usize::MAX;
            what = set.job(job);
        }
        Self { does, what, is_long }
    }

    /// Whether all of it is seen at once. What is long is opened before it is allowed, as unfolding it puts no other
    /// button under the pointer.
    fn is_whole(&self) -> bool {
        !self.is_long
    }
}

/// All of the command that is to be allowed, or the call in a line.
fn whole(asked: &Permission) -> String {
    asks::command(&asked.input).unwrap_or_else(|| asks::call(asked))
}
